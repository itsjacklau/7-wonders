//! The moves that a seat is offered, each with its price. Saved games name a move by its place in this list.

use crate::armada::END;
use crate::game::{Action, Decision, Game, Kind};
use crate::player::Track;
use crate::trade::Payment;

#[derive(Clone, Debug)]
pub struct Offer {
    pub action: Action,
    /// Everything that it costs, also what neighbors get.
    pub cost: i32,
    pub pay: Option<Payment>,
    /// The place of the stage on the board, from 1. 0 is none.
    pub place: usize,
    /// Free because of a chain.
    pub chain: bool,
    /// The part of the cost that the Tower of Babel asks for.
    pub tax: i32,
    /// The part of the cost that joins the project.
    pub join: i32,
    /// The coins for a discard.
    pub gain: Option<i32>,
    pub tile: Option<u8>,
    pub sail: Option<Track>,
}

impl Game {
    pub fn offers(&self, i: usize) -> Vec<Offer> {
        let hand = self.options(i);
        if hand.is_empty() {
            return vec![];
        }
        let player = &self.players[i];
        let legal = self.legal_actions(i, hand);
        let mut found = vec![];
        let mut add = |action: &Action, bank: i32, pay: Option<Payment>, place: usize, chain: bool, tax: i32| {
            let mut action = action.clone();
            let total = pay.as_ref().map_or(0, |p| p.total);
            if let Some(p) = pay.as_ref().filter(|p| p.total != 0) {
                action = action.paying(p.left, p.right);
            }
            let join = if action.join {
                self.join_cost(i).expect("an open project")
            } else {
                0
            };
            let gain = (action.kind == Kind::Discard && !action.sail).then(|| 3 + self.extra_coin(i) as i32);
            let sail = action.sail.then(|| self.fleet_for(i, &action).unwrap_or(Track::Yellow));
            let tile = (action.kind == Kind::Tower).then(|| action.stage.expect("a tile") as u8);
            found.push(Offer {
                cost: bank + join + total,
                action,
                pay,
                place,
                chain,
                tax,
                join,
                gain,
                tile,
                sail,
            });
        };
        let builds = self.decision.is_turn() || self.decision == Decision::LeaderBuild;
        for action in &legal {
            let card = &action.card;
            match action.kind {
                Kind::Wonder => {
                    for (k, (slot, pick)) in player.stage_options().into_iter().enumerate() {
                        let bank = self.stage_price(&player.slots[slot][pick].cost).1;
                        for action in [action.staged(k), action.staged(k).joining()] {
                            for pay in self.payment_options(i, &action) {
                                add(&action, bank, Some(pay), slot + 1, false, self.stage_tax());
                            }
                        }
                    }
                }
                Kind::Build if builds && card.pays_stage() => {
                    for (k, (slot, _)) in player.stage_options().into_iter().enumerate() {
                        let action = action.staged(k);
                        let bank = self.card_payment(i, card, Some(k)).map_or(0, |p| p.bank);
                        for pay in self.payment_options(i, &action) {
                            add(&action, bank, Some(pay), slot + 1, false, 0);
                        }
                    }
                }
                Kind::Build if builds => {
                    let chain = self.chain_source(i, card).is_some();
                    let bank = self.card_payment(i, card, None).expect("a legal build").bank;
                    for pay in self.payment_options(i, action) {
                        add(action, bank, Some(pay), 0, chain, self.build_tax(card, chain));
                    }
                }
                kind => {
                    // A free build saves the price, and never the tax. Answers that only look like cards have none.
                    let real = !card.expansion.is_empty() && self.decision != Decision::Penalty;
                    let tax = if kind == Kind::Free && real {
                        self.build_tax(card, false)
                    } else {
                        0
                    };
                    add(action, tax, None, 0, false, tax);
                }
            }
        }
        // These come last, so that moves already saved by their place keep their meaning.
        for (k, card) in hand.iter().enumerate() {
            if hand[..k].iter().any(|c| c.name == card.name) {
                continue;
            }
            for &tile in player.tiles.iter().filter(|&&tile| self.can_lay(i, tile)) {
                add(
                    &Action::new(Kind::Tower, card).staged(tile as usize),
                    0,
                    None,
                    0,
                    false,
                    0,
                );
            }
        }
        if player.shipyard.is_some() && self.decision.is_turn() {
            for action in &legal {
                let chain = action.kind == Kind::Build && self.chain_source(i, &action.card).is_some();
                if action.kind == Kind::Discard {
                    if player.fleets[Track::Yellow as usize] < END {
                        add(&action.sailing(), 0, None, 0, false, 0);
                    }
                } else if action.kind == Kind::Wonder {
                    for (k, (slot, _)) in player.stage_options().into_iter().enumerate() {
                        let action = action.staged(k).sailing();
                        let (bank, ways) = self.sail_options(i, &action);
                        ways.into_iter()
                            .for_each(|pay| add(&action, bank, Some(pay), slot + 1, false, self.stage_tax()));
                    }
                } else {
                    let (bank, ways) = self.sail_options(i, &action.sailing());
                    let named = self.chain_source(i, &action.card).is_some();
                    let tax = self.build_tax(&action.card, chain);
                    ways.into_iter()
                        .for_each(|pay| add(&action.sailing(), bank, Some(pay), 0, named, tax));
                }
            }
        }
        // Every move once more with Esteban's freeze.
        if self.can_freeze(i) {
            let frozen = |o: &Offer| Offer {
                action: Action {
                    freeze: true,
                    ..o.action.clone()
                },
                ..o.clone()
            };
            found.extend(found.iter().map(frozen).collect::<Vec<_>>());
        }
        found
    }
}
