use std::io::{self, BufRead, Cursor, Read};

use bzip2::read::BzDecoder;
use flate2::{Crc, Decompress, FlushDecompress, Status};

use crate::{
    Compression, HddmError, HddmResult, Integrity, RecordPosition,
    stream::{STATUS_MARKER, StreamStatus},
};

mod position;
use position::TrackedInput;

pub(crate) struct HddmRecordReader<R: BufRead> {
    raw: TrackedInput<R>,
    status: StreamStatus,
    status_bits: u32,
    block: Cursor<Vec<u8>>,
    block_start: u64,
    // Keep the offset relative to the record data until a seekable source supplies its origin.
    last_position: Option<RecordPosition>,
    seek_failed: bool,
}

impl<R: BufRead> HddmRecordReader<R> {
    pub fn new(raw: R) -> Self {
        Self {
            raw: TrackedInput::new(raw),
            status: StreamStatus::default(),
            status_bits: 0,
            block: Cursor::new(Vec::new()),
            block_start: 0,
            last_position: None,
            seek_failed: false,
        }
    }

    pub(crate) fn status(&self) -> StreamStatus {
        self.status
    }

    pub(crate) fn next_record_payload(&mut self, payload: &mut Vec<u8>) -> HddmResult<bool> {
        self.read_record_payload(payload, false)
    }

    pub(crate) fn read_append_payload(&mut self, payload: &mut Vec<u8>) -> HddmResult<bool> {
        self.read_record_payload(payload, true)
    }

    pub(crate) fn skip_record(&mut self) -> HddmResult<bool> {
        let Some((size_bytes, position)) = self.next_record_size(false)? else {
            return Ok(false);
        };
        let mut remaining = i32::from_be_bytes(size_bytes) as usize;
        let mut crc = self.record_crc(&size_bytes);
        while remaining != 0 {
            let bytes = self.fill_decoded()?;
            let width = bytes.len().min(remaining);
            if width == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            if let Some(crc) = &mut crc {
                crc.update(&bytes[..width]);
            }
            self.consume_decoded(width);
            remaining -= width;
        }
        self.verify_record_crc(crc)?;
        self.last_position = Some(position);
        Ok(true)
    }

    fn read_record_payload(
        &mut self,
        payload: &mut Vec<u8>,
        validating_append: bool,
    ) -> HddmResult<bool> {
        payload.clear();
        let Some((size_bytes, position)) = self.next_record_size(validating_append)? else {
            return Ok(false);
        };
        let size = i32::from_be_bytes(size_bytes) as usize;
        // Copy bytes as they arrive so a truncated record cannot force a large allocation.
        while payload.len() < size {
            let bytes = self.fill_decoded()?;
            let width = bytes.len().min(size - payload.len());
            if width == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            payload.extend_from_slice(&bytes[..width]);
            self.consume_decoded(width);
        }
        let mut crc = self.record_crc(&size_bytes);
        if let Some(crc) = &mut crc {
            crc.update(payload);
        }
        self.verify_record_crc(crc)?;
        self.last_position = Some(position);
        Ok(true)
    }

    fn next_record_size(
        &mut self,
        validating_append: bool,
    ) -> HddmResult<Option<([u8; 4], RecordPosition)>> {
        if self.seek_failed {
            return Err(HddmError::FormatError(
                "seek to a record before continuing after the source position could not be restored".into(),
            ));
        }
        loop {
            let Some((size_bytes, position)) = self.next_frame_word()? else {
                return Ok(None);
            };
            let size = i32::from_be_bytes(size_bytes);
            match size {
                0 => {
                    if validating_append && self.status == StreamStatus::default() {
                        // The C reader stops here and would miss records added after it.
                        return Err(HddmError::FormatError(
                            "cannot append after a zero-length plain record".into(),
                        ));
                    }
                    continue;
                }
                STATUS_MARKER => {
                    let mut body = [0; 12];
                    self.read_decoded_exact(&mut body)?;
                    let (status, bits) = StreamStatus::read_token_body(body)?;
                    if validating_append
                        && self.status.compression != Compression::None
                        && status.compression == Compression::None
                    {
                        return Err(HddmError::FormatError(
                            "cannot append to a stream that returned from compressed to plain output".into(),
                        ));
                    }
                    self.apply_status(status, bits)?;
                }
                size if size < 0 || size % 4 != 0 => {
                    return Err(HddmError::FormatError(format!(
                        "invalid HDDM record size: {size}"
                    )));
                }
                _ => return Ok(Some((size_bytes, position))),
            }
        }
    }

    fn record_crc(&self, size_bytes: &[u8; 4]) -> Option<Crc> {
        (self.status.integrity == Integrity::Crc32).then(|| {
            let mut crc = Crc::new();
            crc.update(size_bytes);
            crc
        })
    }

    fn verify_record_crc(&mut self, crc: Option<Crc>) -> HddmResult<()> {
        if let Some(crc) = crc {
            let mut trailer = [0; 4];
            self.read_decoded_exact(&mut trailer)?;
            let recorded = u32::from_be_bytes(trailer);
            let computed = crc.sum();
            if computed != recorded {
                return Err(HddmError::FormatError(format!(
                    "HDDM CRC32 mismatch: stored {recorded:#010x}, computed {computed:#010x}"
                )));
            }
        }
        Ok(())
    }

