"""Random requests about accounts, the answers of the Python server and what its database then holds, for tests/accounts.rs.

    python_accounts.py FIRST COUNT
"""
import base64
import json
import random
import sqlite3
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from seven_wonders import accounts

NAMES = ["Ann", "ann", "Straße", "STRASSE", "Zoë", "Bob.2", "O_o", "x", "Robo", "Robo 2", "a" * 21, "semi;colon"]
PASSWORDS = ["correct horse", "battery staple", "short", "ünïcödé pass"]
HANDLES = ["", None, "@ann", "ann-lee", "https://www.linkedin.com/in/ann-lee/?x=1", "x.com/ann", "http://twitter.com/Ann_1/", "HTTPS://GitHub.com/ann#top", "instagram.com/a.b", "https://evil.com/ann",
           "ann lee", "github.com/ann/repo", "a" * 40, 5, "  spaced  ", "ſpam", "@", "x.com/ann?a\nb"]
PASS = "AbCdEfGhIjKlMnOpQrStUv-_"
JPEG = base64.b64encode(b"\xff\xd8\xff photo").decode()
# What must be the same afterwards. Secrets and times differ between the two.
TABLES = [
    "SELECT id, name, normalized, agent, length(salt), length(verifier) FROM users ORDER BY id", "SELECT uid, typeof(avatar), length(avatar) FROM portraits ORDER BY uid",
    "SELECT length(key), uid, hex(image) FROM photos ORDER BY uid", "SELECT uid, (expires - seen + 60) / 3600, playing FROM sessions ORDER BY rowid",
    "SELECT id, channel, uid, typeof(uid), body, replace(readers, ' ', '') FROM messages ORDER BY id", "SELECT * FROM links ORDER BY uid, site", "SELECT * FROM guests ORDER BY uid",
    "SELECT * FROM agent_accounts ORDER BY uid", "SELECT * FROM settings ORDER BY key", "SELECT * FROM networks ORDER BY id", "SELECT * FROM network_kinds ORDER BY id, kind",
    "SELECT m.name, c.* FROM sqlite_master m, pragma_table_info(m.name) c WHERE m.type = 'table' ORDER BY m.name, c.cid", "SELECT name, tbl_name FROM sqlite_master WHERE type = 'index' ORDER BY name",
    "PRAGMA user_version",
]


def older(folder, rng):
    """The accounts of a server from before version 6 of the tables."""
    db = sqlite3.connect(folder / "accounts.sqlite")
    db.executescript("""
    CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, normalized TEXT UNIQUE, salt BLOB, verifier BLOB);
    CREATE TABLE messages (id INTEGER PRIMARY KEY, channel TEXT, uid INT, body TEXT, sent INT);
    CREATE TABLE networks (id INTEGER PRIMARY KEY, uid INTEGER, name TEXT, digest TEXT UNIQUE, hidden INT, sent INT,
      games INT NOT NULL DEFAULT 0, rating REAL NOT NULL DEFAULT 2000, active INT NOT NULL DEFAULT 1);
    CREATE TABLE network_games (id INTEGER PRIMARY KEY, played INT, expansions TEXT, seats TEXT, review BLOB);
    INSERT INTO messages (channel, uid, body, sent) VALUES ('', 1, 'from long ago', 5);
    PRAGMA user_version = 5;""")
    for _ in range(40):
        seats = [dict(id=i, place=rng.randrange(1, 5)) for i in rng.sample([-1, -1, -2, -3, 1, 2, 3, 4], rng.randrange(3, 7))]
        db.execute("INSERT INTO network_games (played, expansions, seats) VALUES (0,?,?)", (json.dumps(rng.choice([[], ["leaders"], list("abcdefg")])), json.dumps(seats)))
    db.commit()
    db.close()


def request(rng, sessions):
    op = rng.choice(["register", "register", "login", "login", "logout", "password", "identify", "portrait", "portrait", "rename", "links", "links", "agent", "agents", "account", "link", "link", "unlink", "prompt", "prompt",
                     "seen", "presence", "say", "say", "say", "chat", "chat", "guest", "put", "portraits"])
    q = dict(op=op, by=rng.randrange(len(sessions)) if sessions else None, name=rng.choice(NAMES), password=rng.choice(PASSWORDS[:3] if rng.random() < 0.3 else PASSWORDS[:1]))
    q |= dict(
        register=dict(agent=q["name"].startswith("Robo")), password=dict(current=rng.choice(PASSWORDS[:2])), portrait=rng.choice([dict(avatar=rng.choice([3, 54, 55, -1, "p1", None])), dict(photo=rng.choice([JPEG, "AAAA", "?", 5]))]),
        links=dict(links=rng.choice([{}, 5, {s: rng.choice(HANDLES) for s in accounts.SITES if rng.random() < 0.5}])), agent=dict(agent=rng.random() < 0.3), link=dict(owner=rng.choice([None, "ann", "Robo", "nobody"])),
        prompt=dict(prompt=rng.choice(["Win.\r\nThen rest. ", None, "x" * 4001, f"My pass is {PASS}!", f"a{PASS}", "é" * 4000])), seen=dict(playing=rng.random() < 0.5),
        say=dict(channel=rng.choice(["", "", "ABCDE"]), body=rng.choice(["Hi", "  hello ", "", "x" * 301, None, 7]), guest=rng.random() < 0.2), chat=dict(channel=rng.choice(["", "", "ABCDE"]), limit=rng.choice([1, 3, 60]), everything=rng.random() < 0.3),
        put=dict(value=rng.choice([5, 1798000000, "text"])), portraits=dict(names=rng.sample(NAMES, 3)),
    ).get(op, {})
    if op in ("register", "login") or q["by"] is not None:
        return q
    return request(rng, sessions)


