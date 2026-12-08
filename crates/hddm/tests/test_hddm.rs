use std::{
    fs,
    io::{BufReader, BufWriter, Cursor, ErrorKind, Read, Write},
};

use hddm::{
    Compression, ElementReader, HddmError, HddmFile, HddmPrimitiveRead, HddmPrimitiveWrite,
    HddmRead, HddmResult, HddmSchema, HddmStreamReader, HddmStreamWriter, HddmString, HddmWrite,
    HddmWriter, Integrity, Particle,
};

const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<HDDM class="x">
  <student name="string">
    <enrolled semester="int" year="int" maxOccurs="unbounded">
      <course credits="int" title="string" maxOccurs="unbounded">
        <result minOccurs="0" Pass="boolean" grade="string" />
      </course>
    </enrolled>
  </student>
</HDDM>
"#;

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
pub struct ResultElement {
    pub pass: bool,
    pub grade: String,
}

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
pub struct Course {
    pub credits: i32,
    pub title: String,
    pub result: Option<ResultElement>,
}

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
pub struct Enrolled {
    pub semester: i32,
    pub year: i32,
    pub courses: Vec<Course>,
}

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
pub struct Student {
    pub name: String,
    pub enrolled: Vec<Enrolled>,
}

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
pub struct Hddm {
    pub student: Option<Student>,
}

impl HddmSchema for Hddm {
    fn model_text() -> &'static str {
        MODEL
    }
    fn hddm_class() -> &'static str {
        "x"
    }
    fn model() -> &'static ::hddm::HddmModel {
        static MODEL_PARSED: std::sync::OnceLock<::hddm::HddmModel> = std::sync::OnceLock::new();
        MODEL_PARSED.get_or_init(|| {
            ::hddm::header::read_hddm_header_from_bytes(MODEL.as_bytes())
                .expect("generated HDDM model should parse")
                .0
        })
    }
}

macro_rules! use_test_model {
    ($record:ty) => {
        impl HddmSchema for $record {
            fn model_text() -> &'static str {
                Hddm::model_text()
            }

            fn hddm_class() -> &'static str {
                Hddm::hddm_class()
            }

            fn model() -> &'static hddm::HddmModel {
                Hddm::model()
            }
        }
    };
}

pub fn generate_events() -> Vec<Hddm> {
    vec![
        Hddm {
            student: Some(Student {
                name: "Dene".to_string(),
                enrolled: vec![Enrolled {
                    semester: 1,
                    year: 2026,
                    courses: vec![Course {
                        credits: 3,
                        title: "HDDM 101".to_string(),
                        result: Some(ResultElement {
                            pass: true,
                            grade: "A".to_string(),
                        }),
                    }],
                }],
            }),
        },
        Hddm {
            student: Some(Student {
                name: "Aditi".to_string(),
                enrolled: vec![Enrolled {
                    semester: 1,
                    year: 2026,
                    courses: vec![
                        Course {
                            credits: 3,
                            title: "Science 101".to_string(),
                            result: Some(ResultElement {
                                pass: true,
                                grade: "A+".to_string(),
                            }),
                        },
                        Course {
                            credits: 10,
                            title: "Engineering 500".to_string(),
                            result: None,
                        },
                    ],
                }],
            }),
        },
    ]
}

#[test]
fn test_roundtrip() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let path = path.path();
    let mut file = HddmFile::create(path, MODEL)?;

    let events = generate_events();
    file.write_record(&events[0])?;
    file.write_record(&events[1])?;
    file.finish()?;

    let mut file = HddmFile::open(path)?;
    assert_eq!(file.read_record::<Hddm>()?.as_ref(), Some(&events[0]));
    let mut remaining = file.records::<Hddm>()?;
    assert_eq!(remaining.next().transpose()?.as_ref(), Some(&events[1]));
    assert!(remaining.next().is_none());
    assert!(remaining.next().is_none());
    Ok(())
}

#[test]
fn stream_roundtrip_with_a_short_reader_and_a_buffered_writer() -> HddmResult<()> {
    struct OneByteReader<R>(R);

    impl<R: Read> Read for OneByteReader<R> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let width = out.len().min(1);
            self.0.read(&mut out[..width])
        }
    }

    let events = generate_events();
    let mut output = HddmStreamWriter::from_writer(BufWriter::with_capacity(5, Vec::new()), MODEL)?;
    output.set_integrity(Integrity::Crc32)?;
    output.write_record(&events[0])?;
    output.set_compression(Compression::Bzip2)?;
    output.write_record(&events[1])?;
    let buffer = output.into_inner()?;
    assert!(buffer.buffer().is_empty());
    let bytes = buffer.into_inner().map_err(|error| error.into_error())?;

    let mut input = HddmStreamReader::from_reader(OneByteReader(bytes.as_slice()))?;
    assert_eq!(input.header().class_name.as_deref(), Some("x"));
    assert_eq!(
        input.records::<Hddm>()?.collect::<HddmResult<Vec<_>>>()?,
        events
    );
    Ok(())
}

