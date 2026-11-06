use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rand::seq::SliceRandom;
use rusqlite::{params, params_from_iter, Connection, OpenFlags, ToSql};
use serde::Deserialize;

use crate::assets;
use crate::auth::ApiError;
use crate::game::{get_game_mut, recalc_status, require_kind};
use crate::model::{
    now_ms, Game, GameKind, State, TriviaAnswer, TriviaConfig, TriviaDifficulty, TriviaPhase,
    TriviaQuestion, TRIVIA_DIFFICULTIES,
};

/// Questions per category and difficulty, built once when the bank is opened.
type Totals = BTreeMap<String, BTreeMap<TriviaDifficulty, usize>>;

/// Category and difficulty of every question id.
type Buckets = HashMap<String, (String, TriviaDifficulty)>;

pub struct QuestionBank {
    conn: Mutex<Connection>,
    pub categories: Vec<String>,
    pub count: usize,
    totals: Totals,
    /// Category and difficulty of every question id, so admin "remaining" counts
    /// are computed in memory instead of querying the database on every poll.
    buckets: Buckets,
}

#[derive(Clone, Debug)]
pub struct DifficultyCounts {
    pub difficulty: TriviaDifficulty,
    pub total: usize,
    pub remaining: usize,
}

#[derive(Clone, Debug)]
pub struct CategoryCounts {
    pub category: String,
    pub difficulties: Vec<DifficultyCounts>,
}

#[derive(Deserialize)]
struct SeedFile {
    questions: Vec<TriviaQuestion>,
}

const DB_FILE: &str = "trivia.db";

fn difficulty_name(difficulty: TriviaDifficulty) -> &'static str {
    match difficulty {
        TriviaDifficulty::Easy => "easy",
        TriviaDifficulty::Medium => "medium",
        TriviaDifficulty::Hard => "hard",
    }
}

fn difficulty_from_name(name: &str) -> Result<TriviaDifficulty, String> {
    match name {
        "easy" => Ok(TriviaDifficulty::Easy),
        "medium" => Ok(TriviaDifficulty::Medium),
        "hard" => Ok(TriviaDifficulty::Hard),
        other => Err(format!("unknown trivia difficulty '{other}'")),
    }
}

fn index_questions(
    rows: impl IntoIterator<Item = (String, String, TriviaDifficulty)>,
) -> (Totals, Buckets) {
    let mut totals: Totals = BTreeMap::new();
    let mut buckets = HashMap::new();
    for (id, category, difficulty) in rows {
        *totals
            .entry(category.clone())
            .or_default()
            .entry(difficulty)
            .or_insert(0) += 1;
        buckets.insert(id, (category, difficulty));
    }
    (totals, buckets)
}

#[cfg(test)]
fn index_from_questions(questions: &[TriviaQuestion]) -> (Totals, Buckets) {
    index_questions(questions.iter().map(|question| {
        (
            question.id.clone(),
            question.category.clone(),
            question.difficulty.unwrap_or(TriviaDifficulty::Medium),
        )
    }))
}

fn index_from_db(conn: &Connection) -> Result<(Totals, Buckets), String> {
    let mut stmt = conn
        .prepare("SELECT id, category, difficulty FROM questions")
        .map_err(|err| format!("could not read question index: {err}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|err| format!("could not read question index: {err}"))?;
    let mut entries = Vec::new();
    for row in rows {
        let (id, category, difficulty) =
            row.map_err(|err| format!("could not read question index: {err}"))?;
        entries.push((id, category, difficulty_from_name(&difficulty)?));
    }
    Ok(index_questions(entries))
}

fn validate_question(question: &TriviaQuestion) -> Result<(), String> {
    if question.id.trim().is_empty() {
        return Err("question id must not be empty".to_string());
    }
    if question.category.trim().is_empty() {
        return Err(format!("question '{}' has no category", question.id));
    }
    if question.prompt.trim().is_empty() {
        return Err(format!("question '{}' has no prompt", question.id));
    }
    if question.choices.len() != 2 && question.choices.len() != 4 {
        return Err(format!(
            "question '{}' must have 2 (true/false) or 4 (multiple choice) choices",
            question.id
        ));
    }
    if question
        .choices
        .iter()
        .any(|choice| choice.trim().is_empty())
    {
        return Err(format!("question '{}' has an empty choice", question.id));
    }
    if usize::from(question.answer) >= question.choices.len() {
        return Err(format!(
            "question '{}' has an invalid answer index",
            question.id
        ));
    }
    Ok(())
}

fn parse_seed(json: &str) -> Result<Vec<TriviaQuestion>, String> {
    let mut seed: SeedFile =
        serde_json::from_str(json).map_err(|err| format!("cannot parse questions: {err}"))?;
    if seed.questions.is_empty() {
        return Err("no questions configured".to_string());
    }

    let mut ids = BTreeSet::new();
    for question in &mut seed.questions {
        if question.difficulty.is_none() {
            question.difficulty = Some(TriviaDifficulty::Medium);
        }
        validate_question(question)?;
        if !ids.insert(question.id.clone()) {
            return Err(format!("duplicate question id '{}'", question.id));
        }
    }
    Ok(seed.questions)
}

#[cfg(test)]
fn categories_of(questions: &[TriviaQuestion]) -> Vec<String> {
    let mut categories = BTreeSet::new();
    for question in questions {
        categories.insert(question.category.clone());
    }
    categories.into_iter().collect()
}

fn create_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE questions (
            id TEXT PRIMARY KEY NOT NULL,
            category TEXT NOT NULL,
            difficulty TEXT NOT NULL,
            prompt TEXT NOT NULL,
            choices TEXT NOT NULL,
            answer INTEGER NOT NULL
        );
        CREATE INDEX questions_category_difficulty ON questions (category, difficulty);",
    )
    .map_err(|err| format!("could not create questions table: {err}"))
}

