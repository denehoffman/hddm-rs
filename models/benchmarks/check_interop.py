#!/usr/bin/env python3
import argparse
import bz2
from pathlib import Path
from struct import pack, unpack_from
import sys
import tempfile
import zlib

from run import (BENCH, CHECK_RECORDS, DEFAULT_REFERENCES, MODEL, build_c_worker, build_cpp_worker,
                 build_reference_tools, build_rust_tools, build_rust_worker, payload, run_build)


FIXTURES = BENCH / "fixtures"
MODELS = {
    "exam1x": "x",
    "sample_mc": "mc",
    "sample_s": "s",
    "test1": "v",
}
CPP_OUTPUT_MODELS = {"sample_mc", "sample_s", "test1", "bounded-lists"}
STREAM_RECORDS = 4097


def run_copy(command, source, copy, description, records, ignored, arguments=()):
    report = run_build([*command, source, copy, *arguments]).strip().splitlines()
    count = report[-1] if report else ""
    if count != str(records):
        raise RuntimeError(f"{description} {count!r}, expected {records} records")
    diagnostics = "\n".join(report[:-1])
    if (diagnostics.count("will be ignored") != len(ignored)
            or any(f"Tag {tag} will be ignored" not in diagnostics for tag in ignored)
            or (not ignored and diagnostics)):
        raise RuntimeError(f"{description} with unexpected diagnostics\n{diagnostics}")


def check_copy(command, source, copy, description, records, *, expected=None, ignored=(), arguments=()):
    run_copy(command, source, copy, description, records, ignored, arguments)
    if payload(copy) != payload(source if expected is None else expected):
        raise RuntimeError(f"{description}, but re-encoding did not match the expected payload")
    print(f"{description} {records} records with matching payloads", flush=True)


def check_exchange(directory, c, rust, fixture, records, write_mode):
    workers = {"C": c, "Rust": rust}
    originals = {label: directory / f"{fixture}-{label}.hddm" for label in workers}
    for label, worker in workers.items():
        command = [worker, write_mode, originals[label]]
        if write_mode == "write":
            command.append(str(records))
        run_build(command)

    for writer, reader in (("C", "Rust"), ("Rust", "C")):
        source = originals[writer]
        copy = directory / f"{fixture}-{writer}-to-{reader}.hddm"
        description = f"{fixture}: {writer} wrote, {reader} decoded"
        check_copy([workers[reader], "copy"], source, copy, description, records)

    if payload(originals["C"]) != payload(originals["Rust"]):
        raise RuntimeError(f"{fixture}: C and Rust writers produced different record payloads")
    return originals["Rust"]


def check_cpp_exchange(directory, c, cpp, rust, rust_output):
    source = directory / "simple1-cpp.hddm"
    run_build([cpp, "write", source, str(CHECK_RECORDS)])
    for label, worker in (("C", c), ("Rust", rust)):
        copy = directory / f"simple1-cpp-to-{label}.hddm"
        check_copy([worker, "copy"], source, copy, f"simple1: C++ wrote, {label} decoded", CHECK_RECORDS)
    check_copy([cpp, "copy"], rust_output, directory / "simple1-rust-to-cpp.hddm",
               "simple1: Rust wrote, C++ decoded", CHECK_RECORDS)


