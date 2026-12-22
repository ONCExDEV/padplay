//! Het gereedschap van de AI: de lijst met uitleg, het nakijken van wat hij meegeeft en het uitvoeren.

use super::env::{Env, Stage};
use super::jobs::Jobs;
use super::{base64, covers, data, gifts, guide, lights, music, window};
use crate::project::light_presets::{self, ProjectLight};
use anyhow::{Context, bail, ensure};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// Wat een stuk gereedschap teruggeeft.
#[derive(Clone, Default)]
pub struct Out {
    pub text: String,
    /// PNG's.
    pub pictures: Vec<Vec<u8>>,
}

impl Out {
    pub fn text(t: impl Into<String>) -> Self {
        Self { text: t.into(), pictures: Vec::new() }
    }
}

/// Wat de AI meegaf. Kleine modellen halen tekst en getallen weleens door elkaar; dat mag.
#[derive(Clone)]
pub struct Args(pub Value);

impl Args {
    pub fn get(&self, k: &str) -> Option<&Value> {
        self.0.get(k).filter(|v| !v.is_null())
    }

    pub fn text(&self, k: &str) -> Option<String> {
        match self.get(k)? {
            Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }

    pub fn need(&self, k: &str) -> anyhow::Result<String> {
        self.text(k).with_context(|| format!("'{k}' is missing"))
    }

    pub fn number(&self, k: &str) -> Option<f64> {
        match self.get(k)? {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
        .filter(|x| x.is_finite())
    }

    pub fn count(&self, k: &str, or: usize) -> usize {
        self.number(k).map_or(or, |x| x.max(0.0) as usize)
    }

    pub fn flag(&self, k: &str, or: bool) -> bool {
        match self.get(k) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
            _ => or,
        }
    }

    /// Een lijst; één los ding telt als een lijst van één.
    pub fn list(&self, k: &str) -> Vec<Value> {
        match self.get(k) {
            Some(Value::Array(l)) => l.clone(),
            Some(v) => vec![v.clone()],
            None => Vec::new(),
        }
    }

    pub fn texts(&self, k: &str) -> Vec<String> {
        self.list(k).iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).collect()
    }
}

/// Eén uit een lijst met namen kiezen, zonder op hoofdletters te letten.
pub fn choose<T: Copy>(what: &str, given: &str, all: &[(&str, T)]) -> anyhow::Result<T> {
    all.iter()
        .find(|x| x.0.eq_ignore_ascii_case(given.trim()))
        .map(|x| x.1)
        .with_context(|| format!("unknown {what} '{given}'. Choose one of: {}", all.iter().map(|x| x.0).collect::<Vec<_>>().join(", ")))
}

pub struct State {
    pub env: Arc<Env>,
    /// Plaatjes meesturen (uit voor modellen die niet kunnen kijken).
    pub pictures: bool,
    pub jobs: Jobs,
    pub window: Mutex<Option<window::Window>>,
    /// Eén schrijver tegelijk, ook als er op de achtergrond iets loopt.
    writing: Mutex<()>,
    notes: Mutex<Vec<String>>,
    lights: Mutex<Option<(u64, Arc<Vec<ProjectLight>>)>>,
}

impl State {
    pub fn new(env: Arc<Env>, pictures: bool) -> Self {
        Self { env, pictures, jobs: Jobs::default(), window: Mutex::default(), writing: Mutex::default(), notes: Mutex::default(), lights: Mutex::default() }
    }

