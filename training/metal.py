"""The method of src/train.c on a Mac's graphics chip: the processor plays while the chip learns.

    pip install mlx numpy
    make play && python3 metal.py my.net --only 0 --minutes 30
"""
import argparse
import time
from concurrent.futures import ThreadPoolExecutor

import mlx.core as mx
import numpy as np

from pool import BATCH, CLIP, INPUTS, NO_PART, PARTS, Pool


def loss(w, place, number, part, row, chosen, fact, mean, spread, entropy):
    part = part.astype(mx.int32)
    n, width = chosen.shape[0], w[0].shape[0]
    x = mx.zeros(n * width + 1).at[place].add(number)[:-1].reshape(n, width)
    h = mx.maximum(x @ w[0] + w[1], 0)
    h = mx.maximum(h @ w[2] + w[3], 0)
    counts = mx.arange(PARTS) != NO_PART
    worth = mx.concatenate([(h @ w[4].T + w[5]) * counts, mx.zeros((1, PARTS))]).reshape(-1)
    score = worth[row[:, None] * PARTS + part].sum(1)
    top = mx.stop_gradient(mx.full(n + 1, -1e30).at[row].maximum(score))
    each = mx.exp(score - top[row])
    log_sum = mx.log(mx.zeros(n + 1).at[row].add(each))
    log_p = score - top[row] - log_sum[row]
    gain = (fact[:, 1] - mean) / spread
    ratio = mx.exp(log_p[chosen] - fact[:, 0])
    policy = -mx.minimum(ratio * gain, mx.clip(ratio, 1 - CLIP, 1 + CLIP) * gain).mean()
    spread_out = -mx.where(row < n, mx.exp(log_p) * log_p, 0).sum() / n
    miss = ((h @ w[6] + w[7] - fact[:, 2]) ** 2).mean()
    return policy + 0.5 * miss - entropy * spread_out, miss, spread_out


slopes = mx.value_and_grad(loss)


@mx.compile
def step(w, first, second, batch, mean, spread, entropy, rate):
    (_, miss, spread_out), g = slopes(w, *batch, mean, spread, entropy)
    norm = sum((d * d).sum() for d in g)
    shrink = mx.where(norm > 0.25, 0.5 / mx.sqrt(norm), 1)
    first = [0.9 * a + 0.1 * shrink * d for a, d in zip(first, g)]
    second = [0.999 * a + 0.001 * (shrink * d) ** 2 for a, d in zip(second, g)]
    return [a - rate * b / (mx.sqrt(s) + 1e-8) for a, b, s in zip(w, first, second)], first, second, miss, spread_out


class Learner:
    """The weights on the chip. Of the first layer it holds only the inputs that this kind of game uses."""

    def __init__(self, pool):
        self.pool, self.steps, self.used = pool, 0, np.zeros(INPUTS, bool)
        self.full = [[np.array(a) for a in pool.split(pool.weights)]] + [[np.zeros(s, np.float32) for s in pool.shapes] for _ in range(2)]
        self.chip = None

    def widen(self, used):
        if self.chip and not (used & ~self.used).any():
            return
        self.collect()
        self.used |= used
        self.inputs = np.flatnonzero(self.used)
        self.column = np.zeros(INPUTS, np.int32)
        self.column[self.inputs] = np.arange(len(self.inputs))
        self.chip = [[mx.array(a[self.inputs] if k == 0 else a) for k, a in enumerate(kind)] for kind in self.full]

    def collect(self):
        if self.chip:
            for full, chip in zip(self.full, self.chip):
                full[0][self.inputs] = np.array(chip[0])
                full[1:] = [np.array(a) for a in chip[1:]]
        return self.full[0]

    def learn(self, which, pick, tally, entropy, rate):
        self.steps += 1
        rate *= (1 - 0.999 ** self.steps) ** 0.5 / (1 - 0.9 ** self.steps)
        batch = [mx.array(v) for v in self.pool.pack(which, pick, self.column, len(self.inputs))]
        *self.chip, miss, spread_out = step(*self.chip, batch, *(mx.array(v, mx.float32) for v in (tally[5], tally[6], entropy, rate)))
        mx.async_eval(self.chip, miss, spread_out)
        return miss, spread_out


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("file")
    for name, default in dict(minutes=30.0, threads=6, hidden=512, modules=127, only=-1, rate=3e-4, epochs=2, seed=1, fewest=3, most=7).items():
        p.add_argument(f"--{name}", type=type(default), default=default)
    o = p.parse_args()
    pool = Pool(o.file, o.hidden, o.threads, o.modules, o.only, o.seed, o.fewest, o.most)
    learner, random = Learner(pool), np.random.default_rng(o.seed)
    begin = told = time.monotonic()
    games = decisions = waited = 0
    past = np.zeros(4)
    with ThreadPoolExecutor(1) as player:
        coming = player.submit(pool.play, 0)
        try:
            while (done := (time.monotonic() - begin) / (60 * o.minutes)) < 1:
                at = time.monotonic()
                which, order, used, tally = coming.result()
                waited += time.monotonic() - at
                learner.widen(used)
                pool.put(learner.collect())
                coming = player.submit(pool.play, 1 - which)
                games, decisions, past = games + int(tally[0]), decisions + len(order), past + tally[1:5]
                told_by = []
                for _ in range(o.epochs):
                    random.shuffle(order)
                    for a in range(0, len(order) - BATCH + 1, BATCH):
                        told_by.append(learner.learn(which, order[a:a + BATCH], tally, 0.01 * (1 - done) + 0.001, o.rate * (1 - 0.95 * done)))
                        if len(told_by) > 2:
                            mx.eval(told_by[-3])  # stay at most two steps ahead of the chip
                now = time.monotonic()
                if now - told > 10:
                    miss, spread_out = (float(sum(v).item()) / len(told_by) for v in zip(*told_by))
                    ahead = 50 + 0.5 * (past[2] / past[3] - past[0] / past[1])
                    print(f"{(now - begin) / 60:5.1f} min  {games:8d} games  {games / (now - begin):5.0f} games/s  value miss {miss:.3f}  entropy {spread_out:.3f}"
                          f"  beats its past self at {ahead:.0f}% of places  (chip waits {100 * waited / (now - begin):.0f}%)", flush=True)
                    told, past = now, np.zeros(4)
        except KeyboardInterrupt:
            pass
        coming.result()
    pool.save(o.file, learner.collect())
    print(f"Saved {o.file} after {games} games and {decisions} decisions.")


if __name__ == "__main__":
    main()
