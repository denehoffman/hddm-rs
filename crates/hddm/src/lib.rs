pub(crate) mod error;
pub mod header;
pub(crate) mod particles;
pub(crate) mod plan;
pub(crate) mod read;
mod stream;
mod string;
pub(crate) mod write;
pub(crate) mod xdr;

pub mod prelude {
    pub use crate::{
        ChildPlan, Compression, ElementPlan, ElementReader, HddmError, HddmFileReader,
        HddmFileWriter, HddmModel, HddmPrimitiveRead, HddmPrimitiveWrite, HddmRead,
        HddmReadPlanned, HddmReader, HddmResult, HddmSchema, HddmStreamReader, HddmStreamWriter,
        HddmString, HddmWrite, HddmWriter, Integrity, ModelPlan, RecordPosition, build_model_plan,
        validate_models,
    };
}

use std::{
    collections::{HashMap, hash_map::Entry},
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Read, Seek, Write},
    path::Path,
};

pub use error::{HddmError, HddmResult};
#[cfg(feature = "derive")]
pub use hddm_derive::{HddmRead, HddmWrite};
pub use header::HddmModel;
pub use particles::Particle;
pub use plan::{ChildPlan, ElementPlan, ModelPlan, build_model_plan, validate_models};
pub use read::{ElementReader, HddmPrimitiveRead, HddmRead, HddmReadPlanned, HddmReader};
pub use stream::{Integrity, RecordPosition};
pub use string::HddmString;
pub use write::{HddmPrimitiveWrite, HddmWrite, HddmWriter};

use crate::{
    header::{format_stream_header, read_hddm_header_from_bytes, read_header_streaming},
    read::HddmRecordReader,
    stream::StreamStatus,
    write::{ElementLayout, HddmRecordWriter},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    None,
    Zlib,
    Bzip2,
}

pub struct HddmFile;
impl HddmFile {
    pub fn open<P: AsRef<Path>>(path: P) -> HddmResult<HddmFileReader> {
        HddmFileReader::open(path)
    }
    pub fn create<P: AsRef<Path>, S: AsRef<str>>(path: P, model: S) -> HddmResult<HddmFileWriter> {
        HddmFileWriter::new(
            path,
            WriteMode::Create {
                model: model.as_ref().to_string(),
            },
            Compression::None,
        )
    }
    /// Validate the existing file and inherit its final compression and integrity settings.
    pub fn append<P: AsRef<Path>>(path: P) -> HddmResult<HddmFileWriter> {
        HddmFileWriter::open_append(path.as_ref(), None, None)
    }

    /// Validate the existing file and check its header against the expected record schema.
    pub fn append_for<T: HddmSchema>(path: impl AsRef<Path>) -> HddmResult<HddmFileWriter> {
        HddmFileWriter::open_append(path.as_ref(), Some(T::model()), None)
    }
}

/// An HDDM reader backed by a buffered file.
pub type HddmFileReader = HddmStreamReader<BufReader<File>>;

/// Reads the header and records of an HDDM byte stream.
pub struct HddmStreamReader<R: BufRead> {
    pub header: HddmModel,
    records: HddmRecordReader<R>,
    payload: Vec<u8>,
    plan_cache: HashMap<usize, ModelPlan>,
}
impl HddmFileReader {
    pub fn open<P: AsRef<Path>>(path: P) -> HddmResult<Self> {
        Self::from_reader(File::open(path)?)
    }
}

impl<R: Read> HddmStreamReader<BufReader<R>> {
    /// Buffer a byte source and read its HDDM header.
    pub fn from_reader(raw: R) -> HddmResult<Self> {
        Self::from_bufread(BufReader::new(raw))
    }
}

impl<R: BufRead> HddmStreamReader<R> {
    /// Read the HDDM header from an existing buffered source.
    pub fn from_bufread(mut raw: R) -> HddmResult<Self> {
        let (header, _) = read_header_streaming(&mut raw)?;
        Ok(Self {
            header,
            records: HddmRecordReader::new(raw),
            payload: Vec::new(),
            plan_cache: HashMap::new(),
        })
    }
    pub fn header(&self) -> &HddmModel {
        &self.header
    }