    /// Vóór elke wijziging: het venster van de AI dicht (dat zou zijn eigen versie eroverheen
    /// bewaren) en de bestanden onthouden voor `undo`.
    pub fn write(&self, label: &str, files: &[PathBuf]) -> anyhow::Result<MutexGuard<'_, ()>> {
        if window::close(self) {
            self.note("The app window was closed first, because it would overwrite this change. Use window_open to look at the result.");
        } else if window::someone_else_has_it() {
            bail!("another AI chat has the PadPlay AI window open. Close that window first");
        }
        let g = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        if !files.is_empty() {
            self.env.remember(label, files)?;
        }
        Ok(g)
    }

    /// Iets wat onder het antwoord moet staan.
    pub fn note(&self, t: impl Into<String>) {
        self.notes.lock().unwrap_or_else(|e| e.into_inner()).push(t.into());
    }

    /// De lichten uit alle projecten (de eerste keer duurt dat even).
    pub fn project_lights(&self) -> Arc<Vec<ProjectLight>> {
        let mut g = self.lights.lock().unwrap_or_else(|e| e.into_inner());
        let now = crate::project::store::generation();
        if let Some((at, l)) = &*g
            && *at == now
        {
            return l.clone();
        }
        let l = Arc::new(light_presets::collect_library());
        *g = Some((now, l.clone()));
        l
    }

    pub fn forget_lights(&self) {
        *self.lights.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn stop(&self) {
        self.jobs.stop_all();
        window::close(self);
    }
}

type Run = fn(&Arc<State>, &Args) -> anyhow::Result<Out>;

struct Tool {
    name: &'static str,
    about: &'static str,
    /// Verandert niets.
    reads: bool,
    /// Kan iets weghalen.
    removes: bool,
    /// Kan lang duren: loopt als taak op de achtergrond.
    slow: bool,
    /// Heeft ook de projecten en losse sporen nodig.
    big: bool,
    props: Value,
    must: &'static [&'static str],
    run: Run,
}

fn t(about: &str) -> Value {
    json!({"type": "string", "description": about})
}

fn n(about: &str) -> Value {
    json!({"type": "number", "description": about})
}

fn b(about: &str) -> Value {
    json!({"type": "boolean", "description": about})
}

fn e(about: &str, of: &[&str]) -> Value {
    json!({"type": "string", "description": about, "enum": of})
}

fn l(about: &str, of: &str) -> Value {
    json!({"type": "array", "description": about, "items": {"type": of}})
}

const SONG: &str = "Song id from find_songs, or (part of) the title";
const COVER: &str = "Cover number or name (see get_song). Default: the active cover";
const LIGHT: &str = "A light from find_lights, for example b120, own:My light, fav:Combo, draw:12 or project:34";
const LAYERS: &str = "Your own design: a list of 1 to 12 layers. Each layer can start from an existing light and change fields, for example [{\"from\":\"b120\",\"color\":\"#ff0080\",\"speed\":1.5}], or start empty: [{\"shape\":\"Ripple\",\"color\":\"#00ff88\"}]. See guide topic lights";

