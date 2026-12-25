//! Rapporten van projecten in de taal van de app.
//!
//! Wat de omzetter over een project meldt, staat in het Nederlands in `project.json`, ook bij
//! projecten die al jaren in de bibliotheek staan. Dat blijft zo: vertalen gebeurt pas hier, bij het
//! tonen. `TEXTS` koppelt elke zin van de omzetter aan de Engelse. In een sjabloon staat `#` voor een
//! getal en `{}` voor een stuk tekst (dat zelf ook weer vertaald wordt); in het Engels is `{s}` het
//! meervoud bij het laatste getal. Een zin zonder vertaling blijft gewoon staan.

use super::model::{Compat, Level, Support};
use std::cell::RefCell;
use std::collections::HashMap;

/// Hoe goed een project speelt, in gewone taal. Kan het spelen, dan is dat het nieuws.
pub fn status(c: Compat) -> &'static str {
    match c {
        Compat::FullySupported | Compat::Playable => t!("Klaar om te spelen", "Ready to play"),
        Compat::PartiallySupported | Compat::UnsupportedDevices => t!("Speelbaar", "Playable"),
        Compat::MissingAssets => t!("Speelbaar, bestanden missen", "Playable, files missing"),
        Compat::UnsupportedProject => t!("Nog geen speelbare pads gevonden", "No playable pads found yet"),
        Compat::InvalidProject => t!("Bestand is beschadigd", "File is damaged"),
    }
}

/// Hoe goed een onderdeel werkt.
pub fn level(l: Level) -> &'static str {
    match l {
        Level::Full => t!("Werkt", "Works"),
        Level::Partial => t!("Werkt grotendeels", "Mostly works"),
        Level::None => t!("Nog niet", "Not yet"),
        Level::Absent => t!("Niet in dit project", "Not in this project"),
    }
}

/// Wat PadPlay met een device doet.
pub fn support(s: Support) -> &'static str {
    match s {
        Support::Native => t!("nagebootst", "recreated"),
        Support::Approximated => t!("benaderd", "approximated"),
        Support::NotNeeded => t!("niet nodig", "not needed"),
        Support::Unsupported => t!("overgeslagen", "skipped"),
        Support::Unknown => t!("onbekend, overgeslagen", "unknown, skipped"),
    }
}

/// Een bewaarde tekst van de omzetter (melding, uitleg, onderdeel, paginanaam) in de taal van de app.
pub fn text(s: &str) -> String {
    if !crate::i18n::english() || s.is_empty() {
        return s.to_string();
    }
    thread_local!(static SEEN: RefCell<HashMap<String, String>> = RefCell::default());
    if let Some(t) = SEEN.with_borrow(|m| m.get(s).cloned()) {
        return t;
    }
    let t = translate(s, 0);
    SEEN.with_borrow_mut(|m| {
        if m.len() > 4000 {
            m.clear();
        }
        m.insert(s.to_string(), t.clone());
    });
    t
}

/// Dieper dan dit zit geen enkele melding in elkaar.
const MAX_DEPTH: usize = 8;

fn translate(s: &str, depth: usize) -> String {
    if depth > MAX_DEPTH {
        return s.to_string();
    }
    if let Some(t) = whole(s, depth) {
        return t;
    }
    // Meldingen bestaan vaak uit losse zinnen achter elkaar.
    for sep in ["; ", ", ", " › "] {
        let parts = split(s, sep);
        if parts.len() > 1 {
            return pieces(&parts, sep, depth);
        }
    }
    s.to_string()
}

/// Losse zinnen, elk apart vertaald. Eén zin kan het scheidingsteken zelf ook bevatten: daarom
/// steeds het kortste stuk dat bekend is.
fn pieces(parts: &[&str], sep: &str, depth: usize) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let known = (i + 1..=parts.len()).find_map(|end| whole(&parts[i..end].join(sep), depth + 1).map(|t| (t, end)));
        match known {
            Some((t, end)) => {
                out.push(t);
                i = end;
            }
            None => {
                out.push(translate(parts[i], depth + 1));
                i += 1;
            }
        }
    }
    out.join(sep)
}

/// Knippen op `sep`, maar niet binnen haakjes: wat daar staat hoort bij de zin eromheen.
fn split<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
    let mut parts: Vec<&str> = Vec::new();
    let (mut start, mut open) = (0, 0i32);
    for (i, c) in s.char_indices() {
        if open == 0 && i >= start && s[i..].starts_with(sep) {
            parts.push(&s[start..i]);
            start = i + sep.len();
        }
        open += i32::from(c == '(') - i32::from(c == ')');
    }
    // Een los haakje in een naam: dan telt geen enkel haakje.
    if open != 0 {
        return s.split(sep).collect();
    }
    parts.push(&s[start..]);
    parts
}

/// Eén hele zin uit `TEXTS`.
fn whole(s: &str, depth: usize) -> Option<String> {
    TEXTS.iter().find_map(|(nl, en)| {
        let mut found = Vec::new();
        matches(nl, s, &mut found).then(|| fill(en, &found, depth))
    })
}

/// Past `s` op het sjabloon? `found` krijgt de ingevulde stukken.
fn matches<'a>(template: &str, s: &'a str, found: &mut Vec<&'a str>) -> bool {
    let next = template.find(['#', '{']).unwrap_or(template.len());
    let Some(s) = s.strip_prefix(&template[..next]) else { return false };
    let rest = &template[next..];
    let Some(kind) = rest.chars().next() else { return s.is_empty() };
    let number = kind == '#';
    let rest = &rest[if number { 1 } else { 2 }..];
    let good = |c: char| !number || c.is_ascii_digit() || matches!(c, '.' | '–' | '-');
    let mut end = 0;
    for c in s.chars() {
        if !good(c) {
            return false;
        }
        end += c.len_utf8();
        // Een naam tussen aanhalingstekens houdt op bij het eerste sluitteken, niet bij dat van een zin verderop.
        if rest.starts_with('"') && (s[..end].contains("\" ") || s[..end].contains("\";")) {
            return false;
        }
        found.push(&s[..end]);
        if matches(rest, &s[end..], found) {
            return true;
        }
        found.pop();
    }
    false
}

/// De Engelse zin met de gevonden stukken erin.
fn fill(en: &str, found: &[&str], depth: usize) -> String {
    let mut out = String::with_capacity(en.len() + 16);
    let (mut rest, mut found, mut last) = (en, found.iter(), "");
    while let Some(i) = rest.find(['#', '{']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix("{s}") {
            if last != "1" {
                out.push('s');
            }
            rest = r;
        } else {
            let number = rest.starts_with('#');
            let v = found.next().copied().unwrap_or_default();
            if number {
                last = v;
                out.push_str(v);
            } else {
                out.push_str(&translate(v, depth + 1));
            }
            rest = &rest[if number { 1 } else { 2 }..];
        }
    }
    out + rest
}

