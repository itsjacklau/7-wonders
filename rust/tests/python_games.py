"""Play random games in the Python server and print everything about them after each step, for tests/games.rs.

    python_games.py FIRST COUNT
"""
import copy
import json
import os
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from seven_wonders.engine.bots import BOTS, adaptive
from seven_wonders.engine.rules.actions import Action
from seven_wonders.engine.rules.game import Game
from seven_wonders.table import Table, past_points
from seven_wonders import expert

MODULES = ["leaders", "cities", "wonderpack", "edifice", "promos", "babel", "armada"]
# Python remembers a payment for equal costs in any order. Tell them apart, so that a game does not depend on who asked first.
Game._payment_key = lambda self, kind, i, cost, waivers: (
    kind, i, tuple(self.players[(i + k) % self.n].version for k in (-2, -1, 0, 1, 2)), tuple(cost.resources.items()), waivers)


def offer(action, data):
    return [data["kind"], data["name"], data["stage"], data["cost"], data["left"], data["right"], list(data.get("far", (0, 0))),
            [list(g) for g in data.get("goods", [])], data["detail"] == "Chain", data.get("tax", 0), data.get("join", 0), data.get("gain"),
            data.get("tile"), data.get("sail"), bool(data.get("freeze")), action.stage]


def city(game, i):
    p, score = game.players[i], game.score(i).as_dict()
    names = lambda cards: [c.name for c in cards]
    return dict(
        cards=names(p.cards), coins=p.coins, debt=p.debt, edifice_debt=p.edifice_debt, diplomacy=p.diplomacy, tokens=p.tokens,
        stages=p.built_slots, picks=p.built_variants, under=names(p.stage_cards), entombed=names(p.entombed), leaders=names(p.leaders_hand),
        copied=names(p.copied_leaders), fleets=list(p.fleets.values()), islands=names(p.islands), naval=p.naval_tokens, tiles=p.tiles,
        pawns=[p.pawns[a] for a in (1, 2, 3)], edifices=[e.name for e in p.edifices], shields=p.shields(), strength=p.naval(),
        score={k: v for k, v in score.items() if k != "total"}, total=score["total"])


def advice(table, i, action):
    """What the Expert thinks of a decision, and how far this action is from its choice."""
    game, cards = table.env.game, table.env.options(i)
    actions, scores, value = expert.think(game, i, cards)
    shares, chance = known = expert.advice(game, i, cards)
    show = lambda a: [a.kind.value, a.card.name, a.stage, a.join, a.sail, a.freeze]
    return dict(seat=i, moves=[show(a) for a in actions], scores=scores, value=value, best=show(expert.choose(game, i, cards)),
                shares=[s for s, _ in shares], order=[show(a) for _, a in shares], chance=chance, gap=expert.gap(game, i, cards, action, known))


def choices(table, i):
    """The move of every bot in this seat, and what the Hard bots make of each move."""
    found = {}
    whole = max

    def noted(*args, **how):
        items = list(args[0]) if len(args) == 1 else args
        if how.get("key") and items and isinstance(items[0], Action):
            noted.last = [how["key"](a) for a in items]
        return whole(items, **how)

    adaptive.max = noted
    for level in BOTS:
        table.agents[i] = BOTS[level](random.Random(len(table.log)))
        noted.last = None
        a = table._choose(i)
        found[level] = [[a.kind.value, a.card.name, a.payment, a.stage, a.join, a.sail, a.freeze], noted.last]
    del adaptive.max
    hint = table.practice_hint(i) if table.env.decision.value in ("play", "last_card", "discard_build") else None
    return dict(seat=i, levels=found, hint=hint)


