"""Random requests of several people in several rooms, the answers of the Python server and what it saves, for tests/rooms.rs.

Both servers get the same clock and the same random numbers. python_rooms.py FIRST COUNT
"""
import json
import os
import random
import secrets
import sys
import tempfile
import time
import traceback
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from seven_wonders import accounts, lobby, rooms
from seven_wonders.engine.rules.game import Game
from seven_wonders.table import EXPANSIONS

# Python remembers purchases without the order of the resources, so what it lists first would depend on earlier requests.
remembered = Game._payment_key
Game._payment_key = lambda self, kind, i, cost, waivers: (remembered(self, kind, i, cost, waivers), *cost.resources)

START = 1_800_000_000.0
NAMES = ["Ann", "Bob", "Zoë", "Straße", "Robo"]
LEVELS = ["random", "greedy", "adaptive", "neural", "warlord", "merchant", "scholar", "best"]
POLLS = ["directory", "directory", "played", "arena", "portraits", "agent_account"]


class Dice:
    """Stands in for the module ``secrets``."""

    def __init__(self, rng):
        self.rng, self.choice, self.randbits = rng, rng.choice, rng.getrandbits
        self.compare_digest = secrets.compare_digest

    def SystemRandom(self):
        return self.rng

    def token_hex(self, size):
        return f"{self.rng.getrandbits(8 * size):0{2 * size}x}"


def new_world(seed):
    """An own clock and own random numbers."""
    clock, rng = SimpleNamespace(now=START, sleep=time.sleep, monotonic=time.monotonic), random.Random(seed)
    clock.time = lambda: clock.now
    rooms.time = clock
    lobby.secrets, rooms.secrets = Dice(rng), Dice(rng)
    rooms.secrets.token_hex = secrets.token_hex  # the lobby's version, which nobody compares
    return clock


def restart(folder, clock, settings):
    """A server that knows only its settings."""
    rooms.DATA, rooms.STARTED = folder, clock.now
    rooms.EXPERT_BOT, rooms.COACH, rooms.OWNER = settings
    for memory in (rooms.games, rooms.attempts, rooms.versions, rooms.saved_rooms, rooms.seen, rooms.watchers):
        memory.clear()
    rooms.rating_changes.cache_clear()
    rooms.accounts_changed()
    while not rooms.thoughts.empty():
        rooms.thoughts.get()


def options(rng):
    """The create form."""
    plain = rng.random() < 0.6
    q = dict(
        title=rng.choice(["", "Tuesday"]), ranked=rng.choice([False, False, "base", "all"]), capacity=rng.choice([3, 3, 3, 4, 5, 7]), mode=rng.choice(["random", "random", "pick", "draft", "choice"]),
        sides=rng.choice(["free", "free", "A", "B"]), pace=rng.choice(["off", "off", "blitz", "normal", "days"]), seating=rng.choice(["random", "fixed"]), expert=True, bonus=True,
        teams=rng.random() < 0.2, choice_count=rng.choice([2, 3]), expansions=[] if plain else [e for e in EXPANSIONS if rng.random() < 0.3],
        variants=[] if plain else [v for v in ("quick", "ambitions", "decrees", "siege") if rng.random() < 0.25], password=rng.choice(["", "", "", "open"]),
    )
    if q["teams"] and rng.random() < 0.9:
        q.update(capacity=rng.choice([4, 4, 6]), expansions=["armada"])
    return {k: v for k, v in q.items() if k in ("expert", "capacity") or rng.random() < 0.8}


def member(room, uid):
    return next((i for i, p in enumerate(room["players"]) if p.get("uid") == uid), None)


def in_room(rng, code, room, users):
    """Something that fits the room, by someone who can do it."""
    phase, people = room["phase"], room["players"]
    seated = [k for k, uid in enumerate(users) if member(room, uid) is not None]
    others = [k for k in range(len(users)) if k not in seated]
    if not seated:
        return rng.randrange(len(users)), dict(op=rng.choice(["join", "watch"]), code=code)
    by = rng.choice(seated)
    me = member(room, users[by])
    host = next((k for k in seated if member(room, users[k]) == 0), by)
    if phase == "lobby" and not room.get("deal"):
        if others and rng.random() < 0.4:
            return rng.choice(others), dict(op="join", code=code, password="open")
        j = rng.randrange(len(people))
        seat = dict(seat=j, name=people[j]["name"])
        names = [*rooms.offered_boards(room, people[me], rooms.lobby_boards(tuple(room["expansions"]))), ""]
        return rng.choice([
            (host, dict(op="bot")), (host, dict(op="bot")), (host, dict(op="start")), (host, dict(op="start")), (host, dict(op="shuffle")), (host, dict(op="up", **seat)), (host, dict(op="remove", **seat)),
            (host, dict(op="strategy", strategy=rng.choice(LEVELS), **seat)), (host, dict(options(rng), op="settings", unlock=rng.random() < 0.3)),
            *[(by, dict(op="ready", ready=rng.random() < 0.9))] * 3, *[(by, dict(op="seat", wonder=rng.choice(names), side=rng.choice([None, None, "A", "B"])))] * 3,
        ])
    if phase == "lobby":
        for k in seated:
            offer = rooms.draft_offer(room, member(room, users[k]))
            if offer:
                return k, dict(op="seat", wonder=rng.choice(offer), side=None)
    if phase == "setup":
        return by, dict(op="side", round=room["round"], wonder=people[me]["wonder"], side=rng.choice("AB"))
    if phase == "playing":
        table = rooms.live_table(code, room)
        ready = [k for k in seated if member(room, users[k]) in table.env.acting]
        if ready:
            by = rng.choice(ready)
            most = len(table.options(member(room, users[by])))
            what = dict(op="undo") if rng.random() < 0.05 else dict(op="pick", index=rng.randrange(most) if rng.random() < 0.98 else most)
            return by, dict(what, round=room["round"], step=len(room["log"]))
    if phase == "finished":
        number = rng.choice([room["round"], room["round"], 1, 2])
        moves = [k for k, step in enumerate(room["log"]) if str(me) in step["moves"]] or [0]
        return rng.choice([(host, dict(op="rematch")), *[(by, dict(op=op, round=number)) for op in ("review", "report", "report", "hints")], (by, dict(op="branch", round=number, step=rng.choice(moves)))])
    return by, dict(op="sync")


