use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, DefaultBodyLimit, Extension, Path, Query, State as AxumState};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Json, Redirect, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::oneshot;

use crate::assets;
use crate::auth::{self, ApiError, SessionId};
use crate::buddy;
use crate::game;
use crate::model::{
    now_ms, BuddyConfig, BuddyGrade, Call, Categories, Category, Claim, Game, GameArchive,
    GameKind, Player, State as GameState, Status, Ticket, TriviaConfig, TriviaDifficulty,
    TriviaPhase, TriviaUsage, CATEGORY_ORDER, TRIVIA_DIFFICULTIES,
};
use crate::store;
use crate::trivia;
use crate::{AppState, LockState};

mod admin;
mod events;
mod pages;
mod player;
mod views;
use views::{choice_letter, trivia_position, trivia_timing};

fn log_trivia_question_started(game: &Game) {
    let Some(question) = game.trivia.questions.get(game.trivia.current) else {
        return;
    };
    tracing::info!(
        game = %game.id,
        number = game.number,
        question = %trivia_position(game),
        category = %question.category,
        timing = %trivia_timing(game),
        "trivia question started"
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
    tracing::info!(
        game = %game.id,
        number = game.number,
        question = %trivia_position(game),
        answers,
        correct = %choice_letter(question.answer),
        "trivia question revealed"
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
        tracing::info!(
            game = %game.id,
            number = game.number,
            question = %trivia_position(game),
            seconds = game.trivia.config.seconds,
            answers,
            "trivia question timed out"
        );
    }
    timed_out
}

fn tick_game(state: &mut GameState, game_id: &str) -> bool {
    state
        .games
        .iter_mut()
        .find(|game| game.id == game_id)
        .map(tick_trivia)
        .unwrap_or(false)
}

/// Queue a consistent snapshot while the caller still holds the state lock.
/// Drop the guard before awaiting the returned receiver.
fn queue_write(app: &AppState, state: &GameState) -> oneshot::Receiver<std::io::Result<()>> {
    let _ = app.events.send(());
    app.writer.enqueue(state.clone())
}

async fn await_write(receiver: oneshot::Receiver<std::io::Result<()>>) -> Result<(), ApiError> {
    match receiver.await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => {
            tracing::error!(error = %err, "state save failed");
            Err(ApiError::server("Could not save game state"))
        }
        Err(_) => Err(ApiError::server("Could not save game state")),
    }
}

#[derive(Deserialize)]
pub(super) struct LoginBody {
    password: String,
    #[serde(default)]
    username: Option<String>,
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

/// Apply the browser-side hardening headers to every response, including errors.
/// All JS and CSS is served from `/` and there are no inline handlers, so the
/// strict policy needs no exceptions.
async fn security_headers(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; \
             img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    response
}

/// Largest accepted login body: enough for a password and a display name, small
/// enough that hashing a request cannot be turned into a CPU amplifier.
const LOGIN_BODY_LIMIT: usize = 4 * 1024;

pub fn build_router(state: Arc<AppState>) -> axum::Router {
    use axum::routing::{get, post};

    axum::Router::new()
        .route("/", get(pages::player_page))
        .route("/app.js", get(pages::app_js))
        .route("/style.css", get(pages::style_css))
        .route("/admin", get(pages::admin_page))
        .route("/admin.js", get(pages::admin_js))
        .route("/admin/past-games", get(pages::past_games_page))
        .route("/past-games.js", get(pages::past_games_js))
        .route("/robots.txt", get(pages::robots_txt))
        .route("/api/health", get(pages::health))
        .route("/api/meta", get(pages::meta))
        .route(
            "/api/player/login",
            post(player::player_login)
                .layer(DefaultBodyLimit::max(LOGIN_BODY_LIMIT))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    delay_failed_login,
                )),
        )
        .route("/api/player/logout", post(player::player_logout))
        .route("/api/events", get(events::events))
        .route("/api/state", get(player::player_state))
        .route("/api/tickets", post(player::add_ticket))
        .route("/api/daub", post(player::daub))
        .route("/api/claim", post(player::claim))
        .route("/api/trivia/answer", post(player::trivia_answer))
        .route("/api/buddy/select", post(player::buddy_select))
        .route("/api/buddy/answer", post(player::buddy_answer))
        .route(
            "/api/admin/login",
            post(admin::admin_login)
                .layer(DefaultBodyLimit::max(LOGIN_BODY_LIMIT))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    delay_failed_login,
                )),
        )
        .route("/api/admin/logout", post(admin::admin_logout))
        .route("/api/admin/state", get(admin::admin_state))
        .route("/api/admin/games", post(admin::admin_create_game))
        .route(
            "/api/admin/games/{gameId}/password",
            post(admin::admin_set_password),
        )
        .route(
            "/api/admin/games/{gameId}/close",
            post(admin::admin_close_game),
        )
        .route("/api/admin/games/{gameId}/start", post(admin::admin_start))
        .route(
            "/api/admin/games/{gameId}/trivia",
            post(admin::admin_trivia_config),
        )
        .route(
            "/api/admin/trivia/clear-cache",
            post(admin::admin_clear_trivia_cache),
        )
        .route(
            "/api/admin/games/{gameId}/trivia/rebuild-db",
            post(admin::admin_rebuild_trivia_db),
        )
        .route(
            "/api/admin/games/{gameId}/reveal",
            post(admin::admin_reveal),
        )
        .route(
            "/api/admin/games/{gameId}/next-question",
            post(admin::admin_next_question),
        )
        .route(
            "/api/admin/games/{gameId}/buddy",
            post(admin::admin_buddy_config),
        )
        .route(
            "/api/admin/games/{gameId}/buddy/pick-pair",
            post(admin::admin_buddy_pick_pair),
        )
        .route(
            "/api/admin/games/{gameId}/buddy/grade",
            post(admin::admin_buddy_grade),
        )
        .route(
            "/api/admin/games/{gameId}/buddy/next-question",
            post(admin::admin_buddy_next_question),
        )
        .route("/api/admin/games/{gameId}/call", post(admin::admin_call))
        .route(
            "/api/admin/games/{gameId}/undo-call",
            post(admin::admin_undo_call),
        )
        .route(
            "/api/admin/games/{gameId}/claims/{claimId}/winner",
            post(admin::admin_confirm_winner),
        )
        .route(
            "/api/admin/games/{gameId}/winners/{category}/clear",
            post(admin::admin_clear_winner),
        )
        .route(
            "/api/admin/games/{gameId}/categories",
            post(admin::admin_categories),
        )
        .route(
            "/api/admin/games/{gameId}/players/logout-all",
            post(admin::admin_logout_all_players),
        )
        .route(
            "/api/admin/games/{gameId}/players/{playerId}/logout",
            post(admin::admin_logout_player),
        )
        .route("/api/admin/past-games", get(admin::admin_past_games))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::session_middleware,
        ))
        .layer(axum::middleware::from_fn(security_headers))
        .with_state(state)
}