fn all() -> &'static [Tool] {
    static ALL: OnceLock<Vec<Tool>> = OnceLock::new();
    ALL.get_or_init(|| {
        let tool = |name, about, props, must, run: Run| Tool { name, about, reads: false, removes: false, slow: false, big: false, props, must, run };
        let read = |name, about, props, must, run: Run| Tool { reads: true, ..tool(name, about, props, must, run) };
        vec![
            read("guide", "How PadPlay works and how to use these tools. Read topic 'start' before your first task, and the topic of what you are going to do.", json!({"topic": e("What to read", guide::TOPICS)}), &[], |_, a| guide::read(a)),
            Tool { big: true, ..read("overview", "Everything the user has at a glance: songs, covers, projects, loops, sample boards, own lights, and what is still running.", json!({}), &[], |s, _| data::overview(s)) },
            read(
                "find_songs",
                "Search the user's songs. Without a query it lists them all.",
                json!({"query": t("Words from title, artist or file name"), "only_with_covers": b("Only songs that already have a cover"), "limit": n("At most this many (default 25)"), "offset": n("Skip this many")}),
                &[],
                |_, a| covers::find_songs(a),
            ),
            Tool {
                slow: true,
                ..read("get_song", "Everything about one song: tempo, key, sections with times, its covers, and whether drums/bass/vocals are split.", json!({"song": t(SONG)}), &["song"], |_, a| covers::get_song(a))
            },
            read(
                "get_cover",
                "What is in a cover: every pad with its color, light and the moments it plays. A cover is a song cut into pieces that the user plays on the Launchpad.",
                json!({"song": t(SONG), "cover": t(COVER), "page": n("Page 1 to 8 (default 1)"), "timeline": b("Also list the presses in playing order"), "from": n("Timeline from this second"), "to": n("Timeline until this second")}),
                &["song"],
                |s, a| covers::get_cover(s, a),
            ),
            Tool {
                slow: true,
                ..tool(
                    "new_cover",
                    "Make a new playable cover of a song, automatically cut on the beat, with lights. Existing covers stay.",
                    json!({
                        "song": t(SONG), "name": t("Name for the cover"),
                        "difficulty": e("Easy = 1 bar per press, Normal = half a bar, Hard = 1 beat, Expert = beats and accents", &["Easy", "Normal", "Hard", "Expert"]),
                        "layout": e("How the pads are laid out", &["Patterns", "Halves", "Rows", "Scatter"]),
                        "mood": e("Automatic light show (default Lively). None = no lights", &["Calm", "Lively", "Party", "None"]),
                        "colors": e("Colors of the light show", covers::SCHEMES),
                        "empty": b("Only cut the song; put nothing on the pads yet")
                    }),
                    &["song"],
                    |s, a| covers::new_cover(s, a),
                )
            },
            Tool {
                slow: true,
                ..tool(
                    "edit_cover",
                    "Change a cover with one or more actions, applied in order. Actions: \
{\"do\":\"light\",\"pads\":[\"r1c1\"] or \"all\",\"light\":\"b120\"} (or \"layers\", optional \"color\", \"order\", \"add\":true to keep the old layers, \"press\":2 for only the 2nd press); \
{\"do\":\"clear_light\",\"pads\":\"all\"}; {\"do\":\"color\",\"pads\":[\"r1c1\"],\"color\":\"#ff0000\"}; {\"do\":\"color_theme\",\"colors\":[\"#ff0000\",\"#0000ff\"]}; \
{\"do\":\"auto_lights\",\"mood\":\"Party\",\"colors\":\"Neon\"}; {\"do\":\"edge\",\"buttons\":[\"top1\"] or \"all\",\"look\":\"Oceaan\" or \"none\"}; {\"do\":\"spill\",\"on\":true}; \
{\"do\":\"move\",\"pad\":\"r1c1\",\"to\":\"r2c3\",\"to_page\":1}; {\"do\":\"shuffle\"}; {\"do\":\"part\",\"from\":30,\"to\":60} or {\"do\":\"part\",\"whole\":true}; \
{\"do\":\"split\",\"at\":12.5}; {\"do\":\"merge\",\"at\":12.5}. Pads are on page 1 unless you add \"page\".",
                    json!({"song": t(SONG), "cover": t(COVER), "actions": l("The actions, in order", "object")}),
                    &["song", "actions"],
                    |s, a| covers::edit(s, a),
                )
            },
            Tool {
                removes: true,
                ..tool(
                    "manage_covers",
                    "Rename, copy, activate, delete or restore a cover. Deleted covers go to a trash can.",
                    json!({"song": t(SONG), "cover": t(COVER), "action": e("What to do", &["rename", "duplicate", "activate", "delete", "restore"]), "name": t("New name, for rename")}),
                    &["song", "action"],
                    |s, a| covers::manage(s, a),
                )
            },
            Tool {
                slow: true,
                ..read(
                    "preview_cover",
                    "See what a cover looks like when it is played perfectly: measurements, frames as letters and a picture strip.",
                    json!({"song": t(SONG), "cover": t(COVER), "from": n("Start second (default: first press)"), "seconds": n("How long, 1 to 30 (default 8)"), "picture": b("Add a picture (default true)")}),
                    &["song"],
                    |s, a| covers::preview(s, a),
                )
            },
            Tool {
                slow: true,
                big: true,
                ..tool(
                    "add_drums",
                    "Put drums on the pads of a cover. mode 'own': the user plays the kick/snare/hi-hat of the song themselves, the rest of the song keeps playing. mode 'kit': a 4x4 drum kit in a corner. mode 'remove': take the drums off.",
                    json!({"song": t(SONG), "cover": t(COVER), "mode": e("Which drums", &["own", "kit", "remove"]), "drums": json!({"type":"array","description":"For own: which drums","items":{"type":"string","enum":["Kick","Snare","HiHat","Perc"]}}), "zone": e("For kit: where", &["BottomLeft", "BottomRight", "LeftHalf", "RightHalf"])}),
                    &["song", "mode"],
                    |s, a| covers::add_drums(s, a),
                )
            },
            Tool {
                slow: true,
                ..read(
                    "find_lights",
                    "Search all light effects: about 10,000 built-in ones, the user's own, and lights from imported projects. Names are Dutch; simple English words work too (rainbow, fire, wave, ring, heart).",
                    json!({"query": t("Words, for example 'regenboog golf' or 'blue ring'"), "category": t("Only this category; see guide topic lights"), "source": e("Where to search (default all = builtin + own)", &["all", "builtin", "own", "projects"]), "limit": n("At most this many (default 20)"), "offset": n("Skip this many")}),
                    &[],
                    |s, a| {
                        if a.text("source").as_deref() == Some("projects") {
                            s.wait(Stage::All)?;
                        }
                        lights::find(s, a)
                    },
                )
            },
            Tool {
                slow: true,
                ..read(
                    "preview_light",
                    "Look at a light effect and check it: how long it lasts, how bright it is, how many pads light up, whether it flashes too much, frames as letters and a picture strip. Use it to test your own design before saving.",
                    json!({"light": t(LIGHT), "layers": l(LAYERS, "object"), "order": e("Layers at the same time or one after another", &["together", "sequential"]), "color": t("Use this color"), "pad": t("Pad that is pressed, like r5c4"), "details": b("Also show every field of the layers, to copy and change"), "picture": b("Add a picture (default true)")}),
                    &[],
                    |s, a| lights::preview(s, a),
                )
            },
            tool(
                "save_light",
                "Save your own light effect under a name, so it can be used on pads. Preview it first.",
                json!({"name": t("Name"), "light": t(LIGHT), "layers": l(LAYERS, "object"), "order": e("Layers at the same time or one after another", &["together", "sequential"]), "color": t("Use this color"), "replace": b("Overwrite a light with the same name"), "picture": b("Add a picture (default true)")}),
                &["name"],
                |s, a| lights::save(s, a),
            ),
            tool(
                "draw_light",
                "Draw a light effect frame by frame and save it. Each frame has 8 rows of 8 letters: . off, R red, O orange, Y yellow, G green, C cyan, B blue, P purple, M pink, W white, small letter = dim.",
                json!({
                    "name": t("Name"),
                    "frames": json!({"type":"array","description":"1 to 256 frames, for example [{\"ms\":100,\"rows\":[\"........\",\"...RR...\",\"..R..R..\",\".R....R.\",\".R....R.\",\"..R..R..\",\"...RR...\",\"........\"]}]. Optional per frame: top and right (8 letters each) and logo (1 letter) for the edge buttons","items":{"type":"object","properties":{"ms":{"type":"number"},"rows":{"type":"array","items":{"type":"string"}},"top":{"type":"string"},"right":{"type":"string"},"logo":{"type":"string"}},"required":["rows"]}}),
                    "palette": json!({"type":"object","description":"Extra letters with their color, for example {\"a\":\"#12ff80\"}"}),
                    "smooth": b("Fade from frame to frame"),
                    "from_pad": b("The drawing moves along with the pad that is pressed"),
                    "anchor": t("With from_pad: the pad in the drawing that lands on the pressed pad (default r4c4)"),
                    "update": t("Replace this drawing, like draw:123"),
                    "picture": b("Add a picture (default true)")
                }),
                &["name", "frames"],
                |s, a| lights::draw(s, a),
            ),
            Tool { removes: true, ..tool("delete_light", "Delete one of the own lights (own:, fav: or draw:). Undo brings it back.", json!({"light": t("The light, like own:My light")}), &["light"], |s, a| lights::delete(s, a)) },
            Tool {
                big: true,
                ..read("find_sounds", "Search instruments, drum sounds with their names for beats, and sample boards for the Looper.", json!({"query": t("Words, for example piano, bass, 808 or strings"), "limit": n("At most this many (default 40)")}), &[], |_, a| music::find_sounds(a))
            },
            read("get_session", "Look at Looper sessions (own beats and mixes). Without a session it lists them all.", json!({"session": t("Session id or name")}), &[], |_, a| music::get_session(a)),
            Tool {
                slow: true,
                big: true,
                ..tool(
                    "edit_session",
                    "Make or change a Looper session: drum beats, melodies and songs on tracks. Give a new name to make one. Actions, in order: \
{\"do\":\"tempo\",\"bpm\":128}; {\"do\":\"key\",\"key\":\"A minor\"}; {\"do\":\"add_track\",\"name\":\"Lead\",\"sound\":\"Lead\"}; \
{\"do\":\"beat\",\"track\":\"Drums\",\"bar\":1,\"bars\":4,\"steps\":{\"kick\":\"x...x...x...x...\",\"clap\":\"....x.......x...\",\"hat\":\"x.x.x.x.x.x.x.x.\"}} (16 steps = 1 bar, X = accent); \
{\"do\":\"notes\",\"track\":\"Bas\",\"bar\":1,\"bars\":4,\"pattern_bars\":1,\"notes\":[{\"note\":\"C2\",\"at\":0,\"length\":0.5}]} (at and length in beats); \
{\"do\":\"song\",\"song\":\"title\",\"parts\":[\"Drums\",\"Vocals\"],\"bar\":1,\"bars\":16,\"from_bar\":1}; \
{\"do\":\"track\",\"track\":\"Bas\",\"volume\":0.8,\"mute\":false,\"solo\":false,\"pan\":0,\"reverb\":0.2,\"delay\":0,\"drive\":0,\"sound\":\"Bass808\"}; \
{\"do\":\"remove_clip\",\"clip\":12}; {\"do\":\"remove_track\",\"track\":\"Lead\"}; {\"do\":\"rename\",\"name\":\"New name\"}. \
Use \"slot\":1 to 6 instead of \"bar\" to put a beat or notes in a loop slot on the Launchpad.",
                    json!({"session": t("Session id or name, or a new name"), "actions": l("The actions, in order", "object")}),
                    &["session", "actions"],
                    |s, a| music::edit_session(s, a),
                )
            },
            Tool {
                slow: true,
                big: true,
                ..read(
                    "rhythm",
                    "Read the beat of a song: which drum falls on which step, which bars are the same, how it feels and how the song is built. Use this before you work with drums or samples.",
                    json!({"song": t(SONG), "section": t("Only this part, like Refrein"), "from_bar": n("Or from this bar (1 = first)"), "bars": n("How many bars (default 4)")}),
                    &["song"],
                    |_, a| music::beat(a),
                )
            },
            Tool {
                slow: true,
                big: true,
                removes: true,
                ..tool(
                    "samples",
                    "Sample boards: pads that each play a piece of a song. list, get, cut a split song or a piece of it into sounds on the pads (from_song: choose sounds, piece, area), set or remove one pad, or delete a board.",
                    json!({"action": e("What to do", &["list", "get", "from_song", "set_pad", "remove_pad", "rename", "delete"]), "board": t("Board id or name"), "name": t("Name for the board or the pad"), "song": t(SONG), "pad": t("Pad like r1c1"), "start": n("Start second in the song"), "end": n("End second in the song"), "part": e("Only this part of a split song", &["Drums", "Bass", "Vocals", "Rest"]), "section": t("from_song: only this part of the song, like Refrein"), "from_bar": n("from_song: or from this bar (1 = first)"), "bars": n("from_song: how many bars (default 4)"), "sounds": l("from_song: Drums, Kick, Snare, HiHat, Perc, Beat, Bass, Melody, Vocals (default all)", "string"), "cut": e("from_song: Sounds = every different sound once, Order = the piece in equal blocks to play from top-left to bottom-right", &["Sounds", "Order"]), "area": e("from_song: where on the Launchpad", &["Whole", "Left", "Right", "Bottom", "Top"]), "mode": e("How the pad plays", &["Once", "Hold", "Loop"]), "color": t("Pad color"), "pitch": n("Semitones up or down"), "reverse": b("Play backwards")}),
                    &["action"],
                    |s, a| music::samples(s, a),
                )
            },
            Tool {
                slow: true,
                big: true,
                ..tool(
                    "projects",
                    "Imported Launchpad projects (Ableton, Apollo, UniPack). list or search them, get the details of one, or import a file that the user gives you.",
                    json!({"action": e("What to do", &["list", "get", "import"]), "query": t("Words to search for"), "project": t("Project id or title"), "file": t("Full path of the file or folder to import")}),
                    &["action"],
                    |s, a| music::projects(s, a),
                )
            },
            Tool {
                big: true,
                ..tool("split_song", "Split a song into drums, bass, vocals and the rest with the built-in AI (about a minute, on this computer). Needs the component Split; see install_component.", json!({"song": t(SONG)}), &["song"], |s, a| music::split(s, a))
            },
            Tool {
                big: true,
                ..tool(
                    "install_component",
                    "Show or download the optional components: Split (AI that takes songs apart) and Instruments (piano, strings, real drum kits). This downloads from the internet, so ask the user first and only then use user_agreed: true.",
                    json!({"component": e("Which one; leave out to see what is installed", &["Split", "Instruments"]), "user_agreed": b("The user said yes to this download")}),
                    &[],
                    |s, a| music::install(s, a),
                )
            },
            Tool {
                big: true,
                ..tool(
                    "export",
                    "Make a file for the user: a video of a cover (cover_video), a cover with its song to share (cover_file), or a Looper session as sound (session_audio). Files go to the folder 'voor-jou'.",
                    json!({"what": e("What to make", &["cover_video", "cover_file", "session_audio"]), "song": t(SONG), "cover": t(COVER), "session": t("Session id or name"), "from": n("Video from this second"), "to": n("Video until this second"), "format": e("Video shape", &["Portrait", "Square", "Wide"]), "title": b("Show the title in the video (default true)")}),
                    &["what"],
                    |s, a| music::export(s, a),
                )
            },
            tool(
                "share",
                "Give something you made to the user. It appears in their own PadPlay under Instellingen > AI, where they can take it over with one click. This is the only way your work reaches their own PadPlay.",
                json!({"what": e("What to share", &["light", "cover", "session", "board"]), "light": t("For light: own:…, fav:… or draw:…"), "song": t(SONG), "cover": t(COVER), "session": t("Session id or name"), "board": t("Board id or name")}),
                &["what"],
                |s, a| gifts::share(s, a),
            ),
            Tool {
                big: true,
                ..read(
                    "read_data",
                    "Read any data of PadPlay in full detail, when the other tools do not show it. what: config, library, scores, cover, analysis, session, board or project.",
                    json!({"what": e("Which data", data::KINDS), "song": t(SONG), "cover": t(COVER), "id": t("Id or name of the session, board or project"), "path": t("Only this part, like /groups/3/lights"), "offset": n("Skip this many items of a list"), "limit": n("At most this many items of a list (default 50)")}),
                    &["what"],
                    |s, a| data::read(s, a),
                )
            },
            tool(
                "change_data",
                "Change any field of the config, a cover, a session or a board, for things the other tools cannot do. Read it first with read_data. Example edits: [{\"op\":\"set\",\"path\":\"/groups/3/color\",\"value\":\"#ff0000\"}].",
                json!({"what": e("Which data", &["config", "cover", "session", "board"]), "song": t(SONG), "cover": t(COVER), "id": t("Id or name of the session or board"), "edits": l("Each edit: op (set, insert or remove), path, value", "object")}),
                &["what", "edits"],
                |s, a| data::change(s, a),
            ),
            Tool { removes: true, ..tool("undo", "Take back your last change. Use it more than once to go further back.", json!({"list": b("Only show what can be undone")}), &[], |s, a| data::undo(s, a)) },
            Tool {
                removes: true,
                ..tool(
                    "environment",
                    "Your own copy of the user's PadPlay. status: where it is and what was copied. refresh: bring in what the user changed. reset: throw away all your own changes and copy everything again (only when the user asks).",
                    json!({"action": e("What to do", &["status", "refresh", "reset"]), "user_agreed": b("For reset: the user said yes")}),
                    &["action"],
                    data::environment,
                )
            },
            tool("job", "Wait for, check or stop something that takes long.", json!({"id": n("Job number; leave out to see everything that is running"), "stop": b("Stop it")}), &[], |s, a| data::job(s, a)),
            Tool {
                big: true,
                ..tool(
                    "window_open",
                    "Open your own PadPlay window, to see and do everything the user can, also things without a tool. It uses your own copy, never the user's. Answers with the text on the screen and a picture.",
                    json!({"sound": b("Play sound through the speakers (default false; only if the user wants to hear it)"), "width": n("Width (default 1280)"), "height": n("Height (default 820)"), "picture": b("Add a picture (default true)")}),
                    &[],
                    |s, a| window::open(s, a),
                )
            },
            read("window_look", "What is on the screen of your PadPlay window now: all text with its position, the simulated Launchpad and a picture.", json!({"picture": b("Add a picture (default true)")}), &[], |s, a| window::look(s, a)),
            tool(
                "window_do",
                "Use your PadPlay window like a person. Steps, in order: {\"click\":\"Bibliotheek\"} (text on the screen) or {\"click\":[640,400]}, with \"nth\":2 when the text is there more often; {\"double_click\":…}; {\"right_click\":…}; {\"type\":\"text\"}; {\"key\":\"Ctrl+Z\"}; {\"scroll\":-300,\"at\":[640,400]}; {\"drag\":[[100,200],[300,200]]}; {\"pad\":\"r1c1\",\"seconds\":0.3} (press a Launchpad pad); {\"files\":[\"C:\\\\path\\\\file.zip\"]} (before clicking a button that asks for a file); {\"wait\":1}.",
                json!({"steps": l("The steps, in order", "object"), "picture": b("Add a picture (default true)")}),
                &["steps"],
                |s, a| window::act(s, a),
            ),
            tool("window_close", "Close your PadPlay window.", json!({}), &[], |s, _| Ok(Out::text(if window::close(s) { "The window is closed." } else { "There was no window open." }))),
        ]
    })
}