def anything(rng, room, by):
    """Something that can come at a bad moment."""
    j = rng.randrange(len(room["players"]))
    return rng.choice([
        dict(op="sync"), dict(op="sync"), *[dict(op="react", symbol=rng.choice("👏🔥🏆x"))] * 3, *[dict(op="ping", seat=rng.choice([j, j, -1, 5]))] * 4, dict(op="leave"), dict(op="leave"), dict(op="inspect"),
        dict(op="watch", seat=rng.choice([0, 1, 2, 9, None]), password=rng.choice(["open", "", "wrong"])), dict(op="join", password=rng.choice(["open", "wrong"])), dict(op="chat", message=rng.choice([None, "Hi", "Well played"]), team=rng.random() < 0.3),
        *([dict(op="close"), dict(op="reopen"), dict(op="restore", created=room.get("created"), version=room["version"])] if by == 1 else []), dict(op="close"), *[dict(op="strategy", strategy=rng.choice(LEVELS), seat=k, name=p["name"]) for k, p in enumerate(room["players"]) if p["bot"]][:1], dict(op="report", round=1), dict(op="review", round=rng.choice([1, 2, None, "1"])), dict(op="hints"), dict(op="delete", confirm=rng.choice(["DELETE", "DELETE", "no"]), created=room.get("created"), version=room["version"]),
        dict(op="restore", created=room.get("created"), version=room["version"]), dict(op="remove", seat=j, name="Nobody"), dict(op="settings"), dict(op="dance"), dict(op="branch", step=rng.randrange(20)), dict(op="pick", index=0, round=1, step=0),
        *[dict(op="undo", round=room["round"], step=len(room.get("log", [])))] * 4, dict(op="rematch"), dict(op="side", side="A", round=1), dict(op="seat", wonder=rng.choice([p["wonder"] for p in room["players"]] + ["Giza"]), side=None), dict(op="bot"), dict(op="ready", ready=True), dict(op="start"), dict(op="sync", code="ABCDE"), dict(op="sync", code="x"),
    ])


def elsewhere(rng, by):
    """Something without a room."""
    name = rng.choice([NAMES[by], NAMES[by], f"{NAMES[by]} {rng.randrange(3)}", rng.choice(NAMES).upper()])
    return rng.choice([
        *[dict(op=op, names=NAMES[:3], name="Robo", compare=[]) for op in POLLS],
        dict(op="profile", name=name, avatar=rng.randrange(55), links=rng.choice([{}, dict(github="ann")]), **({"agent": True} if by == 4 else {})), dict(op="ranks", undo=rng.random() < 0.5), dict(op="chat", message="Anyone?", latest=rng.random() < 0.3),
        dict(op="agent_prompt", name="Robo", prompt="Win."), dict(op="agent_prompt", id=1, prompt="Win."), dict(op="agent", name=rng.choice(["Zug", "Turm"])), dict(op="network", id=rng.choice([-1, 1])),
        dict(op="unlink_agent", name="Robo"), dict(op="logout"), dict(op="tick"), dict(op="tick"), dict(op="directory", clientProtocol=1), dict(op="directory", **{"as": "Nobody"}), dict(op="think"), dict(op="think"), dict(op="restart"),
    ])


