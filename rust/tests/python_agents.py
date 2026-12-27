"""Random requests of AI agents and people at their tables, and the answers of the Python server, for tests/agents.rs.

    python_agents.py FIRST COUNT
"""
import base64
import json
import os
import random
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from python_rooms import EXPANSIONS, START, Dice, new_world, restart
from seven_wonders import agents, lobby, rooms

# Not the Master: it looks ahead only in Rust.
LEVELS = [*(level for level in agents.LEVELS if level != "master"), "best"]


def new_table(rng):
    modules = rng.choice([[], [m for m in EXPANSIONS if rng.random() < 0.4], list(EXPANSIONS), "cities, leaders", ["moon"], None])
    q = dict(name=rng.choice(["Claude", "Robo 2", "x", " Zoë "]), players=rng.choice([3, 3, 4, "4", 5, 7, 9]), bots=rng.choice([0, 1, 2, 2, 3, "2", 8]), level=rng.choice(LEVELS), expansions=modules, teams=rng.choice([False, True, "true"]), format=rng.choice(["text", "structured"]))
    if q["teams"] and rng.random() < 0.9:
        q.update(players=rng.choice([4, 6]), expansions=["armada", *rng.choice([[], ["leaders"], ["babel", "edifice"]])])
    return {k: v for k, v in q.items() if k == "name" or rng.random() < 0.8}


