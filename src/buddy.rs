//! Buddy Quiz: question bank plus the pairing and turn state machine.
//!
//! The bank is small, so it lives in memory and is filtered by tag on demand.
//! Every state transition for a buddy game lives here; route handlers only
//! authenticate, lock, call one function and rebuild the view.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use rand::seq::{IndexedRandom, SliceRandom};
use serde::Deserialize;

use crate::assets;
use crate::auth::ApiError;
use crate::game::{get_game_mut, recalc_status, require_active, require_kind};
use crate::model::{
    now_ms, BuddyAnswer, BuddyConfig, BuddyGrade, BuddyPair, BuddyPairPhase, BuddyQuestion, Game,
    GameKind, State, Status,
};

const BANK_FILE: &str = "buddy.json";
const MAX_TEXT_CHARS: usize = 200;

#[derive(Deserialize)]
struct SeedFile {
    questions: Vec<BuddyQuestion>,
}

pub struct BuddyBank {
    pub questions: Vec<BuddyQuestion>,
    /// Sorted distinct non-empty tags.
    pub tags: Vec<String>,
    /// Tagged question count per tag.
    pub tag_counts: BTreeMap<String, usize>,
    /// Untagged question count.
    pub generic_count: usize,
}

fn normalize_question(mut question: BuddyQuestion) -> Result<BuddyQuestion, String> {
    question.id = question.id.trim().to_string();
    question.prompt = question.prompt.trim().to_string();
    if question.id.is_empty() {
        return Err("a question id must not be empty".to_string());
    }
    if question.prompt.is_empty() {
        return Err(format!("question {} has an empty prompt", question.id));
    }
    question.tag = question
        .tag
        .map(|tag| tag.trim().to_string())
        .filter(|tag| !tag.is_empty());
    question.choices = question
        .choices
        .into_iter()
        .map(|choice| choice.trim().to_string())
        .collect();
    if !question.choices.is_empty() {
        if !matches!(question.choices.len(), 2 | 4) {
            return Err(format!(
                "question {} must have 0, 2 or 4 choices",
                question.id
            ));
        }
        if question.choices.iter().any(String::is_empty) {
            return Err(format!("question {} has an empty choice", question.id));
        }
    }
    Ok(question)
}

/// Read `<DATA_DIR>/buddy.json` when present, otherwise the bundled seed.
/// Edits are picked up on restart; there is deliberately no rebuild endpoint
/// because the bank is small and a restart is cheap.
pub fn load(data_dir: &Path) -> Result<BuddyBank, String> {
    let path = data_dir.join(BANK_FILE);
    let (json, label) = if path.exists() {
        (
            fs::read_to_string(&path)
                .map_err(|err| format!("could not read {}: {err}", path.display()))?,
            path.display().to_string(),
        )
    } else {
        (
            assets::BUDDY_SEED_JSON.to_string(),
            "bundled buddy seed".to_string(),
        )
    };
    let seed: SeedFile =
        serde_json::from_str(&json).map_err(|err| format!("invalid {label}: {err}"))?;
    BuddyBank::new(seed.questions).map_err(|err| format!("invalid {label}: {err}"))
}

impl BuddyBank {
    fn new(questions: Vec<BuddyQuestion>) -> Result<BuddyBank, String> {
        if questions.is_empty() {
            return Err("no questions configured".to_string());
        }
        let mut seen = BTreeSet::new();
        let mut cleaned = Vec::with_capacity(questions.len());
        for question in questions {
            let question = normalize_question(question)?;
            if !seen.insert(question.id.clone()) {
                return Err(format!("duplicate question id '{}'", question.id));
            }
            cleaned.push(question);
        }

        let mut tag_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut generic_count = 0;
        for question in &cleaned {
            match &question.tag {
                Some(tag) => *tag_counts.entry(tag.clone()).or_default() += 1,
                None => generic_count += 1,
            }
        }
        let tags = tag_counts.keys().cloned().collect();
        Ok(BuddyBank {
            questions: cleaned,
            tags,
            tag_counts,
            generic_count,
        })
    }

