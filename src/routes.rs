use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, DefaultBodyLimit, Extension, Path, Query, State as AxumState};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Json, Redirect, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::assets;
use crate::auth::{self, ApiError, SessionId};
use crate::game;
use crate::model::{
    now_ms, Call, Categories, Category, Claim, Game, GameArchive, GameKind, Player,
    State as GameState, Status, Ticket, TriviaConfig, TriviaDifficulty, TriviaPhase,
    CATEGORY_ORDER, TRIVIA_DIFFICULTIES,
};
use crate::store;
use crate::trivia;
use crate::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CallView {
    n: u8,
    letter: &'static str,
    at: u64,
}

fn letter(n: u8) -> &'static str {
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
struct GameView {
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
struct GameAdminView {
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
struct PlayerView {
    id: String,
    name: Option<String>,
    tickets: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PastGameView {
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
struct TicketView {
    id: String,
    grid: [[Option<u8>; 5]; 5],
    daubs: Vec<(u8, u8)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaimView {
    id: String,
    player_id: String,
    player_name: Option<String>,
    category: Category,
    at: u64,
    status: crate::model::ClaimStatus,
    reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WinnerView {
    claim_id: String,
    player_id: String,
    player_name: Option<String>,
    at: u64,
}

type WinnersView = std::collections::BTreeMap<&'static str, WinnerView>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaAnswerView {
    player_id: String,
    player_name: Option<String>,
    at: u64,
    elapsed_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaScoreView {
    player_id: String,
    player_name: Option<String>,
    correct: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaQuestionSummaryView {
    number: usize,
    prompt: String,
    choices: [String; 4],
    correct: u8,
    my_choice: Option<u8>,
    quickest: Option<TriviaAnswerView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaSummaryView {
    total_correct: usize,
    scores: Vec<TriviaScoreView>,
    questions: Vec<TriviaQuestionSummaryView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaQuestionView {
    number: usize,
    total: usize,
    category: String,
    difficulty: Option<TriviaDifficulty>,
    prompt: String,
    choices: [String; 4],
    ends_at: Option<u64>,
    answer_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaResultView {
    correct: u8,
    counts: [usize; 4],
    correct_answers: Vec<TriviaAnswerView>,
    my_correct: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaConfigView {
    categories: Vec<String>,
    difficulties: Vec<TriviaDifficulty>,
    question_count: u8,
    timed: bool,
    seconds: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaPlayerView {
    phase: TriviaPhase,
    question: Option<TriviaQuestionView>,
    my_choice: Option<u8>,
    result: Option<TriviaResultView>,
    summary: Option<TriviaSummaryView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TriviaAdminView {
    config: TriviaConfigView,
    phase: TriviaPhase,
    question: Option<TriviaQuestionView>,
    result: Option<TriviaResultView>,
    summary: Option<TriviaSummaryView>,
    player_count: usize,
}

#[derive(Serialize)]
struct SettingsView {
    categories: Categories,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MeView {
    id: String,
    name: Option<String>,
    tickets: Vec<TicketView>,
    max_tickets: usize,
    claims: Vec<ClaimView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayerState {
    game: GameView,
    settings: SettingsView,
    winners: WinnersView,
    kind: GameKind,
    trivia: Option<TriviaPlayerView>,
    me: MeView,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GameSummary {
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
struct AdminState {
    games: Vec<GameSummary>,
    selected_id: String,
    game: Option<GameAdminView>,
    settings: SettingsView,
    winners: WinnersView,
    claims: Vec<ClaimView>,
    remaining: usize,
    trivia_categories: Vec<String>,
    trivia_difficulties: Vec<TriviaDifficulty>,
}

fn game_view(game: &Game) -> GameView {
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

fn trivia_config_view(config: &TriviaConfig) -> TriviaConfigView {
    TriviaConfigView {
        categories: config.categories.clone(),
        difficulties: config.difficulties.clone(),
        question_count: config.question_count,
        timed: config.timed,
        seconds: config.seconds,
    }
}

fn trivia_question_view(game: &Game) -> Option<TriviaQuestionView> {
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

fn trivia_answer_view(game: &Game, key: &str, at: u64) -> Option<TriviaAnswerView> {
    let player = game.players.get(key)?;
    Some(TriviaAnswerView {
        player_id: player.id.clone(),
        player_name: player.name.clone(),
        at,
        elapsed_ms: at.saturating_sub(game.trivia.question_started_at),
    })
}

fn correct_answer_views(game: &Game, question: usize) -> Vec<TriviaAnswerView> {
    trivia::correct_answers(game, question)
        .into_iter()
        .filter_map(|(key, at)| trivia_answer_view(game, key, at))
        .collect()
}

fn trivia_result_view(game: &Game, my_choice: Option<u8>) -> Option<TriviaResultView> {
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

fn trivia_summary_data(game: &Game, player_key: Option<&str>) -> TriviaSummaryView {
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

fn trivia_summary_view(game: &Game, player_key: Option<&str>) -> Option<TriviaSummaryView> {
    if game.trivia.phase != TriviaPhase::Done {
        return None;
    }
    Some(trivia_summary_data(game, player_key))
}

fn build_trivia_player_view(game: &Game, player_key: &str) -> Option<TriviaPlayerView> {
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

fn build_trivia_admin_view(game: &Game) -> Option<TriviaAdminView> {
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

fn player_name(game: &Game, player_id: &str) -> Option<String> {
    game.players
        .values()
        .find(|player| player.id == player_id)
        .and_then(|player| player.name.clone())
}

fn winner_for(game: &Game, category: Category) -> Option<WinnerView> {
    let claim_id = game.winners.get(category)?;
    game.claims
        .iter()
        .find(|claim| &claim.id == claim_id)
        .map(|claim| WinnerView {
            claim_id: claim.id.clone(),
            player_id: claim.player_id.clone(),
            player_name: player_name(game, &claim.player_id),
            at: claim.at,
        })
}

fn winners_view(game: &Game) -> WinnersView {
    CATEGORY_ORDER
        .iter()
        .filter(|category| game.categories.get(**category))
        .filter_map(|&category| winner_for(game, category).map(|winner| (category.key(), winner)))
        .collect()
}

fn ticket_view(ticket: &Ticket) -> TicketView {
    TicketView {
        id: ticket.id.clone(),
        grid: ticket.grid,
        daubs: ticket.daubs.clone(),
    }
}

fn claim_view(game: &Game, claim: &Claim) -> ClaimView {
    ClaimView {
        id: claim.id.clone(),
        player_id: claim.player_id.clone(),
        player_name: player_name(game, &claim.player_id),
        category: claim.category,
        at: claim.at,
        status: claim.status,
        reason: claim.reason.clone(),
    }
}

fn build_player_state(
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
            claims: game
                .claims
                .iter()
                .filter(|claim| claim.player_id == player.id)
                .map(|claim| claim_view(game, claim))
                .collect(),
        },
    }
}

fn player_views(game: &Game) -> Vec<PlayerView> {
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

fn past_game_view(archive: &GameArchive) -> PastGameView {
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

fn game_summaries(state: &GameState) -> Vec<GameSummary> {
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

fn build_admin_state(
    state: &GameState,
    selected: Option<&str>,
    trivia_categories: &[String],
) -> AdminState {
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
            claims: game
                .claims
                .iter()
                .map(|claim| claim_view(game, claim))
                .collect(),
            remaining: 75usize.saturating_sub(game.called.len()),
            trivia_categories: trivia_categories.to_vec(),
            trivia_difficulties: TRIVIA_DIFFICULTIES.to_vec(),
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
            remaining: 0,
            trivia_categories: trivia_categories.to_vec(),
            trivia_difficulties: TRIVIA_DIFFICULTIES.to_vec(),
        },
    }
}

fn trivia_position(game: &Game) -> String {
    format!(
        "Q{}/{}",
        game.trivia.current + 1,
        game.trivia.questions.len()
    )
}

fn trivia_timing(game: &Game) -> String {
    if game.trivia.config.timed {
        format!("timed {}s", game.trivia.config.seconds)
    } else {
        "untimed".to_string()
    }
}

fn choice_letter(choice: u8) -> char {
    (b'A' + choice) as char
}

fn log_trivia_question_started(game: &Game) {
    let Some(question) = game.trivia.questions.get(game.trivia.current) else {
        return;
    };
    println!(
        "[bingo] Trivia question started — game {} ({}) {} · {} · {}",
        game.number,
        game.id,
        trivia_position(game),
        question.category,
        trivia_timing(game)
    );
}

fn log_trivia_question_revealed(game: &Game) {
    let Some(question) = game.trivia.questions.get(game.trivia.current) else {
        return;
    };
    let answers = game
        .trivia
        .answers
        .get(game.trivia.current)
        .map(|answers| answers.len())
        .unwrap_or(0);
    println!(
        "[bingo] Trivia question revealed — game {} ({}) {} · {answers} answer(s) · correct {}",
        game.number,
        game.id,
        trivia_position(game),
        choice_letter(question.answer)
    );
}

fn tick_trivia(game: &mut Game) -> bool {
    let timed_out = trivia::tick(game);
    if timed_out {
        let answers = game
            .trivia
            .answers
            .get(game.trivia.current)
            .map(|answers| answers.len())
            .unwrap_or(0);
        println!(
            "[bingo] Trivia question timed out — game {} ({}) {} after {}s · {answers} answer(s)",
            game.number,
            game.id,
            trivia_position(game),
            game.trivia.config.seconds
        );
    }
    timed_out
}

fn tick_game(app: &AppState, state: &mut GameState, game_id: &str) -> Result<(), ApiError> {
    let changed = state
        .games
        .iter_mut()
        .find(|game| game.id == game_id)
        .map(tick_trivia)
        .unwrap_or(false);
    if changed {
        persist(app, state)?;
    }
    Ok(())
}

fn persist(app: &AppState, state: &GameState) -> Result<(), ApiError> {
    store::save(state, &app.config.data_dir).map_err(|err| {
        eprintln!("state save failed: {err}");
        ApiError::server("Could not save game state")
    })?;
    Ok(())
}

fn html(body: &'static str) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    (headers, body).into_response()
}

fn asset(content_type: &'static str, body: &'static str) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    (headers, body).into_response()
}

async fn player_page() -> Response {
    html(assets::INDEX_HTML)
}

async fn app_js() -> Response {
    asset("text/javascript; charset=utf-8", assets::APP_JS)
}

async fn style_css() -> Response {
    asset("text/css; charset=utf-8", assets::STYLE_CSS)
}

async fn admin_page() -> Response {
    html(assets::ADMIN_HTML)
}

async fn admin_js() -> Response {
    asset("text/javascript; charset=utf-8", assets::ADMIN_JS)
}

async fn past_games_page(AxumState(app): AxumState<Arc<AppState>>, headers: HeaderMap) -> Response {
    if !auth::is_admin(&app, &headers) {
        return Redirect::to("/admin").into_response();
    }
    html(assets::PAST_GAMES_HTML)
}

async fn past_games_js() -> Response {
    asset("text/javascript; charset=utf-8", assets::PAST_GAMES_JS)
}

async fn health() -> Response {
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct LoginBody {
    password: String,
    #[serde(default)]
    username: Option<String>,
}

async fn player_login(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> Response {
    let ip = auth::client_ip(&headers, addr, app.config.trust_proxy);
    let key = auth::identity_key(&ip, &sid);
    let attempts_key = format!("player:{ip}");
    if let Err(retry_after) = app.login_limiter.check(&attempts_key) {
        return auth::too_many_attempts(retry_after);
    }
    let name = body
        .username
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| name.chars().take(24).collect::<String>());

    let mut state = app.state.lock().expect("state lock");
    let game_id = match game::find_login_game(&state, &body.password) {
        game::LoginMatch::Open(game) => game.id.clone(),
        game::LoginMatch::Ended => {
            return ApiError::new(StatusCode::UNAUTHORIZED, "This game has ended").into_response();
        }
        game::LoginMatch::None => {
            return ApiError::new(StatusCode::UNAUTHORIZED, "Wrong password").into_response();
        }
    };
    app.login_limiter.clear(&attempts_key);

    {
        let game = match game::get_game_mut(&mut state, &game_id) {
            Ok(game) => game,
            Err(err) => return err.into_response(),
        };
        let (player, _) = game::ensure_player(game, &key, &ip, app.config.tickets_per_player);
        if let Some(name) = name {
            player.name = Some(name);
        }
    }
    if let Err(err) = persist(&app, &state) {
        return err.into_response();
    }

    if let Ok((game, player)) = player_in_game(&state, &game_id, &key) {
        let name = player.name.clone().unwrap_or_else(|| player.id.clone());
        println!(
            "[bingo] Player joined — {name} ({}) · {:?} game {} ({})",
            player.id, game.kind, game.number, game.id
        );
    }

    let token = auth::issue_token(
        &app.config.session_secret,
        "player",
        &game_id,
        2_592_000_000,
    );
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        auth::cookie_header("bingo_player", &token, 2_592_000, app.config.cookie_secure),
    );
    response
}

async fn player_logout(AxumState(app): AxumState<Arc<AppState>>) -> Response {
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        auth::cookie_header("bingo_player", "", 0, app.config.cookie_secure),
    );
    response
}

/// Delay rejected login responses so guessing costs wall-clock time as well as attempts.
///
/// The handler cannot do this itself: it holds the state mutex, and a guard must not
/// live across an await.
async fn delay_failed_login(
    AxumState(app): AxumState<Arc<AppState>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let response = next.run(request).await;
    if response.status() == StatusCode::UNAUTHORIZED {
        tokio::time::sleep(app.config.login_delay).await;
    }
    response
}

async fn admin_login(
    AxumState(app): AxumState<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> Response {
    let ip = auth::client_ip(&headers, addr, app.config.trust_proxy);
    let attempts_key = format!("admin:{ip}");
    if let Err(retry_after) = app.login_limiter.check(&attempts_key) {
        return auth::too_many_attempts(retry_after);
    }
    if !auth::password_matches(&body.password, &app.config.admin_password) {
        return ApiError::new(StatusCode::UNAUTHORIZED, "Wrong password").into_response();
    }
    app.login_limiter.clear(&attempts_key);
    let token = auth::issue_token(&app.config.session_secret, "admin", "", 43_200_000);
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        auth::cookie_header("bingo_admin", &token, 43_200, app.config.cookie_secure),
    );
    response
}

async fn admin_logout(AxumState(app): AxumState<Arc<AppState>>) -> Response {
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        auth::cookie_header("bingo_admin", "", 0, app.config.cookie_secure),
    );
    response
}

fn player_identity(
    app: &AppState,
    headers: &HeaderMap,
    sid: &str,
    addr: SocketAddr,
) -> Result<(String, String, String), ApiError> {
    let ip = auth::client_ip(headers, addr, app.config.trust_proxy);
    let (game_id, key) = auth::require_player_key(app, headers, sid, &ip)?;
    Ok((game_id, key, ip))
}

fn ensure_player_persisted(
    app: &AppState,
    state: &mut GameState,
    game_id: &str,
    key: &str,
    ip: &str,
) -> Result<(), ApiError> {
    let changed = {
        let game = game::get_game_mut(state, game_id)?;
        let (_player, changed) = game::ensure_player(game, key, ip, app.config.tickets_per_player);
        changed
    };
    if changed {
        persist(app, state)?;
    }
    Ok(())
}

fn player_in_game<'a>(
    state: &'a GameState,
    game_id: &str,
    key: &str,
) -> Result<(&'a Game, &'a Player), ApiError> {
    let game = state
        .games
        .iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| ApiError::not_found("Game not found"))?;
    let player = game
        .players
        .get(key)
        .ok_or_else(|| ApiError::not_found("Player not found"))?;
    Ok((game, player))
}

async fn player_state(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let mut state = app.state.lock().expect("state lock");
    ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;
    tick_game(&app, &mut state, &game_id)?;
    let (game, player) = player_in_game(&state, &game_id, &key)?;
    Ok(Json(build_player_state(
        game,
        player,
        &key,
        app.config.tickets_per_player,
    )))
}

async fn add_ticket(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let mut state = app.state.lock().expect("state lock");
    ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;
    {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::add_ticket(game, &key, app.config.tickets_per_player)?;
    }
    persist(&app, &state)?;
    let (game, player) = player_in_game(&state, &game_id, &key)?;
    let name = player.name.clone().unwrap_or_else(|| player.id.clone());
    println!(
        "[bingo] Card added — {name} ({}) in game {} ({}) · {}/{} cards",
        player.id,
        game.number,
        game.id,
        player.tickets.len(),
        app.config.tickets_per_player
    );
    Ok(Json(build_player_state(
        game,
        player,
        &key,
        app.config.tickets_per_player,
    )))
}

#[derive(Deserialize)]
struct DaubBody {
    #[serde(rename = "ticketId")]
    ticket_id: String,
    row: u8,
    col: u8,
}

async fn daub(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<DaubBody>,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let mut state = app.state.lock().expect("state lock");
    ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;

    {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::require_kind(game, GameKind::Bingo)?;

        if !game.started {
            return Err(ApiError::conflict("Game has not started"));
        }

        if body.row >= 5 || body.col >= 5 {
            return Err(ApiError::bad("Invalid cell"));
        }

        let ticket_index = {
            let player = game
                .players
                .get(&key)
                .ok_or_else(|| ApiError::not_found("Player not found"))?;
            player
                .tickets
                .iter()
                .position(|ticket| ticket.id == body.ticket_id)
                .ok_or_else(|| ApiError::not_found("Ticket not found"))?
        };

        let number = {
            let ticket = &game.players[&key].tickets[ticket_index];
            ticket.grid[body.row as usize][body.col as usize]
                .ok_or_else(|| ApiError::bad("Cell is a free space"))?
        };

        if !game.called.iter().any(|call| call.n == number) {
            return Err(ApiError::conflict("Number has not been called"));
        }
        if game.players[&key].tickets[ticket_index]
            .daubs
            .contains(&(body.row, body.col))
        {
            return Err(ApiError::conflict("Cell already marked"));
        }

        game.players.get_mut(&key).expect("player exists").tickets[ticket_index]
            .daubs
            .push((body.row, body.col));
    }

    persist(&app, &state)?;
    let (game, player) = player_in_game(&state, &game_id, &key)?;
    Ok(Json(build_player_state(
        game,
        player,
        &key,
        app.config.tickets_per_player,
    )))
}

#[derive(Deserialize)]
struct ClaimBody {
    category: String,
}

async fn claim(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<ClaimBody>,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let category =
        Category::from_key(&body.category).ok_or_else(|| ApiError::bad("Unknown category"))?;

    let mut state = app.state.lock().expect("state lock");
    ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;
    let claim = {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::require_kind(game, GameKind::Bingo)?;
        game::add_claim(game, &key, category)?
    };
    persist(&app, &state)?;

    let (game, player) = player_in_game(&state, &game_id, &key)?;
    let name = player_name(game, &claim.player_id).unwrap_or_else(|| claim.player_id.clone());
    println!(
        "[bingo] Claim — {name} ({}) in game {}",
        claim.category.label(),
        game.number
    );
    Ok(Json(build_player_state(
        game,
        player,
        &key,
        app.config.tickets_per_player,
    )))
}

#[derive(Deserialize)]
struct AdminStateQuery {
    #[serde(default)]
    game: Option<String>,
}

#[derive(Deserialize)]
struct PasswordBody {
    password: String,
}

#[derive(Deserialize)]
struct CreateGameBody {
    password: String,
    #[serde(default)]
    kind: GameKind,
}

async fn admin_state(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AdminStateQuery>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    let selected_id = query
        .game
        .as_deref()
        .filter(|id| state.games.iter().any(|game| game.id == *id))
        .map(str::to_string)
        .or_else(|| {
            state
                .games
                .iter()
                .max_by_key(|game| (game.started_at, game.number))
                .map(|game| game.id.clone())
        })
        .unwrap_or_default();
    if !selected_id.is_empty() {
        tick_game(&app, &mut state, &selected_id)?;
    }
    Ok(Json(build_admin_state(
        &state,
        Some(&selected_id),
        &app.bank.categories,
    )))
}

async fn admin_create_game(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreateGameBody>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    if body.kind == GameKind::Trivia && app.bank.questions.is_empty() {
        return Err(ApiError::bad("No trivia questions are configured"));
    }
    let categories = app.config.categories.clone().unwrap_or_default();
    let mut state = app.state.lock().expect("state lock");
    let (game_id, number) = {
        let game = game::create_game(&mut state, &body.password, body.kind, categories)?;
        if body.kind == GameKind::Trivia {
            game.trivia.config = TriviaConfig {
                categories: app.bank.categories.clone(),
                difficulties: TRIVIA_DIFFICULTIES.to_vec(),
                question_count: app.bank.questions.len().min(10) as u8,
                timed: true,
                seconds: 15,
            };
        }
        (game.id.clone(), game.number)
    };
    persist(&app, &state)?;
    println!("[bingo] Game created — game {number} ({game_id})");
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_set_password(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
    Json(body): Json<PasswordBody>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    game::set_game_password(&mut state, &game_id, &body.password)?;
    persist(&app, &state)?;
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_close_game(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    {
        let game = state
            .games
            .iter()
            .find(|game| game.id == game_id)
            .ok_or_else(|| ApiError::not_found("Game not found"))?;
        if game.started {
            store::archive_game(game, &game.categories, &app.config.data_dir).map_err(|err| {
                eprintln!("could not archive game {}: {err}", game.id);
                ApiError::server("Could not archive game")
            })?;
        }
    }
    let removed = game::take_game(&mut state, &game_id)?;
    persist(&app, &state)?;
    println!(
        "[bingo] Game closed — game {} ({})",
        removed.number, removed.id
    );
    Ok(Json(build_admin_state(&state, None, &app.bank.categories)))
}

async fn admin_start(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    let number = match game::game_kind(&state, &game_id)? {
        GameKind::Bingo => {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::start_game(game)?;
            game.number
        }
        GameKind::Trivia => trivia::start_game(
            &mut state,
            &game_id,
            &app.bank,
            trivia::day_of(now_ms(), app.config.trivia_day_offset),
        )?,
    };
    persist(&app, &state)?;
    println!("[bingo] Game started — game {number} ({game_id})");
    if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
        if game.kind == GameKind::Trivia {
            log_trivia_question_started(game);
        }
    }
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_call(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    let call = {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::require_kind(game, GameKind::Bingo)?;
        game::call_next(game)?
    };
    persist(&app, &state)?;
    println!("[bingo] Number called — {} {}", letter(call.n), call.n);
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_undo_call(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    let reactivated = {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::require_kind(game, GameKind::Bingo)?;
        let was_finished = game.status == Status::Finished;
        game::undo_last_call(game)?;
        was_finished && game.status == Status::Active
    };
    if reactivated {
        game::release_conflicting_password(&mut state, &game_id);
    }
    persist(&app, &state)?;
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_confirm_winner(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path((game_id, claim_id)): Path<(String, String)>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    let (finished, number) = {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::require_kind(game, GameKind::Bingo)?;
        game::confirm_winner(game, &claim_id)?;
        (game.status == Status::Finished, game.number)
    };
    persist(&app, &state)?;
    if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
        if let Some(claim) = game.claims.iter().find(|claim| claim.id == claim_id) {
            let name =
                player_name(game, &claim.player_id).unwrap_or_else(|| claim.player_id.clone());
            println!(
                "[bingo] Claim approved — {name} ({})",
                claim.category.label()
            );
        }
    }
    if finished {
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            if let Err(err) = store::archive_game(game, &game.categories, &app.config.data_dir) {
                eprintln!("could not archive finished game {}: {err}", game.id);
            }
        }
        println!("[bingo] Game finished — game {number} ({game_id})");
    }
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_clear_winner(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path((game_id, category)): Path<(String, String)>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let category =
        Category::from_key(&category).ok_or_else(|| ApiError::bad("Unknown category"))?;
    let mut state = app.state.lock().expect("state lock");
    let reactivated = {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::require_kind(game, GameKind::Bingo)?;
        let was_finished = game.status == Status::Finished;
        game::clear_winner(game, category)?;
        was_finished && game.status == Status::Active
    };
    if reactivated {
        game::release_conflicting_password(&mut state, &game_id);
    }
    persist(&app, &state)?;
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_categories(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
    Json(categories): Json<Categories>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::require_kind(game, GameKind::Bingo)?;
        game::set_categories(game, categories)?;
    }
    persist(&app, &state)?;
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

#[derive(Deserialize)]
struct TriviaConfigBody {
    categories: Vec<String>,
    difficulties: Vec<TriviaDifficulty>,
    #[serde(rename = "questionCount")]
    question_count: u8,
    timed: bool,
    seconds: u8,
}

async fn admin_trivia_config(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
    Json(body): Json<TriviaConfigBody>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    {
        let game = game::get_game_mut(&mut state, &game_id)?;
        trivia::set_config(
            game,
            TriviaConfig {
                categories: body.categories,
                difficulties: body.difficulties,
                question_count: body.question_count,
                timed: body.timed,
                seconds: body.seconds,
            },
            &app.bank,
        )?;
    }
    persist(&app, &state)?;
    if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
        println!(
            "[bingo] Trivia configuration saved — game {} ({}) · {} questions · {}",
            game.number,
            game.id,
            game.trivia.config.question_count,
            trivia_timing(game)
        );
    }
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_reveal(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    let revealed_now = {
        let game = game::get_game_mut(&mut state, &game_id)?;
        let was_answering = game.trivia.phase == TriviaPhase::Answering;
        let timed_out = tick_trivia(game);
        trivia::reveal(game)?;
        was_answering && !timed_out
    };
    persist(&app, &state)?;
    if revealed_now {
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            log_trivia_question_revealed(game);
        }
    }
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_next_question(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    let (finished, number) = {
        let game = game::get_game_mut(&mut state, &game_id)?;
        tick_trivia(game);
        let finished = trivia::next_question(game)?;
        (finished, game.number)
    };
    persist(&app, &state)?;
    if finished {
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            if let Err(err) = store::archive_game(game, &game.categories, &app.config.data_dir) {
                eprintln!("could not archive finished game {}: {err}", game.id);
            }
        }
        println!("[bingo] Game finished — game {number} ({game_id})");
    } else if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
        log_trivia_question_started(game);
    }
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

#[derive(Deserialize)]
struct TriviaAnswerBody {
    question: usize,
    choice: u8,
}

async fn trivia_answer(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<TriviaAnswerBody>,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let mut state = app.state.lock().expect("state lock");
    ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;

    let revealed = {
        let game = game::get_game_mut(&mut state, &game_id)?;
        tick_trivia(game)
    };
    if revealed {
        persist(&app, &state)?;
        return Err(ApiError::conflict("Answering is closed"));
    }

    {
        let game = game::get_game_mut(&mut state, &game_id)?;
        trivia::answer(game, &key, body.question, body.choice)?;
    }
    persist(&app, &state)?;
    let (game, player) = player_in_game(&state, &game_id, &key)?;
    if let (Some(question), Some(answer)) = (
        game.trivia.questions.get(body.question),
        game.trivia
            .answers
            .get(body.question)
            .and_then(|answers| answers.get(&key)),
    ) {
        let name = player.name.clone().unwrap_or_else(|| player.id.clone());
        let elapsed = answer.at.saturating_sub(game.trivia.question_started_at);
        println!(
            "[bingo] Trivia answer submitted — {name} ({}) game {} ({}) Q{}/{} chose {} · {} · {:.1}s",
            player.id,
            game.number,
            game.id,
            body.question + 1,
            game.trivia.questions.len(),
            choice_letter(body.choice),
            if body.choice == question.answer {
                "correct"
            } else {
                "wrong"
            },
            elapsed as f64 / 1000.0
        );
    }
    Ok(Json(build_player_state(
        game,
        player,
        &key,
        app.config.tickets_per_player,
    )))
}

async fn admin_past_games(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<PastGameView>>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut archives = store::load_archives(&app.config.data_dir).map_err(|err| {
        eprintln!("could not read game archives: {err}");
        ApiError::server("Could not read past games")
    })?;
    archives.sort_by(|a, b| {
        b.game
            .started_at
            .cmp(&a.game.started_at)
            .then(b.game.number.cmp(&a.game.number))
    });
    Ok(Json(archives.iter().map(past_game_view).collect()))
}

async fn admin_logout_player(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path((game_id, player_id)): Path<(String, String)>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::logout_player(game, &player_id)?;
    }
    persist(&app, &state)?;
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

async fn admin_logout_all_players(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    {
        let game = game::get_game_mut(&mut state, &game_id)?;
        game::logout_all_players(game)?;
    }
    persist(&app, &state)?;
    Ok(Json(build_admin_state(
        &state,
        Some(&game_id),
        &app.bank.categories,
    )))
}

/// Largest accepted login body: enough for a password and a display name, small
/// enough that hashing a request cannot be turned into a CPU amplifier.
const LOGIN_BODY_LIMIT: usize = 4 * 1024;

pub fn build_router(state: Arc<AppState>) -> axum::Router {
    use axum::routing::{get, post};

    axum::Router::new()
        .route("/", get(player_page))
        .route("/app.js", get(app_js))
        .route("/style.css", get(style_css))
        .route("/admin", get(admin_page))
        .route("/admin.js", get(admin_js))
        .route("/admin/past-games", get(past_games_page))
        .route("/past-games.js", get(past_games_js))
        .route("/api/health", get(health))
        .route(
            "/api/player/login",
            post(player_login)
                .layer(DefaultBodyLimit::max(LOGIN_BODY_LIMIT))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    delay_failed_login,
                )),
        )
        .route("/api/player/logout", post(player_logout))
        .route("/api/state", get(player_state))
        .route("/api/tickets", post(add_ticket))
        .route("/api/daub", post(daub))
        .route("/api/claim", post(claim))
        .route("/api/trivia/answer", post(trivia_answer))
        .route(
            "/api/admin/login",
            post(admin_login)
                .layer(DefaultBodyLimit::max(LOGIN_BODY_LIMIT))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    delay_failed_login,
                )),
        )
        .route("/api/admin/logout", post(admin_logout))
        .route("/api/admin/state", get(admin_state))
        .route("/api/admin/games", post(admin_create_game))
        .route(
            "/api/admin/games/{gameId}/password",
            post(admin_set_password),
        )
        .route("/api/admin/games/{gameId}/close", post(admin_close_game))
        .route("/api/admin/games/{gameId}/start", post(admin_start))
        .route(
            "/api/admin/games/{gameId}/trivia",
            post(admin_trivia_config),
        )
        .route("/api/admin/games/{gameId}/reveal", post(admin_reveal))
        .route(
            "/api/admin/games/{gameId}/next-question",
            post(admin_next_question),
        )
        .route("/api/admin/games/{gameId}/call", post(admin_call))
        .route("/api/admin/games/{gameId}/undo-call", post(admin_undo_call))
        .route(
            "/api/admin/games/{gameId}/claims/{claimId}/winner",
            post(admin_confirm_winner),
        )
        .route(
            "/api/admin/games/{gameId}/winners/{category}/clear",
            post(admin_clear_winner),
        )
        .route(
            "/api/admin/games/{gameId}/categories",
            post(admin_categories),
        )
        .route(
            "/api/admin/games/{gameId}/players/logout-all",
            post(admin_logout_all_players),
        )
        .route(
            "/api/admin/games/{gameId}/players/{playerId}/logout",
            post(admin_logout_player),
        )
        .route("/api/admin/past-games", get(admin_past_games))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::session_middleware,
        ))
        .with_state(state)
}
