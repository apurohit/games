use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bingo::model::{random_hex, State};
use bingo::{auth, config_from_env, game, model, routes, store, trivia, AppState};

fn resolve_secret(state: &mut State, data_dir: &PathBuf) -> String {
    if let Ok(secret) = env::var("SESSION_SECRET") {
        if !secret.is_empty() {
            return secret;
        }
    }
    if state.secret.is_empty() {
        state.secret = random_hex(32);
        if let Err(err) = store::save(state, data_dir) {
            eprintln!("could not save generated session secret: {err}");
        }
    }
    state.secret.clone()
}

#[tokio::main]
async fn main() {
    let mut config = config_from_env();
    if let Err(err) = store::create_private_dir(&config.data_dir) {
        eprintln!(
            "FATAL: could not create data directory {}: {err}",
            config.data_dir.display()
        );
        std::process::exit(1);
    }
    store::harden_permissions(&config.data_dir);

    let mut state = store::load(&config.data_dir);
    for game in &mut state.games {
        game::recalc_status(game);
    }
    let bank = match trivia::load(&config.data_dir) {
        Ok(bank) => bank,
        Err(err) => {
            eprintln!("FATAL: trivia bank: {err}");
            std::process::exit(1);
        }
    };
    config.session_secret = resolve_secret(&mut state, &config.data_dir);
    if let Err(err) = store::save(&state, &config.data_dir) {
        eprintln!("could not persist initial state: {err}");
    }
    for game in &state.games {
        if game.started
            && game.status == model::Status::Finished
            && !store::is_archived(&config.data_dir, &game.id)
        {
            if let Err(err) = store::archive_game(game, &game.categories, &config.data_dir) {
                eprintln!("could not archive finished game {}: {err}", game.id);
            }
        }
    }

    let state = Arc::new(AppState {
        state: Mutex::new(state),
        config,
        bank,
        login_limiter: auth::LoginLimiter::new(),
    });
    let app = routes::build_router(state.clone());

    let bind = ("0.0.0.0", state.config.port);
    let listener = match tokio::net::TcpListener::bind(bind).await {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("FATAL: could not bind {}:{}: {err}", bind.0, bind.1);
            std::process::exit(1);
        }
    };
    println!("bingo listening on 0.0.0.0:{}", state.config.port);

    if let Err(err) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    {
        eprintln!("server error: {err}");
        std::process::exit(1);
    }
}
