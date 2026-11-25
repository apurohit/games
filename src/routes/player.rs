use super::views::*;
use super::*;

/// Player names are labels printed to the log and rendered as text. Strip
/// control characters so a newline cannot forge a log line, then trim and cap
/// the visible name at 24 characters.
pub(super) fn clean_player_name(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).take(24).collect();
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_string())
}

pub(super) async fn player_login(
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
    let name = body.username.as_deref().and_then(clean_player_name);

    let (response, write) = {
        let mut state = app.state.lock_state();
        let game_id = match game::find_login_game(&state, &body.password) {
            game::LoginMatch::Open(game) => game.id.clone(),
            game::LoginMatch::Ended => {
                return ApiError::new(StatusCode::UNAUTHORIZED, "This game has ended")
                    .into_response();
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
        let token = auth::issue_token(
            &app.config.session_secret,
            "player",
            &game_id,
            2_592_000_000,
        );
        let mut response = Json(json!({ "ok": true })).into_response();
        response.headers_mut().append(
            header::SET_COOKIE,
            auth::cookie_header("games_player", &token, 2_592_000, app.config.cookie_secure),
        );

        if let Ok((game, player)) = player_in_game(&state, &game_id, &key) {
            let name = player.name.clone().unwrap_or_else(|| player.id.clone());
            tracing::info!(
                game = %game.id,
                number = game.number,
                kind = ?game.kind,
                player = %player.id,
                name = %name,
                "player joined"
            );
        }
        let write = queue_write(&app, &state);
        (response, write)
    };
    if let Err(err) = await_write(write).await {
        return err.into_response();
    }
    response
}

pub(super) async fn player_logout(AxumState(app): AxumState<Arc<AppState>>) -> Response {
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        auth::cookie_header("games_player", "", 0, app.config.cookie_secure),
    );
    response
}

pub(super) fn player_identity(
    app: &AppState,
    headers: &HeaderMap,
    sid: &str,
    addr: SocketAddr,
) -> Result<(String, String, String), ApiError> {
    let ip = auth::client_ip(headers, addr, app.config.trust_proxy);
    let (game_id, key) = auth::require_player_key(app, headers, sid, &ip)?;
    Ok((game_id, key, ip))
}

pub(super) fn ensure_player_persisted(
    app: &AppState,
    state: &mut GameState,
    game_id: &str,
    key: &str,
    ip: &str,
) -> Result<bool, ApiError> {
    let game = game::get_game_mut(state, game_id)?;
    let (_player, changed) = game::ensure_player(game, key, ip, app.config.tickets_per_player);
    Ok(changed)
}

pub(super) fn player_in_game<'a>(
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

pub(super) async fn player_state(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let changed = ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;
        let ticked = tick_game(&mut state, &game_id);
        let (game, player) = player_in_game(&state, &game_id, &key)?;
        let response = Json(build_player_state(
            game,
            player,
            &key,
            app.config.tickets_per_player,
        ));
        let write = (changed || ticked).then(|| queue_write(&app, &state));
        (response, write)
    };
    if let Some(receiver) = write {
        await_write(receiver).await?;
    }
    Ok(response)
}

pub(super) async fn add_ticket(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::add_ticket(game, &key, app.config.tickets_per_player)?;
        }
        let (game, player) = player_in_game(&state, &game_id, &key)?;
        let name = player.name.clone().unwrap_or_else(|| player.id.clone());
        tracing::info!(
            game = %game.id,
            number = game.number,
            player = %player.id,
            name = %name,
            cards = player.tickets.len(),
            max_cards = app.config.tickets_per_player,
            "card added"
        );
        let response = Json(build_player_state(
            game,
            player,
            &key,
            app.config.tickets_per_player,
        ));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct DaubBody {
    #[serde(rename = "ticketId")]
    ticket_id: String,
    row: u8,
    col: u8,
}

