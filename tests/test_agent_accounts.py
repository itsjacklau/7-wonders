"""Whose an agent's account is, the prompts that everyone can read, and a comparison that stays small."""
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from seven_wonders import accounts, arena, rooms


class AgentAccounts(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        # The real one is slow on purpose, which says nothing about these rules.
        quick = mock.patch.object(accounts, "verifier", lambda password, salt: salt + password.encode())
        quick.start()
        self.addCleanup(quick.stop)
        for name, value in (("DATA", Path(folder.name)), ("attempts", {}), ("social", {})):
            patch = mock.patch.object(rooms, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        self.key = {name: rooms.api(dict(op="register", name=name, password=f"secret-{name}", agent=name == "bot9"))["_cookie"] for name in ("ann", "ben", "bot9")}

    def ask(self, who, op, **q):
        return rooms.api(dict(q, op=op), self.key[who])

    def refused(self, *args, **q):
        with self.assertRaises(ValueError) as caught:
            self.ask(*args, **q)
        return str(caught.exception)

    def test_only_the_password_links_an_agent(self):
        self.assertIn("Incorrect", self.refused("ben", "link_agent", name="bot9", password="secret-ben"))
        self.assertIn("Incorrect", self.refused("ben", "link_agent", name="bot9", owner="ben"))
        self.assertIsNone(self.ask("ben", "agent_account", name="bot9")["account"]["owner"])
        self.assertEqual(self.ask("ann", "link_agent", name="Bot9", password="secret-bot9")["account"]["owner"], "ann")
        self.assertEqual(self.ask("ann", "directory")["agents"], ["bot9"])
        self.assertIn("already plays for ann", self.refused("ben", "link_agent", name="bot9", password="secret-bot9"))
        self.assertIn("Only its owner", self.refused("ben", "unlink_agent", name="bot9"))
        self.assertIn("own account", self.refused("bot9", "link_agent", name="bot9", password="secret-bot9"))
        self.assertIn("not an agent", self.refused("ben", "link_agent", name="ann", password="secret-ann"))
        self.assertIsNone(self.ask("ann", "unlink_agent", name="bot9")["account"]["owner"])

    def test_guesses_are_limited(self):
        for _ in range(10):
            self.refused("ben", "link_agent", name="bot9", password="wrong")
        self.assertIn("Too many", self.refused("ben", "link_agent", name="bot9", password="secret-bot9"))

    def test_an_admin_can_name_the_owner(self):
        with accounts.database(rooms.DATA) as db:
            db.execute("INSERT INTO admins SELECT id FROM users WHERE name='ben'")
        self.assertEqual(self.ask("ben", "link_agent", name="bot9", owner="ann")["account"]["owner"], "ann")
        self.assertIn("No person", self.refused("ben", "link_agent", name="bot9", owner="nobody"))

    def test_a_pass_that_works_never_gets_into_a_prompt(self):
        word = "Ab-_" * 6
        with accounts.database(rooms.DATA) as db:
            db.execute("INSERT INTO networks (id,uid,name,digest,sent,agent) VALUES (1,1,'x','x',0,?)", (accounts.sha256(word.encode()).hexdigest(),))
        for text in (word, f"_{word}_", f"my_pass_{word}", f"key-{word}."):
            self.assertIn("Your agent's pass", self.refused("bot9", "agent_prompt", name="bot9", prompt=text))

    def test_a_change_during_a_read_is_not_lost(self):
        read = accounts.agent_owners

        def slow(db):
            found = read(db)
            rooms.accounts_changed()  # someone links an agent now
            return found

        rooms.social.clear()
        with mock.patch.object(accounts, "agent_owners", slow):
            self.assertEqual(len(rooms.about_accounts()), 3)
        self.assertEqual(rooms.social, {})

    def test_everyone_reads_a_prompt_and_its_owner_writes_it(self):
        self.assertIn("Only its owner", self.refused("ben", "agent_prompt", name="bot9", prompt="Lose."))
        self.ask("bot9", "agent_prompt", name="bot9", prompt="  Build science.\r\nThen guilds. ")
        self.assertEqual(self.ask("ben", "agent_account", name="bot9")["account"]["prompt"], "Build science.\nThen guilds.")
        self.assertIn("4,000", self.refused("bot9", "agent_prompt", name="bot9", prompt="x" * 4001))
        self.assertNotIn("uid", self.ask("ben", "agent_account", name="bot9")["account"])

    def test_the_prompt_of_an_agent_in_the_arena(self):
        entered = self.ask("ann", "agent", name="Rhodes", prompt="Take ore.")
        number = next(n["id"] for n in entered["arena"]["networks"] if n["name"] == "Rhodes")
        self.assertEqual(self.ask("ben", "network", id=number)["network"]["prompt"], "Take ore.")
        self.assertIn("not yours", self.refused("ben", "agent_prompt", id=number, prompt="Lose."))
        self.assertIn("pass is in this text", self.refused("ann", "agent_prompt", id=number, prompt=f"Use {entered['pass']} to play."))
        self.ask("ann", "agent_prompt", id=number, prompt="")
        self.assertEqual(self.ask("ben", "network", id=number)["network"]["prompt"], "")

    def test_the_comparison_stays_small(self):
        with accounts.database(rooms.DATA) as db:
            for n in range(1, 61):
                db.execute("INSERT INTO networks (id,uid,name,digest,hidden,sent,games,rating) VALUES (?,2,?,?,1,0,40,?)", (n, f"n{n}", str(n), 2000 - n))
                for other in range(1, n):
                    db.execute("INSERT INTO network_pairs VALUES (?,?,4,2)", (other, n))
            db.commit()
            ann = dict(id=1, admin=False)
            self.assertEqual(len(arena.standings(db, ann)["met"]), 8 * 7 // 2)
            asked = arena.standings(db, ann, [50, "x", None])
            self.assertIn([1, 50, 4, 50], asked["met"])
            self.assertEqual(len(asked["networks"]), 63)


if __name__ == "__main__":
    unittest.main()
