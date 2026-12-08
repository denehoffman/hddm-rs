use std::io::{self, Write};

use bzip2::{Compression as BzCompression, write::BzEncoder};
use flate2::{Compression as FlateCompression, Crc, write::ZlibEncoder};

use crate::{
    Compression, HddmError, HddmResult, HddmString, Integrity, stream::StreamStatus, xdr::XdrWriter,
};

mod layout;
pub(crate) use layout::ElementLayout;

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

    /// Write an HDDM string. Embedded NUL bytes require C++ string mode.
    pub fn write_string(&mut self, s: &str) -> HddmResult<()> {
        Ok(self.xdr.write_string(s)?)
    }

    pub fn write_element<F>(&mut self, f: F) -> HddmResult<()>
    where
        F: FnOnce(&mut HddmWriter<Vec<u8>>) -> HddmResult<()>,
    {
        // Pass the remaining buffers down so each active element gets its own allocation.
        let mut xdr = XdrWriter::new(self.scratch.pop().unwrap_or_default());
        xdr.allow_embedded_nul = self.xdr.allow_embedded_nul;
        let mut payload_writer = HddmWriter {
            xdr,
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
    status: StreamStatus,
    failed: bool,
    record_writer: HddmWriter<Vec<u8>>,
}
impl<W: Write> HddmRecordWriter<W> {
    pub fn new(raw: W, status: StreamStatus) -> Self {
        Self {
            raw,
            status,
            failed: false,
            record_writer: HddmWriter::new(Vec::new()),
        }
    }

    pub(crate) fn compression(&self) -> Compression {
        self.status.compression
    }

    pub(crate) fn allow_cpp_strings(&mut self) {
        self.record_writer.xdr.allow_embedded_nul = true;
    }

    pub fn switch_compression(&mut self, compression: Compression) -> HddmResult<()> {
        self.switch_status(StreamStatus {
            compression,
            ..self.status
        })
    }

    pub fn switch_integrity(&mut self, integrity: Integrity) -> HddmResult<()> {
        self.switch_status(StreamStatus {
            integrity,
            ..self.status
        })
    }

    fn switch_status(&mut self, status: StreamStatus) -> HddmResult<()> {
        self.check_writable()?;
        if status == self.status {
            return Ok(());
        }
        // A status word is carried by the active codec, just like a record.
        let result = write_stream_bytes(&mut self.raw, self.status.compression, &status.token());
        self.check_output(result)?;
        self.status = status;
        Ok(())
    }
    pub fn write_record<T: HddmWrite>(
        &mut self,
        record: &T,
        layout: &ElementLayout,
    ) -> HddmResult<()> {
        self.check_writable()?;
        self.record_writer.xdr.inner.clear();
        record.write_hddm(&mut self.record_writer)?;
        let bytes = &mut self.record_writer.xdr.inner;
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
        layout.validate(&bytes[4..], self.record_writer.xdr.allow_embedded_nul)?;
        if self.status.integrity == Integrity::Crc32 {
            let mut crc = Crc::new();
            crc.update(bytes);
            bytes.extend_from_slice(&crc.sum().to_be_bytes());
        }
        let result = write_stream_bytes(&mut self.raw, self.status.compression, bytes);
        self.check_output(result)
    }
    pub fn flush(&mut self) -> HddmResult<()> {
        self.check_writable()?;
        let result = self.raw.flush().map_err(Into::into);
        self.check_output(result)
    }

    pub(crate) fn into_inner(self) -> W {
        self.raw
    }

    fn check_writable(&self) -> HddmResult<()> {
        if self.failed {
            return Err(
                io::Error::new(io::ErrorKind::BrokenPipe, "HDDM output previously failed").into(),
            );
        }
        Ok(())
    }

    fn check_output(&mut self, result: HddmResult<()>) -> HddmResult<()> {
        self.failed = result.is_err();
        result
    }
}

fn write_stream_bytes<W: Write>(
    raw: &mut W,
    compression: Compression,
    bytes: &[u8],
) -> HddmResult<()> {
    if compression == Compression::None {
        raw.write_all(bytes)?;
    } else {
        // Keep each member well within the original xstream input buffer, even
        // for large records whose data grows slightly after compression.
        for chunk in bytes.chunks(256 * 1024) {
            raw.write_all(&compress_block(chunk, compression)?)?;
        }
    }
    Ok(())
}

fn compress_block(bytes: &[u8], compression: Compression) -> HddmResult<Vec<u8>> {
    let prefix = vec![0; 4];
    let mut block = match compression {
        Compression::Zlib => {
            let mut encoder = ZlibEncoder::new(prefix, FlateCompression::default());
            encoder.write_all(bytes)?;
            encoder.finish()?
        }
        Compression::Bzip2 => {
            let mut encoder = BzEncoder::new(prefix, BzCompression::new(9));
            encoder.write_all(bytes)?;
            encoder.finish()?
        }
        Compression::None => unreachable!(),
    };
    let size = wire_size(block.len() - 4, "compressed block")?;
    block[..4].copy_from_slice(&size.to_be_bytes());
    Ok(block)
}