pub(super) async fn daub(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<DaubBody>,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;

        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::require_kind(game, GameKind::Bingo)?;
            game::require_active(game)?;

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

        let (game, player) = player_in_game(&state, &game_id, &key)?;
        let response = Json(build_player_state(
            game,
            player,
            &key,
            app.config.tickets_per_player,
        ));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct ClaimBody {
    category: String,
}

pub(super) async fn claim(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<ClaimBody>,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let category =
        Category::from_key(&body.category).ok_or_else(|| ApiError::bad("Unknown category"))?;

    let (response, write) = {
        let mut state = app.state.lock_state();
        ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;
        let claim = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::require_kind(game, GameKind::Bingo)?;
            game::add_claim(game, &key, category)?
        };
        let (game, player) = player_in_game(&state, &game_id, &key)?;
        let name = player_name(game, &claim.player_id).unwrap_or_else(|| claim.player_id.clone());
        tracing::info!(
            game = %game.id,
            number = game.number,
            player = %claim.player_id,
            name = %name,
            category = %claim.category.label(),
            "claim submitted"
        );
        let response = Json(build_player_state(
            game,
            player,
            &key,
            app.config.tickets_per_player,
        ));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct BuddySelectBody {
    #[serde(default, rename = "buddyId")]
    buddy_id: Option<String>,
}

pub(super) async fn buddy_select(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<BuddySelectBody>,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            buddy::select_buddy(game, &key, body.buddy_id.as_deref())?;
        }
        let (game, player) = player_in_game(&state, &game_id, &key)?;
        let name = player.name.clone().unwrap_or_else(|| player.id.clone());
        tracing::info!(
            game = %game.id,
            number = game.number,
            player = %player.id,
            name = %name,
            buddy = body.buddy_id.as_deref().unwrap_or("none"),
            "buddy selection saved"
        );
        let response = Json(build_player_state(
            game,
            player,
            &key,
            app.config.tickets_per_player,
        ));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct BuddyAnswerBody {
    question: usize,
    #[serde(default)]
    choice: Option<u8>,
    #[serde(default)]
    text: Option<String>,
}

pub(super) async fn buddy_answer(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<BuddyAnswerBody>,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            buddy::answer(game, &key, body.question, body.choice, body.text.as_deref())?;
        }
        let (game, player) = player_in_game(&state, &game_id, &key)?;
        let name = player.name.clone().unwrap_or_else(|| player.id.clone());
        let total = buddy::current_pair(game)
            .map(|pair| pair.questions.len())
            .unwrap_or(0);
        tracing::info!(
            game = %game.id,
            number = game.number,
            player = %player.id,
            name = %name,
            question = body.question + 1,
            total,
            choice = ?body.choice,
            text = body.text.as_deref().unwrap_or(""),
            "buddy answer submitted"
        );
        let response = Json(build_player_state(
            game,
            player,
            &key,
            app.config.tickets_per_player,
        ));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct TriviaAnswerBody {
    question: usize,
    choice: u8,
}

pub(super) async fn trivia_answer(
    AxumState(app): AxumState<Arc<AppState>>,
    Extension(SessionId(sid)): Extension<SessionId>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<TriviaAnswerBody>,
) -> Result<Json<PlayerState>, ApiError> {
    let (game_id, key, ip) = player_identity(&app, &headers, &sid, addr)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        ensure_player_persisted(&app, &mut state, &game_id, &key, &ip)?;

        let revealed = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            tick_trivia(game)
        };
        if revealed {
            (None, queue_write(&app, &state))
        } else {
            {
                let game = game::get_game_mut(&mut state, &game_id)?;
                trivia::answer(game, &key, body.question, body.choice)?;
            }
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
                tracing::info!(
                    game = %game.id,
                    number = game.number,
                    player = %player.id,
                    name = %name,
                    question = body.question + 1,
                    total = game.trivia.questions.len(),
                    choice = %choice_letter(body.choice),
                    correct = body.choice == question.answer,
                    elapsed_ms = elapsed,
                    "trivia answer submitted"
                );
            }
            let response = Json(build_player_state(
                game,
                player,
                &key,
                app.config.tickets_per_player,
            ));
            (Some(response), queue_write(&app, &state))
        }
    };
    await_write(write).await?;
    response.ok_or_else(|| ApiError::conflict("Answering is closed"))
}
