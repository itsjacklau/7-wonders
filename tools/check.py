"""Run every test on this computer, several at once, and say which failed. It takes about five minutes.

Needs Node, a C compiler, Rust and uv besides Python 3.12 or later.
"""
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PYTHON = [sys.executable, "-S"]
PARTS = 4  # of the longest file


def commands():
    tests = ROOT / "tests"
    for path in sorted(tests.glob("test_*.py")):
        if path.name != "test_game.py":
            yield [*PYTHON, "-m", "unittest", path.stem]
    names, group = [], None
    for found in re.finditer(r"^class (\w+)|^    def (test_\w+)", (tests / "test_game.py").read_text(), re.M):
        group = found[1] or group
        if found[2]:
            names.append(f"test_game.{group}.{found[2]}")
    for k in range(PARTS):
        yield [*PYTHON, "-m", "unittest", *names[k::PARTS]]
    yield [*PYTHON, "tests/playthroughs.py"]
    yield ["node", "tests/cards.mjs"]
    yield ["node", "tests/replay.mjs"]
    yield ["make", "-C", "training", "check"]
    yield ["uvx", "--from", "actionlint-py==1.7.7.23", "actionlint"]  # a workflow with a mistake never starts


# These two use several processors themselves, so they run alone.
LONG = [
    [*PYTHON, "tests/settings.py"],
    ["cargo", "test", "--locked", "--release", "--manifest-path", "rust/Cargo.toml"],
]


def passes(command):
    start = time.monotonic()
    done = subprocess.run(command, cwd=ROOT, env=dict(os.environ, PYTHON=sys.executable, PYTHONPATH=str(ROOT / "tests")),
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    name = " ".join(command[1 if command[0] == sys.executable else 0:])
    print(f"{'FAILED' if done.returncode else 'ok':7}{time.monotonic() - start:4.0f} s  {name[:90]}", flush=True)
    if done.returncode:
        print(done.stdout[-4000:], flush=True)
    return done.returncode == 0


def main():
    with ThreadPoolExecutor(max(2, (os.cpu_count() or 2) * 6 // 10)) as pool:
        results = [*pool.map(passes, commands())]
    results += map(passes, LONG)
    print(f"{sum(results)} of {len(results)} passed")
    sys.exit(not all(results))


if __name__ == "__main__":
    main()
