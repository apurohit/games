use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Extension, Path, State as AxumState};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Json, Redirect, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::assets;
use crate::auth::{self, ApiError, SessionId};
use crate::game;
use crate::model::{
    Call, Categories, Category, Claim, Game, Player, State as GameState, Status, Ticket,
};
use crate::store;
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
    started_at: u64,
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
    started_at: u64,
    called: Vec<CallView>,
    called_count: usize,
    last_call: Option<CallView>,
    players: usize,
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
    at: u64,
}

#[derive(Serialize)]
struct WinnersView {
    jaldi5: Option<WinnerView>,
    row: Option<WinnerView>,
    column: Option<WinnerView>,
    fullhouse: Option<WinnerView>,
}

#[derive(Serialize)]
struct SettingsView {
    categories: Categories,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MeView {
    id: String,
    tickets: Vec<TicketView>,
    claims: Vec<ClaimView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayerState {
    game: GameView,
    settings: SettingsView,
    winners: WinnersView,
    me: MeView,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AdminState {
    game: GameAdminView,
    settings: SettingsView,
    winners: WinnersView,
    claims: Vec<ClaimView>,
    remaining: usize,
}

fn game_view(game: &Game) -> GameView {
    GameView {
        id: game.id.clone(),
        number: game.number,
        status: game.status,
        started_at: game.started_at,
        called: game.called.iter().map(CallView::from).collect(),
        called_count: game.called.len(),
        last_call: game.called.last().map(CallView::from),
    }
}

fn winner_for(game: &Game, category: Category) -> Option<WinnerView> {
    let claim_id = game.winners.get(category)?;
    game.claims
        .iter()
        .find(|claim| &claim.id == claim_id)
        .map(|claim| WinnerView {
            claim_id: claim.id.clone(),
            player_id: claim.player_id.clone(),
            at: claim.at,
        })
}

fn winners_view(game: &Game) -> WinnersView {
    WinnersView {
        jaldi5: winner_for(game, Category::Jaldi5),
        row: winner_for(game, Category::Row),
        column: winner_for(game, Category::Column),
        fullhouse: winner_for(game, Category::FullHouse),
    }
}

fn ticket_view(ticket: &Ticket) -> TicketView {
    TicketView {
        id: ticket.id.clone(),
        grid: ticket.grid,
        daubs: ticket.daubs.clone(),
    }
}

fn claim_view(claim: &Claim) -> ClaimView {
    ClaimView {
        id: claim.id.clone(),
        player_id: claim.player_id.clone(),
        category: claim.category,
        at: claim.at,
        status: claim.status,
        reason: claim.reason.clone(),
    }
}

fn build_player_state(state: &GameState, player: &Player) -> PlayerState {
    PlayerState {
        game: game_view(&state.game),
        settings: SettingsView {
            categories: state.categories.clone(),
        },
        winners: winners_view(&state.game),
        me: MeView {
            id: player.id.clone(),
            tickets: player.tickets.iter().map(ticket_view).collect(),
            claims: state
                .game
                .claims
                .iter()
                .filter(|claim| claim.player_id == player.id)
                .map(claim_view)
                .collect(),
        },
    }
}

fn build_admin_state(state: &GameState) -> AdminState {
    let game = &state.game;
    AdminState {
        game: GameAdminView {
            id: game.id.clone(),
            number: game.number,
            status: game.status,
            started_at: game.started_at,
            called: game.called.iter().map(CallView::from).collect(),
            called_count: game.called.len(),
            last_call: game.called.last().map(CallView::from),
            players: game.players.len(),
        },
        settings: SettingsView {
            categories: state.categories.clone(),
        },
        winners: winners_view(game),
        claims: game.claims.iter().map(claim_view).collect(),
        remaining: 75usize.saturating_sub(game.called.len()),
    }
}

fn persist(app: &AppState, state: &GameState) -> Result<(), ApiError> {
    store::save(state, &app.config.data_dir).map_err(|err| {
        eprintln!("state save failed: {err}");
        ApiError::server("Could not save game state")
    })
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

async fn reset_page(AxumState(app): AxumState<Arc<AppState>>, headers: HeaderMap) -> Response {
    if !auth::is_admin(&app, &headers) {
        return Redirect::to("/admin").into_response();
    }
    html(assets::RESET_HTML)
}

async fn reset_post(AxumState(app): AxumState<Arc<AppState>>, headers: HeaderMap) -> Response {
    if !auth::is_admin(&app, &headers) {
        return Redirect::to("/admin").into_response();
    }
    let mut state = app.state.lock().expect("state lock");
    game::reset_game(&mut state, app.config.tickets_per_player);
    if let Err(err) = persist(&app, &state) {
        return err.into_response();
    }
    Redirect::to("/admin?reset=1").into_response()
}

async fn health() -> Response {
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct LoginBody {
    password: String,
}

async fn player_login(
    AxumState(app): AxumState<Arc<AppState>>,
    Json(body): Json<LoginBody>,
) -> Response {
    if !auth::password_matches(&body.password, &app.config.player_password) {
        return ApiError::new(StatusCode::UNAUTHORIZED, "Wrong password").into_response();
    }
    let token = auth::issue_token(&app.config.session_secret, "player", 2_592_000_000);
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

async fn admin_login(
    AxumState(app): AxumState<Arc<AppState>>,
    Json(body): Json<LoginBody>,
) -> Response {
    if !auth::password_matches(&body.password, &app.config.admin_password) {
        return ApiError::new(StatusCode::UNAUTHORIZED, "Wrong password").into_response();
    }
    let token = auth::issue_token(&app.config.session_secret, "admin", 43_200_000);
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
) -> Result<(String, String), ApiError> {
    let ip = auth::client_ip(headers, addr, app.config.trust_proxy);
    let key = auth::require_player_key(app, headers, sid, &ip)?;
    Ok((key, ip))
}

fn ensure_player_persisted(
    app: &AppState,
    state: &mut GameState,
    key: &str,
    ip: &str,
) -> Result<(), ApiError> {
    let changed = {
        let (_player, changed) = game::ensure_player(state, key, ip, app.config.tickets_per_player);
        changed
    };
    if changed {
        persist(app, state)?;
    }
    Ok(())
}

async fn player_state(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<PlayerState>, ApiError> {
    let (key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let mut state = app.state.lock().expect("state lock");
    ensure_player_persisted(&app, &mut state, &key, &ip)?;
    let player = state
        .game
        .players
        .get(&key)
        .ok_or_else(|| ApiError::not_found("Player not found"))?;
    Ok(Json(build_player_state(&state, player)))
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
    let (key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let mut state = app.state.lock().expect("state lock");
    ensure_player_persisted(&app, &mut state, &key, &ip)?;

    if body.row >= 5 || body.col >= 5 {
        return Err(ApiError::bad("Invalid cell"));
    }

    let ticket_index = {
        let player = state
            .game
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
        let ticket = &state.game.players[&key].tickets[ticket_index];
        ticket.grid[body.row as usize][body.col as usize]
            .ok_or_else(|| ApiError::bad("Cell is a free space"))?
    };

    if !state.game.called.iter().any(|call| call.n == number) {
        return Err(ApiError::conflict("Number has not been called"));
    }
    if state.game.players[&key].tickets[ticket_index]
        .daubs
        .contains(&(body.row, body.col))
    {
        return Err(ApiError::conflict("Cell already marked"));
    }

    state
        .game
        .players
        .get_mut(&key)
        .expect("player exists")
        .tickets[ticket_index]
        .daubs
        .push((body.row, body.col));

    persist(&app, &state)?;
    let player = state
        .game
        .players
        .get(&key)
        .ok_or_else(|| ApiError::not_found("Player not found"))?;
    Ok(Json(build_player_state(&state, player)))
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
    let (key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let category =
        Category::from_key(&body.category).ok_or_else(|| ApiError::bad("Unknown category"))?;

    let mut state = app.state.lock().expect("state lock");
    ensure_player_persisted(&app, &mut state, &key, &ip)?;
    game::add_claim(&mut state, &key, category)?;
    persist(&app, &state)?;

    let player = state
        .game
        .players
        .get(&key)
        .ok_or_else(|| ApiError::not_found("Player not found"))?;
    Ok(Json(build_player_state(&state, player)))
}

async fn admin_state(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let state = app.state.lock().expect("state lock");
    Ok(Json(build_admin_state(&state)))
}

async fn admin_call(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    game::call_next(&mut state)?;
    persist(&app, &state)?;
    Ok(Json(build_admin_state(&state)))
}

async fn admin_undo_call(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    game::undo_last_call(&mut state)?;
    persist(&app, &state)?;
    Ok(Json(build_admin_state(&state)))
}

async fn admin_confirm_winner(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(claim_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    game::confirm_winner(&mut state, &claim_id)?;
    persist(&app, &state)?;
    Ok(Json(build_admin_state(&state)))
}

async fn admin_clear_winner(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(category): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let category =
        Category::from_key(&category).ok_or_else(|| ApiError::bad("Unknown category"))?;
    let mut state = app.state.lock().expect("state lock");
    game::clear_winner(&mut state, category)?;
    persist(&app, &state)?;
    Ok(Json(build_admin_state(&state)))
}

async fn admin_categories(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Json(categories): Json<Categories>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    game::set_categories(&mut state, categories)?;
    persist(&app, &state)?;
    Ok(Json(build_admin_state(&state)))
}

async fn admin_reset(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut state = app.state.lock().expect("state lock");
    game::reset_game(&mut state, app.config.tickets_per_player);
    persist(&app, &state)?;
    Ok(Json(build_admin_state(&state)))
}

pub fn build_router(state: Arc<AppState>) -> axum::Router {
    use axum::routing::{get, post};

    axum::Router::new()
        .route("/", get(player_page))
        .route("/app.js", get(app_js))
        .route("/style.css", get(style_css))
        .route("/admin", get(admin_page))
        .route("/admin.js", get(admin_js))
        .route("/admin/reset", get(reset_page).post(reset_post))
        .route("/api/health", get(health))
        .route("/api/player/login", post(player_login))
        .route("/api/player/logout", post(player_logout))
        .route("/api/state", get(player_state))
        .route("/api/daub", post(daub))
        .route("/api/claim", post(claim))
        .route("/api/admin/login", post(admin_login))
        .route("/api/admin/logout", post(admin_logout))
        .route("/api/admin/state", get(admin_state))
        .route("/api/admin/call", post(admin_call))
        .route("/api/admin/undo-call", post(admin_undo_call))
        .route(
            "/api/admin/claims/{claimId}/winner",
            post(admin_confirm_winner),
        )
        .route(
            "/api/admin/winners/{category}/clear",
            post(admin_clear_winner),
        )
        .route("/api/admin/categories", post(admin_categories))
        .route("/api/admin/reset", post(admin_reset))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::session_middleware,
        ))
        .with_state(state)
}
