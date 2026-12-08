use std::io::{self, BufRead, Read};

use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};

use crate::error::{HddmError, HddmResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HddmModel {
    pub class_name: Option<String>,
    pub version: Option<String>,
    pub root: ElementDef,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementDef {
    pub name: String,
    pub min_occurs: Option<String>,
    pub max_occurs: Option<String>,
    pub attributes: Vec<AttributeDef>,
    pub fixed_attributes: Vec<(String, String)>,
    pub children: Vec<ElementDef>,
}

impl ElementDef {
    /// Whether this element uses the HDDM list encoding.
    pub fn is_repeated(&self) -> bool {
        self.max_occurs.as_deref().is_some_and(|max| {
            let max = max.trim();
            max == "unbounded" || max.parse::<i32>().is_ok_and(|max| max > 1)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeDef {
    pub name: String,
    pub ty: String,
}

pub fn is_hddm_type(ty: &str) -> bool {
    matches!(
        ty,
        "int" | "long" | "float" | "double" | "boolean" | "string" | "anyURI" | "Particle_t"
    )
}

/// Read an XML header and its optional line ending, leaving the binary records unread.
pub fn read_header_streaming<R: BufRead>(reader: &mut R) -> HddmResult<(HddmModel, String)> {
    let mut input = HeaderBytes {
        reader,
        bytes: Vec::new(),
        unread: 0,
    };
    let (model, _) = read_header(&mut input)?;

    // Native files terminate the header line before the first XDR length word.
    // Looking past that one line ending would mistake some length bytes for whitespace.
    if input.fill_buf()?.starts_with(b"\r") {
        input.consume(1);
        if !input.fill_buf()?.starts_with(b"\n") {
            return Err(HddmError::FormatError(
                "invalid HDDM header line ending".into(),
            ));
        }
    }
    if input.fill_buf()?.starts_with(b"\n") {
        input.consume(1);
    }

    input.bytes.truncate(input.bytes.len() - input.unread);
    Ok((model, String::from_utf8(input.bytes)?))
}

// Keep the original XML text while letting the parser consume the caller's reader directly.
struct HeaderBytes<R> {
    reader: R,
    bytes: Vec<u8>,
    unread: usize,
}

impl<R: BufRead> Read for HeaderBytes<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let len = self.fill_buf()?.read(out)?;
        self.consume(len);
        Ok(len)
    }
}

impl<R: BufRead> BufRead for HeaderBytes<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        let available = self.reader.fill_buf()?;
        let chunk = &available[..available.len().min(8192)];
        self.bytes.extend_from_slice(&chunk[self.unread..]);
        self.unread = chunk.len();
        Ok(chunk)
    }

    fn consume(&mut self, len: usize) {
        self.reader.consume(len);
        self.unread -= len;
    }
}

pub fn read_hddm_header_from_bytes(bytes: &[u8]) -> HddmResult<(HddmModel, usize)> {
    read_header(bytes)
}

fn read_header<R: BufRead>(reader: R) -> HddmResult<(HddmModel, usize)> {
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut stack: Vec<ElementDef> = Vec::new();

    let mut class_name = None;
    let mut version = None;

    loop {
        buf.clear();

        match xml.read_event_into(&mut buf)? {
            Event::Start(e) => {
                if stack.is_empty() {
                    if e.name().as_ref() != "HDDM" {
                        return Err(HddmError::FormatError(
                            "expected an HDDM root element".into(),
                        ));
                    }
                    class_name = get_attr(&e, "class")?;
                    version = get_attr(&e, "version")?;
                }

                stack.push(parse_element(e)?);
            }

            Event::Empty(e) => {
                let elem = parse_element(e)?;

                if let Some(parent) = stack.last_mut() {
                    parent.children.push(elem);
                } else {
                    return Err(HddmError::FormatError(
                        "unexpected empty element outside root".to_string(),
                    ));
                }
            }

            Event::End(e) => {
                let closing_name = e.name().into_inner();

                let elem = stack.pop().ok_or_else(|| {
                    HddmError::FormatError(format!("unexpected closing tag </{}>", closing_name))
                })?;

                if elem.name != closing_name {
                    return Err(HddmError::FormatError(format!(
                        "mismatched closing tag: expected </{}>, got </{}>",
                        elem.name, closing_name
                    )));
                }

                if let Some(parent) = stack.last_mut() {
                    parent.children.push(elem);
                } else {
                    let offset = xml.buffer_position() as usize;

                    return Ok((
                        HddmModel {
                            class_name,
                            version,
                            root: elem,
                        },
                        offset,
                    ));
                }
            }

            Event::Eof => {
                return Err(HddmError::FormatError(
                    "reached EOF before complete HDDM header".to_string(),
                ));
            }

            Event::Decl(_)
            | Event::Text(_)
            | Event::Comment(_)
            | Event::CData(_)
            | Event::PI(_)
            | Event::DocType(_)
            | Event::GeneralRef(_) => {}
        }
    }
}

pub(crate) fn format_stream_header(template: &str) -> HddmResult<String> {
    format_header(template, false)
}

/// Format a model in the upstream generators' attribute order.
pub fn format_canonical_model(template: &str) -> HddmResult<String> {
    format_header(template, true)
}

fn format_header(template: &str, canonical_order: bool) -> HddmResult<String> {
    let mut xml = Reader::from_str(template);
    xml.config_mut().trim_text(true);
    let mut header = String::new();
    let mut pending = String::new();
    let mut depth = 0_usize;

    loop {
        let event = xml.read_event()?;
        let is_empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                if depth == 0 {
                    if !header.is_empty() || is_empty || tag.name().as_ref() != "HDDM" {
                        return Err(HddmError::FormatError(
                            "expected a single HDDM root element".into(),
                        ));
                    }
                    if get_attr(&tag, "class")?.is_none_or(|name| name.trim().is_empty()) {
                        return Err(HddmError::FormatError("missing HDDM class name".into()));
                    }
                }
                if !pending.is_empty() {
                    header.push_str(&pending);
                    header.push_str(">\n");
                    pending.clear();
                }
                format_opening_tag(&mut pending, tag, depth, canonical_order)?;
                if is_empty {
                    header.push_str(&pending);
                    header.push_str(" />\n");
                    pending.clear();
                } else {
                    depth += 1;
                }
            }
            Event::End(tag) => {
                depth = depth.checked_sub(1).ok_or_else(|| {
                    HddmError::FormatError("unexpected closing tag in HDDM model".into())
                })?;
                if depth != 0 && !pending.is_empty() {
                    header.push_str(&pending);
                    header.push_str(" />\n");
                    pending.clear();
                    continue;
                }
                if !pending.is_empty() {
                    header.push_str(&pending);
                    header.push_str(">\n");
                    pending.clear();
                }
                header.extend(std::iter::repeat_n(' ', depth * 2));
                header.push_str("</");
                header.push_str(tag.name().as_ref());
                header.push_str(">\n");
            }
            Event::Decl(_) if header.is_empty() && pending.is_empty() => {}
            Event::Comment(_) | Event::PI(_) => {}
            Event::Text(text) if text.as_ref().is_empty() => {}
            Event::Eof if depth == 0 && !header.is_empty() => return Ok(header),
            Event::Eof => return Err(HddmError::FormatError("incomplete HDDM model".into())),
            _ => {
                return Err(HddmError::FormatError(
                    "unexpected content in HDDM model".into(),
                ));
            }
        }
    }
}

