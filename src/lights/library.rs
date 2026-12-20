//! De grote presetlijst: 10.000 patronen die in beweging van elkaar verschillen. `presets.bin` is
//! gekozen door `tools/presets`; hier krijgen ze een naam, kleuren, tempo en een plek in de lijst.

use super::fx::{LightFx, Palette, Shape, Stops};
use super::pattern::{self, Code, Family};
use super::presets::{Category, Preset};
use crate::device::Rgb;
use std::collections::HashMap;

/// De gekozen patronen, vier bytes per stuk. Opeenvolgende patronen zijn steeds van een andere soort.
const CHOSEN: &[u8] = include_bytes!("presets.bin");

/// Kleurensets: naam en kleuren, van de kop (fel) naar de staart.
#[rustfmt::skip]
const SETS: [(&str, &[u32]); 78] = [
    ("Lava", &[0xFFE680, 0xFF7A00, 0xFF1400, 0x5A0000]),
    ("Oceaan", &[0xB4FFFF, 0x00C8FF, 0x003CFF, 0x00148C]),
    ("Neon", &[0xFF00C8, 0x7800FF, 0x00DCFF]),
    ("Jungle", &[0xE6FF50, 0x50FF00, 0x00A01E, 0x00461E]),
    ("Zonsondergang", &[0xFFDC50, 0xFF5000, 0xFF0064, 0x6400B4]),
    ("IJskristal", &[0xFFFFFF, 0x96DCFF, 0x0078FF]),
    ("Snoep", &[0xFF64C8, 0xFFFFFF, 0x64DCFF]),
    ("Giftig", &[0xF0FF00, 0x78FF00, 0x7800C8]),
    ("Goud", &[0xFFFFC8, 0xFFC800, 0xC85000]),
    ("Middernacht", &[0xC8C8FF, 0x5032FF, 0x1400A0]),
    ("Watermeloen", &[0xFF5078, 0xFF1432, 0x00DC3C]),
    ("Koraal", &[0xFFC8A0, 0xFF5A46, 0x00B4B4]),
    ("Elektrisch", &[0xFFFFFF, 0xFFFF00, 0x0050FF]),
    ("Kersenbloesem", &[0xFFFFFF, 0xFFA0C8, 0xFF2878]),
    ("Vuurvlieg", &[0xFFFF78, 0xB4DC00, 0x143C00]),
    ("Rood en blauw", &[0xFF0014, 0x0028FF]),
    ("Groen en paars", &[0x00FF50, 0xA000FF]),
    ("Oranje en turquoise", &[0xFF7800, 0x00DCC8]),
    ("Geel en roze", &[0xFFE600, 0xFF2896]),
    ("Wit en rood", &[0xFFFFFF, 0xFF0000]),
    ("Wit en blauw", &[0xFFFFFF, 0x0046FF]),
    ("Wit en groen", &[0xFFFFFF, 0x00FF32]),
    ("Wit en paars", &[0xFFFFFF, 0x9600FF]),
    ("Regenboog", &[0xFF0000, 0xFFA000, 0xFFFF00, 0x00FF00, 0x0078FF, 0xA000FF]),
    ("Pastel", &[0xFFB4B4, 0xFFF0A0, 0xB4FFB4, 0xAAD2FF, 0xE6B4FF]),
    ("Vuurwerkmix", &[0xFFFFFF, 0xFF1E1E, 0xFFC800, 0x00A0FF]),
    ("Carnaval", &[0xFF0000, 0xFFDC00, 0x00C800]),
    ("Retro", &[0xFF6400, 0xFFDC64, 0x00A08C, 0x8C1E50]),
    ("Arcade", &[0xFFFF00, 0xFF0078, 0x00C8FF]),
    ("Matrix", &[0xC8FFC8, 0x00FF46, 0x004614]),
    ("Bloedmaan", &[0xFF7850, 0xE60000, 0x500014]),
    ("Violet", &[0xF0C8FF, 0xB400FF, 0x4600A0]),
    ("Turquoise", &[0xC8FFF0, 0x00F0C8, 0x00788C]),
    ("Limoen", &[0xFFFFB4, 0xC8FF00, 0x50A000]),
    ("Perzik", &[0xFFE6C8, 0xFF965A, 0xFF3C50]),
    ("Frambozen", &[0xFFB4DC, 0xFF0078, 0x780046]),
    ("Saffier", &[0xA0C8FF, 0x0050FF, 0x0000A0]),
    ("Smaragd", &[0xB4FFD2, 0x00DC64, 0x005A46]),
    ("Robijn", &[0xFFB4B4, 0xFF0028, 0x78001E]),
    ("Amber", &[0xFFF0B4, 0xFFA000, 0x8C3200]),
    ("Koper", &[0xFFD2AA, 0xFF6E28, 0x7D280A]),
    ("Zilver", &[0xFFFFFF, 0xB4C8DC, 0x5A6E8C]),
    ("Tropisch", &[0xFFF000, 0xFF5000, 0xFF00A0, 0x00DCB4]),
    ("Lagune", &[0xF0FFB4, 0x00E6A0, 0x008CDC]),
    ("Poollicht", &[0xB4FF78, 0x00FFA0, 0x00A0FF, 0x8C00FF]),
    ("Galaxie", &[0xFFFFFF, 0xFF50C8, 0x6414FF, 0x0A0078]),
    ("Duivels", &[0xFFFF64, 0xFF0000, 0x3C0000]),
    ("Mint", &[0xFFFFFF, 0x78FFC8, 0x00C896]),
    ("Kauwgom", &[0xFF78DC, 0x00D2FF, 0xFFFF64]),
    ("Avondblauw", &[0xFFC878, 0xFF5A64, 0x283CC8]),
    ("Zeewier", &[0xC8FF8C, 0x00B478, 0x00508C]),
    ("Plutonium", &[0xFFFFFF, 0x78FF00, 0x00B4FF]),
    ("Politie", &[0xFF0000, 0xFFFFFF, 0x0000FF]),
    ("Bosbes", &[0xD2B4FF, 0x5A3CFF, 0xC80082]),
    ("Citroen", &[0xFFFFFF, 0xFFFF1E, 0xFFB400]),
    ("Sinaasappel", &[0xFFE678, 0xFF8200, 0xDC2800]),
    ("Aardbei", &[0xFFFFFF, 0xFF3246, 0x00B432]),
    ("Pauw", &[0x00FFD2, 0x0064FF, 0x8C00DC, 0x00C83C]),
    ("Flamingo", &[0xFFDCDC, 0xFF6E96, 0xFF3C00]),
    ("Dolfijn", &[0xDCF5FF, 0x5AB4F0, 0x1E64B4]),
    ("Kampvuur", &[0xFFFFC8, 0xFFB400, 0xFF3200, 0x320A3C]),
    ("Bliksemnacht", &[0xFFFFFF, 0xC8B4FF, 0x1E0096]),
    ("Disco", &[0xFF0096, 0xFFDC00, 0x00FF78, 0x0096FF, 0xB400FF]),
    ("Discokoel", &[0x00FFFF, 0x0064FF, 0xC800FF, 0xFF0096]),
    ("Discowarm", &[0xFFFF00, 0xFF9600, 0xFF003C, 0xFF00C8]),
    ("Synthwave", &[0xFFDC3C, 0xFF2878, 0x8200DC, 0x00C8FF]),
    ("Cyber", &[0xFFF000, 0x00FFFF, 0xFF0064]),
    ("Hologram", &[0xB4FFFF, 0xC8A0FF, 0xFFB4E6]),
    ("Kerst", &[0xFF0A14, 0xFFFFFF, 0x00C828]),
    ("Halloween", &[0xFF7800, 0x8C00FF, 0x50FF00]),
    ("Lente", &[0xFFFF8C, 0x8CFF64, 0xFF8CC8]),
    ("Herfst", &[0xFFC800, 0xFF6400, 0xA01E00, 0x5A7800]),
    ("Winterzon", &[0xFFF5D2, 0xFFBE78, 0x64AAFF]),
    ("Zomer", &[0xFFFF00, 0xFF6E00, 0x00BEFF]),
    ("Rozentuin", &[0xFFC8D2, 0xFF0046, 0x008C32]),
    ("Grasveld", &[0xFFFF50, 0x3CDC00, 0x008C3C]),
    ("Koningsblauw", &[0xFFD200, 0x0032FF, 0x3200A0]),
    ("Inkt", &[0x78A0FF, 0x1E28DC, 0x500078]),
];

