//! How to pay for resources: what a city makes, and what it buys from its neighbors, the bank or players further away.

use crate::cards::{Resource, Slot};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seller {
    Own,
    Left,
    Right,
    Bank,
    FarLeft,
    FarRight,
}

impl Seller {
    pub fn name(self) -> &'static str {
        ["self", "left", "right", "bank", "far_left", "far_right"][self as usize]
    }
}

#[derive(Clone, Debug, Default)]
pub struct Payment {
    pub total: i32,
    pub left: i32,
    pub right: i32,
    /// Left and right: something was bought there for nothing. Hatshepsut still pays for that.
    pub free_sides: [bool; 2],
    pub goods: Vec<(Seller, Resource)>,
    /// Armada: coins to the players two seats to the left and right.
    pub far: [i32; 2],
}

impl Payment {
    pub fn traded(&self) -> i32 {
        self.left + self.right
    }

    /// How many neighbors something was bought from.
    pub fn sides(&self) -> i32 {
        (self.left > 0) as i32 + (self.right > 0) as i32
    }

    fn same(&self, other: &Payment) -> bool {
        let key = |p: &Payment| (p.total, p.left, p.right, p.free_sides, p.far);
        key(self) == key(other)
    }
}

/// Everything that a purchase depends on, except the prices.
#[derive(Clone, Debug, Default)]
pub struct Market {
    pub own: Vec<Slot>,
    pub left: Vec<Slot>,
    pub right: Vec<Slot>,
    /// Units that need not be paid.
    pub waivers: usize,
    /// Units that the bank sells for 1 coin each.
    pub bank: usize,
    /// Left and right: the Clandestine Wharf there takes 1 coin off the whole bill.
    pub wharfs: [bool; 2],
    /// Left and right: the first slot is a Wonder's own resource, and costs 1 coin less.
    pub starting_slots: [bool; 2],
    /// Sellers two seats away, with how many units they sell for 1 coin each.
    pub far: Vec<(Seller, Vec<Slot>, usize)>,
}

impl Market {
    fn slots(&self) -> Vec<(Seller, Slot)> {
        let of = |seller, slots: &[Slot]| slots.iter().map(move |&s| (seller, s)).collect::<Vec<_>>();
        let mut all = of(Seller::Own, &self.own);
        all.extend(of(Seller::Left, &self.left));
        all.extend(of(Seller::Right, &self.right));
        all.extend(std::iter::repeat_n((Seller::Bank, Slot::ANY), self.bank));
        all
    }
}

/// Each unit of a cost by itself.
pub(crate) fn units(required: &[(Resource, i32)]) -> Vec<Resource> {
    required
        .iter()
        .flat_map(|&(r, n)| std::iter::repeat_n(r, n.max(0) as usize))
        .collect()
}

type Price<'a> = &'a dyn Fn(Seller, Resource) -> i32;

/// The cheapest way to pay. Between equal ones it finds the same as the C rules, so the search keeps its order.
pub fn cheapest(required: &[(Resource, i32)], market: &Market, price: Price) -> Option<Payment> {
    let mut units = units(required);
    if units.len() <= market.waivers {
        return Some(Payment::default());
    }
    let slots = market.slots();
    let supply = |r: Resource| slots.iter().filter(|(_, s)| s.has(r)).count();
    units.sort_by_key(|&r| supply(r));
    if units.iter().filter(|&&r| supply(r) == 0).count() > market.waivers {
        return None;
    }
    let mut search = Cheapest {
        units,
        used: vec![false; slots.len()],
        slots,
        waivers: market.waivers,
        price,
        best: None,
    };
    search.next(0, [0, 0, 0], 0);
    search.best.map(|[total, left, right]| Payment {
        total,
        left,
        right,
        ..Payment::default()
    })
}

struct Cheapest<'a> {
    units: Vec<Resource>,
    slots: Vec<(Seller, Slot)>,
    used: Vec<bool>,
    waivers: usize,
    price: Price<'a>,
    best: Option<[i32; 3]>,
}

impl Cheapest<'_> {
    fn next(&mut self, i: usize, paid: [i32; 3], waived: usize) {
        if self.best.is_some_and(|best| paid[0] >= best[0]) {
            return;
        }
        if i == self.units.len() {
            self.best = Some(paid);
            return;
        }
        let resource = self.units[i];
        if waived < self.waivers {
            self.next(i + 1, paid, waived + 1);
        }
        let mut tried: Vec<(Seller, Slot)> = vec![];
        for j in 0..self.slots.len() {
            let slot = self.slots[j];
            if self.used[j] || !slot.1.has(resource) || tried.contains(&slot) {
                continue;
            }
            tried.push(slot);
            let mut now = paid;
            match slot.0 {
                Seller::Own => {}
                Seller::Bank => now[0] += 1,
                seller => {
                    let coins = (self.price)(seller, resource);
                    now[0] += coins;
                    now[if seller == Seller::Left { 1 } else { 2 }] += coins;
                }
            }
            self.used[j] = true;
            self.next(i + 1, now, waived);
            self.used[j] = false;
        }
    }
}

