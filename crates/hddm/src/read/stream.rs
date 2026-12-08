use std::io::{self, BufRead, Cursor, Read};

use bzip2::read::BzDecoder;
use flate2::{Crc, Decompress, FlushDecompress, Status};

use crate::{
    Compression, HddmError, HddmResult, Integrity,
    stream::{STATUS_MARKER, StreamStatus},
};

pub(crate) struct HddmRecordReader<R: BufRead> {
    raw: R,
    status: StreamStatus,
    block: Cursor<Vec<u8>>,
}

impl<R: BufRead> HddmRecordReader<R> {
    pub fn new(raw: R) -> Self {
        Self {
            raw,
            status: StreamStatus::default(),
            block: Cursor::new(Vec::new()),
        }
    }

    pub fn next_record_payload(&mut self) -> HddmResult<Option<Vec<u8>>> {
        loop {
            let Some(size_bytes) = self.next_record_size()? else {
                return Ok(None);
            };
            let size = i32::from_be_bytes(size_bytes);
            match size {
                0 => continue,
                STATUS_MARKER => {
                    let mut body = [0; 12];
                    self.read_decoded_exact(&mut body)?;
                    self.apply_status(StreamStatus::read_token_body(body)?)?;
                }
                size if size < 0 || size % 4 != 0 => {
                    return Err(HddmError::FormatError(format!(
                        "invalid HDDM record size: {size}"
                    )));
                }
                size => {
                    let mut payload = vec![0; size as usize];
                    self.read_decoded_exact(&mut payload)?;
                    if self.status.integrity == Integrity::Crc32 {
                        let mut trailer = [0; 4];
                        self.read_decoded_exact(&mut trailer)?;
                        let mut crc = Crc::new();
                        crc.update(&size_bytes);
                        crc.update(&payload);
                        let recorded = u32::from_be_bytes(trailer);
                        if crc.sum() != recorded {
                            return Err(HddmError::FormatError(format!(
                                "HDDM CRC32 mismatch: stored {recorded:#010x}, computed {:#010x}",
                                crc.sum()
                            )));
                        }
                    }
                    return Ok(Some(payload));
                }
            }
        }
    }

    fn next_record_size(&mut self) -> HddmResult<Option<[u8; 4]>> {
        if self.status.compression == Compression::None {
            return read_word_or_eof(&mut self.raw);
        }
        while self.block_empty() {
            if !self.load_next_block()? {
                return Ok(None);
            }
        }
        let mut size = [0; 4];
        self.read_decoded_exact(&mut size)?;
        Ok(Some(size))
    }

    fn apply_status(&mut self, status: StreamStatus) -> HddmResult<()> {
        if status.compression != self.status.compression && !self.block_empty() {
            return Err(HddmError::FormatError(
                "HDDM compression changed before the block ended".into(),
            ));
        }
        self.status = status;
        Ok(())
    }

    fn block_empty(&self) -> bool {
        self.block.position() as usize == self.block.get_ref().len()
    }

    fn read_decoded_exact(&mut self, mut out: &mut [u8]) -> HddmResult<()> {
        if self.status.compression == Compression::None {
            self.raw.read_exact(out)?;
            return Ok(());
        }
        while !out.is_empty() {
            if self.block_empty() && !self.load_next_block()? {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            let n = self.block.read(out)?;
            out = &mut out[n..];
        }
        Ok(())
    }

    fn load_next_block(&mut self) -> HddmResult<bool> {
        let Some(size) = read_word_or_eof(&mut self.raw)? else {
            return Ok(false);
        };
        let size = i32::from_be_bytes(size);
        if size <= STATUS_MARKER {
            return Err(HddmError::FormatError(format!(
                "invalid HDDM compressed block size: {size}"
            )));
        }
        let mut compressed = Vec::new();
        (&mut self.raw)
            .take(size as u64)
            .read_to_end(&mut compressed)?;
        if compressed.len() != size as usize {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        let decoded = match self.status.compression {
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
        self.block = Cursor::new(decoded);
        Ok(true)
    }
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
