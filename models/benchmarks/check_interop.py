#!/usr/bin/env python3
import argparse
from pathlib import Path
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


def check_copy(command, source, copy, description, records, *, expected=None):
    report = run_build([*command, source, copy]).strip().splitlines()
    count = report[-1] if report else ""
    if count != str(records):
        raise RuntimeError(f"{description} {count!r}, expected {records} records")
    diagnostics = "\n".join(report[:-1])
    if payload(copy) != payload(source if expected is None else expected):
        raise RuntimeError(f"{description}, but re-encoding did not match the expected payload\n{diagnostics}".rstrip())
    if diagnostics:
        raise RuntimeError(f"{description} with unexpected diagnostics\n{diagnostics}")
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


def check_schema_evolution(source, build, tools, directory):
    versions = {}
    for version in ("base", "extended"):
        case = directory / f"evolution-{version}"
        case.mkdir()
        model = FIXTURES / f"{case.name}.hddm"
        c = build_c_worker(source, build, case, model, "e", FIXTURES / "evolution.c")
        original = case / "from-c.hddm"
        run_build([c, original])
        versions[version] = (case, model, c, original)

    for writer, reader in (("base", "extended"), ("extended", "base")):
        original = versions[writer][3]
        case, model, c, _ = versions[reader]
        expected = case / "c-projection.hddm"
        count = run_build([c, original, expected]).strip()
        if count != "2":
            raise RuntimeError(f"evolution: C projected {count!r}, expected 2 records")

        rust = build_rust_worker(tools, case, model, FIXTURES / "worker.rs")
        rewritten = case / "rust-projection.hddm"
        check_copy([rust], original, rewritten, f"evolution: Rust projected {writer} to {reader}",
                   2, expected=expected)
        check_copy([c], rewritten, case / "c-read-back.hddm", f"evolution: C decoded Rust {reader}", 2)


def main():
    parser = argparse.ArgumentParser(description="Check HDDM file exchange with generated C and C++ bindings")
    parser.add_argument("--reference", type=Path, default=DEFAULT_REFERENCES["JeffersonLab"],
                        help="Upstream HDDM checkout, defaulting to the pinned Jefferson Lab submodule")
    parser.add_argument("--fixture", choices=[*MODELS, "bounded-lists"],
                        help="Run one fixture against its original template in both directions")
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
        if args.fixture is None or args.fixture in CPP_OUTPUT_MODELS:
            generators.append("hddm-cpp")
        print(f"Building Rust bindings and upstream {' and '.join(generators)}", flush=True)
        build = build_reference_tools(source, directory, *generators)
        tools = build_rust_tools(directory)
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
