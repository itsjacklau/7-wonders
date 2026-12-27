"""Random requests about the arena, games between small networks, and what the Python server makes of them, for tests/arena.rs.

    python_arena.py FIRST COUNT
"""
import base64
import json
import random
import sys
import tempfile
from array import array
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from seven_wonders import accounts, arena
from seven_wonders import expert as neural

NAMES = [*(f"Net {k}" for k in range(8)), "Deep Blue", "  deep   blue ", "Expert bot", "Zug", "Turm", "x", "Läufer", "a" * 22, "a" * 25, "Bauer!"]
TABLES = [
    "SELECT id, uid, name, digest, hidden, games, rating, active, expert, agent IS NULL, prompt FROM networks ORDER BY id", "SELECT * FROM network_pairs ORDER BY a, b",
    "SELECT * FROM network_kinds ORDER BY id, kind", "SELECT id, replace(expansions, ' ', ''), json_array_length(seats) FROM network_games ORDER BY id", "SELECT * FROM settings",
]
USERS = [dict(id=1, name="Ann", admin=False, avatar=1), dict(id=2, name="Bob", admin=False, avatar=2), dict(id=3, name="Admin", admin=True, avatar=7)]


def network(rng):
    """The file of a network that never learned anything, or something that is not one."""
    mark, inputs, _, outputs = arena.shape()
    hidden = rng.choice([1, 1, 2])
    data = array("i", [mark, inputs, hidden, outputs]).tobytes() + array("f", [rng.gauss(0, 0.3) for _ in range((arena.size(inputs, hidden, outputs) - 16) // 4)]).tobytes()
    odd = rng.randrange(14)
    if odd == 0:
        data = data[:-4]
    if odd == 1:
        data = data[:-4] + array("f", [float("nan")]).tobytes()
    if odd == 2:
        data = array("i", [mark, inputs, rng.choice([0, 600]), outputs]).tobytes() + data[16:]
    if odd == 3:
        data = rng.choice([b"", b"hello", bytes(20), array("i", [mark, 5, 1, outputs]).tobytes()])
    return data


def request(rng, files, known):
    """``known`` are the numbers that exist, without the bots."""
    op = rng.choice(["submit"] * 5 + ["enter"] * 3 + ["withdraw", "withdraw", "renew", "prompt", "name_of", "standings", "standings", "profile", "profile", "matches", "replay", "play", "play", "ranked", "abandoned", "sql", "waiting"])
    if not known and op in ("abandoned", "sql", "ranked"):
        op = "submit"
    q = dict(op=op, user=rng.randrange(3), name=rng.choice(NAMES), id=rng.choice([1, 1, 2, 2, 3, 4, 5, 6, -1, -2, None, "1", 99]), seed=rng.randrange(1000))
    if op == "submit":
        if not files or rng.random() < 0.8:
            files.append(network(rng))
        q["file"] = base64.b64encode(rng.choice(files[-3:])).decode()
    if op in ("enter", "prompt"):
        q["prompt"] = rng.choice(["Play well.", None, "x" * 5000])
    if op == "standings":
        q["compare"] = rng.choice([[], [1, 2, "x", 3, None, 4, 5, 6, 7, 8]])
    if op == "abandoned":
        q["room"] = dict(entry=rng.choice(known), expansions=["base", *rng.choice([[], ["leaders"], neural.MODULES])],
                         players=[dict(bot=False), dict(bot=True, strategy="neural"), *(dict(bot=True, strategy=s) for s in rng.sample(["adaptive", "greedy"], rng.randrange(1, 3)))] + rng.choice([[], [dict(bot=True, strategy="neural", network=rng.choice(known))]]))
    if op == "ranked":
        q["entry"] = rng.choice(known)
    if op == "sql":  # as if many games had been played
        n = rng.choice(known)
        q["sql"] = rng.choice([
            [f"UPDATE networks SET games=games+{rng.choice([9, 40, 400])} WHERE id={n} AND games>0"],
            [f"INSERT OR REPLACE INTO network_pairs VALUES (-1, {n}, 400, {rng.choice([3.5, 150.0, 260.5, 399.0])})", f"UPDATE networks SET games=400, rating={rng.choice([1500.5, 2300.0])} WHERE id={n}",
             f"INSERT OR REPLACE INTO network_kinds VALUES ({n}, 'base', 80, {rng.choice([0, 33.5, 80])})"],
            ["DELETE FROM settings"],
        ])
    return q


def plain(value):
    """Without times."""
    if isinstance(value, dict):
        return {k: plain(v) for k, v in value.items() if k not in ("played", "sent")}
    return [plain(v) for v in value] if isinstance(value, list) else value


def answer(folder, q):
    op, user = q["op"], USERS[q["user"]]
    if op == "play":
        return arena.play_batch(folder, 1, q["seed"])
    if op == "waiting":
        return arena.waiting(folder)
    with accounts.database(folder) as db:
        if op == "submit":
            return arena.submit(db, folder, user, q["name"], base64.b64decode(q["file"]))
        if op == "enter":
            return len(arena.enter(db, user, q["name"], q["prompt"]))
        if op == "renew":
            return len(arena.renew(db, user, q["id"]))
        if op == "withdraw":
            return arena.withdraw(db, folder, user, q["id"])
        if op == "prompt":
            return arena.set_prompt(db, user, q["id"], q["prompt"])
        if op == "name_of":
            return arena.name_of(db, q["id"])
        if op == "standings":
            return arena.standings(db, user, q["compare"])
        if op == "profile":
            return arena.profile(db, user, q["id"])
        if op == "matches":
            return arena.matches(db, 3, q["id"])
        if op == "replay":
            return arena.replay(db, q["id"])
        if op == "ranked":
            return [list(part) for part in arena.ranked_table(db, q["entry"], random.Random(q["seed"]))]
        if op == "abandoned":
            return arena.count_abandoned(db, q["room"])
        if op == "sql":
            for line in q["sql"]:
                db.execute(line)
            return


def play(seed, folder):
    rng = random.Random(f"arena {seed}")
    with accounts.database(folder) as db:
        for user in USERS:
            db.execute("INSERT INTO users (id, name, normalized) VALUES (?,?,?)", (user["id"], user["name"], user["name"].casefold()))
        db.execute("INSERT INTO portraits VALUES (3, 'p1')")
    start = base64.b64encode((folder / "accounts.sqlite").read_bytes()).decode()
    files, steps = [], []
    for _ in range(70):
        with accounts.database(folder) as db:
            known = [n for n, in db.execute("SELECT id FROM networks WHERE id>0 ORDER BY id")]
        q = request(rng, files, known)
        try:
            got = dict(ok=plain(answer(folder, q)))
        except ValueError as e:
            got = dict(refused=str(e))
        steps.append([q, got])
    with accounts.database(folder) as db:
        tables = [[sql, [list(row) for row in db.execute(sql)]] for sql in TABLES]
    return dict(seed=seed, start=start, steps=steps, tables=tables, files=sorted(p.name for p in (folder / "networks").glob("*")))


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        with tempfile.TemporaryDirectory() as folder:
            print(json.dumps(play(seed, Path(folder))))
