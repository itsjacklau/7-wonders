"""A server of its own for each test, and what a browser sends to it."""
import json
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock
from urllib.request import Request, urlopen

from seven_wonders import accounts, rooms, server


class Family(unittest.TestCase):
    quick_passwords = True  # The real check is slow on purpose, which says nothing about the rules.

    def setUp(self):
        if self.quick_passwords:
            quick = mock.patch.object(accounts, "verifier", lambda password, salt: salt + password.encode())
            quick.start()
            self.addCleanup(quick.stop)
        self.tmp = tempfile.TemporaryDirectory()
        self.prev = rooms.DATA
        rooms.DATA = Path(self.tmp.name)
        self.http = server.Server(("127.0.0.1", 0), server.Handler)
        self.url = f"http://127.0.0.1:{self.http.server_port}"
        self.thread = threading.Thread(target=self.http.serve_forever, daemon=True)
        self.thread.start()

    def tearDown(self):
        self.http.shutdown()
        self.thread.join()
        self.http.server_close()
        rooms.DATA = self.prev
        rooms.games.clear()
        rooms.attempts.clear()
        rooms.seen.clear()
        self.tmp.cleanup()

    def send(self, op, token="", headers={}, **data):
        if op in ("create", "settings"):
            # These tests name seats by number.
            data.setdefault("seating", "fixed")
        body = json.dumps(dict(dict(op=op, code=getattr(self, "code", "")), **data)).encode()
        req = Request(
            self.url + "/api",
            data=body,
            headers={"Content-Type": "application/json", "Cookie": token, **headers},
        )
        with urlopen(req, timeout=5) as response:
            result = json.load(response)
            if response.headers.get("Set-Cookie"):
                result["cookie"] = response.headers["Set-Cookie"].split(";")[0]
            return result

    def register(self, name, admin=False):
        key = self.send("register", name=name, password="test-only")["cookie"]
        if admin:
            with accounts.database(rooms.DATA) as db:
                db.execute("INSERT INTO admins SELECT id FROM users WHERE name=?", (name,))
        return key