def user_of(db, token):
    user = accounts.identify(db, token)
    return user and accounts.with_portrait(db, user)


def shown(user):
    return user and dict(id=user["id"], name=user["name"], admin=bool(user["admin"]), avatar="photo" if str(user["avatar"]).startswith("p") else user["avatar"])


def answer(db, q, sessions):
    op = q["op"]
    if op in ("register", "login"):
        sessions.append(accounts.sign_in(db, q))
        return shown(user_of(db, sessions[-1]))
    token = sessions[q["by"]]
    if op == "logout":
        db.execute("DELETE FROM sessions WHERE hash=?", (accounts.session_id(token),))
        return
    user = user_of(db, token)
    if op == "identify" or not user:
        return shown(user)
    if op == "password":
        return accounts.change_password(db, user, token, q)
    if op == "portrait":
        choice = accounts.set_portrait(db, user, q)
        return "photo" if str(choice).startswith("p") else choice
    if op == "rename":
        return accounts.rename(db, user, accounts.player_name(q))
    if op == "links":
        accounts.set_links(db, user, q["links"])
        return sorted(accounts.all_links(db).items())
    if op == "agent":
        return accounts.set_agent(db, user, q["agent"])
    if op == "agents":
        return [sorted(accounts.agents(db)), sorted(accounts.agent_owners(db).items())]
    if op == "account":
        found = accounts.agent_account(db, user, q["name"])
        del found["uid"]
        return found
    if op == "link":
        return accounts.link_agent(db, user, q)
    if op == "unlink":
        return accounts.unlink_agent(db, user, q["name"])
    if op == "prompt":
        return accounts.set_agent_prompt(db, user, q["name"], q["prompt"])
    if op == "seen":
        return accounts.presence(db, token, q["playing"], counts=False)
    if op == "presence":
        users = accounts.online(db)
        return dict(online=len(users), playing=sum(users.values()))
    if op == "say":
        who = dict(id="agent:1") if q["guest"] else user
        accounts.chat(db, who, q["channel"], str(q["body"]), limit=0)
        return
    if op == "chat":
        return [[m["name"], m["body"]] for m in accounts.chat(db, user, q["channel"], None, limit=q["limit"], everything=q["everything"])]
    if op == "guest":
        db.execute("INSERT OR REPLACE INTO guests VALUES (?,?)", ("agent:1", q["name"]))
        return
    if op == "put":
        accounts.put(db, "ranks_since", q["value"])
        return accounts.get(db, "ranks_since", 0)
    if op == "portraits":
        return {name: "photo" if str(avatar).startswith("p") else avatar for name, avatar in accounts.portraits(db, q["names"]).items()}
    raise LookupError(op)


def play(seed, folder):
    rng = random.Random(f"accounts {seed}")
    file = folder / "accounts.sqlite"
    if seed % 2:
        older(folder, rng)
    start = base64.b64encode(file.read_bytes()).decode() if file.exists() else None
    with accounts.database(folder) as db:
        db.execute("INSERT INTO networks (id, uid, name, digest, agent) VALUES (9, 1, 'Agent', 'agent 9', ?)", (accounts.session_id(PASS),))
        db.execute("INSERT INTO admins VALUES (2)")
    sessions, steps = [], []
    for _ in range(90):
        q = request(rng, sessions)
        try:
            with accounts.database(folder) as db:
                got = dict(ok=answer(db, q, sessions))
        except ValueError as e:
            got = dict(refused=str(e))
        steps.append([q, got])
    with accounts.database(folder) as db:
        tables = [[sql, [list(row) for row in db.execute(sql)]] for sql in TABLES]
        users = [shown(user_of(db, token)) for token in sessions]
    return dict(seed=seed, start=start, steps=steps, tables=tables, file=base64.b64encode(file.read_bytes()).decode(), sessions=sessions, users=users)


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        with tempfile.TemporaryDirectory() as folder:
            print(json.dumps(play(seed, Path(folder))))
