//! Namen van vormen, effecten, presets en kleuren in de taal van de app.
//!
//! Overal in de code, in covers en in bestanden staan de Nederlandse namen: die zijn de sleutel.
//! Pas bij het tekenen gaat zo'n naam door [`shown`]. Een samengestelde naam ("Kring · Lava",
//! "Plus, dan rimpeling") wordt deel voor deel vertaald. Namen van de gebruiker zelf gaan hier
//! nooit doorheen.

use super::presets::{Category, Preset};
use super::{LightFx, Shape};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Nederlands → Engels, zonder hoofdletters (behalve waar het Engels die altijd heeft).
#[rustfmt::skip]
const WORDS: &[(&str, &str)] = &[
    // Vormen
    ("gloed", "glow"), ("puls", "pulse"), ("aanhouden", "hold"), ("rimpeling", "ripple"), ("ringen", "rings"), ("explosie", "burst"), ("implosie", "implosion"),
    ("vierkant", "square"), ("ruit", "diamond"), ("plus", "plus"), ("inkomende plus", "incoming plus"), ("kruis naar de pad", "cross to the pad"),
    ("sweep naar het midden", "sweep to the centre"), ("sweep naar hoek", "sweep to a corner"), ("sweep vanaf hoek", "sweep from a corner"), ("accordeon", "accordion"),
    ("ritssluiting", "zipper"), ("zandloper", "hourglass"), ("stuiterstraal", "ricochet"), ("tegelcascade", "tile cascade"), ("armen naar de pad", "arms to the pad"),
    ("kruis", "cross"), ("ster", "star"), ("rij", "row"), ("kolom", "column"), ("laser", "laser"), ("komeet", "comet"), ("sweep", "sweep"), ("splitsen", "split"), ("wipe", "wipe"),
    ("regen", "rain"), ("fonkelen", "sparkle"), ("confetti", "confetti"), ("vuurwerk", "fireworks"), ("meteoren", "meteors"), ("radar", "radar"), ("spiraal", "spiral"),
    ("slang", "snake"), ("randloop", "border run"), ("flits", "flash"), ("stroboscoop", "strobe"), ("strobe", "strobe"), ("dambord", "checkerboard"), ("vullen", "fill"), ("tunnel", "tunnel"),
    ("equalizer", "equaliser"), ("scanner", "scanner"), ("plasma", "plasma"), ("hart", "heart"), ("bliksem", "lightning"), ("windmolen", "pinwheel"), ("hoeken", "corners"),
    ("zigzag", "zigzag"), ("stuiterbal", "bouncing ball"), ("glitch", "glitch"), ("golven", "waves"), ("baan", "orbit"), ("fontein", "fountain"), ("helix", "helix"),
    ("digitale regen", "digital rain"), ("echo", "echo"), ("luiken", "shutters"), ("vlammen", "flames"), ("oplossen", "dissolve"), ("stip", "dot"), ("knipperen", "blink"),
    ("ademen", "breathe"), ("vizier", "crosshair"), ("kader", "frame"), ("smiley", "smiley"), ("muzieknoot", "music note"), ("vinkje", "tick"), ("kroon", "crown"), ("zon", "sun"),
    ("maan", "moon"), ("bloem", "flower"), ("pijl", "arrow"), ("aftellen", "countdown"), ("teller", "counter"), ("letters", "letters"), ("klok", "clock"), ("laden", "loading"),
    ("propeller", "propeller"), ("spot", "spotlight"), ("typemachine", "typewriter"), ("hartslag", "heartbeat"), ("sterrenveld", "starfield"), ("sneeuwvlokken", "snowflakes"),
    ("zeepbellen", "soap bubbles"), ("ruis", "noise"), ("gordijn", "curtain"), ("stapelen", "stack"), ("strepen", "stripes"), ("patroon", "pattern"), ("tekening", "drawing"),
    ("randlicht", "edge lights"),
    // Groepen en soorten
    ("lijnen", "lines"), ("sweeps", "sweeps"), ("deeltjes", "particles"), ("beweging", "motion"), ("hele grid", "full grid"), ("figuren", "shapes"),
    ("cijfers en letters", "numbers and letters"), ("draaien", "turning"), ("vegen", "swipes"), ("paden", "paths"), ("mozaïek", "mosaic"), ("banen", "orbits"),
    ("vuurwerk en vallen", "fireworks and falling"), ("laserlijnen", "laser lines"), ("stroming", "flow"), ("ritme", "rhythm"), ("plaatjes", "pictures"), ("spelletjes", "games"),
    ("vormen & beweging", "shapes & motion"), ("basis", "basic"), ("beide kanten", "both sides"), ("drums", "drums"), ("thema's", "themes"), ("eén knop", "one button"),
    ("iconen", "icons"), ("blijven staan", "stays on"), ("combinaties", "combinations"), ("na elkaar", "one after another"),
    // Kleurverdeling
    ("eén kleur", "one colour"),
    // Richtingen
    ("vanaf de pad", "from the pad"), ("vanaf pad", "from the pad"), ("omhoog", "up"), ("omlaag", "down"), ("naar links", "left"), ("naar rechts", "right"), ("linksboven", "top left"), ("rechtsboven", "top right"),
    ("linksonder", "bottom left"), ("rechtsonder", "bottom right"), ("links en rechts", "left and right"), ("omhoog en omlaag", "up and down"), ("alle kanten", "all directions"),
    ("boven en onder", "top and bottom"), ("diagonaal", "diagonal"), ("horizontaal", "horizontal"), ("verticaal", "vertical"),
    ("van links", "from the left"), ("van rechts", "from the right"), ("van boven", "from above"), ("van onder", "from below"),
    ("diagonaal ↙", "diagonal ↙"), ("diagonaal ↘", "diagonal ↘"), ("diagonaal ↗", "diagonal ↗"), ("diagonaal ↖", "diagonal ↖"),
    // Uitvoeringen
    ("snel", "fast"), ("rustig", "calm"), ("langzaam", "slow"), ("lange staart", "long tail"), ("korte staart", "short tail"), ("twee keer", "twice"), ("daarna uit elkaar", "then apart"),
    ("recht en diagonaal", "straight and diagonal"), ("kleur", "colour"), ("wit", "white"), ("willekeurig", "random"), ("kleurwissel", "colour change"), ("groot", "large"), ("zacht", "soft"),
    ("kort", "short"), ("verloop", "gradient"), ("padkleur", "pad colour"), ("blijft", "stays on"), ("terug", "back"), ("neon", "neon"), ("groen", "green"), ("rood", "red"),
    ("oranje", "orange"), ("geel", "yellow"), ("turquoise", "turquoise"), ("blauw", "blue"), ("paars", "purple"), ("roze", "pink"), ("ijs", "ice"), ("vuur", "fire"),
    // Klassieke presets
    ("korte tik", "short tap"), ("lang aanhouden", "long hold"), ("wit naar kleur", "white to colour"), ("willekeurige kleur", "random colour"), ("schokgolf", "shock wave"),
    ("dubbele ringen", "double rings"), ("zonsondergang-ringen", "sunset rings"), ("verloop-sweep", "gradient sweep"),
    ("oceaangolf", "ocean wave"), ("regenboogvloed", "rainbow flood"), ("regenboog-split", "rainbow split"), ("regenboog-rand", "rainbow border"), ("bellen omhoog", "bubbles up"), ("sneeuw", "snow"), ("sterrenhemel", "starry sky"),
    ("vonken", "sparks"), ("meteorenregen", "meteor shower"), ("draaikolk", "whirlpool"), ("verloop van onder", "gradient from below"), ("hart vullen", "heart fill"), ("kloppend hart", "beating heart"),
    ("kick", "kick"), ("diepe kick", "deep kick"), ("snare", "snare"), ("snare-kruis", "snare cross"), ("clap", "clap"), ("hi-hat", "hi-hat"), ("open hi-hat", "open hi-hat"), ("crash", "crash"),
    ("ride", "ride"), ("tom", "tom"), ("rimshot", "rimshot"), ("shaker", "shaker"), ("808", "808"), ("snel aftellen", "fast countdown"), ("langzaam aftellen", "slow countdown"),
    ("lange wijzer", "long hand"), ("grote laadring", "large loading ring"), ("warp", "warp"), ("sneeuwstorm", "snowstorm"), ("gekleurde ruis", "coloured noise"),
    ("gordijn dicht", "closing curtain"), ("snoepstok", "candy cane"), ("hoge stapel", "high stack"), ("lage stapel", "low stack"),
    ("sweep naar alle vier hoeken", "sweep to all four corners"), ("sweep vanaf alle vier hoeken", "sweep from all four corners"), ("hoeksweep met de klok mee", "corner sweep, clockwise"),
    ("vuurwerkshow", "fireworks show"), ("laserkruis", "laser cross"), ("vier lasers", "four lasers"), ("onweer", "thunderstorm"), ("winternacht", "winter night"),
    ("zonnestralen", "sunbeams"), ("bloemenwei", "flower meadow"), ("kroning", "coronation"), ("goed zo", "well done"), ("vuur en vonken", "fire and sparks"), ("disco", "disco"),
    ("neon-explosie", "neon burst"), ("muziek", "music"), ("golf na golf", "wave after wave"), ("drie flitsen", "three flashes"), ("sweep heen en terug", "sweep there and back"),
    ("rondje lasers", "round of lasers"), ("stapel en flits", "stack and flash"), ("typen en wissen", "type and erase"), ("vinkje na laden", "tick after loading"), ("echo-trap", "echo steps"),
    // Patronen
    ("kring", "circle"), ("wieber", "lozenge"), ("ovaal", "oval"), ("waaier", "fan"), ("roos", "rose"), ("vonkster", "spark star"), ("vlinderdas", "bow tie"), ("kruispunt", "crossroads"),
    ("x-kruis", "X cross"), ("schuine veeg", "slanted swipe"), ("dubbele veeg", "double swipe"), ("pijlpunt", "arrowhead"), ("zaagtand", "sawtooth"), ("golffront", "wavefront"),
    ("trap", "stairs"), ("slalom", "slalom"), ("lift", "lift"), ("slakkenhuis", "snail shell"), ("schuine slinger", "slanted winding"), ("doolhofpad", "maze path"), ("z-sprong", "Z jump"),
    ("paardensprong", "knight's move"), ("weefsel", "weave"), ("driehoekjes", "triangles"), ("kubus", "cube"), ("om en om", "alternating"), ("losse pads", "single pads"), ("vlekken", "blotches"),
    ("dambordkring", "checkered circle"), ("vijfsprong", "quincunx"), ("blokken", "blocks"), ("ritsrijen", "zipper rows"), ("ritskolommen", "zipper columns"), ("kam", "comb"),
    ("vier vakken", "four quarters"), ("vier kringen", "four circles"), ("molentjes", "little windmills"), ("doolhof", "maze"), ("bliksempad", "lightning path"), ("druppels", "drops"),
    ("scherven", "shards"), ("twee bronnen", "two sources"), ("regenbuien", "showers"), ("zijwind", "crosswind"), ("driehoek", "triangle"), ("veelhoek", "polygon"), ("hartgolf", "heart wave"),
    ("lijstjes", "nested frames"), ("renbaan", "racetrack"), ("tandwielen", "cogwheels"), ("domino", "domino"), ("tovervierkant", "magic square"), ("rekenraster", "number grid"),
    ("boog", "arc"), ("zadel", "saddle"), ("hoekwaaier", "corner fan"), ("dubbele spiraal", "double spiral"), ("skyline", "skyline"), ("slinger", "garland"), ("bultjes", "bumps"),
    ("lussen", "loops"), ("planeten", "planets"), ("samenkomst", "gathering"), ("draaiende knal", "spinning bang"), ("stuiterballen", "bouncing balls"), ("biljart", "billiards"),
    ("achtbaan", "roller coaster"), ("kruiper", "crawler"), ("dna", "DNA"), ("slingerrij", "pendulum row"), ("spirograaf", "spirograph"), ("tegenlopers", "counter runners"),
    ("dwaallicht", "will-o'-the-wisp"), ("springpaard", "jumping knight"), ("plons", "splash"), ("sterrenregen", "star shower"), ("vuurpijlen", "rockets"), ("zwerm", "swarm"),
    ("treinen", "trains"), ("liften", "lifts"), ("zigzagstraal", "zigzag beam"), ("pong", "pong"), ("bijen", "bees"), ("bocht naar de pad", "curve to the pad"), ("touwtje", "string"),
    ("wissel", "switch"), ("rotorblad", "rotor blade"), ("draaiend vierkant", "spinning square"), ("draaiende driehoek", "spinning triangle"), ("schaar", "scissors"), ("laserwaaier", "laser fan"),
    ("stuiterlijn", "bouncing line"), ("web", "web"), ("groeiende veelhoek", "growing polygon"), ("klokwijzers", "clock hands"), ("ruitenwisser", "windscreen wiper"), ("laserhek", "laser fence"),
    ("plasmaveld", "plasma field"), ("moiré", "moiré"), ("draaiend dambord", "spinning checkerboard"), ("draaiende strepen", "spinning stripes"), ("caleidoscoop", "kaleidoscope"),
    ("vierkante tunnel", "square tunnel"), ("dartbord", "dartboard"), ("kolk", "vortex"), ("bubbels", "bubbles"), ("trilplaat", "vibrating plate"), ("stippenraster", "dot grid"),
    ("wisselbord", "changing board"), ("vlechtwerk", "wickerwork"), ("vuurzee", "sea of fire"), ("waterlijn", "waterline"), ("geluidsbalken", "sound bars"), ("middenbalken", "centre bars"),
    ("noorderlicht", "northern lights"), ("regenplassen", "puddles"), ("storing", "interference"), ("radarblips", "radar blips"), ("hartklop", "heart throb"), ("wolken", "clouds"),
    ("lavalamp", "lava lamp"), ("lint", "ribbon"), ("jaloezie", "blinds"), ("windmolenveld", "windmill field"), ("lopende band", "conveyor belt"), ("streepjescode", "barcode"),
    ("beatblokken", "beat blocks"), ("stappenteller", "step counter"), ("dansvloer", "dance floor"), ("levende cellen", "living cells"), ("kleurstrijd", "colour battle"),
    ("vallende blokken", "falling blocks"), ("zandbak", "sandbox"), ("slangenspel", "snake game"), ("ruimteschip", "spaceship"), ("kristal", "crystal"), ("mier", "ant"), ("celregels", "cell rules"),
    ("bosbrand", "forest fire"), ("sorteren", "sorting"), ("rimpelbad", "ripple pool"), ("veroveren", "conquest"), ("lichtknoppen", "light buttons"), ("plaatje", "picture"), ("simulatie", "simulation"),
    // Plaatjes
    ("doodshoofd", "skull"), ("spook", "ghost"), ("krabmonster", "crab monster"), ("inktmonster", "squid monster"), ("happer", "chomper"), ("happer dicht", "chomper, closed"), ("lach", "smile"),
    ("sip", "sad face"), ("kat", "cat"), ("vis", "fish"), ("vlinder", "butterfly"), ("boom", "tree"), ("huis", "house"), ("raket", "rocket"), ("paraplu", "umbrella"), ("diamant", "gem"),
    ("anker", "anchor"), ("oog", "eye"), ("schicht", "bolt"), ("paddenstoel", "mushroom"), ("sleutel", "key"), ("beker", "cup"), ("auto", "car"), ("vliegtuig", "aeroplane"),
    ("sneeuwvlok", "snowflake"), ("blad", "leaf"), ("vijfster", "five-pointed star"), ("bom", "bomb"), ("kroontje", "tiara"), ("dubbele noot", "double note"), ("koptelefoon", "headphones"),
    ("luidspreker", "loudspeaker"), ("afspelen", "play"), ("pauze", "pause"), ("camera", "camera"), ("slot", "padlock"), ("vlag", "flag"), ("zwaard", "sword"), ("schild", "shield"),
    ("appel", "apple"), ("kersen", "cherries"), ("cactus", "cactus"), ("halve maan", "crescent"), ("zonnetje", "little sun"), ("wolk", "cloud"), ("druppel", "drop"), ("vlam", "flame"),
    ("pootafdruk", "paw print"), ("hond", "dog"), ("eend", "duck"), ("robot", "robot"), ("alien", "alien"), ("hand", "hand"), ("vraagteken", "question mark"),
    ("uitroepteken", "exclamation mark"), ("dobbelsteen", "dice"), ("yin en yang", "yin and yang"), ("krul", "curl"), ("boot", "boat"), ("muis", "mouse pointer"), ("postzegel", "postage stamp"),
    // Kleurensets
    ("lava", "lava"), ("oceaan", "ocean"), ("jungle", "jungle"), ("zonsondergang", "sunset"), ("ijskristal", "ice crystal"), ("snoep", "candy"), ("giftig", "toxic"), ("goud", "gold"),
    ("middernacht", "midnight"), ("watermeloen", "watermelon"), ("koraal", "coral"), ("elektrisch", "electric"), ("kersenbloesem", "cherry blossom"), ("vuurvlieg", "firefly"),
    ("rood en blauw", "red and blue"), ("groen en paars", "green and purple"), ("oranje en turquoise", "orange and turquoise"), ("geel en roze", "yellow and pink"), ("wit en rood", "white and red"),
    ("wit en blauw", "white and blue"), ("wit en groen", "white and green"), ("wit en paars", "white and purple"), ("regenboog", "rainbow"), ("pastel", "pastel"), ("vuurwerkmix", "firework mix"),
    ("carnaval", "carnival"), ("retro", "retro"), ("arcade", "arcade"), ("matrix", "matrix"), ("bloedmaan", "blood moon"), ("violet", "violet"), ("limoen", "lime"), ("perzik", "peach"),
    ("frambozen", "raspberry"), ("saffier", "sapphire"), ("smaragd", "emerald"), ("robijn", "ruby"), ("amber", "amber"), ("koper", "copper"), ("zilver", "silver"), ("tropisch", "tropical"),
    ("lagune", "lagoon"), ("poollicht", "polar lights"), ("galaxie", "galaxy"), ("duivels", "devilish"), ("mint", "mint"), ("kauwgom", "bubble gum"), ("avondblauw", "evening blue"),
    ("zeewier", "seaweed"), ("plutonium", "plutonium"), ("politie", "police"), ("bosbes", "blueberry"), ("citroen", "lemon"), ("sinaasappel", "tangerine"), ("aardbei", "strawberry"),
    ("pauw", "peacock"), ("flamingo", "flamingo"), ("dolfijn", "dolphin"), ("kampvuur", "campfire"), ("bliksemnacht", "lightning night"), ("discokoel", "disco cool"), ("discowarm", "disco warm"),
    ("synthwave", "synthwave"), ("cyber", "cyber"), ("hologram", "hologram"), ("kerst", "Christmas"), ("halloween", "Halloween"), ("lente", "spring"), ("herfst", "autumn"), ("winterzon", "winter sun"),
    ("zomer", "summer"), ("rozentuin", "rose garden"), ("grasveld", "meadow"), ("koningsblauw", "royal blue"), ("inkt", "ink"), ("nacht", "night"), ("bos", "forest"), ("kers", "cherry"),
    ("regenboogstroom", "rainbow flow"), ("standaard", "standard"), ("kleuren van de cover", "colours of the cover"),
    // Randlicht
    ("op de tel", "on the beat"), ("op de maat", "on the bar"), ("kleur per tel", "colour per beat"), ("golf", "wave"), ("looplicht", "chase"),
    ("volume", "volume"), ("kleur van het deel", "colour of the part"), ("bij indrukken", "on press"),
    ("sterren", "stars"), ("zacht wit", "soft white"), ("warm wit", "warm white"), ("ijsblauw", "ice blue"), ("verloop blauw-roze", "blue-pink gradient"),
    ("verloop groen-blauw", "green-blue gradient"), ("verloop vuur", "fire gradient"), ("langzaam ademen", "slow breathing"), ("aurora", "aurora"), ("neon-stroom", "neon flow"),
    ("dubbel tempo", "double time"), ("halve tel", "half time"), ("verkeerslicht", "traffic light"), ("kleur per tel zacht", "colour per beat, soft"), ("feest", "party"), ("ambulance", "ambulance"),
    ("deel, rustig", "part, calm"), ("deel, hard kloppend", "part, strong pulse"), ("snel looplicht", "fast chase"), ("vuurvliegjes", "fireflies"), ("wisselend", "changing"),
    ("lang", "long"), ("met gloed", "with glow"),
    ("mijn presets", "my presets"), ("mijn tekeningen", "my drawings"), ("op de muziek", "with the music"), ("bewegend", "moving"), ("uit projecten", "from projects"),
    ("van andere pads", "from other pads"), ("randlicht uit projecten", "edge lights from projects"), ("favorieten", "favourites"), ("basisvormen", "basic shapes"),
    // Delen van een liedje
    ("intro", "intro"), ("couplet", "verse"), ("refrein", "chorus"), ("brug", "bridge"), ("drop", "drop"), ("outro", "outro"),
    // Alleen om op te zoeken
    ("naar", "to"), ("buiten", "outward"), ("binnen", "inward"), ("heen", "there"), ("achter", "behind"), ("stappen", "steps"), ("twee", "two"), ("kanten", "sides"), ("leeglopen", "drain"),
    ("verdwijnen", "vanish"), ("versnellen", "accelerate"), ("stuiteren", "bounce"), ("bewegende", "moving"), ("stippen", "dots"), ("staart", "tail"), ("doorlopend", "continuous"),
    ("icoon", "icon"), ("spel", "game"), ("hoeksweep", "corner sweep"), ("klassiek", "classic"),
];

