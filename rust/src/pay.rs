//! What a seat can afford, and every way in which it can pay.

use crate::cards::{Card, Color, Cost, Resource, Scope, Slot};
use crate::game::{named, Action, Decision, Game, Kind, Price, NO_DISCARD, NO_LEADER};
use crate::trade::{cheapest, keep_cheaper, options, undominated, Market, Payment, Seller};
use std::sync::Arc;

type Needs = [(Resource, i32)];

impl Game {
    /// What the seat makes, once for each way to use Catan's harbor.
    fn own_slots(&self, i: usize) -> Vec<Vec<Slot>> {
        let player = &self.players[i];
        let mut slots = player.production();
        slots.extend(player.private_production());
        let mut ways = vec![slots.clone()];
        if player
            .wonder
            .effects
            .iter()
            .any(|e| e.power == crate::cards::Power::Harbor)
        {
            let cards = player.for_sale();
            let mut seen = vec![];
            for (k, &a) in cards.iter().enumerate() {
                for &b in &cards[k + 1..] {
                    if a.0 & b.0 == 0 || seen.contains(&(a, b)) {
                        continue;
                    }
                    seen.push((a, b));
                    let mut rest = slots.clone();
                    for used in [a, b] {
                        rest.remove(rest.iter().position(|&s| s == used).expect("a slot of the city"));
                    }
                    rest.push(Slot::ANY);
                    ways.push(rest);
                }
            }
        }
        ways
    }

    fn market(&self, i: usize, waivers: usize) -> Market {
        let player = &self.players[i];
        let far = |(seller, count): (Seller, usize)| {
            let seat = self.at(i, if seller == Seller::FarLeft { 2 } else { -2 });
            (seller, self.players[seat].for_sale(), count)
        };
        Market {
            left: self.players[self.left(i)].for_sale(),
            right: self.players[self.right(i)].for_sale(),
            waivers,
            bank: player.bank_purchases() as usize,
            far: player.far_trades().into_iter().map(far).collect(),
            ..Market::default()
        }
    }

    /// The Cities cards that take a coin off one purchase.
    fn has_discounts(&self, i: usize) -> bool {
        let names = ["Smugglers Cache", "West Clandestine Wharf", "East Clandestine Wharf"];
        self.revision > 1 && names.iter().any(|name| self.players[i].has(name))
    }

    /// Every way to split a purchase between the neighbors, over every way to use the own production.
    pub fn ways(&self, i: usize, needs: &Needs, waivers: usize) -> Vec<Payment> {
        let (player, plain) = (&self.players[i], self.has_discounts(i));
        let mut market = self.market(i, waivers);
        if plain {
            market.wharfs = [
                player.has("West Clandestine Wharf"),
                player.has("East Clandestine Wharf"),
            ];
            let starts =
                |seat: usize| player.has("Smugglers Cache") && self.players[seat].wonder.starting_resource.is_some();
            market.starting_slots = [starts(self.left(i)), starts(self.right(i))];
        }
        let mut found = vec![];
        for own in self.own_slots(i) {
            market.own = own;
            for pay in options(needs, &market, &|side, r| player.price(side, r, plain)) {
                keep_cheaper(&mut found, pay);
            }
        }
        undominated(found)
    }

    /// The cheapest way to pay for resources. None if there is none.
    pub(crate) fn cheapest(&self, i: usize, cost: &Cost, waivers: usize) -> Option<Payment> {
        if cost.resources.is_empty() {
            return Some(Payment::default());
        }
        let player = &self.players[i];
        if self.has_discounts(i) || !player.far_trades().is_empty() {
            return self.ways(i, &cost.resources, waivers).into_iter().next();
        }
        let mut market = self.market(i, waivers);
        let pay = |own| {
            market.own = own;
            cheapest(&cost.resources, &market, &|side, r| player.price(side, r, false))
        };
        self.own_slots(i).into_iter().filter_map(pay).min_by_key(|p| p.total)
    }

    pub fn can_build_card(&self, i: usize, card: &Card) -> bool {
        self.card_payment(i, card, None).is_some()
    }

    /// The price of a card. None if the seat cannot build it. `stage` is the stage that Stevie builds.
    pub fn card_payment(&self, i: usize, card: &Card, stage: Option<usize>) -> Option<Price> {
        let player = &self.players[i];
        if player.has(&card.name) || card.pays_stage() && player.stage_options().is_empty() {
            return None;
        }
        let chained = self.chain_source(i, card).is_some();
        let (bank, pay) = if chained || player.builds_free(card) {
            (self.build_tax(card, chained), Payment::default())
        } else {
            let (cost, bank) = self.card_price(i, card, stage);
            (
                bank,
                self.cheapest(i, &cost, player.resource_discount(Some(card.color)))?,
            )
        };
        (bank + pay.total <= player.coins).then_some(Price { stage: None, bank, pay })
    }