def seen(table, seed, step):
    """What two seats and somebody who only watches see now, without the record, which is the same for all of them."""
    n, pending = table.env.game.n, {str(i): 0 for i in table.env.acting[1:]}
    seats = [(seed + step) % n] + table.env.acting[-1:]
    views = [table.view(i, pending) for i in seats]
    if step % 4 == 0:
        seats.append(seats[0])
        views.append(table.public_view(seats[0], pending))
    if step % 8:
        views = [{k: v for k, v in view.items() if k not in ("journal", "recent", "events")} for view in views]
    timeout = table.on_timeout(table.env.acting[0]) if table.env.acting else 0
    return copy.deepcopy(dict(seats=seats, pending=pending, views=views, timeout=timeout))  # the game goes on in the same lists


def play(seed):
    rng = random.Random(seed)
    # Every revision of the rules that a saved game can have. Half of the games have the newest.
    revision = rng.choice([7] * 6 + [1, 2, 3, 4, 5, 6])
    expansions = ["base"] + [m for k, m in enumerate(MODULES) if seed % 3 == 0 or seed >> k & 1]
    n = 3 + seed % 5
    clash = dict(quick={"edifice", "babel", "armada"}, siege={"cities", "babel", "armada"})
    variants = [v for v in ("quick", "ambitions", "decrees", "siege") if rng.random() < 0.3 and not clash.get(v, set()) & set(expansions)]
    room = dict(seed=seed, log=[], pending={}, phase="playing", expansions=expansions, variants=variants, rules_revision=revision,
                teams=n in (4, 6) and rng.random() < 0.4,
                timeouts={"3": [0]}, covered={"5": [1, 2]}, expert=seed % 11 != 0, bonus=seed % 13 != 0,
                players=[dict(name=f"P{i}", wonder="", side=rng.choice("AB"), bot=False) for i in range(n)])
    start = json.loads(json.dumps(room))
    table = Table(room)
    game, steps = table.env.game, []
    while not table.done:
        moves, offers = {}, {}
        for i in table.env.acting:
            options = table.options(i)
            offers[i] = [offer(*o) for o in options]
            # Prefer to build something, or random players own little.
            build = [k for k, (a, _) in enumerate(options) if a.kind.value not in ("discard", "skip")]
            moves[i] = rng.choice(build) if build and rng.random() < 0.8 else rng.randrange(len(options))
        judged = None
        if "EXPERT" in os.environ or seed % 7 == 0:
            i = table.env.acting[len(steps) % len(table.env.acting)]
            judged = advice(table, i, table.options(i)[moves[i]][0])
        steps.append(dict(seen=seen(table, seed, len(steps)), coach=judged and table.coach(judged["seat"]), expert=judged, bots=choices(table, table.env.acting[-1 - len(steps) % len(table.env.acting)]), decision=table.env.decision.value, question=game.question, age=game.age, turn=game.turn, offers=offers, moves=moves))
        room["pending"] = {str(i): k for i, k in moves.items()}
        table.resolve(room)
        steps[-1].update(copy.deepcopy(dict(cities=[city(game, i) for i in range(n)], discard=[c.name for c in game.discard_pile], transfers=len(game.transfers),
                         unused=[list(u) for u in game.unused_powers], tower=[list(t) for t in game.tower],
                         wars=[[w["tokens"], w["active"], w["win"], w["lose"], w["passed"], [list(b) for b in w.get("boardings", [])], [list(f) for f in w.get("fronts", [])]] for w in game.conflicts],
                         battles=[[b["strength"], b["tokens"], b["active"]] for b in game.naval_battles],
                         sieges=[[s["strength"], s["defense"], s["held"], s["walls"]] for s in game.sieges],
                         fleet_events=len(game.fleet_events), projects=[p.state for p in game.projects])))
    review = table.review([dict(name=p["name"], avatar=k) for k, p in enumerate(room["players"])])
    known = not {"babel", "armada"} & set(expansions) and not variants and revision == 7
    return dict(seed=seed, revision=revision, winner=game.winner(), steps=steps, end=seen(table, seed, 0), room=dict(start, log=room["log"]),
                review=review, past=past_points(json.loads(json.dumps(review))) if known else "unknown")


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        print(json.dumps(play(seed)))