def check_stream_exchange(source, build, tools, directory, c, plain_writer):
    case = directory / "streams"
    case.mkdir()
    plain = case / "plain.hddm"
    run_build([plain_writer, "write", plain, str(STREAM_RECORDS)])
    cpp = build_cpp_worker(source, build, case, MODEL, "a", FIXTURES / "stream.cpp", optimization="-O0")
    rust = build_rust_worker(tools, case, MODEL, FIXTURES / "stream.rs")
    schedules = {
        "zlib": [(0, 0x10)],
        "bzip2": [(0, 0x20)],
        "crc32": [(0, 1)],
        "zlib-crc32": [(0, 0x11)],
        "bzip2-crc32": [(0, 0x21)],
        "compression-switches": [(64, 0x10), (512, 0x20), (2048, 0x10)],
        "integrity-switches": [(0, 0x20), (64, 0x21), (512, 0x20), (2048, 0x21)],
        "combined-switches": [(0, 0x11), (64, 0x21), (512, 0x10), (2048, 0x11)],
    }
    for name, schedule in schedules.items():
        for writer, reader, producer, consumer in (("C++", "Rust", cpp, rust), ("Rust", "C++", rust, cpp)):
            encoded = case / f"{name}-{writer}.hddm"
            write_stream(producer, plain, encoded, STREAM_RECORDS, schedule, f"{name}: {writer} wrote")
            first_index, first_flags = schedule[0]
            if first_index == 0:
                compression = first_flags & 0xf0
                expected_status = compression | 0x100 if compression else first_flags
                if not stream_bytes(encoded)[1].startswith(pack(">IIII", 1, 8, 0, expected_status)):
                    raise RuntimeError(f"{name}: {writer} omitted the expected initial status token")
            verify_flags = ("--expect", *stream_arguments(schedule)) if reader == "C++" else ()
            check_copy([consumer], encoded, case / f"{name}-{reader}-decoded.hddm",
                       f"{name}: {writer} wrote, {reader} decoded", STREAM_RECORDS,
                       expected=plain, arguments=verify_flags)

    check_split_compressed_records(case, plain, cpp, rust)
    check_stream_skips(case, plain, rust)
    check_corrupt_crc(case, plain, cpp, rust)
    check_native_appends(case, plain, c, cpp, rust, schedules)
    check_record_positions(source, build, tools, case, plain, schedules)


def check_record_positions(source, build, tools, directory, plain, schedules):
    case = directory / "positions"
    case.mkdir()
    cpp = build_cpp_worker(source, build, case, MODEL, "a", FIXTURES / "positions.cpp", optimization="-O0")
    rust = build_rust_worker(tools, case, MODEL, FIXTURES / "positions.rs")

    def index(worker, stream):
        positions = [line.split() for line in run_build([worker, "index", stream]).splitlines()]
        if len(positions) != STREAM_RECORDS or any(
                len(fields) != 4 or fields[0] != str(i) for i, fields in enumerate(positions)):
            raise RuntimeError(f"{stream.stem}: {worker.name} did not index every event")
        return positions

    def seek(worker, stream, positions):
        fields = [field for position in positions for field in position[1:]]
        expected = [position[0] for position in positions]
        if run_build([worker, "seek", stream, *fields]).splitlines() != expected:
            raise RuntimeError(f"{stream.stem}: {worker.name} did not seek to the indexed events")

    streams = [plain, *(directory / f"{name}-{writer}.hddm"
                        for name in schedules for writer in ("C++", "Rust"))]
    # Seek in both directions and revisit records on each side of mode changes.
    targets = (STREAM_RECORDS - 1, 0, 2048, 63, 64, 65, 512, 511, 2047, 1, 0)
    for stream in streams:
        native = index(cpp, stream)
        indexed = index(rust, stream)
        if native != indexed:
            mismatch = next((a, b) for a, b in zip(native, indexed) if a != b)
            raise RuntimeError(f"{stream.stem}: C++ and Rust positions differ {mismatch}")
        seek(rust, stream, [native[i] for i in targets])
        seek(cpp, stream, [indexed[i] for i in targets])
    print(f"Positions: Rust and C++ exchanged record positions across {len(streams)} files", flush=True)

    for name, status in (("zlib", 0x111), ("bzip2", 0x121)):
        stream = directory / f"split-records-{name}.hddm"
        header, data = stream_bytes(stream)
        # The first size word starts in block one. The second record starts two
        # bytes into block four, after the final two bytes of the first CRC32.
        first_block = 16
        fourth_block = first_block
        for _ in range(3):
            fourth_block += 4 + unpack_from(">I", data, fourth_block)[0]
        expected = [
            ["0", str(len(header) + first_block), "0", str(status)],
            ["1", str(len(header) + fourth_block), "2", str(status)],
        ]
        indexed = index(rust, stream)
        if indexed[:2] != expected:
            raise RuntimeError(f"{stream.stem}: incorrect split record positions {indexed[:2]}")
        targets = [indexed[i] for i in (1, STREAM_RECORDS - 1, 0, 1)]
        seek(rust, stream, targets)
        seek(cpp, stream, targets)
    print("Positions: Rust and C++ sought Rust-indexed records split across zlib and bzip2 blocks", flush=True)


