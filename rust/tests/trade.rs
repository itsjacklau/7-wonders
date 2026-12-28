//! Random purchases are paid as before: the same cheapest way, and the same choices in the same order.

use serde_json::{json, Value};
use seven_wonders::cards::{Resource, Slot};
use seven_wonders::trade::{cheapest, options, Market, Payment, Seller};
use std::collections::HashMap;

mod common;
use common::recorded::{each, same};

const SELLERS: [(&str, Seller); 5] = [
    ("left", Seller::Left),
    ("right", Seller::Right),
    ("bank", Seller::Bank),
    ("far_left", Seller::FarLeft),
    ("far_right", Seller::FarRight),
];

fn resource(name: &Value) -> Resource {
    Resource::ALL.into_iter().find(|r| *name == r.name()).unwrap()
}

fn seller(name: &Value) -> Seller {
    SELLERS.iter().find(|(n, _)| name == n).unwrap().1
}

fn slots(from: &Value) -> Vec<Slot> {
    from.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_array().unwrap().iter().map(resource).collect())
        .collect()
}

fn shown(p: &Payment) -> Value {
    let name = |s: Seller| SELLERS.iter().find(|(_, at)| *at == s).unwrap().0;
    let goods: Vec<_> = p.goods.iter().map(|(s, r)| json!([name(*s), r.name()])).collect();
    json!([p.total, p.left, p.right, p.free_sides, goods, p.far])
}

#[test]
fn pays_as_before() {
    each("trade", |case| {
        let rows = |key: &str| case[key].as_array().unwrap().iter();
        let need: Vec<_> = rows("need")
            .map(|r| (resource(&r[0]), r[1].as_i64().unwrap() as i32))
            .collect();
        let prices: HashMap<_, _> = rows("prices")
            .map(|r| ((seller(&r[0]), resource(&r[1])), r[2].as_i64().unwrap() as i32))
            .collect();
        let sides = |key: &str| ["left", "right"].map(|side| rows(key).any(|s| s == side));
        let market = Market {
            own: slots(&case["own"]),
            left: slots(&case["left"]),
            right: slots(&case["right"]),
            waivers: case["waivers"].as_u64().unwrap() as usize,
            bank: case["bank"].as_u64().unwrap() as usize,
            wharfs: sides("wharfs"),
            starting_slots: sides("starts"),
            far: rows("far")
                .map(|f| (seller(&f[0]), slots(&f[1]), f[2].as_u64().unwrap() as usize))
                .collect(),
        };
        let price = |side: Seller, r: Resource| prices[&(side, r)];
        let best = json!(cheapest(&need, &market, &price).as_ref().map(shown));
        same(&format!("best of {case}"), &best, &case["best"])?;
        let ways = options(&need, &market, &price).iter().map(shown).collect();
        same(&format!("ways of {case}"), &ways, &case["ways"])
    });
}
