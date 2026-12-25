//! Een compacte, begrensde XML-boom voor Ableton Live Sets (`.als` = GZIP + XML).
//!
//! Projectbestanden komen van internet en worden als onbetrouwbaar behandeld:
//! - uitgepakte grootte, aantal knopen en nestdiepte zijn begrensd (tegen GZIP- en XML-bommen);
//! - `<!DOCTYPE>` wordt geweigerd, dus geen (externe) entiteiten;
//! - alleen de vijf standaardentiteiten en tekenverwijzingen worden omgezet.

use super::limits::Limits;
use anyhow::{Context, bail};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use std::collections::HashMap;
use std::io::Read;

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Raw {
    tag: u32,
    parent: u32,
    first_child: u32,
    last_child: u32,
    next: u32,
    attr_start: u32,
    attr_len: u32,
}

/// De hele boom. Labels en attribuutnamen worden één keer opgeslagen (er zijn er maar weinig verschillende).
pub struct Doc {
    names: Vec<Box<str>>,
    nodes: Vec<Raw>,
    attrs: Vec<(u32, Box<str>)>,
    texts: HashMap<u32, String>,
}

/// GZIP uitpakken met een maximum (een "bom" van 1 MB die 10 GB wordt, stopt op tijd).
pub fn gunzip(bytes: &[u8], max: u64) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut dec = flate2::read::GzDecoder::new(bytes).take(max + 1);
    dec.read_to_end(&mut out).context(t!("het bestand is beschadigd (GZIP)", "the file is damaged (GZIP)"))?;
    if out.len() as u64 > max {
        bail!(tf!("het project is uitgepakt groter dan {} MB; import gestopt", "the unpacked project is larger than {} MB; import stopped", max / 1_000_000));
    }
    Ok(out)
}

/// Is dit GZIP (een `.als` is altijd GZIP)?
pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.len() > 2 && bytes[0] == 0x1F && bytes[1] == 0x8B
}

fn entity(name: &str) -> Option<String> {
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let n = name.strip_prefix('#')?;
            let code = if let Some(h) = n.strip_prefix('x') { u32::from_str_radix(h, 16).ok()? } else { n.parse().ok()? };
            char::from_u32(code)?
        }
    };
    Some(c.to_string())
}

impl Doc {
    pub fn parse(bytes: &[u8], limits: &Limits) -> anyhow::Result<Doc> {
        let mut doc = Doc { names: Vec::new(), nodes: Vec::new(), attrs: Vec::new(), texts: HashMap::new() };
        let mut index: HashMap<Box<str>, u32> = HashMap::new();
        let mut intern = |names: &mut Vec<Box<str>>, s: &str| -> u32 {
            if let Some(&i) = index.get(s) {
                return i;
            }
            let i = names.len() as u32;
            names.push(s.into());
            index.insert(s.into(), i);
            i
        };
        let mut reader = Reader::from_reader(bytes);
        reader.config_mut().trim_text_start = true;
        reader.config_mut().trim_text_end = true;
        let mut stack: Vec<u32> = Vec::new();
        let mut buf = Vec::new();
        loop {
            let ev = reader.read_event_into(&mut buf).with_context(|| tf!("ongeldige XML rond byte {}", "invalid XML near byte {}", reader.buffer_position()))?;
            match ev {
                Event::Start(ref e) | Event::Empty(ref e) => {
                    if doc.nodes.len() >= limits.max_xml_nodes {
                        bail!(tf!("het project bevat meer dan {} onderdelen; import gestopt", "the project has more than {} items; import stopped", limits.max_xml_nodes));
                    }
                    let tag = intern(&mut doc.names, e.name().as_ref());
                    let id = doc.nodes.len() as u32;
                    let attr_start = doc.attrs.len() as u32;
                    for a in e.attributes().with_checks(false).flatten() {
                        let key = intern(&mut doc.names, a.key.as_ref());
                        let value = match a.normalized_value(XmlVersion::Implicit1_0) {
                            Ok(v) => v.into_owned(),
                            Err(_) => a.value.clone().into_owned(),
                        };
                        doc.attrs.push((key, value.into()));
                    }
                    let parent = stack.last().copied().unwrap_or(NONE);
                    doc.nodes.push(Raw { tag, parent, first_child: NONE, last_child: NONE, next: NONE, attr_start, attr_len: doc.attrs.len() as u32 - attr_start });
                    if parent != NONE {
                        let p = parent as usize;
                        if doc.nodes[p].first_child == NONE {
                            doc.nodes[p].first_child = id;
                        } else {
                            let last = doc.nodes[p].last_child as usize;
                            doc.nodes[last].next = id;
                        }
                        doc.nodes[p].last_child = id;
                    } else if id != 0 {
                        bail!(t!("ongeldige XML: meer dan één hoofdelement", "invalid XML: more than one root element"));
                    }
                    if matches!(ev, Event::Start(_)) {
                        stack.push(id);
                        if stack.len() > limits.max_xml_depth {
                            bail!(tf!("het project is dieper genest dan {} niveaus; import gestopt", "the project is nested deeper than {} levels; import stopped", limits.max_xml_depth));
                        }
                    }
                }
                Event::End(_) => {
                    stack.pop();
                }
                Event::Text(t) => {
                    if let Some(&cur) = stack.last() {
                        let s = t.xml10_content();
                        if !s.is_empty() {
                            doc.texts.entry(cur).or_default().push_str(&s);
                        }
                    }
                }
                Event::CData(t) => {
                    if let Some(&cur) = stack.last() {
                        doc.texts.entry(cur).or_default().push_str(t.as_ref());
                    }
                }
                Event::GeneralRef(r) => {
                    if let Some(&cur) = stack.last() {
                        let name: &str = r.as_ref();
                        let Some(s) = entity(name) else { bail!(tf!("onbekende XML-entiteit '&{name};' geweigerd", "unknown XML entity '&{name};' refused")) };
                        doc.texts.entry(cur).or_default().push_str(&s);
                    }
                }
                Event::DocType(_) => bail!(t!("XML met een DOCTYPE wordt om veiligheidsredenen niet geopend", "XML with a DOCTYPE is not opened for safety reasons")),
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }
        if doc.nodes.is_empty() {
            bail!(t!("lege XML", "empty XML"));
        }
        Ok(doc)
    }

    pub fn root(&self) -> Node<'_> {
        Node { doc: self, id: 0 }
    }
}