def check_native_appends(directory, plain, c, cpp, rust, schedules):
    extra_count = 3
    extra = directory / "append-records.hddm"
    run_build([c, "write", extra, str(extra_count)])
    _, extra_records = stream_bytes(extra)
    header, original_records = stream_bytes(plain)
    expected = directory / "expected-append.hddm"
    expected.write_bytes(header + original_records + extra_records)

    def append_and_check(name, existing, command, count, expected, flags=()):
        appended = directory / f"{name}-appended.hddm"
        prefix = existing.read_bytes()
        appended.write_bytes(prefix)
        run_copy([rust, "--append"], extra, appended, f"{name}: Rust appended", extra_count, ())
        if not appended.read_bytes().startswith(prefix):
            raise RuntimeError(f"{name}: Rust changed bytes already in the file")
        check_copy(command, appended, directory / f"{name}-append-decoded.hddm",
                   f"{name}: native reader decoded the Rust append", count + extra_count,
                   expected=expected, arguments=flags)

    empty = directory / "append-empty-C.hddm"
    run_build([c, "write-empty", empty])
    append_and_check("header-only C", empty, [c, "copy"], 0, extra)
    plain_c = directory / "append-plain-C.hddm"
    run_build([c, "write", plain_c, str(STREAM_RECORDS)])
    append_and_check("plain C", plain_c, [c, "copy"], STREAM_RECORDS, expected)
    append_and_check("plain C++", plain, [cpp], STREAM_RECORDS, expected, ("--expect",))
    for name, schedule in schedules.items():
        existing = directory / f"{name}-C++.hddm"
        append_and_check(name, existing, [cpp], STREAM_RECORDS, expected,
                         ("--expect", *stream_arguments(schedule)))


def write_stream(producer, source, destination, records, schedule, description):
    report = run_build([producer, source, destination, *stream_arguments(schedule)]).strip()
    if report != str(records):
        raise RuntimeError(f"{description} {report!r}, expected {records} records")


def stream_arguments(schedule):
    return [str(value) for change in schedule for value in change]


def stream_bytes(path):
    terminator = b"</HDDM>\n"
    header, binary = path.read_bytes().split(terminator, 1)
    return header + terminator, binary


def check_split_compressed_records(directory, plain, cpp, rust):
    header, records = stream_bytes(plain)
    framed = bytearray()
    offset = 0
    while offset < len(records):
        end = offset + 4 + unpack_from(">I", records, offset)[0]
        record = records[offset:end]
        framed.extend(record)
        framed.extend(pack(">I", zlib.crc32(record)))
        offset = end
    first_crc = 4 + unpack_from(">I", records)[0]
    # Separate the first length, record body, and CRC32 across different members.
    boundaries = (0, 2, 20, first_crc + 2, len(framed))
    for name, encode, status in (("zlib", zlib.compress, 0x111), ("bzip2", bz2.compress, 0x121)):
        stream = bytearray(pack(">IIII", 1, 8, 0, status))
        for start, end in zip(boundaries, boundaries[1:]):
            block = encode(framed[start:end])
            stream.extend(pack(">I", len(block)))
            stream.extend(block)
        source = directory / f"split-records-{name}.hddm"
        source.write_bytes(header + stream)
        for label, worker in (("C++", cpp), ("Rust", rust)):
            check_copy([worker], source, directory / f"split-{name}-{label}.hddm",
                       f"{name}: {label} decoded records split across blocks", STREAM_RECORDS, expected=plain)


def check_stream_skips(directory, plain, rust):
    header, records = stream_bytes(plain)
    for fixture, skip in (("combined-switches-C++", 2051), ("split-records-zlib", 1), ("split-records-bzip2", 1)):
        offset = 0
        for _ in range(skip):
            offset += 4 + unpack_from(">I", records, offset)[0]
        expected = directory / f"{fixture}-expected-suffix.hddm"
        expected.write_bytes(header + records[offset:])
        check_copy([rust, "--skip", str(skip)], directory / f"{fixture}.hddm",
                   directory / f"{fixture}-rust-suffix.hddm", f"{fixture}: Rust skipped {skip} records and decoded",
                   STREAM_RECORDS - skip, expected=expected)


