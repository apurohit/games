use std::env;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};

use games::model::{random_hex, State};
use games::{auth, buddy, config_from_env, game, model, routes, store, trivia, AppState};

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(std::io::stdout)
        .init();
}

fn resolve_secret(state: &mut State, data_dir: &Path) -> String {
    if let Ok(secret) = env::var("SESSION_SECRET") {
        if !secret.is_empty() {
            return secret;
        }
    }
    if state.secret.is_empty() {
        state.secret = random_hex(32);
        if let Err(err) = store::save(state, data_dir) {
            tracing::error!(error = %err, "could not save generated session secret");
        }
    }
    state.secret.clone()
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("install Ctrl+C handler");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutting down");
}

#[tokio::main]
async fn main() {
    init_tracing();
    let mut config = config_from_env();
    if let Err(err) = store::create_private_dir(&config.data_dir) {
        tracing::error!(
            dir = %config.data_dir.display(),
            error = %err,
            "FATAL: could not create data directory"
        );
        std::process::exit(1);
    }
    store::harden_permissions(&config.data_dir);

    let mut state = match store::load(&config.data_dir) {
        Ok(state) => state,
        Err(err) => {
            tracing::error!(
                dir = %config.data_dir.display(),
                error = %err,
                "FATAL: could not read state"
            );
            std::process::exit(1);
        }
    };
    for game in &mut state.games {
        game::recalc_status(game);
    }
    if let Err(err) = store::renumber_games(&mut state, &config.data_dir) {
        tracing::error!(error = %err, "could not reconcile game numbers");
    }
    let bank = match trivia::load(&config.data_dir) {
        Ok(bank) => bank,
        Err(err) => {
            tracing::error!(error = %err, "FATAL: trivia bank");
            std::process::exit(1);
        }
    };
    let buddy_bank = match buddy::load(&config.data_dir) {
        Ok(bank) => bank,
        Err(err) => {
            tracing::error!(error = %err, "FATAL: buddy question bank");
            std::process::exit(1);
        }
    };
    config.session_secret = resolve_secret(&mut state, &config.data_dir);
    if let Err(err) = store::save(&state, &config.data_dir) {
        tracing::error!(error = %err, "could not persist initial state");
    }
    for game in &state.games {
        if game.started
            && game.status == model::Status::Finished
            && !store::is_archived(&config.data_dir, &game.id)
        {
            if let Err(err) = store::archive_game(game, &game.categories, &config.data_dir) {
                tracing::error!(game = %game.id, error = %err, "could not archive finished game");
            }
        }
    }

    let writer = store::WriteQueue::start(config.data_dir.clone());
    let state = Arc::new(AppState {
        state: Mutex::new(state),
        config,
        bank: Mutex::new(bank),
        buddy_bank: Mutex::new(buddy_bank),
        login_limiter: auth::LoginLimiter::new(),
        writer,
        events: tokio::sync::broadcast::channel(64).0,
    });
    let app = routes::build_router(state.clone());

    let bind = ("0.0.0.0", state.config.port);
    let listener = match tokio::net::TcpListener::bind(bind).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(host = bind.0, port = bind.1, error = %err, "FATAL: could not bind");
            std::process::exit(1);
        }
    };
    tracing::info!(port = state.config.port, "games listening");

    if let Err(err) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    {
        tracing::error!(error = %err, "server error");
        std::process::exit(1);
    }
}
