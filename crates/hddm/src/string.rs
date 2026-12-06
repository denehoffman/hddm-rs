use std::str::{self, Utf8Error};

/// The bytes of an HDDM `string` or `anyURI` field.
///
/// Upstream bindings can store bytes outside UTF-8. Use [`Self::as_str`] to
/// interpret a field as UTF-8 text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HddmString(Vec<u8>);

impl HddmString {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn as_str(&self) -> Result<&str, Utf8Error> {
        str::from_utf8(&self.0)
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

impl From<Vec<u8>> for HddmString {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<String> for HddmString {
    fn from(text: String) -> Self {
        Self(text.into_bytes())
    }
}

impl From<&str> for HddmString {
    fn from(text: &str) -> Self {
        Self(text.as_bytes().to_vec())
    }
}
