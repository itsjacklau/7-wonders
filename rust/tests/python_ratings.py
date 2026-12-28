"""Random rooms with finished games, and what the Python server makes of them, for tests/ratings.rs.

    python_ratings.py FIRST COUNT
"""
import copy
import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from seven_wonders import ratings
from seven_wonders.arena import bot_rating
from seven_wonders.table import EXPANSIONS

LEVELS = ["random", "greedy", "adaptive", "warlord", "merchant", "scholar", "neural", "search"]
START = 1798221600  # the evening before the first Expert


def some(rng):
    return rng.choice([[], list(EXPANSIONS), [e for e in EXPANSIONS if rng.random() < 0.5]])


def score(rng, team):
    p = dict(name=rng.choice(["Ann", "Bob", "Cleo"]), uid=rng.choice([None, 1, 2, 3, 4, 5]), vp=rng.randrange(20, 110), won=rng.random() < 0.4)
    if p["uid"] is None and rng.random() < 0.8:
        p.update(name=rng.choice(ratings.BOT_NAMES), strategy=rng.choice(LEVELS))
    more = dict(coins=rng.randrange(9), gap=round(rng.random(), 3), team=team)
    return p | {k: v for k, v in more.items() if k == "team" and team is not None or k != "team" and rng.random() < 0.7}


def result(rng):
    n = rng.randrange(3, 8)
    teams = n in (4, 6) and rng.random() < 0.4
    r = dict(ended=START + rng.randrange(0, 40) * 3600, round=rng.randrange(1, 5), scores=[score(rng, i // 2 if teams else None) for i in range(n)])
    if rng.random() < 0.7:
        r.update(expansions=some(rng), variants=rng.choice([[], [], ["quick"]]), **rng.choice([{}, dict(mode="all"), dict(mode=None), dict(unranked=True)]))
    if rng.random() < 0.1:
        r["scores"] = [dict(p, won=True) for p in r["scores"]]
    return r


def room(rng):
    found = dict(expansions=["base", *some(rng)], results=[result(rng) for _ in range(rng.randrange(6))])
    for key, value in dict(created=1, ranked=True, variants=[], solo=False).items():
        if rng.random() < 0.8:
            found[key] = value
    for key, value in dict(ranked=False, variants=["siege"], solo=True, agents_only=True, deleted_at=5).items():
        if rng.random() < 0.08:
            found[key] = value
    return found


def play(seed):
    rng = random.Random(f"ratings {seed}")
    rooms = [room(rng) for _ in range(30)]
    since = START + 3600 * rng.randrange(6)
    kept = copy.deepcopy(rooms)
    for r in kept:
        ratings.keep_rules(r)
    results = [r for one in rooms for r in ratings.counted(one, since)]
    moved = [dict(ended=r["ended"], places=places, ratings=[float(x) for x in after], changes=[float(x) for x in changes])
             for r, places, after, changes in ratings.elo(results)]
    return dict(
        seed=seed, rooms=rooms, since=since, kept=kept, elo=moved, modes=[ratings.ranked_mode(r) for r in rooms],
        counted=[[found, [ratings.mode_of(r, x) for x in found]] for r in rooms for found in [ratings.counted(r, since)]],
        bots=[[level, n, when, float(bot_rating(level, range(n), when))] for level in LEVELS for n in (0, 3, 7) for when in (None, 0, 1798250000, 1798305000, 1798350000, 1798400000)],
    )


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        print(json.dumps(play(seed)))