/// Woorden vooraan die in veel namen terugkomen: "Snelle rimpeling", "Regenboog-ster", "Pijl omhoog".
#[rustfmt::skip]
const STARTS: &[(&str, &str)] = &[
    ("snelle ", "fast "), ("snel ", "fast "), ("trage ", "slow "), ("zachte ", "soft "), ("dikke ", "thick "), ("grote ", "large "), ("brede ", "wide "), ("wijde ", "wide "), ("lange ", "long "),
    ("hoge ", "high "), ("witte ", "white "), ("roze ", "pink "), ("blauwe ", "blue "), ("zware ", "heavy "), ("regenboog-", "rainbow "), ("neon-", "neon "), ("padkleur en ", "pad colour and "),
    ("sweep naar hoek ", "sweep to the "), ("sweep vanaf hoek ", "sweep from the "), ("ademend ", "breathing "), ("op de tel ", "on the beat, "), ("op de maat ", "on the bar, "),
    ("knipper ", "blink "), ("volume ", "volume "), ("golf ", "wave "), ("looplicht ", "chase "), ("twinkel ", "twinkle "), ("indrukken ", "press "), ("pijl ", "arrow "), ("laser ", "laser "),
    ("sweep ", "sweep "), ("strepen ", "stripes "), ("scanner ", "scanner "), ("splitsen ", "split "), ("wipe ", "wipe "), ("plus ", "plus "), ("dan ", "then "),
];