pub fn list() -> Vec<Value> {
    all()
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.about,
                "inputSchema": {"type": "object", "properties": t.props, "required": t.must, "additionalProperties": false},
                "annotations": {"readOnlyHint": t.reads, "destructiveHint": t.removes, "openWorldHint": t.name == "install_component"}
            })
        })
        .collect()
}

impl State {
    /// Wachten tot de eigen kopie zover is.
    pub fn wait(&self, stage: Stage) -> anyhow::Result<()> {
        ensure!(self.env.wait(stage, Duration::from_secs(40)), "the user's data is still being copied to your own environment (the first time this can take a few minutes). Try again in a moment");
        Ok(())
    }
}

/// Nakijken en rechtzetten wat de AI meegaf.
fn prepare(tool: &Tool, given: Option<&Value>) -> anyhow::Result<Args> {
    let mut out = Map::new();
    let empty = Map::new();
    let given = match given {
        Some(Value::Object(o)) => o.clone(),
        None | Some(Value::Null) => empty,
        _ => bail!("arguments must be an object"),
    };
    let props = tool.props.as_object().context("props")?;
    for (k, v) in given {
        // Extra gegevens van het protocol horen niet bij het gereedschap.
        if k == "_meta" || v.is_null() {
            continue;
        }
        let Some(p) = props.get(&k) else { bail!("{} has no argument '{k}'. It takes: {}", tool.name, props.keys().cloned().collect::<Vec<_>>().join(", ")) };
        let v = match (p["type"].as_str(), v) {
            // Een lijst of object dat als tekst kwam.
            (Some("array" | "object"), Value::String(s)) if s.trim_start().starts_with(['[', '{']) => serde_json::from_str(&s).with_context(|| format!("'{k}' is not valid JSON"))?,
            (_, v) => v,
        };
        if let Some(Value::Array(of)) = p.get("enum") {
            let s = v.as_str().unwrap_or_default();
            let Some(good) = of.iter().find(|x| x.as_str().is_some_and(|x| x.eq_ignore_ascii_case(s.trim()))) else {
                bail!("'{k}' must be one of: {}", of.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
            };
            out.insert(k, good.clone());
        } else {
            out.insert(k, v);
        }
    }
    for m in tool.must {
        ensure!(out.contains_key(*m), "'{m}' is missing. {} needs: {}", tool.name, tool.must.join(", "));
    }
    Ok(Args(Value::Object(out)))
}

fn run(st: &Arc<State>, tool: &'static Tool, args: Args) -> anyhow::Result<Out> {
    if tool.name != "guide" {
        st.wait(Stage::Small)?;
    }
    if tool.big {
        st.wait(Stage::All)?;
    }
    if !tool.slow {
        return std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (tool.run)(st, &args)))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("PadPlay ran into an unexpected problem with this. Try it another way")));
    }
    let (mut label, s) = (format!("{} {}", tool.name, args.0), st.clone());
    if label.chars().count() > 160 {
        let tag = crate::util::fnv1a(label.as_bytes());
        label = format!("{}… [{tag:x}]", label.chars().take(120).collect::<String>());
    }
    st.jobs.run(label, move |_| (tool.run)(&s, &args))
}

