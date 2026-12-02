set positional-arguments := true

default:
    @just --list

# Compare HDDM read/write throughput and peak memory with the C and C++ APIs.
benchmark *args:
    python3 models/benchmarks/run.py "$@"
