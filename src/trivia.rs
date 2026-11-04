use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use rand::seq::SliceRandom;
use serde::Deserialize;

use crate::assets;
use crate::auth::ApiError;
use crate::game::{get_game_mut, recalc_status, require_kind};
use crate::model::{
    now_ms, Game, GameKind, State, TriviaAnswer, TriviaConfig, TriviaDifficulty, TriviaPhase,
    TriviaQuestion,
};

#[derive(Clone, Debug)]
pub struct QuestionBank {
    pub questions: Vec<TriviaQuestion>,
    pub categories: Vec<String>,
}

#[derive(Deserialize)]
struct SeedFile {
    questions: Vec<TriviaQuestion>,
}

fn parse(json: &str) -> Result<QuestionBank, String> {
    let seed: SeedFile =
        serde_json::from_str(json).map_err(|err| format!("cannot parse questions: {err}"))?;
    if seed.questions.is_empty() {
        return Err("no questions configured".to_string());
    }

    let mut ids = BTreeSet::new();
    let mut categories = BTreeSet::new();
    for question in &seed.questions {
        if question.id.trim().is_empty() {
            return Err("question id must not be empty".to_string());
        }
        if !ids.insert(question.id.clone()) {
            return Err(format!("duplicate question id '{}'", question.id));
        }
        if question.category.trim().is_empty() {
            return Err(format!("question '{}' has no category", question.id));
        }
        if question.prompt.trim().is_empty() {
            return Err(format!("question '{}' has no prompt", question.id));
        }
        if question.answer > 3 {
            return Err(format!(
                "question '{}' has an invalid answer index",
                question.id
            ));
        }
        if question.difficulty.is_none() {
            return Err(format!("question '{}' has no difficulty", question.id));
        }
        if question
            .choices
            .iter()
            .any(|choice| choice.trim().is_empty())
        {
            return Err(format!("question '{}' has an empty choice", question.id));
        }
        categories.insert(question.category.clone());
    }

    Ok(QuestionBank {
        questions: seed.questions,
        categories: categories.into_iter().collect(),
    })
}

pub fn load(data_dir: &Path) -> Result<QuestionBank, String> {
    let path = data_dir.join("trivia.json");
    if path.exists() {
        let json = fs::read_to_string(&path)
            .map_err(|err| format!("could not read {}: {err}", path.display()))?;
        return parse(&json).map_err(|err| format!("invalid {}: {err}", path.display()));
    }
    parse(assets::TRIVIA_SEED_JSON).map_err(|err| format!("bundled trivia seed: {err}"))
}

