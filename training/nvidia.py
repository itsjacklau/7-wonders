"""The method of src/train.c on an NVIDIA card: the processor plays while the card learns.

    pip install torch numpy
    make play TABLES=128 && python3 nvidia.py my.net --only 0 --minutes 30
"""
import argparse
import ctypes as c
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from queue import Queue

import numpy as np
import torch

from pool import BATCH, CLIP, INPUTS, NO_PART, PARTS, PIECES, C, Pool, ptr

CARD = torch.device("cuda" if torch.cuda.is_available() else "cpu")


def loss(w, place, number, part, row, chosen, fact, mean, spread, entropy):
    """mean, spread: of the gains. entropy: how much it counts."""
    place, part, row, chosen = place.long(), part.long(), row.long(), chosen.long()
    n, width = len(chosen), w[0].shape[0]
    x = torch.zeros(n * width + 1, device=CARD).index_add_(0, place, number)[:-1].view(n, width)
    h = torch.relu(torch.relu(x @ w[0] + w[1]) @ w[2] + w[3])
    counts = torch.arange(PARTS, device=CARD) != NO_PART
    worth = torch.cat([(h @ w[4].T + w[5]) * counts, torch.zeros(1, PARTS, device=CARD)]).view(-1)
    # index_select, because learning through worth[...] takes six times as long on a card
    score = worth.index_select(0, (row[:, None] * PARTS + part).view(-1)).view(-1, part.shape[1]).sum(1)
    top = torch.full((n + 1,), -1e30, device=CARD).scatter_reduce(0, row, score.detach(), "amax")
    each = torch.exp(score - top[row])
    log_p = score - top[row] - torch.log(torch.zeros(n + 1, device=CARD).index_add(0, row, each)).index_select(0, row)
    gain = (fact[:, 1] - mean) / spread
    ratio = torch.exp(log_p.index_select(0, chosen) - fact[:, 0])
    policy = -torch.minimum(ratio * gain, ratio.clamp(1 - CLIP, 1 + CLIP) * gain).mean()
    spread_out = -torch.where(row < n, torch.exp(log_p) * log_p, 0).sum() / n
    miss = ((h @ w[6] + w[7] - fact[:, 2]) ** 2).mean()
    return policy + 0.5 * miss - entropy * spread_out, miss.detach(), spread_out.detach()


def update(w, first, second, g, rate):
    """Adam."""
    norm = sum((d * d).sum() for d in g)
    g = torch._foreach_mul(g, torch.where(norm > 0.25, 0.5 / norm.sqrt(), 1.0))
    torch._foreach_lerp_(first, g, 0.1)
    torch._foreach_mul_(second, 0.999)
    torch._foreach_addcmul_(second, g, g, 0.001)
    down = torch._foreach_add(torch._foreach_sqrt(second), 1e-8)
    torch._foreach_addcdiv_(w, first, down, -rate)


def choose(w, x, place, number, row, part, dice):
    """Draws a move for every question, x: one row of zeros for each. Also gives the log of its chance, and what the position is worth."""
    row, n = row.long(), x.shape[0]
    x = x.view(-1).index_add(0, place, number).view(n, -1)
    h = torch.relu(torch.relu(x @ w[0] + w[1]) @ w[2] + w[3])
    worth = (h @ w[4].T + w[5]) * (torch.arange(PARTS, device=CARD) != NO_PART)
    score = worth.view(-1).index_select(0, (row[:, None] * PARTS + part.view(-1, PIECES).long()).view(-1)).view(-1, PIECES).sum(1)
    low = torch.full((n,), -1e30, device=CARD)
    top = low.scatter_reduce(0, row, score, "amax")
    log_p = score - top[row] - torch.log(torch.zeros(n, device=CARD).index_add(0, row, torch.exp(score - top[row])))[row]
    luck = log_p - torch.log(-torch.log(dice.clamp(1e-10, 1 - 1e-7)))  # the highest of these is a fair draw
    best = low.scatter_reduce(0, row, luck, "amax")
    pick = torch.zeros(n, dtype=torch.int64, device=CARD).scatter_reduce(0, row, torch.where(luck == best[row], torch.arange(len(row), device=CARD), 0), "amax")
    return pick.int(), log_p[pick], h @ w[6] + w[7]


# Each of these is dozens of small jobs for the card. Joined, and for the first also recorded, they take about half as long. PyTorch 2.11 fails to join update.
if CARD.type == "cuda":
    joined, choose_joined = torch.compile(loss, mode="reduce-overhead"), torch.compile(choose, dynamic=True)
else:
    joined, choose_joined = loss, choose


