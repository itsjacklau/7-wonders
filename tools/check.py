"""Run every test on this computer, several at once, and say which failed.

Needs Node, a C compiler, Rust and uv besides Python 3.11 or later.
"""
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COMMANDS = [
    "cargo test --locked --no-fail-fast --manifest-path rust/Cargo.toml",
    "node tests/cards.mjs",
    "node tests/replay.mjs",
    "make -C training check",
    "uvx --from actionlint-py==1.7.7.23 actionlint",  # a workflow with a mistake never starts
]


def passes(command):
    start = time.monotonic()
    done = subprocess.run(command.split(), cwd=ROOT, env=dict(os.environ, PYTHON=sys.executable),
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    print(f"{'FAILED' if done.returncode else 'ok':7}{time.monotonic() - start:4.0f} s  {command}", flush=True)
    if done.returncode:
        print(done.stdout[-8000:], flush=True)
    return done.returncode == 0


def main():
    with ThreadPoolExecutor() as pool:
        results = [*pool.map(passes, COMMANDS)]
    print(f"{sum(results)} of {len(results)} passed")
    sys.exit(not all(results))


if __name__ == "__main__":
    main()