pub fn validate_config(config: &TriviaConfig, bank: &QuestionBank) -> Result<(), String> {
    if config.categories.is_empty() {
        return Err("Select at least one category".to_string());
    }
    for name in &config.categories {
        if !bank.categories.iter().any(|category| category == name) {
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
    let available = bank
        .questions
        .iter()
        .filter(|question| config.categories.contains(&question.category))
        .filter(|question| {
            question
                .difficulty
                .is_some_and(|difficulty| config.difficulties.contains(&difficulty))
        })
        .count();
    if available < usize::from(config.question_count) {
        return Err("not enough questions for the selected categories".to_string());
    }
    Ok(())
}

/// Length of one trivia day.
pub const DAY_MS: i64 = 86_400_000;

/// The trivia day containing `now_ms`, shifted by `offset_minutes` from UTC
/// (0 = UTC, 330 = UTC+05:30, -480 = UTC-08:00). `div_euclid` keeps the day number
/// correct for shifted timestamps before the epoch.
pub fn day_of(now_ms: u64, offset_minutes: i64) -> i64 {
    (now_ms as i64 + offset_minutes * 60_000).div_euclid(DAY_MS)
}

pub fn choose_questions(
    bank: &QuestionBank,
    categories: &[String],
    difficulties: &[TriviaDifficulty],
    count: usize,
    used: &BTreeSet<String>,
) -> Result<Vec<TriviaQuestion>, String> {
    for name in categories {
        if !bank.categories.iter().any(|category| category == name) {
            return Err(format!("unknown trivia category '{name}'"));
        }
    }
    let mut fresh = Vec::new();
    let mut repeats = Vec::new();
    for question in bank
        .questions
        .iter()
        .filter(|question| categories.contains(&question.category))
        .filter(|question| {
            question
                .difficulty
                .is_some_and(|difficulty| difficulties.contains(&difficulty))
        })
    {
        if used.contains(&question.id) {
            repeats.push(question.clone());
        } else {
            fresh.push(question.clone());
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
        validate_config(&game.trivia.config, bank).map_err(ApiError::bad)?;
        game.trivia.config.clone()
    };

    state.trivia_usage.start_day(day);
    let questions = choose_questions(
        bank,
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
    if choice > 3 {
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
    validate_config(&config, bank).map_err(ApiError::bad)?;
    game.trivia.config = config;
    Ok(())
}

pub fn counts(game: &Game) -> [usize; 4] {
    let mut counts = [0usize; 4];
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
        parse(assets::TRIVIA_SEED_JSON).unwrap()
    }

    fn small_bank(count: usize) -> QuestionBank {
        let questions: Vec<String> = (0..count)
            .map(|i| {
                format!(
                    r#"{{"id":"q{i}","category":"Science","difficulty":"easy","prompt":"P{i}?","choices":["a","b","c","d"],"answer":0}}"#
                )
            })
            .collect();
        parse(&format!(r#"{{"questions":[{}]}}"#, questions.join(","))).unwrap()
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
        assert!(!bank.questions.is_empty());
        assert!(bank.categories.contains(&"Science".to_string()));
    }

    #[test]
    fn malformed_custom_bank_is_an_error_but_missing_bank_uses_the_seed() {
        let dir =
            std::env::temp_dir().join(format!("games-trivia-load-{}", crate::model::random_hex(8)));
        fs::create_dir_all(&dir).unwrap();

        let bank = load(&dir).expect("missing custom bank falls back to the bundled seed");
        assert!(!bank.questions.is_empty());

        fs::write(dir.join("trivia.json"), r#"{"questions":["broken"]}"#).unwrap();
        let err = load(&dir).expect_err("malformed custom bank must fail startup");
        assert!(err.contains("trivia.json"), "{err}");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parse_rejects_malformed() {
        let missing_difficulty = r#"{"questions":[{"id":"a","category":"C","prompt":"P","choices":["1","2","3","4"],"answer":0}]}"#;
        assert!(parse(missing_difficulty).is_err());

        let three_choices = r#"{"questions":[{"id":"a","category":"C","difficulty":"easy","prompt":"P","choices":["1","2","3"],"answer":0}]}"#;
        assert!(parse(three_choices).is_err());

        let duplicate = r#"{"questions":[
            {"id":"a","category":"C","difficulty":"easy","prompt":"P","choices":["1","2","3","4"],"answer":0},
            {"id":"a","category":"C","difficulty":"hard","prompt":"Q","choices":["1","2","3","4"],"answer":1}]}"#;
        assert!(parse(duplicate).is_err());

        let bad_answer = r#"{"questions":[{"id":"a","category":"C","difficulty":"easy","prompt":"P","choices":["1","2","3","4"],"answer":4}]}"#;
        assert!(parse(bad_answer).is_err());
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
        assert!(validate_config(&config, &bank).is_ok());
        config.timed = true;
        assert!(validate_config(&config, &bank).is_err());
    }

    #[test]
    fn choose_questions_respects_category_difficulty_and_count() {
        let bank = bank();
        let picked = choose_questions(
            &bank,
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
        let too_many = bank.questions.len() + 1;
        assert!(choose_questions(
            &bank,
            &["Science".to_string()],
            &TRIVIA_DIFFICULTIES,
            too_many,
            &BTreeSet::new(),
        )
        .is_err());
        assert!(choose_questions(
            &bank,
            &["Nope".to_string()],
            &TRIVIA_DIFFICULTIES,
            1,
            &BTreeSet::new()
        )
        .is_err());
        let hard_count = bank
            .questions
            .iter()
            .filter(|question| question.difficulty == Some(TriviaDifficulty::Hard))
            .count();
        assert!(choose_questions(
            &bank,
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

        let first: Vec<String> = choose_questions(&bank, &easy, &difficulties, 2, &used)
            .unwrap()
            .into_iter()
            .map(|question| question.id)
            .collect();
        assert_eq!(first.len(), 2);
        used.extend(first.iter().cloned());

        let second: Vec<String> = choose_questions(&bank, &easy, &difficulties, 2, &used)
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

        let first: Vec<String> = choose_questions(&bank, &easy, &difficulties, 2, &used)
            .unwrap()
            .into_iter()
            .map(|question| question.id)
            .collect();
        used.extend(first.iter().cloned());

        let second: Vec<String> = choose_questions(&bank, &easy, &difficulties, 2, &used)
            .unwrap()
            .into_iter()
            .map(|question| question.id)
            .collect();
        assert_eq!(second.len(), 2);
        assert_eq!(second.iter().filter(|id| used.contains(*id)).count(), 1);
        assert_eq!(second.iter().filter(|id| !used.contains(*id)).count(), 1);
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
        let wrong = (correct + 1) % 4;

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
        let wrong_first = (correct_first + 1) % 4;
        answer(&mut game, "p1", 0, correct_first).unwrap();
        answer(&mut game, "p2", 0, correct_first).unwrap();
        answer(&mut game, "p3", 0, wrong_first).unwrap();
        game.trivia.answers[0].get_mut("p1").unwrap().at = 1_000;
        game.trivia.answers[0].get_mut("p2").unwrap().at = 500;
        game.trivia.answers[0].get_mut("p3").unwrap().at = 100;

        reveal(&mut game).unwrap();
        next_question(&mut game).unwrap();

        let correct_second = game.trivia.questions[1].answer;
        let wrong_second = (correct_second + 1) % 4;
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
