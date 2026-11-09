use std::collections::BTreeMap;

use super::*;

use crate::model::ClaimStatus;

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
        question_count: archive.game.trivia.questions.len(),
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
            timed_claim("C-tie-later", Category::Row1, 300, 1_000, ClaimStatus::Pending),
            timed_claim("C-other", Category::Row2, 50, 500, ClaimStatus::Pending),
            timed_claim("C-won", Category::Row2, 25, 1, ClaimStatus::Winner),
        ];
        let fastest = fastest_claims(&claims);
        assert_eq!(fastest.get("row1").map(String::as_str), Some("C-fast"));
        assert_eq!(fastest.get("row2").map(String::as_str), Some("C-other"));
    }
}
