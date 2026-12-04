//! Grenzen voor het importeren van onbetrouwbare projectbestanden.

#[derive(Clone, Debug)]
pub struct Limits {
    /// Maximaal aantal bestanden in een ZIP.
    pub max_archive_entries: usize,
    /// Maximale totale uitgepakte grootte van een ZIP (bytes).
    pub max_unpacked_bytes: u64,
    /// Maximale grootte van één bestand (bytes).
    pub max_file_bytes: u64,
    /// Maximale verhouding uitgepakt/ingepakt voor grote bestanden (zip-bom).
    pub max_ratio: u64,
    /// Maximale grootte van de uitgepakte XML van een Live Set.
    pub max_xml_bytes: u64,
    pub max_xml_nodes: usize,
    pub max_xml_depth: usize,
    /// Maximale grootte en aantal gebeurtenissen van een MIDI-bestand.
    pub max_midi_bytes: u64,
    pub max_midi_events: usize,
    /// Maximaal aantal pagina's, pads-met-acties en lichtclips in één project.
    pub max_pages: usize,
    pub max_bindings: usize,
    pub max_light_clips: usize,
    /// Maximale lengte van één sample (seconden) en het totale samplegeheugen (bytes, f32 stereo).
    pub max_sample_seconds: f64,
    pub max_sample_memory: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_archive_entries: 20_000,
            max_unpacked_bytes: 3_000_000_000,
            max_file_bytes: 1_000_000_000,
            max_ratio: 200,
            max_xml_bytes: 600_000_000,
            max_xml_nodes: 12_000_000,
            max_xml_depth: 400,
            max_midi_bytes: 32_000_000,
            max_midi_events: 4_000_000,
            max_pages: 64,
            max_bindings: 20_000,
            max_light_clips: 20_000,
            max_sample_seconds: 20.0 * 60.0,
            max_sample_memory: 3_000_000_000,
        }
    }
}