fn insert_questions(conn: &mut Connection, questions: &[TriviaQuestion]) -> Result<(), String> {
    let tx = conn
        .transaction()
        .map_err(|err| format!("could not start question insert: {err}"))?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO questions (id, category, difficulty, prompt, choices, answer)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .map_err(|err| format!("could not prepare question insert: {err}"))?;
        for question in questions {
            let difficulty =
                difficulty_name(question.difficulty.unwrap_or(TriviaDifficulty::Medium));
            let choices = serde_json::to_string(&question.choices)
                .map_err(|err| format!("question '{}' has invalid choices: {err}", question.id))?;
            stmt.execute(params![
                question.id,
                question.category,
                difficulty,
                question.prompt,
                choices,
                i64::from(question.answer)
            ])
            .map_err(|err| format!("could not insert question '{}': {err}", question.id))?;
        }
    }
    tx.commit()
        .map_err(|err| format!("could not commit questions: {err}"))
}

fn remove_db_tmp(tmp: &Path) {
    let _ = fs::remove_file(tmp);
    let _ = fs::remove_file(format!("{}-journal", tmp.display()));
}

fn create_db(path: &Path, questions: &[TriviaQuestion]) -> Result<(), String> {
    let tmp = path.with_file_name(format!("trivia.db.tmp-{}", crate::model::random_hex(8)));
    let result = (|| -> Result<(), String> {
        let mut conn = Connection::open(&tmp)
            .map_err(|err| format!("could not create {}: {err}", path.display()))?;
        create_schema(&conn)?;
        insert_questions(&mut conn, questions)?;
        Ok(())
    })();
    if let Err(err) = result {
        remove_db_tmp(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        remove_db_tmp(&tmp);
        return Err(format!(
            "could not move {} to {}: {err}",
            tmp.display(),
            path.display()
        ));
    }
    Ok(())
}

fn open_existing(path: &Path) -> Result<QuestionBank, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("could not open {}: {err}", path.display()))?;
    conn.prepare("SELECT id, category, difficulty, prompt, choices, answer FROM questions LIMIT 0")
        .map_err(|err| format!("invalid {}: {err}", path.display()))?;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM questions", [], |row| row.get(0))
        .map_err(|err| format!("invalid {}: {err}", path.display()))?;
    let count = usize::try_from(count)
        .map_err(|_| format!("invalid {}: negative question count", path.display()))?;
    if count == 0 {
        return Err("no questions configured".to_string());
    }
    let categories: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT DISTINCT category FROM questions ORDER BY category")
            .map_err(|err| format!("invalid {}: {err}", path.display()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| format!("invalid {}: {err}", path.display()))?;
        rows.collect::<Result<Vec<String>, _>>()
            .map_err(|err| format!("invalid {}: {err}", path.display()))?
    };
    let (totals, buckets) = index_from_db(&conn)?;
    Ok(QuestionBank {
        conn: Mutex::new(conn),
        categories,
        count,
        totals,
        buckets,
    })
}

/// Read and validate the JSON seed, preferring `<DATA_DIR>/trivia.json` over the
/// bundled bank.
fn seed_questions(data_dir: &Path) -> Result<Vec<TriviaQuestion>, String> {
    let seed_path = data_dir.join("trivia.json");
    let (json, label) = if seed_path.exists() {
        (
            fs::read_to_string(&seed_path)
                .map_err(|err| format!("could not read {}: {err}", seed_path.display()))?,
            seed_path.display().to_string(),
        )
    } else {
        (
            assets::TRIVIA_SEED_JSON.to_string(),
            "bundled trivia seed".to_string(),
        )
    };
    parse_seed(&json).map_err(|err| format!("invalid {label}: {err}"))
}

