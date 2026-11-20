//! EnigmaXML as a minimal element tree, indexed by the keys its records carry.
//!
//! The index is the boundary for external data: a record whose keys do not
//! parse is dropped here, and so is every record of a linked part, so no later
//! pass sees either.

use std::collections::{BTreeMap, HashMap};

use quick_xml::Reader;
use quick_xml::escape::unescape;
use quick_xml::events::{BytesStart, Event};

use crate::MusxError;

/// One element: local name, attributes by local name, direct text, children in order.
#[derive(Debug, Default)]
pub(crate) struct Element {
    /// Without any namespace prefix. EnigmaXML puts every element in a default
    /// namespace, so only local names are ever compared.
    name: String,
    attributes: Vec<(String, String)>,
    /// All direct character data, concatenated.
    text: String,
    children: Vec<Element>,
}

impl Element {
    fn start(start: &BytesStart<'_>) -> Result<Self, MusxError> {
        let mut attributes = Vec::new();
        for attribute in start.attributes() {
            let attribute = attribute.map_err(quick_xml::Error::from)?;
            let name = decode_name(attribute.key.local_name().as_ref());
            let value = attribute.unescape_value()?.into_owned();
            attributes.push((name, value));
        }
        Ok(Self {
            name: decode_name(start.local_name().as_ref()),
            attributes,
            text: String::new(),
            children: Vec::new(),
        })
    }

    /// The value of an attribute, if present.
    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The first child with the given name.
    pub(crate) fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }

    /// Every child with the given name, in document order.
    pub(crate) fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// A child's number. A value that does not parse counts as absent.
    pub(crate) fn int(&self, child: &str) -> Option<i64> {
        self.text_of(child)?.parse().ok()
    }

    /// A child's number, when it is small enough for a Finale field (no
    /// more than 2^16 in magnitude). A wider value counts as absent, so the
    /// arithmetic readers do on these numbers cannot overflow.
    pub(crate) fn small(&self, child: &str) -> Option<i32> {
        i32::try_from(self.int(child)?)
            .ok()
            .filter(|value| value.abs() <= 1 << 16)
    }

    /// The element's own text as a number, for a child that repeats and carries
    /// its value directly, such as `<act>`. Unparsable counts as absent.
    pub(crate) fn value(&self) -> Option<i32> {
        self.text.trim().parse().ok()
    }

    /// Whether the child is there: Finale writes a set flag as an empty element.
    pub(crate) fn flag(&self, child: &str) -> bool {
        self.child(child).is_some()
    }

    /// A child's text, trimmed; absent when the child is missing or blank.
    pub(crate) fn text_of(&self, child: &str) -> Option<&str> {
        let text = self.child(child)?.text.trim();
        (!text.is_empty()).then_some(text)
    }

    /// An attribute that is a record key. One that does not parse is absent.
    fn key(&self, name: &str) -> Option<i32> {
        self.attr(name)?.trim().parse().ok()
    }

    /// The `inci` of an array-like record: absent means 0, unparsable means
    /// the record has no usable key.
    fn inci(&self) -> Option<i32> {
        match self.attr("inci") {
            None => Some(0),
            Some(_) => self.key("inci"),
        }
    }
}

/// EnigmaXML, indexed by the keys its records carry. Only score records:
/// an `others` or `details` record with a `part` attribute belongs to a
/// linked part and is dropped here.
#[derive(Debug, Default)]
pub(crate) struct Enigma {
    /// `<options>`, as a tree; empty when the section is absent.
    pub(crate) options: Element,
    /// `<others>`: tag -> (cmper, inci) -> record.
    pub(crate) others: HashMap<String, BTreeMap<(i32, i32), Element>>,
    /// `<details>`: tag -> (cmper1, cmper2, inci), or (entnum, 0, inci) for
    /// the entry-keyed tags, -> record.
    pub(crate) details: HashMap<String, BTreeMap<(i32, i32, i32), Element>>,
    /// `<entries>`: entnum -> entry.
    pub(crate) entries: HashMap<i32, Element>,
    /// `<texts>` records keyed by `number` (`blockText`, `expression`,
    /// `smartShapeText`, `verse`, `section`): tag -> number -> raw Enigma text.
    pub(crate) texts: HashMap<String, BTreeMap<i32, String>>,
    /// `<texts><fileInfo type="..">`: type ("title", "composer", ...) -> raw
    /// Enigma text. Keyed by a string, unlike the other texts.
    pub(crate) file_info: HashMap<String, String>,
}