def check_corrupt_crc(directory, plain, cpp, rust):
    header, data = stream_bytes(directory / "crc32-C++.hddm")
    crc_offset = 20 + unpack_from(">I", data, 16)[0]
    binary = bytearray(data)
    if unpack_from(">I", binary, crc_offset)[0] != zlib.crc32(binary[16:crc_offset]):
        raise RuntimeError("C++ CRC32 does not cover the expected record frame")
    binary[crc_offset] ^= 1
    source = directory / "bad-crc32.hddm"
    source.write_bytes(header + binary)
    cpp_copy = directory / "bad-crc32-C++-decoded.hddm"
    report = run_build([cpp, source, cpp_copy]).strip().splitlines()
    if (report[-1:] != [str(STREAM_RECORDS)] or not any("crc data integrity check failed" in line for line in report)
            or payload(cpp_copy) != payload(plain)):
        raise RuntimeError("C++ did not warn and decode a stream with a corrupted checksum")
    try:
        run_build([rust, source, directory / "bad-crc32-Rust-decoded.hddm"])
    except RuntimeError as error:
        if "CRC32 mismatch" in str(error):
            print("CRC32: C++ warned and Rust rejected a corrupted checksum", flush=True)
            return
        raise
    raise RuntimeError("Rust accepted a corrupted CRC32 checksum")


def check_model(source, build, tools, directory, model, model_class):
    name = model.stem
    case = directory / name
    case.mkdir()
    c = build_c_worker(source, build, case, model, model_class, FIXTURES / f"{name}.c")
    rust = build_rust_worker(tools, case, model, FIXTURES / "worker.rs")
    cpp = None
    if name in CPP_OUTPUT_MODELS:
        cpp = build_cpp_worker(source, build, case, model, model_class, FIXTURES / "copy.cpp",
                               optimization="-O0")

    if name == "test1":
        for limits, c_command in (("stock", [c]), ("configured", ["env", "HDDM_FIXTURE_LARGE=1", c])):
            sized_case = case / limits
            sized_case.mkdir()
            check_model_exchange(sized_case, f"{name}-{limits}", c_command, rust, cpp, 4)
        check_cpp_strings(case / "stock", rust, cpp)
        stream_worker = build_rust_worker(tools, case, model, FIXTURES / "stream.rs")
        check_large_compressed_records(case / "configured", stream_worker, cpp)
    else:
        check_model_exchange(case, name, [c], rust, cpp, 2)


def check_model_exchange(directory, name, c_command, rust, cpp, records):
    original = directory / "from-c.hddm"
    rewritten = directory / "from-rust.hddm"
    run_build([*c_command, original])
    check_copy([rust], original, rewritten, f"{name}: C wrote, Rust decoded", records)
    check_copy(c_command, rewritten, directory / "c-read-back.hddm", f"{name}: Rust wrote, C decoded", records)
    if cpp is not None:
        cpp_output = directory / "cpp-read-back.hddm"
        check_copy([cpp], rewritten, cpp_output, f"{name}: Rust wrote, C++ decoded", records)
        check_copy([rust], cpp_output, directory / "rust-read-back.hddm",
                   f"{name}: C++ wrote, Rust decoded", records)


def check_bounded_lists(source, build, tools, directory):
    check_model(source, build, tools, directory, FIXTURES / "bounded-lists.hddm", "b")


def check_cpp_strings(directory, rust, cpp):
    source = directory / "with-embedded-nuls.hddm"
    data = (directory / "from-c.hddm").read_bytes()
    for before, after in ((b"\xffb", b"\xff\0"), (b"urn:xy", b"urn:\0y")):
        field = pack(">I", len(before))
        if data.count(field + before) != 1:
            raise RuntimeError("test1: could not locate the C fixture string for embedding a NUL")
        data = data.replace(field + before, field + after)
    source.write_bytes(data)

    rust_writer = [rust, "--cpp-strings"]
    rust_output = directory / "with-embedded-nuls-rust.hddm"
    cpp_output = directory / "with-embedded-nuls-cpp.hddm"
    check_copy(rust_writer, source, rust_output, "test1: Rust wrote embedded NULs", 4)
    check_copy([cpp], rust_output, cpp_output, "test1: C++ decoded Rust strings with embedded NULs", 4)
    check_copy(rust_writer, cpp_output, directory / "embedded-nuls-read-back.hddm",
               "test1: Rust decoded C++ strings with embedded NULs", 4)