fn word(lower: &str) -> Option<&'static str> {
    static MAP: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    MAP.get_or_init(|| WORDS.iter().copied().collect()).get(lower).copied()
}

/// De Engelse naam in kleine letters; `None` als een deel van de naam onbekend is.
fn lower_english(name: &str) -> Option<String> {
    if let Some(w) = word(name) {
        return Some(w.to_owned());
    }
    for sep in [" · ", " + ", ", "] {
        if name.contains(sep) {
            return name.split(sep).map(lower_english).collect::<Option<Vec<_>>>().map(|p| p.join(sep));
        }
    }
    if let Some((base, extra)) = name.strip_suffix(')').and_then(|n| n.split_once(" (")) {
        return Some(format!("{} ({})", lower_english(base)?, lower_english(extra)?));
    }
    STARTS.iter().find_map(|(nl, en)| Some(format!("{en}{}", lower_english(name.strip_prefix(nl)?)?)))
}

/// Eerste letter een hoofdletter.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// De Engelse naam, met een hoofdletter vooraan elk deel waar het Nederlands die ook heeft.
fn english(name: &str) -> Option<String> {
    let parts: Option<Vec<String>> = name
        .split(" · ")
        .map(|p| {
            let en = lower_english(&p.to_lowercase())?;
            Some(if p.starts_with(char::is_uppercase) { capital(&en) } else { en })
        })
        .collect();
    parts.map(|p| p.join(" · "))
}

