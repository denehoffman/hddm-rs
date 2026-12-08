# HDDM I/O benchmark

From the root of `hddm-rs`, run `just` to list the available recipes. `just benchmark` builds the pinned revisions of both reference repositories. Initialize the submodules once after cloning, or whenever their pins change. [Jefferson Lab](https://github.com/JeffersonLab/HDDM) · [Richard Jones](https://github.com/rjones30/HDDM)

```sh
git submodule update --init -- models/benchmarks/references
just benchmark
```

On a case-insensitive filesystem, Git can show `HDDMConfig.cmake.in` as modified because upstream tracks two CMake templates that differ only in capitalization. The benchmark builds the generator targets successfully with that checkout.

The runner corrects the pinned generators’ checksum formatting bound in a temporary copy of the upstream source. This lets them run with libc bounds checking enabled.

Pass `--reference LABEL=SOURCE` to use a different checkout, or repeat the option to compare several revisions. The benchmark prints each checkout's commit SHA when Git metadata is available.

```sh
just benchmark --records 200000 --repeats 5
just benchmark --reference local=/path/to/HDDM
just benchmark --compression zlib --crc32
just benchmark --compression bzip2
```

The runner requires macOS or Linux, Just, Python 3.9 or newer, Rust and Cargo, CMake, C and C++20 compilers, Xerces-C, HDF5, zlib, and bzip2. Linux also needs `pkg-config` and the libtirpc development files for the C XDR API. Build artifacts and fixtures go in the system temporary directory. Set `TMPDIR` to choose the filesystem for the fixtures and writes.

All workers generate bindings from the same model and use release builds. The test writes one physics event per record with four time-of-flight slabs, two sides per slab, and four hits per side. Before measuring, it compares payloads for 1,025 records, covering one full cycle of the hit values. Each reader decodes the same file and checks the record count and a checksum of the event number, run number, and last hit time. Rust reads through `HddmFileReader::records`. The timed write includes record construction, serialization, and closing the output file. The timed read includes opening the file, decoding records, computing the checksum, and releasing the records. [Benchmark model](../simple1.hddm)

Each trial launches a fresh process. The runner gives each worker one warm-up per operation and rotates the worker order between trials. It reports median elapsed time, records per second, peak resident memory (RSS) in MiB, and file size. Peak RSS comes from `wait4` on macOS and `VmHWM` in `/proc/self/status` on Linux. Reads use the warmed filesystem cache. Writes use normal buffered I/O without `fsync`. The default plain mode compares Rust with C and C++. Compression or CRC32 compares Rust with C++ and checks decoded payloads across the readers before timing.

## 0.3.0 results

The plain and compressed benchmarks used one core of an AMD Ryzen 7 3700X on Linux x86-64 with Rust 1.99.0 and GCC 15.3.0. Both upstream checkouts pin the same revision, `4cae0501ffd8bfa4646288dabd297127eeaf94e1`, so the benchmark used one native C build and one native C++ build. The plain comparison used 200,000 records and seven measured trials. [Plain throughput and peak memory](../../README.md#benchmarks)

The following runs used 50,000 records and five measured trials after one warm-up. Each read trial used the same Rust-written fixture for both readers. File sizes in the table describe each writer's output.

| Mode | Rust read (records/s) | C++ read (records/s) | Rust write (records/s) | C++ write (records/s) | Rust file (MiB) | C++ file (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| CRC32 | 873,670 | 184,491 | 789,416 | 173,722 | 20.60 | 20.60 |
| zlib | 1,098,264 | 273,894 | 255,960 | 99,035 | 1.28 | 1.76 |
| zlib + CRC32 | 1,025,796 | 241,679 | 267,333 | 92,994 | 1.55 | 2.04 |
| bzip2 | 196,893 | 125,488 | 53,793 | 38,041 | 0.92 | 0.58 |
| bzip2 + CRC32 | 133,673 | 86,784 | 35,693 | 26,590 | 1.37 | 0.97 |

Rust writes bzip2 at level 9 in batches of up to 256 KiB. The C++ writer also uses level 9 and groups more records into each compressed block. On this workload the larger C++ blocks produced smaller bzip2 files.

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