def check_large_compressed_records(directory, rust, cpp):
    source = directory / "from-c.hddm"
    for codec, flags in (("zlib", 0x11), ("bzip2", 0x21)):
        encoded = directory / f"from-rust-{codec}-crc32.hddm"
        write_stream(rust, source, encoded, 4, [(0, flags)], f"test1: Rust wrote {codec} with CRC32")
        check_copy([cpp], encoded, directory / f"cpp-decoded-{codec}-crc32.hddm",
                   f"test1: C++ decoded a large Rust record split across {codec} blocks", 4, expected=source)


def check_schema_evolution(source, build, tools, directory):
    versions = {}
    for version in ("base", "extended"):
        case = directory / f"evolution-{version}"
        case.mkdir()
        model = FIXTURES / f"{case.name}.hddm"
        c = build_c_worker(source, build, case, model, "e", FIXTURES / "evolution.c")
        cpp = build_cpp_worker(source, build, case, model, "e", FIXTURES / "copy.cpp",
                               optimization="-O0")
        original = case / "from-c.hddm"
        run_build([c, original])
        versions[version] = (case, model, c, cpp, original)

    projections = {}
    for writer, reader in (("base", "extended"), ("extended", "base")):
        original = versions[writer][4]
        case, _, c, cpp, _ = versions[reader]
        expected_c = case / "c-projection.hddm"
        expected_cpp = case / "cpp-projection.hddm"
        ignored = ("layout", "mode", "limit", "units")
        description = f"evolution: {writer} to {reader}"
        run_copy([c], original, expected_c, f"{description}, C projected", 2, ignored)
        run_copy([cpp], original, expected_cpp, f"{description}, C++ projected", 2, ignored)
        check_evolution_values(expected_c, reader, keep_empty=True)
        check_evolution_values(expected_cpp, reader, keep_empty=False)
        print(f"{description}, C and C++ projected 2 records with expected values", flush=True)
        projections[reader] = original, expected_c, expected_cpp

    base, _, c, cpp, native = versions["base"]
    reordered = base / "reordered-attributes.hddm"
    write_reordered_attributes(native, reordered)
    skipped = base / "c-reordered-projection.hddm"
    run_copy([c], reordered, skipped, "evolution: C skipped reordered attributes", 2, ("event",))
    if skipped.read_bytes().split(b"</HDDM>\n", 1)[1] != pack(">iiii", 4, 0, 4, 0):
        raise RuntimeError("evolution: C did not leave the reordered event links absent")
    check_copy([cpp], reordered, base / "cpp-reordered-projection.hddm",
               "evolution: C++ skipped reordered attributes", 2, expected=skipped, ignored=("event",))

    for reader, (case, model, c, cpp, _) in versions.items():
        rust = build_rust_worker(tools, case, model, FIXTURES / "worker.rs")
        original, expected_c, expected_cpp = projections[reader]
        rewritten = case / "rust-projection.hddm"
        check_copy([rust], original, rewritten, f"evolution: Rust projected to {reader}",
                   2, expected=expected_c)
        check_copy([rust, "--single"], original, case / "rust-single-projection.hddm",
                   f"evolution: Rust read one record at a time into {reader}", 2, expected=expected_c)
        check_copy([c], rewritten, case / "c-read-back.hddm", f"evolution: C decoded Rust {reader}", 2)
        check_copy([cpp], rewritten, case / "cpp-read-back.hddm", f"evolution: C++ decoded Rust {reader}",
                   2, expected=expected_cpp)
        check_copy([rust], expected_cpp, case / "rust-from-cpp.hddm", f"evolution: Rust decoded C++ {reader}", 2)
        if reader == "base":
            check_copy([rust], reordered, case / "rust-reordered-projection.hddm",
                       "evolution: Rust skipped reordered attributes", 2, expected=skipped)
            check_copy([rust, "--single"], reordered, case / "rust-single-reordered-projection.hddm",
                       "evolution: Rust skipped reordered attributes one record at a time", 2, expected=skipped)


