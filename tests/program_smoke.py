"""Play a whole game with a program that was built for download: tests/program_smoke.py PROGRAM

It runs on Mac, Linux and Windows. The program must be in its folder, beside `web`.
"""

import json
import random
import subprocess
import sys
import tempfile
import time
from http.cookiejar import CookieJar
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import HTTPCookieProcessor, ProxyHandler, Request, build_opener

PORT = 47417
URL = f"http://127.0.0.1:{PORT}"
EXPANSIONS = ["leaders", "cities", "wonderpack", "edifice", "promos", "babel", "armada"]
client = build_opener(ProxyHandler({}), HTTPCookieProcessor(CookieJar()))


def send(op, **data):
    request = Request(URL + "/api", json.dumps(dict(op=op, **data)).encode(), {"Origin": URL, "Content-Type": "application/json"})
    with client.open(request, timeout=30) as response:
        result = json.load(response)
    assert not result.get("error") and not result.get("signedOut"), (op, result)
    return result


def start(command, data):
    game = subprocess.Popen([*command, "--port", str(PORT), "--data", str(data)])
    for _ in range(120):
        assert game.poll() is None, "The program stopped."
        try:
            with client.open(URL + "/healthz", timeout=5) as response:
                assert json.load(response)["status"] == "ok"
            return game
        except (URLError, ConnectionError):
            time.sleep(0.5)
    raise AssertionError("The program does not answer.")


def play(expansions):
    """A practice game against two Masters. Returns the room and the slowest answer."""
    view, slowest = send("practice", capacity=3, strategy="search", expansions=expansions), 0
    code = view["code"]
    while view["phase"] != "finished":
        if view["phase"] == "setup":
            view = send("side", code=code, round=view["round"], wonder=view["players"][view["me"]]["wonder"], side=random.choice("AB"))
            continue
        began = time.monotonic()
        view = send("pick", code=code, step=view["step"], round=view["round"], index=random.randrange(len(view["actions"])))
        slowest = max(slowest, time.monotonic() - began)
    return code, slowest


def main(command):
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        data = Path(folder) / "saves of Zoë"
        game = start(command, data)
        try:
            with client.open(URL + "/", timeout=5) as page:
                assert b"<title>7 Wonders" in page.read()
            for outside in ("../THIRD_PARTY_NOTICES.md", "..%5CTHIRD_PARTY_NOTICES.md", "C:%5CWindows%5Cwin.ini", "%5C%5C127.0.0.1%5CC$%5CWindows%5Cwin.ini"):
                try:
                    client.open(f"{URL}/{outside}", timeout=30)
                    raise AssertionError(f"{outside} is open to everyone.")
                except HTTPError as answer:
                    assert answer.code == 404, outside
            send("register", name="SmokeTest", password="only-for-this-test")
            code, first = play([])
            _, second = play(EXPANSIONS)
            for _ in range(240):  # the slow check of the choices runs in a process of its own
                checked = send("costly", code=code)["costly"]
                if checked["done"]:
                    break
                time.sleep(0.5)
            assert checked["done"], checked
        finally:
            game.kill()
            game.wait()
        game = start(command, data)  # everything is still there after a restart
        try:
            assert send("sync", code=code)["phase"] == "finished"
        finally:
            game.kill()
            game.wait()
    print(f"Two whole games played, checked and found again. The slowest answer took {max(first, second):.2f} seconds.")


main(sys.argv[1:])
