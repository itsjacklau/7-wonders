"""Print random purchases and how the Python server pays for them, for tests/trade.rs."""
import json
import random
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from seven_wonders.engine.cards.base import Resource
from seven_wonders.engine.rules.trade import cheapest_payment, payment_options

ALL = [r for r in Resource if r is not Resource.GOLD]
rng = random.Random(7)


def slots(most):
    return [frozenset(rng.sample(ALL, rng.choice((1, 1, 1, 2, 2, 3, 4)))) for _ in range(rng.randrange(most))]


def shown(p):
    return None if p is None else [p.total, p.left, p.right, [s in p.free_sides for s in ("left", "right")], [[s, r.value] for s, r in p.goods], list(p.far)]


out = []
for k in range(6000):
    need = Counter()
    for r in rng.choices(ALL, k=rng.randrange(1, 6)):
        need[r] += 1
    own, left, right = slots(6), slots(6), slots(6)
    prices = {(s, r): rng.choice((0, 1, 1, 2, 2, 3)) for s in ("left", "right") for r in ALL}
    waivers, bank = rng.choice((0, 0, 0, 1, 2)), rng.choice((0, 0, 1))
    wharfs = tuple(s for s in ("left", "right") if rng.random() < 0.2)
    starts = tuple(s for s, made in (("left", left), ("right", right)) if made and rng.random() < 0.2)
    far = [(s, slots(4), rng.choice((1, 2))) for s in ("far_left", "far_right") if rng.random() < 0.2]
    price = lambda side, r: prices[side, r]
    best = cheapest_payment(need, own, left, right, price, waivers, bank)
    ways = payment_options(need, own, left, right, price, waivers, bank, 1, wharfs, starts, far)
    made = lambda production: [[r.value for r in slot] for slot in production]
    out.append(dict(need=[[r.value, n] for r, n in need.items()], own=made(own), left=made(left), right=made(right),
                    prices=[[s, r.value, n] for (s, r), n in prices.items()], waivers=waivers, bank=bank, wharfs=wharfs, starts=starts,
                    far=[[s, made(p), n] for s, p, n in far], best=shown(best), ways=[shown(w) for w in ways]))
print(json.dumps(out))