#[test]
fn stream_skip_counts_records_across_mode_changes() -> HddmResult<()> {
    let events = generate_events();
    let mut output = HddmStreamWriter::from_writer(Vec::new(), MODEL)?;
    output.write_record(&events[0])?;
    output.set_compression(Compression::Zlib)?;
    output.set_integrity(Integrity::Crc32)?;
    output.write_record(&events[1])?;
    output.set_compression(Compression::Bzip2)?;
    output.write_record(&events[0])?;
    output.write_record(&events[1])?;
    let bytes = output.into_inner()?;

    let raw = BufReader::with_capacity(3, Cursor::new(bytes.as_slice()));
    let mut input = HddmStreamReader::from_bufread(raw)?;
    assert_eq!(input.skip_records(0)?, 0);
    assert!(input.skip_record()?);
    assert_eq!(input.skip_records(2)?, 2);
    assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(&events[1]));
    assert!(!input.skip_record()?);

    let mut input = HddmStreamReader::from_bufread(bytes.as_slice())?;
    assert_eq!(input.skip_records(10)?, 4);
    Ok(())
}

#[test]
fn compressed_writer_flushes_batches_and_finishes_on_drop() -> HddmResult<()> {
    let events = generate_events();
    for codec in [Compression::Zlib, Compression::Bzip2] {
        let path = tempfile::NamedTempFile::new()?;
        let mut output = HddmFile::create(path.path(), MODEL)?.with_compression(codec)?;
        output.write_record(&events[0])?;
        output.write_record(&events[1])?;
        output.flush()?;
        output.flush()?;

        let mut input = HddmFile::open(path.path())?;
        assert!(input.skip_record()?);
        let first = input.record_position()?.unwrap();
        assert!(input.skip_record()?);
        let second = input.record_position()?.unwrap();
        assert_eq!(first.block_start, second.block_start);
        assert!(first.block_offset < second.block_offset);
        assert!(!input.skip_record()?);

        output.write_record(&events[0])?;
        drop(output);
        let mut input = HddmFile::open(path.path())?;
        input.seek_to_record(second)?;
        assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(&events[1]));
        assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(&events[0]));
        assert!(!input.skip_record()?);
    }
    Ok(())
}

#[test]
fn record_positions_survive_eof_and_seeks_across_stream_modes() -> HddmResult<()> {
    let events = generate_events();
    let mut output = HddmStreamWriter::from_writer(Vec::new(), MODEL)?;
    output.write_record(&events[0])?;
    output.set_compression(Compression::Zlib)?;
    output.set_integrity(Integrity::Crc32)?;
    output.write_record(&events[1])?;
    output.set_compression(Compression::Bzip2)?;
    output.write_record(&events[0])?;
    let bytes = output.into_inner()?;

    let mut input = HddmStreamReader::from_reader(Cursor::new(bytes))?;
    assert_eq!(input.record_position()?, None);
    assert!(input.skip_record()?);
    let plain = input.record_position()?.unwrap();
    assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(&events[1]));
    let zlib = input.record_position()?.unwrap();
    assert_eq!(
        input.records::<Hddm>()?.next().transpose()?.as_ref(),
        Some(&events[0])
    );
    let bzip2 = input.record_position()?.unwrap();
    assert_eq!(
        [plain.block_status, zlib.block_status, bzip2.block_status],
        [0, 0x111, 0x121]
    );
    assert!(plain.block_start < zlib.block_start);
    assert!(zlib.block_start < bzip2.block_start);
    assert!(!input.skip_record()?);
    assert_eq!(input.record_position()?, Some(bzip2));

    let invalid = |position: hddm::RecordPosition| hddm::RecordPosition {
        block_offset: u32::MAX,
        ..position
    };
    // Test an invalid offset in the current block and after loading a different block.
    assert!(input.seek_to_record(invalid(bzip2)).is_err());
    assert!(input.seek_to_record(invalid(zlib)).is_err());
    assert_eq!(input.record_position()?, Some(bzip2));
    assert!(!input.skip_record()?);

    for (position, event) in [(zlib, &events[1]), (plain, &events[0]), (bzip2, &events[0])] {
        input.seek_to_record(position)?;
        assert_eq!(input.record_position()?, None);
        assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(event));
        assert_eq!(input.record_position()?, Some(position));
    }
    Ok(())
}

