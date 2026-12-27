"""Publish the last commit to Azure and wait until the site serves it.

Needs Rust, uv and the Azure CLI, signed in with access to the web app.
"""

import argparse
import hashlib
import json
import subprocess
import sys
import tempfile
import time
import zipfile
from datetime import datetime, timedelta, timezone
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-unknown-linux-musl"
PROGRAM = ROOT / f"rust/target/{TARGET}/release/seven-wonders"
GROUP, APP = "your-resource-group", "your-app-name"
SITE = f"https://{APP}.azurewebsites.net/"
SAVES = f"https://{APP}.scm.azurewebsites.net/api/vfs/data/"
FILES = ["seven_wonders", "web", "rust"]
# The web app is set up to start this file. It starts the Rust program from a local disk, where programs may run.
# With the app setting SERVER=python the Python server takes over.
START = """import os, shutil, sys, tempfile

os.chdir(os.path.dirname(os.path.abspath(__file__)))
if os.environ.get("SERVER") == "python":
    from seven_wonders.server import main

    main()
else:
    program = shutil.copy("seven-wonders", tempfile.mkdtemp())
    os.chmod(program, 0o755)
    os.execv(program, [program, *sys.argv[1:]])
"""


def run(*command):
    return subprocess.run(
        command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True
    ).stdout.strip()


def build():
    """Make the program for Linux. Zig, from the package of cargo-zigbuild, is the C compiler for it on any computer."""
    run("rustup", "target", "add", TARGET)
    tool = "uvx --from cargo-zigbuild==0.25.1 cargo-zigbuild zigbuild --locked --release --manifest-path rust/Cargo.toml"
    run(*tool.split(), "--target", TARGET)


def build_id():
    """What /healthz tells about this version, the same as build_id in rust/src/server.rs."""
    total = hashlib.sha256(PROGRAM.read_bytes())
    for name in sorted(run("git", "ls-files", "web").split("\n"), key=lambda name: Path(name).parts):
        path = Path(name)
        if path.name[0] != ".":
            total.update(path.relative_to("web").as_posix().encode() + (ROOT / path).read_bytes())
    return total.hexdigest()[:12]


def games_in_progress():
    """Rooms with a move or Wonder pick in the last half hour. A long turn is still a game."""
    token = run(
        *"az account get-access-token --query accessToken -o tsv --resource".split(),
        "https://management.azure.com",
    )

    def read(name=""):
        request = Request(SAVES + name, headers={"Authorization": "Bearer " + token})
        with urlopen(request, timeout=30) as response:
            return json.load(response)

    recent = datetime.now(timezone.utc) - timedelta(minutes=30)
    rooms = [
        read(f["name"])
        for f in read()
        if f["name"].endswith(".json") and datetime.fromisoformat(f["mtime"]) > recent
    ]
    return sum(r["phase"] in ("setup", "playing") or bool(r.get("deal")) for r in rooms)


def is_live(build):
    try:
        with urlopen(SITE + "healthz", timeout=10) as response:
            health = json.load(response)
        if not isinstance(health, dict) or health.get("status") != "ok" or health.get("build") != build:
            return False
        with urlopen(SITE, timeout=30) as page:
            return f'data-build="{build}"' in page.read().decode()
    except HTTPError as error:
        error.close()
        return False
    except (OSError, ValueError):
        return False


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--interrupt", action="store_true", help="deploy even if a game is being played"
    )
    args = parser.parse_args()
    if run("git", "status", "--porcelain", "--", *FILES):
        sys.exit("Commit your changes first. Only committed files are published.")
    build()
    version = build_id()
    if is_live(version):
        return print(f"{SITE} already runs this version.")
    if not args.interrupt and (games := games_in_progress()):
        sys.exit(
            f"Not deployed: {games} game(s) being played. Publishing restarts the "
            "server, so try again after the game or choose to interrupt it."
        )
    with tempfile.TemporaryDirectory() as folder:
        package = str(Path(folder) / "app.zip")
        run("git", "archive", "--format=zip", "-o", package, "HEAD", "seven_wonders", "web")
        with zipfile.ZipFile(package, "a") as files:
            files.writestr("server.py", START)
            files.write(PROGRAM, "seven-wonders", zipfile.ZIP_DEFLATED)
        # Status tracking can hang long after the site is up, so check the page instead.
        run(
            *f"az webapp deploy -g {GROUP} -n {APP} --type zip --clean true".split(),
            *"--async true --track-status false --only-show-errors -o none".split(),
            *("--src-path", package),
        )
    start = time.monotonic()
    while time.monotonic() - start < 300:
        if is_live(version):
            return print(f"Live after {time.monotonic() - start:.0f}s: {SITE}")
        time.sleep(3)
    sys.exit("Uploaded, but the site is not serving this version after five minutes.")


if __name__ == "__main__":
    main()
