"""What someone could try against a server: requests that hide another one, guessing, flooding and lying about their address."""
import json
import socket
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock
from urllib.request import Request, urlopen

from seven_wonders import accounts, rooms, server


class Security(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.was, rooms.DATA = rooms.DATA, Path(self.folder.name)
        self.http = server.Server(("127.0.0.1", 0), server.Handler)
        self.port = self.http.server_port
        threading.Thread(target=self.http.serve_forever, daemon=True).start()

    def tearDown(self):
        self.http.shutdown()
        self.http.server_close()
        rooms.DATA = self.was
        for kept in (rooms.games, rooms.attempts, rooms.seen):
            kept.clear()
        self.folder.cleanup()

    def send(self, op, token="", headers={}, **data):
        request = Request(f"http://127.0.0.1:{self.port}/api", json.dumps(dict(op=op, **data)).encode(),
                          {"Content-Type": "application/json", "Cookie": token, **headers})
        with urlopen(request, timeout=5) as response:
            result = json.load(response)
            if cookie := response.headers.get("Set-Cookie"):
                result["cookie"] = cookie.split(";")[0]
            return result

    def register(self, name):
        return self.send("register", name=name, password="test-only")["cookie"]

    def raw(self, text, seconds=1):
        """Everything the server answers to these bytes."""
        with socket.create_connection(("127.0.0.1", self.port), timeout=seconds) as link:
            link.sendall(text.encode())
            answer = b""
            try:
                while block := link.recv(65536):
                    answer += block
            except TimeoutError:
                pass
            return answer.decode("latin-1")

    def test_a_request_cannot_hide_another_one(self):
        hidden = "GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n"
        for start in (
            f"GET /robots.txt HTTP/1.1\r\nHost: x\r\nContent-Length: {len(hidden)}\r\n\r\n",
            f"HEAD /robots.txt HTTP/1.1\r\nHost: x\r\nContent-Length: {len(hidden)}\r\n\r\n",
            "POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n",
            f"POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nContent-Length: {len(hidden)}\r\n\r\n",
            "POST /api HTTP/1.1\r\nHost: x\r\nContent-Length: +4\r\n\r\n",
        ):
            answer = self.raw(start + hidden)
            self.assertEqual(answer.count("HTTP/1.1 "), 1, start)
            self.assertIn(" 400 ", answer.splitlines()[0], start)
        plain = "GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n"
        self.assertEqual(self.raw(plain + plain).count("HTTP/1.1 200"), 2)  # one after the other is fine

    def test_a_password_cannot_be_guessed(self):
        host, guest, other = (self.register(name) for name in ("Host", "Guest", "Other"))
        code = self.send("create", host, capacity=3, password="secret")["code"]
        for op in ("join", "watch") * 5:
            self.assertIn("Incorrect", self.send(op, guest, code=code, password="wrong")["error"])
        self.assertIn("Too many wrong", self.send("join", guest, code=code, password="secret")["error"])
        self.assertEqual(self.send("join", other, code=code, password="secret")["me"], 1)

    def test_nobody_can_lie_about_their_address(self):
        call = mock.Mock(spec=server.Handler, headers={"X-Forwarded-For": "1.1.1.1, 203.0.113.9:4000", "Host": "x"})
        for azure, peer, found in ((False, "192.168.1.7", "192.168.1.7"), (False, "127.0.0.1", "203.0.113.9"), (True, "169.254.1.1", "203.0.113.9")):
            call.client_address = peer, 1
            with mock.patch.object(server, "ON_AZURE", azure):
                self.assertEqual(server.Handler.address(call)[0], found)
        call.client_address = "127.0.0.1", 1
        for sent, found in (("[fd7a::1]:80", "fd7a::1"), ("fd7a::1", "fd7a::1"), ("100.64.0.1", "100.64.0.1"), ("", "")):
            call.headers["X-Forwarded-For"] = sent
            self.assertEqual(server.Handler.address(call)[0], found)

    def test_one_account_cannot_flood_the_server(self):
        token = self.register("Host")
        with rooms.accounts.database(rooms.DATA) as db:
            uid = db.execute("SELECT id FROM users").fetchone()[0]
        rooms.attempts[f"rooms {uid}"] = [time.time()] * 40
        for op in ("create", "practice", "branch"):
            self.assertIn("a lot of games", self.send(op, token, capacity=3)["error"])
        rooms.attempts[f"chat {uid}"] = [time.time()] * 100
        self.assertIn("a lot of messages", self.send("chat", token, message="Hi")["error"])
        self.assertEqual(self.send("chat", token)["messages"], [])  # reading goes on

    def test_the_lobby_chat_does_not_grow_forever(self):
        self.register("Host")
        with accounts.database(rooms.DATA) as db:
            user = db.execute("SELECT * FROM users").fetchone()
            db.executemany("INSERT INTO messages(channel,uid,body,sent) VALUES('',?,?,0)", [(user["id"], str(i)) for i in range(5010)])
            accounts.chat(db, user, "", "last")
            self.assertEqual(db.execute("SELECT count(*) FROM messages").fetchone()[0], 5000)

    def test_an_upload_without_an_account_is_not_read(self):
        start = f"POST /api/network?name=x HTTP/1.1\r\nHost: x\r\nContent-Type: application/octet-stream\r\nContent-Length: {server.arena.largest()}\r\n\r\n"
        begun = time.monotonic()
        answer = self.raw(start, seconds=5)
        self.assertIn("signedOut", answer)
        self.assertLess(time.monotonic() - begun, 4)  # it did not wait for the file

    def test_a_body_that_stops_halfway_is_let_go(self):
        with mock.patch.object(server, "BODY_TIME", 0.3):
            begun = time.monotonic()
            self.raw("POST /api HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 500\r\n\r\n{", seconds=5)
            self.assertLess(time.monotonic() - begun, 4)

    def test_every_answer_has_the_security_headers(self):
        with urlopen(Request(f"http://127.0.0.1:{self.port}/", headers={"X-Forwarded-Proto": "https"}), timeout=5) as response:
            for name in ("Strict-Transport-Security", "Content-Security-Policy", "Permissions-Policy", "X-Content-Type-Options"):
                self.assertIn(name, response.headers)
            self.assertNotIn("Python", response.headers["Server"])
        with urlopen(f"http://127.0.0.1:{self.port}/", timeout=5) as response:
            self.assertNotIn("Strict-Transport-Security", response.headers)  # plain HTTP at home

    def test_the_seed_of_a_game_is_too_long_to_guess(self):
        code = self.send("practice", self.register("Host"), capacity=3)["code"]
        self.assertGreater(json.loads((rooms.DATA / f"{code}.json").read_text())["seed"], 1 << 90)


if __name__ == "__main__":
    unittest.main()