    /// Compare the schema once and iterate over the remaining records.
    ///
    /// An incompatible schema is returned when the iterator is created. The iterator
    /// stops after yielding the first I/O or decode error.
    pub fn records<T>(&mut self) -> HddmResult<impl Iterator<Item = HddmResult<T>> + '_>
    where
        T: HddmRead + HddmReadPlanned + HddmSchema,
    {
        let plan = Self::plan_for::<T>(&self.header, &mut self.plan_cache)?;
        let records = &mut self.records;
        let payload = &mut self.payload;
        let mut done = false;
        Ok(std::iter::from_fn(move || {
            if done {
                return None;
            }

            let record = match records.next_record_payload(payload) {
                Ok(true) => Self::decode_record::<T>(payload, plan),
                Ok(false) => {
                    done = true;
                    return None;
                }
                Err(error) => Err(error),
            };
            done = record.is_err();
            Some(record)
        }))
    }

    pub fn read_record<T>(&mut self) -> HddmResult<Option<T>>
    where
        T: HddmRead + HddmReadPlanned + HddmSchema,
    {
        let plan = Self::plan_for::<T>(&self.header, &mut self.plan_cache)?;
        if !self.records.next_record_payload(&mut self.payload)? {
            return Ok(None);
        }
        Self::decode_record(&mut self.payload, plan).map(Some)
    }

    /// Skip one record without decoding its fields. Returns `false` at clean EOF.
    /// Checks framing and verifies the record's CRC32 when present.
    pub fn skip_record(&mut self) -> HddmResult<bool> {
        self.records.skip_record()
    }

    /// Skip up to `count` records and return how many were skipped before EOF.
    pub fn skip_records(&mut self, count: usize) -> HddmResult<usize> {
        let mut skipped = 0;
        while skipped < count && self.skip_record()? {
            skipped += 1;
        }
        Ok(skipped)
    }

    fn plan_for<'a, T: HddmSchema>(
        input: &HddmModel,
        plans: &'a mut HashMap<usize, ModelPlan>,
    ) -> HddmResult<Option<&'a ModelPlan>> {
        let target = T::model();
        if input == target {
            return Ok(None);
        }

        // Schemas are static. Multiple layouts can share the same HDDM class.
        let plan = match plans.entry(std::ptr::from_ref(target).addr()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(build_model_plan(input, target)?),
        };
        Ok(Some(plan))
    }

    fn decode_record<T: HddmRead + HddmReadPlanned>(
        payload: &mut Vec<u8>,
        plan: Option<&ModelPlan>,
    ) -> HddmResult<T> {
        let mut element = ElementReader::from_payload(std::mem::take(payload));
        let result = if let Some(plan) = plan {
            T::read_contents_planned(&mut element, &plan.root)
        } else {
            T::read_contents(&mut element)
        };
        let result = result.and_then(|value| element.ensure_empty().map(|()| value));
        *payload = element.into_payload();
        result
    }
}

impl<R: BufRead + Seek> HddmStreamReader<R> {
    /// Return the start of the last record whose frame and checksum were read or skipped.
    ///
    /// Returns `None` before consuming a record and after a successful seek.
    /// A read or skip that reaches EOF leaves the last position available.
    pub fn record_position(&mut self) -> HddmResult<Option<RecordPosition>> {
        self.records.record_position()
    }

    /// Move to a record position saved from the same, unchanged stream.
    ///
    /// The next read or skip starts at that record. The three position fields
    /// can also be taken from the native C++ reader's `streamposition`.
    pub fn seek_to_record(&mut self, position: RecordPosition) -> HddmResult<()> {
        self.records.seek_to_record(position)
    }
}

/// An HDDM writer backed by a locked, buffered file.
pub type HddmFileWriter = HddmStreamWriter<BufWriter<File>>;

const FILE_WRITE_BUFFER_SIZE: usize = 128 * 1024;

/// Writes a header and schema-checked records to an HDDM byte stream.
///
/// Compressed records are buffered in blocks. Call `flush` or `finish` to
/// emit pending records and report any write errors.
pub struct HddmStreamWriter<W: Write> {
    records: HddmRecordWriter<W>,
    schema: HddmModel,
    layout: ElementLayout,
    accepted_models: Vec<usize>,
    appending: bool,
}
pub enum WriteMode {
    Create {
        model: String,
    },
    /// Append with the compression already active at the end of the file.
    Append,
}

impl HddmFileWriter {
    pub fn new<P: AsRef<Path>>(
        path: P,
        mode: WriteMode,
        compression: Compression,
    ) -> HddmResult<Self> {
        let WriteMode::Create { model } = mode else {
            return Self::open_append(path.as_ref(), None, Some(compression));
        };
        let prepared = Self::prepare_header(&model)?;
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        lock_output_file(&file)?;
        file.set_len(0)?;
        let mut writer = Self::create_output(
            BufWriter::with_capacity(FILE_WRITE_BUFFER_SIZE, file),
            prepared,
        )?;
        writer.set_compression(compression)?;
        Ok(writer)
    }