/// (Nederlands zoals bewaard, Engels). De eerste die past telt: een sjabloon dat met tekst begint
/// hoort vóór een ruimer sjabloon.
#[rustfmt::skip]
const TEXTS: &[(&str, &str)] = &[
    // Onderdelen van het project.
    ("Audio", "Audio"),
    ("Padtoewijzing", "Pads"),
    ("Pagina's", "Pages"),
    ("RGB-lichteffecten", "Light effects"),
    ("Tutorial", "Tutorial"),
    ("Automatisch spelen", "Autoplay"),
    ("Audio-effecten", "Audio effects"),
    ("Automatisering", "Automation"),
    // Namen van pagina's en lichten.
    ("Pagina #", "Page #"),
    ("Keten #", "Chain #"),
    ("Knop #", "Button #"),
    ("P# knop #", "P# button #"),
    ("Uitvoering (arrangement)", "Performance (arrangement)"),
    ("Apollo Studio (formaatversie #)", "Apollo Studio (format version #)"),
    // Klank, pads en pagina's.
    ("# pads met geluid en # afspeelbare audioclips op de tijdlijn", "# pad{s} with sound and # playable audio clip{s} on the timeline"),
    ("Geen afspeelbare audioclips op de Ableton-tijdlijn", "No playable audio clips on the Ableton timeline"),
    ("Geen Drum Rack met samples gevonden", "No Drum Rack with samples found"),
    ("Alle # samples ontbreken", "All # samples are missing"),
    ("# klanken, # bestanden ontbreken", "# sound{s}, # file{s} missing"),
    ("# klanken op pads. De audioclips op de tijdlijn worden niet afgespeeld", "# sound{s} on pads. The audio clips on the timeline are not played"),
    ("# klanken op # knoppen", "# sound{s} on # button{s}"),
    ("# klanken", "# sound{s}"),
    ("# arrangement-audioclips overgeslagen wegens ontbrekende bestanden, ongeldige instellingen of warpmarkers", "# arrangement audio clip{s} skipped because of missing files, invalid settings or warp markers"),
    ("# arrangement-audioclips spelen zonder hun clipautomatisering (clip-envelopes)", "# arrangement audio clip{s} play without clip automation (clip envelopes)"),
    ("# pads met licht", "# pad{s} with lights"),
    ("Geen afspeelbare pads gevonden", "No playable pads found"),
    ("# pads met geluid over # pagina's", "# pad{s} with sound across # page{s}"),
    ("Eén pagina", "One page"),
    ("Eén pagina (geen Switch die een macro wisselt)", "One page (no Switch that changes a macro)"),
    ("# pagina's, maar geen paginawisselaar gevonden", "# page{s}, but no page switcher found"),
    ("alleen automatisch wisselen", "they only switch automatically"),
    ("# pagina's via de rechterkolom", "# page{s} on the right column"),
    ("# pads wisselen automatisch", "# pad{s} switch automatically"),
    ("# pagina's uit macro # (# Switch-knoppen wisselen de pagina)", "# page{s} from macro # (# Switch button{s} change the page)"),
    ("# knoppen met licht", "# button{s} with lights"),
    ("# knoppen", "# button{s}"),
    ("# keten(s)", "# chain{s}"),
    ("Paginawissels van Automatisch overgenomen uit de tutorial: de opname zelf bevat geen paginaknoppen", "Autoplay takes its page changes from the tutorial: the recording itself has no page buttons"),
    ("Paginawissels in Automatisch afgeleid (#): de Live Set bewaart ze niet, want de paginaknoppen gaan buiten de opname om. PadPlay kiest per druk een pagina waar die pad bestaat, met zo min mogelijk wissels; niet in Ableton nagemeten", "Autoplay page changes derived (#): the Live Set does not store them, because page buttons bypass the recording. For each press PadPlay picks a page where that pad exists, with as few changes as possible; not measured in Ableton"),
    ("Paginawissels in Automatisch: # stuk(ken) volgen een andere pagina dan de automatisering, omdat de drukken daar op de pagina van de automatisering niet bestaan. Wisseltijden ongewijzigd; niet in Ableton nagemeten", "Autoplay page changes: # section{s} follow a different page than the automation, because the presses there do not exist on the automated page. Change times are unchanged; not measured in Ableton"),
    ("Eigen pagina-automatisering op {}: in Automatisch volgen die lichten hun eigen paginawissels, zoals de automatisering in de Live Set; niet in Ableton nagemeten. Paginaknoppen wisselen alle sporen samen", "Own page automation on {}: in Autoplay those lights follow their own page changes, like the automation in the Live Set; not measured in Ableton. Page buttons switch all tracks together"),
    ("Tempowissels in het arrangement (# punten, # BPM) worden in Automatisch en Leren gevolgd; vrij spelen en lichtclips gebruiken het begintempo # BPM (de Set was opgeslagen op # BPM)", "Tempo changes in the arrangement (# point{s}, # BPM) are followed in Autoplay and Learn; free play and light clips use the starting tempo of # BPM (the Set was saved at # BPM)"),
    ("Tempowissels in het arrangement (# punten, # BPM) worden in Automatisch en Leren gevolgd; vrij spelen en lichtclips gebruiken het begintempo # BPM", "Tempo changes in the arrangement (# point{s}, # BPM) are followed in Autoplay and Learn; free play and light clips use the starting tempo of # BPM"),
    // Lichten.
    ("Geen originele lichtbestanden", "No original light files"),
    ("# originele lichtbestanden op # pads", "# original light file{s} on # pad{s}"),
    ("Resonator nagebootst op # pads (vorm uit het project, kleur en snelheid benaderd)", "Resonator recreated on # pad{s} (shape from the project, colour and speed approximated)"),
    ("overige Resonator-instellingen worden niet nagebootst", "other Resonator settings are not recreated"),
    ("Resonator-rimpeleffecten worden niet nagebootst", "Resonator ripple effects are not recreated"),
    ("Iris-kleurreeksen benaderd in # lichtclips", "Iris colour sequences approximated in # light clip{s}"),
    ("# Iris na een rack kleurt de Resonator-golf erin (afgeleid uit de routering)", "# Iris after a rack colours the Resonator wave inside it (derived from the routing)"),
    ("Iris na een route die PadPlay niet volgt, niet nagebootst ({})", "Iris after a route PadPlay does not follow, not recreated ({})"),
    ("Iris-routes of instellingen ontbreken", "Iris routes or settings are missing"),
    ("noten uit Velocity/Note Length als licht op # pads (# clips, timing afgeleid)", "notes from Velocity/Note Length as lights on # pad{s} (# clip{s}, timing derived)"),
    ("# lichtclips uit lichtbestanden door een notenrack (Velocity, Note Length, toonhoogte) op # pads, timing afgeleid", "# light clip{s} from light files through a note rack (Velocity, Note Length, pitch) on # pad{s}, timing derived"),
    ("# lichtclips omgekleurd door een Velocity erachter", "# light clip{s} recoloured by a Velocity after them"),
    ("een lichtbestand dat Note Length pas later start, begint hier bij de druk", "a light file that Note Length starts later begins at the press here"),
    ("niet alle Depths-lichtlagen gelezen", "not all Depths light layers could be read"),
    ("daar wint de laatste kleur", "the last colour wins there"),
    ("Depths-lichtlagen nagebootst (# laag, afgeleid uit de patch)", "Depths light layers recreated (# layer, derived from the patch)"),
    ("Depths-lichtlagen nagebootst (# lagen, afgeleid uit de patch)", "Depths light layers recreated (# layers, derived from the patch)"),
    ("# lichtspo(o)r(en) voor andere Launchpads als aparte lichtset te kiezen in de speler (standaard de hoofdlichten)", "# light track{s} for other Launchpads available as separate light sets in the player (main lights by default)"),
    ("# lichtsporen voor andere Launchpads of MIDI-apparaten niet getoond", "# light track{s} for other Launchpads or MIDI devices not shown"),
    ("lichten van # knoppen uit het Apollo-project {} (vooraf doorgerekend)", "lights of # button{s} from the Apollo project {} (calculated in advance)"),
    ("# lichtnoten op MIDI-kanaal 4–16 getoond als vaste kleur", "# light note{s} on MIDI channels 4–16 shown as a solid colour"),
    ("# MIDIext-lichten hebben een verschuiving (Shift); PadPlay speelt ze onverschoven", "# MIDIext light{s} have a Shift; PadPlay plays them unshifted"),
    ("# MIDIext-lichten gebruiken een afspeelinstelling die PadPlay niet kent; ze spelen met de standaardinstelling", "# MIDIext light{s} use a playback setting PadPlay does not know; they play with the default setting"),
    ("# lichtnoten knipperen of pulseren (MIDI-kanaal 2 of 3, zoals de Launchpad in Programmer-modus). PadPlay bootst dat na op het projecttempo; de pulsvorm is benaderd en niet op hardware vergeleken", "# light note{s} flash or pulse (MIDI channel 2 or 3, like the Launchpad in Programmer mode). PadPlay recreates this at the project tempo; the pulse shape is approximated and not compared on hardware"),
    ("# lichtgebeurtenissen gebruiken knoppen die op deze Launchpad-indeling geen bekende plek hebben en worden niet getoond", "# light event{s} use buttons that have no known place on this Launchpad layout and are not shown"),
    ("# lichtnoot/-noten komen na een notenbewerking (toonhoogte, toonladder of akkoord in een rack na een lichtdevice) uit op een noot zonder knop op de Launchpad (noot {}) en zijn weggelaten; op de Mini MK3 lichten die nergens op", "# light note{s} end up, after a note effect (pitch, scale or chord in a rack after a light device), on a note without a button on the Launchpad (note {}) and are left out; on the Mini MK3 they light nothing"),
    ("Resonator: # golf/golven starten op het moment van hun noot (Arpeggiator of Note Length ervoor); # starten bij indrukken omdat hun noot pas bij loslaten komt of de golf herhaalt", "Resonator: # wave{s} start when their note plays (Arpeggiator or Note Length before it); # start on press because their note only comes on release or the wave repeats"),
    ("Lichtbestand {} is te groot en overgeslagen", "Light file {} is too large and was skipped"),
    ("Lichtbestand {} is beschadigd: {}", "Light file {} is damaged: {}"),
    ("MIDI-bestand houdt onverwacht op", "the MIDI file ends unexpectedly"),
    ("ongeldige lengte in MIDI-bestand", "invalid length in the MIDI file"),
    ("geen MIDI-bestand", "not a MIDI file"),
    ("ongeldige MIDI-kop", "invalid MIDI header"),
    ("MIDI met SMPTE-tijd wordt niet ondersteund", "MIDI with SMPTE time cannot be read"),
    ("ongeldige MIDI-tijdbasis", "invalid MIDI time base"),
    ("ongeldige MIDI-gebeurtenis", "invalid MIDI event"),
    ("ongeldige MIDI-status {}", "invalid MIDI status {}"),
    ("het MIDI-bestand bevat meer dan # gebeurtenissen", "the MIDI file has more than # events"),
    // Tutorial en Automatisch.
    ("Originele tutorial: # noten, gidskleur # uit het project", "Original tutorial: # note{s}, guide colour # from the project"),
    ("Originele tutorial: # noten", "Original tutorial: # note{s}"),
    ("Geen tutorial in het project", "No tutorial in the project"),
    ("Origineel arrangement met # drukken en # audioclips", "Original arrangement with # presses and # audio clip{s}"),
    ("Geen arrangement-clip om af te spelen", "No arrangement clip to play"),
    // Audio-effecten.
    ("EQ Eight toegepast (benaderd)", "EQ Eight applied (approximated)"),
    ("EQ Eight in L/R- of M/S-stand niet toegepast", "EQ Eight in L/R or M/S mode not applied"),
    ("Utility: alleen volume", "Utility: volume only"),
    ("# Reverb(s) vooraf in de klank berekend, met staart (benaderd)", "# reverb{s} rendered into the sound, with tail (approximated)"),
    ("# Delay(s) vooraf in de klank berekend, met staart (benaderd)", "# delay{s} rendered into the sound, with tail (approximated)"),
    ("# Saturator(s) per klank nagebootst (benaderd)", "# Saturator{s} recreated per sound (approximated)"),
    ("# effect(en) op groepssporen in de klanken van die groep (benaderd)", "# effect{s} on group tracks rendered into that group's sounds (approximated)"),
    ("# hoorbare send(s) naar returns als parallelle stroom vooraf in de klank (benaderd)", "# audible send{s} to returns rendered into the sound in parallel (approximated)"),
    ("# hoorbare send(s) niet nagebootst: van een return naar een andere return, of vanaf een spoor waarvan de fader of groep op −∞ staat", "# audible send{s} not recreated: from one return to another, or from a track whose fader or group is at −∞"),
    ("# Compressor(s) na het optellen nagebootst (benaderd)", "# compressor{s} on the mix recreated (approximated)"),
    ("# Limiter(s) na het optellen nagebootst (release benaderd)", "# limiter{s} on the mix recreated (release approximated)"),
    ("Limiter buiten het audiospoor niet toegepast", "Limiter outside the audio track not applied"),
    ("Geen audio-effecten (of alleen volume)", "No audio effects (or volume only)"),
    // Automatisering.
    ("Geen automatisering", "No automation"),
    ("# paginawissels uit het arrangement worden gevolgd", "# page change{s} from the arrangement are followed"),
    ("# ketenkiezer(s) in # pads volgen hun automatisering", "# chain selector{s} in # pad{s} follow their automation"),
    ("# lijn(en) op ketenkiezers zijn opnames van Multi Effect en volgen uit het wisselen per druk", "# line{s} on chain selectors are recordings of Multi Effect and follow from switching per press"),
    ("# lijn(en) kiezen tussen Tempo Changers; het tempo volgt via de tempolijn van de master", "# line{s} choose between Tempo Changers; the tempo follows the master tempo line"),
    ("# volumelijn(en) van audiosporen zitten als volumeverloop in de clips op de tijdlijn (lineair tussen de punten, benaderd)", "# volume line{s} of audio tracks are built into the clips on the timeline as fades (linear between points, approximated)"),
    ("# lijn(en) sturen alleen iets dat PadPlay niet nodig heeft (Project Control-functie die uit staat of niet voor de Launchpad is)", "# line{s} only control something PadPlay does not need (a Project Control function that is off or not for the Launchpad)"),
    ("# automatiseringslijnen worden niet afgespeeld", "# automation line{s} are not played"),
    ("# andere automatiseringslijnen niet", "# other automation line{s} are not"),
    ("Niet afgespeelde automatisering: {} en # meer", "Automation that is not played: {} and # more"),
    ("Niet afgespeelde automatisering: {}", "Automation that is not played: {}"),
    ("# geautomatiseerde ketenkiezer(s) konden niet gevolgd worden; die racks klinken zoals opgeslagen", "# automated chain selector{s} could not be followed; those racks sound as saved"),
    ("doel # (niet gevonden)", "target # (not found)"),
    ("onbekende parameter", "unknown parameter"),
    // Samples.
    ("Sommige samples hebben een toonhoogte-instelling buiten het ondersteunde bereik van ±49 halve tonen", "Some samples have a pitch setting beyond ±49 semitones"),
    ("Sommige samples gebruiken warping; PadPlay speelt ze zonder warping", "Some samples use warping; PadPlay plays them without it"),
    ("Simpler in Slicing-modus wordt als één klank gespeeld", "Simpler in Slicing mode plays as one sound"),
    ("Simpler met meerdere samples: alleen de eerste wordt gebruikt", "Simpler with several samples: only the first is used"),
    ("Ontbreekt: {}", "Missing: {}"),
    ("bestand", "file"),
    // Sporen die niet meedoen, en waar iets staat.
    ("# MIDI-spoor/sporen met clips, instrumenten of lichtdevices doen in PadPlay niet mee (geen klank- of lichtroute vanaf de pads): {}", "# MIDI track{s} with clips, instruments or light devices are not used in PadPlay (no sound or light route from the pads): {}"),
    ("spoor \"{}\", staat uit: MIDI van {} naar {}", "track \"{}\", switched off: MIDI from {} to {}"),
    ("spoor \"{}\": MIDI van {} naar {}", "track \"{}\": MIDI from {} to {}"),
    ("geen", "none"),
    ("# instrument(en)", "# instrument{s}"),
    ("# lichtdevice(s)", "# light device{s}"),
    ("# ander(e) device(s)", "# other device{s}"),
    ("# MIDI-clip(s) in het arrangement", "# MIDI clip{s} in the arrangement"),
    ("# sessieclip(s)", "# session clip{s}"),
    ("pagina #: {}", "page #: {}"),
    ("{} van spoor (\"{}\")", "{} of track (\"{}\")"),
    ("{} → alle knoppen", "{} → all buttons"),
    ("{} → geen knop (toetszones sluiten elkaar uit)", "{} → no button (key zones exclude each other)"),
    ("{} → geen knop op de Launchpad (noot #)", "{} → no button on the Launchpad (note #)"),
    ("{} → knop #", "{} → button #"),
    ("{} → # knop(pen), noot #", "{} → # button{s}, note #"),
    ("spoor \"{}\"", "track \"{}\""),
    ("keten \"{}\" [kiezer #]", "chain \"{}\" [selector #]"),
    ("keten \"{}\" (pad noot #)", "chain \"{}\" (pad note #)"),
    ("keten \"{}\" (toets #) [kiezer #]", "chain \"{}\" (key #) [selector #]"),
    ("keten \"{}\" (toetsen #) [kiezer #]", "chain \"{}\" (keys #) [selector #]"),
    ("keten \"{}\" (toets #)", "chain \"{}\" (key #)"),
    ("keten \"{}\" (toetsen #)", "chain \"{}\" (keys #)"),
    ("keten \"{}\"", "chain \"{}\""),
    ("keten [kiezer #]", "chain [selector #]"),
    ("keten (pad noot #)", "chain (pad note #)"),
    ("keten (toets #)", "chain (key #)"),
    ("keten (toetsen #)", "chain (keys #)"),
    ("keten", "chain"),
    // Audioclips in het arrangement.
    ("Warp {} (tijdrekken)", "Warp {} (time stretch)"),
    ("onbekende modus", "unknown mode"),
    ("audioclip in het arrangement op het tempo, de tempokaart en de warpmarkers gerekt met behoud van toonhoogte (eigen WSOLA, vooraf bij het laden); niet Abletons {}-algoritme, dus transiënten, korrel en klankkleur wijken af bij grote verhoudingen; niet gemeten in Ableton", "audio clip in the arrangement stretched to the tempo, tempo map and warp markers while keeping its pitch (own WSOLA, done while loading); not Ableton's {} algorithm, so transients, grain and tone differ at large ratios; not measured in Ableton"),
    ("Warp Re-Pitch (wisselende snelheid)", "Warp Re-Pitch (changing speed)"),
    ("snelheid en toonhoogte volgen per stuk de warpmarkers en de tempokaart (bandbegrensde resampling, vooraf); niet gemeten in Ableton", "speed and pitch follow the warp markers and tempo map section by section (band-limited resampling, done in advance); not measured in Ableton"),
    ("Cliplus (arrangement)", "Clip loop (arrangement)"),
    ("van de startpositie tot het lus-einde, daarna steeds van lus-begin tot lus-einde; bij elke sprong 2 ms overvloeiing (of de vensteroverlap bij tijdrekken); niet gemeten in Ableton", "from the start position to the loop end, then repeatedly from loop start to loop end; a 2 ms crossfade at each jump (or the window overlap when stretching); not measured in Ableton"),
    ("Clipfades (arrangement)", "Clip fades (arrangement)"),
    ("Fade In en Fade Out lineair; lengte gelezen als tellen (Warp aan) of seconden (Warp uit), niet in Ableton nagemeten", "Fade In and Fade Out are linear; length read as beats (Warp on) or seconds (Warp off), not measured in Ableton"),
    ("Fadekromming (arrangement)", "Fade curve (arrangement)"),
    ("kromming van de fade (Skew/Slope) niet nagebootst: lineair gespeeld", "fade curve (Skew/Slope) not recreated: played as linear"),
    ("Crossfade (arrangement)", "Crossfade (arrangement)"),
    ("aangenomen symmetrisch rond de clipgrens met de lengte van de Fade In, beide clips lopen door tot over de grens; niet in Ableton nagemeten", "assumed symmetrical around the clip edge with the length of the Fade In, both clips continue past the edge; not measured in Ableton"),
    ("standaardfade op de clipranden als korte fade van 4 ms (lengte aangenomen)", "default fade at the clip edges as a short 4 ms fade (length assumed)"),
    ("onbekende arrangement-audioclip", "unknown arrangement audio clip"),
    // Plekken achter een devicenaam.
    ("{} (op het spoor)", "{} (on the track)"),
    ("{} (op de groep)", "{} (on the group)"),
    ("{} (in de klank)", "{} (in the sound)"),
    ("{} (na het optellen)", "{} (on the mix)"),
    ("{} (return met send)", "{} (return with send)"),
    ("{} (uit)", "{} (off)"),
    ("{} (licht, benaderd)", "{} (light, approximated)"),
    ("{} (licht)", "{} (light)"),
    ("{} (paginawissel)", "{} (page change)"),
    ("{} (voor Iris)", "{} (before Iris)"),
    ("{} (statisch)", "{} (static)"),
    ("{} (vóór klanken)", "{} (before sounds)"),
    ("{} (transponeert)", "{} (transposes)"),
    ("{} (vrij spelen)", "{} (free play)"),
    ("{} (vast)", "{} (fixed)"),
    ("{} (vorm)", "{} (shape)"),
    ("{} (puls)", "{} (pulse)"),
    ("{} (lijn)", "{} (line)"),
    ("{} (kruis)", "{} (cross)"),
    ("{} (één richting)", "{} (one direction)"),
    ("{} (richtingen)", "{} (directions)"),
    ("{} (herhalend)", "{} (repeating)"),
    ("{} (herhalend, tijd)", "{} (repeating, timed)"),
    ("{} (lijnen)", "{} (lines)"),
    ("{} (golf)", "{} (wave)"),
    ("{} (eenmalig)", "{} (once)"),
    ("Drum Rack (macro = pagina)", "Drum Rack (macro = page)"),
    ("Lichtspoor {}", "Light track {}"),
    ("Apollo-route (spoor {} naar {})", "Apollo route (track {} to {})"),
    ("Apollo-project naast de Set", "Apollo project next to the Set"),
    // Uitleg bij devices.
    ("device staat uit", "the device is off"),
    ("vaste Toggle-stand stuurt geen MIDI-noten door; de matrix bewerken en daarna naar Filter wisselen blijft open", "fixed Toggle mode passes no MIDI notes; editing the matrix and then switching to Filter is not covered yet"),
    ("opgeslagen matrix bepaalt welke noten verdergaan; Filter-stand", "the saved matrix decides which notes continue; Filter mode"),
    ("onbekende matrix of geautomatiseerde Grid Filter-stand", "unknown matrix or automated Grid Filter mode"),
    ("geautomatiseerde aan-schakelaar van Project Control wordt niet gevolgd", "the automated on switch of Project Control is not followed"),
    ("Project Control in een rack kan niet projectbreed worden gerouteerd", "Project Control inside a rack cannot be routed for the whole project"),
    ("geautomatiseerde Project Control-instellingen worden niet gevolgd", "automated Project Control settings are not followed"),
    ("richtingen, ruit, vierkant en cirkel met de opgeslagen kleuren, tijden en NoteOnLoop (zelfde patch als v3.0.1, statisch afgeleid); vergeleken met de Ableton-opnames van xenogenesis: zelfde kleuren, starttijden en herhaling, het laatste uit ongeveer 22 ms later zoals gemeten", "directions, diamond, square and circle with the saved colours, times and NoteOnLoop (same patch as v3.0.1, derived statically); compared with Ableton recordings: same colours, start times and repeats, the last off about 22 ms later as measured"),
    ("richtingen, ruit en cirkel met opgeslagen palet en tijden; de hele golf herhaalt zolang de pad wordt vastgehouden (NoteOnLoop) en bij loslaten dooft de uit-golf (NoteOffStyle) elk lampje aan het eind van zijn ronde (statisch uit de patch afgeleid); niet gemeten in Ableton", "directions, diamond and circle with the saved palette and times; the whole wave repeats while the pad is held (NoteOnLoop), and on release the off wave (NoteOffStyle) turns each light off at the end of its round (derived statically from the patch); not measured in Ableton"),
    ("richtingen, ruit en cirkel met opgeslagen palet en tijden; elk lampje herhaalt zijn kleurreeks tot de uit-golf (NoteOffStyle) na de makenote-tijd het bereikt (statisch uit de patch afgeleid); niet gemeten in Ableton", "directions, diamond and circle with the saved palette and times; each light repeats its colour sequence until the off wave (NoteOffStyle) reaches it after the makenote time (derived statically from the patch); not measured in Ableton"),
    ("losse richtingen met opgeslagen stappen, vertraging en kleurverloop (Gradients, statisch uit de patch afgeleid), of de kleurreeks van een Iris erna; niet gemeten in Ableton", "separate directions with saved steps, delay and gradient (Gradients, derived statically from the patch), or the colour sequence of an Iris after it; not measured in Ableton"),
    ("lijnen, vierkant en ruit met opgeslagen vertraging, lengte en randknoppen (statisch uit de patch afgeleid); aanslag 127, of de kleurreeks van een Iris erna; niet gemeten in Ableton", "lines, square and diamond with saved delay, length and edge buttons (derived statically from the patch); velocity 127, or the colour sequence of an Iris after it; not measured in Ableton"),
    ("richtingen, ruit en cirkel, naar buiten of naar binnen, met opgeslagen palet en tijden (statisch uit de patch afgeleid); zonder NoteOnLoop verandert de uit-golf na een noot-uit niets aan de lampjes; niet gemeten in Ableton", "directions, diamond and circle, outwards or inwards, with the saved palette and times (derived statically from the patch); without NoteOnLoop the off wave after a note-off changes nothing; not measured in Ableton"),
    ("ook: {}", "also: {}"),
    ("aanslag als kleur", "velocity as colour"),
    ("noot-uit start opnieuw", "note-off restarts"),
    ("vierkant", "square"),
    ("stappen tot de rand", "steps up to the edge"),
    ("randknoppen", "edge buttons"),
    ("staat op een returnspoor en alle sends staan op −60 dB of lager; in Ableton niet hoorbaar", "sits on a return track and all sends are at −60 dB or lower; not audible in Ableton"),
    ("klank per pad", "sound per pad"),
    ("staat uit; doet in Ableton niets", "is off; does nothing in Ableton"),
    ("pagina's en pads", "pages and pads"),
    ("volume", "volume"),
    ("alleen het volume; breedte, balans of mono niet", "volume only; not width, balance or mono"),
    ("begrenzer met vooruitkijken en ingestelde release; Ableton's automatische release benaderd", "limiter with lookahead and the set release; Ableton's automatic release approximated"),
    ("filters volgens standaardformules; 48 dB-filters en Q benaderd", "filters use standard formulas; 48 dB filters and Q approximated"),
    ("L/R- of M/S-stand wordt niet toegepast", "L/R or M/S mode is not applied"),
    ("dynamiek op de som van het spoor (niet lineair); per klank vooraf rekenen klopt niet bij overlappende klanken, en de parameters zijn in geen set van het corpus gecontroleerd", "dynamics on the track mix (non-linear); calculating per sound in advance is wrong for overlapping sounds, and the parameters have not been checked in any test set"),
    ("gate op de som van het spoor (niet lineair, hangt af van alle klanken samen); niet nagebootst", "gate on the track mix (non-linear, depends on all sounds together); not recreated"),
    ("LFO-modulatie die in Ableton met de tijd doorloopt; vooraf per klank rekenen zou elke druk dezelfde fase geven; niet nagebootst", "LFO modulation that keeps running in Ableton; calculating it per sound would give every press the same phase; not recreated"),
    ("vervorming of bitreductie; de parameters zijn in geen set van het corpus gecontroleerd; niet nagebootst", "distortion or bit reduction; the parameters have not been checked in any test set; not recreated"),
    ("deze delay heeft een andere parameterindeling dan Delay/Simple Delay en is in het corpus niet gecontroleerd; niet nagebootst", "this delay has different parameters from Delay/Simple Delay and has not been checked; not recreated"),
    ("vaste aanslag op het tutorialspoor: gebruikt als gidskleur", "fixed velocity on the tutorial track: used as the guide colour"),
    ("Ableton-effect wordt niet nagebootst", "this Ableton effect is not recreated"),
    ("een macro van de Drum Rack kiest de keten in elke pad; elke waarde is een pagina", "a macro of the Drum Rack chooses the chain in every pad; each value is a page"),
    ("oplopende varianten per pad en toetszone; volgorde en fase niet gemeten in Ableton", "ascending variants per pad and key zone; order and phase not measured in Ableton"),
    ("de instellingen of volgende MIDI-keten worden niet nagebootst", "the settings or the following MIDI chain are not recreated"),
    ("paletstappen op gerouteerde noten; timing en loslaten afgeleid uit de patch", "palette steps on routed notes; timing and release derived from the patch"),
    ("staat in een lichtketen die uit staat of die de vaste ketenkiezer niet kiest; doet in Ableton niets", "sits in a light chain that is off or that the fixed chain selector does not choose; does nothing in Ableton"),
    ("Iris vereist hier nog ontbrekende MIDI-routering, of gebruikt onbekende instellingen", "Iris needs MIDI routing here that is not covered yet, or uses unknown settings"),
    ("directe macro-0-wissel van de pagina; volgorde en timing niet in Ableton gemeten", "direct macro 0 page change; order and timing not measured in Ableton"),
    ("vloeiende stand, onbekende macro of niet rechtstreeks bereikbare padtrigger", "smooth mode, unknown macro or a pad trigger that cannot be reached directly"),
    ("per druk de volgende noot (toonhoogte + 0, + 1 … tot Count), zoals de patch telt; teller per pad en per pagina; resetten via Multi Reset; niet in Ableton gemeten", "the next note per press (pitch + 0, + 1 … up to Count), as the patch counts; one counter per pad and page; reset with Multi Reset; not measured in Ableton"),
    ("Macro-stand, onbekende instellingen of geen klank na het device", "Macro mode, unknown settings or no sound after the device"),
    ("per druk de volgende noot (toonhoogte + 0, + 1 … tot Cycle Length), zoals de patch telt; teller per pad en per pagina; resetten via Multi Reset; aanslag 127 en 150 ms niet apart nagebootst; niet in Ableton gemeten", "the next note per press (pitch + 0, + 1 … up to Cycle Length), as the patch counts; one counter per pad and page; reset with Multi Reset; velocity 127 and 150 ms not recreated separately; not measured in Ableton"),
    ("MIDI-stand zonder klank of MIDI Effect Rack als laatste device erna", "MIDI mode without a sound or MIDI Effect Rack as the last device after it"),
    ("noot # zet de Multi-tellers terug naar de eerste variant; PadPlay zet daarbij ook andere wisselende varianten terug", "note # resets the Multi counters to the first variant; PadPlay also resets other cycling variants"),
    ("knop # zet de Multi-tellers terug naar de eerste variant; PadPlay zet daarbij ook andere wisselende varianten terug", "button # resets the Multi counters to the first variant; PadPlay also resets other cycling variants"),
    ("staat niet in een keten met één vaste toets", "is not in a chain with one fixed key"),
    ("vaste volgorde van de opgeslagen slots bij indrukken, inclusief lege slots; fase en lichtreset niet in Ableton gemeten", "fixed order of the saved slots on press, including empty slots; phase and light reset not measured in Ableton"),
    ("geen ondersteunde cyclus met één inkomende noot en leesbare lichtbestanden", "no known cycle with one incoming note and readable light files"),
    ("# Drum-Rack-pad(s) staan op \"All Notes\" met een Drum Rack erin: elke noot gaat ongewijzigd door naar die binnenste Drum Rack, waarvan de pads de echte pads zijn; niet in Ableton nagemeten", "# Drum Rack pad{s} are set to \"All Notes\" with a Drum Rack inside: every note passes unchanged to that inner Drum Rack, whose pads are the real pads; not measured in Ableton"),
    ("# klank(en) komen uit een Drum Rack binnen een pad: de pad geeft zijn noot door, zoals in Ableton; afknijpgroepen van de binnenste Drum Rack worden niet nagebootst", "# sound{s} come from a Drum Rack inside a pad: the pad passes its note on, as in Ableton; choke groups of the inner Drum Rack are not recreated"),
    ("Drum Rack binnen een pad", "Drum Rack inside a pad"),
    ("aanslag (lichtkleur) in een lichtketen, ook via rackmacro's; uitgaande noten worden licht. Invoer 127 aangenomen (Mini MK3); niet gemeten in Ableton", "velocity (light colour) in a light chain, also through rack macros; outgoing notes become lights. Input 127 assumed (Mini MK3); not measured in Ableton"),
    ("Up, Down of Diverge met vrije snelheid en Gate; Diverge volgt het Live 11-diagram, vaste macro's volgen opgeslagen waarden; niet gemeten in Ableton", "Up, Down or Diverge with free rate and Gate; Diverge follows the Live 11 diagram, fixed macros follow saved values; not measured in Ableton"),
    ("lengte en start bij indrukken of loslaten in een lichtketen, ook via rackmacro's; gesynchroniseerde lengtes afgeleid (alleen 1/16 bevestigd), niet gemeten in Ableton", "length and start on press or release in a light chain, also through rack macros; synced lengths derived (only 1/16 confirmed), not measured in Ableton"),
    ("Random is in Ableton willekeurig: hier zonder afwijking (het midden van de spreiding), dus elke druk dezelfde kleur", "Random is random in Ableton: here without deviation (the middle of the range), so every press has the same colour"),
    ("Drive/Compand: alleen aanslagen op de uiteinden van de kromme (die blijven vast), de vorm ertussen is niet bekend", "Drive/Compand: only velocities at the ends of the curve (which stay fixed), the shape in between is unknown"),
    ("verschuift een paginawissel (Twist) erna: start bij indrukken of bij het einde van de vorige noot, lengte × Gate; niet gemeten in Ableton", "delays a page change (Twist) after it: starts on press or at the end of the previous note, length × Gate; not measured in Ableton"),
    ("dynamische aanslag vlak voor een Iris: de Iris gebruikt van de aanslag alleen aan/uit en de vaste stand (geen Gate) laat geen noot weg, dus het licht verandert niet (statisch uit de patch afgeleid)", "dynamic velocity just before an Iris: the Iris only uses on/off and the fixed mode (no Gate) drops no notes, so the light does not change (derived statically from the patch)"),
    ("zet elke aanslag op 127; de Launchpad Mini MK3 stuurt al altijd 127, dus dit verandert niets (bij een aanslaggevoelige Launchpad niet nagebootst)", "sets every velocity to 127; the Launchpad Mini MK3 always sends 127, so this changes nothing (not recreated for a velocity-sensitive Launchpad)"),
    ("past de aanslag (de lichtkleur) aan; hier niet nagebootst (dynamische instelling of onbekende plek in de keten)", "changes the velocity (the light colour); not recreated here (dynamic setting or unknown place in the chain)"),
    ("speelt noten na elkaar; deze stijl, gesynchroniseerde snelheid of plek in de keten wordt niet nagebootst", "plays notes one after another; this style, synced rate or place in the chain is not recreated"),
    ("verandert de nootlengte; hier niet nagebootst (dynamische instelling of onbekende plek in de keten)", "changes the note length; not recreated here (dynamic setting or unknown place in the chain)"),
    ("toonhoogte 0 over het hele notenbereik", "pitch 0 over the whole note range"),
    ("vaste notenmapping in een lichtketen; geen dynamische parameters of referentiemeting", "fixed note mapping in a light chain; no dynamic parameters or reference measurement"),
    ("vaste verschuiving: de noot kiest daarna een andere pad of toetszone in het rack erna; de toonhoogte van een Simpler zelf verandert in PadPlay niet mee", "fixed shift: the note then chooses another pad or key zone in the rack after it; the pitch of a Simpler itself does not change in PadPlay"),
    ("de instellingen of positie in de MIDI-keten worden niet nagebootst", "the settings or position in the MIDI chain are not recreated"),
    ("echo's vooraf in de klank, met staart: tijd (sync op het projecttempo of in ms, met offset), terugkoppeling, Dry/Wet, ping-pong en filter; geen modulatie en geen tempowissels; bij pads breekt loslaten of afknijpen de staart af; niet gemeten in Ableton", "echoes rendered into the sound, with tail: time (synced to the project tempo or in ms, with offset), feedback, Dry/Wet, ping-pong and filter; no modulation or tempo changes; on pads, releasing or choking cuts the tail; not measured in Ableton"),
    ("Delay met Freeze of automatisering, of op een spoor of in een keten zonder nagebootste klank", "Delay with Freeze or automation, or on a track or in a chain without a recreated sound"),
    ("Drive, Output en Dry/Wet met één zachte kromme (of harde grens bij Digital Clip), per klank vooraf; Color, oversampling en het verschil tussen de krommen niet; niet lineair, dus bij overlappende klanken anders dan op de som; niet gemeten in Ableton", "Drive, Output and Dry/Wet with one soft curve (or a hard limit for Digital Clip), per sound in advance; not Color, oversampling or the difference between curves; non-linear, so overlapping sounds differ from the mix; not measured in Ableton"),
    ("Saturator met Sinoid Fold of Waveshaper, met automatisering, op een groep of return, of in een keten zonder nagebootste klank", "Saturator with Sinoid Fold or Waveshaper, with automation, on a group or return, or in a chain without a recreated sound"),
    ("returnspoor met hoorbare sends: als parallelle stroom vooraf in elke klank die ernaar stuurt (send-niveau, vóór of na de fader, volume en panorama van de return), met staart; niet-lineaire stappen op het spoor of de groep na de send werken in PadPlay ook op de return-tak; niet gemeten in Ableton", "return track with audible sends: rendered in parallel into every sound that feeds it (send level, pre or post fader, return volume and pan), with tail; non-linear steps on the track or group after the send also affect the return branch in PadPlay; not measured in Ableton"),
    ("staat op een returnspoor met hoorbare sends, maar dit effect zelf wordt in de return-keten niet nagebootst (niet lineair, automatisering, Freeze of binnen een rack); de rest van de return klinkt wel", "sits on a return track with audible sends, but this effect itself is not recreated in the return chain (non-linear, automation, Freeze or inside a rack); the rest of the return does sound"),
    ("staat op een returnspoor met hoorbare sends vanaf sporen waarvan PadPlay de klank niet nabootst (of vanaf een andere return, of met de fader op −∞)", "sits on a return track with audible sends from tracks whose sound PadPlay does not recreate (or from another return, or with the fader at −∞)"),
    ("in Automatisch en Leren volgt het tempo de mastertempo-automatisering van het arrangement; bij vrij spelen zet een druk op deze pad het opgeslagen tempo (met overgang en vertraging van de 2020-versie, in stappen van 50 ms); lichtclips in tellen die daarna starten volgen het nieuwe tempo, lopende clips en klanken niet", "in Autoplay and Learn the tempo follows the master tempo automation of the arrangement; in free play pressing this pad sets the saved tempo (with the ramp and delay of the 2020 version, in 50 ms steps); light clips in beats that start afterwards follow the new tempo, running clips and sounds do not"),
    ("in Automatisch en Leren volgt het tempo de mastertempo-automatisering van het arrangement; bij vrij spelen verandert een druk het tempo niet: het device staat niet in de keten van een pad (bijv. op een eigen MIDI-spoor met een ketenkiezer)", "in Autoplay and Learn the tempo follows the master tempo automation of the arrangement; in free play a press does not change the tempo: the device is not in a pad's chain (for instance on its own MIDI track with a chain selector)"),
    ("geen tempo-automatisering in het arrangement; bij vrij spelen zet een druk op deze pad het opgeslagen tempo (met overgang en vertraging van de 2020-versie, in stappen van 50 ms)", "no tempo automation in the arrangement; in free play pressing this pad sets the saved tempo (with the ramp and delay of the 2020 version, in 50 ms steps)"),
    ("geen tempo-automatisering in het arrangement en niet in de keten van een pad; een druk verandert het tempo niet", "no tempo automation in the arrangement and not in a pad's chain; a press does not change the tempo"),
    ("vaste laag- of hoogdoorlaat vooraf in de klank (12/24 dB, Clean); resonantie benaderd; niet gemeten in Ableton", "fixed low-pass or high-pass rendered into the sound (12/24 dB, Clean); resonance approximated; not measured in Ableton"),
    ("Auto Filter met LFO, envelop, drive, ander circuit of filtertype, automatisering, of buiten de keten van een pad", "Auto Filter with LFO, envelope, drive, another circuit or filter type, automation, or outside a pad's chain"),
    ("Peak-compressor op de som van het spoor: drempel, ratio, zachte knie, attack, release, Dry/Wet en makeup; automatische makeup aangenomen (0 dBFS blijft 0 dBFS); een sidechain zonder bron telt als uit; niet gemeten in Ableton", "peak compressor on the track mix: threshold, ratio, soft knee, attack, release, Dry/Wet and makeup; automatic makeup assumed (0 dBFS stays 0 dBFS); a sidechain without a source counts as off; not measured in Ableton"),
    ("Compressor buiten de som van het audiospoor, in RMS- of Expand-stand, met automatisering of met een sidechain van een ander spoor", "Compressor outside the audio track mix, in RMS or Expand mode, with automation or with a sidechain from another track"),
    ("galm op een groepsspoor vooraf berekend in elke klank van de sporen in die groep, met staart; alleen op de droge tak (een send gaat in Ableton buiten de groep om); geen vroege reflecties of chorus; niet gemeten in Ableton", "reverb on a group track rendered into every sound of the tracks in that group, with tail; only on the dry branch (in Ableton a send bypasses the group); no early reflections or chorus; not measured in Ableton"),
    ("galm op spoorniveau vooraf berekend in elke klank van dat spoor (pads of audioclips op de tijdlijn), met staart; galmtijd, voorvertraging, grootte, Dry/Wet, invoerfilter en high shelf; geen vroege reflecties of chorus; niet-lineaire effecten ervoor (Compressor, Phaser) tellen niet mee; niet gemeten in Ableton", "track reverb rendered into every sound of that track (pads or audio clips on the timeline), with tail; decay, pre-delay, size, Dry/Wet, input filter and high shelf; no early reflections or chorus; non-linear effects before it (Compressor, Phaser) are not included; not measured in Ableton"),
    ("galm op een spoor zonder nagebootste klanken, met Freeze of met automatisering", "reverb on a track without recreated sounds, with Freeze or with automation"),
    ("galm vooraf berekend in de klank van de pad, met staart: galmtijd, voorvertraging, grootte, Dry/Wet, invoerfilter en high shelf; geen vroege reflecties of chorus, en loslaten of afknijpen breekt de staart af; niet gemeten in Ableton", "reverb rendered into the pad's sound, with tail: decay, pre-delay, size, Dry/Wet, input filter and high shelf; no early reflections or chorus, and releasing or choking cuts the tail; not measured in Ableton"),
    ("galm staat in een rackketen die geen klank van een pad is; vereist een eigen audiobus voor die keten", "the reverb is in a rack chain that is not a pad's sound; it would need its own audio bus"),
    ("stuurt zijn lichten naar {} ({}); de # devices op dit spoor gaven geen lichten die PadPlay kan omzetten", "sends its lights to {} ({}); the # device{s} on this track gave no lights PadPlay can convert"),
    ("stuurt zijn lichten naar {} ({}); omgezet als aparte lichtset (# knoppen) die je in de speler kunt kiezen in plaats van de hoofdlichten", "sends its lights to {} ({}); converted into a separate light set (# button{s}) you can choose in the player instead of the main lights"),
    ("een andere Launchpad", "another Launchpad"),
    ("een ander MIDI-apparaat", "another MIDI device"),
    ("standaard niet gespeeld", "not played by default"),
    ("in Ableton reageert het op de knoppen van {}, hier op dezelfde knoppen van jouw Launchpad", "in Ableton it responds to the buttons of {}, here to the same buttons on your Launchpad"),
    ("devices op dit spoor ({}) bewerken alleen wat naar Apollo gaat, Apollo's lichten zijn per toets doorgerekend", "devices on this track ({}) only change what goes to Apollo, Apollo's lights are calculated per key"),
    ("de Set stuurt niets naar Apollo, aangenomen is dat Apollo de Launchpad zelf leest", "the Set sends nothing to Apollo, so Apollo is assumed to read the Launchpad itself"),
    ("geen .approj-bestand in de projectmap; de lichten staan in Apollo Studio", "no .approj file in the project folder; the lights are in Apollo Studio"),
    ("meerdere .approj-bestanden en geen met (een deel van) de naam van de Set", "several .approj files and none with (part of) the name of the Set"),
    ("{} kon niet gelezen worden (te groot of onbekend formaat)", "{} could not be read (too large or unknown format)"),
    ("lichten uit {} (Apollo Studio, statisch doorgerekend): # knoppen op # pagina's", "lights from {} (Apollo Studio, calculated in advance): # button{s} on # page{s}"),
    ("lichten uit {} (Apollo Studio, statisch doorgerekend): # knoppen", "lights from {} (Apollo Studio, calculated in advance): # button{s}"),
    ("Apollo-pagina's volgen de pagina's van de Set", "Apollo pages follow the pages of the Set"),
    ("# knoppen op Apollo-pagina's die de Set niet heeft", "# button{s} on Apollo pages that the Set does not have"),
    ("niet tegen Apollo gemeten", "not measured against Apollo"),
    // Max for Live-devices.
    ("Macro-stand of onbekende instellingen; alleen de Note-stand vóór klanken wordt nagebootst", "Macro mode or unknown settings; only Note mode before sounds is recreated"),
    ("een druk zet alle Multi-tellers terug naar het begin", "a press resets all Multi counters"),
    ("lichten komen uit Apollo Studio; geen .approj-bestand naast de Set gevonden", "the lights come from Apollo Studio; no .approj file found next to the Set"),
    ("paginaknoppen 1–8 in de rechterkolom", "page buttons 1–8 in the right column"),
    ("automatisch naar een pagina na een druk, met vertraging", "goes to a page automatically after a press, with a delay"),
    ("na een druk naar een vaste pagina (zelfde instellingen als Auto-Page)", "goes to a fixed page after a press (same settings as Auto-Page)"),
    ("vereist een directe paginaopdracht naar een herkende paginamacro", "needs a direct page command to a recognised page macro"),
    ("wisselt per druk naar het volgende lichtbestand (volgorde afgeleid uit het project)", "switches to the next light file on each press (order derived from the project)"),
    ("vereist een vaste cycluslengte, indrukken als trigger en een route met één inkomende noot", "needs a fixed cycle length, press as trigger and a route with one incoming note"),
    ("wisselt per druk naar de volgende keten van het Instrument Rack (afgeleid uit het project)", "switches to the next chain of the Instrument Rack on each press (derived from the project)"),
    ("speelt het originele lichtbestand af in tellen; in Automatisch volgt het de tempowissels van het arrangement", "plays the original light file in beats; in Autoplay it follows the tempo changes of the arrangement"),
    ("deze versie of instellingen van MIDIFire worden nog niet gelezen", "this version or these settings of MIDIFire cannot be read yet"),
    ("onbekend MIDI-slot of onbekende choke-instelling", "unknown MIDI slot or choke setting"),
    ("lichtlagen: per kanaal en noot de bovenste laag die aan staat (afgeleid uit de patch)", "light layers: per channel and note the top layer that is on (derived from the patch)"),
    ("gegenereerde rimpeleffecten worden niet nagebootst", "generated ripple effects are not recreated"),
    ("gegenereerde kleureffecten (kleurtabellen) worden niet nagebootst", "generated colour effects (colour tables) are not recreated"),
    ("hoort bij de Resonator", "belongs to the Resonator"),
    ("kleur van de tutorialaanwijzingen", "colour of the tutorial hints"),
    ("PadPlay verbindt en vertaalt de Launchpad zelf", "PadPlay connects and translates the Launchpad itself"),
    ("zet de gekozen Launchpad in de juiste stand en vertaalt kleuren voor oudere modellen; PadPlay stuurt de Mini MK3 zelf aan en geeft het palet ongewijzigd door (Color Imitation Mode niet nagebootst)", "puts the chosen Launchpad in the right mode and translates colours for older models; PadPlay controls the Mini MK3 itself and passes the palette on unchanged (Color Imitation Mode not recreated)"),
    ("hulpmiddel om kleuren in lichtclips te bewerken tijdens het maken; speelt zelf geen licht of klank", "a tool for editing colours in light clips; plays no lights or sounds itself"),
    ("Ableton-bediening (transport, opnemen, maskers) wordt niet uitgevoerd", "Ableton controls (transport, recording, masks) are not carried out"),
    ("oefenschakelaar; wat hij aan doet is onbekend", "practice switch; what it does when on is unknown"),
    ("lichtnoten 28–35 op de bovenste rij (de patch zet ze om naar CC 91–98), andere noten ongewijzigd door", "light notes 28–35 on the top row (the patch converts them to CC 91–98), other notes pass unchanged"),
    ("kleurtabel voor video-opnames; de Launchpad gebruikt zijn eigen palet", "colour table for video recordings; the Launchpad uses its own palette"),
    ("onbekend Max for Live-device", "unknown Max for Live device"),
    ("staat uit in het project en doet dan niets", "is off in the project and then does nothing"),
    ("origineel MIDI-lichtbestand bij pad-aanslag; aparte timing, stopgedrag en remix nog niet volledig nagebootst", "original MIDI light file on a pad press; separate timing, stop behaviour and remix not fully recreated yet"),
    ("originele MIDI-lichtclip en gedeelde choke-groep; aanslagfilters en timing nog niet vergeleken met Ableton", "original MIDI light clip and shared choke group; velocity filters and timing not compared with Ableton yet"),
    ("afwijkende instellingen (loslaten of geen multi-sample-modus); gedrag onbekend", "different settings (release or no multi-sample mode); behaviour unknown"),
    ("opgeslagen instellingen niet gevonden; functies niet nagebootst", "saved settings not found; functions not recreated"),
    ("alle opgeslagen functies staan uit", "all saved functions are off"),
    ("geen bekende functie aan", "no known function is on"),
    ("nagebootst: {}", "recreated: {}"),
    ("niet nodig: {}", "not needed: {}"),
    ("ontbreekt: {}", "missing: {}"),
    ("{} bij spoorkeuze (alleen als je in Ableton een ander spoor kiest; dat bestaat niet in PadPlay)", "{} on track selection (only when you choose another track in Ableton; PadPlay has no such thing)"),
    ("{} (knop zonder plek op de Launchpad)", "{} (button without a place on the Launchpad)"),
    ("{} (noot #)", "{} (note #)"),
    ("{} (bij afspeelstart)", "{} (when playback starts)"),
    ("{} (bij afspeelstop)", "{} (when playback stops)"),
    ("{} (bij afspeelstart en -stop)", "{} (when playback starts and stops)"),
    ("{} (bij paginawissel)", "{} (on a page change)"),
    ("{} bij afspeelstart (zou het afspelen direct weer omkeren; niet uitgevoerd)", "{} when playback starts (would undo playback at once; not carried out)"),
    ("{} bij afspeelstop (zou het afspelen direct weer omkeren; niet uitgevoerd)", "{} when playback stops (would undo playback at once; not carried out)"),
    ("{} bij afspeelstart en -stop (zou het afspelen direct weer omkeren; niet uitgevoerd)", "{} when playback starts and stops (would undo playback at once; not carried out)"),
    ("lichten stoppen", "stop lights"),
    ("tellers resetten", "reset counters"),
    ("afspelen starten", "start playback"),
    ("afspelen stoppen", "stop playback"),
    ("afspelen aan/uit", "playback on/off"),
    ("afspelen (onbekende stand)", "playback (unknown mode)"),
    ("naar pagina #", "go to page #"),
    ("naar pagina (onbekende pagina)", "go to page (unknown page)"),
    ("automatisering weer aan (PadPlay volgt de automatisering altijd)", "re-enable automation (PadPlay always follows the automation)"),
    ("opnemen in Ableton", "recording in Ableton"),
    ("tempo terugzetten naar # BPM (gelijk aan het projecttempo)", "reset the tempo to # BPM (the same as the project tempo)"),
    ("tempo terugzetten naar # BPM (PadPlay verandert het tempo niet vanaf een knop)", "reset the tempo to # BPM (PadPlay does not change the tempo from a button)"),
    ("tempo terugzetten (onbekend tempo)", "reset the tempo (unknown tempo)"),
    ("kleurtabel voor Video Palette (niet voor de Launchpad)", "colour table for Video Palette (not for the Launchpad)"),
    ("afwijkende tabellen of instellingen van Resonator v1.0", "different tables or settings of Resonator v1.0"),
    ("alleen menu First, geen Inverse, Time en Gradients met losse rechte richtingen worden nagebootst", "only the First menu, no Inverse, and Time and Gradients with separate straight directions are recreated"),
    ("geen opgeslagen instellingen", "no saved settings"),
    ("afwijkende kleur- of vormtabellen", "different colour or shape tables"),
    ("onbekende Resonator-versie", "unknown Resonator version"),
    ("onbekende of ongeldige instelling", "unknown or invalid setting"),
    ("Launchpad Position is niet 13 (midden): verschoven coördinaten in een opstelling met meer Launchpads worden niet nagebootst", "Launchpad Position is not 13 (centre): shifted coordinates in a setup with several Launchpads are not recreated"),
    ("Device is niet Launchpad (Launchpad Extended, Piano of Raw MIDI)", "Device is not Launchpad (Launchpad Extended, Piano or Raw MIDI)"),
    ("afwijkende menu-instelling in een timingblok", "different menu setting in a timing block"),
    // Apollo.
    ("Apollo: {}", "Apollo: {}"),
    ("Tempo # BPM valt buiten 20–400; PadPlay gebruikt 120", "Tempo # BPM is outside 20–400; PadPlay uses 120"),
    ("Apollo-versie # is nieuwer dan PadPlay kent (#); onbekende velden kunnen verkeerd gelezen zijn", "Apollo version # is newer than PadPlay knows (#); unknown fields may have been read wrongly"),
    ("# spoor/sporen zijn uitgeschakeld of horen bij een andere Launchpad en spelen niet mee", "# track{s} are switched off or belong to another Launchpad and do not play"),
    ("Een spoor is in Apollo gedraaid ingesteld; PadPlay speelt het project zonder draaiing", "A track is rotated in Apollo; PadPlay plays the project without rotation"),
    ("Sommige effecten maken meer dan # lichtgebeurtenissen per druk; de rest is afgekapt", "Some effects create more than # light events per press; the rest was cut off"),
    ("# knop(pen) hebben meer dan # varianten (Multi); alleen de eerste # worden gespeeld", "# button{s} have more than # variants (Multi); only the first # are played"),
    ("# lichtgebeurtenissen gebruiken plekken die deze Launchpad niet heeft (hoeken, logo, modusknop) en worden niet getoond", "# light event{s} use places this Launchpad does not have (corners, logo, mode button) and are not shown"),
    ("Een Output-device stuurt licht naar een andere Launchpad; dat licht wordt niet getoond", "An Output device sends lights to another Launchpad; those lights are not shown"),
    ("Apollo-projecten bevatten alleen licht, geen geluid", "Apollo projects only contain lights, no sound"),
    ("# lichtclips, # gebeurtenissen (RGB)", "# light clip{s}, # event{s} (RGB)"),
    ("Geen tutorial in een Apollo-project", "Apollo projects have no tutorial"),
    ("Geen opgenomen uitvoering in een Apollo-project", "Apollo projects have no recorded performance"),
    ("uitgeschakeld in Apollo", "switched off in Apollo"),
    ("indrukken en loslaten", "press and release"),
    ("pinch (tijdsvervorming) genegeerd; lus stopt bij loslaten, uiterlijk na 30 s", "pinch (time warp) ignored; the loop stops on release, after 30 s at most"),
    ("pinch (tijdsvervorming) genegeerd", "pinch (time warp) ignored"),
    ("lus stopt bij loslaten, uiterlijk na 30 s", "the loop stops on release, after 30 s at most"),
    ("kleurverloop met 60 stappen per seconde; curves anders dan lineair benaderd", "fade with 60 steps per second; curves other than linear approximated"),
    ("herhalen tijdens vasthouden, uiterlijk 30 s", "repeats while held, for 30 s at most"),
    ("willekeurige keuze wordt vaste volgorde", "random choice becomes a fixed order"),
    ("teller per knop in plaats van gedeeld door alle knoppen", "one counter per button instead of one shared by all buttons"),
    ("volgende keten per druk", "next chain on each press"),
    ("andere knoppen in dezelfde groep worden niet afgekapt", "other buttons in the same group are not cut off"),
    ("lagen: laatste kleur wint", "layers: the last colour wins"),
    ("mengmodus genegeerd; laatste kleur wint", "blend mode ignored; the last colour wins"),
    ("verschuiving volgens aangenomen regels", "shift follows assumed rules"),
    ("kopieën volgens aangenomen verschuivingsregels", "copies follow assumed shift rules"),
    ("animatie niet nagebootst: alle kopieën tegelijk", "animation not recreated: all copies at once"),
    ("kleurbewerking; volgorde van de instellingen aangenomen", "colour adjustment; order of the settings assumed"),
    ("per pagina (elke waarde van de paginamacro is een pagina)", "per page (each value of the page macro is a page)"),
    ("gebruikt de beginwaarde van de macro", "uses the initial value of the macro"),
    ("alleen naar dezelfde Launchpad", "only to the same Launchpad"),
    ("zet de paginamacro: wisselt naar die pagina na de lichten van de druk", "sets the page macro: switches to that page after the lights of the press"),
    ("wisselt een tweede macro; alleen de paginamacro wordt gevolgd", "changes a second macro; only the page macro is followed"),
    ("een druk wist de lichten en/of zet de Multi-tellers terug (stand 0 = lichten, 1 = Multi, 2 = beide, aangenomen); geldt op elke pagina", "a press clears the lights and/or resets the Multi counters (mode 0 = lights, 1 = Multi, 2 = both, assumed); applies to every page"),
    // UniPack.
    ("Gemaakt voor een raster van {}; PadPlay speelt alleen het 8×8-deel", "Made for a {} grid; PadPlay only plays the 8×8 part"),
    ("klank per knop; meerdere regels wisselen per druk", "sound per button; several lines alternate per press"),
    ("keySound herhalen tijdens vasthouden (loop 0)", "keySound repeat while held (loop 0)"),
    ("herhaalt tot loslaten", "repeats until release"),
    ("keySound meermaals afspelen (loop > 1)", "keySound play several times (loop > 1)"),
    ("speelt één keer", "plays once"),
    ("Wormhole (ketenwissel na een druk)", "Wormhole (chain change after a press)"),
    ("wisselt 100 ms na de druk van keten", "changes chain 100 ms after the press"),
    ("RGB- en paletkleuren; meerdere bestanden wisselen per druk", "RGB and palette colours; several files alternate per press"),
    ("keyLED herhalen (loop > 1)", "keyLED repeat (loop > 1)"),
    ("uitgeschreven herhalingen", "repeats written out"),
    ("keyLED eindeloos (loop 0)", "keyLED endless (loop 0)"),
    ("één cyclus wordt herhaald tot loslaten", "one cycle repeats until release"),
    ("opgenomen uitvoering, inclusief ketenwissels", "recorded performance, including chain changes"),
    ("Een tekstbestand is geen UTF-8 (waarschijnlijk Koreaans CP949); namen met zulke tekens kunnen niet gevonden worden", "A text file is not UTF-8 (probably Korean CP949); names with such characters cannot be found"),
    ("# regel(s) in keySound zijn onleesbaar en overgeslagen", "# line{s} in keySound could not be read and were skipped"),
    ("# bestand(en) in keyLED hebben geen geldige naam (keten x y) en zijn overgeslagen", "# file{s} in keyLED have no valid name (chain x y) and were skipped"),
    ("# verwijzing(en) naar plekken die deze Launchpad niet heeft (logo of buiten 8×8) worden niet gebruikt", "# reference{s} to places this Launchpad does not have (logo or outside 8×8) are not used"),
    ("# onbekende of onleesbare opdracht(en) in keyLED/autoPlay overgeslagen", "# unknown or unreadable command{s} in keyLED/autoPlay skipped"),
    ("# ketenopdracht(en) binnen keyLED-bestanden worden genegeerd", "# chain command{s} inside keyLED files are ignored"),
    ("# lichteffect(en) hebben meer dan # gebeurtenissen; de rest is afgekapt", "# light effect{s} have more than # events; the rest was cut off"),
    ("# knop(pen) hebben meer dan # klanken of lichteffecten; alleen de eerste # worden gebruikt", "# button{s} have more than # sounds or light effects; only the first # are used"),
    ("# lichteffecten, # gebeurtenissen", "# light effect{s}, # event{s}"),
    ("UniPack heeft geen aparte tutorial; Leren gebruikt autoPlay als die er is", "UniPack has no separate tutorial; Learn uses autoPlay if there is one"),
    ("Geen autoPlay-bestand", "No autoPlay file"),
    ("# knopdrukken uit autoPlay", "# button presses from autoPlay"),
    // Ruim sjabloon, dus als laatste: "Volume van Utility (spoor …)".
    ("{} van {} ({})", "{} of {} ({})"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    fn english(s: &str) -> String {
        crate::i18n::set(Language::English);
        text(s)
    }

    /// Elke plek in de Nederlandse zin komt ook in de Engelse terug, in dezelfde volgorde.
    #[test]
    fn every_english_text_has_the_same_blanks() {
        for (nl, en) in TEXTS {
            let blanks = |s: &str| -> Vec<char> { s.replace("{s}", "").chars().filter(|c| matches!(c, '#' | '{')).collect() };
            assert_eq!(blanks(nl), blanks(en), "{nl}");
        }
    }

    #[test]
    fn stored_texts_are_shown_in_the_chosen_language() {
        // In het Nederlands blijft alles precies zoals het bewaard is.
        crate::i18n::set(Language::Dutch);
        assert_eq!(text("12 klanken op 8 knoppen"), "12 klanken op 8 knoppen");
        assert_eq!(english("12 klanken op 8 knoppen"), "12 sounds on 8 buttons");
        assert_eq!(english("1 klanken op 1 knoppen"), "1 sound on 1 button");
        assert_eq!(english("Pagina's"), "Pages");
        assert_eq!(english("Pagina 3"), "Page 3");
        assert_eq!(english("MidiVelocity (licht)"), "MidiVelocity (light)");
        // Wat van de maker zelf is, blijft staan.
        assert_eq!(english("Drop It Like This"), "Drop It Like This");
    }

    #[test]
    fn combined_texts_are_translated_piece_by_piece() {
        assert_eq!(
            english(
                "5 originele lichtbestanden op 40 pads; Iris na een route die PadPlay niet volgt, niet nagebootst (pagina 7: spoor \"Lights\" › keten \"A\" (toets 5) → knop 5; pagina 8: spoor \"Lights\"); niet alle Depths-lichtlagen gelezen; daar wint de laatste kleur"
            ),
            "5 original light files on 40 pads; Iris after a route PadPlay does not follow, not recreated (page 7: track \"Lights\" › chain \"A\" (key 5) → button 5; page 8: track \"Lights\"); not all Depths light layers could be read; the last colour wins there"
        );
        assert_eq!(
            english("nagebootst: lichten stoppen (noot 91), naar pagina 2 (bij afspeelstart); niet nodig: opnemen in Ableton"),
            "recreated: stop lights (note 91), go to page 2 (when playback starts); not needed: recording in Ableton"
        );
        assert_eq!(english("4 pagina's via de rechterkolom, 3 pads wisselen automatisch"), "4 pages on the right column, 3 pads switch automatically");
        assert_eq!(english("Niet afgespeelde automatisering: Volume van Utility (spoor \"Bass\") en 3 meer"), "Automation that is not played: Volume of Utility (track \"Bass\") and 3 more");
    }

    /// Het rapport van een omgezette UniPack staat helemaal in het Engels.
    #[test]
    fn a_unipack_report_is_fully_translated() {
        let dir = std::env::temp_dir().join(format!("padplay_shown_{}", std::process::id()));
        crate::project::unipack::tests::sample_pack(&dir);
        let p = crate::project::unipack::convert(&dir, &crate::project::limits::Limits::default()).unwrap().conv.project;
        let _ = std::fs::remove_dir_all(&dir);
        crate::i18n::set(Language::English);
        let r = &p.report;
        let all = r.areas.iter().flat_map(|a| [&a.name, &a.detail]).chain(r.issues.iter().map(|i| &i.text)).chain(r.devices.iter().map(|d| &d.note)).chain(p.pages.iter().map(|p| &p.name));
        for s in all.filter(|s| !s.is_empty()) {
            assert!(whole(s, 0).is_some(), "geen vertaling: {s}");
        }
    }
}