def play(seed):
    rng = random.Random(f"rooms {seed}")
    steps, tokens, versions = [], {}, {}
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        settings = rng.choice([("everyone", "everyone", ""), ("everyone", "everyone", "2"), ("1,3", "2", "1"), ("everyone", "4", "")])
        clock = new_world(seed)
        restart(folder, clock, settings)
        times = {}

        def changed():
            """Every saved file that is new, different or gone. Its time is that of the clock."""
            found, now = {}, {}
            for path in [*folder.glob("*.json"), *folder.glob("reviews/*.json")]:
                info = path.stat()
                now[path] = (info.st_ino, info.st_mtime_ns)
                if times.get(path) != now[path]:
                    os.utime(path, (clock.now, clock.now))
                    now[path] = (info.st_ino, path.stat().st_mtime_ns)
                    found[path.relative_to(folder).as_posix()] = json.loads(path.read_text())
            found.update({path.relative_to(folder).as_posix(): None for path in times if path not in now})
            times.clear()
            times.update(now)
            return found

        def ask(by, q):
            step = dict(by=by, q=q, now=clock.now)
            try:
                if q["op"] == "tick":
                    rooms.close_empty_rooms()
                    rooms.erase_old_rooms()
                    answer = None
                elif q["op"] == "think":
                    for code in list(rooms.games):
                        rooms.think(code, True)
                    answer = None
                elif q["op"] == "restart":
                    restart(folder, clock, settings)
                    answer = None
                elif q["op"] == "admin":
                    with accounts.database(folder) as db:
                        db.execute("INSERT OR IGNORE INTO admins VALUES (?)", (q["id"],))
                    answer = None
                elif by >= len(NAMES):
                    user = dict(id=f"guest{by}", name=f"Guest {by}", avatar=by, admin=False, agent=True)
                    code = rooms.new_code() if q["op"] in ("create", "practice") else rooms.room_code(q)
                    with rooms.at_table(code):
                        answer = rooms.room_action(dict(q, code=code), user)
                else:
                    known = dict(q, directoryVersion=versions.get(by)) if q["op"] == "directory" else q
                    answer = rooms.api(known, tokens.get(by, ""))
                    tokens[by] = answer.pop("_cookie", tokens.get(by, ""))
                    versions[by] = answer.pop("directoryVersion", versions.get(by))
            except ValueError as e:
                answer = dict(refused=str(e))
            except Exception:
                answer = dict(broken=traceback.format_exc()[-600:])
            step.update(answer=json.loads(json.dumps(answer)), files=changed())
            steps.append(step)
            return step["answer"]

        for by, name in enumerate(NAMES):
            ask(by, dict(op="register", name=name, password="correct horse", agent=name == "Robo"))
        ask(1, dict(op="admin", id=2))
        users = [*range(1, len(NAMES) + 1), "guest5", "guest6"]
        code = None
        for _ in range(int(os.environ.get("STEPS", 160))):
            clock.now += rng.choice([0.25, 0.5, 1, 1, 2, 3]) if rng.random() < 0.97 else rng.choice([12, 40, 190, 650, 4000, 90000, 31 * 86400])
            saved = [path.stem for path in sorted(folder.glob("*.json"))]
            if code not in saved or rng.random() < 0.03:
                code = rng.choice([None, *saved])
            if code is None or len(saved) < 5 and rng.random() < 0.02:
                by = rng.choice([0, 0, 1, 2, 5])
                q = dict(options(rng), op="create") if rng.random() < 0.6 else dict(op="practice", capacity=rng.choice([3, 3, 4]), strategy=rng.choice(LEVELS), expansions=rng.choice([[], [], ["leaders"], ["cities", "leaders"]]), variants=rng.choice([[], [], ["decrees"]]))
                if q["op"] == "create" and rng.random() < 0.4:
                    q.update(bots=rng.randrange(1, 4), strategy=rng.choice(LEVELS))
                code = ask(by, q).get("code")
                if code and q["op"] == "create" and rng.random() < 0.6:  # a table with more people than bots
                    for other in rng.sample([k for k in range(len(users)) if k != by], 2):
                        ask(other, dict(op="join", code=code, password=q.get("password", "")))
                continue
            room = json.loads((folder / f"{code}.json").read_text())
            kind = rng.random()
            if "deleted_at" in room or room["phase"] == "closed":
                kind = 0.8
                if rng.random() < 0.3:
                    code = None
                    continue
            if kind < 0.72:
                by, q = in_room(rng, code, room, users)
            elif kind < 0.9:
                seated = [k for k, uid in enumerate(users) if member(room, uid) is not None]
                by = rng.choice(seated) if seated and rng.random() < 0.7 else rng.choice([1, 1, rng.randrange(len(users))])
                q = anything(rng, room, by)
            else:
                by = rng.randrange(len(NAMES))
                q = elsewhere(rng, by)
            if kind < 0.9:
                q.setdefault("code", code)
            if q["op"] == "sync" and rng.random() < 0.6:
                q["version"] = room["version"] - rng.choice([0, 0, 1])
            if by >= len(NAMES) and q["op"] in ("chat", "close", "reopen", "delete", "restore", "branch"):
                continue
            answer = ask(by, q)
            if q["op"] == "branch" and "code" in answer:
                code = answer["code"]
            if q["op"] == "logout":
                ask(by, dict(op="login", name=NAMES[by], password="wrong horse"))
                with accounts.database(folder) as db:
                    name = db.execute("SELECT name FROM users WHERE id=?", (by + 1,)).fetchone()[0]
                ask(by, dict(op="login", name=name, password="correct horse"))
    return dict(seed=seed, start=START, settings=settings, steps=steps)


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        print(json.dumps(play(seed)), flush=True)