    /// Stevie: the resources of a stage as coins. Without a pick, those of the cheapest stage.
    pub fn cash_price(&self, i: usize, option: Option<usize>) -> i32 {
        let price = |(slot, pick): (usize, usize)| {
            let (cost, coins) = self.stage_price(&self.players[i].slots[slot][pick].cost);
            coins + cost.resources.iter().map(|(_, n)| n).sum::<i32>()
        };
        let mut prices = self.players[i].stage_options().into_iter().map(price);
        match option {
            Some(k) => prices.nth(k).expect("an open stage"),
            None => prices.min().unwrap_or(0),
        }
    }

    /// The coins for a card, after the discounts of the seat and of its neighbors.
    fn coin_cost(&self, i: usize, card: &Card, stage: Option<usize>) -> i32 {
        let near = self.cities(i, Scope::Neighbours);
        let discount = self.players[i].coin_discount(card.color)
            + near
                .iter()
                .map(|&j| self.players[j].neighbor_coin_discount(card.color))
                .sum::<i32>();
        let price = match card.cost.coins {
            _ if card.pays_stage() => self.cash_price(i, stage),
            0 if card.color == Color::White => self.age as i32,
            coins => coins,
        };
        (price - discount).max(0)
    }

    /// The coins that the tower asks for when a card is built, even for free.
    pub fn build_tax(&self, card: &Card, chained: bool) -> i32 {
        let taxed = card.color == Color::Red && self.tile(1) || card.color == Color::Blue && self.tile(6);
        self.age as i32 * (taxed as i32 + (chained && self.tile(13)) as i32)
    }

    /// The resources and the coins for a card that is not free.
    pub fn card_price(&self, i: usize, card: &Card, stage: Option<usize>) -> (Cost, i32) {
        let coins = self.coin_cost(i, card, stage) + self.build_tax(card, false);
        if card.color == Color::Blue && self.tile(8) || card.color == Color::Purple && self.tile(23) {
            return (
                Cost::default(),
                coins + card.cost.resources.iter().map(|(_, n)| n).sum::<i32>(),
            );
        }
        if card.color == Color::Red && self.tile(2) {
            return (Cost::default(), coins);
        }
        (card.cost.clone(), coins)
    }

    pub fn stage_tax(&self) -> i32 {
        self.age as i32 * self.tile(16) as i32
    }

    pub fn stage_price(&self, cost: &Cost) -> (Cost, i32) {
        let coins = cost.coins + self.stage_tax();
        (if self.tile(15) { Cost::default() } else { cost.clone() }, coins)
    }

    /// The structure that makes a card free.
    pub fn chain_source(&self, i: usize, card: &Card) -> Option<&str> {
        if self.revision < 4 {
            let old = match card.name.as_str() {
                "Senate" => "Courthouse",
                "Arena" => "Stables",
                _ => "",
            };
            if !old.is_empty() {
                return self.players[i].has(old).then_some(old);
            }
        }
        let cities = self.cities(i, if self.tile(7) { Scope::Both } else { Scope::Own });
        let mut cards = cities.into_iter().flat_map(|j| &self.players[j].cards);
        cards
            .find(|c| c.chain_enables.contains(&card.name))
            .map(|c| c.name.as_str())
    }

    /// The first stage that can be paid, or the picked one.
    pub fn stage_payment(&self, i: usize, option: Option<usize>) -> Option<Price> {
        let player = &self.players[i];
        let mut open = player.stage_options();
        if let Some(k) = option {
            open = vec![*open.get(k)?];
        }
        let waivers = player.resource_discount(None);
        open.into_iter().find_map(|(slot, pick)| {
            let (cost, bank) = self.stage_price(&player.slots[slot][pick].cost);
            let pay = self.cheapest(i, &cost, waivers)?;
            (bank + pay.total <= player.coins).then_some(Price {
                stage: Some((slot, pick)),
                bank,
                pay,
            })
        })
    }

