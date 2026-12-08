use crate::{Compression, HddmError, HddmResult};

pub(crate) const STATUS_MARKER: i32 = 1;
const REPOSITIONABLE: u32 = 0x100;
const ZLIB_BLOCKS: u32 = REPOSITIONABLE | 0x10;
const BZIP2_BLOCKS: u32 = REPOSITIONABLE | 0x20;

/// A record location in the same three fields as C++ `istream::getPosition()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordPosition {
    /// Absolute byte offset of the compressed block or uncompressed record.
    pub block_start: u64,
    /// Byte offset in the decoded block. Uncompressed records use zero.
    pub block_offset: u32,
    /// Native compression and integrity status flags for this record.
    pub block_status: u32,
}

/// Per-record integrity checks for an HDDM stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integrity {
    None,
    Crc32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct StreamStatus {
    pub compression: Compression,
    pub integrity: Integrity,
}

impl Default for StreamStatus {
    fn default() -> Self {
        Self {
            compression: Compression::None,
            integrity: Integrity::None,
        }
    }
}

impl StreamStatus {
    pub fn token(self) -> [u8; 16] {
        let compression = match self.compression {
            Compression::None => 0,
            Compression::Zlib => ZLIB_BLOCKS,
            Compression::Bzip2 => BZIP2_BLOCKS,
        };
        let integrity = match self.integrity {
            Integrity::None => 0,
            Integrity::Crc32 => 1,
        };
        let bits = compression | integrity;
        let mut token = [0; 16];
        token[..4].copy_from_slice(&STATUS_MARKER.to_be_bytes());
        token[7] = 8;
        token[12..].copy_from_slice(&bits.to_be_bytes());
        token
    }

    pub fn read_token_body(body: [u8; 12]) -> HddmResult<(Self, u32)> {
        let [size, format, bits] = body.as_chunks::<4>().0 else {
            unreachable!();
        };
        let size = i32::from_be_bytes(*size);
        let format = i32::from_be_bytes(*format);
        let bits = u32::from_be_bytes(*bits);
        if size != 8 || format != 0 {
            return Err(HddmError::FormatError(format!(
                "unsupported HDDM status token size {size} or format {format}"
            )));
        }
        Ok((Self::from_bits(bits)?, bits))
    }

    pub(crate) fn from_bits(bits: u32) -> HddmResult<Self> {
        let compression = match bits & !0x0f {
            0 | REPOSITIONABLE => Compression::None,
            ZLIB_BLOCKS => Compression::Zlib,
            BZIP2_BLOCKS => Compression::Bzip2,
            other => {
                return Err(HddmError::FormatError(format!(
                    "unsupported HDDM compression bits: {other:#x}"
                )));
            }
        };
        let integrity = match bits & 0x0f {
            0 => Integrity::None,
            1 => Integrity::Crc32,
            other => {
                return Err(HddmError::FormatError(format!(
                    "unsupported HDDM integrity bits: {other:#x}"
                )));
            }
        };
        Ok(Self {
            compression,
            integrity,
        })
    }
}
