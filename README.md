# hddm-rs

Rust tooling for reading, writing, and generating bindings for the **HDDM (Hierarchical Data Description Model)** format used in GlueX.

This project provides:

- `hddm` — core runtime (read/write, compression, schema handling)
- `hddm-derive` — derive macros for creating
- `hddm-rs` — code generator + CLI for producing Rust bindings from HDDM headers

---

## Acknowledgements

While not a direct port of the original HDDM C++ code, it is important to recognize the work of Jefferson Lab contributors to the original [HDDM repository](https://github.com/JeffersonLab/HDDM) as well as the original work from Richard Jones in [his repository](https://github.com/rjones30/HDDM).

---

## Features

- Read and write plain HDDM streams
- Opt-in zlib and bzip2 compression
- Code generation from HDDM headers
- Derive macros for manual models

---

## Benchmarks

On a 200,000-record GlueX detector workload, Rust delivered **9% higher read throughput** and
**50% higher write throughput** than the faster C reference in each operation. It reached
**5.6× the C++ read throughput** and **7.0× the C++ write throughput**.

| Implementation | Read (records/s) | Write (records/s) | Read peak RSS (MiB) | Write peak RSS (MiB) |
| :--- | ---: | ---: | ---: | ---: |
| **Rust** | **885,082** | **801,006** | 2.05 | 1.95 |
| Jefferson Lab C | 810,783 | 533,787 | **1.75** | **1.70** |
| Jefferson Lab C++ | 158,396 | 114,612 | 1.94 | 1.91 |
| Richard Jones C | 815,644 | 531,810 | **1.75** | **1.69** |
| Richard Jones C++ | 158,837 | 111,622 | 1.94 | 1.92 |

Measured on an Apple M4 MacBook Air running macOS 27.0.1 with Rust 1.93.0 and Apple Clang 21.0.0.
Figures are medians of five trials per operation after one warm-up. All implementations use generated
bindings for the same [time-of-flight model](models/simple1.hddm) with 32 hits per record. Reads use a
shared 81.6 MiB uncompressed file and a warm file cache. Writes include event construction and file
close. The benchmark checks that all writers emit byte-identical record payloads. Both reference
repositories were pinned to `4cae0501`. The C implementation generally outperforms both C++ and Rust 
in memory usage, and Rust tends to be the worst here, but only by a small margin.

```sh
git submodule update --init -- models/benchmarks/references
just benchmark
```

See the [benchmark instructions](models/benchmarks/README.md) for build requirements and options.

---

## Quick Start

### Writing a file

`create` defaults to uncompressed output without integrity checks, which the original C reader accepts. For C++ interchange, use `with_compression(Compression::Zlib)` or `with_compression(Compression::Bzip2)` and optionally `with_integrity(Integrity::Crc32)`. CRC32 also works on uncompressed C++ streams. Rust verifies each CRC32 checksum when reading.

The original C++ bindings handle switches between zlib and bzip2 and changes to CRC32 within a file. Start a new file when returning to plain output for C++ interchange.

The writer checks the record's `HddmSchema` against the output header and validates the encoded layout before writing the record. Generated root types implement `HddmSchema` and use the original C and C++ attribute order. For hand-written root types, implement `HddmSchema` for the declared model. Put data attributes in name order in the model and declare the Rust fields in that same order for C and C++ interchange.

```rust
let mut file = hddm::HddmFile::create(
    "/tmp/example.hddm",
    MODEL,
)?;
file.write_record(&event)?;
file.finish()?;
```

### Appending to a file

Use the generated `append` helper or `HddmFile::append_for::<MyType>(path)` to check the existing header against a record type. `HddmFile::append(path)` uses the schema in the existing header. Append scans the records and verifies framing and any CRC32 checksums before returning a writer. New records inherit the compression and integrity settings at the end of the file.

`HddmFile` writers take an exclusive file lock. Call `finish()` to flush the data, close the file, and release the lock before reopening it for append.

### Reading a file

```rust
let mut file = hddm::HddmFile::open("/tmp/example.hddm")?;

while let Some(event) = file.read_record::<MyType>()? {
    println!("{event:?}");
}
```

When reading another version of the same HDDM class, generated bindings match child elements by name. Missing children and branches with incompatible attribute layouts or occurrence bounds are returned as absent. Attribute order is part of the layout.

### Buffered streams and record skipping

Use `HddmStreamReader::from_reader` for a `Read` source and `from_bufread` for an existing `BufRead`. `HddmStreamWriter::from_writer` accepts a `Write` sink, including a `BufWriter`. Call `finish()` to flush and drop the sink or `into_inner()` to flush and take it back.

The generated helpers can read and write streams directly. `skip_record()` returns whether it found a record. `skip_records(n)` returns the number skipped before EOF. Both check framing and any CRC32 checksum while bypassing field decoding.

```rust
let mut input = model::from_bufread(std::io::stdin().lock())?;
input.skip_records(10)?;
let mut output = model::from_writer(std::io::BufWriter::new(std::io::stdout().lock()))?;
for record in input.records::<model::Root>()? {
    output.write_record(&record?)?;
}
output.finish()?;
```

### Record positions and seeking

File readers and buffered sources that implement `Seek` can save the position
of a record after reading or skipping it. Seeking to that position makes it the
next record. Save positions with the unchanged file they refer to.

```rust
let mut input = model::open("events.hddm")?;
if input.skip_record()? {
    let position = input.record_position()?.expect("record was skipped");
    input.seek_to_record(position)?;
    let record = input.read_record::<model::Root>()?;
}
```

`RecordPosition` stores the absolute start offset, the decoded block offset,
and the compression and integrity flags, matching the C++ reader's
`streamposition`. For files whose records span compressed
blocks, build the index with Rust. The original C++ reader can report incorrect
positions when a record spans blocks. Open a fresh C++ reader when seeking
from a compressed region back to a plain region.

### Derive Macros

You can define your own HDDM-compatible types:

```rust
#[derive(Debug, PartialEq, hddm::HddmRead, hddm::HddmWrite)]
struct Course {
    credits: i32,
    title: String,
    result: Option<ResultElement>,
}
```

### Code Generation (`hddm-rs`)

You can generate a file with Rust bindings directly from an HDDM model:
```bash
hddm-rs sample_mc.hddm -o hddm_s.rs
```

This generates Rust structs and convenience functions for opening and creating files. A child link is `Option<T>`. A repeated child, including one with a finite `maxOccurs` greater than one, is `Option<Vec<T>>`. For repeated children, `None` represents an absent list and `Some(vec![])` represents a present list with zero entries.

Generated `string` and `anyURI` fields use `hddm::HddmString` to preserve the bytes stored by upstream bindings. Assign text with `"value".into()`, use `as_str()` for UTF-8 text, or use `as_bytes()` to access the stored bytes. Use `with_cpp_strings()` to write embedded NUL bytes for C++ readers. The default writer rejects embedded NULs because the C bindings truncate at the first NUL.

#### Using `build.rs`

Rust allows for custom scripts to run at build time by defining a `build.rs` file. An example of such a crate is located in `demo/`. The basic idea is as follows:

##### `build.rs`
```rust
use std::{
    env,
    fs::{self, File},
    io::BufReader,
    path::PathBuf,
};

use hddm::header::read_header_streaming;
use hddm_rs::generate_rust;

fn main() -> anyhow::Result<()> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let model_path = manifest_dir.join("models/sample_mc.hddm");
    println!("cargo:rerun-if-changed={}", model_path.display());
    let file = File::open(&model_path)?;
    let mut reader = BufReader::new(file);
    let (model, model_text) = read_header_streaming(&mut reader)?;
    let generated = generate_rust(&model, &model_text)?;
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let out_file = out_dir.join("hddm_s.rs");
    fs::write(&out_file, generated)?;
    Ok(())
}
```

##### `main.rs`
```rust
mod hddm_s {
    include!(concat!(env!("OUT_DIR"), "/hddm_s.rs"));
}
fn main() -> anyhow::Result<()> {
    let event = demo_event();

    let mut out = hddm_s::create(path)?;

    out.write_record(&event)?;
    out.finish()?;

    let mut input = hddm_s::open(path)?;
    let decoded = input.read_record::<hddm_s::Hddm>()?;
    assert_eq!(decoded.as_ref(), Some(&event));
}
```