    /// A new game starts with only the untagged questions eligible, capped at
    /// the usual five so a large generic bank does not make every game long.
    pub fn initial_config(&self) -> BuddyConfig {
        let question_count = self.eligible_count(&[]).clamp(1, 5) as u8;
        BuddyConfig {
            question_count,
            tags: Vec::new(),
        }
    }

    fn is_eligible(question: &BuddyQuestion, tags: &[String]) -> bool {
        match &question.tag {
            None => true,
            Some(tag) => tags.iter().any(|selected| selected == tag),
        }
    }

    pub fn eligible_count(&self, tags: &[String]) -> usize {
        self.questions
            .iter()
            .filter(|question| Self::is_eligible(question, tags))
            .count()
    }

    pub fn validate_config(&self, config: &BuddyConfig) -> Result<(), String> {
        if !(1..=50).contains(&config.question_count) {
            return Err("Question count must be between 1 and 50".to_string());
        }
        for tag in &config.tags {
            if !self.tag_counts.contains_key(tag) {
                return Err(format!("unknown buddy tag '{tag}'"));
            }
        }
        if self.eligible_count(&config.tags) < usize::from(config.question_count) {
            return Err("not enough buddy questions for the selected tags".to_string());
        }
        Ok(())
    }

    /// Fresh random draw; a later pair may see questions an earlier pair saw,
    /// but one pair never sees a duplicate.
    pub fn choose(&self, tags: &[String], count: usize) -> Result<Vec<BuddyQuestion>, String> {
        let mut pool: Vec<BuddyQuestion> = self
            .questions
            .iter()
            .filter(|question| Self::is_eligible(question, tags))
            .cloned()
            .collect();
        if pool.len() < count {
            return Err("not enough buddy questions for the selected tags".to_string());
        }
        pool.shuffle(&mut rand::rng());
        pool.truncate(count);
        Ok(pool)
    }
}

fn key_for_id<'a>(game: &'a Game, player_id: &str) -> Option<&'a str> {
    game.players
        .iter()
        .find(|(_, player)| player.id == player_id)
        .map(|(key, _)| key.as_str())
}

/// Pairs whose members selected each other, deduplicated and sorted by session key.
pub fn mutual_pairs(game: &Game) -> Vec<(String, String)> {
    let mut pairs: BTreeSet<(String, String)> = BTreeSet::new();
    for (key, target) in &game.buddy.selections {
        let Some(target_key) = key_for_id(game, target) else {
            continue;
        };
        if target_key == key {
            continue;
        }
        let Some(my_id) = game.players.get(key).map(|player| &player.id) else {
            continue;
        };
        if game.buddy.selections.get(target_key) != Some(my_id) {
            continue;
        }
        let (first, second) = if key.as_str() < target_key {
            (key.clone(), target_key.to_string())
        } else {
            (target_key.to_string(), key.clone())
        };
        pairs.insert((first, second));
    }
    pairs.into_iter().collect()
}

pub fn mutual_partner<'a>(game: &'a Game, key: &str) -> Option<&'a str> {
    let target = game.buddy.selections.get(key)?;
    let target_key = key_for_id(game, target)?;
    if target_key == key {
        return None;
    }
    let my_id = &game.players.get(key)?.id;
    (game.buddy.selections.get(target_key) == Some(my_id)).then_some(target_key)
}

pub fn pair_for_player<'a>(game: &'a Game, key: &str) -> Option<&'a BuddyPair> {
    game.buddy
        .pairs
        .iter()
        .find(|pair| pair.players.iter().any(|player| player == key))
}

pub fn current_pair(game: &Game) -> Option<&BuddyPair> {
    game.buddy
        .current_pair
        .and_then(|index| game.buddy.pairs.get(index))
}

