# Migrating to hddm-rs 0.3.0

## Upgrade and regenerate bindings

Update `hddm`, `hddm-derive` if you depend on it directly, and the `hddm-rs` generator together to 0.3.0. The minimum supported Rust version is 1.88. If you generate bindings in `build.rs`, update the `hddm-rs` build dependency and rebuild. For checked-in bindings, run the new generator on the model that describes the data you intend to exchange.

```sh
cargo install hddm-rs --version 0.3.0 --locked
hddm-rs model.hddm -o src/model.rs
```

Generated bindings now declare data attributes in the same order as the native generators. Regeneration can also rename Rust fields or types when XML names collide after conversion to Rust identifiers. Use the generated `Root` alias in generic file operations.

## Update generated field access

| Schema field | Generated Rust type in 0.3.0 | Update callers |
| --- | --- | --- |
| Single child link, including one declared required | `Option<T>` | Construct a present child with `Some(child)`. Check for absence when reading. |
| Repeated child, including a finite `maxOccurs` greater than one | `Option<Vec<T>>` | Use `None` for an absent list, `Some(vec![])` for a present empty list, and `Some(items)` for a populated list. |
| `string` or `anyURI` | `hddm::HddmString` | Assign text with `"value".into()`. Use `as_str()?` for UTF-8 text or `as_bytes()` for raw bytes. |

Match the link or list explicitly when absence matters. For example, a required link in your application can still be absent in an input file.

```rust
let Some(record) = input.read_record::<model::Root>()? else {
    return Ok(());
};
let event = record.physics_event.as_ref().ok_or("missing physicsEvent")?;
println!("event {}", event.event_no);
```

Use `HddmString::into_bytes()` for owned byte access. By default, writing an embedded NUL byte in a string or URI returns an error. Enable `with_cpp_strings()` when you intentionally want to exchange embedded NULs with C++ readers. The C bindings truncate such values at the first NUL.

Add a `Particle::UnknownCode(code)` arm to exhaustive matches on `Particle`. Use `i32::from(particle)` when you need the stored particle code.

When reading a different version of the same model, an absent or incompatible child branch is returned as absent. Check fields your application requires before using or rewriting projected records.

## Update hand-written writers

`write_record()` requires the root type to implement both `HddmWrite` and `HddmSchema`. Generated roots implement both. For a hand-written root, make its schema match the output header. For C and C++ exchange, put data attributes in name order in the model and declare Rust fields in the same order.

```rust
use hddm::{HddmFile, HddmModel, HddmResult, HddmSchema, HddmWrite};
use std::sync::OnceLock;

const MODEL: &str = "<HDDM class=\"m\">\n  <event number=\"int\" />\n</HDDM>\n";

#[derive(HddmWrite)]
struct Record {
    event: Option<Event>,
}

#[derive(HddmWrite)]
struct Event {
    number: i32,
}

impl HddmSchema for Record {
    fn model() -> &'static HddmModel {
        static PARSED: OnceLock<HddmModel> = OnceLock::new();
        PARSED.get_or_init(|| {
            hddm::header::read_hddm_header_from_bytes(MODEL.as_bytes())
                .expect("the model should parse")
                .0
        })
    }

    fn model_text() -> &'static str {
        MODEL
    }

    fn hddm_class() -> &'static str {
        "m"
    }
}

fn write_example(path: &str) -> HddmResult<()> {
    let mut output = HddmFile::create(path, MODEL)?;
    output.write_record(&Record {
        event: Some(Event { number: 42 }),
    })?;
    output.finish()
}
```

`finish()` now takes ownership of the writer. Use `flush()` when you need to keep writing, or `into_inner()` when you need the underlying stream sink back. Handle the returned error, since a compressed writer can have records buffered when it finishes.

## Reopen files for append

Finish any open file writer before appending to the same path. Generated `model::append()` and `HddmFile::append_for::<T>()` check the existing header against the expected schema. `HddmFile::append()` uses the schema already in the file. All three scan existing records and inherit the final compression and integrity settings.

If you previously called `HddmFileWriter::new(path, WriteMode::Append, Compression::None)` for every file, use `model::append()` or `HddmFile::append()` to inherit the file's mode. The direct constructor now treats its compression argument as the expected final mode.

## Migrate files with older Rust compression framing

Files written with the Rust-specific zlib or bzip2 framing used by 0.2.2 need conversion. Open them with 0.2.2 and the original generated bindings, then write the records to a new file using the default plain mode. Use that copy with 0.3.0 if its layout matches your regenerated model. If attribute order or child layout changed, decode with the original bindings and map the fields to the regenerated types before writing with 0.3.0.

Keep compression and CRC32 off for exchange with the original C reader. For larger files, adjust the C reader's generated settings before opening the file. The setters are `set_<class>_HDDM_buffersize`, `set_<class>_HDDM_stringsize`, and `set_<class>_HDDM_headersize`.

For C++ exchange, 0.3.0 writes the native compressed format. Start a new file when returning from compressed to plain output. [0.3.0 release notes](docs/releases/0.3.0.md)
