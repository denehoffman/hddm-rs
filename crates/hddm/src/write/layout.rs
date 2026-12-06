use crate::{HddmError, HddmResult, header::ElementDef, xdr::padding};

pub(crate) struct ElementLayout {
    name: String,
    /// Bytes of fixed-width attributes preceding each string.
    before_strings: Vec<usize>,
    remaining_attributes: usize,
    children: Vec<Self>,
    repeated: bool,
    min_width: usize,
}

impl ElementLayout {
    pub(crate) fn new(element: &ElementDef) -> Self {
        let mut before_strings = Vec::new();
        let mut width = 0;
        for attr in &element.attributes {
            match attr.ty.as_str() {
                "int" | "float" | "boolean" | "Particle_t" => width += 4,
                "long" | "double" => width += 8,
                "string" | "anyURI" => before_strings.push(std::mem::take(&mut width)),
                _ => unreachable!("only HDDM primitive types are parsed as data attributes"),
            }
        }

        // Each string and child occupies at least its length word.
        let min_width = width
            + before_strings.iter().map(|width| width + 4).sum::<usize>()
            + 4 * element.children.len();
        Self {
            name: element.name.clone(),
            before_strings,
            remaining_attributes: width,
            children: element.children.iter().map(Self::new).collect(),
            repeated: element.is_repeated(),
            min_width,
        }
    }

    pub(super) fn validate(&self, mut input: &[u8], allow_embedded_nul: bool) -> HddmResult<()> {
        let count = if self.repeated {
            usize::try_from(self.read_word(&mut input)? as i32)
                .map_err(|_| self.invalid("negative list count"))?
        } else {
            1
        };

        // Fixed-width leaves can be checked without visiting each list item.
        if self.before_strings.is_empty() && self.children.is_empty() {
            if self.min_width.checked_mul(count) == Some(input.len()) {
                return Ok(());
            }
            return Err(self.invalid("element size does not match its declared layout"));
        }
        if count > input.len() / self.min_width {
            return Err(self.invalid("element is shorter than its declared layout"));
        }
        for _ in 0..count {
            self.consume_contents(&mut input, allow_embedded_nul)?;
        }
        if !input.is_empty() {
            return Err(self.invalid("element has bytes beyond its declared layout"));
        }
        Ok(())
    }

    fn consume_contents(&self, input: &mut &[u8], allow_embedded_nul: bool) -> HddmResult<()> {
        for &width in &self.before_strings {
            self.take(input, width)?;
            let size = self.read_word(input)? as usize;
            let string = self.take(input, size)?;
            if !allow_embedded_nul && string.contains(&0) {
                return Err(self.invalid("string contains an embedded NUL byte"));
            }
            self.take(input, padding(size))?;
        }
        self.take(input, self.remaining_attributes)?;
        for child in &self.children {
            let size = self.read_word(input)? as usize;
            let data = self.take(input, size)?;
            if !data.is_empty() {
                child.validate(data, allow_embedded_nul)?;
            }
        }
        Ok(())
    }

    fn read_word(&self, input: &mut &[u8]) -> HddmResult<u32> {
        let (word, rest) = input
            .split_first_chunk()
            .ok_or_else(|| self.invalid("missing length or count"))?;
        *input = rest;
        Ok(u32::from_be_bytes(*word))
    }

    fn take<'a>(&self, input: &mut &'a [u8], size: usize) -> HddmResult<&'a [u8]> {
        let (data, rest) = input
            .split_at_checked(size)
            .ok_or_else(|| self.invalid("field extends beyond the element"))?;
        *input = rest;
        Ok(data)
    }

    fn invalid(&self, reason: &str) -> HddmError {
        HddmError::FormatError(format!("HDDM output element `{}`: {reason}", self.name))
    }
}