/// Half points per player, aligned to `pair.players`; a missing grade scores zero.
pub fn pair_points(pair: &BuddyPair) -> Vec<u32> {
    pair.players
        .iter()
        .map(|key| {
            pair.grades
                .iter()
                .map(|grades| {
                    grades
                        .get(key)
                        .map(|grade| grade.points_half())
                        .unwrap_or_default()
                })
                .sum()
        })
        .collect()
}

pub fn joint_points(pair: &BuddyPair) -> u32 {
    pair_points(pair).into_iter().sum()
}

pub fn set_config(game: &mut Game, config: BuddyConfig, bank: &BuddyBank) -> Result<(), ApiError> {
    require_kind(game, GameKind::BuddyQuiz)?;
    if game.started {
        return Err(ApiError::conflict(
            "Configuration is locked once the game has started",
        ));
    }
    bank.validate_config(&config).map_err(ApiError::bad)?;
    let mut tags = config.tags;
    tags.sort();
    tags.dedup();
    game.buddy.config = BuddyConfig {
        question_count: config.question_count,
        tags,
    };
    Ok(())
}

pub fn select_buddy(
    game: &mut Game,
    player_key: &str,
    buddy_id: Option<&str>,
) -> Result<(), ApiError> {
    require_kind(game, GameKind::BuddyQuiz)?;
    if game.started {
        return Err(ApiError::conflict(
            "Pairing is closed once the game has started",
        ));
    }
    let Some(me_id) = game.players.get(player_key).map(|player| player.id.clone()) else {
        return Err(ApiError::not_found("Player not found"));
    };
    let Some(buddy_id) = buddy_id else {
        game.buddy.selections.remove(player_key);
        return Ok(());
    };
    if buddy_id == me_id {
        return Err(ApiError::bad("Choose another player"));
    }
    if !game.players.values().any(|player| player.id == buddy_id) {
        return Err(ApiError::not_found("Player not found"));
    }
    game.buddy
        .selections
        .insert(player_key.to_string(), buddy_id.to_string());
    Ok(())
}

pub fn start_game(state: &mut State, game_id: &str, bank: &BuddyBank) -> Result<u32, ApiError> {
    let game = get_game_mut(state, game_id)?;
    require_kind(game, GameKind::BuddyQuiz)?;
    if game.started {
        return Err(ApiError::conflict("Game already started"));
    }
    bank.validate_config(&game.buddy.config)
        .map_err(ApiError::bad)?;
    let pairs = mutual_pairs(game);
    if pairs.is_empty() {
        return Err(ApiError::bad("At least one mutual buddy pair is required"));
    }
    game.buddy.pairs = pairs
        .into_iter()
        .map(|(first, second)| BuddyPair {
            players: vec![first, second],
            ..BuddyPair::default()
        })
        .collect();
    game.buddy.selections.clear();
    game.buddy.current_pair = None;
    game.started = true;
    game.started_at = now_ms();
    recalc_status(game);
    Ok(game.number)
}

pub fn pick_pair(game: &mut Game, bank: &BuddyBank) -> Result<usize, ApiError> {
    require_kind(game, GameKind::BuddyQuiz)?;
    if !game.started {
        return Err(ApiError::conflict("Game has not started"));
    }
    require_active(game)?;
    if game.buddy.current_pair.is_some() {
        return Err(ApiError::conflict("Finish the current pair first"));
    }
    let pending: Vec<usize> = game
        .buddy
        .pairs
        .iter()
        .enumerate()
        .filter(|(_, pair)| pair.phase == BuddyPairPhase::Pending)
        .map(|(index, _)| index)
        .collect();
    if pending.is_empty() {
        return Err(ApiError::conflict("Every pair has had a turn"));
    }
    let index = *pending
        .choose(&mut rand::rng())
        .expect("a pending pair exists");
    let questions = bank
        .choose(
            &game.buddy.config.tags,
            usize::from(game.buddy.config.question_count),
        )
        .map_err(ApiError::bad)?;
    let count = questions.len();
    let pair = &mut game.buddy.pairs[index];
    pair.questions = questions;
    pair.current = 0;
    pair.phase = BuddyPairPhase::Answering;
    pair.answers = vec![BTreeMap::new(); count];
    pair.grades = vec![BTreeMap::new(); count];
    pair.started_at = now_ms();
    pair.finished_at = 0;
    game.buddy.current_pair = Some(index);
    Ok(index)
}