#[derive(Clone, Copy)]
pub struct Node<'a> {
    doc: &'a Doc,
    id: u32,
}

impl PartialEq for Node<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.doc, other.doc) && self.id == other.id
    }
}

impl<'a> Node<'a> {
    pub(super) fn document_index(self) -> u32 {
        self.id
    }

    pub fn parent(&self) -> Option<Node<'a>> {
        let p = self.raw().parent;
        (p != NONE).then_some(Node { doc: self.doc, id: p })
    }

    /// Een andere knoop van hetzelfde document (via [`Node::document_index`]).
    pub(super) fn sibling_at(&self, id: u32) -> Option<Node<'a>> {
        ((id as usize) < self.doc.nodes.len()).then_some(Node { doc: self.doc, id })
    }

    fn raw(&self) -> &'a Raw {
        &self.doc.nodes[self.id as usize]
    }

    pub fn tag(&self) -> &'a str {
        &self.doc.names[self.raw().tag as usize]
    }

    pub fn attr(&self, name: &str) -> Option<&'a str> {
        let r = self.raw();
        let doc = self.doc;
        doc.attrs[r.attr_start as usize..(r.attr_start + r.attr_len) as usize].iter().find(|(k, _)| &*doc.names[*k as usize] == name).map(|(_, v)| &**v)
    }

    /// Ableton bewaart bijna alles als `<Naam Value="…"/>`.
    pub fn value(&self) -> Option<&'a str> {
        self.attr("Value")
    }

    pub fn text(&self) -> Option<&'a str> {
        self.doc.texts.get(&self.id).map(|s| s.as_str())
    }

    pub fn children(&self) -> Children<'a> {
        Children { doc: self.doc, next: self.raw().first_child }
    }

    pub fn child(&self, tag: &str) -> Option<Node<'a>> {
        self.children().find(|c| c.tag() == tag)
    }

    /// Pad als `"Name/EffectiveName"`.
    pub fn path(&self, path: &str) -> Option<Node<'a>> {
        let mut cur = *self;
        for part in path.split('/') {
            cur = cur.child(part)?;
        }
        Some(cur)
    }

    /// `Value` van een pad, bijvoorbeeld `n.val("Name/EffectiveName")`.
    pub fn val(&self, path: &str) -> Option<&'a str> {
        self.path(path)?.value()
    }

    pub fn val_f64(&self, path: &str) -> Option<f64> {
        self.val(path)?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
    }

    pub fn val_i64(&self, path: &str) -> Option<i64> {
        let v = self.val(path)?.trim();
        v.parse::<i64>().ok().or_else(|| v.parse::<f64>().ok().filter(|f| f.is_finite()).map(|f| f as i64))
    }

    pub fn val_bool(&self, path: &str) -> Option<bool> {
        match self.val(path)? {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    /// Alle nakomelingen met dit label (diepte eerst, in documentvolgorde).
    pub fn descendants(&self, tag: &'a str) -> impl Iterator<Item = Node<'a>> + 'a {
        let doc = self.doc;
        let start = self.id;
        // Knopen staan in documentvolgorde: een deelboom is een aaneengesloten reeks.
        let end = Self::after_subtree(doc, start);
        let tag_id = doc.names.iter().position(|n| &**n == tag).map(|i| i as u32);
        (start + 1..end).filter(move |&i| Some(doc.nodes[i as usize].tag) == tag_id).map(move |id| Node { doc, id })
    }

    fn after_subtree(doc: &Doc, start: u32) -> u32 {
        let mut n = start;
        loop {
            let r = &doc.nodes[n as usize];
            if r.next != NONE {
                return r.next;
            }
            if r.parent == NONE {
                return doc.nodes.len() as u32;
            }
            n = r.parent;
        }
    }

    /// Eerste nakomeling met dit label.
    pub fn find(&self, tag: &'a str) -> Option<Node<'a>> {
        self.descendants(tag).next()
    }

    /// Alle nakomelingen (documentvolgorde).
    pub fn subtree(&self) -> impl Iterator<Item = Node<'a>> + 'a {
        let doc = self.doc;
        let end = Self::after_subtree(doc, self.id);
        (self.id + 1..end).map(move |id| Node { doc, id })
    }
}

pub struct Children<'a> {
    doc: &'a Doc,
    next: u32,
}

impl<'a> Iterator for Children<'a> {
    type Item = Node<'a>;
    fn next(&mut self) -> Option<Node<'a>> {
        if self.next == NONE {
            return None;
        }
        let id = self.next;
        self.next = self.doc.nodes[id as usize].next;
        Some(Node { doc: self.doc, id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" Creator="Ableton Live 11.3.43">
  <LiveSet>
    <Tracks>
      <MidiTrack Id="1"><Name><EffectiveName Value="Audio &amp; Co" /></Name><X><Y Value="3"/></X></MidiTrack>
      <MidiTrack Id="2"><Name><EffectiveName Value="Lights" /></Name></MidiTrack>
    </Tracks>
    <Blob>7B 0A</Blob>
  </LiveSet>
  <After><Y Value="9"/></After>
</Ableton>"#;

    #[test]
    fn parses_tree_paths_and_descendants() {
        let doc = Doc::parse(XML.as_bytes(), &Limits::default()).unwrap();
        let root = doc.root();
        assert_eq!(root.tag(), "Ableton");
        assert_eq!(root.attr("Creator"), Some("Ableton Live 11.3.43"));
        let tracks: Vec<_> = root.path("LiveSet/Tracks").unwrap().children().collect();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].val("Name/EffectiveName"), Some("Audio & Co"));
        assert_eq!(tracks[1].attr("Id"), Some("2"));
        assert_eq!(root.path("LiveSet/Blob").unwrap().text(), Some("7B 0A"));
        // Nakomelingen blijven binnen hun eigen deelboom.
        let ys: Vec<_> = tracks[0].descendants("Y").collect();
        assert_eq!(ys.len(), 1);
        assert_eq!(root.path("LiveSet").unwrap().descendants("Y").count(), 1);
        assert_eq!(root.descendants("Y").count(), 2);
        assert_eq!(tracks[1].descendants("Y").count(), 0);
        assert_eq!(tracks[0].val_i64("X/Y"), Some(3));
    }

    #[test]
    fn rejects_doctype_bombs_and_deep_nesting() {
        let xxe = r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY e SYSTEM "file:///c:/windows/win.ini">]><x>&e;</x>"#;
        assert!(Doc::parse(xxe.as_bytes(), &Limits::default()).is_err());
        let mut deep = String::new();
        for _ in 0..50 {
            deep.push_str("<a>");
        }
        for _ in 0..50 {
            deep.push_str("</a>");
        }
        let limits = Limits { max_xml_depth: 20, ..Limits::default() };
        assert!(Doc::parse(deep.as_bytes(), &limits).is_err());
        let limits = Limits { max_xml_nodes: 10, ..Limits::default() };
        assert!(Doc::parse(deep.as_bytes(), &limits).is_err());
        assert!(Doc::parse(b"<a><b></a>", &Limits::default()).is_err(), "verkeerd gesloten element");
        assert!(Doc::parse(b"", &Limits::default()).is_err());
    }

    #[test]
    fn gunzip_is_bounded() {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        enc.write_all(&vec![b'a'; 2_000_000]).unwrap();
        let gz = enc.finish().unwrap();
        assert!(is_gzip(&gz));
        assert!(gunzip(&gz, 1_000_000).is_err());
        assert_eq!(gunzip(&gz, 3_000_000).unwrap().len(), 2_000_000);
        assert!(gunzip(b"\x1f\x8bnope", 100).is_err());
    }
}