fn format_opening_tag(
    out: &mut String,
    tag: BytesStart<'_>,
    depth: usize,
    canonical_order: bool,
) -> HddmResult<()> {
    let mut attrs = Vec::new();
    for attr in tag.attributes() {
        let attr = attr?;
        let value = match attr.normalized_value(XmlVersion::Implicit1_0) {
            Ok(value) => value,
            // The generator can take an existing native file as input.
            Err(_) if canonical_order => attr.value,
            Err(error) => return Err(error.into()),
        };
        attrs.push((attr.key.into_inner(), value));
    }

    // Hand-written encoders supply their own field order. Generated models use the
    // upstream order for both the tag and its XDR fields.
    let wire_attrs: Vec<_> = attrs
        .iter()
        .filter(|(key, value)| !canonical_order && is_wire_attribute(key, value))
        .cloned()
        .collect();
    let mut wire_attrs = wire_attrs.into_iter();
    attrs.sort_unstable_by_key(|(key, _)| *key);

    out.extend(std::iter::repeat_n(' ', depth * 2));
    out.push('<');
    out.push_str(tag.name().as_ref());
    for (key, value) in attrs {
        let (key, value) = if !canonical_order && is_wire_attribute(key, &value) {
            wire_attrs
                .next()
                .expect("one entry for each data attribute")
        } else {
            (key, value)
        };
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        for ch in value.chars() {
            match ch {
                // Native generators write fixed ampersands literally. Keep the
                // generated MODEL constant escaped as XML for reuse as a template.
                '&' if canonical_order || is_reserved_attribute(key) => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '"' => out.push_str("&quot;"),
                '\n' => out.push_str("&#10;"),
                '\t' => out.push_str("&#9;"),
                _ => out.push(ch),
            }
        }
        out.push('"');
    }
    Ok(())
}

fn is_wire_attribute(key: &str, value: &str) -> bool {
    !is_reserved_attribute(key) && is_hddm_type(value)
}

fn is_reserved_attribute(key: &str) -> bool {
    matches!(
        key,
        "minOccurs" | "maxOccurs" | "class" | "version" | "xmlns"
    )
}

