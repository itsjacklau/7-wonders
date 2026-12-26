"""Does the leaderboard find the true order of players? Run after changing ``elo`` in seven_wonders/ratings.py or the Expert.

    python3 -S tools/check_rating.py [GAMES]

Made-up people of 24 different strengths play GAMES real games (2000 by default, about 15 minutes). Half of them never use
the network, so they have a style of their own. seven_wonders/choices.json then keeps which rating goes with how far
someone's choices are from the Expert's. It prints how well the order of the ratings after a few games matches the order
of strength in other games (1 is perfect), with and without the quality of the choices.
"""
import json
import os
import random
import sys
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from math import log10
from pathlib import Path
from statistics import mean

ROOT = Path(__file__).parent.parent
sys.path[:0] = [str(ROOT)]
from seven_wonders import arena, expert, ratings  # noqa: E402
from seven_wonders.engine.session import BOTS  # noqa: E402
from seven_wonders.table import Table  # noqa: E402

# Each person plays like the first bot this often, and otherwise like the second.
OWN_STYLE = [("adaptive", "greedy", share) for share in (1, 0.75, 0.5, 0.25, 0)] + [("greedy", "random", share) for share in (0.85, 0.7, 0.5)] + [
    ("merchant", "random", 0.9), ("scholar", "random", 0.9), ("warlord", "random", 0.8), ("adaptive", "random", 0.8)]
LIKE_THE_EXPERT = [("neural", "adaptive", share) for share in (1, 0.7, 0.4)] + [("neural", "random", share) for share in (0.95, 0.9, 0.85, 0.8, 0.7, 0.6)] + [
    ("neural", "greedy", share) for share in (0.8, 0.6, 0.3)]
PEOPLE = OWN_STYLE + LIKE_THE_EXPERT
AFTER, SEASONS = (3, 5, 10, 20), 60


def game(seed):
    rng = random.Random(seed)
    who = rng.sample(range(len(PEOPLE)), rng.randint(3, 7))
    expansions = [] if seed % 2 else list(expert.MODULES)
    seats = [dict(name=f"P{i}", wonder="", side=rng.choice("AB"), bot=True, strategy="adaptive") for i in range(len(who))]
    table = Table(dict(seed=seed, log=[], pending={}, phase="playing", expansions=["base", *expansions], players=seats))
    bots = [{name: BOTS[name](random.Random(rng.random())) for pair in PEOPLE for name in pair[:2] if name != "neural"} for _ in who]
    gaps = [[] for _ in who]
    while not table.done:
        moves = {}
        for i in table.env.acting:
            often, other, share = PEOPLE[who[i]]
            style = table.seats[i]["strategy"] = often if rng.random() < share else other
            table.agents[i] = bots[i].get(style, table.agents[i])
            moves[i] = table._choose(i)
            if table.env.decision.value in expert.JUDGED_DECISIONS:
                gaps[i].append(expert.gap(table.env.game, i, table.env.options(i), moves[i]))
        table._step(moves)
        table.choices.clear()
    scores = [
        dict(uid=person, name=str(person), vp=table.env.game.score(i).total, coins=p.coins, gap=mean(g for g in gaps[i] if g is not None))
        for i, (person, p) in enumerate(zip(who, table.env.game.players))
    ]
    return dict(scores=scores, expansions=expansions)


def strength(games):
    """Everyone's strength on the scale of Elo from many games, see ``arena.rate``. The first person is the Hard bot."""
    met, won = defaultdict(Counter), Counter()
    for g in games:
        for a in g["scores"]:
            for b in g["scores"]:
                if a is not b:
                    met[a["uid"]][b["uid"]] += 1
                    won[a["uid"]] += arena.compare((a["vp"], a["coins"]), (b["vp"], b["coins"]))
    found = dict.fromkeys(met, 1.0)
    for _ in range(300):
        for p in found:
            found[p] = (won[p] + 0.5) / (1 / (found[p] + 1) + sum(n / (found[p] + found[q]) for q, n in met[p].items()))
    return {p: arena.BOT_RATINGS["adaptive"] + 400 * log10(s / found[0]) for p, s in found.items()}


def line(xs, ys):
    x0, y0 = mean(xs), mean(ys)
    slope = sum((x - x0) * (y - y0) for x, y in zip(xs, ys)) / sum((x - x0) ** 2 for x in xs)
    return [round(y0 - slope * x0), round(slope)]


def choices(games):
    """The rating that goes with a gap, as the line through everyone's average."""
    true, gaps = strength(games), defaultdict(list)
    for g in games:
        for p in g["scores"]:
            gaps[p["uid"]].append(p["gap"])
    return line([mean(gaps[p]) for p in true], list(true.values()))


def agreement(true, found):
    """Spearman's rank correlation."""
    def ranks(values):
        return {p: k for k, p in enumerate(sorted(values, key=values.get))}
    a, b, n = ranks(true), ranks(found), len(true)
    return 1 - 6 * sum((a[p] - b[p]) ** 2 for p in a) / (n * (n * n - 1))


def season(games, true, people, seed, with_choices):
    rows = []
    for each in AFTER:
        drawn = random.Random(seed).sample(games, min(len(games), round(each * len(true) / 5)))
        played = [dict(g, ended=k, scores=[p if with_choices else {k: v for k, v in p.items() if k != "gap"} for p in g["scores"]]) for k, g in enumerate(drawn)]
        rating = dict.fromkeys(true, 1500)
        for result, _, after, _ in ratings.elo(played):
            rating.update({p["uid"]: r for p, r in zip(result["scores"], after)})
        rows.append(agreement({p: true[p] for p in people}, {p: rating[p] for p in people}))
    return rows


def main(count):
    if hasattr(os, "nice"):
        os.nice(15)
    with ProcessPoolExecutor(max(1, (os.cpu_count() or 2) // 2)) as pool:
        played = list(pool.map(game, range(count), chunksize=4))
    kinds = dict(base=[g for g in played if not g["expansions"]], all=[g for g in played if g["expansions"]])
    found = dict(network=expert.digest(), games=count, **{kind: choices(games) for kind, games in kinds.items()})
    (ROOT / "seven_wonders" / "choices.json").write_text(json.dumps(found) + "\n")
    ratings.judged.cache_clear()
    print("games each".ljust(34), *(f"{n:>5}" for n in AFTER))
    for kind, games in kinds.items():
        half = len(games) // 2  # strength is measured in other games than the ones that are rated
        true = strength(games[half:])
        for name, people in (("everyone", list(true)), ("own style", [p for p in true if p < len(OWN_STYLE)])):
            for with_choices in (False, True):
                rows = [season(games[:half], true, people, k, with_choices) for k in range(SEASONS)]
                print(f"{kind}, {name}, {'with' if with_choices else 'without'} choices".ljust(34), *(f"{mean(column):5.2f}" for column in zip(*rows)))


if __name__ == "__main__":
    main(int(sys.argv[1]) if len(sys.argv) > 1 else 2000)