pub fn answer(
    game: &mut Game,
    player_key: &str,
    question: usize,
    choice: Option<u8>,
    text: Option<&str>,
) -> Result<BuddyAnswer, ApiError> {
    require_kind(game, GameKind::BuddyQuiz)?;
    if !game.started {
        return Err(ApiError::conflict("Game has not started"));
    }
    let index = game
        .buddy
        .current_pair
        .ok_or_else(|| ApiError::conflict("No pair is answering"))?;
    let pair = game
        .buddy
        .pairs
        .get(index)
        .ok_or_else(|| ApiError::conflict("No pair is answering"))?;
    if pair.phase != BuddyPairPhase::Answering {
        return Err(ApiError::conflict("No pair is answering"));
    }
    if question != pair.current {
        return Err(ApiError::conflict("That question is not open"));
    }
    if !pair.players.iter().any(|key| key == player_key) {
        return Err(ApiError::conflict("It is not your pair's turn"));
    }
    if pair
        .answers
        .get(question)
        .is_some_and(|answers| answers.contains_key(player_key))
    {
        return Err(ApiError::conflict("You already answered"));
    }
    let asked = pair
        .questions
        .get(question)
        .ok_or_else(|| ApiError::conflict("That question is not open"))?;

    let entry = if asked.choices.is_empty() {
        if choice.is_some() {
            return Err(ApiError::bad("Type an answer"));
        }
        let raw = text.ok_or_else(|| ApiError::bad("Type an answer"))?;
        let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
        let cleaned: String = cleaned.trim().chars().take(MAX_TEXT_CHARS).collect();
        if cleaned.is_empty() {
            return Err(ApiError::bad("Answer must not be empty"));
        }
        BuddyAnswer {
            choice: None,
            text: Some(cleaned),
            at: now_ms(),
        }
    } else {
        if text.is_some_and(|value| !value.trim().is_empty()) {
            return Err(ApiError::bad("Choose an answer"));
        }
        let choice = choice.ok_or_else(|| ApiError::bad("Choose an answer"))?;
        if usize::from(choice) >= asked.choices.len() {
            return Err(ApiError::bad("Invalid choice"));
        }
        BuddyAnswer {
            choice: Some(choice),
            text: None,
            at: now_ms(),
        }
    };

    if let Some(slot) = game.buddy.pairs[index].answers.get_mut(question) {
        slot.insert(player_key.to_string(), entry.clone());
    }
    Ok(entry)
}

pub fn grade(
    game: &mut Game,
    question: usize,
    player_id: &str,
    grade: BuddyGrade,
) -> Result<(), ApiError> {
    require_kind(game, GameKind::BuddyQuiz)?;
    let index = game
        .buddy
        .current_pair
        .ok_or_else(|| ApiError::conflict("No pair is answering"))?;
    let pair = game
        .buddy
        .pairs
        .get(index)
        .ok_or_else(|| ApiError::conflict("No pair is answering"))?;
    if pair.phase != BuddyPairPhase::Answering {
        return Err(ApiError::conflict("No pair is answering"));
    }
    if question != pair.current {
        return Err(ApiError::conflict("That question is not open"));
    }
    let key = pair
        .players
        .iter()
        .find(|key| {
            game.players
                .get(*key)
                .is_some_and(|player| player.id == player_id)
        })
        .cloned()
        .ok_or_else(|| ApiError::bad("That player is not in the current pair"))?;
    if let Some(slot) = game.buddy.pairs[index].grades.get_mut(question) {
        slot.insert(key, grade);
    }
    Ok(())
}

