"""The Expert plays every kind of game with its strongest network, and each champion is on record."""
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from seven_wonders import accounts, arena, expert, ratings, rooms


def table(expansions, teams=False, n=5):
    return mock.Mock(expansions=("base", *expansions), teams=teams, n=n)


class Champion(unittest.TestCase):
    def test_each_kind_of_game_has_its_network(self):
        everything = expert.MODULES
        for expansions, teams, kind in (([], False, "base"), (["leaders"], False, "some"), (everything, False, "all"), (everything, True, "some"),
                                        (everything[2:], False, "all"), (everything[:6], False, "some"), (everything[3:], False, "some")):
            self.assertEqual(expert.kind_of(table(expansions, teams)), kind, expansions)
        self.assertEqual([expert.kind_of(table([], n=n)) for n in (3, 4)], ["three", "base"])
        self.assertEqual(expert.kind_of(table(["leaders"], n=3)), "some")
        for kind, file in expert.FILES.items():
            arena.inspect(file.read_bytes())
            self.assertIn(kind, expert.CHANCE)

    def test_a_bot_table_plays_with_them(self):
        used = []
        real = expert.network
        with mock.patch.object(expert, "network", lambda kind: used.append(kind) or real(kind)):
            arena.play(["neural", "random", "random"], [], 1)
        self.assertEqual(set(used), {"three"})

    def test_ratings_only_go_up_and_the_first_stays(self):
        known = expert.champions()
        self.assertEqual(set(known[0]["rating"].values()), {2000})
        for before, after in zip(known, known[1:]):
            self.assertLess(before["since"], after["since"])
            self.assertGreater(after["rating"]["every"], before["rating"]["every"])
            for kind in before["rating"]:
                self.assertGreaterEqual(after["rating"][kind], before["rating"][kind])

    def test_an_older_game_counts_with_the_expert_of_its_time(self):
        first, last = expert.champions()[0], expert.champions()[-1]
        self.assertEqual(arena.bot_rating("neural", [], first["since"]), 2000)
        self.assertEqual(arena.bot_rating("neural", [], last["since"]), last["rating"]["base"])
        scores = [dict(name="Ann", uid=1, vp=60, coins=1, won=True), dict(name="Atlas", strategy="neural", vp=50, coins=1, won=False)]

        def gain(ended):
            *_, (_, _, _, changes) = ratings.elo([dict(scores=scores, ended=ended, expansions=[])])
            return changes[0]
        self.assertGreater(gain(last["since"]), gain(first["since"]))

    def test_networks_play_again_after_a_new_expert(self):
        with tempfile.TemporaryDirectory() as folder, accounts.database(Path(folder)) as db:
            arena.meet_new_expert(db)
            for number, agent in ((1, None), (2, "digest")):
                db.execute("INSERT INTO networks (id,uid,name,digest,hidden,sent,agent,games,rating) VALUES (?,1,?,?,1,0,?,30,1900)", (number, f"n{number}", str(number), agent))
                arena.count_pair(db, number, arena.EXPERT, 1)
            arena.meet_new_expert(db)
            self.assertEqual(db.execute("SELECT games FROM networks WHERE id=1").fetchone()[0], 30)
            with mock.patch.object(expert, "digest", return_value="new"):
                arena.meet_new_expert(db)
            self.assertEqual([r[0] for r in db.execute("SELECT games FROM networks WHERE id>0 ORDER BY id")], [0, 30])
            self.assertEqual([tuple(r) for r in db.execute("SELECT a,b FROM network_pairs")], [(arena.EXPERT, 2)])

    def test_the_coach_can_stay_with_the_owner(self):
        with mock.patch.object(rooms, "EXPERT_BOT", "everyone"), mock.patch.object(rooms, "COACH", "11"):
            self.assertTrue(rooms.may_use_expert(dict(id=5)))
            self.assertFalse(rooms.may_ask_expert({}, dict(id=5)))
            self.assertTrue(rooms.may_ask_expert({}, dict(id=11)))

    def test_only_the_expert_counts_as_the_champion(self):
        self.assertTrue(rooms.is_the_expert(dict(name="Atlas", strategy="neural")))
        for other in (dict(name="Ann", uid=1), dict(name="Atlas", strategy="adaptive"), dict(name="Atlas", strategy="neural", network=3)):
            self.assertFalse(rooms.is_the_expert(other))


if __name__ == "__main__":
    unittest.main()
