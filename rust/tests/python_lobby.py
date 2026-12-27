"""Random requests in waiting rooms and what the Python server makes of them, for tests/lobby.rs.

Both servers get the same random numbers here. python_lobby.py FIRST COUNT
"""
import copy
import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from seven_wonders import lobby
from seven_wonders.table import EXPANSIONS


class Dice:
    """Stands in for the module ``secrets``."""

    def __init__(self, seed):
        self.rng = random.Random(seed)
        self.choice = self.rng.choice

    def SystemRandom(self):
        return self.rng

    def token_hex(self, size):
        return f"{self.rng.getrandbits(8 * size):0{2 * size}x}"


def form(rng):
    """The create form, now and then with something that no page sends."""
    q = dict(
        title=rng.choice(["", "  Tuesday  ", "x" * 50, None, 7]), ranked=rng.choice([None, False, True, "base", "all", "some"]),
        capacity=rng.choice([3, 4, 5, 6, 7, 7, 8, "4", None]), mode=rng.choice(["random", "pick", "draft", "choice", "choice", "best"]),
        sides=rng.choice(["free", "free", "A", "B", "C"]), pace=rng.choice(["off", "blitz", "days", "slow"]), seating=rng.choice(["random", "fixed", "x"]),
        expert=rng.choice([True, False, 1]), bonus=rng.choice([True, False]), teams=rng.choice([True, False, "yes"]), choice_count=rng.choice([2, 3, 3, 4, 2.5]),
        expansions=[e for e in [*EXPANSIONS, "moon"] if rng.random() < 0.4], variants=[v for v in ("quick", "ambitions", "decrees", "siege", "x") if rng.random() < 0.15],
    )
    return {k: v for k, v in q.items() if rng.random() < 0.45}


def valid_form(rng):
    while True:
        q = form(rng)
        try:
            return q, lobby.room_options(q)
        except (ValueError, TypeError):
            pass


def person(rng, room, k):
    p = dict(name=f"Person {k}", uid=k, avatar=rng.randrange(55), bot=False, wonder="", side=None if room["sides"] == "free" else room["sides"], ready=rng.random() < 0.5)
    return p | (dict(agent=True) if rng.random() < 0.2 else {})


def act(rng, room, step):
    """One request: its name, what it needs and its answer."""
    seats = len(room["players"])
    op = rng.choice(["bot", "bot", "join", "join", "options", "options", "shuffle", "teams", "deal", "draft", "reset", "take", "take"])
    if op == "bot":
        given = rng.choice([dict(strategy="greedy"), dict(strategy="neural", network=3)])
        return op, given, lambda: lobby.add_bot(room, **given)
    if op == "join":
        if seats >= room["capacity"]:
            return "look", None, lambda: None
        given = person(rng, room, step)

        def join():
            room["players"].append(copy.deepcopy(given))
            lobby.assign_packet(room, room["players"][-1])
        return op, given, join
    if op == "options":
        given = valid_form(rng)[1]
        return op, given, lambda: lobby.change_options(room, copy.deepcopy(given))
    if op == "teams" and seats not in (4, 6):
        op = "shuffle"
    if op == "take":  # someone keeps a Wonder of their offer, or a seat becomes free
        seat = rng.randrange(1, seats) if seats > 1 else 0
        offer = lobby.draft_offer(room, seat)
        if offer:
            return op, [seat, offer[0]], lambda: room["players"][seat].update(wonder=offer[0])
        if seat:
            return "leave", seat, lambda: room["players"].pop(seat)
        return "look", None, lambda: None
    if op == "deal" and room["mode"] != "choice":
        op = "draft"
    return op, None, dict(shuffle=lobby.shuffle_seats, teams=lobby.seat_teams, deal=lobby.deal_wonders, draft=lobby.start_draft, reset=lobby.reset_draft).get(op) and (
        lambda: dict(shuffle=lobby.shuffle_seats, teams=lobby.seat_teams, deal=lobby.deal_wonders, draft=lobby.start_draft, reset=lobby.reset_draft)[op](room))


def play(seed):
    rng = random.Random(f"lobby {seed}")
    lobby.secrets = Dice(seed)
    forms = []
    for _ in range(40):
        q = form(rng)
        try:
            forms.append([q, dict(ok=lobby.room_options(q))])
        except ValueError as e:
            forms.append([q, dict(refused=str(e))])
        except TypeError:
            forms.append([q, "broken"])
    _, options = valid_form(rng)
    room = dict(options, players=[], phase="lobby")
    if room["mode"] == "choice":
        try:
            lobby.deal_wonders(room)
        except ValueError:
            room.update(mode="pick")
            room.pop("choice_count")
    lobby.secrets = Dice(seed)
    room["players"].append(person(rng, room, 100))
    lobby.assign_packet(room, room["players"][0])
    start, steps = copy.deepcopy(room), []
    for step in range(25):
        op, given, do = act(rng, room, step)
        before = copy.deepcopy(room)
        try:
            do()
            answer = None
        except ValueError as e:
            answer = str(e)
            # The server does not save a room after a refusal. The dice go on.
            room.clear()
            room.update(before)
        seats = range(len(room["players"]))
        steps.append(dict(op=op, given=copy.deepcopy(given), answer=answer, room=copy.deepcopy(room), drafting=lobby.draft_seats(room), offers=[lobby.draft_offer(room, i) for i in seats],
                          boards=[list(lobby.offered_boards(room, room["players"][i], lobby.lobby_boards(tuple(room["expansions"])))) for i in seats]))
    return dict(seed=seed, forms=forms, start=start, steps=steps, pools=lobby.board_pools() if seed == 0 else None,
                boards=lobby.lobby_boards(("base", *EXPANSIONS)) if seed == 0 else None)


if __name__ == "__main__":
    first, count = map(int, sys.argv[1:3])
    for seed in range(first, first + count):
        print(json.dumps(play(seed)))