def write_reordered_attributes(source, destination):
    terminator = b"</HDDM>\n"
    header, records = source.read_bytes().split(terminator, 1)
    canonical = b'<event number="int" z="long">'
    if canonical not in header:
        raise RuntimeError("evolution: upstream writer did not order the event attributes by name")
    header = header.replace(canonical, b'<event z="long" number="int">')
    records = bytearray(records)
    offset = 0
    while offset < len(records):
        size = unpack_from(">I", records, offset)[0]
        # The root frame and its single event link each start with a 4-byte size.
        start = offset + 8
        records[start:start + 12] = records[start + 4:start + 12] + records[start:start + 4]
        offset += 4 + size
    destination.write_bytes(header + terminator + records)


def check_evolution_values(path, reader, *, keep_empty):
    # The common event fields, measurement, and marker survive. The changed or
    # missing branches each occupy one zero size word in the target layout.
    marker = (pack(">ii", 4, 30), pack(">ii", 4, 31))
    measurement = (pack(">iid", 12, 1, 12.5), pack(">ii", 4, 0) if keep_empty else bytes(4))
    expected = bytearray()
    for index in range(2):
        event = pack(">iq", 10 + index, 0x123456789 - index)
        if reader == "base":
            event += measurement[index] + bytes(16) + marker[index]
        else:
            event += marker[index] + bytes(20) + measurement[index]
        expected.extend(pack(">ii", 4 + len(event), len(event)) + event)
    if path.read_bytes().split(b"</HDDM>\n", 1)[1] != expected:
        raise RuntimeError(f"evolution: {path} has unexpected projected values")


def main():
    parser = argparse.ArgumentParser(description="Check HDDM file exchange with generated C and C++ bindings")
    parser.add_argument("--reference", type=Path, default=DEFAULT_REFERENCES["JeffersonLab"],
                        help="Upstream HDDM checkout, defaulting to the pinned Jefferson Lab submodule")
    parser.add_argument("--fixture", choices=[*MODELS, "bounded-lists", "evolution", "streams"],
                        help="Run one interoperability fixture")
    args = parser.parse_args()
    source = args.reference.expanduser().resolve()
    if sys.platform not in ("darwin", "linux"):
        parser.error("these checks require macOS or Linux")
    if not (source / "src" / "hddm-c.cpp").is_file():
        parser.error(f"missing HDDM source at {source}. From the repo root, run "
                     "`git submodule update --init -- models/benchmarks/references/jeffersonlab`")

    with tempfile.TemporaryDirectory(prefix="hddm-c-interop-") as scratch:
        directory = Path(scratch)
        generators = ["hddm-c"]
        if args.fixture is None or args.fixture in CPP_OUTPUT_MODELS | {"evolution", "streams"}:
            generators.append("hddm-cpp")
        print(f"Building Rust bindings and upstream {' and '.join(generators)}", flush=True)
        build = build_reference_tools(source, directory, *generators)
        tools = build_rust_tools(directory)
        if args.fixture == "streams":
            c = build_c_worker(source, build, directory)
            cpp = build_cpp_worker(source, build, directory)
            check_stream_exchange(source, build, tools, directory, c, cpp)
            return
        if args.fixture == "evolution":
            check_schema_evolution(source, build, tools, directory)
            return
        if args.fixture == "bounded-lists":
            check_bounded_lists(source, build, tools, directory)
            return
        if args.fixture:
            check_model(source, build, tools, directory, MODEL.parent / f"{args.fixture}.hddm",
                        MODELS[args.fixture])
            return
        c = build_c_worker(source, build, directory)
        cpp = build_cpp_worker(source, build, directory)
        rust = build_rust_worker(tools, directory, MODEL, BENCH / "worker.rs")
        check_exchange(directory, c, rust, "simple1-empty", 0, "write-empty")
        check_exchange(directory, c, rust, "simple1-sparse", 3, "write-sparse")
        rust_output = check_exchange(directory, c, rust, "simple1-nested", CHECK_RECORDS, "write")
        check_cpp_exchange(directory, c, cpp, rust, rust_output)
        for name, model_class in MODELS.items():
            check_model(source, build, tools, directory, MODEL.parent / f"{name}.hddm", model_class)
        check_bounded_lists(source, build, tools, directory)
        check_schema_evolution(source, build, tools, directory)
        check_stream_exchange(source, build, tools, directory, c, cpp)


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, OSError) as error:
        sys.exit(str(error))