    fn next_frame_word(&mut self) -> HddmResult<Option<([u8; 4], RecordPosition)>> {
        if self.status.compression == Compression::None {
            let position = RecordPosition {
                block_start: self.raw.offset(),
                block_offset: 0,
                block_status: self.status_bits,
            };
            return Ok(read_word_or_eof(&mut self.raw)?.map(|word| (word, position)));
        }
        if self.fill_decoded()?.is_empty() {
            return Ok(None);
        }
        let position = RecordPosition {
            block_start: self.block_start,
            block_offset: u32::try_from(self.block.position()).map_err(|_| {
                HddmError::FormatError(
                    "HDDM decoded block offset exceeds the native position range".into(),
                )
            })?,
            block_status: self.status_bits,
        };
        let mut size = [0; 4];
        self.read_decoded_exact(&mut size)?;
        Ok(Some((size, position)))
    }

    fn apply_status(&mut self, status: StreamStatus, bits: u32) -> HddmResult<()> {
        if status.compression != self.status.compression && !self.block_empty() {
            return Err(HddmError::FormatError(
                "HDDM compression changed before the block ended".into(),
            ));
        }
        self.status = status;
        self.status_bits = bits;
        Ok(())
    }

    fn block_empty(&self) -> bool {
        self.block.position() as usize == self.block.get_ref().len()
    }

    fn fill_decoded(&mut self) -> HddmResult<&[u8]> {
        if self.status.compression == Compression::None {
            return Ok(self.raw.fill_buf()?);
        }
        while self.block_empty() {
            if !self.load_next_block()? {
                return Ok(&[]);
            }
        }
        Ok(self.block.fill_buf()?)
    }

    fn consume_decoded(&mut self, width: usize) {
        if self.status.compression == Compression::None {
            self.raw.consume(width);
        } else {
            self.block.consume(width);
        }
    }

    fn read_decoded_exact(&mut self, mut out: &mut [u8]) -> HddmResult<()> {
        if self.status.compression == Compression::None {
            self.raw.read_exact(out)?;
            return Ok(());
        }
        while !out.is_empty() {
            let bytes = self.fill_decoded()?;
            let width = bytes.len().min(out.len());
            if width == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            out[..width].copy_from_slice(&bytes[..width]);
            self.block.consume(width);
            out = &mut out[width..];
        }
        Ok(())
    }

    fn load_next_block(&mut self) -> HddmResult<bool> {
        let start = self.raw.offset();
        let Some(decoded) = read_block(&mut self.raw, self.status.compression)? else {
            return Ok(false);
        };
        self.block_start = start;
        self.block = Cursor::new(decoded);
        Ok(true)
    }
}

fn read_block(raw: &mut impl BufRead, compression: Compression) -> HddmResult<Option<Vec<u8>>> {
    let Some(size) = read_word_or_eof(raw)? else {
        return Ok(None);
    };
    let size = i32::from_be_bytes(size);
    if size <= STATUS_MARKER {
        return Err(HddmError::FormatError(format!(
            "invalid HDDM compressed block size: {size}"
        )));
    }
    let mut compressed = Vec::new();
    raw.take(size as u64).read_to_end(&mut compressed)?;
    if compressed.len() != size as usize {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    let decoded = match compression {
        Compression::Zlib => decode_zlib(&compressed)?,
        Compression::Bzip2 => {
            let mut decoder = BzDecoder::new(compressed.as_slice());
            let mut decoded = Vec::new();
            decoder.read_to_end(&mut decoded)?;
            if decoder.total_in() != compressed.len() as u64 {
                return Err(HddmError::FormatError(
                    "trailing bytes in HDDM bzip2 block".into(),
                ));
            }
            decoded
        }
        Compression::None => unreachable!(),
    };
    Ok(Some(decoded))
}

fn read_word_or_eof(raw: &mut impl BufRead) -> HddmResult<Option<[u8; 4]>> {
    if raw.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut word = [0; 4];
    raw.read_exact(&mut word)?;
    Ok(Some(word))
}

fn decode_zlib(compressed: &[u8]) -> HddmResult<Vec<u8>> {
    let mut decoder = Decompress::new(true);
    let mut decoded = Vec::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        let read = decoder.total_in();
        let written = decoder.total_out();
        let status = decoder
            .decompress(
                &compressed[read as usize..],
                &mut buffer,
                FlushDecompress::None,
            )
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let added = (decoder.total_out() - written) as usize;
        decoded.extend_from_slice(&buffer[..added]);
        if status == Status::StreamEnd {
            if decoder.total_in() != compressed.len() as u64 {
                return Err(HddmError::FormatError(
                    "trailing bytes in HDDM zlib block".into(),
                ));
            }
            return Ok(decoded);
        }
        if added == 0 && decoder.total_in() == read {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
    }
}