/// Every way to split a purchase between the neighbors that is worth offering, the cheapest first.
pub fn options(required: &[(Resource, i32)], market: &Market, price: Price) -> Vec<Payment> {
    let mut slots = market.slots();
    for (seller, production, _) in &market.far {
        slots.extend(production.iter().map(|&s| (*seller, s)));
    }
    let (own, left) = (market.own.len(), market.left.len());
    let starts: Vec<bool> = (0..slots.len())
        .map(|j| market.starting_slots[0] && j == own || market.starting_slots[1] && j == own + left)
        .collect();
    let mut kinds: Vec<(Seller, Slot, bool)> = vec![];
    let kind = slots
        .iter()
        .zip(&starts)
        .map(|(&(seller, slot), &start)| {
            let sign = (seller, slot, start);
            kinds.iter().position(|k| *k == sign).unwrap_or_else(|| {
                kinds.push(sign);
                kinds.len() - 1
            })
        })
        .collect();
    let mut search = Options {
        units: units(required),
        used: vec![false; slots.len()],
        taken: vec![0; kinds.len()],
        slots,
        starts,
        kind,
        market,
        price,
        bought: vec![],
        seen: HashSet::new(),
        best: vec![],
    };
    search.next(0, [0, 0, 0], 0);
    undominated(search.best)
}

type Position = (usize, [i32; 3], usize, Vec<u8>);

struct Options<'a> {
    units: Vec<Resource>,
    slots: Vec<(Seller, Slot)>,
    used: Vec<bool>,
    starts: Vec<bool>,
    /// Equal slots can stand in for each other, so what counts is how many of each kind are taken.
    kind: Vec<usize>,
    taken: Vec<u8>,
    market: &'a Market,
    price: Price<'a>,
    bought: Vec<(Seller, Resource)>,
    seen: HashSet<Position>,
    best: Vec<Payment>,
}

impl Options<'_> {
    fn next(&mut self, i: usize, paid: [i32; 3], waived: usize) {
        if !self.seen.insert((i, paid, waived, self.taken.clone())) {
            return;
        }
        if i == self.units.len() {
            return self.finish(paid);
        }
        let resource = self.units[i];
        if waived < self.market.waivers {
            self.next(i + 1, paid, waived + 1);
        }
        let mut tried: Vec<usize> = vec![];
        for j in 0..self.slots.len() {
            let ((seller, slot), kind) = (self.slots[j], self.kind[j]);
            if self.used[j] || !slot.has(resource) || tried.contains(&kind) {
                continue;
            }
            tried.push(kind);
            let limit = self.market.far.iter().find(|(far, ..)| *far == seller).map(|far| far.2);
            if limit.is_some_and(|limit| self.bought.iter().filter(|(at, _)| *at == seller).count() >= limit) {
                continue;
            }
            let mut coins = match seller {
                Seller::Own => 0,
                Seller::Left | Seller::Right => (self.price)(seller, resource),
                _ => 1,
            };
            if self.starts[j] {
                coins = (coins - 1).max(0);
            }
            let mut now = paid;
            now[0] += coins;
            match seller {
                Seller::Left => now[1] += coins,
                Seller::Right => now[2] += coins,
                _ => {}
            }
            self.used[j] = true;
            self.taken[kind] += 1;
            if seller != Seller::Own {
                self.bought.push((seller, resource));
            }
            self.next(i + 1, now, waived);
            if seller != Seller::Own {
                self.bought.pop();
            }
            self.taken[kind] -= 1;
            self.used[j] = false;
        }
    }

    fn finish(&mut self, [total, left, right]: [i32; 3]) {
        let off = |wharf: bool, paid: i32| (wharf && paid > 0) as i32;
        let (dl, dr) = (off(self.market.wharfs[0], left), off(self.market.wharfs[1], right));
        let (total, left, right) = (total - dl - dr, left - dl, right - dr);
        let used = |seller| {
            self.used
                .iter()
                .zip(&self.slots)
                .any(|(&busy, slot)| busy && slot.0 == seller)
        };
        let far = |seller| self.bought.iter().filter(|(at, _)| *at == seller).count() as i32;
        let found = Payment {
            total,
            left,
            right,
            free_sides: [left == 0 && used(Seller::Left), right == 0 && used(Seller::Right)],
            goods: self.bought.clone(),
            far: [far(Seller::FarLeft), far(Seller::FarRight)],
        };
        keep_cheaper(&mut self.best, found);
    }
}

/// Keep the cheapest payment of each split. The first of equals stays, and stays in its place.
pub fn keep_cheaper(best: &mut Vec<Payment>, found: Payment) {
    match best.iter_mut().find(|p| (p.left, p.right) == (found.left, found.right)) {
        Some(known) if found.total < known.total => *known = found,
        Some(_) => {}
        None => best.push(found),
    }
}

/// Leave out a payment when another gives nobody more, and costs no more.
pub fn undominated(all: Vec<Payment>) -> Vec<Payment> {
    let worse = |p: &Payment| {
        all.iter()
            .any(|q| !q.same(p) && q.left <= p.left && q.right <= p.right && q.total <= p.total)
    };
    let mut kept: Vec<Payment> = all.iter().filter(|p| !worse(p)).cloned().collect();
    kept.sort_by_key(|p| (p.total, p.left, p.right));
    kept
}
