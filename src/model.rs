use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use rand::{Rng, RngExt};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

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
    #[serde(rename = "buddy-quiz")]
    BuddyQuiz,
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
#[repr(usize)]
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

pub const CATEGORY_COUNT: usize = CATEGORY_ORDER.len();

/// Bumped when the category set changes; stored state below this is migrated.
pub const CATEGORY_SCHEMA: u32 = 3;

impl Category {
    pub fn index(self) -> usize {
        self as usize
    }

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

#[derive(Clone, Debug)]
pub struct Categories {
    enabled: [bool; CATEGORY_COUNT],
}

impl Default for Categories {
    fn default() -> Self {
        let mut enabled = [false; CATEGORY_COUNT];
        for category in CATEGORY_ORDER {
            enabled[category.index()] = !matches!(
                category,
                Category::Jaldi5 | Category::DiagDown | Category::DiagUp
            );
        }
        Categories { enabled }
    }
}

impl Serialize for Categories {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(Some(CATEGORY_COUNT))?;
        for category in CATEGORY_ORDER {
            map.serialize_entry(category.key(), &self.get(category))?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Categories {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let values = BTreeMap::<String, bool>::deserialize(deserializer)?;
        let mut categories = Categories::default();
        for (key, value) in values {
            if let Some(category) = Category::from_key(&key) {
                categories.set(category, value);
            }
        }
        Ok(categories)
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
        self.enabled[cat.index()]
    }

    pub fn set(&mut self, cat: Category, value: bool) {
        self.enabled[cat.index()] = value;
    }

    pub fn any_enabled(&self) -> bool {
        self.enabled.iter().any(|enabled| *enabled)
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

#[derive(Clone, Debug)]
pub struct Winners {
    winners: [Option<String>; CATEGORY_COUNT],
}

impl Default for Winners {
    fn default() -> Self {
        Winners {
            winners: std::array::from_fn(|_| None),
        }
    }
}

impl Serialize for Winners {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(Some(CATEGORY_COUNT))?;
        for category in CATEGORY_ORDER {
            map.serialize_entry(category.key(), &self.get(category))?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Winners {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let values = BTreeMap::<String, Option<String>>::deserialize(deserializer)?;
        let mut winners = Winners::default();
        for (key, value) in values {
            if let Some(category) = Category::from_key(&key) {
                winners.set(category, value);
            }
        }
        Ok(winners)
    }
}

impl Winners {
    pub fn get(&self, cat: Category) -> Option<&String> {
        self.winners[cat.index()].as_ref()
    }

    pub fn set(&mut self, cat: Category, value: Option<String>) {
        self.winners[cat.index()] = value;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimReason {
    #[serde(rename = "category_already_won", alias = "Category already won")]
    CategoryAlreadyWon,
    #[serde(rename = "category_disabled", alias = "Category disabled")]
    CategoryDisabled,
    #[serde(rename = "invalidated_by_undo", alias = "Invalidated by undo")]
    InvalidatedByUndo,
    #[serde(rename = "no_longer_qualifies", alias = "No longer qualifies")]
    NoLongerQualifies,
}

impl ClaimReason {
    /// Human-readable text for the API and the player UI.
    pub fn message(self) -> &'static str {
        match self {
            ClaimReason::CategoryAlreadyWon => "Category already won",
            ClaimReason::CategoryDisabled => "Category disabled",
            ClaimReason::InvalidatedByUndo => "Invalidated by undo",
            ClaimReason::NoLongerQualifies => "No longer qualifies",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Claim {
    pub id: String,
    pub player_id: String,
    pub category: Category,
    pub at: u64,
    /// Milliseconds between the call that completed the winning pattern and the
    /// claim. Absent on claims stored before response timing was recorded.
    #[serde(default)]
    pub response_ms: Option<u64>,
    pub status: ClaimStatus,
    #[serde(default)]
    pub reason: Option<ClaimReason>,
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
            timed: false,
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
    pub choices: Vec<String>,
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

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BuddyPairPhase {
    #[default]
    Pending,
    Answering,
    Done,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BuddyGrade {
    Wrong,
    Partial,
    Correct,
}

impl BuddyGrade {
    /// Half points, so grading stays integral until the UI divides by two.
    pub fn points_half(self) -> u32 {
        match self {
            BuddyGrade::Wrong => 0,
            BuddyGrade::Partial => 1,
            BuddyGrade::Correct => 2,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct BuddyConfig {
    pub question_count: u8,
    pub tags: Vec<String>,
}

impl Default for BuddyConfig {
    fn default() -> Self {
        BuddyConfig {
            question_count: 5,
            tags: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuddyQuestion {
    pub id: String,
    pub prompt: String,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub choices: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuddyAnswer {
    #[serde(default)]
    pub choice: Option<u8>,
    #[serde(default)]
    pub text: Option<String>,
    pub at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BuddyPair {
    pub players: Vec<String>,
    pub questions: Vec<BuddyQuestion>,
    pub current: usize,
    pub phase: BuddyPairPhase,
    /// Answers per question, keyed by player session key.
    pub answers: Vec<BTreeMap<String, BuddyAnswer>>,
    /// Grades per question, keyed by player session key.
    pub grades: Vec<BTreeMap<String, BuddyGrade>>,
    pub started_at: u64,
    pub finished_at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BuddyState {
    pub config: BuddyConfig,
    /// Player session key -> selected buddy's player id.
    pub selections: BTreeMap<String, String>,
    pub pairs: Vec<BuddyPair>,
    pub current_pair: Option<usize>,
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
    #[serde(default)]
    pub buddy: BuddyState,
    pub called: Vec<Call>,
    pub players: BTreeMap<String, Player>,
    pub claims: Vec<Claim>,
    pub winners: Winners,
    /// Argon2id PHC string for the game password; empty when no password is set.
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
            buddy: BuddyState::default(),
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
    #[serde(default)]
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
        assert!(!cats.get(Category::Jaldi5));
        assert!(!cats.get(Category::DiagDown));
        assert!(!cats.get(Category::DiagUp));
        assert!(
            cats.get(Category::Row1)
                && cats.get(Category::Row5)
                && cats.get(Category::Col1)
                && cats.get(Category::Col5)
        );
        assert!(cats.get(Category::FullHouse));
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

        let custom =
            Categories::from_csv("row1,row2,row4,row5,col1,col2,col3,col4,col5,diagup").unwrap();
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
    fn legacy_claim_reason_text_still_deserializes() {
        let claim: Claim = serde_json::from_value(serde_json::json!({
            "id": "C-1",
            "player_id": "P-1",
            "category": "row1",
            "at": 1,
            "status": "rejected",
            "reason": "Category already won"
        }))
        .unwrap();
        assert_eq!(claim.reason, Some(ClaimReason::CategoryAlreadyWon));
        assert_eq!(claim.response_ms, None);
        assert_eq!(
            claim.reason.map(ClaimReason::message),
            Some("Category already won")
        );
        let serialized = serde_json::to_value(&claim).unwrap();
        assert_eq!(serialized["reason"], "category_already_won");
    }

    #[test]
    fn trivia_defaults_to_untimed() {
        assert!(!TriviaConfig::default().timed);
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

    #[test]
    fn category_index_matches_the_order_array() {
        for category in CATEGORY_ORDER {
            assert_eq!(CATEGORY_ORDER[category.index()], category);
        }
    }

    #[test]
    fn categories_and_winners_keep_their_json_shape() {
        let categories = Categories::default();
        let value = serde_json::to_value(&categories).unwrap();
        assert_eq!(value["jaldi5"], false);
        assert_eq!(value["row1"], true);
        assert_eq!(value["fullhouse"], true);

        let parsed: Categories =
            serde_json::from_value(serde_json::json!({ "row1": false })).unwrap();
        assert!(!parsed.get(Category::Row1));
        assert!(parsed.get(Category::Row2), "missing keys keep defaults");
        assert!(parsed.get(Category::FullHouse));

        let mut winners = Winners::default();
        winners.set(Category::Row1, Some("C-1".to_string()));
        let value = serde_json::to_value(&winners).unwrap();
        assert_eq!(value["row1"], "C-1");
        assert!(value["row2"].is_null());
        let parsed: Winners = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.get(Category::Row1).map(String::as_str), Some("C-1"));
        assert!(parsed.get(Category::Row2).is_none());
    }
}
