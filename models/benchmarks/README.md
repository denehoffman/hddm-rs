# HDDM I/O benchmark

From the root of `hddm-rs`, run `just` to list the available recipes. `just benchmark` builds the pinned revisions of both reference repositories. Initialize the submodules once after cloning, or whenever their pins change. [Jefferson Lab](https://github.com/JeffersonLab/HDDM) · [Richard Jones](https://github.com/rjones30/HDDM)

```sh
git submodule update --init -- models/benchmarks/references
just benchmark
```

On a case-insensitive filesystem, Git can show `HDDMConfig.cmake.in` as modified because upstream tracks two CMake templates that differ only in capitalization. The benchmark builds the generator targets successfully with that checkout.

Pass `--reference LABEL=SOURCE` to use a different checkout, or repeat the option to compare several revisions. The benchmark prints each checkout's commit SHA when Git metadata is available.

```sh
just benchmark --records 200000 --repeats 5
just benchmark --reference local=/path/to/HDDM
just benchmark --compression zlib --crc32
just benchmark --compression bzip2
```

The runner requires macOS or Linux, Just, Python 3.9 or newer, Rust and Cargo, CMake, C and C++20 compilers, Xerces-C, HDF5, zlib, and bzip2. Linux also needs `pkg-config` and the libtirpc development files for the C XDR API. Build artifacts and fixtures go in the system temporary directory. Set `TMPDIR` to choose the filesystem for the fixtures and writes.

All workers generate bindings from [`simple1.hddm`](../simple1.hddm) and use release builds. The test writes one physics event per record with four time-of-flight slabs, two sides per slab, and four hits per side. Before measuring, it checks that all writers emit byte-identical record payloads for 1,025 records, covering one full cycle of the hit values. Each reader decodes the same file and checks the record count and a checksum of the event number, run number, and last hit time. Rust reads through `HddmFileReader::records`. The timed write includes record construction, serialization, and closing the output file. The timed read includes opening the file, decoding records, computing the checksum, and releasing the records.

Each trial launches a fresh process. The runner gives each worker one warm-up per operation and rotates the worker order between trials. It reports median elapsed time, records per second, peak resident memory (RSS) in MiB, and file size. Peak RSS comes from `wait4` on macOS and `VmHWM` in `/proc/self/status` on Linux. Reads use the warmed filesystem cache. Writes use normal buffered I/O without `fsync`. The default plain mode compares Rust with C and C++. Compression or CRC32 compares Rust with C++ and checks decoded payloads across the readers before timing.

## C interoperability check

```sh
git submodule update --init -- models/benchmarks/references/jeffersonlab
just check-c-interop
```

The CI check uses the same build dependencies as the benchmark. It reads each file through EOF and compares record counts and re-encoded binary payloads to detect missing branches and changed values.

- `simple1` covers header-only, sparse, and nested files from C and Rust, including absent lists and present lists with zero entries. It also checks uncompressed exchange in both directions between C++ and Rust. The C reader also checks the C++ output.
- `sample_mc`, `sample_s`, and `exam1x` cover GlueX event and geometry data, repeated tags, strings, and fixed header attributes. The original C++ reader also checks the Rust output for `sample_mc` and `sample_s`.
- `test1` checks all eight wire types through C, Rust, and C++. The fixture covers signed integer extremes, floating-point bit patterns, an unrecognized particle code, raw string bytes, and XDR padding. It runs with the stock C limits and with larger configured limits for strings and records. A C++ exchange also checks embedded NUL bytes in strings and URIs.
- `bounded-lists` checks a finite repeated child and a C-written record whose required parent link is absent. Both C and C++ read back the Rust output.
- `evolution` checks branch addition, omission, reordering, and changes to attribute layout and occurrence bounds against C and C++. It covers their different handling of empty lists, fixed metadata containing ampersands, and both Rust read APIs.
- `streams` checks bidirectional C++ exchange with zlib, bzip2, and CRC32, including codec and integrity switches. It exercises the generated buffered stream helpers and skips records across mode switches and split blocks before comparing the remaining payloads. The native readers also verify Rust appends to header-only, plain, compressed, and CRC32 files. The Rust and C++ readers compare and exchange record positions, and both seek to Rust-indexed records split across compressed blocks.

Use `--reference /path/to/HDDM` to check another upstream checkout. `--fixture NAME` checks a single case against its original template in both directions.