/// Een ingebouwde naam in de taal van de app. Een onbekende naam blijft zoals hij is.
pub fn shown(name: &str) -> Cow<'_, str> {
    if !crate::i18n::english() {
        return Cow::Borrowed(name);
    }
    english(name).map_or(Cow::Borrowed(name), Cow::Owned)
}

/// De naam van een deel van het liedje ("Refrein", "Deel B").
pub fn section(name: &str) -> Cow<'_, str> {
    match name.strip_prefix("Deel ") {
        Some(rest) if crate::i18n::english() => Cow::Owned(format!("Part {rest}")),
        _ => shown(name),
    }
}

/// Het plaatje "Klok" is een kerkklok, de vorm "Klok" heeft wijzers.
fn bell(fx: &LightFx, name: &str) -> bool {
    fx.shape == Shape::Pattern && name.split(" · ").next() == Some("Klok")
}

/// De naam van een vorm of patroon.
pub fn shape(fx: &LightFx) -> Cow<'static, str> {
    let name = fx.shape_name();
    if crate::i18n::english() && bell(fx, name) { Cow::Borrowed("Bell") } else { shown(name) }
}

/// De naam van een richting.
pub fn direction(d: super::Direction) -> Cow<'static, str> {
    shown(d.name())
}

fn preset_english(p: &Preset) -> Option<String> {
    let en = english(&p.name)?;
    Some(if bell(&p.fx, &p.name) { en.replacen("Clock", "Bell", 1) } else { en })
}

