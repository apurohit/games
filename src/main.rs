mod assets;
mod auth;
mod game;
mod model;
mod routes;
mod store;
mod trivia;

use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use model::{random_hex, Categories, State};

pub struct Config {
    pub admin_password: String,
    pub session_secret: String,
    pub tickets_per_player: usize,
    pub categories: Option<Categories>,
    pub trust_proxy: bool,
    pub cookie_secure: bool,
    pub data_dir: PathBuf,
    pub port: u16,
    /// Held on every failed login so guessing costs wall-clock time as well as attempts.
    pub login_delay: Duration,
}

pub struct AppState {
    pub state: Mutex<State>,
    pub config: Config,
    pub bank: crate::trivia::QuestionBank,
    pub login_limiter: auth::LoginLimiter,
}

fn env_flag(name: &str) -> bool {
    matches!(
        env::var(name).ok().as_deref(),
        Some("true") | Some("TRUE") | Some("1")
    )
}

fn config_from_env() -> Config {
    let admin_password = env::var("ADMIN_PASSWORD").unwrap_or_default();
    if admin_password.is_empty() {
        eprintln!("FATAL: ADMIN_PASSWORD must be set");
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
        admin_password,
        session_secret: String::new(),
        tickets_per_player,
        categories,
        trust_proxy: env_flag("TRUST_PROXY"),
        cookie_secure: env_flag("COOKIE_SECURE"),
        data_dir,
        port,
        login_delay: Duration::from_millis(400),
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
