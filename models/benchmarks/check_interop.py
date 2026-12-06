#!/usr/bin/env python3
import argparse
from pathlib import Path
from struct import pack, unpack_from
import sys
import tempfile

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


def run_copy(command, source, copy, description, records, ignored):
    report = run_build([*command, source, copy]).strip().splitlines()
    count = report[-1] if report else ""
    if count != str(records):
        raise RuntimeError(f"{description} {count!r}, expected {records} records")
    diagnostics = "\n".join(report[:-1])
    if (diagnostics.count("will be ignored") != len(ignored)
            or any(f"Tag {tag} will be ignored" not in diagnostics for tag in ignored)
            or (not ignored and diagnostics)):
        raise RuntimeError(f"{description} with unexpected diagnostics\n{diagnostics}")


def check_copy(command, source, copy, description, records, *, expected=None, ignored=()):
    run_copy(command, source, copy, description, records, ignored)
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
    legacy = base / "legacy-rust.hddm"
    write_legacy_attribute_order(native, legacy)
    skipped = base / "c-legacy-projection.hddm"
    run_copy([c], legacy, skipped, "evolution: C projected legacy attribute order", 2, ("event",))
    if skipped.read_bytes().split(b"</HDDM>\n", 1)[1] != pack(">iiii", 4, 0, 4, 0):
        raise RuntimeError("evolution: C did not leave the legacy event links absent")
    check_copy([cpp], legacy, base / "cpp-legacy-projection.hddm",
               "evolution: C++ projected legacy attribute order", 2, expected=skipped, ignored=("event",))

    for reader, (case, model, c, cpp, native) in versions.items():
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
            check_copy([rust], legacy, case / "rust-legacy-projection.hddm",
                       "evolution: Rust decoded legacy attribute order", 2, expected=native)
            check_copy([rust, "--single"], legacy, case / "rust-single-legacy-projection.hddm",
                       "evolution: Rust read legacy one record at a time", 2, expected=native)


def write_legacy_attribute_order(source, destination):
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
    parser.add_argument("--fixture", choices=[*MODELS, "bounded-lists", "evolution"],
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
        if args.fixture is None or args.fixture in CPP_OUTPUT_MODELS or args.fixture == "evolution":
            generators.append("hddm-cpp")
        print(f"Building Rust bindings and upstream {' and '.join(generators)}", flush=True)
        build = build_reference_tools(source, directory, *generators)
        tools = build_rust_tools(directory)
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


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, OSError) as error:
        sys.exit(str(error))
