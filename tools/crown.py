"""Make a network the Expert for one kind of game, if it is stronger than the one that plays it now.

    python3 tools/crown.py FILE base|three|all|some [NAME OF THE TRAINER]

It needs a C compiler. Both networks play thousands of new deals, each one twice with the seats changed over. Only a clear
win counts. "all" and "some" stand for several mixes of expansions, and the network may not be weaker in any of them.
"three" is the base game with three players, and "base" is the one with more.
"""
import json
import re
import secrets
import shutil
import subprocess
import sys
from datetime import datetime
from math import log10
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT)]
from seven_wonders import arena, expert  # noqa: E402

LIST = ROOT / "seven_wonders/champions.json"
EVERY = (1 << len(expert.MODULES)) - 1
# The mixes that each kind is tested in, as one bit for each expansion, and how many deals of each. The first is the main one.
MIXES = dict(
    base=[(0, 20000)],
    three=[(0, 20000)],
    all=[(EVERY, 8000), *((EVERY ^ 1 << i, 3000) for i, m in enumerate(expert.MODULES) if m != "armada")],
    some=[(mix, 3000) for mix in (3, 1, 2, 8, 64, 11, 67, 48, 63)],
)


PLAYERS = dict(base=(4, 7), three=(3, 3))
SHARE = dict(base=0.8, three=0.2)  # of the base games, because every number of players is as common


def ahead(new, old, mix, deals, players):
    """How often a seat of the new network finishes ahead, in percent, and how far that can be off."""
    first = secrets.randbelow(1 << 29) + (1 << 30)  # deals that no training run or earlier test chose
    text = subprocess.run(["./panel", new, old, str(mix), str(deals), str(first), "4", "0", *map(str, players)], cwd=ROOT / "training", check=True, capture_output=True, text=True).stdout
    return [float(x) for x in re.search(r"ahead ([\d.]+)% \+-([\d.]+)", text).groups()]


def main():
    if len(sys.argv) not in (3, 4) or sys.argv[2] not in MIXES:
        sys.exit(__doc__)
    new, kind = Path(sys.argv[1]).resolve(), sys.argv[2]
    arena.inspect(new.read_bytes())  # raises an error for a file that the game cannot use
    subprocess.run(["make", "-s", "panel"], cwd=ROOT / "training", check=True)
    results = []
    for mix, deals in MIXES[kind]:
        share, error = ahead(new, expert.FILES[kind], mix, deals, PLAYERS.get(kind, (3, 7)))
        names = ", ".join(m for i, m in enumerate(expert.MODULES) if mix >> i & 1) or "base game"
        print(f"{share:5.1f}% ±{error:.1f}  {names}", flush=True)
        results.append((share, error))
    share, error = results[0]
    if share - error <= 50 or any(s + e < 50 for s, e in results):
        sys.exit("Not clearly stronger, so the Expert stays as it is.")
    known = json.loads(LIST.read_text())
    # Three players and more are one kind of game on the leaderboard, and the other games stay as they were.
    board, share = "base" if kind in SHARE else kind, 50 + (share - 50) * SHARE.get(kind, 1)
    rating = dict(known[-1]["rating"])
    rating[board] += round(400 * log10(share / (100 - share)))
    # The leaderboard of agents draws a base game 3 times in 15 and every expansion 5 times in 15.
    rating["every"] = round((3 * rating["base"] + 7 * rating["some"] + 5 * rating["all"]) / 15)
    where = dict(base="the base game with four or more players", three="the base game with three players", all="five or more expansions with Armada", some="the other mixes and teams")[kind]
    known.append(dict(name=f"Expert {len(known) + 1}", by=sys.argv[3] if len(sys.argv) > 3 else known[-1]["by"], since=datetime.now().astimezone().isoformat(timespec="seconds"), rating=rating,
                      about=f"A new network for {where}.", ahead={board: round(share, 2)}, deals={board: MIXES[kind][0][1]}))
    shutil.copyfile(new, expert.FILES[kind])
    LIST.write_text(json.dumps(known, indent=2, ensure_ascii=False) + "\n")
    print(f"{known[-1]['name']} is the new champion, with {rating[board]} in {where}.\n"
          "Now fit CHANCE in seven_wonders/expert.py with training/judge, run python3 -S tools/benchmark.py for Leaderboard → Scores, python3 -S tools/check_rating.py for the ratings and the tests, and release it.")


if __name__ == "__main__":
    main()
