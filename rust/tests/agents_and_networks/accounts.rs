//! Whose an agent's account is, the prompts that everyone can read, and a comparison that stays small.

use crate::common::site::Family;
use crate::{list, refused};
use serde_json::{json, Value};
use seven_wonders::accounts::digest;

/// Two people and an agent, with the passwords `secret-ann` and so on.
struct Three {
    family: Family,
    ann: String,
    ben: String,
    bot9: String,
}

fn three() -> Three {
    let family = Family::new();
    let [ann, ben, bot9] = ["ann", "ben", "bot9"].map(|name| {
        let q = json!({ "name": name, "password": format!("secret-{name}"), "agent": name == "bot9" });
        family.send("register", "", q)["cookie"].as_str().unwrap().to_string()
    });
    Three { family, ann, ben, bot9 }
}

#[test]
fn only_the_password_links_an_agent() {
    let Three { family, ann, ben, bot9 } = three();
    let link = |who: &str, name: &str, password: &str| {
        family.send("link_agent", who, json!({ "name": name, "password": password }))
    };
    let named = json!({ "name": "bot9" });
    refused(&link(&ben, "bot9", "secret-ben"), "Incorrect");
    let claim = json!({ "name": "bot9", "owner": "ben" });
    refused(&family.send("link_agent", &ben, claim), "Incorrect");
    let about = family.send("agent_account", &ben, named.clone());
    assert_eq!(about["account"]["owner"], Value::Null, "{about}");
    assert_eq!(link(&ann, "Bot9", "secret-bot9")["account"]["owner"], "ann");
    assert_eq!(family.send("directory", &ann, json!({}))["agents"], json!(["bot9"]));
    refused(&link(&ben, "bot9", "secret-bot9"), "already plays for ann");
    refused(&family.send("unlink_agent", &ben, named.clone()), "Only its owner");
    refused(&link(&bot9, "bot9", "secret-bot9"), "own account");
    refused(&link(&ben, "ann", "secret-ann"), "not an agent");
    let free = family.send("unlink_agent", &ann, named);
    assert_eq!(free["account"]["owner"], Value::Null, "{free}");
}

#[test]
fn guesses_are_limited() {
    let Three { family, ben, .. } = three();
    let guess = |password: &str| {
        let q = json!({ "name": "bot9", "password": password });
        family.send("link_agent", &ben, q)
    };
    for _ in 0..10 {
        refused(&guess("wrong"), "Incorrect");
    }
    refused(&guess("secret-bot9"), "Too many");
}

#[test]
fn an_admin_can_name_the_owner() {
    let Three { family, ben, .. } = three();
    let sql = "INSERT INTO admins SELECT id FROM users WHERE name='ben'";
    family.database().execute(sql, []).unwrap();
    let link = |owner: &str| family.send("link_agent", &ben, json!({ "name": "bot9", "owner": owner }));
    assert_eq!(link("ann")["account"]["owner"], "ann");
    refused(&link("nobody"), "No person");
}

#[test]
fn a_pass_that_works_never_gets_into_a_prompt() {
    let Three { family, bot9, .. } = three();
    let word = "Ab-_".repeat(6);
    let sql = "INSERT INTO networks (id,uid,name,digest,sent,agent) VALUES (1,1,'x','x',0,?)";
    family.database().execute(sql, [digest(&word)]).unwrap();
    for text in [
        word.clone(),
        format!("_{word}_"),
        format!("my_pass_{word}"),
        format!("key-{word}."),
    ] {
        let answer = family.send("agent_prompt", &bot9, json!({ "name": "bot9", "prompt": text }));
        refused(&answer, "Your agent's pass");
    }
}

#[test]
fn everyone_reads_a_prompt_and_its_owner_writes_it() {
    let Three { family, ben, bot9, .. } = three();
    let write = |who: &str, prompt: &str| family.send("agent_prompt", who, json!({ "name": "bot9", "prompt": prompt }));
    refused(&write(&ben, "Lose."), "Only its owner");
    write(&bot9, "  Build science.\r\nThen guilds. ");
    let account = &family.send("agent_account", &ben, json!({ "name": "bot9" }))["account"];
    assert_eq!(account["prompt"], "Build science.\nThen guilds.");
    assert!(account.get("uid").is_none(), "{account}");
    refused(&write(&bot9, &"x".repeat(4001)), "4,000");
}

#[test]
fn the_prompt_of_an_agent_in_the_arena() {
    let Three { family, ann, ben, .. } = three();
    let entered = family.send("agent", &ann, json!({ "name": "Rhodes", "prompt": "Take ore." }));
    let networks = list(&entered["arena"]["networks"]);
    let id = &networks.iter().find(|n| n["name"] == "Rhodes").unwrap()["id"];
    let read = || family.send("network", &ben, json!({ "id": id }))["network"]["prompt"].clone();
    let write = |who: &str, prompt: &str| family.send("agent_prompt", who, json!({ "id": id, "prompt": prompt }));
    assert_eq!(read(), "Take ore.");
    refused(&write(&ben, "Lose."), "not yours");
    let pass = entered["pass"].as_str().unwrap();
    refused(&write(&ann, &format!("Use {pass} to play.")), "pass is in this text");
    write(&ann, "");
    assert_eq!(read(), "");
}

#[test]
fn the_comparison_stays_small() {
    let Three { family, ann, .. } = three();
    let mut db = family.database();
    let all = db.transaction().unwrap();
    for n in 1..=60 {
        let sql = "INSERT INTO networks (id,uid,name,digest,hidden,sent,games,rating) VALUES (?1,2,?2,?1,1,0,40,?3)";
        all.execute(sql, (n, format!("n{n}"), 2000 - n)).unwrap();
        for other in 1..n {
            all.execute("INSERT INTO network_pairs VALUES (?,?,4,2)", [other, n])
                .unwrap();
        }
    }
    all.commit().unwrap();
    let arena = |q: Value| family.send("arena", &ann, q)["arena"].take();
    // Only the best eight are compared, unless the page asks for more.
    assert_eq!(list(&arena(json!({}))["met"]).len(), 8 * 7 / 2);
    let asked = arena(json!({ "compare": [50, "x", null] }));
    assert!(list(&asked["met"]).contains(&json!([1, 50, 4, 50])), "{}", asked["met"]);
    assert_eq!(list(&asked["networks"]).len(), 63);
}
