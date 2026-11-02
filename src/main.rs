mod assets;
mod auth;
mod game;
mod model;
mod routes;
mod store;

use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use model::{random_hex, Categories, State, CATEGORY_SCHEMA};

pub struct Config {
    pub player_password: String,
    pub admin_password: String,
    pub session_secret: String,
    pub tickets_per_player: usize,
    pub categories: Option<Categories>,
    pub trust_proxy: bool,
    pub cookie_secure: bool,
    pub data_dir: PathBuf,
    pub port: u16,
}

pub struct AppState {
    pub state: Mutex<State>,
    pub config: Config,
}

fn env_flag(name: &str) -> bool {
    matches!(
        env::var(name).ok().as_deref(),
        Some("true") | Some("TRUE") | Some("1")
    )
}

fn config_from_env() -> Config {
    let player_password = env::var("PLAYER_PASSWORD").unwrap_or_default();
    let admin_password = env::var("ADMIN_PASSWORD").unwrap_or_default();
    if player_password.is_empty() || admin_password.is_empty() {
        eprintln!("FATAL: PLAYER_PASSWORD and ADMIN_PASSWORD must be set");
        std::process::exit(1);
    }

    let tickets_per_player = env::var("TICKETS_PER_PLAYER")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 6);
    let port = env::var("PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(3000);
    let data_dir = PathBuf::from(env::var("DATA_DIR").unwrap_or_else(|_| "data".to_string()));

    let categories = match env::var("CATEGORIES") {
        Ok(value) if !value.trim().is_empty() => match Categories::from_csv(&value) {
            Ok(categories) => Some(categories),
            Err(err) => {
                eprintln!("FATAL: invalid CATEGORIES: {err}");
                std::process::exit(1);
            }
        },
        _ => None,
    };

    Config {
        player_password,
        admin_password,
        session_secret: String::new(),
        tickets_per_player,
        categories,
        trust_proxy: env_flag("TRUST_PROXY"),
        cookie_secure: env_flag("COOKIE_SECURE"),
        data_dir,
        port,
    }
}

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
    if let Err(err) = std::fs::create_dir_all(&config.data_dir) {
        eprintln!(
            "FATAL: could not create data directory {}: {err}",
            config.data_dir.display()
        );
        std::process::exit(1);
    }

    let mut state = store::load(&config.data_dir);
    if state.category_schema < CATEGORY_SCHEMA {
        state.categories = Categories::default();
        state.category_schema = CATEGORY_SCHEMA;
    }
    if let Some(categories) = &config.categories {
        state.categories = categories.clone();
    }
    game::recalc_status(&mut state);
    config.session_secret = resolve_secret(&mut state, &config.data_dir);
    if let Err(err) = store::save(&state, &config.data_dir) {
        eprintln!("could not persist initial state: {err}");
    }
    if state.game.started && state.game.status == model::Status::Finished {
        if let Err(err) = store::archive_game(&state.game, &state.categories, &config.data_dir) {
            eprintln!("could not archive finished game {}: {err}", state.game.id);
        }
    }

    let state = Arc::new(AppState {
        state: Mutex::new(state),
        config,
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