#[test]
fn positions_are_absolute_and_failed_seeks_preserve_the_next_record() -> HddmResult<()> {
    let preamble = b"bytes before HDDM";
    let event = Hddm { student: None };
    let mut output = HddmStreamWriter::from_writer(preamble.to_vec(), MODEL)?;
    output.write_record(&event)?;
    output.write_record(&event)?;
    let bytes = output.into_inner()?;
    let mut cursor = Cursor::new(bytes.as_slice());
    cursor.set_position(preamble.len() as u64);
    let mut input = HddmStreamReader::from_bufread(BufReader::with_capacity(11, cursor))?;

    assert!(input.skip_record()?);
    let first = input.record_position()?.unwrap();
    assert_eq!(first.block_start, bytes.len() as u64 - 16);
    for invalid in [
        hddm::RecordPosition {
            block_start: first.block_start - 1,
            ..first
        },
        hddm::RecordPosition {
            block_start: bytes.len() as u64 + 1,
            ..first
        },
        hddm::RecordPosition {
            block_offset: 1,
            ..first
        },
        hddm::RecordPosition {
            block_status: 0x200,
            ..first
        },
    ] {
        assert!(input.seek_to_record(invalid).is_err());
        assert_eq!(input.record_position()?, Some(first));
    }
    assert!(input.skip_record()?);
    assert_eq!(
        input.record_position()?.unwrap().block_start,
        first.block_start + 8
    );
    input.seek_to_record(first)?;
    assert_eq!(input.read_record::<Hddm>()?, Some(event));
    Ok(())
}

#[test]
fn skips_framed_payload_without_decoding_its_fields() -> HddmResult<()> {
    let event = Hddm { student: None };
    let mut output = HddmStreamWriter::from_writer(Vec::new(), MODEL)?;
    output.write_record(&event)?;
    let mut bytes = output.into_inner()?;
    let first_record = bytes.len() - 8;
    let invalid = [4_i32, 32].into_iter().flat_map(i32::to_be_bytes);
    bytes.splice(first_record..first_record, invalid);

    let mut input = HddmStreamReader::from_bufread(bytes.as_slice())?;
    assert!(input.skip_record()?);
    assert_eq!(input.read_record::<Hddm>()?, Some(event));
    assert_eq!(input.skip_records(5)?, 0);
    Ok(())
}

#[test]
fn stream_skip_reports_corrupt_crc_and_truncated_data() -> HddmResult<()> {
    let mut output =
        HddmStreamWriter::from_writer(Vec::new(), MODEL)?.with_integrity(Integrity::Crc32)?;
    output.write_record(&generate_events()[0])?;
    let mut bytes = output.into_inner()?;
    let mut input = HddmStreamReader::from_bufread(&bytes[..bytes.len() - 1])?;
    assert!(matches!(
        input.skip_record(),
        Err(HddmError::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof
    ));

    *bytes.last_mut().unwrap() ^= 1;
    let mut input = HddmStreamReader::from_bufread(bytes.as_slice())?;
    assert!(matches!(
        input.skip_record(),
        Err(HddmError::FormatError(message)) if message.contains("CRC32 mismatch")
    ));
    Ok(())
}

#[test]
fn stream_writer_validates_before_output_and_reports_flush_errors() -> HddmResult<()> {
    struct FlushFails;

    impl Write for FlushFails {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("failed to flush"))
        }
    }

    let mut destination = Vec::new();
    assert!(HddmStreamWriter::from_writer(&mut destination, "<HDDM>").is_err());
    assert!(destination.is_empty());

    let mut output = HddmStreamWriter::from_writer(BufWriter::new(FlushFails), MODEL)?;
    output.write_record(&Hddm { student: None })?;
    assert!(matches!(output.finish(), Err(HddmError::IoError(_))));
    Ok(())
}

#[test]
fn writer_rejects_a_record_from_another_layout_in_the_same_class() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let mut output = HddmFile::create(path.path(), MODEL)?;
    let record = Hddm { student: None };
    output.write_record(&record)?;
    assert!(matches!(
        output.write_record(&HddmExtra { student: None }),
        Err(HddmError::FormatError(_))
    ));
    output.write_record(&record)?;
    output.finish()?;

    let mut input = HddmFile::open(path.path())?;
    let decoded: HddmResult<Vec<_>> = input.records::<Hddm>()?.collect();
    assert_eq!(decoded?, [Hddm { student: None }, record]);
    Ok(())
}

#[test]
fn writer_checks_attribute_order_against_the_header() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let model = MODEL.replace(
        "semester=\"int\" year=\"int\"",
        "year=\"int\" semester=\"int\"",
    );
    let mut output = HddmFile::create(path.path(), model)?;
    assert!(matches!(
        output.write_record(&generate_events()[0]),
        Err(HddmError::FormatError(_))
    ));
    output.finish()?;
    assert!(
        HddmFile::open(path.path())?
            .read_record::<Hddm>()?
            .is_none()
    );
    Ok(())
}

#[test]
fn append_writer_checks_the_existing_header_before_writing_records() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let record = Hddm { student: None };
    let mut output = HddmFile::create(path.path(), MODEL)?;
    output.write_record(&record)?;
    output.finish()?;
    let before = fs::read(path.path())?;

    let mut output = HddmFile::append(path.path())?;
    assert!(matches!(
        output.write_record(&HddmExtra { student: None }),
        Err(HddmError::FormatError(_))
    ));
    output.finish()?;
    assert_eq!(fs::read(path.path())?, before);
    let mut output = HddmFile::append(path.path())?;
    output.write_record(&record)?;
    output.finish()?;

    let mut input = HddmFile::open(path.path())?;
    let records: HddmResult<Vec<_>> = input.records::<Hddm>()?.collect();
    assert_eq!(records?, [Hddm { student: None }, record]);
    Ok(())
}