/// Delete SQLite sidecar files left by an older database. The rebuilt file is
/// written fresh without WAL, so a stale journal must not be applied to it.
fn remove_sidecars(path: &Path) {
    for suffix in ["-journal", "-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

/// Why an admin-requested rebuild did not happen.
#[derive(Debug)]
pub enum RebuildError {
    /// `<DATA_DIR>/trivia.json` is missing while a database already exists, so a
    /// rebuild would replace the current bank with the bundled seed.
    MissingSeed,
    /// The seed could not be read, parsed or converted.
    Failed(String),
}

/// Recreate `<DATA_DIR>/trivia.db` from the JSON seed and return a bank reading
/// the new file. The rename replaces the old database atomically, so a failed
/// rebuild leaves the existing database in place. A database without a
/// `trivia.json` beside it is refused rather than silently replaced by the
/// bundled seed, since the database may be the only copy of a custom bank.
pub fn rebuild(data_dir: &Path) -> Result<QuestionBank, RebuildError> {
    let path = data_dir.join(DB_FILE);
    if path.exists() && !data_dir.join("trivia.json").exists() {
        return Err(RebuildError::MissingSeed);
    }
    let questions = seed_questions(data_dir).map_err(RebuildError::Failed)?;
    create_db(&path, &questions).map_err(RebuildError::Failed)?;
    remove_sidecars(&path);
    tracing::info!(
        path = %path.display(),
        questions = questions.len(),
        "rebuilt trivia database"
    );
    open_existing(&path).map_err(RebuildError::Failed)
}

/// Remove temporary database files left behind by a rebuild that was killed
/// before its rename.
fn remove_stale_db_tmp(data_dir: &Path) {
    let entries = match fs::read_dir(data_dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("trivia.db.tmp-")
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub fn load(data_dir: &Path) -> Result<QuestionBank, String> {
    remove_stale_db_tmp(data_dir);
    let path = data_dir.join(DB_FILE);
    if path.exists() {
        return open_existing(&path);
    }

    let questions = seed_questions(data_dir)?;
    create_db(&path, &questions)?;
    tracing::info!(
        path = %path.display(),
        questions = questions.len(),
        "created trivia database"
    );
    open_existing(&path)
}

fn in_clause(count: usize) -> String {
    vec!["?"; count].join(",")
}

fn filter_clause(categories: &[String], difficulties: &[TriviaDifficulty]) -> String {
    format!(
        "category IN ({}) AND difficulty IN ({})",
        in_clause(categories.len()),
        in_clause(difficulties.len())
    )
}

impl QuestionBank {
    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn count_matching(
        &self,
        categories: &[String],
        difficulties: &[TriviaDifficulty],
    ) -> Result<usize, String> {
        if categories.is_empty() || difficulties.is_empty() {
            return Ok(0);
        }
        let conn = self.conn();
        let sql = format!(
            "SELECT COUNT(*) FROM questions WHERE {}",
            filter_clause(categories, difficulties)
        );
        let slugs: Vec<&'static str> = difficulties
            .iter()
            .map(|difficulty| difficulty_name(*difficulty))
            .collect();
        let mut bindings: Vec<&dyn ToSql> = categories
            .iter()
            .map(|category| category as &dyn ToSql)
            .collect();
        bindings.extend(slugs.iter().map(|slug| slug as &dyn ToSql));
        let count: i64 = conn
            .query_row(&sql, params_from_iter(bindings), |row| row.get(0))
            .map_err(|err| format!("could not count questions: {err}"))?;
        usize::try_from(count).map_err(|_| "negative question count".to_string())
    }

    /// Total and not-yet-dealt counts for every category, split by difficulty.
    /// Computed from the in-memory index, so admin polling never queries the
    /// database (and therefore cannot fail) while the game-state lock is held.
    /// Ids recorded before a rebuild and absent from the bank are ignored.
    pub fn category_counts(&self, used: &BTreeSet<String>) -> Vec<CategoryCounts> {
        let mut remaining = self.totals.clone();
        for id in used {
            let Some((category, difficulty)) = self.buckets.get(id) else {
                continue;
            };
            if let Some(bucket) = remaining
                .get_mut(category)
                .and_then(|rows| rows.get_mut(difficulty))
            {
                *bucket = bucket.saturating_sub(1);
            }
        }
        self.categories
            .iter()
            .map(|category| {
                let total = self.totals.get(category);
                let left = remaining.get(category);
                CategoryCounts {
                    category: category.clone(),
                    difficulties: TRIVIA_DIFFICULTIES
                        .iter()
                        .map(|difficulty| DifficultyCounts {
                            difficulty: *difficulty,
                            total: total
                                .and_then(|rows| rows.get(difficulty))
                                .copied()
                                .unwrap_or(0),
                            remaining: left
                                .and_then(|rows| rows.get(difficulty))
                                .copied()
                                .unwrap_or(0),
                        })
                        .collect(),
                }
            })
            .collect()
    }

    fn matching_questions(
        &self,
        categories: &[String],
        difficulties: &[TriviaDifficulty],
    ) -> Result<Vec<TriviaQuestion>, String> {
        if categories.is_empty() || difficulties.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn();
        let sql = format!(
            "SELECT id, category, difficulty, prompt, choices, answer
             FROM questions WHERE {} ORDER BY id",
            filter_clause(categories, difficulties)
        );
        let slugs: Vec<&'static str> = difficulties
            .iter()
            .map(|difficulty| difficulty_name(*difficulty))
            .collect();
        let mut bindings: Vec<&dyn ToSql> = categories
            .iter()
            .map(|category| category as &dyn ToSql)
            .collect();
        bindings.extend(slugs.iter().map(|slug| slug as &dyn ToSql));

        let mut stmt = conn
            .prepare(&sql)
            .map_err(|err| format!("could not query questions: {err}"))?;
        let rows = stmt
            .query_map(params_from_iter(bindings), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(|err| format!("could not query questions: {err}"))?;

        let mut questions = Vec::new();
        for row in rows {
            let (id, category, difficulty, prompt, choices, answer) =
                row.map_err(|err| format!("could not read question: {err}"))?;
            let choices: Vec<String> = serde_json::from_str(&choices)
                .map_err(|err| format!("question '{id}' has invalid choices: {err}"))?;
            let difficulty = difficulty_from_name(&difficulty)?;
            let answer = u8::try_from(answer)
                .map_err(|_| format!("question '{id}' has an invalid answer index"))?;
            let question = TriviaQuestion {
                id,
                category,
                difficulty: Some(difficulty),
                prompt,
                choices,
                answer,
            };
            validate_question(&question)?;
            questions.push(question);
        }
        Ok(questions)
    }

    pub fn choose_questions(
        &self,
        categories: &[String],
        difficulties: &[TriviaDifficulty],
        count: usize,
        used: &BTreeSet<String>,
    ) -> Result<Vec<TriviaQuestion>, String> {
        for name in categories {
            if !self.categories.iter().any(|category| category == name) {
                return Err(format!("unknown trivia category '{name}'"));
            }
        }
        let mut fresh = Vec::new();
        let mut repeats = Vec::new();
        for question in self.matching_questions(categories, difficulties)? {
            if used.contains(&question.id) {
                repeats.push(question);
            } else {
                fresh.push(question);
            }
        }
        if fresh.len() + repeats.len() < count {
            return Err("not enough questions for the selected categories".to_string());
        }
        fresh.shuffle(&mut rand::rng());
        fresh.truncate(count);
        if fresh.len() < count {
            repeats.shuffle(&mut rand::rng());
            repeats.truncate(count - fresh.len());
            fresh.extend(repeats);
        }
        Ok(fresh)
    }

    pub fn validate_config(&self, config: &TriviaConfig) -> Result<(), String> {
        if config.categories.is_empty() {
            return Err("Select at least one category".to_string());
        }
        for name in &config.categories {
            if !self.categories.iter().any(|category| category == name) {
                return Err(format!("unknown trivia category '{name}'"));
            }
        }
        if config.difficulties.is_empty() {
            return Err("Select at least one difficulty".to_string());
        }
        if config.question_count == 0 || config.question_count > 50 {
            return Err("Question count must be between 1 and 50".to_string());
        }
        if config.timed && !(3..=120).contains(&config.seconds) {
            return Err("Timer must be between 3 and 120 seconds".to_string());
        }
        let available = self.count_matching(&config.categories, &config.difficulties)?;
        if available < usize::from(config.question_count) {
            return Err("not enough questions for the selected categories".to_string());
        }
        Ok(())
    }

    /// Bring a saved configuration back in line with a rebuilt bank: drop
    /// categories that no longer exist (falling back to every category when none
    /// remain), widen the difficulties when the selection matches nothing, and
    /// clamp the question count to what the remaining selection can supply.
    /// Returns whether the configuration changed.
    pub fn reconcile_config(&self, config: &mut TriviaConfig) -> bool {
        let mut changed = false;
        if config
            .categories
            .iter()
            .any(|name| !self.categories.contains(name))
        {
            let kept: Vec<String> = config
                .categories
                .iter()
                .filter(|name| self.categories.contains(name))
                .cloned()
                .collect();
            config.categories = if kept.is_empty() {
                self.categories.clone()
            } else {
                kept
            };
            changed = true;
        }
        let mut available = self
            .count_matching(&config.categories, &config.difficulties)
            .unwrap_or(0);
        if available == 0 {
            config.difficulties = TRIVIA_DIFFICULTIES.to_vec();
            changed = true;
            available = self
                .count_matching(&config.categories, &config.difficulties)
                .unwrap_or(0);
        }
        let cap = available.clamp(1, 50);
        if usize::from(config.question_count) > cap {
            config.question_count = u8::try_from(cap).unwrap_or(50);
            changed = true;
        }
        changed
    }

    #[cfg(test)]
    fn from_json(json: &str) -> Result<QuestionBank, String> {
        let questions = parse_seed(json)?;
        let mut conn = Connection::open_in_memory()
            .map_err(|err| format!("could not open in-memory database: {err}"))?;
        create_schema(&conn)?;
        insert_questions(&mut conn, &questions)?;
        let (totals, buckets) = index_from_questions(&questions);
        Ok(QuestionBank {
            conn: Mutex::new(conn),
            categories: categories_of(&questions),
            count: questions.len(),
            totals,
            buckets,
        })
    }
}

/// Length of one trivia day.
pub const DAY_MS: i64 = 86_400_000;

/// The trivia day containing `now_ms`, shifted by `offset_minutes` from UTC
/// (0 = UTC, 330 = UTC+05:30, -480 = UTC-08:00). `div_euclid` keeps the day number
/// correct for shifted timestamps before the epoch.
pub fn day_of(now_ms: u64, offset_minutes: i64) -> i64 {
    (now_ms as i64 + offset_minutes * 60_000).div_euclid(DAY_MS)
}

/// Question ids already dealt on the current trivia day. `TriviaUsage` is only
/// reset when a game starts, so usage from an earlier day must not count as
/// remaining when the admin is still setting up the first game of the day.
pub fn used_today<'a>(state: &'a State, offset_minutes: i64) -> Cow<'a, BTreeSet<String>> {
    if state.trivia_usage.day == day_of(now_ms(), offset_minutes) {
        Cow::Borrowed(&state.trivia_usage.used)
    } else {
        Cow::Owned(BTreeSet::new())
    }
}

pub fn start_game(
    state: &mut State,
    game_id: &str,
    bank: &QuestionBank,
    day: i64,
) -> Result<u32, ApiError> {
    let config = {
        let game = get_game_mut(state, game_id)?;
        require_kind(game, GameKind::Trivia)?;
        if game.started {
            return Err(ApiError::conflict("Game already started"));
        }
        bank.validate_config(&game.trivia.config)
            .map_err(ApiError::bad)?;
        game.trivia.config.clone()
    };

    state.trivia_usage.start_day(day);
    let questions = bank
        .choose_questions(
            &config.categories,
            &config.difficulties,
            usize::from(config.question_count),
            &state.trivia_usage.used,
        )
        .map_err(ApiError::bad)?;
    state
        .trivia_usage
        .used
        .extend(questions.iter().map(|question| question.id.clone()));

    let game = get_game_mut(state, game_id)?;
    game.trivia.answers = questions.iter().map(|_| BTreeMap::new()).collect();
    game.trivia.questions = questions;
    game.trivia.current = 0;
    game.trivia.phase = TriviaPhase::Answering;
    game.trivia.question_started_at = now_ms();
    game.started = true;
    game.started_at = now_ms();
    recalc_status(game);
    Ok(game.number)
}

pub fn tick(game: &mut Game) -> bool {
    if game.kind != GameKind::Trivia
        || !game.started
        || game.trivia.phase != TriviaPhase::Answering
        || !game.trivia.config.timed
    {
        return false;
    }
    let deadline = game.trivia.question_started_at + u64::from(game.trivia.config.seconds) * 1000;
    if now_ms() < deadline {
        return false;
    }
    game.trivia.phase = TriviaPhase::Revealed;
    true
}

fn answering_open(game: &Game) -> bool {
    game.trivia.phase == TriviaPhase::Answering
        && (!game.trivia.config.timed
            || now_ms()
                < game.trivia.question_started_at + u64::from(game.trivia.config.seconds) * 1000)
}

pub fn answer(
    game: &mut Game,
    player_key: &str,
    question: usize,
    choice: u8,
) -> Result<TriviaAnswer, ApiError> {
    require_kind(game, GameKind::Trivia)?;
    if !game.started {
        return Err(ApiError::conflict("Game has not started"));
    }
    if !answering_open(game) {
        return Err(ApiError::conflict("Answering is closed"));
    }
    if question != game.trivia.current {
        return Err(ApiError::conflict("That question is not open"));
    }
    let choice_count = game
        .trivia
        .questions
        .get(game.trivia.current)
        .map(|question| question.choices.len())
        .unwrap_or(0);
    if usize::from(choice) >= choice_count {
        return Err(ApiError::bad("Invalid choice"));
    }
    if !game.players.contains_key(player_key) {
        return Err(ApiError::not_found("Player not found"));
    }
    let slot = &mut game.trivia.answers[game.trivia.current];
    if slot.contains_key(player_key) {
        return Err(ApiError::conflict("You already answered"));
    }
    let answer = TriviaAnswer {
        choice,
        at: now_ms(),
    };
    slot.insert(player_key.to_string(), answer.clone());
    Ok(answer)
}

pub fn reveal(game: &mut Game) -> Result<(), ApiError> {
    require_kind(game, GameKind::Trivia)?;
    if !game.started {
        return Err(ApiError::conflict("Game has not started"));
    }
    match game.trivia.phase {
        TriviaPhase::Revealed => Ok(()),
        TriviaPhase::Answering => {
            game.trivia.phase = TriviaPhase::Revealed;
            Ok(())
        }
        _ => Err(ApiError::conflict("Question is not open")),
    }
}

pub fn next_question(game: &mut Game) -> Result<bool, ApiError> {
    require_kind(game, GameKind::Trivia)?;
    if game.trivia.phase != TriviaPhase::Revealed {
        return Err(ApiError::conflict("Reveal the current question first"));
    }
    if game.trivia.current + 1 < game.trivia.questions.len() {
        game.trivia.current += 1;
        game.trivia.phase = TriviaPhase::Answering;
        game.trivia.question_started_at = now_ms();
        recalc_status(game);
        return Ok(false);
    }
    game.trivia.phase = TriviaPhase::Done;
    recalc_status(game);
    Ok(true)
}

pub fn set_config(
    game: &mut Game,
    config: TriviaConfig,
    bank: &QuestionBank,
) -> Result<(), ApiError> {
    require_kind(game, GameKind::Trivia)?;
    if game.started {
        return Err(ApiError::conflict(
            "Configuration is locked once the game has started",
        ));
    }
    bank.validate_config(&config).map_err(ApiError::bad)?;
    game.trivia.config = config;
    Ok(())
}

pub fn counts(game: &Game) -> Vec<usize> {
    let choice_count = game
        .trivia
        .questions
        .get(game.trivia.current)
        .map(|question| question.choices.len())
        .unwrap_or(0);
    let mut counts = vec![0usize; choice_count];
    if let Some(answers) = game.trivia.answers.get(game.trivia.current) {
        for answer in answers.values() {
            if let Some(slot) = counts.get_mut(usize::from(answer.choice)) {
                *slot += 1;
            }
        }
    }
    counts
}

/// Correct answers for one question, fastest first. Ties fall back to the
/// stable player key so the order is deterministic.
pub fn correct_answers(game: &Game, question_index: usize) -> Vec<(&str, u64)> {
    let Some(question) = game.trivia.questions.get(question_index) else {
        return Vec::new();
    };
    let Some(answers) = game.trivia.answers.get(question_index) else {
        return Vec::new();
    };
    let mut correct: Vec<(&str, u64)> = answers
        .iter()
        .filter(|(_, answer)| answer.choice == question.answer)
        .map(|(key, answer)| (key.as_str(), answer.at))
        .collect();
    correct.sort_by(|(key_a, at_a), (key_b, at_b)| at_a.cmp(at_b).then(key_a.cmp(key_b)));
    correct
}

pub fn quickest_correct(game: &Game, question_index: usize) -> Option<(&str, u64)> {
    correct_answers(game, question_index).into_iter().next()
}

/// Every player's correct-answer count, highest first. Players who did not
/// answer correctly stay in the list with zero.
pub fn scores(game: &Game) -> Vec<(&str, usize)> {
    let mut scores: Vec<(&str, usize)> = game
        .players
        .keys()
        .map(|key| {
            let correct = (0..game.trivia.questions.len())
                .filter(|&index| {
                    game.trivia
                        .answers
                        .get(index)
                        .and_then(|answers| answers.get(key))
                        .is_some_and(|answer| game.trivia.questions[index].answer == answer.choice)
                })
                .count();
            (key.as_str(), correct)
        })
        .collect();
    scores.sort_by(|(key_a, correct_a), (key_b, correct_b)| {
        correct_b.cmp(correct_a).then(key_a.cmp(key_b))
    });
    scores
}

pub fn total_correct(game: &Game) -> usize {
    (0..game.trivia.questions.len())
        .map(|index| correct_answers(game, index).len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Categories, Status, TriviaPhase, TriviaUsage, TRIVIA_DIFFICULTIES};

    fn bank() -> QuestionBank {
        QuestionBank::from_json(assets::TRIVIA_SEED_JSON).unwrap()
    }

    fn small_bank(count: usize) -> QuestionBank {
        let questions: Vec<String> = (0..count)
            .map(|i| {
                format!(
                    r#"{{"id":"q{i}","category":"Science","difficulty":"easy","prompt":"P{i}?","choices":["a","b","c","d"],"answer":0}}"#
                )
            })
            .collect();
        QuestionBank::from_json(&format!(r#"{{"questions":[{}]}}"#, questions.join(","))).unwrap()
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "games-trivia-{tag}-{}",
            crate::model::random_hex(8)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn trivia_setup(count: u8) -> Game {
        let mut game = Game::new(1, GameKind::Trivia, Categories::default());
        game.trivia.config = TriviaConfig {
            categories: vec!["Science".to_string()],
            difficulties: TRIVIA_DIFFICULTIES.to_vec(),
            question_count: count,
            timed: false,
            seconds: 15,
        };
        game
    }

    fn trivia_game(bank: &QuestionBank, count: u8) -> Game {
        let mut state = State::new();
        state.games.push(trivia_setup(count));
        let id = state.games[0].id.clone();
        start_game(&mut state, &id, bank, 0).unwrap();
        state.games.pop().unwrap()
    }

    #[test]
    fn bundled_seed_parses() {
        let bank = bank();
        let expected = parse_seed(assets::TRIVIA_SEED_JSON).unwrap();
        assert_eq!(bank.count, expected.len());
        assert!(!bank.categories.is_empty());
        assert!(bank.categories.contains(&"Science".to_string()));
    }

    #[test]
    fn missing_bank_is_converted_but_existing_database_is_used_as_is() {
        let dir = temp_dir("load");
        let expected = parse_seed(assets::TRIVIA_SEED_JSON).unwrap().len();
        let bank = load(&dir).expect("missing custom bank falls back to the bundled seed");
        let count = bank.count;
        assert_eq!(count, expected);
        assert!(dir.join(DB_FILE).exists());
        assert!(
            fs::read_dir(&dir)
                .unwrap()
                .filter_map(|entry| entry.ok())
                .all(|entry| !entry.file_name().to_string_lossy().contains(".tmp-")),
            "conversion must not leave temporary files"
        );

        fs::write(dir.join("trivia.json"), r#"{"questions":["broken"]}"#).unwrap();
        let bank = load(&dir).expect("existing database is used as-is");
        assert_eq!(bank.count, count);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn malformed_custom_bank_fails_when_no_database_exists() {
        let dir = temp_dir("bad-json");
        fs::write(dir.join("trivia.json"), r#"{"questions":["broken"]}"#).unwrap();
        let err = load(&dir)
            .err()
            .expect("malformed custom bank must fail startup");
        assert!(err.contains("trivia.json"), "{err}");
        assert!(!dir.join(DB_FILE).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_database_is_rejected_instead_of_rebuilt() {
        let dir = temp_dir("corrupt");
        fs::write(dir.join(DB_FILE), "not a database").unwrap();
        fs::write(
            dir.join("trivia.json"),
            r#"{"questions":[{"id":"a","category":"C","difficulty":"easy","prompt":"P","choices":["1","2","3","4"],"answer":0}]}"#,
        )
        .unwrap();
        let err = load(&dir)
            .err()
            .expect("corrupt database must fail startup");
        assert!(err.contains("trivia.db"), "{err}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rebuild_refuses_to_replace_a_database_without_a_custom_seed() {
        let dir = temp_dir("rebuild-no-seed");
        let before = load(&dir)
            .expect("creates the database from the bundled seed")
            .count;
        let err = rebuild(&dir)
            .err()
            .expect("rebuild must refuse without trivia.json");
        assert!(matches!(err, RebuildError::MissingSeed));
        let bank = load(&dir).expect("refused rebuild leaves the database usable");
        assert_eq!(bank.count, before);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reconcile_config_follows_the_rebuilt_bank() {
        let bank = QuestionBank::from_json(
            r#"{"questions":[{"id":"h1","category":"History","difficulty":"hard","prompt":"P","choices":["a","b","c","d"],"answer":0}]}"#,
        )
        .unwrap();
        let mut config = TriviaConfig {
            categories: vec!["Science".to_string()],
            difficulties: vec![TriviaDifficulty::Easy],
            question_count: 10,
            timed: false,
            seconds: 0,
        };

        assert!(bank.reconcile_config(&mut config));

        assert_eq!(config.categories, ["History".to_string()]);
        assert_eq!(config.difficulties, TRIVIA_DIFFICULTIES.to_vec());
        assert_eq!(config.question_count, 1);
        assert!(
            !bank.reconcile_config(&mut config),
            "a second pass changes nothing"
        );
    }

    #[test]
    fn load_removes_temporary_database_files_left_by_a_crash() {
        let dir = temp_dir("sweep-tmp");
        fs::write(dir.join("trivia.db.tmp-deadbeef"), "partial").unwrap();
        fs::write(dir.join("trivia.db.tmp-deadbeef-journal"), "partial").unwrap();

        let bank = load(&dir).expect("creates the database despite stale temporary files");

        assert!(bank.count > 0);
        assert!(!dir.join("trivia.db.tmp-deadbeef").exists());
        assert!(!dir.join("trivia.db.tmp-deadbeef-journal").exists());
        assert!(dir.join(DB_FILE).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parse_rejects_malformed() {
        let missing_difficulty = r#"{"questions":[{"id":"a","category":"C","prompt":"P","choices":["1","2","3","4"],"answer":0}]}"#;
        let bank = QuestionBank::from_json(missing_difficulty).unwrap();
        assert_eq!(
            bank.count_matching(&["C".to_string()], &[TriviaDifficulty::Medium])
                .unwrap(),
            1
        );

        let three_choices = r#"{"questions":[{"id":"a","category":"C","difficulty":"easy","prompt":"P","choices":["1","2","3"],"answer":0}]}"#;
        assert!(QuestionBank::from_json(three_choices).is_err());

        let five_choices = r#"{"questions":[{"id":"a","category":"C","difficulty":"easy","prompt":"P","choices":["1","2","3","4","5"],"answer":0}]}"#;
        assert!(QuestionBank::from_json(five_choices).is_err());

        let duplicate = r#"{"questions":[
            {"id":"a","category":"C","difficulty":"easy","prompt":"P","choices":["1","2","3","4"],"answer":0},
            {"id":"a","category":"C","difficulty":"hard","prompt":"Q","choices":["1","2","3","4"],"answer":1}]}"#;
        assert!(QuestionBank::from_json(duplicate).is_err());

        let bad_answer = r#"{"questions":[{"id":"a","category":"C","difficulty":"easy","prompt":"P","choices":["1","2","3","4"],"answer":4}]}"#;
        assert!(QuestionBank::from_json(bad_answer).is_err());
    }

    #[test]
    fn two_choice_questions_are_valid_and_reject_out_of_range_choices() {
        let bank = QuestionBank::from_json(
            r#"{"questions":[{"id":"tf","category":"Science","difficulty":"easy","prompt":"Sun is a star","choices":["True","False"],"answer":0}]}"#,
        )
        .unwrap();
        let mut game = trivia_game(&bank, 1);
        game.players.insert(
            "other".to_string(),
            crate::model::Player {
                id: "11111".to_string(),
                name: Some("Other".to_string()),
                ip: "127.0.0.1".to_string(),
                created_at: 0,
                tickets: Vec::new(),
            },
        );
        assert_eq!(game.trivia.questions[0].choices.len(), 2);
        answer(&mut game, "other", 0, 0).unwrap();
        assert_eq!(
            answer(&mut game, "other", 0, 1).unwrap_err().message,
            "You already answered"
        );
        assert_eq!(
            answer(&mut game, "other", 0, 2).unwrap_err().message,
            "Invalid choice"
        );
        assert_eq!(counts(&game).len(), 2);
    }

    #[test]
    fn untimed_config_does_not_validate_the_seconds_value() {
        let bank = small_bank(2);
        let mut config = TriviaConfig {
            categories: vec!["Science".to_string()],
            difficulties: TRIVIA_DIFFICULTIES.to_vec(),
            question_count: 1,
            timed: false,
            seconds: 0,
        };
        assert!(bank.validate_config(&config).is_ok());
        config.timed = true;
        assert!(bank.validate_config(&config).is_err());
    }

    #[test]
    fn choose_questions_respects_category_difficulty_and_count() {
        let bank = bank();
        let picked = bank
            .choose_questions(
                &["Science".to_string()],
                &[TriviaDifficulty::Easy],
                3,
                &BTreeSet::new(),
            )
            .unwrap();
        assert_eq!(picked.len(), 3);
        assert!(picked.iter().all(|question| {
            question.category == "Science" && question.difficulty == Some(TriviaDifficulty::Easy)
        }));
        let ids: std::collections::HashSet<_> = picked.iter().map(|q| q.id.clone()).collect();
        assert_eq!(ids.len(), 3);
    }

    #[test]
    fn choose_questions_errors_when_short() {
        let bank = bank();
        let too_many = bank.count + 1;
        assert!(bank
            .choose_questions(
                &["Science".to_string()],
                &TRIVIA_DIFFICULTIES,
                too_many,
                &BTreeSet::new(),
            )
            .is_err());
        assert!(bank
            .choose_questions(
                &["Nope".to_string()],
                &TRIVIA_DIFFICULTIES,
                1,
                &BTreeSet::new()
            )
            .is_err());
        let hard_count = bank
            .count_matching(&["Science".to_string()], &[TriviaDifficulty::Hard])
            .unwrap();
        assert!(bank
            .choose_questions(
                &["Science".to_string()],
                &[TriviaDifficulty::Hard],
                hard_count + 1,
                &BTreeSet::new(),
            )
            .is_err());
    }

    #[test]
    fn choose_questions_skips_questions_used_today() {
        let bank = small_bank(4);
        let mut used = BTreeSet::new();
        let easy = ["Science".to_string()];
        let difficulties = [TriviaDifficulty::Easy];

        let first: Vec<String> = bank
            .choose_questions(&easy, &difficulties, 2, &used)
            .unwrap()
            .into_iter()
            .map(|question| question.id)
            .collect();
        assert_eq!(first.len(), 2);
        used.extend(first.iter().cloned());

        let second: Vec<String> = bank
            .choose_questions(&easy, &difficulties, 2, &used)
            .unwrap()
            .into_iter()
            .map(|question| question.id)
            .collect();
        assert_eq!(second.len(), 2);
        assert!(second.iter().all(|id| !first.contains(id)));
    }

    #[test]
    fn choose_questions_fills_with_repeats_when_fresh_run_out() {
        let bank = small_bank(3);
        let mut used = BTreeSet::new();
        let easy = ["Science".to_string()];
        let difficulties = [TriviaDifficulty::Easy];

        let first: Vec<String> = bank
            .choose_questions(&easy, &difficulties, 2, &used)
            .unwrap()
            .into_iter()
            .map(|question| question.id)
            .collect();
        used.extend(first.iter().cloned());

        let second: Vec<String> = bank
            .choose_questions(&easy, &difficulties, 2, &used)
            .unwrap()
            .into_iter()
            .map(|question| question.id)
            .collect();
        assert_eq!(second.len(), 2);
        assert_eq!(second.iter().filter(|id| used.contains(*id)).count(), 1);
        assert_eq!(second.iter().filter(|id| !used.contains(*id)).count(), 1);
    }

    #[test]
    fn category_counts_split_by_difficulty_and_used_today() {
        let bank = QuestionBank::from_json(
            r#"{"questions":[
                {"id":"s1","category":"Science","difficulty":"easy","prompt":"P1","choices":["a","b","c","d"],"answer":0},
                {"id":"s2","category":"Science","difficulty":"easy","prompt":"P2","choices":["a","b"],"answer":0},
                {"id":"s3","category":"Science","difficulty":"medium","prompt":"P3","choices":["a","b","c","d"],"answer":0},
                {"id":"h1","category":"History","difficulty":"easy","prompt":"P4","choices":["a","b"],"answer":1}
            ]}"#,
        )
        .unwrap();
        let mut used = BTreeSet::new();
        used.insert("s1".to_string());

        let counts = bank.category_counts(&used);
        let science = counts
            .iter()
            .find(|entry| entry.category == "Science")
            .unwrap();
        assert_eq!(science.difficulties[0].difficulty, TriviaDifficulty::Easy);
        assert_eq!(science.difficulties[0].total, 2);
        assert_eq!(science.difficulties[0].remaining, 1);
        assert_eq!(science.difficulties[1].total, 1);
        assert_eq!(science.difficulties[1].remaining, 1);
        assert_eq!(science.difficulties[2].total, 0);
        assert_eq!(science.difficulties[2].remaining, 0);

        let history = counts
            .iter()
            .find(|entry| entry.category == "History")
            .unwrap();
        assert_eq!(history.difficulties[0].total, 1);
        assert_eq!(history.difficulties[0].remaining, 1);
    }

    #[test]
    fn used_today_ignores_previous_days() {
        let mut state = State::new();
        state.trivia_usage.day = day_of(now_ms(), 0);
        state.trivia_usage.used.insert("q1".to_string());
        assert_eq!(used_today(&state, 0).len(), 1);

        state.trivia_usage.day = day_of(now_ms(), 0) - 1;
        assert!(used_today(&state, 0).is_empty());
    }

    #[test]
    fn day_of_follows_the_offset() {
        assert_eq!(day_of(86_399_999, 0), 0);
        assert_eq!(day_of(86_400_000, 0), 1);
        assert_eq!(day_of(86_399_999, 330), 1);
        assert_eq!(day_of(115_199_999, -480), 0);
        assert_eq!(day_of(115_200_000, -480), 1);
    }

    #[test]
    fn usage_resets_only_on_a_new_day() {
        let mut usage = TriviaUsage {
            day: 7,
            used: ["q0".to_string()].into_iter().collect(),
        };
        usage.start_day(7);
        assert_eq!(usage.used.len(), 1);
        usage.start_day(8);
        assert_eq!(usage.day, 8);
        assert!(usage.used.is_empty());
    }

    #[test]
    fn starting_games_avoids_questions_used_on_the_same_day() {
        let bank = small_bank(4);
        let mut state = State::new();

        let start = |state: &mut State, day: i64| -> Vec<String> {
            state.games.push(trivia_setup(2));
            let id = state.games.last().unwrap().id.clone();
            start_game(state, &id, &bank, day).unwrap();
            state
                .games
                .last()
                .unwrap()
                .trivia
                .questions
                .iter()
                .map(|question| question.id.clone())
                .collect()
        };

        let first = start(&mut state, 100);
        let second = start(&mut state, 100);
        assert_eq!(first.len(), 2);
        assert_eq!(second.len(), 2);
        assert!(first.iter().all(|id| !second.contains(id)));
        assert_eq!(state.trivia_usage.used.len(), 4);

        let third = start(&mut state, 101);
        assert_eq!(third.len(), 2);
        assert_eq!(state.trivia_usage.day, 101);
        assert_eq!(state.trivia_usage.used.len(), 2);
    }

    #[test]
    fn first_answer_locks_and_deadline_blocks() {
        let bank = bank();
        let mut game = trivia_game(&bank, 2);
        let (player, _) = crate::game::ensure_player(&mut game, "k1", "127.0.0.1", 1);
        assert!(player.tickets.is_empty());

        answer(&mut game, "k1", 0, 0).unwrap();
        assert_eq!(
            answer(&mut game, "k1", 0, 1).unwrap_err().message,
            "You already answered"
        );

        assert!(!tick(&mut game), "untimed questions never tick");
        game.trivia.config.timed = true;
        game.trivia.question_started_at = now_ms().saturating_sub(16_000);
        assert!(tick(&mut game));
        assert_eq!(game.trivia.phase, TriviaPhase::Revealed);
        assert_eq!(
            answer(&mut game, "k2", 0, 0).unwrap_err().message,
            "Answering is closed"
        );
    }

    #[test]
    fn reveal_and_next_advance_until_done() {
        let bank = bank();
        let mut game = trivia_game(&bank, 2);
        reveal(&mut game).unwrap();
        assert!(!next_question(&mut game).unwrap());
        assert_eq!(game.trivia.current, 1);
        assert_eq!(game.trivia.phase, TriviaPhase::Answering);
        reveal(&mut game).unwrap();
        assert!(next_question(&mut game).unwrap());
        assert_eq!(game.trivia.phase, TriviaPhase::Done);
        assert_eq!(game.status, Status::Finished);
    }

    #[test]
    fn counts_and_quickest_correct_ignore_wrong_answers() {
        let bank = bank();
        let mut game = trivia_game(&bank, 2);
        let correct = game.trivia.questions[0].answer;
        let wrong = ((usize::from(correct) + 1) % game.trivia.questions[0].choices.len()) as u8;

        game.players.insert(
            "wrong-first".to_string(),
            crate::model::Player {
                id: "11111".to_string(),
                name: Some("Wrong".to_string()),
                ip: "127.0.0.1".to_string(),
                created_at: 0,
                tickets: Vec::new(),
            },
        );
        game.players.insert(
            "right-second".to_string(),
            crate::model::Player {
                id: "22222".to_string(),
                name: Some("Right".to_string()),
                ip: "127.0.0.1".to_string(),
                created_at: 0,
                tickets: Vec::new(),
            },
        );

        answer(&mut game, "wrong-first", 0, wrong).unwrap();
        answer(&mut game, "right-second", 0, correct).unwrap();

        let counts = counts(&game);
        assert_eq!(counts[usize::from(wrong)], 1);
        assert_eq!(counts[usize::from(correct)], 1);

        let (key, at) = quickest_correct(&game, 0).unwrap();
        assert_eq!(key, "right-second");
        assert!(at >= game.trivia.question_started_at);
    }

    #[test]
    fn correct_answers_are_ranked_and_scores_aggregate() {
        let bank = bank();
        let mut game = trivia_game(&bank, 2);
        for (key, id, name) in [
            ("p1", "11111", "One"),
            ("p2", "22222", "Two"),
            ("p3", "33333", "Three"),
        ] {
            game.players.insert(
                key.to_string(),
                crate::model::Player {
                    id: id.to_string(),
                    name: Some(name.to_string()),
                    ip: "127.0.0.1".to_string(),
                    created_at: 0,
                    tickets: Vec::new(),
                },
            );
        }

        let correct_first = game.trivia.questions[0].answer;
        let wrong_first =
            ((usize::from(correct_first) + 1) % game.trivia.questions[0].choices.len()) as u8;
        answer(&mut game, "p1", 0, correct_first).unwrap();
        answer(&mut game, "p2", 0, correct_first).unwrap();
        answer(&mut game, "p3", 0, wrong_first).unwrap();
        game.trivia.answers[0].get_mut("p1").unwrap().at = 1_000;
        game.trivia.answers[0].get_mut("p2").unwrap().at = 500;
        game.trivia.answers[0].get_mut("p3").unwrap().at = 100;

        reveal(&mut game).unwrap();
        next_question(&mut game).unwrap();

        let correct_second = game.trivia.questions[1].answer;
        let wrong_second =
            ((usize::from(correct_second) + 1) % game.trivia.questions[1].choices.len()) as u8;
        answer(&mut game, "p1", 1, correct_second).unwrap();
        answer(&mut game, "p2", 1, wrong_second).unwrap();
        answer(&mut game, "p3", 1, correct_second).unwrap();
        game.trivia.answers[1].get_mut("p1").unwrap().at = 2_000;
        game.trivia.answers[1].get_mut("p3").unwrap().at = 1_500;

        assert_eq!(correct_answers(&game, 0), vec![("p2", 500), ("p1", 1_000)]);
        assert_eq!(
            correct_answers(&game, 1),
            vec![("p3", 1_500), ("p1", 2_000)]
        );
        assert_eq!(total_correct(&game), 4);
        assert_eq!(scores(&game), vec![("p1", 2), ("p2", 1), ("p3", 1)]);
    }
}