    /// Every way to split the trade of an action that the seat can afford, the cheapest first.
    pub fn payment_options(&self, i: usize, action: &Action) -> Vec<Payment> {
        let player = &self.players[i];
        if action.sail {
            return self.sail_options(i, action).1;
        }
        if action.join {
            let Some(cost) = self.join_cost(i).filter(|_| action.kind == Kind::Wonder) else {
                return vec![];
            };
            let bank = self.stage_payment(i, action.stage).map_or(0, |p| p.bank);
            let mut ways = self.payment_options(
                i,
                &Action {
                    join: false,
                    ..action.clone()
                },
            );
            ways.retain(|p| bank + p.total <= player.coins - cost);
            return ways;
        }
        let (price, cost, color) = match action.kind {
            Kind::Build => {
                let Some(price) = self.card_payment(i, &action.card, action.stage) else {
                    return vec![];
                };
                if self.chain_source(i, &action.card).is_some() || player.builds_free(&action.card) {
                    return vec![price.pay];
                }
                (price, self.card_price(i, &action.card, None).0, Some(action.card.color))
            }
            Kind::Wonder => {
                let Some(price) = self.stage_payment(i, action.stage) else {
                    return vec![];
                };
                let (slot, pick) = price.stage.expect("a stage");
                let cost = self.stage_price(&player.slots[slot][pick].cost).0;
                (price, cost, None)
            }
            _ => return vec![Payment::default()],
        };
        if price.pay.total == 0 {
            return vec![price.pay];
        }
        let mut ways = self.ways(i, &cost.resources, player.resource_discount(color));
        ways.retain(|p| price.bank + p.total <= player.coins);
        ways
    }

    /// Olympia builds this card free without using up the one free build of the Age.
    pub(crate) fn always_free(&self, i: usize, card: &Card) -> bool {
        let player = &self.players[i];
        let has = |name: &str| {
            player
                .powers()
                .any(|p| matches!(p, crate::cards::Power::Special { power } if power == name))
        };
        has("first-color") && player.colored(card.color) == 0
            || self.turn == 0 && has("first")
            || self.turn == self.last_turn && has("last")
    }

    /// The free build of Olympia, only where it saves something.
    pub fn can_build_free(&self, i: usize, card: &Card) -> bool {
        let player = &self.players[i];
        let tax = self.build_tax(card, false);
        if player.has(&card.name) || card.color == Color::White || tax > player.coins {
            return false;
        }
        if self.teams && self.chain_source(i, card).is_some() {
            return false; // a team must build through its chain
        }
        if self.always_free(i, card) {
            return true;
        }
        if player.free_builds_used == 0 && card.color == Color::Black && player.leads("Caligula") {
            return true;
        }
        player.free_builds_left() > 0
            && self
                .card_payment(i, card, None)
                .is_none_or(|price| price.bank + price.pay.total > tax)
    }

    /// Everything a seat may do with the cards it chooses from. The order is part of saved games.
    pub fn legal_actions(&self, i: usize, hand: &[Arc<Card>]) -> Vec<Action> {
        let all = |kind: Kind| hand.iter().map(|c| Action::new(kind, c)).collect();
        match self.decision {
            Decision::Loss | Decision::Victory | Decision::Penalty | Decision::Choice | Decision::Tile => {
                all(Kind::Free)
            }
            Decision::Draft | Decision::CopyLeader | Decision::EntombLeader => all(Kind::Build),
            Decision::LeaderBuild => {
                let mut found: Vec<Action> = all(Kind::Build);
                found.retain(|a| self.can_build_card(i, &a.card));
                found.push(Action::new(Kind::Skip, &named(NO_LEADER, Color::White)));
                found
            }
            Decision::DiscardBuild => {
                let mut found: Vec<Action> = vec![];
                for card in hand {
                    let again = found.iter().any(|a| a.card.name == card.name);
                    let player = &self.players[i];
                    if !again && !player.has(&card.name) && self.build_tax(card, false) <= player.coins {
                        found.push(Action::new(Kind::Free, card));
                    }
                }
                found.push(Action::new(Kind::Skip, &named(NO_DISCARD, Color::White)));
                found
            }
            Decision::Play | Decision::LastCard | Decision::Recruit => {
                let stage = self.stage_payment(i, None).is_some();
                let mut found = vec![];
                for card in hand {
                    let mut add = |kind: Kind, may: bool| found.extend(may.then(|| Action::new(kind, card)));
                    add(Kind::Build, self.can_build_card(i, card));
                    add(Kind::Free, self.can_build_free(i, card));
                    add(Kind::Wonder, stage);
                    add(Kind::Discard, true);
                }
                found
            }
        }
    }
}
