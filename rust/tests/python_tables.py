"""Rooms where bots play, people leave and clocks run out, and how the Python server plays them on, for tests/tables.rs.

    python_tables.py FIRST COUNT
"""
import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from python_games import MODULES
from seven_wonders.table import Table, deserted, past_points

LEVELS = ["random", "greedy", "adaptive", "warlord", "merchant", "scholar", "neural"]


def play(seed):
    rng = random.Random(f"table {seed}")
    n = 3 + seed % 5
    expansions = ["base"] + [m for m in MODULES if rng.random() < 0.5]
    people = rng.sample(range(n), rng.choice([0, 1, 1, 2]))
    players = [dict(name=f"P{i}", wonder="", side="A", bot=i not in people, strategy=rng.choice(LEVELS[:-1] if i in people else LEVELS)) for i in range(n)]
    room = dict(seed=seed, log=[], pending={}, phase="playing", expansions=expansions, rules_revision=7, timeouts={}, judged={},
                teams=n in (4, 6) and rng.random() < 0.5, players=players)
    if people and rng.random() < 0.3:
        players[people[0]]["agent"] = True
    start, turns = json.loads(json.dumps(room)), []
    table = Table(room)
    table.resolve(room)
    while not table.done:
        # A person leaves or comes back now and then.
        for i in people:
            if rng.random() < 0.1:
                players[i]["away"] = "" if players[i].get("away") else rng.choice(["left", "offline"])
        ahead = rng.randrange(4)
        while ahead and table.think_ahead(True):
            ahead -= 1
        for i in table.env.acting:
            if i in people and not players[i].get("away"):
                room["pending"][str(i)] = rng.randrange(len(table.options(i)))
                if rng.random() < 0.1:
                    room["pending"][str(i)] = table.on_timeout(i)
                    room["timeouts"].setdefault(str(len(table.log)), []).append(i)
                    table.timeouts = room["timeouts"]
        if deserted(room):
            for i in people:
                players[i]["away"] = False
            continue
        turns.append(dict(away=[p.get("away") for p in players], pending=dict(room["pending"]), timeouts=json.loads(json.dumps(room["timeouts"]))))
        table.resolve(room)
        turns[-1]["steps"] = len(table.log)
    review = json.loads(json.dumps(table.review([])))
    known = not {"babel", "armada"} & set(expansions)
    return dict(seed=seed, start=start, turns=turns, log=room["log"], covered=room["covered"], judged=room["judged"], phase=room["phase"],
                review=review, past=past_points(review) if known else "unknown")


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        print(json.dumps(play(seed)))