#[test]
fn append_inherits_the_mode_at_the_end_of_the_file() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let events = generate_events();
    let mut output = HddmFile::create(path.path(), MODEL)?.with_compression(Compression::Zlib)?;
    output.write_record(&events[0])?;
    output.set_compression(Compression::Bzip2)?;
    output.set_integrity(Integrity::Crc32)?;
    output.finish()?;
    let before = fs::read(path.path())?;

    let mut output = HddmFile::append(path.path())?;
    output.write_record(&events[1])?;
    output.finish()?;
    assert!(fs::read(path.path())?.starts_with(&before));

    let mut input = HddmFile::open(path.path())?;
    assert_eq!(
        input.records::<Hddm>()?.collect::<HddmResult<Vec<_>>>()?,
        events
    );
    Ok(())
}

#[test]
fn rejected_append_keeps_invalid_files_byte_for_byte() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let record = Hddm { student: None };
    let mut output = HddmFile::create(path.path(), MODEL)?.with_integrity(Integrity::Crc32)?;
    output.write_record(&record)?;
    output.finish()?;
    let mut invalid_crc = fs::read(path.path())?;
    let truncated_crc = invalid_crc[..invalid_crc.len() - 1].to_vec();
    *invalid_crc.last_mut().unwrap() ^= 1;

    let mut output = HddmFile::create(path.path(), MODEL)?.with_compression(Compression::Zlib)?;
    output.write_record(&record)?;
    output.finish()?;
    let mut truncated_block = fs::read(path.path())?;
    truncated_block.pop();

    let mut output = HddmFile::create(path.path(), MODEL)?.with_compression(Compression::Zlib)?;
    output.write_record(&record)?;
    output.set_compression(Compression::None)?;
    output.write_record(&record)?;
    output.finish()?;
    let returned_to_plain = fs::read(path.path())?;

    for invalid in [
        b"<HDDM class=\"x\">\n".to_vec(),
        b"<HDDM class=\"x\"></HDDM>".to_vec(),
        b"<HDDM class=\"x\"></HDDM>\n".to_vec(),
        b"<HDDM class=\"x\">\r\n</HDDM>\r\n".to_vec(),
        b"<HDDM>\n</HDDM>\n".to_vec(),
        [MODEL.as_bytes(), &[0, 0]].concat(),
        [MODEL.as_bytes(), &0i32.to_be_bytes()].concat(),
        [MODEL.as_bytes(), &4i32.to_be_bytes()].concat(),
        [MODEL.as_bytes(), &(i32::MAX - 3).to_be_bytes()].concat(),
        [MODEL.as_bytes(), &4i32.to_be_bytes(), &4i32.to_be_bytes()].concat(),
        [
            MODEL.as_bytes(),
            &1i32.to_be_bytes(),
            &8i32.to_be_bytes(),
            &0i32.to_be_bytes(),
            &0x30i32.to_be_bytes(),
        ]
        .concat(),
        invalid_crc,
        truncated_crc,
        truncated_block,
        returned_to_plain,
    ] {
        fs::write(path.path(), &invalid)?;
        assert!(HddmFile::append(path.path()).is_err());
        assert_eq!(fs::read(path.path())?, invalid);
    }
    Ok(())
}

#[test]
fn append_can_require_an_exact_schema_and_compression_mode() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let mut output = HddmFile::create(path.path(), MODEL)?.with_compression(Compression::Zlib)?;
    output.set_integrity(Integrity::Crc32)?;
    output.finish()?;
    let before = fs::read(path.path())?;

    assert!(matches!(
        HddmFile::append_for::<HddmExtra>(path.path()),
        Err(HddmError::FormatError(_))
    ));
    assert!(matches!(
        hddm::HddmFileWriter::new(path.path(), hddm::WriteMode::Append, Compression::Bzip2),
        Err(HddmError::FormatError(_))
    ));
    assert_eq!(fs::read(path.path())?, before);

    let mut output =
        hddm::HddmFileWriter::new(path.path(), hddm::WriteMode::Append, Compression::Zlib)?;
    assert!(matches!(
        output.set_compression(Compression::None),
        Err(HddmError::FormatError(_))
    ));
    output.write_record(&Hddm { student: None })?;
    output.finish()?;
    let mut input = HddmFile::open(path.path())?;
    assert_eq!(input.read_record::<Hddm>()?, Some(Hddm { student: None }));
    assert!(input.read_record::<Hddm>()?.is_none());
    Ok(())
}

#[test]
fn append_and_create_cannot_change_a_file_with_an_active_writer() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    HddmFile::create(path.path(), MODEL)?.finish()?;
    let before = fs::read(path.path())?;

    let output = HddmFile::append_for::<Hddm>(path.path())?;
    for result in [
        HddmFile::append(path.path()),
        HddmFile::create(path.path(), MODEL),
    ] {
        assert!(
            matches!(result, Err(HddmError::IoError(error)) if error.kind() == ErrorKind::WouldBlock)
        );
    }
    output.finish()?;
    assert_eq!(fs::read(path.path())?, before);
    HddmFile::append_for::<Hddm>(path.path())?.finish()?;
    Ok(())
}