/// Sets met de kleur van de pad zelf: naam en de kleur waar hij naartoe verloopt.
const FROM_PAD: [(&str, u32); 10] = [
    ("Padkleur", 0xFFFFFF),
    ("Padkleur en blauw", 0x0028FF),
    ("Padkleur en rood", 0xFF0000),
    ("Padkleur en paars", 0x8200FF),
    ("Padkleur en goud", 0xFFAA00),
    ("Padkleur en groen", 0x00DC32),
    ("Padkleur en roze", 0xFF2896),
    ("Padkleur en turquoise", 0x00D2C8),
    ("Padkleur en nacht", 0x1E005A),
    ("Padkleur en zilver", 0xA0B4D2),
];

fn rgb(v: u32) -> Rgb {
    Rgb::new((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn category(kind: u8) -> Category {
    match kind {
        0..=3 | 6..=8 | 38 | 42 | 44 | 47..=49 | 51 | 62 => Category::Waves,
        4 | 5 | 39 | 52 | 53 | 59 | 60 | 67 | 86 => Category::Turning,
        9..=17 | 34..=36 | 45 | 46 | 50 | 57 | 58 | 61 => Category::Strokes,
        18..=24 | 40 | 41 | 55 | 77 | 78 => Category::Paths,
        25..=33 | 37 | 43 | 54 | 56 | 63 => Category::Mosaic,
        68 | 69 | 79..=81 | 83..=85 => Category::Falling,
        87 => Category::Games,
        64..=91 => Category::Orbits,
        92..=111 => Category::Beams,
        127 | 128 | 131..=134 | 138 | 140..=144 => Category::Rhythm,
        112..=159 => Category::Flow,
        160..=223 => Category::Pictures,
        _ => Category::Games,
    }
}

/// Extra zoekwoorden: hoe het beweegt.
fn movement_words(c: Code) -> &'static str {
    match (c.family(), c.motion) {
        (Family::Order, 0 | 1) => "naar buiten golf",
        (Family::Order, 2 | 3) => "naar binnen",
        (Family::Order, 4 | 5) => "vullen",
        (Family::Order, 6 | 7) => "heen en terug",
        (Family::Order, 8 | 15) => "golven achter elkaar",
        (Family::Order, 9) => "stappen",
        (Family::Order, 10) => "van twee kanten",
        (Family::Order, 11) => "leeglopen verdwijnen",
        (Family::Order, 12) => "versnellen flits",
        (Family::Order, 13) => "stuiteren",
        (Family::Order, _) => "fonkelen",
        (Family::Movers, _) => "bewegende stippen staart",
        (Family::Lines, _) => "lijnen laser",
        (Family::Flow, _) => "doorlopend",
        (Family::Picture, _) => "plaatje icoon",
        (Family::Sim, _) => "simulatie spel",
    }
}

/// De naam van een kleur, om op te zoeken.
fn color_word(c: Rgb) -> &'static str {
    let [r, g, b] = c.to_f32();
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 0.2 * max {
        return "wit";
    }
    match (super::fx::hue_of(c) * 360.0) as i32 {
        0..=14 | 346.. => "rood",
        15..=42 => "oranje",
        43..=68 => "geel",
        69..=158 => "groen",
        159..=195 => "turquoise",
        196..=254 => "blauw",
        255..=296 => "paars",
        _ => "roze",
    }
}

/// Alle patronen als presets.
pub(super) fn build() -> Vec<Preset> {
    const SPEEDS: [f32; 8] = [0.65, 0.8, 0.9, 1.0, 1.0, 1.15, 1.35, 1.7];
    let sets = SETS.len() + FROM_PAD.len();
    let mut used: HashMap<u8, usize> = HashMap::new();
    let mut out = Vec::with_capacity(CHOSEN.len() / 4);
    for (i, raw) in CHOSEN.as_chunks::<4>().0.iter().enumerate() {
        let number = u32::from_le_bytes(*raw);
        let code = Code::unpack(number);
        // Elke soort loopt in een eigen volgorde langs de kleurensets: zo is elke naam uniek en
        // krijgt geen enkele soort twee keer dezelfde kleuren.
        let nth = used.entry(code.kind).or_default();
        let set = (usize::from(code.kind) * 31 + *nth * 37) % sets;
        *nth += 1;
        let speed = SPEEDS[(number.wrapping_mul(0x9E37_79B1) >> 29) as usize];
        let mut fx = LightFx { pattern: number, speed, ..LightFx::new(Shape::Pattern, Rgb::CYAN) };
        let mut pad_color = false;
        let set_name = if let Some((name, colors)) = SETS.get(set) {
            let colors: Vec<Rgb> = colors.iter().map(|c| rgb(*c)).collect();
            fx.color = colors[0];
            fx.color2 = colors[colors.len() - 1];
            // Een plaatje of stroming mag van kleur veranderen terwijl hij loopt.
            fx.palette = if code.map == 7 || (code.loops() && i % 3 == 0) { Palette::MultiFlow } else { Palette::Multi };
            fx.hard = code.map == 4 || code.map == 6;
            fx.stops = Stops::from_slice(&colors);
            *name
        } else {
            let (name, to) = FROM_PAD[set - SETS.len()];
            pad_color = true;
            fx.color2 = rgb(to);
            fx.palette = Palette::Gradient;
            name
        };
        let mut words = vec![
            movement_words(code),
            if speed < 0.85 {
                "rustig langzaam"
            } else if speed > 1.3 {
                "snel"
            } else {
                ""
            },
        ];
        for c in fx.stops.as_slice() {
            let w = color_word(*c);
            if !words.contains(&w) {
                words.push(w);
            }
        }
        out.push(Preset::pattern(format!("{} · {set_name}", pattern::kind_name(code.kind)), category(code.kind), fx, pad_color, &words.join(" ")));
    }
    out
}

/// Een patroon in één gekozen kleur: lichter aan de kop, donkerder aan de staart.
pub fn in_color(fx: LightFx, c: Rgb) -> LightFx {
    if fx.shape != Shape::Pattern {
        return fx;
    }
    LightFx {
        color: c,
        color2: c.scale(0.35),
        palette: if fx.palette == Palette::MultiFlow { Palette::MultiFlow } else { Palette::Multi },
        stops: Stops::from_slice(&[c.lerp(Rgb::WHITE, 0.55), c, c.scale(0.35)]),
        ..fx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lights::fx::Instance;

    #[test]
    fn ten_thousand_patterns_of_many_kinds() {
        let list = build();
        assert_eq!(list.len(), 10_000);
        let codes: std::collections::HashSet<u32> = list.iter().map(|p| p.fx.pattern).collect();
        assert_eq!(codes.len(), 10_000, "geen enkel patroon staat er dubbel in");
        let names: std::collections::HashSet<&str> = list.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.len(), 10_000, "elke naam is uniek");
        let kinds: std::collections::HashSet<u8> = codes.iter().map(|c| *c as u8).collect();
        assert!(kinds.len() >= 200, "{} soorten", kinds.len());
        // Naast elkaar in de lijst staat steeds iets anders.
        assert!(list.windows(2).all(|w| w[0].fx.pattern as u8 != w[1].fx.pattern as u8));
        for c in Category::PATTERNS {
            assert!(list.iter().filter(|p| p.category == c).count() >= 200, "{c:?} te klein");
        }
        assert!(list.iter().filter(|p| p.pad_color).count() > 800, "ook genoeg met de kleur van de pad");
    }

    /// Elk patroon geeft licht, dooft weer uit, en geen twee bewegen hetzelfde.
    #[test]
    fn every_pattern_lights_up_ends_dark_and_moves_differently() {
        let list = build();
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(2).max(1));
        let moves: Vec<Vec<u8>> = std::thread::scope(|s| {
            let jobs: Vec<_> = list
                .chunks(list.len().div_ceil(cores))
                .map(|part| {
                    s.spawn(move || {
                        part.iter()
                            .map(|p| {
                                let inst = Instance::new(p.apply(Rgb::RED), (2.0, 5.0), 0.0, 1.0, 1, 0);
                                let mut look = Vec::with_capacity(640);
                                for step in 0..10 {
                                    let t = inst.duration * (f64::from(step) + 0.5) / 10.0;
                                    look.extend((0..64).map(|i| inst.sample((i % 8) as f32, (i / 8) as f32, t).max_channel() / 32));
                                }
                                assert!(look.iter().filter(|v| **v > 0).count() > 10, "{} geeft te weinig licht", p.name);
                                let end = inst.duration * 0.9999;
                                assert!((0..64).all(|i| inst.sample((i % 8) as f32, (i / 8) as f32, end).max_channel() < 60), "{} dooft niet uit", p.name);
                                look
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
        });
        let unique: std::collections::HashSet<&Vec<u8>> = moves.iter().collect();
        assert_eq!(unique.len(), moves.len(), "geen twee presets geven hetzelfde beeld");
    }

    #[test]
    fn a_pattern_survives_saving_and_takes_a_chosen_color() {
        let p = build().into_iter().find(|p| !p.pad_color).unwrap();
        let fx = p.apply(Rgb::GREEN);
        let back: LightFx = serde_json::from_str(&serde_json::to_string(&fx).unwrap()).unwrap();
        assert_eq!(back, fx);
        assert_ne!(fx.color, Rgb::GREEN, "een vaste kleurenset blijft");
        let own = in_color(fx, Rgb::GREEN);
        assert_eq!((own.color, own.pattern), (Rgb::GREEN, fx.pattern));
        let code = Code::unpack(fx.pattern);
        assert_eq!(code.pack(), fx.pattern);
        assert_eq!(color_word(Rgb::new(255, 0, 0)), "rood");
        assert_eq!(color_word(Rgb::new(0, 60, 255)), "blauw");
    }
}