    fn open_append(
        path: &Path,
        expected_schema: Option<&HddmModel>,
        expected_compression: Option<Compression>,
    ) -> HddmResult<Self> {
        let file = File::options().read(true).append(true).open(path)?;
        lock_output_file(&file)?;
        let mut input = BufReader::new(&file);
        let (schema, header) = read_header_streaming(&mut input)?;
        // The C++ reader locates the binary stream by reading this exact line.
        if !header.ends_with("\n</HDDM>\n") {
            return Err(HddmError::FormatError(
                "append requires the HDDM closing tag on its own LF-terminated line".into(),
            ));
        }
        if schema
            .class_name
            .as_deref()
            .is_none_or(|name| name.trim().is_empty())
        {
            return Err(HddmError::FormatError("missing HDDM class name".into()));
        }
        if expected_schema.is_some_and(|expected| expected != &schema) {
            return Err(HddmError::FormatError(
                "existing file does not match the requested HDDM schema".into(),
            ));
        }
        let layout = Self::record_layout(&schema)?;
        let mut records = HddmRecordReader::new(input);
        let mut payload = Vec::new();
        while records.read_append_payload(&mut payload)? {
            // Native C++ streams can contain length-delimited strings with NUL bytes.
            layout.validate(&payload, true)?;
        }
        let status = records.status();
        if let Some(expected) = expected_compression
            && expected != status.compression
        {
            return Err(HddmError::FormatError(format!(
                "requested HDDM append compression {expected:?} does not match the file's {:?} mode",
                status.compression,
            )));
        }
        Ok(Self::from_output(
            BufWriter::with_capacity(FILE_WRITE_BUFFER_SIZE, file),
            schema,
            layout,
            Some(status),
        ))
    }
}

impl<W: Write> HddmStreamWriter<W> {
    /// Write the model header to a byte sink. Pass a `BufWriter` to buffer writes.
    pub fn from_writer(raw: W, model: impl AsRef<str>) -> HddmResult<Self> {
        Self::create_output(raw, Self::prepare_header(model.as_ref())?)
    }

    fn prepare_header(model: &str) -> HddmResult<(String, HddmModel, ElementLayout)> {
        let header = format_stream_header(model)?;
        let (schema, _) = read_hddm_header_from_bytes(model.as_bytes())?;
        let layout = Self::record_layout(&schema)?;
        Ok((header, schema, layout))
    }

    fn create_output(
        mut raw: W,
        (header, schema, layout): (String, HddmModel, ElementLayout),
    ) -> HddmResult<Self> {
        raw.write_all(header.as_bytes())?;
        Ok(Self::from_output(raw, schema, layout, None))
    }

    fn from_output(
        raw: W,
        schema: HddmModel,
        layout: ElementLayout,
        resume: Option<StreamStatus>,
    ) -> Self {
        Self {
            records: HddmRecordWriter::new(raw, resume.unwrap_or_default()),
            schema,
            layout,
            accepted_models: Vec::new(),
            appending: resume.is_some(),
        }
    }

    fn record_layout(schema: &HddmModel) -> HddmResult<ElementLayout> {
        if schema.root.is_repeated() {
            return Err(HddmError::FormatError(
                "the HDDM root must occur once per record".into(),
            ));
        }
        Ok(ElementLayout::new(&schema.root))
    }

    /// Write a record whose schema matches the output header.
    ///
    /// Schema and encoding errors leave the writer ready for another record.
    /// An I/O error prevents further writing on this writer.
    pub fn write_record<T: HddmWrite + HddmSchema>(&mut self, record: &T) -> HddmResult<()> {
        let model = T::model();
        let key = std::ptr::from_ref(model).addr();
        if !self.accepted_models.contains(&key) {
            if *model != self.schema {
                return Err(HddmError::FormatError(
                    "record schema does not match the HDDM output header".into(),
                ));
            }
            self.accepted_models.push(key);
        }
        self.records.write_record(record, &self.layout)
    }

    /// Allow embedded NUL bytes in HDDM strings and URIs for C++ readers.
    /// The original C bindings truncate such values at the first NUL.
    pub fn with_cpp_strings(mut self) -> Self {
        self.records.allow_cpp_strings();
        self
    }