/// De naam van een ingebouwde preset.
pub fn preset(p: &Preset) -> Cow<'_, str> {
    if !crate::i18n::english() {
        return Cow::Borrowed(&p.name);
    }
    preset_english(p).map_or(Cow::Borrowed(p.name.as_str()), Cow::Owned)
}

/// Engelse zoektekst bij de Nederlandse: naam, soort en alle losse woorden.
pub(super) fn search_words(p: &Preset, dutch: &str) -> String {
    let mut out = format!("{} {}", preset_english(p).unwrap_or_default(), english(p.category.name()).unwrap_or_default());
    for w in dutch.split_whitespace().filter_map(word) {
        out.push(' ');
        out.push_str(w);
    }
    out.to_lowercase()
}

impl Category {
    /// De naam op het scherm.
    pub fn label(self) -> Cow<'static, str> {
        shown(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Language};
    use crate::lights::fx::Direction;
    use crate::lights::{autoshow, edge, presets};

    /// Elke ingebouwde naam heeft een Engelse naam; anders staat er Nederlands in een Engelse app.
    #[test]
    fn every_built_in_name_has_an_english_name() {
        let mut names: Vec<String> = presets::all().iter().map(|p| p.name.clone()).collect();
        let mut more = |n: &str| names.push(n.to_owned());
        Shape::ALL.iter().for_each(|s| more(s.name()));
        Direction::ALL.iter().for_each(|d| more(d.name()));
        Category::PATTERNS.into_iter().chain(Category::CLASSIC).for_each(|c| more(c.name()));
        edge::presets().iter().for_each(|p| more(p.0));
        edge::PRESET_GROUPS.iter().for_each(|g| more(g));
        autoshow::SCHEMES.iter().for_each(|s| more(s.0));
        let missing: std::collections::BTreeSet<&str> = names.iter().filter(|n| english(n).is_none()).map(String::as_str).collect();
        assert!(missing.is_empty(), "{} zonder Engelse naam: {missing:?}", missing.len());
    }

