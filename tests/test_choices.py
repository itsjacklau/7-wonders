"""How good someone's choices are counts in the rating of their first games."""
import json
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path[:0] = [str(Path(__file__).resolve().parents[1]), str(Path(__file__).parent)]
from seven_wonders import expert, ratings, rooms  # noqa: E402
from seven_wonders.table import Table  # noqa: E402
from test_game import FamilyRoom as Room  # noqa: E402


def room(**more):
    people = [dict(name=f"P{i}", uid=i + 1, wonder="", side="A", bot=False) for i in range(3)]
    return dict(seed=5, log=[], pending={}, phase="playing", expansions=["base"], players=people, round=1, timeouts={}, judged={}) | more


def play(r, choose, until=None):
    table = Table(r)
    while not table.done and (until is None or len(table.log) < until):
        for i in table.env.acting:
            r["pending"][str(i)] = choose(table, i)
        table.resolve(r)
    return table


def like_the_expert(table, i):
    best = expert.choose(table.env.game, i, table.env.options(i))
    same = [k for k, (a, _) in enumerate(table.options(i)) if (a.kind, a.card.name) == (best.kind, best.card.name)]
    return same[0]


class Choices(unittest.TestCase):
    def test_the_experts_own_choices_are_no_distance_away(self):
        r = room()
        table = play(r, lambda t, i: like_the_expert(t, i) if i == 0 else len(t.options(i)) - 1)
        rooms.record_result(r, table)
        gaps = {p["uid"]: p["gap"] for p in r["results"][0]["scores"]}
        self.assertLess(gaps[1], 0.02)
        self.assertGreater(min(gaps[2], gaps[3]), 0.4)
        self.assertNotIn("judged", r)
        self.assertEqual(sum("gap" in p for p in r["results"][0]["scores"]), 3)

    def test_moves_of_the_timer_and_of_bots_are_left_out(self):
        r = room(timeouts={"0": [1]})
        r["players"][2]["bot"] = True
        table = Table(r)
        r["pending"].update({"0": 0, "1": 0})
        table.resolve(r)
        self.assertEqual(set(r["judged"]), {"0"})

    def test_only_games_that_the_network_knows_are_judged(self):
        self.assertTrue(rooms.judges_choices({}))
        for rules in (dict(solo=True), dict(agents_only=True), dict(variants=["quick"]), dict(teams=True)):
            self.assertFalse(rooms.judges_choices(rules))
        with mock.patch.object(expert, "gap", side_effect=AssertionError):
            r = room()
            del r["judged"]
            play(r, lambda t, i: 0, until=2)

    def test_good_choices_count_first_and_then_fade(self):
        def rated(games, **more):
            scores = [dict(name="a", uid=1, vp=50, coins=0, **more), dict(name="b", uid=2, vp=50, coins=0)]
            *_, (_, _, after, _) = ratings.elo([dict(scores=scores, ended=k, expansions=[]) for k in range(games)])
            return after[0]
        self.assertGreater(rated(1, gap=0), rated(1))
        self.assertLess(rated(1, gap=0.9), rated(1))
        early, late = (rated(n, gap=0) - rated(n) for n in (5, 120))
        self.assertGreater(early, 1.5 * late)

    def test_the_scale_belongs_to_the_expert(self):
        saved = json.loads(Path(ratings.__file__).with_name("choices.json").read_text())
        self.assertEqual(saved["network"], expert.digest(), "The Expert changed. Run python3 -S tools/check_rating.py.")
        for expansions, kind in (([], "base"), (list(expert.MODULES), "all")):
            self.assertAlmostEqual(ratings.choices_rating(expansions, 0), saved[kind][0])
            self.assertGreater(ratings.choices_rating(expansions, 0.1), ratings.choices_rating(expansions, 0.5) + 200)


class WholeGame(Room):
    def test_a_finished_game_keeps_how_good_the_choices_were(self):
        host = self.register("Host")
        self.code = self.send("create", host, capacity=3, sides="A", mode="random", expansions=[])["code"]
        self.send("bot", host)
        self.send("bot", host)
        view = self.send("start", host)
        while view["phase"] == "playing":
            self.assertNotIn("judged", view)
            view = self.send("pick", host, step=view["step"], round=view["round"], index=0)
        room = json.loads((rooms.DATA / (self.code + ".json")).read_text())
        self.assertEqual(["gap" in p for p in sorted(room["results"][0]["scores"], key=lambda p: p["uid"] is None)], [True, False, False])
        self.assertNotIn("judged", room)


# Inheriting the helpers would also run every room test a second time.
for name in [n for n in dir(Room) if n.startswith("test_")]:
    setattr(WholeGame, name, None)
del Room

if __name__ == "__main__":
    unittest.main()
