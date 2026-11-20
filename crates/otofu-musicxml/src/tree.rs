//! A minimal ordered element tree built from quick-xml's event reader.
//!
//! MusicXML is order sensitive: `<backup>` between two `<note>`s means
//! something different from the same elements in the opposite order, and the
//! same element name repeats with different meanings depending on its parent.
//! Keeping the children in document order and reading them by hand is what
//! rules out a derive-based deserialiser; the tree only exists so that the
//! XML mechanics stay in one place, away from the musical interpretation.

use quick_xml::Reader;
use quick_xml::escape::unescape;
use quick_xml::events::{BytesStart, Event};

use crate::error::MusicXmlError;

/// One XML element with its attributes, direct text and children.
pub(crate) struct Element {
    /// Local name, with any namespace prefix stripped.
    pub(crate) name: String,
    attributes: Vec<(String, String)>,
    /// All direct character data of the element, concatenated.
    text: String,
    /// Children in document order.
    pub(crate) children: Vec<Element>,
}

impl Element {
    fn start(start: &BytesStart<'_>) -> Result<Self, MusicXmlError> {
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

    /// Regroups a `score-timewise` root as `score-partwise`; any other element
    /// is returned unchanged.
    ///
    /// The two layouts hold the same measures nested the other way round, so
    /// every `<measure>` is split by `<part>` and each piece is appended to the
    /// part with that `id`, which keeps the measure's own attributes. Parts
    /// come out in the order they first appear, and a `<part>` with no `id` is
    /// one part of its own, as the partwise reader treats it.
    pub(crate) fn into_partwise(mut self) -> Element {
        if self.name != "score-timewise" {
            return self;
        }
        self.name = "score-partwise".to_owned();
        let mut rest = Vec::new();
        let mut parts: Vec<Element> = Vec::new();
        for child in std::mem::take(&mut self.children) {
            if child.name != "measure" {
                rest.push(child);
                continue;
            }
            for part in child.children.into_iter().filter(|c| c.name == "part") {
                let measure = Element {
                    name: child.name.clone(),
                    attributes: child.attributes.clone(),
                    text: String::new(),
                    children: part.children,
                };
                let id = part.attributes.iter().find(|(key, _)| key == "id");
                match parts
                    .iter_mut()
                    .find(|seen| seen.attributes.iter().find(|(key, _)| key == "id") == id)
                {
                    Some(seen) => seen.children.push(measure),
                    None => parts.push(Element {
                        name: part.name,
                        attributes: part.attributes,
                        text: String::new(),
                        children: vec![measure],
                    }),
                }
            }
        }
        rest.extend(parts);
        self.children = rest;
        self
    }

    /// The value of an attribute, if present.
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The first child with the given name.
    pub(crate) fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }

    /// Every child, in document order, whatever it is named.
    ///
    /// Order matters where several kinds of child spell one thing between
    /// them, as the parts of a lyric do.
    pub(crate) fn children_all(&self) -> impl Iterator<Item = &Element> {
        self.children.iter()
    }

    /// This element's own name.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// Every child with the given name, in document order.
    pub(crate) fn children(&self, name: &str) -> impl Iterator<Item = &Element> {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// The element's own text, trimmed; text that is empty or purely the
    /// indentation between two child elements is reported as absent so that
    /// callers can fall back on a default.
    pub(crate) fn text(&self) -> Option<&str> {
        Some(self.text.trim()).filter(|text| !text.is_empty())
    }

    /// The text of the first child with the given name.
    pub(crate) fn child_text(&self, name: &str) -> Option<&str> {
        self.child(name).and_then(Element::text)
    }

    /// The element's own text, exactly as written: not trimmed, and with
    /// whitespace-only text kept rather than reported as absent.
    ///
    /// A credit run that is nothing but a line break relies on this: trimming
    /// or hiding it, as [`Element::text`] does, would erase the line break a
    /// title and its subtitle were split across.
    pub(crate) fn raw_text(&self) -> &str {
        &self.text
    }
}

/// Reads a whole document and returns its root element.
pub(crate) fn parse_document(xml: &str) -> Result<Element, MusicXmlError> {
    let mut reader = Reader::from_reader(xml.as_bytes());
    let config = reader.config_mut();
    // `<chord/>` and `<chord></chord>` mean the same thing; expanding empty
    // elements keeps every reader below to a single spelling.
    config.expand_empty_elements = true;
    // Text is deliberately not trimmed here: an entity reference splits the
    // character data into several events, and trimming each of them would drop
    // the spaces around an escaped `&`. [`Element::text`] trims the whole value
    // once it has been assembled.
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
            // The reader reports end of input rather than an error when a tag
            // is left open, so a truncated file is caught here.
            Event::Eof => {
                return Err(match stack.last() {
                    Some(open) => MusicXmlError::UnexpectedEof {
                        element: open.name.clone(),
                    },
                    None => MusicXmlError::EmptyDocument,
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