def play(seed):
    rng = random.Random(f"agents {seed}")
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        settings = rng.choice([("everyone", "everyone", ""), ("everyone", "everyone", ""), ("1", "1", "")])
        clock = new_world(seed)
        restart(folder, clock, settings)
        dice = lobby.secrets
        dice.token_urlsafe = lambda size: base64.urlsafe_b64encode(dice.rng.getrandbits(8 * size).to_bytes(size, "little")).rstrip(b"=").decode()
        agents.secrets = agents.random = dice
        steps, turns, tokens, words, done = [], {}, {}, {}, set()

        def ask(path, q, get=False, tool=None):
            """``key`` counts the seats, so that both servers can have their own."""
            step = dict(path=path, q=q, now=clock.now, get=get, tool=tool)
            if path == "api":
                sent = dict(q, op="agent") if q["op"] == "agent" else q
                try:
                    answer = rooms.api(sent, tokens.get("host", ""))
                    tokens["host"] = answer.pop("_cookie", tokens.get("host"))
                    words["pass"] = answer.pop("pass", words.get("pass"))
                    answer.pop("arena", None)
                    answer.pop("directoryVersion", None)
                except ValueError as e:
                    answer = dict(refused=str(e))
                step["answer"] = json.loads(json.dumps(answer))
            else:
                key, sent = q.get("key"), dict(q)
                if sent.get("turn") == "now":
                    sent["turn"] = turns.get(key, "?")
                if sent.get("pass") == "own":
                    sent["pass"] = words.get("pass") or "?"
                if tool:
                    sent = dict(jsonrpc="2.0", id=7, method="tools/call", params=dict(name=tool, arguments=sent))
                status, body, kind = agents.respond(rooms, path, sent if get else json.dumps(sent).encode(), "10.0.0.9", "http://here")
                answer = json.loads(body) if body and kind != "text/markdown" else body
                inside = answer
                if tool and "result" in answer and not answer["result"].get("isError"):
                    inside = json.loads(answer["result"]["content"][0]["text"])
                    answer["result"]["content"] = inside
                if isinstance(inside, dict) and "phase" in inside:
                    turns.pop(key, None)
                    if inside["phase"] == "finished":
                        done.add(inside.get("key", key))
                if isinstance(inside, dict) and "turn" in inside:
                    turns[inside.get("key", key)] = inside.pop("turn")
                step.update(status=status, answer=answer)
            steps.append(step)
            return step["answer"]

        ask("api", dict(op="register", name="Host", password="correct horse"))
        ask("api", dict(op="agent", name="Zug"))
        keys = []
        for _ in range(int(os.environ.get("STEPS", 90))):
            clock.now += rng.choice([0.5, 1, 2]) if rng.random() < 0.98 else rng.choice([60, 700, 4000, 90000])
            odd = rng.random()
            tool = rng.random() < 0.2
            if not keys or odd < 0.04:
                what = rng.random()
                if what < 0.6:
                    answer = ask("/mcp" if tool else "/agent/create", new_table(rng), tool="create_game" if tool else None)
                elif what < 0.75:
                    answer = ask("/mcp" if tool else "/agent/ranked", {"pass": rng.choice(["own", "own", "nope"]), "format": rng.choice(["text", "structured"])}, tool="play_ranked" if tool else None)
                else:
                    q = dict(op="create", capacity=rng.choice([3, 4]), mode=rng.choice(["random", "pick", "draft", "choice"]), sides=rng.choice(["free", "A"]), expert=True, choice_count=2, expansions=rng.choice([[], ["leaders", "babel"], ["armada", "cities"]]), password=rng.choice(["", "open"]))
                    code = ask("api", q).get("code")
                    if not code:
                        continue
                    answer = {}
                    for name in rng.sample(["Claude", "Robo", "Zed", "host"], rng.choice([1, 2])):
                        answer = ask("/agent/join", dict(room=rng.choice([code, code.lower(), f"https://x.y/#{code}", f" https://x.y/room/{code}/ "]), name=name, password=rng.choice(["open", "open", ""])))
                        if "key" in answer:
                            keys.append(answer["key"])
                    for _ in range(3):
                        ask("api", dict(op="bot", code=code))
                    ask("api", dict(op="ready", ready=True, code=code))
                    ask("api", dict(op="seat", wonder=rng.choice(["Giza", "Olympia"]), side=None, code=code))
                    ask("api", dict(op="start", code=code))
                    continue
                inside = answer.get("result", {}).get("content", {}) if tool else answer
                if isinstance(inside, dict) and "key" in inside:
                    keys.append(inside["key"])
                    if inside["phase"] == "lobby" and rng.random() < 0.8:
                        for name in ("Bolt", "Nut", "Cog", "Pin", "Gear", "Cam"):
                            other = ask("/agent/join", dict(room=inside["key"][:5], name=name))
                            if "key" in other:
                                keys.append(other["key"])
                continue
            mine = [k for k in keys[-8:] if k in turns and k not in done]  # those who have something to choose
            if not mine and rng.random() < 0.5:
                mine = [k for k in keys[-8:] if k not in done]
            key = rng.choice(mine if mine and rng.random() < 0.9 else keys)
            form = rng.choice(["text", "structured", "structured"])
            if odd < 0.7:
                if (key not in turns or rng.random() < 0.1):
                    ask("/agent/state", dict(key=key, wait=0, format=form), get=rng.random() < 0.5)
                q = dict(key=key, turn="now" if rng.random() < 0.98 else "old", choice=rng.choice([1, 1, 2, 3, 4, "5", 9, 0, "x"][: 9 if rng.random() < 0.2 else 4]), wait=0, format=form)
                ask("/mcp" if tool else "/agent/move", q, tool="make_move" if tool else None)
            elif odd < 0.9:
                view = ask("/agent/state", dict(key=key, wait=0, format=form))
                if odd < 0.8 and view.get("phase") in ("lobby", "setup", "playing"):
                    # The person at the same table goes on.
                    room = json.loads((folder / f"{key[:5]}.json").read_text())
                    host = next((i for i, p in enumerate(room["players"]) if p.get("uid") == 1), None)
                    if host is not None:
                        offer = rooms.draft_offer(room, host)
                        q = rng.choice([dict(op="seat", wonder=(offer or ["Giza"])[0], side=None), dict(op="start")]) if room["phase"] == "lobby" else dict(op="side", round=1, wonder=room["players"][host]["wonder"], side="B") if room["phase"] == "setup" else dict(op="pick", index=0, round=1, step=len(room["log"]))
                        ask("api", dict(q, code=key[:5]))
            else:
                path, q, get = rng.choice([
                    ("/agent/cards", dict(key=key, age=rng.choice([0, 1, "2", 3, 4]), color=rng.choice(["", "green", "purple", "island"]), search=rng.choice(["", "", "coin", "WOOD"])), False), ("/agent/cards", dict(key=key), True),
                    ("/agent/chat", dict(key=key, message=rng.choice(["Hi", "", 5])), False), ("/agent/chat", dict(key=key, message="Psst", team=True), False), ("/agent/leave", dict(key=key), False), ("/agent/state", dict(key=f"{key}x", wait=0), False), ("/agent/state", dict(wait=0), False),
                    ("/agent/dance", {}, False), ("/agent.md", {}, True), ("/mcp", {}, True), ("/mcp", dict(method="ping"), False), ("/mcp", dict(id=1, method="ping"), False), ("/mcp", dict(id="a", method="tools/list"), False), ("/mcp", dict(id=2, method="initialize", params=dict(protocolVersion=rng.choice(["2025-03-26", "1"]))), False),
                    ("/mcp", dict(id=3, method="tools/call", params=dict(name="dance")), False), ("/mcp", dict(id=3, method="ping", params=[1]), False), ("/mcp", dict(id=3), False), ("/mcp", dict(id=4, method="tools/call", params=dict(name="say", arguments=None)), False),
                ])
                ask(path, q, get=get)
    return dict(seed=seed, start=START, settings=settings, steps=steps)


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        print(json.dumps(play(seed)), flush=True)