#[test]
fn cpp_string_mode_preserves_embedded_nuls_in_nested_fields() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let mut output = HddmFile::create(path.path(), MODEL)?;
    let mut record = generate_events().remove(0);
    record.student.as_mut().unwrap().enrolled[0].courses[0].title = "a\0b".into();
    assert!(matches!(
        output.write_record(&record),
        Err(HddmError::IoError(error)) if error.kind() == ErrorKind::InvalidInput
    ));

    let mut output = output.with_cpp_strings();
    output.write_record(&record)?;
    output.finish()?;

    let mut input = HddmFile::open(path.path())?;
    assert_eq!(input.read_record::<Hddm>()?, Some(record));
    assert!(input.read_record::<Hddm>()?.is_none());
    Ok(())
}

#[test]
fn selecting_no_compression_leaves_the_stream_unchanged() -> HddmResult<()> {
    let plain = tempfile::NamedTempFile::new()?;
    let configured = tempfile::NamedTempFile::new()?;
    let mut plain_output = HddmFile::create(plain.path(), MODEL)?;
    let mut configured_output =
        HddmFile::create(configured.path(), MODEL)?.with_compression(Compression::None)?;
    for event in generate_events() {
        plain_output.write_record(&event)?;
        configured_output.set_compression(Compression::None)?;
        configured_output.write_record(&event)?;
    }
    plain_output.finish()?;
    configured_output.finish()?;

    let plain_bytes = fs::read(plain.path())?;
    let configured_bytes = fs::read(configured.path())?;
    assert_eq!(configured_bytes.len(), plain_bytes.len());
    assert_eq!(configured_bytes, plain_bytes);
    Ok(())
}

#[test]
fn test_roundtrip_zlib() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let path = path.path();
    let mut file = HddmFile::create(path, MODEL)?.with_compression(Compression::Zlib)?;

    let events = generate_events();
    file.write_record(&events[0])?;
    file.write_record(&events[1])?;
    file.finish()?;

    let mut file = HddmFile::open(path)?;
    assert_eq!(file.read_record::<Hddm>()?.as_ref(), Some(&events[0]));
    assert_eq!(file.read_record::<Hddm>()?.as_ref(), Some(&events[1]));
    assert!(file.read_record::<Hddm>()?.is_none());
    Ok(())
}

#[test]
fn test_roundtrip_bzip2() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let path = path.path();
    let mut file = HddmFile::create(path, MODEL)?.with_compression(Compression::Bzip2)?;

    let events = generate_events();
    file.write_record(&events[0])?;
    file.write_record(&events[1])?;
    file.finish()?;

    let mut file = HddmFile::open(path)?;
    assert_eq!(file.read_record::<Hddm>()?.as_ref(), Some(&events[0]));
    assert_eq!(file.read_record::<Hddm>()?.as_ref(), Some(&events[1]));
    assert!(file.read_record::<Hddm>()?.is_none());
    Ok(())
}

#[test]
fn rejects_corrupt_and_truncated_crc32_trailers() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let mut output = HddmFile::create(path.path(), MODEL)?.with_integrity(Integrity::Crc32)?;
    let record = generate_events().remove(0);
    output.write_record(&record)?;
    output.finish()?;
    let original = fs::read(path.path())?;

    let mut input = HddmFile::open(path.path())?;
    assert_eq!(input.read_record::<Hddm>()?, Some(record));
    assert!(input.read_record::<Hddm>()?.is_none());

    let mut corrupted = original.clone();
    *corrupted.last_mut().unwrap() ^= 1;
    fs::write(path.path(), corrupted)?;
    let mut input = HddmFile::open(path.path())?;
    let mut records = input.records::<Hddm>()?;
    assert!(matches!(
        records.next(),
        Some(Err(HddmError::FormatError(message))) if message.contains("CRC32 mismatch")
    ));
    assert!(records.next().is_none());

    fs::write(path.path(), &original[..original.len() - 1])?;
    let mut input = HddmFile::open(path.path())?;
    assert!(matches!(
        input.read_record::<Hddm>(),
        Err(HddmError::IoError(err)) if err.kind() == ErrorKind::UnexpectedEof
    ));
    Ok(())
}

#[test]
fn test_compression_switching() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let path = path.path();
    let mut out = HddmFile::create(path, MODEL)?.with_compression(Compression::None)?;
    let events = generate_events();

    out.write_record(&events[0])?;

    out.set_compression(Compression::Zlib)?;
    out.write_record(&events[1])?;

    out.set_compression(Compression::None)?;
    out.write_record(&events[0])?;

    out.set_compression(Compression::Bzip2)?;
    out.write_record(&events[1])?;

    out.finish()?;

    let mut input = HddmFile::open(path)?;

    assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(&events[0]));
    assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(&events[1]));
    assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(&events[0]));
    assert_eq!(input.read_record::<Hddm>()?.as_ref(), Some(&events[1]));
    assert_eq!(input.read_record::<Hddm>()?, None);
    Ok(())
}

