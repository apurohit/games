use std::collections::BTreeMap;

use super::*;

use crate::buddy;
use crate::model::ClaimStatus;
use crate::model::{BuddyAnswer, BuddyConfig, BuddyGrade, BuddyPair, BuddyPairPhase};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CallView {
    n: u8,
    letter: &'static str,
    at: u64,
}

pub(super) fn letter(n: u8) -> &'static str {
    match n {
        1..=15 => "B",
        16..=30 => "I",
        31..=45 => "N",
        46..=60 => "G",
        61..=75 => "O",
        _ => "?",
    }
}

impl From<&Call> for CallView {
    fn from(call: &Call) -> Self {
        CallView {
            n: call.n,
            letter: letter(call.n),
            at: call.at,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GameView {
    id: String,
    number: u32,
    status: Status,
    started: bool,
    started_at: u64,
    kind: GameKind,
    called: Vec<CallView>,
    called_count: usize,
    last_call: Option<CallView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GameAdminView {
    id: String,
    number: u32,
    status: Status,
    started: bool,
    started_at: u64,
    kind: GameKind,
    called: Vec<CallView>,
    called_count: usize,
    last_call: Option<CallView>,
    players: Vec<PlayerView>,
    trivia: Option<TriviaAdminView>,
    buddy: Option<BuddyAdminView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlayerView {
    id: String,
    name: Option<String>,
    tickets: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PastGameView {
    id: String,
    number: u32,
    status: Status,
    started_at: u64,
    ended_at: u64,
    kind: GameKind,
    called_count: usize,
    question_count: usize,
    players: Vec<PlayerView>,
    claims: Vec<ClaimView>,
    winners: WinnersView,
    trivia: Option<TriviaSummaryView>,
    buddy: Option<BuddyResultsView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TicketView {
    id: String,
    grid: [[Option<u8>; 5]; 5],
    daubs: Vec<(u8, u8)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClaimView {
    id: String,
    player_id: String,
    player_name: Option<String>,
    category: Category,
    at: u64,
    response_ms: Option<u64>,
    status: crate::model::ClaimStatus,
    reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WinnerView {
    claim_id: String,
    player_id: String,
    player_name: Option<String>,
    at: u64,
    response_ms: Option<u64>,
}

pub(super) type WinnersView = std::collections::BTreeMap<&'static str, WinnerView>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaAnswerView {
    player_id: String,
    player_name: Option<String>,
    at: u64,
    elapsed_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaScoreView {
    player_id: String,
    player_name: Option<String>,
    correct: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaQuestionSummaryView {
    number: usize,
    prompt: String,
    choices: Vec<String>,
    correct: u8,
    my_choice: Option<u8>,
    quickest: Option<TriviaAnswerView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaSummaryView {
    total_correct: usize,
    scores: Vec<TriviaScoreView>,
    questions: Vec<TriviaQuestionSummaryView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaQuestionView {
    number: usize,
    total: usize,
    category: String,
    difficulty: Option<TriviaDifficulty>,
    prompt: String,
    choices: Vec<String>,
    ends_at: Option<u64>,
    answer_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaResultView {
    correct: u8,
    counts: Vec<usize>,
    correct_answers: Vec<TriviaAnswerView>,
    my_correct: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaConfigView {
    categories: Vec<String>,
    difficulties: Vec<TriviaDifficulty>,
    question_count: u8,
    timed: bool,
    seconds: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaPlayerView {
    phase: TriviaPhase,
    question: Option<TriviaQuestionView>,
    my_choice: Option<u8>,
    result: Option<TriviaResultView>,
    summary: Option<TriviaSummaryView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaAdminView {
    config: TriviaConfigView,
    phase: TriviaPhase,
    question: Option<TriviaQuestionView>,
    result: Option<TriviaResultView>,
    summary: Option<TriviaSummaryView>,
    player_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyPersonView {
    id: String,
    name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyConfigView {
    question_count: u8,
    tags: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyAnswerView {
    choice: Option<u8>,
    text: Option<String>,
    at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyAnswerEntryView {
    player: BuddyPersonView,
    answer: Option<BuddyAnswerView>,
    grade: Option<BuddyGrade>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyTurnView {
    number: usize,
    total: usize,
    prompt: String,
    tag: Option<String>,
    choices: Vec<String>,
    /// Exactly two, in pair order.
    entries: Vec<BuddyAnswerEntryView>,
    /// Cumulative half points for the pair, aligned to `entries`.
    player_points_half: Vec<u32>,
    joint_points_half: u32,
    both_answered: bool,
    both_graded: bool,
    is_last_question: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyPairResultView {
    players: Vec<BuddyPersonView>,
    joint_points_half: u32,
    winner: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyIndividualResultView {
    player: BuddyPersonView,
    points_half: u32,
    winner: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyResultsView {
    pairs: Vec<BuddyPairResultView>,
    individuals: Vec<BuddyIndividualResultView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyCandidateView {
    id: String,
    name: Option<String>,
    selected_by_me: bool,
    picked_me: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddySelectionView {
    player: BuddyPersonView,
    target: Option<BuddyPersonView>,
    mutual: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyPairAdminView {
    players: Vec<BuddyPersonView>,
    phase: BuddyPairPhase,
    joint_points_half: u32,
    question_number: usize,
    question_total: usize,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum BuddyPlayerPhase {
    Lobby,
    Playing,
    Waiting,
    Done,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum BuddyAdminPhase {
    Lobby,
    Idle,
    Playing,
    Done,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyPlayerView {
    phase: BuddyPlayerPhase,
    config: BuddyConfigView,
    /// Lobby only.
    candidates: Vec<BuddyCandidateView>,
    selected: Option<BuddyPersonView>,
    /// Everyone who picked me, in the lobby.
    incoming: Vec<BuddyPersonView>,
    /// Mutual partner in the lobby, locked partner after the start.
    buddy: Option<BuddyPersonView>,
    /// Null when unpaired.
    pair_phase: Option<BuddyPairPhase>,
    /// The active pair when my pair is not on stage.
    waiting_for: Vec<BuddyPersonView>,
    /// My pair's active question.
    turn: Option<BuddyTurnView>,
    results: Option<BuddyResultsView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyAdminView {
    phase: BuddyAdminPhase,
    config: BuddyConfigView,
    /// Lobby only.
    selections: Vec<BuddySelectionView>,
    mutual_pairs: usize,
    pairs: Vec<BuddyPairAdminView>,
    turn: Option<BuddyTurnView>,
    can_pick_pair: bool,
    can_advance: bool,
    results: Option<BuddyResultsView>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BuddyTagCountView {
    pub(super) name: String,
    pub(super) total: usize,
}

#[derive(Serialize)]
pub(super) struct SettingsView {
    categories: Categories,
}

pub(super) const COLUMNS: [(&str, u8); 5] = [("B", 1), ("I", 16), ("N", 31), ("G", 46), ("O", 61)];

#[derive(Serialize)]
pub(super) struct CategoryMeta {
    pub(super) key: &'static str,
    pub(super) label: &'static str,
}

#[derive(Serialize)]
pub(super) struct ColumnMeta {
    pub(super) letter: &'static str,
    pub(super) lo: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MetaView {
    pub(super) categories: Vec<CategoryMeta>,
    pub(super) columns: Vec<ColumnMeta>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MeView {
    id: String,
    name: Option<String>,
    tickets: Vec<TicketView>,
    max_tickets: usize,
    claims: Vec<ClaimView>,
    /// Categories this player currently qualifies for and that have no winner yet.
    claimable: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlayerState {
    game: GameView,
    settings: SettingsView,
    winners: WinnersView,
    kind: GameKind,
    trivia: Option<TriviaPlayerView>,
    buddy: Option<BuddyPlayerView>,
    me: MeView,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GameSummary {
    id: String,
    number: u32,
    status: Status,
    started: bool,
    started_at: u64,
    kind: GameKind,
    players: usize,
    called_count: usize,
    question_count: usize,
    current_question: usize,
    buddy_pairs_done: usize,
    buddy_pairs_total: usize,
    has_password: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AdminState {
    games: Vec<GameSummary>,
    selected_id: String,
    game: Option<GameAdminView>,
    settings: SettingsView,
    winners: WinnersView,
    claims: Vec<ClaimView>,
    fastest_claims: BTreeMap<&'static str, String>,
    remaining: usize,
    trivia_categories: Vec<String>,
    trivia_difficulties: Vec<TriviaDifficulty>,
    trivia_category_counts: Vec<TriviaCategoryCountView>,
    buddy_tags: Vec<BuddyTagCountView>,
    buddy_generic_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaDifficultyCountView {
    difficulty: TriviaDifficulty,
    total: usize,
    remaining: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriviaCategoryCountView {
    name: String,
    difficulties: Vec<TriviaDifficultyCountView>,
}

pub(super) fn game_view(game: &Game) -> GameView {
    GameView {
        id: game.id.clone(),
        number: game.number,
        status: game.status,
        started: game.started,
        started_at: game.started_at,
        kind: game.kind,
        called: game.called.iter().map(CallView::from).collect(),
        called_count: game.called.len(),
        last_call: game.called.last().map(CallView::from),
    }
}

pub(super) fn trivia_config_view(config: &TriviaConfig) -> TriviaConfigView {
    TriviaConfigView {
        categories: config.categories.clone(),
        difficulties: config.difficulties.clone(),
        question_count: config.question_count,
        timed: config.timed,
        seconds: config.seconds,
    }
}

pub(super) fn trivia_question_view(game: &Game) -> Option<TriviaQuestionView> {
    let question = game.trivia.questions.get(game.trivia.current)?;
    let ends_at = if game.trivia.config.timed {
        Some(game.trivia.question_started_at + u64::from(game.trivia.config.seconds) * 1000)
    } else {
        None
    };
    Some(TriviaQuestionView {
        number: game.trivia.current + 1,
        total: game.trivia.questions.len(),
        category: question.category.clone(),
        difficulty: question.difficulty,
        prompt: question.prompt.clone(),
        choices: question.choices.clone(),
        ends_at,
        answer_count: game
            .trivia
            .answers
            .get(game.trivia.current)
            .map(|answers| answers.len())
            .unwrap_or(0),
    })
}

pub(super) fn trivia_answer_view(game: &Game, key: &str, at: u64) -> Option<TriviaAnswerView> {
    let player = game.players.get(key)?;
    Some(TriviaAnswerView {
        player_id: player.id.clone(),
        player_name: player.name.clone(),
        at,
        elapsed_ms: at.saturating_sub(game.trivia.question_started_at),
    })
}

pub(super) fn correct_answer_views(game: &Game, question: usize) -> Vec<TriviaAnswerView> {
    trivia::correct_answers(game, question)
        .into_iter()
        .filter_map(|(key, at)| trivia_answer_view(game, key, at))
        .collect()
}

pub(super) fn trivia_result_view(game: &Game, my_choice: Option<u8>) -> Option<TriviaResultView> {
    if !matches!(game.trivia.phase, TriviaPhase::Revealed | TriviaPhase::Done) {
        return None;
    }
    let question = game.trivia.questions.get(game.trivia.current)?;
    Some(TriviaResultView {
        correct: question.answer,
        counts: trivia::counts(game),
        correct_answers: correct_answer_views(game, game.trivia.current),
        my_correct: my_choice.map(|choice| choice == question.answer),
    })
}

pub(super) fn trivia_summary_data(game: &Game, player_key: Option<&str>) -> TriviaSummaryView {
    let asked = if game.trivia.phase == TriviaPhase::Done {
        game.trivia.questions.len()
    } else {
        (game.trivia.current + 1).min(game.trivia.questions.len())
    };
    TriviaSummaryView {
        total_correct: trivia::total_correct(game),
        scores: trivia::scores(game)
            .into_iter()
            .filter_map(|(key, correct)| {
                let player = game.players.get(key)?;
                Some(TriviaScoreView {
                    player_id: player.id.clone(),
                    player_name: player.name.clone(),
                    correct,
                })
            })
            .collect(),
        questions: game
            .trivia
            .questions
            .iter()
            .take(asked)
            .enumerate()
            .map(|(index, question)| TriviaQuestionSummaryView {
                number: index + 1,
                prompt: question.prompt.clone(),
                choices: question.choices.clone(),
                correct: question.answer,
                my_choice: player_key.and_then(|key| {
                    game.trivia
                        .answers
                        .get(index)
                        .and_then(|answers| answers.get(key))
                        .map(|answer| answer.choice)
                }),
                quickest: trivia::quickest_correct(game, index)
                    .and_then(|(key, at)| trivia_answer_view(game, key, at)),
            })
            .collect(),
    }
}

pub(super) fn trivia_summary_view(
    game: &Game,
    player_key: Option<&str>,
) -> Option<TriviaSummaryView> {
    if game.trivia.phase != TriviaPhase::Done {
        return None;
    }
    Some(trivia_summary_data(game, player_key))
}

pub(super) fn build_trivia_player_view(game: &Game, player_key: &str) -> Option<TriviaPlayerView> {
    if game.kind != GameKind::Trivia || game.trivia.phase == TriviaPhase::Idle {
        return None;
    }
    let my_choice = game
        .trivia
        .answers
        .get(game.trivia.current)
        .and_then(|answers| answers.get(player_key))
        .map(|answer| answer.choice);
    Some(TriviaPlayerView {
        phase: game.trivia.phase,
        question: trivia_question_view(game),
        my_choice,
        result: trivia_result_view(game, my_choice),
        summary: trivia_summary_view(game, Some(player_key)),
    })
}

pub(super) fn build_trivia_admin_view(game: &Game) -> Option<TriviaAdminView> {
    if game.kind != GameKind::Trivia {
        return None;
    }
    Some(TriviaAdminView {
        config: trivia_config_view(&game.trivia.config),
        phase: game.trivia.phase,
        question: if game.trivia.phase == TriviaPhase::Idle {
            None
        } else {
            trivia_question_view(game)
        },
        result: trivia_result_view(game, None),
        summary: trivia_summary_view(game, None),
        player_count: game.players.len(),
    })
}

pub(super) fn buddy_config_view(config: &BuddyConfig) -> BuddyConfigView {
    BuddyConfigView {
        question_count: config.question_count,
        tags: config.tags.clone(),
    }
}

fn buddy_person(game: &Game, key: &str) -> BuddyPersonView {
    match game.players.get(key) {
        Some(player) => BuddyPersonView {
            id: player.id.clone(),
            name: player.name.clone(),
        },
        None => BuddyPersonView {
            id: key.to_string(),
            name: None,
        },
    }
}

fn buddy_person_by_id(game: &Game, id: &str) -> BuddyPersonView {
    match game.players.values().find(|player| player.id == id) {
        Some(player) => BuddyPersonView {
            id: player.id.clone(),
            name: player.name.clone(),
        },
        None => BuddyPersonView {
            id: id.to_string(),
            name: None,
        },
    }
}

fn buddy_answer_view(answer: &BuddyAnswer) -> BuddyAnswerView {
    BuddyAnswerView {
        choice: answer.choice,
        text: answer.text.clone(),
        at: answer.at,
    }
}

/// The active question for a pair. `viewer` is the player asking: their own
/// answer is always visible, the partner's only once both players' answers are
/// graded, and grades only once both are graded too. `None` builds the unmasked
/// admin view.
pub(super) fn buddy_turn_view(
    game: &Game,
    pair: &BuddyPair,
    viewer: Option<&str>,
) -> Option<BuddyTurnView> {
    if pair.phase != BuddyPairPhase::Answering {
        return None;
    }
    let question = pair.questions.get(pair.current)?;
    let answers = pair.answers.get(pair.current);
    let grades = pair.grades.get(pair.current);
    let both_answered = pair
        .players
        .iter()
        .all(|key| answers.is_some_and(|map| map.contains_key(key)));
    let both_graded = pair
        .players
        .iter()
        .all(|key| grades.is_some_and(|map| map.contains_key(key)));
    let points = buddy::pair_points(pair);
    let entries = pair
        .players
        .iter()
        .map(|key| {
            let answer_visible = viewer.is_none_or(|me| key == me || both_graded);
            let grade_visible = viewer.is_none() || both_graded;
            BuddyAnswerEntryView {
                player: buddy_person(game, key),
                answer: if answer_visible {
                    answers.and_then(|map| map.get(key)).map(buddy_answer_view)
                } else {
                    None
                },
                grade: if grade_visible {
                    grades.and_then(|map| map.get(key)).copied()
                } else {
                    None
                },
            }
        })
        .collect();
    Some(BuddyTurnView {
        number: pair.current + 1,
        total: pair.questions.len(),
        prompt: question.prompt.clone(),
        tag: question.tag.clone(),
        choices: question.choices.clone(),
        entries,
        player_points_half: points.clone(),
        joint_points_half: points.iter().sum(),
        both_answered,
        both_graded,
        is_last_question: pair.current + 1 >= pair.questions.len(),
    })
}

/// Ranked pair and individual results. A winner needs a finished game and a
/// non-zero top score; every entry tied at the top is a co-winner.
pub(super) fn buddy_results_view(game: &Game) -> BuddyResultsView {
    let finished = game.status == Status::Finished;
    let max_joint = game
        .buddy
        .pairs
        .iter()
        .map(buddy::joint_points)
        .max()
        .unwrap_or(0);
    let mut pairs: Vec<BuddyPairResultView> = game
        .buddy
        .pairs
        .iter()
        .map(|pair| {
            let joint = buddy::joint_points(pair);
            BuddyPairResultView {
                players: pair
                    .players
                    .iter()
                    .map(|key| buddy_person(game, key))
                    .collect(),
                joint_points_half: joint,
                winner: finished && max_joint > 0 && joint == max_joint,
            }
        })
        .collect();
    pairs.sort_by(|a, b| {
        let key = |pair: &BuddyPairResultView| {
            pair.players
                .iter()
                .map(|player| player.id.clone())
                .collect::<Vec<_>>()
                .join("|")
        };
        b.joint_points_half
            .cmp(&a.joint_points_half)
            .then_with(|| key(a).cmp(&key(b)))
    });

    let mut individuals: Vec<BuddyIndividualResultView> = game
        .buddy
        .pairs
        .iter()
        .flat_map(|pair| {
            pair.players
                .iter()
                .zip(buddy::pair_points(pair))
                .map(|(key, points_half)| BuddyIndividualResultView {
                    player: buddy_person(game, key),
                    points_half,
                    winner: false,
                })
        })
        .collect();
    let max_individual = individuals
        .iter()
        .map(|entry| entry.points_half)
        .max()
        .unwrap_or(0);
    for entry in &mut individuals {
        entry.winner = finished && max_individual > 0 && entry.points_half == max_individual;
    }
    individuals.sort_by(|a, b| {
        b.points_half
            .cmp(&a.points_half)
            .then_with(|| a.player.id.cmp(&b.player.id))
    });

    BuddyResultsView { pairs, individuals }
}

pub(super) fn build_buddy_player_view(game: &Game, player_key: &str) -> Option<BuddyPlayerView> {
    if game.kind != GameKind::BuddyQuiz {
        return None;
    }
    let started = game.started;
    let finished = game.status == Status::Finished;
    let pair_index = game
        .buddy
        .pairs
        .iter()
        .position(|pair| pair.players.iter().any(|key| key == player_key));
    let pair = pair_index.and_then(|index| game.buddy.pairs.get(index));
    let playing = pair_index.is_some() && game.buddy.current_pair == pair_index;

    let phase = if !started {
        BuddyPlayerPhase::Lobby
    } else if finished {
        BuddyPlayerPhase::Done
    } else if playing {
        BuddyPlayerPhase::Playing
    } else {
        BuddyPlayerPhase::Waiting
    };

    let me_id = game.players.get(player_key).map(|player| player.id.clone());
    let mut candidates = Vec::new();
    let mut selected = None;
    let mut incoming = Vec::new();
    let mut buddy = None;
    let mut pair_phase = None;
    let mut waiting_for = Vec::new();
    let mut turn = None;

    if !started {
        candidates = game
            .players
            .iter()
            .filter(|(key, _)| key.as_str() != player_key)
            .map(|(key, player)| BuddyCandidateView {
                id: player.id.clone(),
                name: player.name.clone(),
                selected_by_me: game.buddy.selections.get(player_key) == Some(&player.id),
                picked_me: me_id
                    .as_ref()
                    .is_some_and(|me| game.buddy.selections.get(key) == Some(me)),
            })
            .collect();
        candidates.sort_by(|a, b| a.id.cmp(&b.id));
        selected = game
            .buddy
            .selections
            .get(player_key)
            .map(|id| buddy_person_by_id(game, id));
        if let Some(me) = &me_id {
            incoming = game
                .players
                .iter()
                .filter(|(key, _)| {
                    key.as_str() != player_key && game.buddy.selections.get(*key) == Some(me)
                })
                .map(|(key, _)| buddy_person(game, key))
                .collect();
        }
        buddy = buddy::mutual_partner(game, player_key).map(|key| buddy_person(game, key));
    } else {
        if let Some(pair) = pair {
            pair_phase = Some(pair.phase);
            buddy = pair
                .players
                .iter()
                .find(|key| key.as_str() != player_key)
                .map(|key| buddy_person(game, key));
        }
        if !playing {
            if let Some(active) = buddy::current_pair(game) {
                waiting_for = active
                    .players
                    .iter()
                    .map(|key| buddy_person(game, key))
                    .collect();
            }
        }
        if playing {
            turn = pair.and_then(|pair| buddy_turn_view(game, pair, Some(player_key)));
        }
    }

    Some(BuddyPlayerView {
        phase,
        config: buddy_config_view(&game.buddy.config),
        candidates,
        selected,
        incoming,
        buddy,
        pair_phase,
        waiting_for,
        turn,
        results: finished.then(|| buddy_results_view(game)),
    })
}

pub(super) fn build_buddy_admin_view(game: &Game) -> Option<BuddyAdminView> {
    if game.kind != GameKind::BuddyQuiz {
        return None;
    }
    let started = game.started;
    let finished = game.status == Status::Finished;
    let active = buddy::current_pair(game);
    let phase = if !started {
        BuddyAdminPhase::Lobby
    } else if finished {
        BuddyAdminPhase::Done
    } else if active.is_some() {
        BuddyAdminPhase::Playing
    } else {
        BuddyAdminPhase::Idle
    };
    let turn = active.and_then(|pair| buddy_turn_view(game, pair, None));
    let pairs = game
        .buddy
        .pairs
        .iter()
        .map(|pair| BuddyPairAdminView {
            players: pair
                .players
                .iter()
                .map(|key| buddy_person(game, key))
                .collect(),
            phase: pair.phase,
            joint_points_half: buddy::joint_points(pair),
            question_number: if pair.phase == BuddyPairPhase::Pending {
                0
            } else {
                pair.current + 1
            },
            question_total: if pair.questions.is_empty() {
                usize::from(game.buddy.config.question_count)
            } else {
                pair.questions.len()
            },
        })
        .collect();
    let selections = if started {
        Vec::new()
    } else {
        game.buddy
            .selections
            .iter()
            .map(|(key, target)| BuddySelectionView {
                player: buddy_person(game, key),
                target: Some(buddy_person_by_id(game, target)),
                mutual: buddy::mutual_partner(game, key).is_some(),
            })
            .collect()
    };
    let mutual_pairs = if started {
        game.buddy.pairs.len()
    } else {
        buddy::mutual_pairs(game).len()
    };
    let can_pick_pair = phase == BuddyAdminPhase::Idle
        && game
            .buddy
            .pairs
            .iter()
            .any(|pair| pair.phase == BuddyPairPhase::Pending);
    let can_advance = turn.as_ref().is_some_and(|turn| turn.both_graded);
    Some(BuddyAdminView {
        phase,
        config: buddy_config_view(&game.buddy.config),
        selections,
        mutual_pairs,
        pairs,
        turn,
        can_pick_pair,
        can_advance,
        results: finished.then(|| buddy_results_view(game)),
    })
}

pub(super) fn player_name(game: &Game, player_id: &str) -> Option<String> {
    game.players
        .values()
        .find(|player| player.id == player_id)
        .and_then(|player| player.name.clone())
}

pub(super) fn winner_for(game: &Game, category: Category) -> Option<WinnerView> {
    let claim_id = game.winners.get(category)?;
    game.claims
        .iter()
        .find(|claim| &claim.id == claim_id)
        .map(|claim| WinnerView {
            claim_id: claim.id.clone(),
            player_id: claim.player_id.clone(),
            player_name: player_name(game, &claim.player_id),
            at: claim.at,
            response_ms: claim.response_ms,
        })
}

pub(super) fn winners_view(game: &Game) -> WinnersView {
    CATEGORY_ORDER
        .iter()
        .filter(|category| game.categories.get(**category))
        .filter_map(|&category| winner_for(game, category).map(|winner| (category.key(), winner)))
        .collect()
}

pub(super) fn ticket_view(ticket: &Ticket) -> TicketView {
    TicketView {
        id: ticket.id.clone(),
        grid: ticket.grid,
        daubs: ticket.daubs.clone(),
    }
}

pub(super) fn claim_view(game: &Game, claim: &Claim) -> ClaimView {
    ClaimView {
        id: claim.id.clone(),
        player_id: claim.player_id.clone(),
        player_name: player_name(game, &claim.player_id),
        category: claim.category,
        at: claim.at,
        response_ms: claim.response_ms,
        status: claim.status,
        reason: claim.reason.map(|reason| reason.message().to_string()),
    }
}

/// Admin display order: claims that still need an action first, newest first,
/// then resolved claims newest first. Ties fall back to the claim id.
fn ordered_claims(claims: &[Claim]) -> Vec<&Claim> {
    let mut ordered: Vec<&Claim> = claims.iter().collect();
    ordered.sort_by(|a, b| {
        let a_pending = a.status == ClaimStatus::Pending;
        let b_pending = b.status == ClaimStatus::Pending;
        b_pending
            .cmp(&a_pending)
            .then_with(|| b.at.cmp(&a.at))
            .then_with(|| a.id.cmp(&b.id))
    });
    ordered
}

/// Pending claim with the smallest response time per category. Ties go to the
/// earlier claim, then to the claim id.
fn fastest_claims(claims: &[Claim]) -> BTreeMap<&'static str, String> {
    let mut best: BTreeMap<&'static str, &Claim> = BTreeMap::new();
    for claim in claims {
        if claim.status != ClaimStatus::Pending {
            continue;
        }
        let Some(response_ms) = claim.response_ms else {
            continue;
        };
        let replace = match best.get(claim.category.key()) {
            None => true,
            Some(current) => {
                let current_ms = current.response_ms.unwrap_or(u64::MAX);
                response_ms < current_ms
                    || (response_ms == current_ms
                        && (claim.at < current.at
                            || (claim.at == current.at && claim.id < current.id)))
            }
        };
        if replace {
            best.insert(claim.category.key(), claim);
        }
    }
    best.into_iter()
        .map(|(key, claim)| (key, claim.id.clone()))
        .collect()
}

pub(super) fn build_player_state(
    game: &Game,
    player: &Player,
    player_key: &str,
    max_tickets: usize,
) -> PlayerState {
    PlayerState {
        game: game_view(game),
        settings: SettingsView {
            categories: game.categories.clone(),
        },
        winners: winners_view(game),
        kind: game.kind,
        trivia: build_trivia_player_view(game, player_key),
        buddy: build_buddy_player_view(game, player_key),
        me: MeView {
            id: player.id.clone(),
            name: player.name.clone(),
            tickets: player.tickets.iter().map(ticket_view).collect(),
            max_tickets: if game.kind == GameKind::Bingo {
                max_tickets
            } else {
                0
            },
            claimable: game
                .categories
                .enabled()
                .into_iter()
                .filter(|category| game.winners.get(*category).is_none())
                .filter(|category| crate::game::qualifies_player(player, *category))
                .map(|category| category.key().to_string())
                .collect(),
            claims: game
                .claims
                .iter()
                .filter(|claim| claim.player_id == player.id)
                .map(|claim| claim_view(game, claim))
                .collect(),
        },
    }
}

pub(super) fn player_views(game: &Game) -> Vec<PlayerView> {
    let mut players: Vec<PlayerView> = game
        .players
        .values()
        .map(|player| PlayerView {
            id: player.id.clone(),
            name: player.name.clone(),
            tickets: player.tickets.len(),
        })
        .collect();
    players.sort_by(|a, b| a.id.cmp(&b.id));
    players
}

pub(super) fn past_game_view(archive: &GameArchive) -> PastGameView {
    PastGameView {
        id: archive.game.id.clone(),
        number: archive.game.number,
        status: archive.game.status,
        started_at: archive.game.started_at,
        ended_at: archive.archived_at,
        kind: archive.game.kind,
        called_count: archive.game.called.len(),
        question_count: if archive.game.kind == GameKind::BuddyQuiz {
            usize::from(archive.game.buddy.config.question_count)
        } else {
            archive.game.trivia.questions.len()
        },
        players: player_views(&archive.game),
        claims: archive
            .game
            .claims
            .iter()
            .map(|claim| claim_view(&archive.game, claim))
            .collect(),
        winners: winners_view(&archive.game),
        trivia: (archive.game.kind == GameKind::Trivia)
            .then(|| trivia_summary_data(&archive.game, None)),
        buddy: (archive.game.kind == GameKind::BuddyQuiz)
            .then(|| buddy_results_view(&archive.game)),
    }
}

pub(super) fn game_summaries(state: &GameState) -> Vec<GameSummary> {
    let mut games: Vec<GameSummary> = state
        .games
        .iter()
        .map(|game| GameSummary {
            id: game.id.clone(),
            number: game.number,
            status: game.status,
            started: game.started,
            started_at: game.started_at,
            kind: game.kind,
            players: game.players.len(),
            called_count: game.called.len(),
            question_count: game.trivia.questions.len(),
            current_question: if game.kind == GameKind::Trivia && game.started {
                game.trivia.current + 1
            } else {
                0
            },
            buddy_pairs_done: if game.kind == GameKind::BuddyQuiz {
                game.buddy
                    .pairs
                    .iter()
                    .filter(|pair| pair.phase == BuddyPairPhase::Done)
                    .count()
            } else {
                0
            },
            buddy_pairs_total: if game.kind == GameKind::BuddyQuiz {
                game.buddy.pairs.len()
            } else {
                0
            },
            has_password: !game.password_hash.is_empty(),
        })
        .collect();
    games.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then(b.number.cmp(&a.number))
    });
    games
}

pub(super) fn build_admin_state(
    state: &GameState,
    selected: Option<&str>,
    trivia_categories: &[String],
    trivia_category_counts: &[trivia::CategoryCounts],
    buddy_tags: &[BuddyTagCountView],
    buddy_generic_count: usize,
) -> AdminState {
    let trivia_category_counts: Vec<TriviaCategoryCountView> = trivia_category_counts
        .iter()
        .map(|counts| TriviaCategoryCountView {
            name: counts.category.clone(),
            difficulties: counts
                .difficulties
                .iter()
                .map(|count| TriviaDifficultyCountView {
                    difficulty: count.difficulty,
                    total: count.total,
                    remaining: count.remaining,
                })
                .collect(),
        })
        .collect();
    let games = game_summaries(state);
    let selected_id = selected
        .filter(|id| state.games.iter().any(|game| game.id == *id))
        .map(str::to_string)
        .or_else(|| games.first().map(|game| game.id.clone()))
        .unwrap_or_default();
    let game = state.games.iter().find(|game| game.id == selected_id);

    match game {
        Some(game) => AdminState {
            games,
            selected_id,
            game: Some(GameAdminView {
                id: game.id.clone(),
                number: game.number,
                status: game.status,
                started: game.started,
                started_at: game.started_at,
                kind: game.kind,
                called: game.called.iter().map(CallView::from).collect(),
                called_count: game.called.len(),
                last_call: game.called.last().map(CallView::from),
                players: player_views(game),
                trivia: build_trivia_admin_view(game),
                buddy: build_buddy_admin_view(game),
            }),
            settings: SettingsView {
                categories: game.categories.clone(),
            },
            winners: winners_view(game),
            claims: ordered_claims(&game.claims)
                .into_iter()
                .map(|claim| claim_view(game, claim))
                .collect(),
            fastest_claims: fastest_claims(&game.claims),
            remaining: 75usize.saturating_sub(game.called.len()),
            trivia_categories: trivia_categories.to_vec(),
            trivia_difficulties: TRIVIA_DIFFICULTIES.to_vec(),
            trivia_category_counts,
            buddy_tags: buddy_tags.to_vec(),
            buddy_generic_count,
        },
        None => AdminState {
            games,
            selected_id,
            game: None,
            settings: SettingsView {
                categories: Categories::default(),
            },
            winners: WinnersView::new(),
            claims: Vec::new(),
            fastest_claims: BTreeMap::new(),
            remaining: 0,
            trivia_categories: trivia_categories.to_vec(),
            trivia_difficulties: TRIVIA_DIFFICULTIES.to_vec(),
            trivia_category_counts,
            buddy_tags: buddy_tags.to_vec(),
            buddy_generic_count,
        },
    }
}

pub(super) fn trivia_position(game: &Game) -> String {
    format!(
        "Q{}/{}",
        game.trivia.current + 1,
        game.trivia.questions.len()
    )
}

pub(super) fn trivia_timing(game: &Game) -> String {
    if game.trivia.config.timed {
        format!("timed {}s", game.trivia.config.seconds)
    } else {
        "untimed".to_string()
    }
}

pub(super) fn choice_letter(choice: u8) -> char {
    (b'A' + choice) as char
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(id: &str, category: Category, at: u64, status: ClaimStatus) -> Claim {
        Claim {
            id: id.to_string(),
            player_id: "P-1".to_string(),
            category,
            at,
            response_ms: Some(1_000),
            status,
            reason: None,
        }
    }

    #[test]
    fn admin_claims_are_pending_first_then_newest() {
        let claims = vec![
            claim("C-old-pending", Category::Row1, 100, ClaimStatus::Pending),
            claim("C-winner", Category::Row2, 300, ClaimStatus::Winner),
            claim("C-new-pending", Category::Row1, 200, ClaimStatus::Pending),
            claim("C-rejected", Category::Row3, 150, ClaimStatus::Rejected),
        ];
        let ids: Vec<&str> = ordered_claims(&claims)
            .into_iter()
            .map(|claim| claim.id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["C-new-pending", "C-old-pending", "C-winner", "C-rejected"]
        );
    }

    #[test]
    fn equal_claim_times_break_by_id() {
        let claims = vec![
            claim("C-b", Category::Row1, 100, ClaimStatus::Pending),
            claim("C-a", Category::Row1, 100, ClaimStatus::Pending),
        ];
        let ids: Vec<&str> = ordered_claims(&claims)
            .into_iter()
            .map(|claim| claim.id.as_str())
            .collect();
        assert_eq!(ids, ["C-a", "C-b"]);
    }

    fn timed_claim(
        id: &str,
        category: Category,
        at: u64,
        response_ms: u64,
        status: ClaimStatus,
    ) -> Claim {
        Claim {
            id: id.to_string(),
            player_id: "P-1".to_string(),
            category,
            at,
            response_ms: Some(response_ms),
            status,
            reason: None,
        }
    }

    #[test]
    fn fastest_claim_per_category_uses_response_then_arrival() {
        let claims = vec![
            timed_claim("C-slow", Category::Row1, 100, 5_000, ClaimStatus::Pending),
            timed_claim("C-fast", Category::Row1, 200, 1_000, ClaimStatus::Pending),
            timed_claim(
                "C-tie-later",
                Category::Row1,
                300,
                1_000,
                ClaimStatus::Pending,
            ),
            timed_claim("C-other", Category::Row2, 50, 500, ClaimStatus::Pending),
            timed_claim("C-won", Category::Row2, 25, 1, ClaimStatus::Winner),
        ];
        let fastest = fastest_claims(&claims);
        assert_eq!(fastest.get("row1").map(String::as_str), Some("C-fast"));
        assert_eq!(fastest.get("row2").map(String::as_str), Some("C-other"));
    }

    fn buddy_grade_sequence(half: u32) -> Vec<BuddyGrade> {
        let mut remaining = half;
        let mut grades = Vec::new();
        while remaining >= 2 {
            grades.push(BuddyGrade::Correct);
            remaining -= 2;
        }
        if remaining == 1 {
            grades.push(BuddyGrade::Partial);
        }
        grades
    }

    fn buddy_pair_game(scores: &[(u32, u32)], finished: bool) -> Game {
        let mut game = Game::new(1, GameKind::BuddyQuiz, Categories::default());
        game.started = true;
        game.status = if finished {
            Status::Finished
        } else {
            Status::Active
        };
        for (index, (left, right)) in scores.iter().copied().enumerate() {
            let left_key = format!("a{index}");
            let right_key = format!("b{index}");
            for (offset, key) in [&left_key, &right_key].into_iter().enumerate() {
                game.players.insert(
                    key.clone(),
                    Player {
                        id: (10_001 + index * 2 + offset).to_string(),
                        name: None,
                        ip: "127.0.0.1".to_string(),
                        created_at: 0,
                        tickets: Vec::new(),
                    },
                );
            }
            let left_grades = buddy_grade_sequence(left);
            let right_grades = buddy_grade_sequence(right);
            let question_count = left_grades.len().max(right_grades.len());
            let mut grades = Vec::with_capacity(question_count);
            for question in 0..question_count {
                let mut slot = BTreeMap::new();
                slot.insert(
                    left_key.clone(),
                    left_grades
                        .get(question)
                        .copied()
                        .unwrap_or(BuddyGrade::Wrong),
                );
                slot.insert(
                    right_key.clone(),
                    right_grades
                        .get(question)
                        .copied()
                        .unwrap_or(BuddyGrade::Wrong),
                );
                grades.push(slot);
            }
            game.buddy.pairs.push(BuddyPair {
                players: vec![left_key, right_key],
                grades,
                phase: BuddyPairPhase::Done,
                ..BuddyPair::default()
            });
        }
        game
    }

    #[test]
    fn buddy_results_rank_pairs_and_flag_co_winners() {
        let game = buddy_pair_game(&[(3, 1), (2, 2), (0, 0)], true);
        let results = buddy_results_view(&game);
        let joints: Vec<u32> = results
            .pairs
            .iter()
            .map(|pair| pair.joint_points_half)
            .collect();
        assert_eq!(joints, vec![4, 4, 0]);
        assert!(results.pairs[0].winner);
        assert!(results.pairs[1].winner, "tied top pair is a co-winner");
        assert!(!results.pairs[2].winner, "a zero score never wins");

        let points: Vec<u32> = results
            .individuals
            .iter()
            .map(|entry| entry.points_half)
            .collect();
        assert_eq!(points, vec![3, 2, 2, 1, 0, 0]);
        let ids: Vec<&str> = results
            .individuals
            .iter()
            .map(|entry| entry.player.id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec!["10001", "10003", "10004", "10002", "10005", "10006"],
            "ties break by player id"
        );
        assert!(results.individuals[0].winner);
        assert_eq!(
            results
                .individuals
                .iter()
                .filter(|entry| entry.winner)
                .count(),
            1
        );
    }

    fn buddy_choice(turn: &BuddyTurnView, player_id: &str) -> Option<u8> {
        turn.entries
            .iter()
            .find(|entry| entry.player.id == player_id)
            .expect("entry")
            .answer
            .as_ref()
            .and_then(|answer| answer.choice)
    }

    fn buddy_grade(turn: &BuddyTurnView, player_id: &str) -> Option<BuddyGrade> {
        turn.entries
            .iter()
            .find(|entry| entry.player.id == player_id)
            .expect("entry")
            .grade
    }

    #[test]
    fn buddy_turn_view_hides_partner_answer_until_both_graded() {
        let mut game = Game::new(1, GameKind::BuddyQuiz, Categories::default());
        game.started = true;
        game.status = Status::Active;
        for (key, id) in [("a", "10001"), ("b", "10002")] {
            game.players.insert(
                key.to_string(),
                Player {
                    id: id.to_string(),
                    name: None,
                    ip: "127.0.0.1".to_string(),
                    created_at: 0,
                    tickets: Vec::new(),
                },
            );
        }
        let mut answers = BTreeMap::new();
        answers.insert(
            "a".to_string(),
            BuddyAnswer {
                choice: Some(0),
                text: None,
                at: 1,
            },
        );
        answers.insert(
            "b".to_string(),
            BuddyAnswer {
                choice: Some(1),
                text: None,
                at: 2,
            },
        );
        game.buddy.pairs.push(BuddyPair {
            players: vec!["a".into(), "b".into()],
            questions: vec![crate::model::BuddyQuestion {
                id: "q1".into(),
                prompt: "Q?".into(),
                tag: None,
                choices: vec!["x".into(), "y".into()],
            }],
            current: 0,
            phase: BuddyPairPhase::Answering,
            answers: vec![answers],
            grades: vec![BTreeMap::new()],
            ..BuddyPair::default()
        });
        game.buddy.current_pair = Some(0);

        fn view(game: &Game, viewer: Option<&str>) -> BuddyTurnView {
            buddy_turn_view(game, &game.buddy.pairs[0], viewer).expect("answering turn")
        }

        let turn = view(&game, Some("a"));
        assert!(turn.both_answered);
        assert!(!turn.both_graded);
        assert_eq!(buddy_choice(&turn, "10001"), Some(0));
        assert_eq!(buddy_choice(&turn, "10002"), None);
        assert_eq!(buddy_grade(&turn, "10002"), None);

        let admin = view(&game, None);
        assert_eq!(buddy_choice(&admin, "10002"), Some(1));

        game.buddy.pairs[0].grades[0].insert("a".to_string(), BuddyGrade::Correct);
        let turn = view(&game, Some("a"));
        assert!(!turn.both_graded);
        assert_eq!(buddy_choice(&turn, "10002"), None);
        assert_eq!(buddy_grade(&turn, "10002"), None);

        game.buddy.pairs[0].grades[0].insert("b".to_string(), BuddyGrade::Partial);
        let turn = view(&game, Some("a"));
        assert!(turn.both_graded);
        assert_eq!(buddy_choice(&turn, "10001"), Some(0));
        assert_eq!(buddy_choice(&turn, "10002"), Some(1));
        assert_eq!(buddy_grade(&turn, "10002"), Some(BuddyGrade::Partial));
    }

    #[test]
    fn buddy_results_only_declare_winners_after_the_finish() {
        let active = buddy_pair_game(&[(2, 2)], false);
        let active_results = buddy_results_view(&active);
        assert!(!active_results.pairs[0].winner);
        assert!(active_results.individuals.iter().all(|entry| !entry.winner));

        let zero = buddy_pair_game(&[(0, 0)], true);
        let zero_results = buddy_results_view(&zero);
        assert!(!zero_results.pairs[0].winner);
        assert!(zero_results.individuals.iter().all(|entry| !entry.winner));
    }
}
