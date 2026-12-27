"""Finished games and what the Python server says about one player's choices in them, for tests/review.rs.

    python_review.py FIRST COUNT
"""
import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from python_games import MODULES
from seven_wonders import review
from seven_wonders.table import Table


def play(seed):
    review.CHECKED = 8
    rng = random.Random(f"review {seed}")
    n = [3, 4, 5, 6][seed % 4]
    expansions = ["base"] + [m for m in MODULES if rng.random() < 0.5 and (seed % 2 or m == "leaders")]
    variants = [] if {"edifice", "babel", "armada"} & set(expansions) else ["quick"]
    room = dict(seed=seed, log=[], pending={}, phase="playing", expansions=expansions, variants=variants, rules_revision=7, timeouts={}, covered={},
                teams=n in (4, 6) and rng.random() < 0.5, players=[dict(name=f"P{i}", wonder="", side="A", bot=i > 0, strategy="adaptive") for i in range(n)])
    table = Table(room)
    while not table.done:
        table.resolve(room)
        if table.done:
            break
        # Mostly a good player, or every turn would have to be checked.
        action = table.agents[0].act(table.env.observation(0), table.env.options(0))
        options = table.options(0)
        same = [k for k, (a, _) in enumerate(options) if (a.kind, a.card.name) == (action.kind, action.card.name)]
        room["pending"]["0"] = same[0] if same and rng.random() < 0.9 else rng.randrange(len(options))
        if rng.random() < 0.05:
            room["timeouts"][str(len(table.log))] = [0]
            table.timeouts = room["timeouts"]
    hints, reports = review.hints(room, 0), []
    review.CHECKED = 1  # enough to compare, and Python needs seconds for each
    review.study(room, 0, lambda found: reports.append(json.loads(json.dumps(found))))
    return dict(seed=seed, room=room, habits=review.habits(table.review([])), hints=hints, reports=reports)


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        print(json.dumps(play(seed)))
