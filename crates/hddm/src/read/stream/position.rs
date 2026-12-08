use std::io::{self, BufRead, Cursor, Read, Seek, SeekFrom};

use super::{HddmRecordReader, read_block};
use crate::{Compression, HddmError, HddmResult, RecordPosition, stream::StreamStatus};

pub(super) struct TrackedInput<R> {
    reader: R,
    offset: u64,
    origin: Option<u64>,
}

impl<R> TrackedInput<R> {
    pub(super) fn new(reader: R) -> Self {
        Self {
            reader,
            offset: 0,
            origin: None,
        }
    }

    pub(super) fn offset(&self) -> u64 {
        self.offset
    }
}

impl<R: Read> Read for TrackedInput<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(out)?;
        self.offset += count as u64;
        Ok(count)
    }
}

impl<R: BufRead> BufRead for TrackedInput<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.reader.fill_buf()
    }

    fn consume(&mut self, count: usize) {
        self.reader.consume(count);
        self.offset += count as u64;
    }
}

impl<R: Seek> TrackedInput<R> {
    fn origin(&mut self) -> HddmResult<u64> {
        if let Some(origin) = self.origin {
            return Ok(origin);
        }
        let origin = self
            .reader
            .stream_position()?
            .checked_sub(self.offset)
            .ok_or_else(|| HddmError::FormatError("invalid HDDM source position".into()))?;
        self.origin = Some(origin);
        Ok(origin)
    }

    fn move_to(&mut self, origin: u64, offset: u64) -> io::Result<()> {
        let absolute = origin
            .checked_add(offset)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "HDDM position overflow"))?;
        if self.reader.seek(SeekFrom::Start(absolute))? != absolute {
            return Err(io::Error::other("could not set HDDM source position"));
        }
        self.offset = offset;
        Ok(())
    }
}

impl<R: BufRead + Seek> HddmRecordReader<R> {
    pub(crate) fn record_position(&mut self) -> HddmResult<Option<RecordPosition>> {
        let Some(mut position) = self.last_position else {
            return Ok(None);
        };
        position.block_start = self
            .raw
            .origin()?
            .checked_add(position.block_start)
            .ok_or_else(|| HddmError::FormatError("HDDM position overflow".into()))?;
        Ok(Some(position))
    }

    pub(crate) fn seek_to_record(&mut self, position: RecordPosition) -> HddmResult<()> {
        let status = StreamStatus::from_bits(position.block_status)?;
        let origin = self.raw.origin()?;
        let start = position.block_start.checked_sub(origin).ok_or_else(|| {
            HddmError::FormatError("HDDM position precedes the record data".into())
        })?;
        let offset = u64::from(position.block_offset);

        if status.compression == Compression::None && offset != 0 {
            return Err(HddmError::FormatError(
                "uncompressed HDDM positions require a zero block offset".into(),
            ));
        }

        if !self.seek_failed
            && status.compression != Compression::None
            && status.compression == self.status.compression
            && start == self.block_start
            && !self.block.get_ref().is_empty()
        {
            set_block_position(&mut self.block, offset)?;
        } else {
            let old_offset = self.raw.offset();
            match self.seek_block(origin, start, offset, status.compression) {
                Ok(block) => {
                    self.block = block;
                    self.block_start = start;
                }
                Err(error) => {
                    if let Err(restore_error) = self.raw.move_to(origin, old_offset) {
                        self.seek_failed = true;
                        self.last_position = None;
                        return Err(io::Error::other(format!(
                            "{error}. Could not restore the HDDM source position ({restore_error})"
                        ))
                        .into());
                    }
                    return Err(error);
                }
            }
        }

        self.status = status;
        self.status_bits = position.block_status;
        self.last_position = None;
        self.seek_failed = false;
        Ok(())
    }

    fn seek_block(
        &mut self,
        origin: u64,
        start: u64,
        offset: u64,
        compression: Compression,
    ) -> HddmResult<Cursor<Vec<u8>>> {
        self.raw.move_to(origin, start)?;
        if compression == Compression::None {
            if self.raw.fill_buf()?.is_empty() {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            return Ok(Cursor::new(Vec::new()));
        }
        let decoded = read_block(&mut self.raw, compression)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let mut block = Cursor::new(decoded);
        set_block_position(&mut block, offset)?;
        Ok(block)
    }
}

fn set_block_position(block: &mut Cursor<Vec<u8>>, offset: u64) -> HddmResult<()> {
    if offset >= block.get_ref().len() as u64 {
        return Err(HddmError::FormatError(
            "HDDM position is outside its decoded block".into(),
        ));
    }
    block.set_position(offset);
    Ok(())
}
