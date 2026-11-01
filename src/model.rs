use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use serde::{Deserialize, Serialize};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn random_game_id() -> String {
    format!("G-{}", random_hex(4))
}

pub fn random_ticket_id() -> String {
    format!("T-{}", random_hex(4))
}

pub fn random_claim_id() -> String {
    format!("C-{}", random_hex(4))
}

pub fn random_player_id() -> String {
    format!("P-{}", random_hex(4).to_uppercase())
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Finished,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ClaimStatus {
    Pending,
    Winner,
    Rejected,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Category {
    #[serde(rename = "jaldi5")]
    Jaldi5,
    #[serde(rename = "row")]
    Row,
    #[serde(rename = "column")]
    Column,
    #[serde(rename = "fullhouse")]
    FullHouse,
}

pub const CATEGORY_ORDER: [Category; 4] = [
    Category::Jaldi5,
    Category::Row,
    Category::Column,
    Category::FullHouse,
];

impl Category {
    pub fn key(self) -> &'static str {
        match self {
            Category::Jaldi5 => "jaldi5",
            Category::Row => "row",
            Category::Column => "column",
            Category::FullHouse => "fullhouse",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Jaldi5 => "Quick 5 (Jaldi 5)",
            Category::Row => "Row",
            Category::Column => "Column",
            Category::FullHouse => "Full House",
        }
    }

    pub fn from_key(key: &str) -> Option<Category> {
        match key {
            "jaldi5" => Some(Category::Jaldi5),
            "row" => Some(Category::Row),
            "column" => Some(Category::Column),
            "fullhouse" => Some(Category::FullHouse),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Categories {
    pub jaldi5: bool,
    pub row: bool,
    pub column: bool,
    pub fullhouse: bool,
}

impl Default for Categories {
    fn default() -> Self {
        Categories {
            jaldi5: true,
            row: true,
            column: true,
            fullhouse: true,
        }
    }
}

impl Categories {
    pub fn enabled(&self) -> Vec<Category> {
        CATEGORY_ORDER
            .iter()
            .copied()
            .filter(|cat| self.get(*cat))
            .collect()
    }

    pub fn get(&self, cat: Category) -> bool {
        match cat {
            Category::Jaldi5 => self.jaldi5,
            Category::Row => self.row,
            Category::Column => self.column,
            Category::FullHouse => self.fullhouse,
        }
    }

    pub fn any_enabled(&self) -> bool {
        self.jaldi5 || self.row || self.column || self.fullhouse
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Winners {
    pub jaldi5: Option<String>,
    pub row: Option<String>,
    pub column: Option<String>,
    pub fullhouse: Option<String>,
}

impl Winners {
    pub fn get(&self, cat: Category) -> Option<&String> {
        match cat {
            Category::Jaldi5 => self.jaldi5.as_ref(),
            Category::Row => self.row.as_ref(),
            Category::Column => self.column.as_ref(),
            Category::FullHouse => self.fullhouse.as_ref(),
        }
    }

    pub fn set(&mut self, cat: Category, value: Option<String>) {
        match cat {
            Category::Jaldi5 => self.jaldi5 = value,
            Category::Row => self.row = value,
            Category::Column => self.column = value,
            Category::FullHouse => self.fullhouse = value,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Call {
    pub n: u8,
    pub at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ticket {
    pub id: String,
    pub grid: [[Option<u8>; 5]; 5],
    pub daubs: Vec<(u8, u8)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Player {
    pub id: String,
    pub ip: String,
    pub created_at: u64,
    pub tickets: Vec<Ticket>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Claim {
    pub id: String,
    pub player_id: String,
    pub category: Category,
    pub at: u64,
    pub status: ClaimStatus,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub number: u32,
    pub started_at: u64,
    pub status: Status,
    pub called: Vec<Call>,
    pub players: BTreeMap<String, Player>,
    pub claims: Vec<Claim>,
    pub winners: Winners,
}

impl Game {
    pub fn new() -> Self {
        Game {
            id: random_game_id(),
            number: 1,
            started_at: now_ms(),
            status: Status::Active,
            called: Vec::new(),
            players: BTreeMap::new(),
            claims: Vec::new(),
            winners: Winners::default(),
        }
    }
}

impl Default for Game {
    fn default() -> Self {
        Game::new()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub secret: String,
    pub categories: Categories,
    pub game: Game,
}

impl State {
    pub fn new() -> Self {
        State {
            secret: String::new(),
            categories: Categories::default(),
            game: Game::new(),
        }
    }
}

impl Default for State {
    fn default() -> Self {
        State::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_round_trips_keys() {
        for cat in CATEGORY_ORDER {
            assert_eq!(Category::from_key(cat.key()), Some(cat));
            assert!(!cat.label().is_empty());
        }
        assert_eq!(Category::from_key("nope"), None);
    }

    #[test]
    fn categories_enabled_order_is_stable() {
        let cats = Categories::default();
        assert_eq!(cats.enabled(), CATEGORY_ORDER.to_vec());
        let disabled = Categories {
            jaldi5: false,
            row: true,
            column: false,
            fullhouse: true,
        };
        assert_eq!(disabled.enabled(), vec![Category::Row, Category::FullHouse]);
    }
}