/// Een aanroep uitvoeren. `Err` = dit gereedschap bestaat niet; al het andere is een gewoon antwoord.
pub fn call(st: &Arc<State>, params: &Value) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str).ok_or((-32602, "the tool name is missing".to_string()))?;
    let tool = all().iter().find(|t| t.name == name).ok_or_else(|| (-32602, format!("Unknown tool: {name}")))?;
    let (mut out, failed) = match prepare(tool, params.get("arguments")).and_then(|a| run(st, tool, a)) {
        Ok(o) => (o, false),
        Err(e) => (Out::text(format!("Error: {e:#}")), true),
    };
    for n in std::mem::take(&mut *st.notes.lock().unwrap_or_else(|e| e.into_inner())) {
        out.text += &format!("\nNote: {n}");
    }
    let mut content = vec![json!({"type": "text", "text": out.text})];
    if st.pictures {
        content.extend(out.pictures.iter().map(|p| json!({"type": "image", "data": base64(p), "mimeType": "image/png"})));
    }
    Ok(json!({"content": content, "isError": failed}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_clear_schema() {
        let list = list();
        let names: std::collections::HashSet<&str> = list.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), list.len());
        for t in all() {
            assert!(t.about.len() > 20 && t.about.len() < 1700, "{}", t.name);
            for m in t.must {
                assert!(t.props.get(m).is_some(), "{} {m}", t.name);
            }
            for (k, p) in t.props.as_object().unwrap() {
                assert!(p["type"].is_string() && p["description"].as_str().is_some_and(|d| !d.is_empty()), "{} {k}", t.name);
            }
            assert!(!(t.reads && t.removes), "{}", t.name);
        }
        // Een klein model moet de hele lijst in één keer kunnen lezen.
        let size = serde_json::to_string(&list).unwrap().len();
        assert!(size < 36_000, "{size}");
    }

    #[test]
    fn sloppy_arguments_are_understood_and_wrong_ones_explained() {
        let find = |n: &str| all().iter().find(|t| t.name == n).unwrap();
        let a = prepare(find("new_cover"), Some(&json!({"song": "x", "difficulty": "hard"}))).unwrap();
        assert_eq!(a.text("difficulty").as_deref(), Some("Hard"));
        let a = prepare(find("edit_cover"), Some(&json!({"song": 12, "actions": "[{\"do\":\"shuffle\"}]"}))).unwrap();
        assert_eq!((a.text("song").as_deref(), a.list("actions").len()), (Some("12"), 1));
        let err = |n: &str, v: Value| prepare(find(n), Some(&v)).err().unwrap().to_string();
        assert!(err("new_cover", json!({"song": "x", "difficulty": "zwaar"})).contains("Easy, Normal"));
        assert!(err("new_cover", json!({"sing": "x"})).contains("It takes:"));
        assert!(err("new_cover", json!({})).contains("'song' is missing"));
    }
}
