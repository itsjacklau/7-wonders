"""Print what Python's random gives, for tests/rng.rs."""
import json
import random


def draws(seed):
    rng = random.Random(seed)
    deck = list(range(52))
    out = dict(seed={"whole": str(seed)} if isinstance(seed, int) else seed, fractions=[rng.random() for _ in range(3)], bits=[rng.getrandbits(k) for k in (1, 7, 31, 32, 33, 53, 64)],
               below=[rng.randrange(n) for n in (1, 2, 3, 7, 49, 2**31)])
    rng.shuffle(deck)
    out["deck"] = deck
    # Both ways in which Python takes a sample, on each side of where it changes.
    out["samples"] = [[n, k, rng.sample(range(n), k)] for n, k in ((5, 5), (21, 5), (22, 5), (37, 6), (85, 6), (86, 6), (277, 22), (278, 22), (400, 9))]
    out["choice"] = rng.choice(range(17))
    out["later"] = [rng.random() for _ in range(700)][-1]
    return out


seeds = [0, 1, 5, 2**31 - 1, 2**32 - 1, 2**32, 2**53 + 1, 2**64 - 1, 2**64, 2**96 + 5, 2**127 + 12345, 2**128 - 1, "7:ambitions", "123456:decrees", "", "é:0"]
first = random.Random(99)
print(json.dumps([draws(s) for s in seeds + [first.random() for _ in range(40)] + [0.0, 0.5, 2.0**-40]]))
