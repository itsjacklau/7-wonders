"""Print the cards and decks of the Python server, for tests/cards.rs."""
import json
import random
import sys
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from seven_wonders.engine.cards.content import build_age_deck, deal_hands, deal_leaders, load_content
from seven_wonders.engine.session import Session
from seven_wonders.engine.text import effect_lines
from seven_wonders.table import lobby_boards

MODULES = ["leaders", "cities", "wonderpack", "edifice", "promos", "babel", "armada"]


def cost(c):
    return [c.coins, [[r.value, n] for r, n in c.resources.items()]]


def card(c):
    slots = [sorted(r.value for r in slot) for e in c.effects for slot in e.production()]
    return [c.name, c.color.value, cost(c.cost), c.age, c.expansion, len(c.effects), c.pays_stage, slots]


def words(content):
    """What each card and project says."""
    cards = [Session.card_info(SimpleNamespace(cards={c.name: c}), c.name) for c in content.cards + content.islands]
    return cards + [effect_lines(e.effects) for e in content.edifices]


def stage(s):
    return [cost(s.cost), len(s.effects), s.copy, len(s.choices)]


out = []
for mix in range(128):
    expansions = ["base"] + [m for k, m in enumerate(MODULES) if mix >> k & 1]
    content = load_content(*expansions)
    old = mix % 3 == 1
    if old:
        content.restore("before_revision_7")
    case = dict(expansions=expansions, old=old, cards=[card(c) for c in content.cards], islands=[card(c) for c in content.islands],
                wonders=[[w.name, w.side, [stage(s) for s in w.stages], w.any_order, w.extra_coins] for w in content.wonders],
                edifices=[[e.name, e.age, e.cost, e.penalty.coins, e.penalty.tokens] for e in content.edifices], deals=[],
                words=words(content), boards=None if old else json.dumps(lobby_boards(tuple(expansions)), ensure_ascii=False))
    for players in range(3, 8):
        rng = random.Random(mix * 10 + players)
        deal = []
        if "leaders" in expansions:
            hands, box = deal_leaders(content, players, rng)
            deal.append([[c.name for c in h] for h in hands + [box]])
        for age in (1, 2, 3):
            deal.append([[c.name for c in h] for h in deal_hands(build_age_deck(content, age, players, rng, 2), players)])
        case["deals"].append(deal)
    out.append(case)
print(json.dumps(out))