    #[test]
    fn a_word_is_listed_once() {
        let mut seen = std::collections::HashSet::new();
        for (nl, _) in WORDS {
            assert!(seen.insert(nl), "{nl} staat er dubbel in");
            assert_eq!(*nl, nl.to_lowercase());
        }
    }

    #[test]
    fn names_are_only_translated_on_screen() {
        assert_eq!(shown("Kring · Lava"), "Kring · Lava");
        i18n::set(Language::English);
        assert_eq!(shown("Kring · Lava"), "Circle · Lava");
        assert_eq!(shown("Plus, dan rimpeling"), "Plus, then ripple");
        assert_eq!(shown("Snelle rimpeling"), "Fast ripple");
        assert_eq!(shown("Pijl omhoog · regenboog"), "Arrow up · rainbow");
        assert_eq!(shown("Naam die niemand kent"), "Naam die niemand kent");
        assert_eq!(section("Deel B"), "Part B");
        assert_eq!(section("Refrein"), "Chorus");
        // De sleutel zelf blijft Nederlands.
        assert_eq!(Category::Waves.name(), "Golven");
        assert_eq!(Category::Waves.label(), "Waves");
        let bell = presets::all().iter().find(|p| p.name.starts_with("Klok · ") && p.fx.shape == Shape::Pattern).unwrap();
        assert!(preset(bell).starts_with("Bell · "), "{}", preset(bell));
        assert_eq!(preset(presets::find("Klok").unwrap()), "Clock");
    }

    #[test]
    fn english_users_find_presets_in_both_languages() {
        let n = |q: &str| presets::all().iter().filter(|p| p.matches_shown(q)).count();
        assert_eq!(n("ripple"), 0, "in het Nederlands alleen Nederlandse woorden");
        i18n::set(Language::English);
        assert!(n("ripple") > 10 && n("rimpeling") > 10);
        assert!(n("spiral blue") > 10 && n("spiral blue") < n("spiral"));
        assert!(n("fast") > 500 && n("picture cat") > 0);
        assert_eq!(n("doesnotexist"), 0);
    }
}
