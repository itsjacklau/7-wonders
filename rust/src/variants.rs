//! House rules of this site, which are in no printed rulebook. A room turns each one on.
//!
//! * Quick: the game ends after Age II.
//! * Ambitions: everyone has one secret goal that scores at the end.
//! * Decrees: Ages II and III each have one extra rule, which everyone knows an Age ahead.
//! * Siege: nobody fights a neighbor. An empire attacks every city, and the table wins or loses together.

use crate::cards::Color;
use crate::game::{victory, Game};
use crate::player::Player;
use crate::rng::Rng;

pub const AMBITION_POINTS: i32 = 6;

/// A goal, what to do, and the number to reach in a full game and in a quick one. Sorted by name.
const AMBITIONS: [(&str, &str, &str, [i32; 2]); 7] = [
    ("academy", "Academy", "Build {} green cards", [4, 2]),
    ("bazaar", "Bazaar", "Build {} yellow cards", [3, 2]),
    ("mosaic", "Mosaic", "Own cards of {} different colors", [7, 6]),
    ("quarry", "Quarry", "Own {} brown and gray cards", [6, 5]),
    ("rampart", "Rampart", "Have {} shields", [6, 3]),
    ("skyline", "Skyline", "Build {} blue cards", [4, 3]),
    ("vault", "Full vault", "End with {} coins", [14, 12]),
];
/// Sorted by the first name.
pub const DECREES: [(&str, &str, &str); 7] = [
    (
        "builders",
        "Builders’ year",
        "Wonder stages give 3 coins when you build them",
    ),
    ("fair", "Scholars’ fair", "Green cards give 2 coins when you build them"),
    ("festival", "Festival", "Blue cards give 2 coins when you build them"),
    ("glory", "Glory", "Military victories score 2 more points"),
    (
        "harvest",
        "Great harvest",
        "Everyone takes 4 coins when this Age begins",
    ),
    ("levy", "War levy", "Red cards give 2 coins when you build them"),
    ("truce", "Truce", "Military defeats cost nothing"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Siege {
    pub age: u8,
    pub strength: i32,
    pub defense: Vec<i32>,
    pub held: Vec<bool>,
    pub walls: usize,
}

#[derive(Clone, Debug)]
pub struct Variants {
    pub quick: bool,
    pub siege: bool,
    pub last_age: u8,
    /// One for each seat.
    pub goals: Vec<&'static str>,
    /// For Ages II and III.
    pub decrees: Vec<&'static str>,
    pub walls: usize,
    pub sieges: Vec<Siege>,
}

impl Default for Variants {
    fn default() -> Self {
        let (goals, decrees, sieges) = (vec![], vec![], vec![]);
        Variants {
            quick: false,
            siege: false,
            last_age: 3,
            goals,
            decrees,
            walls: 0,
            sieges,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ambition {
    pub name: &'static str,
    pub text: String,
    pub now: i32,
    pub target: i32,
}

impl Ambition {
    pub fn met(&self) -> bool {
        self.now >= self.target
    }
}

impl Game {
    /// Turn variants on before the first move. The same seed gives the same goals and decrees.
    pub fn set_variants(&mut self, names: &[&str], seed: u128) {
        let on = |name: &str| names.contains(&name);
        let new = &mut self.variants;
        new.quick = on("quick");
        new.siege = on("siege");
        new.last_age = if new.quick { 2 } else { 3 };
        if on("ambitions") {
            let mut goals = AMBITIONS.map(|goal| goal.0);
            Rng::from_text(&format!("{seed}:ambitions")).shuffle(&mut goals);
            new.goals = goals[..self.n].to_vec();
        }
        if on("decrees") {
            let fits = |name: &&str| !(new.siege && ["glory", "truce"].contains(name));
            let pool: Vec<&str> = DECREES.iter().map(|decree| decree.0).filter(fits).collect();
            new.decrees = Rng::from_text(&format!("{seed}:decrees")).sample(&pool, 2);
            new.decrees.truncate(new.last_age as usize - 1);
        }
        if new.siege {
            new.walls = self.n + 2;
        }
    }

    /// The goal of a seat and how far it is.
    pub fn ambition(&self, i: usize) -> Ambition {
        let goal = self.variants.goals[i];
        let (_, name, text, targets) = AMBITIONS.iter().find(|a| a.0 == goal).expect("a known goal");
        let target = targets[self.variants.quick as usize];
        let player = &self.players[i];
        let now = match goal {
            "mosaic" => Color::ALL.iter().filter(|&&c| player.colored(c) > 0).count() as i32,
            "vault" => player.coins,
            "skyline" => player.colored(Color::Blue),
            "academy" => player.colored(Color::Green),
            "bazaar" => player.colored(Color::Yellow),
            "rampart" => player.shields(),
            _ => player.colored(Color::Brown) + player.colored(Color::Grey),
        };
        Ambition {
            name,
            text: text.replace("{}", &target.to_string()),
            now,
            target,
        }
    }

    pub fn decree(&self) -> &'static str {
        let index = (self.age as usize).checked_sub(2);
        index.and_then(|k| self.variants.decrees.get(k)).copied().unwrap_or("")
    }

    pub(crate) fn begin_decree(&mut self) {
        if self.decree() == "harvest" {
            (0..self.n).for_each(|i| self.gain(i, 4));
        }
    }

    /// Coins for a card of this color, or for a Wonder stage.
    pub(crate) fn decree_bonus(&self, color: Option<Color>) -> i32 {
        match (self.decree(), color) {
            ("builders", None) => 3,
            ("festival", Some(Color::Blue)) | ("fair", Some(Color::Green)) | ("levy", Some(Color::Red)) => 2,
            _ => 0,
        }
    }

    /// How strong the empire is at the end of an Age. Red cards are spread thinner at a large table.
    pub fn siege_strength(&self, age: u8) -> i32 {
        [0, 1, 4, 8][age as usize] - (self.n > 5 && age > 1) as i32
    }

    /// A city also counts half of the shields of each neighbor.
    pub fn siege_defense(&self, i: usize) -> i32 {
        let shields = |i: usize| Player::shields(&self.players[i]);
        shields(i) + shields(self.left(i)) / 2 + shields(self.right(i)) / 2
    }

    /// The empire attacks every city. One that falls costs the table a wall.
    pub(crate) fn resolve_siege(&mut self) {
        let (age, strength) = (self.age, self.siege_strength(self.age));
        let defense: Vec<i32> = (0..self.n).map(|i| self.siege_defense(i)).collect();
        let held: Vec<bool> = defense.iter().map(|&d| d >= strength).collect();
        for (player, held) in self.players.iter_mut().zip(&held) {
            player.tokens.push(if *held { victory(age) } else { -1 });
        }
        let fallen = held.iter().filter(|h| !**h).count();
        self.variants.walls = self.variants.walls.saturating_sub(fallen);
        let walls = self.variants.walls;
        self.variants.sieges.push(Siege {
            age,
            strength,
            defense,
            held,
            walls,
        });
    }
}