class Player:
    """Plays rounds with the card picking the moves, for all tables at once. The processor only keeps the rules."""

    def __init__(self, pool, seed):
        self.pool, self.kept, self.turn = pool, [], 0
        self.random = np.random.default_rng(seed)
        self.luck = torch.Generator(CARD).manual_seed(seed)  # its own, because a draw from the shared one breaks a recording of the learning step
        self.stream = torch.cuda.Stream() if CARD.type == "cuda" else None
        rows = pool.threads * C.play_tables() * 7
        self.room = np.array([rows, rows * 180, rows * 60], np.int32)
        kinds = dict(place=(self.room[1], torch.int32), row=(self.room[2], torch.int32), number=(self.room[1], torch.float32),
                     part=(self.room[2] * PIECES, torch.uint16), pick=(rows, torch.int32), chance=(rows, torch.float32), value=(rows, torch.float32))
        self.asks = [{k: torch.empty(int(n), dtype=kind, pin_memory=CARD.type == "cuda") for k, (n, kind) in kinds.items()} for _ in range(2)]
        self.pointers = (c.c_void_p * 14)(*(ask[k].data_ptr() for ask in self.asks for k in kinds))

    def take(self, w):
        """The weights for the next round."""
        self.now = w
        if self.turn % 100 == 0:
            if len(self.kept) < 12:
                self.kept.append(w)
            else:
                self.kept[self.random.integers(12)] = w
        self.turn += 1

    def pick(self, w, ask, n, inputs, moves):
        place, number, row, part = (ask[k][:m].to(CARD, non_blocking=True) for k, m in (("place", inputs), ("number", inputs), ("row", moves), ("part", moves * PIECES)))
        dice = torch.rand(moves, device=CARD, generator=self.luck)
        question = w, torch.zeros(n, INPUTS, device=CARD), place, number, row, part, dice
        try:
            found = choose_joined(*question)
        except RuntimeError:  # PyTorch refuses while the learner's thread is joining its own step
            found = choose(*question)
        for k, v in zip(("pick", "chance", "value"), found):
            ask[k][:n].copy_(v, non_blocking=True)

    @torch.no_grad()
    def play(self, which):
        count, begin, past = np.zeros(6, np.int32), 1, self.kept[self.random.integers(len(self.kept))]
        with torch.cuda.stream(self.stream) if self.stream else nullcontext():
            while live := C.play_step(self.pool.at, which, begin, 1, self.pointers, ptr(self.room), ptr(count)):
                if live < 0:
                    raise RuntimeError("no room for the questions, or an answer that is not a move")
                begin = 0
                for w, ask, (n, inputs, moves) in zip((self.now, past), self.asks, count.reshape(2, 3).tolist()):
                    if n:
                        self.pick(w, ask, n, inputs, moves)
                if self.stream:
                    self.stream.synchronize()
        used, tally = np.zeros(INPUTS, np.uint8), np.zeros(7)
        total = C.play_end(self.pool.at, which, ptr(self.pool.order[which]), ptr(used), ptr(tally))
        return which, self.pool.order[which][:total], used.astype(bool), tally


