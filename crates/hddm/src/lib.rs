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
        HddmReadPlanned, HddmReader, HddmResult, HddmSchema, HddmString, HddmWrite, HddmWriter,
        Integrity, ModelPlan, build_model_plan, validate_models,
    };
}

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    fs::File,
    io::{BufReader, BufWriter, Write},
    path::Path,
};

pub use error::{HddmError, HddmResult};
#[cfg(feature = "derive")]
pub use hddm_derive::{HddmRead, HddmWrite};
pub use header::HddmModel;
pub use particles::Particle;
pub use plan::{ChildPlan, ElementPlan, ModelPlan, build_model_plan, validate_models};
pub use read::{ElementReader, HddmPrimitiveRead, HddmRead, HddmReadPlanned, HddmReader};
pub use stream::Integrity;
pub use string::HddmString;
pub use write::{HddmPrimitiveWrite, HddmWrite, HddmWriter};

use crate::{
    header::{format_stream_header, read_hddm_header_from_bytes, read_header_streaming},
    read::HddmRecordReader,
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
    pub fn append<P: AsRef<Path>>(path: P) -> HddmResult<HddmFileWriter> {
        HddmFileWriter::new(path, WriteMode::Append, Compression::None)
    }
}

pub struct HddmFileReader {
    pub header: HddmModel,
    records: HddmRecordReader<BufReader<File>>,
    plan_cache: HashMap<usize, ModelPlan>,
}
impl HddmFileReader {
    pub fn open<P: AsRef<Path>>(path: P) -> HddmResult<Self> {
        let file = File::open(path)?;
        let mut raw = BufReader::new(file);
        let (header, _) = read_header_streaming(&mut raw)?;
        Ok(Self {
            header,
            records: HddmRecordReader::new(raw),
            plan_cache: HashMap::new(),
        })
    }
}

impl HddmFileReader {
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
        let mut done = false;
        Ok(std::iter::from_fn(move || {
            if done {
                return None;
            }

            let record = match records.next_record_payload() {
                Ok(Some(payload)) => Self::decode_record::<T>(payload, plan),
                Ok(None) => {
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
        let Some(payload) = self.records.next_record_payload()? else {
            return Ok(None);
        };
        Self::decode_record(payload, plan).map(Some)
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
        payload: Vec<u8>,
        plan: Option<&ModelPlan>,
    ) -> HddmResult<T> {
        let mut element = ElementReader::from_payload(payload);
        let value = if let Some(plan) = plan {
            T::read_contents_planned(&mut element, &plan.root)?
        } else {
            T::read_contents(&mut element)?
        };
        element.ensure_empty()?;
        Ok(value)
    }
}

pub struct HddmFileWriter {
    records: HddmRecordWriter<BufWriter<File>>,
    schema: HddmModel,
    layout: ElementLayout,
    accepted_models: HashSet<usize>,
}
pub enum WriteMode {
    Create { model: String },
    Append,
}

impl HddmFileWriter {
    pub fn new<P: AsRef<Path>>(
        path: P,
        mode: WriteMode,
        compression: Compression,
    ) -> HddmResult<Self> {
        let (raw, schema, layout) = match mode {
            WriteMode::Create { model } => {
                let header = format_stream_header(&model)?;
                let (schema, _) = read_hddm_header_from_bytes(model.as_bytes())?;
                let layout = Self::record_layout(&schema)?;
                let mut raw = BufWriter::new(File::create(path)?);
                raw.write_all(header.as_bytes())?;
                (raw, schema, layout)
            }
            WriteMode::Append => {
                let file = File::options().read(true).append(true).open(path)?;
                let (schema, _) = read_header_streaming(&mut BufReader::new(&file))?;
                let layout = Self::record_layout(&schema)?;
                (BufWriter::new(file), schema, layout)
            }
        };
        let mut records = HddmRecordWriter::new(raw);
        records.switch_compression(compression)?;
        Ok(Self {
            records,
            schema,
            layout,
            accepted_models: HashSet::new(),
        })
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
            self.accepted_models.insert(key);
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

    /// Flush buffered bytes and report any output error.
    pub fn finish(&mut self) -> HddmResult<()> {
        self.records.flush()
    }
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
        writer.records = HddmRecordWriter::new(BufWriter::new(File::open(path.path())?));
        writer.set_compression(Compression::Zlib)?;
        assert!(matches!(writer.finish(), Err(HddmError::IoError(_))));
        assert!(matches!(
            writer.set_compression(Compression::None),
            Err(HddmError::IoError(error)) if error.kind() == std::io::ErrorKind::BrokenPipe
        ));
        drop(writer);
        Ok(())
    }
}