    /// Changes compression for subsequent records. Re-selecting the current mode has no effect.
    pub fn with_compression(mut self, compression: Compression) -> HddmResult<Self> {
        self.set_compression(compression)?;
        Ok(self)
    }

    /// Changes compression for subsequent records. Re-selecting the current mode has no effect.
    /// Use a new file to return to plain output when exchanging files with the original C++ bindings.
    pub fn set_compression(&mut self, compression: Compression) -> HddmResult<()> {
        if self.appending
            && self.records.compression() != Compression::None
            && compression == Compression::None
        {
            return Err(HddmError::FormatError(
                "cannot switch an appended HDDM stream from compressed to plain output".into(),
            ));
        }
        self.records.switch_compression(compression)
    }

    /// Sets integrity checks for subsequent records.
    pub fn with_integrity(mut self, integrity: Integrity) -> HddmResult<Self> {
        self.set_integrity(integrity)?;
        Ok(self)
    }

    /// Sets integrity checks for subsequent records. Re-selecting the current mode has no effect.
    pub fn set_integrity(&mut self, integrity: Integrity) -> HddmResult<()> {
        self.records.switch_integrity(integrity)
    }

    pub fn flush(&mut self) -> HddmResult<()> {
        self.records.flush()
    }

    /// Flush buffered bytes and drop the underlying writer, closing an owned file.
    pub fn finish(self) -> HddmResult<()> {
        self.into_inner().map(drop)
    }

    /// Flush buffered bytes and return the underlying writer.
    pub fn into_inner(mut self) -> HddmResult<W> {
        self.flush()?;
        Ok(self.records.into_inner())
    }
}

fn lock_output_file(file: &File) -> HddmResult<()> {
    fs4::FileExt::try_lock(file).map_err(|error| match error {
        fs4::TryLockError::WouldBlock => io::Error::new(
            io::ErrorKind::WouldBlock,
            "HDDM file is already open for writing",
        ),
        fs4::TryLockError::Error(error) => error,
    })?;
    Ok(())
}

/// The schema and wire order implemented by a root record type.
pub trait HddmSchema {
    fn model() -> &'static HddmModel;
    fn model_text() -> &'static str;
    fn hddm_class() -> &'static str;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_formats_header_without_reordering_data_attributes() -> HddmResult<()> {
        let template = "<?xml version='1.0'?><!-- comment --><HDDM version='1.0' class='x'>\
            <record z='int' comment=\"a writer's note\" a='double' minOccurs='0'></record></HDDM><!-- end -->";
        let file = tempfile::NamedTempFile::new()?;
        HddmFile::create(file.path(), template)?.finish()?;
        let header = std::fs::read_to_string(file.path())?;

        assert_eq!(
            header,
            "<HDDM class=\"x\" version=\"1.0\">\n  <record z=\"int\" comment=\"a writer's note\" minOccurs=\"0\" a=\"double\" />\n</HDDM>\n"
        );
        Ok(())
    }

    #[test]
    fn invalid_header_does_not_open_or_truncate_the_destination() -> HddmResult<()> {
        let directory = tempfile::tempdir()?;
        let missing = directory.path().join("missing.hddm");
        let existing = directory.path().join("existing.hddm");
        std::fs::write(&existing, "existing contents")?;
        for bad_model in [
            "<HDDM class='x'>",
            "<notHDDM class='x'></notHDDM>",
            "<HDDM class='x'></HDDM>trailing text",
            "<HDDM class='x'></HDDM><HDDM class='y'></HDDM>",
        ] {
            assert!(HddmFile::create(&missing, bad_model).is_err());
            assert!(HddmFile::create(&existing, bad_model).is_err());
            assert!(!missing.exists());
            assert_eq!(std::fs::read_to_string(&existing)?, "existing contents");
        }
        Ok(())
    }

    #[test]
    fn finish_reports_write_failure_without_panicking_on_drop() -> HddmResult<()> {
        let path = tempfile::NamedTempFile::new()?;
        let mut writer = HddmFile::create(path.path(), "<HDDM class='x'></HDDM>")?;
        writer.records = HddmRecordWriter::new(
            BufWriter::new(File::open(path.path())?),
            StreamStatus::default(),
        );
        writer.set_compression(Compression::Zlib)?;
        assert!(matches!(writer.finish(), Err(HddmError::IoError(_))));
        Ok(())
    }
}