#[test]
fn rejects_an_uncompressed_status_token_inside_a_compressed_stream() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let mut output = HddmFile::create(path.path(), MODEL)?.with_compression(Compression::Zlib)?;
    let record = generate_events().remove(0);
    output.write_record(&record)?;
    output.finish()?;

    let mut stream = fs::read(path.path())?;
    stream.extend([1_i32, 8, 0, 0].into_iter().flat_map(i32::to_be_bytes));
    fs::write(path.path(), stream)?;
    let mut input = HddmFile::open(path.path())?;
    assert_eq!(input.read_record::<Hddm>()?, Some(record));
    assert!(matches!(
        input.read_record::<Hddm>(),
        Err(HddmError::FormatError(_))
    ));
    Ok(())
}

const MODEL_WITH_EXTRA: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<HDDM class="x">
  <student name="string">
    <advisor name="string" />
    <enrolled semester="int" year="int" maxOccurs="unbounded">
      <course credits="int" title="string" maxOccurs="unbounded">
        <result minOccurs="0" Pass="boolean" grade="string" />
      </course>
    </enrolled>
  </student>
</HDDM>
"#;

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct HddmExtra {
    student: Option<StudentExtra>,
}

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct StudentExtra {
    name: String,
    advisor: Option<Advisor>,
    enrolled: Vec<Enrolled>,
}

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct Advisor {
    name: String,
}

impl HddmSchema for HddmExtra {
    fn hddm_class() -> &'static str {
        "x"
    }
    fn model_text() -> &'static str {
        MODEL_WITH_EXTRA
    }
    fn model() -> &'static hddm::header::HddmModel {
        static MODEL_PARSED: std::sync::OnceLock<hddm::header::HddmModel> =
            std::sync::OnceLock::new();
        MODEL_PARSED.get_or_init(|| {
            hddm::header::read_hddm_header_from_bytes(MODEL_WITH_EXTRA.as_bytes())
                .unwrap()
                .0
        })
    }
}

#[test]
fn skips_unknown_child_from_file_schema() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let path = path.path();

    let extra = HddmExtra {
        student: Some(StudentExtra {
            name: "Dene".into(),
            advisor: Some(Advisor {
                name: "Dr. X".into(),
            }),
            enrolled: vec![Enrolled {
                semester: 1,
                year: 2026,
                courses: vec![Course {
                    credits: 3,
                    title: "HDDM 101".into(),
                    result: Some(ResultElement {
                        pass: true,
                        grade: "A".into(),
                    }),
                }],
            }],
        }),
    };

    let expected = Hddm {
        student: Some(Student {
            name: "Dene".into(),
            enrolled: vec![Enrolled {
                semester: 1,
                year: 2026,
                courses: vec![Course {
                    credits: 3,
                    title: "HDDM 101".into(),
                    result: Some(ResultElement {
                        pass: true,
                        grade: "A".into(),
                    }),
                }],
            }],
        }),
    };

    let mut out = HddmFile::create(path, MODEL_WITH_EXTRA)?;
    out.write_record(&extra)?;
    out.finish()?;

    let mut input = HddmFile::open(path)?;

    let mut records = input.records::<Hddm>()?;
    assert_eq!(records.next().transpose()?, Some(expected));
    assert!(records.next().is_none());

    Ok(())
}

const MODEL_MISSING_OPTIONAL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<HDDM class="x">
  <student name="string">
    <enrolled semester="int" year="int" maxOccurs="unbounded">
      <course credits="int" title="string" maxOccurs="unbounded">
      </course>
    </enrolled>
  </student>
</HDDM>
"#;

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct HddmMissingOptional {
    student: Option<StudentMissingOptional>,
}
#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct StudentMissingOptional {
    name: String,
    enrolled: Vec<EnrolledMissingOptional>,
}
#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct EnrolledMissingOptional {
    semester: i32,
    year: i32,
    courses: Vec<CourseMissingOptional>,
}
#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct CourseMissingOptional {
    credits: i32,
    title: String,
}
impl HddmSchema for HddmMissingOptional {
    fn hddm_class() -> &'static str {
        "x"
    }
    fn model_text() -> &'static str {
        MODEL_MISSING_OPTIONAL
    }
    fn model() -> &'static hddm::header::HddmModel {
        static MODEL_PARSED: std::sync::OnceLock<hddm::header::HddmModel> =
            std::sync::OnceLock::new();
        MODEL_PARSED.get_or_init(|| {
            hddm::header::read_hddm_header_from_bytes(MODEL_MISSING_OPTIONAL.as_bytes())
                .unwrap()
                .0
        })
    }
}