impl Enigma {
    /// Parses and indexes a document.
    ///
    /// # Errors
    ///
    /// [`MusxError::Xml`] for malformed XML, [`MusxError::NotEnigma`] when the
    /// root is not `<finale>`.
    pub(crate) fn parse(xml: &str) -> Result<Self, MusxError> {
        let root = parse_document(xml)?;
        if root.name != "finale" {
            return Err(MusxError::NotEnigma(root.name));
        }
        let mut enigma = Self::default();
        for section in root.children {
            match section.name.as_str() {
                "options" => enigma.options = section,
                "others" => {
                    for record in section.children {
                        // Records of a linked part overlay or extend the score's
                        // own; only the score is read.
                        if record.attr("part").is_some() {
                            continue;
                        }
                        let (Some(cmper), Some(inci)) = (record.key("cmper"), record.inci()) else {
                            continue;
                        };
                        enigma
                            .others
                            .entry(record.name.clone())
                            .or_default()
                            .insert((cmper, inci), record);
                    }
                }
                "details" => {
                    for record in section.children {
                        if record.attr("part").is_some() {
                            continue;
                        }
                        let Some(inci) = record.inci() else {
                            continue;
                        };
                        // No tag has both keys: a record is keyed by an entry
                        // or by a staff and a measure.
                        let key = if record.attr("entnum").is_some() {
                            record.key("entnum").map(|entnum| (entnum, 0, inci))
                        } else {
                            record
                                .key("cmper1")
                                .zip(record.key("cmper2"))
                                .map(|(cmper1, cmper2)| (cmper1, cmper2, inci))
                        };
                        let Some(key) = key else {
                            continue;
                        };
                        enigma
                            .details
                            .entry(record.name.clone())
                            .or_default()
                            .insert(key, record);
                    }
                }
                "entries" => {
                    for record in section.children {
                        if let Some(entnum) = record.key("entnum") {
                            enigma.entries.insert(entnum, record);
                        }
                    }
                }
                "texts" => {
                    for record in section.children {
                        if record.name == "fileInfo" {
                            if let Some(kind) = record.attr("type") {
                                enigma.file_info.insert(kind.to_owned(), record.text);
                            }
                        } else if let Some(number) = record.key("number") {
                            enigma
                                .texts
                                .entry(record.name)
                                .or_default()
                                .insert(number, record.text);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(enigma)
    }

    /// One `others` record.
    pub(crate) fn other(&self, tag: &str, cmper: i32, inci: i32) -> Option<&Element> {
        self.others.get(tag)?.get(&(cmper, inci))
    }

    /// Every `others` record of a tag, in key order.
    pub(crate) fn others_of(&self, tag: &str) -> impl Iterator<Item = (&(i32, i32), &Element)> {
        self.others.get(tag).into_iter().flatten()
    }

    /// One `details` record.
    pub(crate) fn detail(&self, tag: &str, key: (i32, i32, i32)) -> Option<&Element> {
        self.details.get(tag)?.get(&key)
    }

    /// Every `details` record of a tag, in key order.
    pub(crate) fn details_of(
        &self,
        tag: &str,
    ) -> impl Iterator<Item = (&(i32, i32, i32), &Element)> {
        self.details.get(tag).into_iter().flatten()
    }

    /// One entry.
    pub(crate) fn entry(&self, entnum: i32) -> Option<&Element> {
        self.entries.get(&entnum)
    }

    /// The raw text of a numbered `texts` record.
    pub(crate) fn text(&self, tag: &str, number: i32) -> Option<&str> {
        self.texts.get(tag)?.get(&number).map(String::as_str)
    }
}

/// Reads a whole document and returns its root element.
fn parse_document(xml: &str) -> Result<Element, MusxError> {
    let mut reader = Reader::from_reader(xml.as_bytes());
    let config = reader.config_mut();
    // `<isNote/>` and `<isNote></isNote>` mean the same thing; expanding empty
    // elements keeps the flag test to one spelling.
    config.expand_empty_elements = true;
    // Enigma text is kept exactly as written, and an entity reference splits
    // character data into several events, so nothing is trimmed here.
    config.trim_text(false);

    let mut buf = Vec::new();
    let mut stack: Vec<Element> = Vec::new();
    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(start) => stack.push(Element::start(&start)?),
            Event::End(_) => {
                if let Some(finished) = stack.pop() {
                    match stack.last_mut() {
                        Some(parent) => parent.children.push(finished),
                        None => return Ok(finished),
                    }
                }
            }
            Event::Text(text) => {
                if let Some(current) = stack.last_mut() {
                    current
                        .text
                        .push_str(&text.xml10_content().map_err(quick_xml::Error::from)?);
                }
            }
            Event::CData(data) => {
                if let Some(current) = stack.last_mut() {
                    current
                        .text
                        .push_str(&data.decode().map_err(quick_xml::Error::from)?);
                }
            }
            Event::GeneralRef(reference) => {
                if let Some(current) = stack.last_mut() {
                    let name = reference.decode().map_err(quick_xml::Error::from)?;
                    let escaped = format!("&{name};");
                    let resolved = unescape(&escaped).map_err(quick_xml::Error::from)?;
                    current.text.push_str(&resolved);
                }
            }
            // quick-xml reports end of input, not an error, when a tag is left
            // open; an empty document has no root to name.
            Event::Eof => {
                return Err(match stack.last() {
                    Some(_) => {
                        quick_xml::Error::Syntax(quick_xml::errors::SyntaxError::UnclosedTag).into()
                    }
                    None => MusxError::NotEnigma(String::new()),
                });
            }
            _ => {}
        }
        buf.clear();
    }
}

/// Element and attribute names are ASCII in practice, so a lossy decode cannot
/// lose anything a caller could act on.
fn decode_name(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NS: &str = r#"xmlns="http://www.makemusic.com/2012/finale""#;

    #[test]
    fn enigma_records_are_found_by_their_keys() {
        let xml = format!(
            r#"<finale version="25.1" {NS}>
  <others>
    <measSpec cmper="3"><beats>4</beats></measSpec>
    <instUsed cmper="0" inci="1"><inst>7</inst></instUsed>
  </others>
  <details>
    <gfhold cmper1="2" cmper2="5"><frame1>9</frame1></gfhold>
    <tupletDef entnum="137" inci="0"><symbolicNum>3</symbolicNum></tupletDef>
  </details>
  <entries>
    <entry entnum="9" prev="0" next="10"><dura>1024</dura><isNote/></entry>
  </entries>
  <texts>
    <blockText number="4">^fontid(9)Flex Band</blockText>
  </texts>
</finale>"#
        );
        let enigma = Enigma::parse(&xml).unwrap();

        assert_eq!(
            enigma.other("measSpec", 3, 0).unwrap().int("beats"),
            Some(4)
        );
        assert_eq!(enigma.other("instUsed", 0, 1).unwrap().int("inst"), Some(7));
        assert!(enigma.other("instUsed", 0, 0).is_none());
        assert!(enigma.other("measSpec", 4, 0).is_none());
        assert!(enigma.other("staffSpec", 3, 0).is_none());

        assert_eq!(
            enigma.detail("gfhold", (2, 5, 0)).unwrap().int("frame1"),
            Some(9)
        );
        assert!(enigma.detail("gfhold", (5, 2, 0)).is_none());
        assert_eq!(
            enigma
                .detail("tupletDef", (137, 0, 0))
                .unwrap()
                .int("symbolicNum"),
            Some(3)
        );

        let entry = enigma.entry(9).unwrap();
        assert_eq!(entry.attr("next"), Some("10"));
        assert_eq!(entry.attr("prev"), Some("0"));
        assert!(entry.flag("isNote"));
        assert!(!entry.flag("ignore"));
        assert!(enigma.entry(10).is_none());

        assert_eq!(enigma.text("blockText", 4), Some("^fontid(9)Flex Band"));
        assert!(enigma.text("blockText", 5).is_none());
        assert!(enigma.text("expression", 4).is_none());

        assert_eq!(enigma.others_of("instUsed").count(), 1);
        assert_eq!(enigma.details_of("gfhold").count(), 1);
        assert_eq!(enigma.others_of("staffSpec").count(), 0);
    }

    #[test]
    fn enigma_file_info_is_found_by_its_type() {
        let xml = format!(
            r#"<finale {NS}>
  <texts>
    <fileInfo type="title">A Tune</fileInfo>
    <fileInfo type="composer">Someone</fileInfo>
  </texts>
</finale>"#
        );
        let enigma = Enigma::parse(&xml).unwrap();

        assert_eq!(
            enigma.file_info.get("title").map(String::as_str),
            Some("A Tune")
        );
        assert_eq!(
            enigma.file_info.get("composer").map(String::as_str),
            Some("Someone")
        );
        assert!(!enigma.file_info.contains_key("arranger"));
    }

    #[test]
    fn enigma_linked_part_records_are_dropped() {
        let xml = format!(
            r#"<finale {NS}>
  <others>
    <measSpec cmper="1"><beats>4</beats></measSpec>
    <measSpec cmper="1" part="1" shared="true"><beats>3</beats></measSpec>
    <beatChart cmper="6" inci="7" part="2" shared="false"><beats>2</beats></beatChart>
  </others>
  <details>
    <gfhold cmper1="1" cmper2="1"><frame1>1</frame1></gfhold>
    <gfhold cmper1="1" cmper2="1" part="1" shared="true"><frame1>2</frame1></gfhold>
  </details>
</finale>"#
        );
        let enigma = Enigma::parse(&xml).unwrap();

        assert_eq!(
            enigma.other("measSpec", 1, 0).unwrap().int("beats"),
            Some(4)
        );
        assert_eq!(enigma.others_of("measSpec").count(), 1);
        assert!(enigma.other("beatChart", 6, 7).is_none());
        assert_eq!(enigma.others_of("beatChart").count(), 0);
        assert_eq!(
            enigma.detail("gfhold", (1, 1, 0)).unwrap().int("frame1"),
            Some(1)
        );
        assert_eq!(enigma.details_of("gfhold").count(), 1);
    }

    #[test]
    fn enigma_a_number_that_does_not_parse_is_absent() {
        let xml = format!(
            r#"<finale {NS}>
  <others>
    <measSpec cmper="x"><beats>4</beats></measSpec>
    <measSpec cmper="2" inci="y"><beats>4</beats></measSpec>
    <measSpec cmper="3"><beats>four</beats><divbeat/></measSpec>
  </others>
  <details>
    <gfhold cmper1="1" cmper2="z"><frame1>1</frame1></gfhold>
    <tupletDef entnum="q"><symbolicNum>3</symbolicNum></tupletDef>
  </details>
  <entries>
    <entry entnum="no" prev="0" next="0"/>
  </entries>
  <texts>
    <blockText number="n">text</blockText>
  </texts>
</finale>"#
        );
        let enigma = Enigma::parse(&xml).unwrap();

        // Only the record with usable keys is left, and its bad field is absent.
        assert_eq!(enigma.others_of("measSpec").count(), 1);
        let meas = enigma.other("measSpec", 3, 0).unwrap();
        assert_eq!(meas.int("beats"), None);
        assert_eq!(meas.int("divbeat"), None);
        assert_eq!(meas.int("missing"), None);
        assert_eq!(enigma.details_of("gfhold").count(), 0);
        assert_eq!(enigma.details_of("tupletDef").count(), 0);
        assert!(enigma.entries.is_empty());
        assert!(enigma.texts.is_empty());
    }

    #[test]
    fn enigma_a_root_other_than_finale_is_refused() {
        let result = Enigma::parse("<score-partwise><part-list/></score-partwise>");
        assert!(matches!(result, Err(MusxError::NotEnigma(root)) if root == "score-partwise"));
    }
}