class Learner:
    """The weights on the card. Of the first layer it holds only the inputs that this kind of game uses."""

    def __init__(self, pool):
        self.pool, self.steps, self.used = pool, 0, np.zeros(INPUTS, bool)
        first = [np.array(a) for a in pool.split(pool.weights)]
        self.full = [first] + [[np.zeros_like(a) for a in first] for _ in range(2)]
        self.card, self.told = None, (None, None)
        self.places = Queue()  # memory for batches, set aside once: on a busy rented machine that takes ten times as long as filling it

    def widen(self, used):
        if self.card and not (used & ~self.used).any():
            return
        self.collect()
        self.used |= used
        spare = np.flatnonzero(~self.used)
        self.used[spare[:-self.used.sum() % 128]] = True  # few different widths, because a new one is joined again
        self.inputs = np.flatnonzero(self.used)
        self.column = np.zeros(INPUTS, np.int32)
        self.column[self.inputs] = np.arange(len(self.inputs))
        self.card = [[torch.tensor(a if k else a[self.inputs], device=CARD) for k, a in enumerate(kind)] for kind in self.full]
        for w in self.card[0]:
            w.requires_grad_()

    def weights(self):
        """A copy on the card, with every input."""
        if not self.card:
            return [torch.tensor(a, device=CARD) for a in self.full[0]]
        w = [a.detach().clone() for a in self.card[0]]
        w[0] = torch.tensor(self.full[0][0], device=CARD).index_copy_(0, torch.as_tensor(self.inputs, device=CARD), w[0])
        if CARD.type == "cuda":
            torch.cuda.current_stream().synchronize()
        return w

    def collect(self):
        if self.card:
            for full, card in zip(self.full, self.card):
                for k, a in enumerate(card):
                    full[k][... if k else self.inputs] = a.detach().cpu().numpy()
        return self.full[0]

    def pack(self, which, pick):
        place = self.places.get()
        place[1] and place[1].synchronize()  # the card may still be reading the last batch from it
        return [torch.from_numpy(a) for a in self.pool.pack(which, pick, self.column, len(self.inputs), place[0])], place

    def set_aside(self, count):
        for _ in range(count):
            arrays = [torch.from_numpy(a) for a in self.pool.room_for(BATCH)]
            self.places.put([tuple((a.pin_memory() if CARD.type == "cuda" else a).numpy() for a in arrays), None])

    def slopes(self, batch, mean, spread, entropy):
        batch, place = batch
        batch = [a.to(CARD, non_blocking=True) for a in batch]
        place[1] = torch.cuda.current_stream().record_event() if CARD.type == "cuda" else None
        self.places.put(place)
        if self.told[0] != (mean, spread, entropy):  # the same for a whole round, and sending it makes the card wait
            self.told = (mean, spread, entropy), torch.tensor([mean, spread, entropy], dtype=torch.float32, device=CARD).unbind()
        torch.compiler.cudagraph_mark_step_begin()
        total, *seen = joined(self.card[0], *batch, *self.told[1])
        return torch.autograd.grad(total, self.card[0]), *(a.clone() for a in seen)  # the next step writes over them

    def learn(self, batch, tally, entropy, rate):
        self.steps += 1
        rate *= (1 - 0.999 ** self.steps) ** 0.5 / (1 - 0.9 ** self.steps)
        w, first, second = self.card
        g, *seen = self.slopes(batch, tally[5], tally[6], entropy)
        with torch.no_grad():
            update(w, first, second, g, rate)
        return seen


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("file")
    for name, default in dict(minutes=30.0, threads=16, packers=4, hidden=512, modules=127, only=-1, rate=3e-4, epochs=2, seed=1, fewest=3, most=7).items():
        p.add_argument(f"--{name}", type=type(default), default=default)
    o = p.parse_args()
    torch.backends.cuda.matmul.allow_tf32 = True
    pool = Pool(o.file, o.hidden, o.threads, o.modules, o.only, o.seed, o.fewest, o.most)
    random, table, learner = np.random.default_rng(o.seed), Player(pool, o.seed), Learner(pool)
    table.take(learner.weights())
    learner.set_aside(2 * o.packers + 1)
    begin = told = kept = time.monotonic()
    games = decisions = waited = 0
    past = np.zeros(4)
    with ThreadPoolExecutor(1) as player, ThreadPoolExecutor(o.packers) as packers:
        coming = player.submit(table.play, 0)
        try:
            while (done := (time.monotonic() - begin) / (60 * o.minutes)) < 1:
                at = time.monotonic()
                which, order, used, tally = coming.result()
                waited += time.monotonic() - at
                learner.widen(used)
                table.take(learner.weights())
                coming = player.submit(table.play, 1 - which)
                games, decisions, past = games + int(tally[0]), decisions + len(order), past + tally[1:5]
                seen = []
                for _ in range(o.epochs):
                    order = random.permutation(order)
                    picks = [order[a:a + BATCH] for a in range(0, len(order) - BATCH + 1, BATCH)]
                    ahead = [packers.submit(learner.pack, which, pick) for pick in picks[:2 * o.packers]]
                    for k in range(len(picks)):
                        batch, ahead[k] = ahead[k].result(), None
                        if len(ahead) < len(picks):
                            ahead.append(packers.submit(learner.pack, which, picks[len(ahead)]))
                        seen.append(learner.learn(batch, tally, 0.01 * (1 - done) + 0.001, o.rate * (1 - 0.95 * done)))
                now = time.monotonic()
                miss, spread_out = (float(sum(v)) / len(seen) for v in zip(*seen))
                if now - told > 10:
                    better = 50 + 0.5 * (past[2] / past[3] - past[0] / past[1])
                    print(f"{(now - begin) / 60:5.1f} min  {games:8d} games  {games / (now - begin):5.0f} games/s  value miss {miss:.3f}  entropy {spread_out:.3f}"
                          f"  beats its past self at {better:.0f}% of places  (card waits {100 * waited / (now - begin):.0f}%)", flush=True)
                    told, past = now, np.zeros(4)
                if now - kept > 120:  # a rented machine can stop at any time
                    pool.keep(o.file, learner.collect())
                    kept = now
        except KeyboardInterrupt:
            pass
        coming.result()
    pool.save(o.file, learner.collect())
    print(f"Saved {o.file} after {games} games and {decisions} decisions.")


if __name__ == "__main__":
    main()
