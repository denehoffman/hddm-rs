use std::io::Write;

use bzip2::{Compression as BzCompression, write::BzEncoder};
use flate2::{Compression as FlateCompression, write::ZlibEncoder};

use crate::{
    Compression, HddmError, HddmResult, HddmString, K_BZ2_COMPRESSION, K_NO_COMPRESSION,
    K_Z_COMPRESSION, xdr::XdrWriter,
};

fn wire_size(size: usize, kind: &str) -> HddmResult<i32> {
    i32::try_from(size)
        .map_err(|_| HddmError::FormatError(format!("HDDM {kind} too large: {size}")))
}

pub struct HddmWriter<W: Write> {
    xdr: XdrWriter<W>,
    scratch: Vec<Vec<u8>>,
}

impl<W: Write> HddmWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            xdr: XdrWriter::new(inner),
            scratch: Vec::new(),
        }
    }

    pub fn flush(&mut self) -> HddmResult<()> {
        Ok(self.xdr.inner.flush()?)
    }

    pub fn write_i32(&mut self, x: i32) -> HddmResult<()> {
        Ok(self.xdr.write_i32(x)?)
    }

    pub fn write_u32(&mut self, x: u32) -> HddmResult<()> {
        Ok(self.xdr.write_u32(x)?)
    }

    pub fn write_i64(&mut self, x: i64) -> HddmResult<()> {
        Ok(self.xdr.write_i64(x)?)
    }

    pub fn write_u64(&mut self, x: u64) -> HddmResult<()> {
        Ok(self.xdr.write_u64(x)?)
    }

    pub fn write_f32(&mut self, x: f32) -> HddmResult<()> {
        Ok(self.xdr.write_f32(x)?)
    }

    pub fn write_f64(&mut self, x: f64) -> HddmResult<()> {
        Ok(self.xdr.write_f64(x)?)
    }

    pub fn write_bool(&mut self, x: bool) -> HddmResult<()> {
        Ok(self.xdr.write_bool(x)?)
    }

    /// Write an HDDM string. Embedded NUL bytes are rejected for C interoperability.
    pub fn write_string(&mut self, s: &str) -> HddmResult<()> {
        Ok(self.xdr.write_string(s)?)
    }

    pub fn write_element<F>(&mut self, f: F) -> HddmResult<()>
    where
        F: FnOnce(&mut HddmWriter<Vec<u8>>) -> HddmResult<()>,
    {
        // Pass the remaining buffers down so each active element gets its own allocation.
        let mut payload_writer = HddmWriter {
            xdr: XdrWriter::new(self.scratch.pop().unwrap_or_default()),
            scratch: std::mem::take(&mut self.scratch),
        };
        let result = f(&mut payload_writer);
        let HddmWriter { xdr, scratch } = payload_writer;
        self.scratch = scratch;
        let mut payload = xdr.into_inner();
        let result = result.and_then(|()| {
            self.write_i32(wire_size(payload.len(), "element")?)?;
            self.xdr.write_all(&payload)?;
            Ok(())
        });
        payload.clear();
        self.scratch.push(payload);
        result
    }

    pub fn write_list<T: HddmWrite>(&mut self, items: &[T]) -> HddmResult<()> {
        self.write_optional_list((!items.is_empty()).then_some(items))
    }

    /// Write an absent list or a present list with its count, including zero.
    pub fn write_optional_list<T: HddmWrite>(&mut self, items: Option<&[T]>) -> HddmResult<()> {
        self.write_element(|w| {
            if let Some(items) = items {
                w.write_i32(wire_size(items.len(), "list count")?)?;

                for item in items {
                    item.write_contents(w)?;
                }
            }

            Ok(())
        })
    }

    pub fn write_link<T: HddmWrite>(&mut self, item: &Option<T>) -> HddmResult<()> {
        self.write_element(|w| {
            if let Some(item) = item {
                item.write_contents(w)?;
            }

            Ok(())
        })
    }

    pub fn write_required_link<T: HddmWrite>(&mut self, item: &T) -> HddmResult<()> {
        self.write_element(|w| item.write_contents(w))
    }

    pub fn into_inner(self) -> W {
        self.xdr.into_inner()
    }
}

pub trait HddmWrite {
    fn write_contents<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()>;

    fn write_hddm<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_element(|w| self.write_contents(w))
    }
}