fn parse_element(e: BytesStart<'_>) -> HddmResult<ElementDef> {
    let name = e.name().as_ref().to_owned();

    let mut min_occurs = None;
    let mut max_occurs = None;
    let mut attributes = Vec::new();
    let mut fixed_attributes = Vec::new();

    for attr in e.attributes() {
        let attr = attr?;
        let key = attr.key.into_inner();
        match key {
            "minOccurs" => {
                min_occurs = Some(attr.normalized_value(XmlVersion::Implicit1_0)?.into_owned())
            }
            "maxOccurs" => {
                max_occurs = Some(attr.normalized_value(XmlVersion::Implicit1_0)?.into_owned())
            }
            _ => {
                // Older native generators can leave entity characters in fixed metadata.
                let value = attr
                    .normalized_value(XmlVersion::Implicit1_0)
                    .unwrap_or_else(|_| attr.value.clone());
                if is_wire_attribute(key, &value) {
                    attributes.push(AttributeDef {
                        name: key.to_owned(),
                        ty: value.into_owned(),
                    });
                } else {
                    fixed_attributes.push((key.to_owned(), value.into_owned()));
                }
            }
        }
    }

    fixed_attributes.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(ElementDef {
        name,
        min_occurs,
        max_occurs,
        attributes,
        fixed_attributes,
        children: Vec::new(),
    })
}

fn get_attr(e: &BytesStart<'_>, key: &str) -> HddmResult<Option<String>> {
    for attr in e.attributes() {
        let attr = attr?;

        if attr.key.as_ref() == key {
            return Ok(Some(
                attr.normalized_value(XmlVersion::Implicit1_0)?.into_owned(),
            ));
        }
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor, Read};

    use super::*;

    const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<HDDM class="x" version="1.0" xmlns="http://www.gluex.org/hddm">
  <student minOccurs="0" name="string">
    <enrolled maxOccurs="unbounded" semester="int" year="int">
      <course credits="int" maxOccurs="unbounded" title="string">
        <result Pass="boolean" grade="string" />
      </course>
    </enrolled>
  </student>
</HDDM>
"#;

    #[test]
    fn parses_header() {
        let (model, offset) = read_hddm_header_from_bytes(MODEL.as_bytes()).unwrap();

        assert_eq!(offset + 1, MODEL.len());
        assert_eq!(model.class_name.as_deref(), Some("x"));
        assert_eq!(model.version.as_deref(), Some("1.0"));
        assert_eq!(model.root.name, "HDDM");
        assert_eq!(model.root.children.len(), 1);

        let student = &model.root.children[0];
        assert_eq!(student.name, "student");
        assert_eq!(student.min_occurs.as_deref(), Some("0"));
        assert_eq!(student.attributes[0].name, "name");
        assert_eq!(student.attributes[0].ty, "string");

        let enrolled = &student.children[0];
        assert_eq!(enrolled.name, "enrolled");
        assert_eq!(enrolled.max_occurs.as_deref(), Some("unbounded"));
    }

    #[test]
    fn returns_offset_before_binary_payload() {
        let mut bytes = MODEL.as_bytes().to_vec();
        let payload = [0x00, 0x00, 0x00, 0x04, 0xff, 0xfe, 0x00, 0x00];
        bytes.extend_from_slice(&payload);

        let (_model, offset) = read_hddm_header_from_bytes(&bytes).unwrap();

        assert_eq!(&bytes[offset + 1..], &payload);
    }

    #[test]
    fn streaming_header_leaves_the_entire_binary_payload_unread() -> HddmResult<()> {
        let header = "<HDDM class=\"x\"><!-- </HDDM> -->\n  <value x=\"int\"/>\n</HDDM>\r\n";
        let payload = b"\n \t\0\x04\xff";
        let bytes = [header.as_bytes(), payload].concat();

        for capacity in [1, 2, 8, 8192] {
            let mut input = BufReader::with_capacity(capacity, Cursor::new(&bytes));
            let (model, original_header) = read_header_streaming(&mut input)?;
            assert_eq!(model.root.children[0].name, "value");
            assert_eq!(original_header, header);

            let mut remainder = Vec::new();
            input.read_to_end(&mut remainder)?;
            assert_eq!(remainder, payload);
        }

        Ok(())
    }

    #[test]
    fn reads_data_fields_in_native_headers_with_unescaped_fixed_metadata() -> HddmResult<()> {
        let header = b"<HDDM class=\"x\">\n  <value comment=\"a & b\" x=\"int\" />\n</HDDM>\n";
        let (model, _) = read_header_streaming(&mut header.as_slice())?;
        assert_eq!(model.root.children[0].attributes[0].name, "x");
        Ok(())
    }
}
