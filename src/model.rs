use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use rand::{Rng, RngExt};
use serde::{Deserialize, Serialize};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn random_game_id() -> String {
    format!("G-{}-{}", now_ms(), random_hex(4))
}

pub fn random_ticket_id() -> String {
    format!("T-{}", random_hex(4))
}

pub fn random_claim_id() -> String {
    format!("C-{}", random_hex(4))
}

pub fn random_player_id() -> String {
    rand::rng().random_range(10_000..100_000).to_string()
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

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GameKind {
    #[default]
    Bingo,
    Trivia,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TriviaPhase {
    #[default]
    Idle,
    Answering,
    Revealed,
    Done,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    #[serde(rename = "jaldi5")]
    Jaldi5,
    #[serde(rename = "row1")]
    Row1,
    #[serde(rename = "row2")]
    Row2,
    #[serde(rename = "row3")]
    Row3,
    #[serde(rename = "row4")]
    Row4,
    #[serde(rename = "row5")]
    Row5,
    #[serde(rename = "col1")]
    Col1,
    #[serde(rename = "col2")]
    Col2,
    #[serde(rename = "col3")]
    Col3,
    #[serde(rename = "col4")]
    Col4,
    #[serde(rename = "col5")]
    Col5,
    #[serde(rename = "diagdown")]
    DiagDown,
    #[serde(rename = "diagup")]
    DiagUp,
    #[serde(rename = "fullhouse")]
    FullHouse,
}

pub const CATEGORY_ORDER: [Category; 14] = [
    Category::Jaldi5,
    Category::Row1,
    Category::Row2,
    Category::Row3,
    Category::Row4,
    Category::Row5,
    Category::Col1,
    Category::Col2,
    Category::Col3,
    Category::Col4,
    Category::Col5,
    Category::DiagDown,
    Category::DiagUp,
    Category::FullHouse,
];

/// Bumped when the category set changes; stored state below this is migrated.
pub const CATEGORY_SCHEMA: u32 = 3;

impl Category {
    pub fn key(self) -> &'static str {
        match self {
            Category::Jaldi5 => "jaldi5",
            Category::Row1 => "row1",
            Category::Row2 => "row2",
            Category::Row3 => "row3",
            Category::Row4 => "row4",
            Category::Row5 => "row5",
            Category::Col1 => "col1",
            Category::Col2 => "col2",
            Category::Col3 => "col3",
            Category::Col4 => "col4",
            Category::Col5 => "col5",
            Category::DiagDown => "diagdown",
            Category::DiagUp => "diagup",
            Category::FullHouse => "fullhouse",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Jaldi5 => "Quick 5 (Jaldi 5)",
            Category::Row1 => "Row 1",
            Category::Row2 => "Row 2",
            Category::Row3 => "Row 3",
            Category::Row4 => "Row 4",
            Category::Row5 => "Row 5",
            Category::Col1 => "Column B",
            Category::Col2 => "Column I",
            Category::Col3 => "Column N",
            Category::Col4 => "Column G",
            Category::Col5 => "Column O",
            Category::DiagDown => "Diagonal ↘",
            Category::DiagUp => "Diagonal ↗",
            Category::FullHouse => "Full House",
        }
    }

    pub fn from_key(key: &str) -> Option<Category> {
        match key {
            "jaldi5" => Some(Category::Jaldi5),
            "row1" => Some(Category::Row1),
            "row2" => Some(Category::Row2),
            "row3" => Some(Category::Row3),
            "row4" => Some(Category::Row4),
            "row5" => Some(Category::Row5),
            "col1" => Some(Category::Col1),
            "col2" => Some(Category::Col2),
            "col3" => Some(Category::Col3),
            "col4" => Some(Category::Col4),
            "col5" => Some(Category::Col5),
            "diagdown" => Some(Category::DiagDown),
            "diagup" => Some(Category::DiagUp),
            "fullhouse" => Some(Category::FullHouse),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Categories {
    pub jaldi5: bool,
    pub row1: bool,
    pub row2: bool,
    pub row3: bool,
    pub row4: bool,
    pub row5: bool,
    pub col1: bool,
    pub col2: bool,
    pub col3: bool,
    pub col4: bool,
    pub col5: bool,
    pub diagdown: bool,
    pub diagup: bool,
    pub fullhouse: bool,
}

impl Default for Categories {
    fn default() -> Self {
        Categories {
            jaldi5: false,
            row1: true,
            row2: true,
            row3: true,
            row4: true,
            row5: true,
            col1: true,
            col2: true,
            col3: true,
            col4: true,
            col5: true,
            diagdown: false,
            diagup: false,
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
            Category::Row1 => self.row1,
            Category::Row2 => self.row2,
            Category::Row3 => self.row3,
            Category::Row4 => self.row4,
            Category::Row5 => self.row5,
            Category::Col1 => self.col1,
            Category::Col2 => self.col2,
            Category::Col3 => self.col3,
            Category::Col4 => self.col4,
            Category::Col5 => self.col5,
            Category::DiagDown => self.diagdown,
            Category::DiagUp => self.diagup,
            Category::FullHouse => self.fullhouse,
        }
    }

    pub fn set(&mut self, cat: Category, value: bool) {
        match cat {
            Category::Jaldi5 => self.jaldi5 = value,
            Category::Row1 => self.row1 = value,
            Category::Row2 => self.row2 = value,
            Category::Row3 => self.row3 = value,
            Category::Row4 => self.row4 = value,
            Category::Row5 => self.row5 = value,
            Category::Col1 => self.col1 = value,
            Category::Col2 => self.col2 = value,
            Category::Col3 => self.col3 = value,
            Category::Col4 => self.col4 = value,
            Category::Col5 => self.col5 = value,
            Category::DiagDown => self.diagdown = value,
            Category::DiagUp => self.diagup = value,
            Category::FullHouse => self.fullhouse = value,
        }
    }

    pub fn any_enabled(&self) -> bool {
        CATEGORY_ORDER.iter().any(|cat| self.get(*cat))
    }

    /// Parse a comma-separated list of category keys; listed categories are
    /// enabled and everything else is disabled.
    pub fn from_csv(value: &str) -> Result<Categories, String> {
        let mut categories = Categories::default();
        for category in CATEGORY_ORDER {
            categories.set(category, false);
        }
        for token in value
            .split(',')
            .map(str::trim)
            .filter(|token| !token.is_empty())
        {
            let category =
                Category::from_key(token).ok_or_else(|| format!("unknown category '{token}'"))?;
            categories.set(category, true);
        }
        if !categories.any_enabled() {
            return Err("at least one category must be listed".to_string());
        }
        Ok(categories)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Winners {
    pub jaldi5: Option<String>,
    pub row1: Option<String>,
    pub row2: Option<String>,
    pub row3: Option<String>,
    pub row4: Option<String>,
    pub row5: Option<String>,
    pub col1: Option<String>,
    pub col2: Option<String>,
    pub col3: Option<String>,
    pub col4: Option<String>,
    pub col5: Option<String>,
    pub diagdown: Option<String>,
    pub diagup: Option<String>,
    pub fullhouse: Option<String>,
}

impl Winners {
    pub fn get(&self, cat: Category) -> Option<&String> {
        match cat {
            Category::Jaldi5 => self.jaldi5.as_ref(),
            Category::Row1 => self.row1.as_ref(),
            Category::Row2 => self.row2.as_ref(),
            Category::Row3 => self.row3.as_ref(),
            Category::Row4 => self.row4.as_ref(),
            Category::Row5 => self.row5.as_ref(),
            Category::Col1 => self.col1.as_ref(),
            Category::Col2 => self.col2.as_ref(),
            Category::Col3 => self.col3.as_ref(),
            Category::Col4 => self.col4.as_ref(),
            Category::Col5 => self.col5.as_ref(),
            Category::DiagDown => self.diagdown.as_ref(),
            Category::DiagUp => self.diagup.as_ref(),
            Category::FullHouse => self.fullhouse.as_ref(),
        }
    }

    pub fn set(&mut self, cat: Category, value: Option<String>) {
        match cat {
            Category::Jaldi5 => self.jaldi5 = value,
            Category::Row1 => self.row1 = value,
            Category::Row2 => self.row2 = value,
            Category::Row3 => self.row3 = value,
            Category::Row4 => self.row4 = value,
            Category::Row5 => self.row5 = value,
            Category::Col1 => self.col1 = value,
            Category::Col2 => self.col2 = value,
            Category::Col3 => self.col3 = value,
            Category::Col4 => self.col4 = value,
            Category::Col5 => self.col5 = value,
            Category::DiagDown => self.diagdown = value,
            Category::DiagUp => self.diagup = value,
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
    #[serde(default)]
    pub name: Option<String>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TriviaDifficulty {
    Easy,
    Medium,
    Hard,
}

pub const TRIVIA_DIFFICULTIES: [TriviaDifficulty; 3] = [
    TriviaDifficulty::Easy,
    TriviaDifficulty::Medium,
    TriviaDifficulty::Hard,
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TriviaConfig {
    pub categories: Vec<String>,
    pub difficulties: Vec<TriviaDifficulty>,
    pub question_count: u8,
    pub timed: bool,
    pub seconds: u8,
}

impl Default for TriviaConfig {
    fn default() -> Self {
        TriviaConfig {
            categories: Vec::new(),
            difficulties: TRIVIA_DIFFICULTIES.to_vec(),
            question_count: 10,
            timed: true,
            seconds: 15,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TriviaQuestion {
    pub id: String,
    pub category: String,
    #[serde(default)]
    pub difficulty: Option<TriviaDifficulty>,
    pub prompt: String,
    pub choices: [String; 4],
    pub answer: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TriviaAnswer {
    pub choice: u8,
    pub at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TriviaState {
    pub config: TriviaConfig,
    pub questions: Vec<TriviaQuestion>,
    pub current: usize,
    pub phase: TriviaPhase,
    pub question_started_at: u64,
    pub answers: Vec<BTreeMap<String, TriviaAnswer>>,
}

/// Question ids already dealt on `day`, so consecutive trivia games do not repeat
/// a question until the fresh pool is exhausted.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TriviaUsage {
    #[serde(default)]
    pub day: i64,
    #[serde(default)]
    pub used: BTreeSet<String>,
}

impl TriviaUsage {
    /// Drop ids recorded on an earlier day before selecting today's questions.
    pub fn start_day(&mut self, day: i64) {
        if self.day != day {
            self.day = day;
            self.used.clear();
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub number: u32,
    pub started_at: u64,
    #[serde(default)]
    pub started: bool,
    pub status: Status,
    #[serde(default)]
    pub kind: GameKind,
    #[serde(default)]
    pub trivia: TriviaState,
    pub called: Vec<Call>,
    pub players: BTreeMap<String, Player>,
    pub claims: Vec<Claim>,
    pub winners: Winners,
    /// SHA-256 hex of the game password; empty when no password is set.
    #[serde(default)]
    pub password_hash: String,
    #[serde(default)]
    pub categories: Categories,
}

impl Game {
    pub fn new(number: u32, kind: GameKind, categories: Categories) -> Self {
        Game {
            id: random_game_id(),
            number,
            started_at: now_ms(),
            started: false,
            status: Status::Active,
            kind,
            trivia: TriviaState::default(),
            called: Vec::new(),
            players: BTreeMap::new(),
            claims: Vec::new(),
            winners: Winners::default(),
            password_hash: String::new(),
            categories,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct State {
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub category_schema: u32,
    #[serde(default)]
    pub next_game_number: u32,
    #[serde(default)]
    pub trivia_usage: TriviaUsage,
    pub games: Vec<Game>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameArchive {
    pub game: Game,
    pub categories: Categories,
    pub archived_at: u64,
}

impl State {
    pub fn new() -> Self {
        State {
            secret: String::new(),
            category_schema: CATEGORY_SCHEMA,
            next_game_number: 1,
            trivia_usage: TriviaUsage::default(),
            games: Vec::new(),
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
        assert!(!cats.jaldi5);
        assert!(!cats.diagdown);
        assert!(!cats.diagup);
        assert!(cats.row1 && cats.row5 && cats.col1 && cats.col5);
        assert!(cats.fullhouse);
        assert_eq!(
            cats.enabled(),
            vec![
                Category::Row1,
                Category::Row2,
                Category::Row3,
                Category::Row4,
                Category::Row5,
                Category::Col1,
                Category::Col2,
                Category::Col3,
                Category::Col4,
                Category::Col5,
                Category::FullHouse,
            ]
        );

        let mut custom = Categories::default();
        custom.row3 = false;
        custom.fullhouse = false;
        custom.diagup = true;
        assert_eq!(
            custom.enabled(),
            vec![
                Category::Row1,
                Category::Row2,
                Category::Row4,
                Category::Row5,
                Category::Col1,
                Category::Col2,
                Category::Col3,
                Category::Col4,
                Category::Col5,
                Category::DiagUp,
            ]
        );
    }

    #[test]
    fn player_ids_are_five_digits() {
        for _ in 0..50 {
            let id = random_player_id();
            assert_eq!(id.len(), 5, "{id}");
            assert!(id.bytes().all(|byte| byte.is_ascii_digit()), "{id}");
            assert_ne!(id.as_bytes()[0], b'0', "{id}");
        }
    }

    #[test]
    fn categories_parse_from_csv() {
        let cats = Categories::from_csv("row1, fullhouse").unwrap();
        assert_eq!(cats.enabled(), vec![Category::Row1, Category::FullHouse]);

        assert!(Categories::from_csv("row1,nope").is_err());
        assert!(Categories::from_csv("").is_err());
    }
}