#[test]
fn defaults_missing_optional_child() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let path = path.path();
    let written = HddmMissingOptional {
        student: Some(StudentMissingOptional {
            name: "Dene".into(),
            enrolled: vec![EnrolledMissingOptional {
                semester: 1,
                year: 2026,
                courses: vec![CourseMissingOptional {
                    credits: 3,
                    title: "HDDM 101".into(),
                }],
            }],
        }),
    };
    let expected = Hddm {
        student: Some(Student {
            name: "Dene".into(),
            enrolled: vec![Enrolled {
                semester: 1,
                year: 2026,
                courses: vec![Course {
                    credits: 3,
                    title: "HDDM 101".into(),
                    result: None,
                }],
            }],
        }),
    };
    let mut out = HddmFile::create(path, MODEL_MISSING_OPTIONAL)?;
    out.write_record(&written)?;
    out.finish()?;
    let mut input = HddmFile::open(path)?;
    let mut records = input.records::<Hddm>()?;
    assert_eq!(records.next().transpose()?, Some(expected));
    Ok(())
}

const MODEL_ATTR_MISMATCH: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<HDDM class="x">
  <student full_name="string">
    <enrolled semester="int" year="int" maxOccurs="unbounded">
      <course credits="int" title="string" maxOccurs="unbounded">
        <result Pass="boolean" grade="string" />
      </course>
    </enrolled>
  </student>
</HDDM>
"#;

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct HddmAttrMismatch {
    student: Option<StudentAttrMismatch>,
}

#[derive(Debug, PartialEq, HddmRead, HddmWrite)]
struct StudentAttrMismatch {
    full_name: String,
    enrolled: Vec<Enrolled>,
}

impl HddmSchema for HddmAttrMismatch {
    fn hddm_class() -> &'static str {
        "x"
    }

    fn model_text() -> &'static str {
        MODEL_ATTR_MISMATCH
    }

    fn model() -> &'static hddm::header::HddmModel {
        static MODEL_PARSED: std::sync::OnceLock<hddm::header::HddmModel> =
            std::sync::OnceLock::new();

        MODEL_PARSED.get_or_init(|| {
            hddm::header::read_hddm_header_from_bytes(MODEL_ATTR_MISMATCH.as_bytes())
                .unwrap()
                .0
        })
    }
}

#[test]
fn skips_a_child_with_an_incompatible_attribute_layout() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let path = path.path();

    let written = HddmAttrMismatch {
        student: Some(StudentAttrMismatch {
            full_name: "Dene".into(),
            enrolled: Vec::new(),
        }),
    };

    let mut out = HddmFile::create(path, MODEL_ATTR_MISMATCH)?;
    out.write_record(&written)?;
    out.finish()?;

    let mut input = HddmFile::open(path)?;
    assert_eq!(input.read_record::<Hddm>()?, Some(Hddm { student: None }));
    let mut input = HddmFile::open(path)?;
    let records: HddmResult<Vec<_>> = input.records::<Hddm>()?.collect();
    assert_eq!(records?, [Hddm { student: None }]);

    Ok(())
}

#[test]
fn uses_the_target_schema_for_each_single_record_read() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let mut output = HddmFile::create(path.path(), MODEL)?;
    let events = generate_events();
    for event in &events {
        output.write_record(event)?;
    }
    output.finish()?;

    let mut input = HddmFile::open(path.path())?;
    let first = input.read_record::<HddmExtra>()?.unwrap().student.unwrap();
    assert_eq!(first.name, "Dene");
    assert_eq!(first.advisor, None);
    assert_eq!(first.enrolled.len(), 1);
    let second = input
        .read_record::<HddmMissingOptional>()?
        .unwrap()
        .student
        .unwrap();
    assert_eq!(second.name, "Aditi");
    assert_eq!(second.enrolled[0].courses.len(), 2);
    assert!(input.read_record::<Hddm>()?.is_none());

    Ok(())
}

#[test]
fn checks_the_schema_before_reading_even_an_empty_stream() -> HddmResult<()> {
    let path = tempfile::NamedTempFile::new()?;
    let model = MODEL.replace("class=\"x\"", "class=\"y\"");
    HddmFile::create(path.path(), model)?.finish()?;

    let mut input = HddmFile::open(path.path())?;
    assert!(matches!(
        input.read_record::<Hddm>(),
        Err(HddmError::FormatError(_))
    ));
    assert!(matches!(
        input.records::<Hddm>(),
        Err(HddmError::FormatError(_))
    ));
    Ok(())
}