/// Advance to the next question, or finish the pair. Returns true when the game
/// itself finished (every pair is done).
pub fn next_question(game: &mut Game) -> Result<bool, ApiError> {
    require_kind(game, GameKind::BuddyQuiz)?;
    let index = game
        .buddy
        .current_pair
        .ok_or_else(|| ApiError::conflict("No pair is answering"))?;
    let pair = game
        .buddy
        .pairs
        .get(index)
        .ok_or_else(|| ApiError::conflict("No pair is answering"))?;
    if pair.phase != BuddyPairPhase::Answering {
        return Err(ApiError::conflict("No pair is answering"));
    }
    let current = pair.current;
    let graded = pair.players.iter().all(|key| {
        pair.grades
            .get(current)
            .is_some_and(|grades| grades.contains_key(key))
    });
    if !graded {
        return Err(ApiError::conflict("Grade both players before advancing"));
    }

    let pair = &mut game.buddy.pairs[index];
    if current + 1 >= pair.questions.len() {
        pair.phase = BuddyPairPhase::Done;
        pair.finished_at = now_ms();
        game.buddy.current_pair = None;
        recalc_status(game);
        return Ok(game.status == Status::Finished);
    }
    pair.current += 1;
    Ok(false)
}

/// Drop a leaving player's own pick and every pick that pointed at them.
pub fn forget_player(game: &mut Game, key: &str) {
    let id = game.players.get(key).map(|player| player.id.clone());
    game.buddy.selections.remove(key);
    if let Some(id) = id {
        game.buddy.selections.retain(|_, target| target != &id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Categories;

    fn bank(json: &str) -> BuddyBank {
        let seed: SeedFile = serde_json::from_str(json).expect("seed parses");
        BuddyBank::new(seed.questions).expect("bank validates")
    }

    #[test]
    fn bank_indexes_tags_and_generic_questions() {
        let bank = bank(
            r#"{"questions":[
                {"id":"g1","prompt":"Generic?"},
                {"id":"c1","prompt":"Couple?","tag":"couple"},
                {"id":"c2","prompt":"Couple two?","tag":" couple "},
                {"id":"f1","prompt":"Friends?","tag":"friends"}
            ]}"#,
        );
        assert_eq!(bank.tags, vec!["couple".to_string(), "friends".to_string()]);
        assert_eq!(bank.tag_counts["couple"], 2);
        assert_eq!(bank.generic_count, 1);
        assert_eq!(bank.eligible_count(&[]), 1);
        assert_eq!(bank.eligible_count(&["couple".to_string()]), 3);
    }

    #[test]
    fn initial_config_counts_only_generic_questions() {
        let bank = bank(
            r#"{"questions":[
                {"id":"g1","prompt":"One?"},
                {"id":"g2","prompt":"Two?"},
                {"id":"c1","prompt":"Three?","tag":"couple"}
            ]}"#,
        );
        let config = bank.initial_config();
        assert_eq!(config.question_count, 2);
        assert!(config.tags.is_empty());
    }

    #[test]
    fn initial_config_caps_the_default_at_five() {
        let many: Vec<String> = (0..10)
            .map(|index| format!(r#"{{"id":"g{index}","prompt":"Q{index}?"}}"#))
            .collect();
        let bank = bank(&format!(r#"{{"questions":[{}]}}"#, many.join(",")));
        assert_eq!(bank.initial_config().question_count, 5);
    }

    #[test]
    fn bank_rejects_bad_choice_counts_and_duplicate_ids() {
        let too_many = r#"{"questions":[{"id":"a","prompt":"A?","choices":["1","2","3"]}]}"#;
        let seed: SeedFile = serde_json::from_str(too_many).expect("seed parses");
        assert!(BuddyBank::new(seed.questions).is_err());

        let duplicate = r#"{"questions":[{"id":"a","prompt":"A?"},{"id":"a","prompt":"B?"}]}"#;
        let seed: SeedFile = serde_json::from_str(duplicate).expect("seed parses");
        assert!(BuddyBank::new(seed.questions).is_err());
    }

    #[test]
    fn validate_config_checks_count_tags_and_pool_size() {
        let bank = bank(
            r#"{"questions":[
                {"id":"g1","prompt":"One?"},
                {"id":"c1","prompt":"Two?","tag":"couple"}
            ]}"#,
        );
        let ok = BuddyConfig {
            question_count: 2,
            tags: vec!["couple".to_string()],
        };
        assert!(bank.validate_config(&ok).is_ok());

        let too_many = BuddyConfig {
            question_count: 3,
            tags: vec!["couple".to_string()],
        };
        assert_eq!(
            bank.validate_config(&too_many),
            Err("not enough buddy questions for the selected tags".to_string())
        );

        let unknown = BuddyConfig {
            question_count: 1,
            tags: vec!["nope".to_string()],
        };
        assert_eq!(
            bank.validate_config(&unknown),
            Err("unknown buddy tag 'nope'".to_string())
        );

        let zero = BuddyConfig {
            question_count: 0,
            tags: Vec::new(),
        };
        assert_eq!(
            bank.validate_config(&zero),
            Err("Question count must be between 1 and 50".to_string())
        );
    }

    fn buddy_game() -> Game {
        let mut game = Game::new(1, GameKind::BuddyQuiz, Categories::default());
        game.buddy.config = BuddyConfig {
            question_count: 1,
            tags: Vec::new(),
        };
        game
    }

    fn add_player(game: &mut Game, key: &str, id: &str) {
        let (player, _) = crate::game::ensure_player(game, key, "127.0.0.1", 1);
        player.id = id.to_string();
    }

    #[test]
    fn selections_pair_only_when_mutual() {
        let mut game = buddy_game();
        add_player(&mut game, "a", "10001");
        add_player(&mut game, "b", "10002");
        select_buddy(&mut game, "a", Some("10002")).unwrap();
        assert!(mutual_pairs(&game).is_empty());
        assert!(mutual_partner(&game, "a").is_none());

        select_buddy(&mut game, "b", Some("10001")).unwrap();
        assert_eq!(
            mutual_pairs(&game),
            vec![("a".to_string(), "b".to_string())]
        );
        assert_eq!(mutual_partner(&game, "a"), Some("b"));
        assert_eq!(mutual_partner(&game, "b"), Some("a"));
    }

    #[test]
    fn forget_player_drops_both_directions() {
        let mut game = buddy_game();
        add_player(&mut game, "a", "10001");
        add_player(&mut game, "b", "10002");
        select_buddy(&mut game, "a", Some("10002")).unwrap();
        select_buddy(&mut game, "b", Some("10001")).unwrap();
        forget_player(&mut game, "a");
        assert!(game.buddy.selections.is_empty());
        assert!(mutual_pairs(&game).is_empty());
    }

    #[test]
    fn open_questions_store_trimmed_text_and_reject_empty() {
        let bank = bank(r#"{"questions":[{"id":"g1","prompt":"Open?"}]}"#);
        let mut state = State::new();
        let mut game = buddy_game();
        add_player(&mut game, "a", "10001");
        add_player(&mut game, "b", "10002");
        select_buddy(&mut game, "a", Some("10002")).unwrap();
        select_buddy(&mut game, "b", Some("10001")).unwrap();
        state.games.push(game);
        let game_id = state.games[0].id.clone();
        start_game(&mut state, &game_id, &bank).unwrap();
        pick_pair(&mut state.games[0], &bank).unwrap();

        assert_eq!(
            answer(&mut state.games[0], "a", 0, None, Some("   "))
                .unwrap_err()
                .message,
            "Answer must not be empty"
        );
        let saved = answer(&mut state.games[0], "a", 0, None, Some(" blue\ntoo ")).unwrap();
        assert_eq!(saved.text.as_deref(), Some("bluetoo"));
        assert_eq!(
            answer(&mut state.games[0], "a", 0, None, Some("again"))
                .unwrap_err()
                .message,
            "You already answered"
        );
    }
}
