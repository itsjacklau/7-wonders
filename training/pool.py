"""The games of src/play.c for metal.py and nvidia.py: every core plays, and the decisions come back as flat arrays."""
import ctypes as c
import sys
from pathlib import Path

import numpy as np

BATCH, CLIP = 4096, 0.2
C = c.CDLL(str(Path(__file__).with_name("libplay.dylib" if sys.platform == "darwin" else "libplay.so")))
C.play_open.restype, C.play_weights.restype = c.c_void_p, c.POINTER(c.c_float)
INPUTS, PARTS, NO_PART, SAMPLES, PIECES = (C.play_sizes(k) for k in range(5))


def ptr(a):
    return c.c_void_p(a.ctypes.data)


def padded(n, step):
    return -(-n // step) * step


class Pool:
    """The games. Two sets of decisions, so that one can be filled while the other is learned from."""

    def __init__(self, path, hidden, threads, modules, only, seed, fewest, most):
        if not 3 <= fewest <= most <= 7:
            raise SystemExit("a table has 3 to 7 players")
        opened = C.play_open(str(path).encode(), hidden, threads, modules, only, seed, fewest, most)
        if not opened:
            raise SystemExit(f"{path} is not a network this version can read")
        self.at, self.threads = c.c_void_p(opened), threads
        self.hidden = h = C.play_hidden(self.at)
        self.shapes = [(INPUTS, h), (h,), (h, h), (h,), (PARTS, h), (PARTS,), (h,), (1,)]
        self.weights = np.ctypeslib.as_array(C.play_weights(self.at), (sum(int(np.prod(s)) for s in self.shapes),))
        self.order = [np.zeros(SAMPLES * threads, np.int32) for _ in range(2)]
        self.room = (BATCH * 800, BATCH * 128)

    def split(self, flat):
        at, out = 0, []
        for shape in self.shapes:
            size = int(np.prod(shape))
            out.append(flat[at:at + size].reshape(shape))
            at += size
        return out

    def put(self, weights):
        for to, new in zip(self.split(self.weights), weights):
            to[...] = new

    def save(self, path, weights):
        self.put(weights)
        if not C.play_save(self.at, str(path).encode()):
            raise SystemExit(f"cannot write {path}")

    def keep(self, path, weights):
        """Writes the file while the games go on with the weights they have."""
        part = Path(f"{path}.part")
        part.write_bytes(np.array([0x57374E33, INPUTS, self.hidden, PARTS], "<i4").tobytes() + b"".join(np.ascontiguousarray(w, "<f4").tobytes() for w in weights))
        part.replace(path)

    def play(self, which):
        used, tally = np.zeros(INPUTS, np.uint8), np.zeros(7)
        total = C.play_round(self.at, which, ptr(self.order[which]), ptr(used), ptr(tally))
        return which, self.order[which][:total], used.astype(bool), tally

    def room_for(self, n):
        """Empty arrays for one batch of n decisions, which pack fills."""
        room, most = self.room
        return (np.empty(room, np.int32), np.empty(room, np.float32), np.empty((most, PIECES), np.uint16), np.empty(most, np.int32),
                np.empty(n, np.int32), np.empty((n, 3), np.float32))

    def pack(self, which, pick, column, width, into=None):
        n, (room, most), moves = len(pick), self.room, c.c_int()
        place, number, part, row, chosen, fact = into or self.room_for(n)
        chosen, fact = chosen[:n], fact[:n]
        pick = np.ascontiguousarray(pick)
        seen = C.play_pack(self.at, which, ptr(pick), n, ptr(column), width, room, ptr(place), ptr(number), most, ptr(part), ptr(row),
                           ptr(chosen), ptr(fact), c.byref(moves))
        if seen < 0:
            raise RuntimeError("a batch has more moves than there is room for")
        # Few different sizes, so that the chip's program is rarely built again. What is added counts for nothing.
        a, b, count = padded(seen, 65536), padded(moves.value, 32768), moves.value
        place[seen:a], number[seen:a], part[count:b], row[count:b] = n * width, 0, NO_PART, n
        return place[:a], number[:a], part[:b], row[:b], chosen, fact