#[test]
fn nested_read_cannot_consume_a_sibling() -> HddmResult<()> {
    struct WideValue;

    impl HddmRead for WideValue {
        fn read_contents(reader: &mut ElementReader) -> HddmResult<Self> {
            reader.read_i64()?;
            Ok(Self)
        }
    }

    let bytes = [4_i32, 12, 34]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let mut reader = ElementReader::from_payload(bytes);
    assert!(matches!(
        reader.read_required_link::<WideValue>(),
        Err(HddmError::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof
    ));
    assert_eq!(reader.read_i32()?, 34);
    reader.ensure_empty()
}

#[test]
fn failed_write_does_not_emit_a_record_or_poison_reused_buffers() -> HddmResult<()> {
    struct Incomplete;
    use_test_model!(Incomplete);

    impl HddmWrite for Incomplete {
        fn write_contents<W: std::io::Write>(&self, writer: &mut HddmWriter<W>) -> HddmResult<()> {
            writer.write_i32(123)?;
            writer.write_element(|element| {
                element.write_i32(456)?;
                Err(HddmError::FormatError("incomplete record".to_string()))
            })
        }
    }

    let path = tempfile::NamedTempFile::new()?;
    let mut output = HddmFile::create(path.path(), MODEL)?;
    let events = generate_events();
    output.write_record(&events[0])?;
    assert!(matches!(
        output.write_record(&Incomplete),
        Err(HddmError::FormatError(_))
    ));
    output.write_record(&events[1])?;
    output.finish()?;

    let mut input = HddmFile::open(path.path())?;
    let decoded: HddmResult<Vec<_>> = input.records::<Hddm>()?.collect();
    assert_eq!(decoded?, events);
    Ok(())
}

#[test]
fn preserves_raw_particle_codes() {
    for code in [i32::MIN, -1, 0, 8, 199, i32::MAX] {
        assert_eq!(i32::from(Particle::from(code)), code);
    }
    assert_eq!(Particle::from(0), Particle::UnknownParticle);
    assert_eq!(Particle::from(8), Particle::PiPlus);
}

#[test]
fn rejects_embedded_nul_before_writing_a_string() -> HddmResult<()> {
    let mut writer = HddmWriter::new(Vec::new());
    assert!(matches!(
        writer.write_string("a\0b"),
        Err(HddmError::IoError(error)) if error.kind() == ErrorKind::InvalidInput
    ));
    assert!(matches!(
        HddmString::from("a\0b").write_primitive(&mut writer),
        Err(HddmError::IoError(error)) if error.kind() == ErrorKind::InvalidInput
    ));
    writer.write_string("abc")?;
    assert_eq!(writer.into_inner(), b"\0\0\0\x03abc\0");
    Ok(())
}

#[test]
fn reads_length_delimited_strings_with_embedded_nuls() -> HddmResult<()> {
    let mut reader = ElementReader::from_payload(b"\0\0\0\x03a\0b\0".to_vec());
    assert_eq!(HddmString::read_primitive(&mut reader)?.as_bytes(), b"a\0b");
    reader.ensure_empty()
}

#[test]
fn rejects_strings_that_exceed_their_element() {
    for invalid in [&b"\xff\xff\xff\xff"[..], &b"\0\0\0\x01a"[..]] {
        let mut reader = ElementReader::from_payload(invalid.to_vec());
        assert!(matches!(
            HddmString::read_primitive(&mut reader),
            Err(HddmError::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof
        ));
    }
}

#[test]
fn rejects_an_oversized_list_before_encoding_items() {
    #[derive(Clone, Copy)]
    struct Item;

    impl HddmWrite for Item {
        fn write_contents<W: Write>(&self, _: &mut HddmWriter<W>) -> HddmResult<()> {
            panic!("the list count must be checked before encoding items");
        }
    }

    let items = [Item; i32::MAX as usize + 1];
    let mut writer = HddmWriter::new(Vec::new());
    assert!(matches!(
        writer.write_optional_list(Some(&items)),
        Err(HddmError::FormatError(_))
    ));
    assert!(writer.into_inner().is_empty());
}

#[test]
fn rejects_invalid_record_frames_before_emitting_bytes() -> HddmResult<()> {
    struct RawFrame(&'static [i32]);
    use_test_model!(RawFrame);

    impl HddmWrite for RawFrame {
        fn write_contents<W: Write>(&self, _: &mut HddmWriter<W>) -> HddmResult<()> {
            unreachable!();
        }

        fn write_hddm<W: Write>(&self, writer: &mut HddmWriter<W>) -> HddmResult<()> {
            for word in self.0 {
                writer.write_i32(*word)?;
            }
            Ok(())
        }
    }

    let path = tempfile::NamedTempFile::new()?;
    let mut output = HddmFile::create(path.path(), MODEL)?;
    for frame in [
        RawFrame(&[]),
        RawFrame(&[0]),
        RawFrame(&[1, 8, 0, 0]),
        RawFrame(&[8, 0]),
        RawFrame(&[4, 0, 0]),
        RawFrame(&[-4, 0]),
        RawFrame(&[4, 32]),
        RawFrame(&[8, 4, 1]),
    ] {
        assert!(matches!(
            output.write_record(&frame),
            Err(HddmError::FormatError(_))
        ));
    }
    let sparse_event = Hddm { student: None };
    output.write_record(&sparse_event)?;
    output.finish()?;

    let mut input = HddmFile::open(path.path())?;
    assert_eq!(input.read_record::<Hddm>()?, Some(sparse_event));
    assert_eq!(input.read_record::<Hddm>()?, None);
    Ok(())
}
