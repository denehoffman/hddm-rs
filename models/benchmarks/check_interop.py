#!/usr/bin/env python3
import argparse
from pathlib import Path
import sys
import tempfile

from run import (CHECK_RECORDS, DEFAULT_REFERENCES, build_c_worker, build_reference_tools,
                 build_rust, payload, run_build)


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
        count = run_build([workers[reader], "copy", source, copy]).strip()
        if count != str(records):
            raise RuntimeError(f"{description} {count!r}, expected {records} records")
        if payload(copy) != payload(source):
            raise RuntimeError(f"{description}, but re-encoding changed the record payload")
        print(f"{description} {records} records with matching payloads", flush=True)

    if payload(originals["C"]) != payload(originals["Rust"]):
        raise RuntimeError(f"{fixture}: C and Rust writers produced different record payloads")


def main():
    parser = argparse.ArgumentParser(description="Check HDDM file exchange with generated C bindings")
    parser.add_argument("--reference", type=Path, default=DEFAULT_REFERENCES["JeffersonLab"],
                        help="Upstream HDDM checkout, defaulting to the pinned Jefferson Lab submodule")
    source = parser.parse_args().reference.expanduser().resolve()
    if sys.platform not in ("darwin", "linux"):
        parser.error("these checks require macOS or Linux")
    if not (source / "src" / "hddm-c.cpp").is_file():
        parser.error(f"missing HDDM source at {source}. From the repo root, run "
                     "`git submodule update --init -- models/benchmarks/references/jeffersonlab`")

    with tempfile.TemporaryDirectory(prefix="hddm-c-interop-") as scratch:
        directory = Path(scratch)
        print("Building Rust bindings and the upstream C generator", flush=True)
        build = build_reference_tools(source, directory, "hddm-c")
        c = build_c_worker(source, build, directory)
        rust = build_rust(directory)
        check_exchange(directory, c, rust, "simple1-empty", 0, "write-empty")
        check_exchange(directory, c, rust, "simple1-sparse", 3, "write-sparse")
        check_exchange(directory, c, rust, "simple1-nested", CHECK_RECORDS, "write")


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, OSError) as error:
        sys.exit(str(error))
