#!/usr/bin/env python3
import argparse
import hashlib
import os
from pathlib import Path
import platform
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import time


BENCH = Path(__file__).resolve().parent
ROOT = BENCH.parents[1]
MODEL = BENCH.parent / "simple1.hddm"
DEFAULT_REFERENCES = {
    "JeffersonLab": BENCH / "references" / "jeffersonlab",
    "rjones30": BENCH / "references" / "rjones30",
}
CHECK_RECORDS = 1025


def run_build(command, **kwargs):
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, **kwargs)
    if result.returncode:
        raise RuntimeError(f"{shlex.join(map(str, command))}\n{result.stdout.rstrip()}")
    return result.stdout


def build_rust_tools(directory):
    workspace = directory / "rust-workspace"
    workspace.mkdir()
    # Cargo may refresh the workspace lockfile when the local package versions change.
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(ROOT / name, workspace / name)
    for name in ("crates", "demo"):
        shutil.copytree(ROOT / name, workspace / name)

    target = directory / "cargo-target"
    cargo_build = ["cargo", "build", "--release", "--manifest-path", workspace / "Cargo.toml",
                   "--target-dir", target]
    run_build([*cargo_build, "-p", "hddm-rs"], cwd=ROOT)

    worker_source = workspace / "crates" / "hddm-bench-worker"
    (worker_source / "src").mkdir(parents=True)
    (worker_source / "Cargo.toml").write_text(
        '[package]\nname = "hddm-bench-worker"\nversion = "0.0.0"\n'
        'edition.workspace = true\npublish = false\n\n[dependencies]\nhddm.workspace = true\n',
        encoding="utf-8",
    )

    return cargo_build, target / "release", worker_source / "src" / "main.rs"


def build_rust_worker(tools, directory, model, source):
    cargo_build, release, main = tools
    generated = directory / "model.rs"
    run_build([release / "hddm-rs", model, "-o", generated])
    shutil.copyfile(source, main)
    run_build([*cargo_build, "-p", "hddm-bench-worker"], cwd=ROOT,
              env={**os.environ, "HDDM_BENCH_MODEL": str(generated)})
    return release / "hddm-bench-worker"


def build_rust(directory):
    return build_rust_worker(build_rust_tools(directory), directory, MODEL, BENCH / "worker.rs")


def build_reference_tools(source, directory, *generators):
    parser_path = Path("src/XParsers.cpp")
    if (source / parser_path).is_file():
        parser = (source / parser_path).read_bytes()
        old_bound = b'snprintf(hex_output + di * 2, 32, "%02x", digest[di]);'
        if old_bound in parser:
            # Each call writes two hex digits and a terminator. Fortified libc
            # rejects the upstream bound of 32 for the tail of the array.
            snapshot = directory / "reference-source"
            ignore = shutil.ignore_patterns(".git", "hddm-bench-*", "hddm-c-interop-*", directory.name)
            shutil.copytree(source, snapshot, ignore=ignore)
            (snapshot / parser_path).write_bytes(parser.replace(
                old_bound, b'snprintf(hex_output + di * 2, 3, "%02x", digest[di]);', 1,
            ))
            source = snapshot
    build = directory / "build"
    run_build(["cmake", "-S", source, "-B", build, "-DCMAKE_BUILD_TYPE=Release",
               "-DBUILD_SHARED_LIBS=OFF", "-DENABLE_ISTREAM_OVER_HTTP=OFF",
               "-DENABLE_ISTREAM_OVER_XROOTD=OFF"])
    run_build(["cmake", "--build", build, "--parallel", "--target", *generators])
    return build


def build_c_worker(source, build, directory, model=MODEL, model_class="a", worker=BENCH / "worker.c"):
    run_build([build / "src" / "hddm-c", model], cwd=directory)
    cc = shlex.split(os.environ.get("CC", "cc"))
    xdr_flags = []
    if sys.platform == "linux":
        xdr_flags = shlex.split(run_build(["pkg-config", "--cflags", "--libs", "libtirpc"]))
    includes = ["-I", directory, "-I", source / "src"]
    c = directory / "c-worker"
    run_build([*cc, "-std=gnu11", "-O3", "-DNDEBUG", *includes, worker,
               directory / f"hddm_{model_class}.c", *xdr_flags, "-o", c])
    return c


