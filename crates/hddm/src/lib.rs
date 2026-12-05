pub(crate) mod error;
pub mod header;
pub(crate) mod model_match;
pub(crate) mod particles;
pub(crate) mod plan;
pub(crate) mod read;
pub(crate) mod write;
pub(crate) mod xdr;

pub mod prelude {
    pub use crate::{
        ChildPlan, Compression, ElementPlan, ElementReader, HddmError, HddmFileReader,
        HddmFileWriter, HddmModel, HddmPrimitiveRead, HddmPrimitiveWrite, HddmRead,
        HddmReadPlanned, HddmReader, HddmResult, HddmSchema, HddmWrite, HddmWriter, ModelPlan,
        build_model_plan, validate_models,
    };
}

use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, BufWriter, Write},
    path::Path,
};

pub use error::{HddmError, HddmResult};
#[cfg(feature = "derive")]
pub use hddm_derive::{HddmRead, HddmWrite};
pub use header::HddmModel;
pub use model_match::validate_models;
pub use particles::Particle;
pub use plan::{ChildPlan, ElementPlan, ModelPlan, build_model_plan};
pub use read::{ElementReader, HddmPrimitiveRead, HddmRead, HddmReadPlanned, HddmReader};
pub use write::{HddmPrimitiveWrite, HddmWrite, HddmWriter};

use crate::{header::read_header_streaming, read::HddmRecordReader, write::HddmRecordWriter};

const K_NO_COMPRESSION: i32 = 0x00;
const K_Z_COMPRESSION: i32 = 0x10;
const K_BZ2_COMPRESSION: i32 = 0x20;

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
    plan_cache: HashMap<&'static str, ModelPlan>,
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
        let model = T::model();
        let plan = if &self.header == model {
            None
        } else {
            Some(build_model_plan(&self.header, model)?)
        };
        let mut done = false;
        Ok(std::iter::from_fn(move || {
            if done {
                return None;
            }

            let record = match self.records.next_record_payload() {
                Ok(Some(payload)) => Self::decode_record::<T>(payload, plan.as_ref()),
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
        let Some(payload) = self.records.next_record_payload()? else {
            return Ok(None);
        };
        let model = T::model();
        let plan = if &self.header == model {
            None
        } else {
            let key = T::hddm_class();
            if !self.plan_cache.contains_key(key) {
                let plan = build_model_plan(&self.header, model)?;
                self.plan_cache.insert(key, plan);
            }
            self.plan_cache.get(key)
        };
        Self::decode_record(payload, plan).map(Some)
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
        let file = match mode {
            WriteMode::Create { .. } => File::create(path)?,
            WriteMode::Append => File::options().append(true).open(path)?,
        };
        let mut raw = BufWriter::new(file);
        if let WriteMode::Create { model: header } = mode {
            raw.write_all(hddm_stream_header(&header).as_bytes())?;
        }
        let mut records = HddmRecordWriter::new(raw);
        records.switch_compression(compression)?;
        Ok(Self { records })
    }

    pub fn write_record<T: HddmWrite>(&mut self, record: &T) -> HddmResult<()> {
        self.records.write_record(record)
    }

    /// Changes compression for subsequent records. Re-selecting the current mode has no effect.
    pub fn with_compression(mut self, compression: Compression) -> HddmResult<Self> {
        self.set_compression(compression)?;
        Ok(self)
    }

    /// Changes compression for subsequent records. Re-selecting the current mode has no effect.
    pub fn set_compression(&mut self, compression: Compression) -> HddmResult<()> {
        self.records.switch_compression(compression)
    }

    pub fn flush(&mut self) -> HddmResult<()> {
        self.records.flush()
    }

    pub fn finish(&mut self) -> HddmResult<()> {
        self.records.flush()
    }
}

fn hddm_stream_header(model: &str) -> &str {
    let trimmed = model.trim_start();
    if let Some(rest) = trimmed.strip_prefix("<?xml")
        && let Some(end) = rest.find("?>")
    {
        return rest[end + 2..].trim_start();
    }
    model
}

impl Drop for HddmFileWriter {
    fn drop(&mut self) {
        self.flush().unwrap();
    }
}

pub trait HddmSchema {
    fn model() -> &'static HddmModel;
    fn model_text() -> &'static str;
    fn hddm_class() -> &'static str;
}

#[cfg(test)]
mod tests {
    use super::hddm_stream_header;

    #[test]
    fn stream_header_strips_xml_declaration() {
        let model = r#"<?xml version="1.0" encoding="UTF-8"?>
<HDDM class="s" version="1.0" xmlns="http://www.gluex.org/hddm">
</HDDM>
"#;

        assert!(hddm_stream_header(model).starts_with("<HDDM"));
    }

    #[test]
    fn stream_header_preserves_legacy_header() {
        let model = "<HDDM class=\"s\"></HDDM>\n";

        assert_eq!(hddm_stream_header(model), model);
    }
}
