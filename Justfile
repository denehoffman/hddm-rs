set positional-arguments := true

default:
    @just --list

# Compare HDDM read/write throughput and peak memory with the C and C++ APIs.
benchmark *args:
    python3 models/benchmarks/run.py "$@"

# Check HDDM file exchange with the original C bindings.
check-c-interop *args:
    python3 -B models/benchmarks/check_interop.py "$@"