def build_cpp_worker(source, build, directory, model=MODEL, model_class="a", worker=BENCH / "worker.cpp",
                     *, optimization="-O3"):
    run_build([build / "src" / "hddm-cpp", model], cwd=directory)
    cxx = shlex.split(os.environ.get("CXX", "c++"))
    includes = ["-I", directory, "-I", source / "src"]
    cpp = directory / "cpp-worker"
    run_build([*cxx, "-std=c++20", optimization, "-DNDEBUG", *includes,
               f'-DHDDM_HEADER="hddm_{model_class}.hpp"', f"-DHDDM_NAMESPACE=hddm_{model_class}",
               "-I", source / "xstream" / "include", worker,
               directory / f"hddm_{model_class}++.cpp", build / "xstream" / "src" / "libxstream.a",
               "-pthread", "-lz", "-lbz2", "-o", cpp])
    return cpp


def build_reference(source, directory):
    build = build_reference_tools(source, directory, "hddm-c", "hddm-cpp")
    return build_c_worker(source, build, directory), build_cpp_worker(source, build, directory)


def expected_read(records):
    cycles, remainder = divmod(records, 1024)
    event_ids = records * (records - 1) // 2
    ticks = cycles * (1024 * 1023 // 2) + remainder * (remainder - 1) // 2
    return f"{records} {event_ids + ticks + records * (90001 + 31)}"


def measure(worker, operation, path, records, status=0):
    args = [str(worker), operation, str(path)]
    if operation == "write":
        args.append(str(records))
        if status:
            args.append(str(status))
    with tempfile.TemporaryFile() as output:
        actions = [(os.POSIX_SPAWN_DUP2, output.fileno(), 1)]
        start = time.perf_counter()
        pid = os.posix_spawn(worker, args, os.environ, file_actions=actions)
        _, status, usage = os.wait4(pid, 0)
        elapsed = time.perf_counter() - start
        if status:
            raise RuntimeError(f"{worker} {operation} exited with {os.waitstatus_to_exitcode(status)}")
        output.seek(0)
        report = output.read().decode().splitlines()
        if sys.platform == "linux":
            if not report or not report[-1].startswith("rss ") or not report[-1][4:].isdigit():
                raise RuntimeError(f"{worker} {operation} did not report its peak RSS")
            rss_mib = int(report.pop()[4:]) / 1024
        else:
            rss_mib = usage.ru_maxrss / 1024**2
        if operation == "read":
            expected = expected_read(records)
            if report != [expected]:
                raise RuntimeError(f"{worker} read returned {report!r}, expected {expected!r}")
    return elapsed, rss_mib


def payload(path):
    with path.open("rb") as stream:
        for line in stream:
            if line.strip() == b"</HDDM>":
                size = path.stat().st_size - stream.tell()
                digest = hashlib.sha256()
                for block in iter(lambda: stream.read(1024**2), b""):
                    digest.update(block)
                return size, digest.digest()
    raise RuntimeError(f"Missing HDDM header terminator in {path}")


def benchmark(workers, directory, records, repeats, status=0):
    small = directory / "check.hddm"
    measure(workers["Rust"], "write", small, CHECK_RECORDS)
    reference_payload = payload(small)
    record_bytes, remainder = divmod(reference_payload[0], CHECK_RECORDS)
    if record_bytes == 0 or remainder:
        raise RuntimeError("Expected a nonempty, fixed-width benchmark payload")

    scratch = directory / "output.hddm"
    write_sizes = {}
    decoded = directory / "decoded.hddm"
    for label, worker in workers.items():
        measure(worker, "write", scratch, CHECK_RECORDS, status)
        if status:
            for reader_label, reader in workers.items():
                report = run_build([reader, "copy", scratch, decoded]).strip()
                if report != str(CHECK_RECORDS) or payload(decoded) != reference_payload:
                    raise RuntimeError(f"{reader_label} decoded different HDDM records from {label}")
        else:
            measure(worker, "read", small, CHECK_RECORDS)
            if payload(scratch) != reference_payload:
                raise RuntimeError(f"{label} wrote different HDDM record bytes")
            write_sizes[label] = scratch.stat().st_size + (records - CHECK_RECORDS) * record_bytes
        scratch.unlink()

    fixture = directory / "input.hddm"
    measure(workers["Rust"], "write", fixture, records, status)
    print(f"\n{records:,} records, 32 hits per record, {repeats} trials per operation", flush=True)
    print(f"{fixture.stat().st_size / 1024**2:.1f} MiB shared read fixture", flush=True)
    print(f"\n{'Implementation':<25} {'Operation':<9} {'Seconds':>10} {'Records/s':>14} "
          f"{'Peak RSS MiB':>14} {'File MiB':>10}",
          flush=True)
    order = list(workers.items())
    for operation in ("read", "write"):
        samples = {label: [] for label in workers}
        path = fixture if operation == "read" else scratch
        for trial in range(repeats + 1):
            for label, worker in order:
                elapsed, rss = measure(worker, operation, path, records, status)
                size = path.stat().st_size
                if operation == "write":
                    if size != write_sizes.setdefault(label, size):
                        raise RuntimeError(f"{label} wrote an unexpected file size")
                    path.unlink()
                if trial > 0:
                    samples[label].append((elapsed, rss, size))
            order = order[1:] + order[:1]
        for label, measurements in samples.items():
            elapsed, rss, size = map(statistics.median, zip(*measurements))
            print(f"{label:<25} {operation:<9} {elapsed:>10.4f} {records / elapsed:>14,.0f} "
                  f"{rss:>14.2f} {size / 1024**2:>10.2f}",
                  flush=True)


def positive_integer(text):
    try:
        number = int(text)
    except ValueError:
        number = 0
    if not 1 <= number <= 2**31 - 1:
        raise argparse.ArgumentTypeError("expected an integer between 1 and 2147483647")
    return number


def main():
    parser = argparse.ArgumentParser(description="Compare generated Rust, C and C++ HDDM file I/O")
    parser.add_argument("--reference", metavar="LABEL=SOURCE", action="append",
                        help="HDDM source checkout to build as C and C++. May be repeated. "
                             "Defaults to the Jefferson Lab and Richard Jones submodules.")
    parser.add_argument("--records", type=positive_integer, default=200_000)
    parser.add_argument("--repeats", type=positive_integer, default=5)
    parser.add_argument("--compression", choices=("none", "zlib", "bzip2"), default="none")
    parser.add_argument("--crc32", action="store_true")
    args = parser.parse_args()
    if sys.platform not in ("darwin", "linux"):
        parser.error("the benchmark requires macOS or Linux")
    references = {}
    for reference in args.reference or []:
        label, separator, value = reference.partition("=")
        source = Path(value).expanduser().resolve()
        if not label or not separator or not value or not (source / "src" / "hddm-c.cpp").is_file():
            parser.error(f"expected LABEL=SOURCE for an HDDM source checkout, got {reference!r}")
        if label in references:
            parser.error(f"duplicate reference label {label!r}")
        references[label] = source
    if not references:
        references = DEFAULT_REFERENCES
        missing = [label for label, source in references.items()
                   if not (source / "src" / "hddm-c.cpp").is_file()]
        if missing:
            parser.error(f"missing benchmark submodules ({', '.join(missing)}). From the repo root, run "
                         "`git submodule update --init -- models/benchmarks/references`")

    status = {"none": 0, "zlib": 0x10, "bzip2": 0x20}[args.compression] | int(args.crc32)
    print(platform.platform(), flush=True)
    print(f"Compression {args.compression}, CRC32 {'on' if args.crc32 else 'off'}", flush=True)
    with tempfile.TemporaryDirectory(prefix="hddm-bench-") as scratch:
        directory = Path(scratch)
        print("Building Rust (release)", flush=True)
        workers = {"Rust": build_rust(directory)}
        for index, (label, source) in enumerate(references.items()):
            revision = subprocess.run(["git", "-C", source, "rev-parse", "HEAD"],
                                      capture_output=True, text=True).stdout.strip()
            native = "C++" if status else "C/C++"
            print(f"Building {label} {native} (release), {revision or source}", flush=True)
            build_dir = directory / f"reference-{index}"
            build_dir.mkdir()
            if status:
                build = build_reference_tools(source, build_dir, "hddm-cpp")
                workers[f"{label} C++"] = build_cpp_worker(source, build, build_dir)
            else:
                workers[f"{label} C"], workers[f"{label} C++"] = build_reference(source, build_dir)
        benchmark(workers, directory, args.records, args.repeats, status)


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, OSError) as error:
        sys.exit(str(error))