pub trait HddmPrimitiveWrite {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()>;
}

impl HddmPrimitiveWrite for i32 {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_i32(*self)
    }
}

impl HddmPrimitiveWrite for u32 {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_u32(*self)
    }
}

impl HddmPrimitiveWrite for i64 {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_i64(*self)
    }
}

impl HddmPrimitiveWrite for u64 {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_u64(*self)
    }
}

impl HddmPrimitiveWrite for f32 {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_f32(*self)
    }
}

impl HddmPrimitiveWrite for f64 {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_f64(*self)
    }
}

impl HddmPrimitiveWrite for bool {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_bool(*self)
    }
}

impl HddmPrimitiveWrite for String {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        w.write_string(self)
    }
}

impl HddmPrimitiveWrite for HddmString {
    fn write_primitive<W: Write>(&self, w: &mut HddmWriter<W>) -> HddmResult<()> {
        Ok(w.xdr.write_string_bytes(self.as_bytes())?)
    }
}

pub struct HddmRecordWriter<W: Write> {
    raw: W,
    compression: Compression,
    buffer: Vec<u8>,
    record_writer: HddmWriter<Vec<u8>>,
}
impl<W: Write> HddmRecordWriter<W> {
    pub fn new(raw: W) -> Self {
        Self {
            raw,
            compression: Compression::None,
            buffer: Vec::new(),
            record_writer: HddmWriter::new(Vec::new()),
        }
    }
    pub fn switch_compression(&mut self, compression: Compression) -> HddmResult<()> {
        if compression == self.compression {
            return Ok(());
        }
        self.flush_block()?;
        self.write_status_token(compression)?;
        self.compression = compression;
        Ok(())
    }
    pub fn write_record<T: HddmWrite>(&mut self, record: &T) -> HddmResult<()> {
        self.record_writer.xdr.inner.clear();
        record.write_hddm(&mut self.record_writer)?;
        let bytes = &self.record_writer.xdr.inner;
        // The upstream C reader adds the size word to the payload length in a signed int.
        let frame_size = wire_size(bytes.len(), "record frame")?;
        let valid_frame = bytes.first_chunk().is_some_and(|prefix| {
            let payload_size = i32::from_be_bytes(*prefix);
            payload_size > 0 && payload_size % 4 == 0 && payload_size == frame_size - 4
        });
        if !valid_frame {
            return Err(HddmError::FormatError(
                "invalid HDDM record frame".to_string(),
            ));
        }
        match self.compression {
            Compression::None => {
                self.raw.write_all(bytes)?;
            }
            Compression::Zlib | Compression::Bzip2 => {
                self.buffer.extend_from_slice(bytes);
                self.flush_block()?;
            }
        }
        Ok(())
    }
    pub fn flush(&mut self) -> HddmResult<()> {
        self.flush_block()?;
        self.raw.flush()?;
        Ok(())
    }
    fn write_status_token(&mut self, compression: Compression) -> HddmResult<()> {
        let status_bits: i32 = match compression {
            Compression::None => K_NO_COMPRESSION,
            Compression::Zlib => K_Z_COMPRESSION,
            Compression::Bzip2 => K_BZ2_COMPRESSION,
        };
        self.raw.write_all(&1i32.to_be_bytes())?;
        self.raw.write_all(&8i32.to_be_bytes())?;
        self.raw.write_all(&0i32.to_be_bytes())?;
        self.raw.write_all(&status_bits.to_be_bytes())?;
        Ok(())
    }
    fn flush_block(&mut self) -> HddmResult<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let compressed = match self.compression {
            Compression::None => {
                self.raw.write_all(&self.buffer)?;
                self.buffer.clear();
                return Ok(());
            }
            Compression::Zlib => {
                let mut encoder = ZlibEncoder::new(Vec::new(), FlateCompression::default());
                encoder.write_all(&self.buffer)?;
                encoder.finish()?
            }
            Compression::Bzip2 => {
                let mut encoder = BzEncoder::new(Vec::new(), BzCompression::new(9));
                encoder.write_all(&self.buffer)?;
                encoder.finish()?
            }
        };
        let size = wire_size(compressed.len(), "compressed block")?;
        self.raw.write_all(&size.to_be_bytes())?;
        self.raw.write_all(&compressed)?;
        self.buffer.clear();
        Ok(())
    }
}
