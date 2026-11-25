use super::views::*;
use super::*;

fn build_state(app: &AppState, state: &GameState, selected: Option<&str>) -> AdminState {
    let used = trivia::used_today(state, app.config.trivia_day_offset);
    let (categories, counts) = {
        let bank = app.bank();
        (bank.categories.clone(), bank.category_counts(&used))
    };
    let (buddy_tags, buddy_generic_count) = {
        let bank = app.buddy_bank();
        let tags = bank
            .tag_counts
            .iter()
            .map(|(name, total)| BuddyTagCountView {
                name: name.clone(),
                total: *total,
            })
            .collect::<Vec<_>>();
        (tags, bank.generic_count)
    };
    build_admin_state(
        state,
        selected,
        &categories,
        &counts,
        &buddy_tags,
        buddy_generic_count,
    )
}

pub(super) async fn admin_login(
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
        auth::cookie_header("games_admin", &token, 43_200, app.config.cookie_secure),
    );
    response
}

pub(super) async fn admin_logout(AxumState(app): AxumState<Arc<AppState>>) -> Response {
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        auth::cookie_header("games_admin", "", 0, app.config.cookie_secure),
    );
    response
}

#[derive(Deserialize)]
pub(super) struct AdminStateQuery {
    #[serde(default)]
    game: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct PasswordBody {
    password: String,
}

#[derive(Deserialize)]
pub(super) struct CreateGameBody {
    password: String,
    #[serde(default)]
    kind: GameKind,
}

pub(super) async fn admin_state(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AdminStateQuery>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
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
        let ticked = !selected_id.is_empty() && tick_game(&mut state, &selected_id);
        let response = Json(build_state(&app, &state, Some(&selected_id)));
        let write = ticked.then(|| queue_write(&app, &state));
        (response, write)
    };
    if let Some(receiver) = write {
        await_write(receiver).await?;
    }
    Ok(response)
}

pub(super) async fn admin_create_game(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreateGameBody>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (bank_count, bank_categories) = {
        let bank = app.bank();
        (bank.count, bank.categories.clone())
    };
    if body.kind == GameKind::Trivia && bank_count == 0 {
        return Err(ApiError::bad("No trivia questions are configured"));
    }
    let (buddy_config, buddy_count) = {
        let bank = app.buddy_bank();
        (bank.initial_config(), bank.questions.len())
    };
    if body.kind == GameKind::BuddyQuiz && buddy_count == 0 {
        return Err(ApiError::bad("No buddy questions are configured"));
    }
    let categories = app.config.categories.clone().unwrap_or_default();
    let (response, write) = {
        let mut state = app.state.lock_state();
        let (game_id, number) = {
            let game = game::create_game(&mut state, &body.password, body.kind, categories)?;
            if body.kind == GameKind::Trivia {
                game.trivia.config = TriviaConfig {
                    categories: bank_categories,
                    difficulties: TRIVIA_DIFFICULTIES.to_vec(),
                    question_count: bank_count.min(10) as u8,
                    timed: false,
                    seconds: 15,
                };
            }
            if body.kind == GameKind::BuddyQuiz {
                game.buddy.config = buddy_config;
            }
            (game.id.clone(), game.number)
        };
        tracing::info!(game = %game_id, number, "game created");
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_set_password(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
    Json(body): Json<PasswordBody>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        game::set_game_password(&mut state, &game_id, &body.password)?;
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_close_game(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        {
            let game = state
                .games
                .iter()
                .find(|game| game.id == game_id)
                .ok_or_else(|| ApiError::not_found("Game not found"))?;
            if game.started {
                store::archive_game(game, &game.categories, &app.config.data_dir).map_err(
                    |err| {
                        tracing::error!(game = %game.id, error = %err, "could not archive game");
                        ApiError::server("Could not archive game")
                    },
                )?;
            }
        }
        let removed = game::take_game(&mut state, &game_id)?;
        tracing::info!(game = %removed.id, number = removed.number, "game closed");
        let response = Json(build_state(&app, &state, None));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_start(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let number = match game::game_kind(&state, &game_id)? {
            GameKind::Bingo => {
                let game = game::get_game_mut(&mut state, &game_id)?;
                game::start_game(game)?;
                game.number
            }
            GameKind::Trivia => trivia::start_game(
                &mut state,
                &game_id,
                &app.bank(),
                trivia::day_of(now_ms(), app.config.trivia_day_offset),
            )?,
            GameKind::BuddyQuiz => buddy::start_game(&mut state, &game_id, &app.buddy_bank())?,
        };
        tracing::info!(game = %game_id, number, "game started");
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            if game.kind == GameKind::Trivia {
                log_trivia_question_started(game);
            }
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_call(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let call = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::require_kind(game, GameKind::Bingo)?;
            game::call_next(game)?
        };
        tracing::info!(letter = %letter(call.n), number = call.n, "number called");
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_undo_call(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let reactivated = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::require_kind(game, GameKind::Bingo)?;
            let was_finished = game.status == Status::Finished;
            game::undo_last_call(game)?;
            was_finished && game.status == Status::Active
        };
        if reactivated {
            game::clear_password_on_reactivate(&mut state, &game_id);
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_confirm_winner(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path((game_id, claim_id)): Path<(String, String)>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let (finished, number) = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::require_kind(game, GameKind::Bingo)?;
            game::confirm_winner(game, &claim_id)?;
            (game.status == Status::Finished, game.number)
        };
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            if let Some(claim) = game.claims.iter().find(|claim| claim.id == claim_id) {
                let name =
                    player_name(game, &claim.player_id).unwrap_or_else(|| claim.player_id.clone());
                tracing::info!(
                    game = %game.id,
                    player = %claim.player_id,
                    name = %name,
                    category = %claim.category.label(),
                    "claim approved"
                );
            }
        }
        if finished {
            if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
                if let Err(err) = store::archive_game(game, &game.categories, &app.config.data_dir)
                {
                    tracing::error!(game = %game.id, error = %err, "could not archive finished game");
                }
            }
            tracing::info!(game = %game_id, number, "game finished");
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_clear_winner(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path((game_id, category)): Path<(String, String)>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let category =
        Category::from_key(&category).ok_or_else(|| ApiError::bad("Unknown category"))?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let reactivated = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::require_kind(game, GameKind::Bingo)?;
            let was_finished = game.status == Status::Finished;
            game::clear_winner(game, category)?;
            was_finished && game.status == Status::Active
        };
        if reactivated {
            game::clear_password_on_reactivate(&mut state, &game_id);
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_categories(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
    Json(categories): Json<Categories>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::require_kind(game, GameKind::Bingo)?;
            game::set_categories(game, categories)?;
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct TriviaConfigBody {
    categories: Vec<String>,
    difficulties: Vec<TriviaDifficulty>,
    #[serde(rename = "questionCount")]
    question_count: u8,
    timed: bool,
    seconds: u8,
}

pub(super) async fn admin_trivia_config(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
    Json(body): Json<TriviaConfigBody>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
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
                &app.bank(),
            )?;
        }
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            tracing::info!(
                game = %game.id,
                number = game.number,
                questions = game.trivia.config.question_count,
                timing = %trivia_timing(game),
                "trivia configuration saved"
            );
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

/// Forget every question id recorded as already asked, so the next trivia game
/// may select those questions again. The cache is global (one per trivia day,
/// not per game), so this is not game-scoped; `?game=` only selects the game
/// echoed back in the response.
pub(super) async fn admin_clear_trivia_cache(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AdminStateQuery>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        state.trivia_usage = TriviaUsage::default();
        tracing::info!("trivia question cache cleared");
        let response = Json(build_state(&app, &state, query.game.as_deref()));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

/// Recreate `<DATA_DIR>/trivia.db` from the JSON seed and swap the running
/// server onto the new bank. A failed rebuild leaves the old database in use.
pub(super) async fn admin_rebuild_trivia_db(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    {
        let state = app.state.lock_state();
        let game = state
            .games
            .iter()
            .find(|game| game.id == game_id)
            .ok_or_else(|| ApiError::not_found("Game not found"))?;
        game::require_kind(game, GameKind::Trivia)?;
    }
    let data_dir = app.config.data_dir.clone();
    let bank = tokio::task::spawn_blocking(move || trivia::rebuild(&data_dir))
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "trivia database rebuild task failed");
            ApiError::server("Could not rebuild trivia database")
        })?
        .map_err(|err| match err {
            trivia::RebuildError::MissingSeed => ApiError::bad(
                "Add trivia.json to the data directory before rebuilding: the existing database is the only copy of the current question bank",
            ),
            trivia::RebuildError::Failed(err) => {
                tracing::error!(error = %err, "could not rebuild trivia database");
                ApiError::server("Could not rebuild trivia database")
            }
        })?;
    let questions = bank.count;
    *app.bank() = bank;
    let _ = app.events.send(());
    tracing::info!(game = %game_id, questions, "trivia database rebuilt");
    let (response, write) = {
        let mut state = app.state.lock_state();
        let mut reconciled = 0;
        {
            let bank = app.bank();
            for game in &mut state.games {
                if game.kind == GameKind::Trivia
                    && !game.started
                    && bank.reconcile_config(&mut game.trivia.config)
                {
                    reconciled += 1;
                }
            }
        }
        if reconciled > 0 {
            tracing::info!(
                games = reconciled,
                "adjusted trivia setup for the rebuilt bank"
            );
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = (reconciled > 0).then(|| queue_write(&app, &state));
        (response, write)
    };
    if let Some(receiver) = write {
        await_write(receiver).await?;
    }
    Ok(response)
}

pub(super) async fn admin_reveal(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let revealed_now = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            let was_answering = game.trivia.phase == TriviaPhase::Answering;
            let timed_out = tick_trivia(game);
            trivia::reveal(game)?;
            was_answering && !timed_out
        };
        if revealed_now {
            if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
                log_trivia_question_revealed(game);
            }
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_next_question(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let (finished, number) = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            tick_trivia(game);
            let finished = trivia::next_question(game)?;
            (finished, game.number)
        };
        if finished {
            if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
                if let Err(err) = store::archive_game(game, &game.categories, &app.config.data_dir)
                {
                    tracing::error!(game = %game.id, error = %err, "could not archive finished game");
                }
            }
            tracing::info!(game = %game_id, number, "game finished");
        } else if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            log_trivia_question_started(game);
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct BuddyConfigBody {
    #[serde(rename = "questionCount")]
    question_count: u8,
    #[serde(default)]
    tags: Vec<String>,
}

pub(super) async fn admin_buddy_config(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
    Json(body): Json<BuddyConfigBody>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            buddy::set_config(
                game,
                BuddyConfig {
                    question_count: body.question_count,
                    tags: body.tags,
                },
                &app.buddy_bank(),
            )?;
        }
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            tracing::info!(
                game = %game.id,
                number = game.number,
                questions = game.buddy.config.question_count,
                tags = ?game.buddy.config.tags,
                "buddy configuration saved"
            );
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_buddy_pick_pair(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            buddy::pick_pair(game, &app.buddy_bank())?;
        }
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            if let Some(pair) = buddy::current_pair(game) {
                let id_for = |key: &String| {
                    game.players
                        .get(key)
                        .map(|player| player.id.clone())
                        .unwrap_or_else(|| key.clone())
                };
                let first = pair.players.first().map(id_for).unwrap_or_default();
                let second = pair.players.get(1).map(id_for).unwrap_or_default();
                tracing::info!(
                    game = %game.id,
                    number = game.number,
                    first = %first,
                    second = %second,
                    questions = pair.questions.len(),
                    "buddy pair picked"
                );
            }
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct BuddyGradeBody {
    question: usize,
    #[serde(rename = "playerId")]
    player_id: String,
    grade: BuddyGrade,
}

pub(super) async fn admin_buddy_grade(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
    Json(body): Json<BuddyGradeBody>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            buddy::grade(game, body.question, &body.player_id, body.grade)?;
        }
        if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            tracing::info!(
                game = %game.id,
                number = game.number,
                player = %body.player_id,
                question = body.question + 1,
                grade = ?body.grade,
                "buddy answer graded"
            );
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_buddy_next_question(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        let (finished, number) = {
            let game = game::get_game_mut(&mut state, &game_id)?;
            let finished = buddy::next_question(game)?;
            (finished, game.number)
        };
        if finished {
            if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
                if let Err(err) = store::archive_game(game, &game.categories, &app.config.data_dir)
                {
                    tracing::error!(game = %game.id, error = %err, "could not archive finished game");
                }
            }
            tracing::info!(game = %game_id, number, "game finished");
        } else if let Some(game) = state.games.iter().find(|game| game.id == game_id) {
            if let Some(pair) = buddy::current_pair(game) {
                tracing::info!(
                    game = %game.id,
                    number = game.number,
                    question = pair.current + 1,
                    total = pair.questions.len(),
                    "buddy question started"
                );
            } else {
                tracing::info!(game = %game.id, number = game.number, "buddy pair finished");
            }
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_past_games(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<PastGameView>>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let mut archives = store::load_archives(&app.config.data_dir).map_err(|err| {
        tracing::error!(error = %err, "could not read game archives");
        ApiError::server("Could not read past games")
    })?;
    archives.sort_by_key(|archived| std::cmp::Reverse(archived.archive.game.number));
    Ok(Json(
        archives
            .iter()
            .map(|archived| past_game_view(&archived.archive))
            .collect(),
    ))
}

pub(super) async fn admin_logout_player(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path((game_id, player_id)): Path<(String, String)>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::logout_player(game, &player_id)?;
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}

pub(super) async fn admin_logout_all_players(
    AxumState(app): AxumState<Arc<AppState>>,
    headers: HeaderMap,
    Path(game_id): Path<String>,
) -> Result<Json<AdminState>, ApiError> {
    auth::require_admin(&app, &headers)?;
    let (response, write) = {
        let mut state = app.state.lock_state();
        {
            let game = game::get_game_mut(&mut state, &game_id)?;
            game::logout_all_players(game)?;
        }
        let response = Json(build_state(&app, &state, Some(&game_id)));
        let write = queue_write(&app, &state);
        (response, write)
    };
    await_write(write).await?;
    Ok(response)
}
