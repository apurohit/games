//! Games service library.
//!
//! The binary in `src/main.rs` is only argument-free startup; everything else lives
//! here so the HTTP surface can be exercised from `tests/`.

pub mod assets;
pub mod auth;
pub mod buddy;
pub mod game;
pub mod model;
pub mod routes;
pub mod store;
pub mod trivia;

use std::env;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use model::{Categories, State};

/// Lock the game state even if an earlier handler panicked while holding it.
/// A poison flag tells us a panic happened, not that the state is unusable; the
/// mutex is still the only way to reach it and every mutation is written whole.
pub trait LockState {
    fn lock_state(&self) -> MutexGuard<'_, State>;
}

impl LockState for Mutex<State> {
    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}

pub struct Config {
    pub admin_password: String,
    pub session_secret: String,
    pub tickets_per_player: usize,
    pub categories: Option<Categories>,
    pub trust_proxy: bool,
    pub cookie_secure: bool,
    pub data_dir: PathBuf,
    pub port: u16,
    /// Minutes to shift the trivia day boundary from UTC (0 = UTC, -480 = UTC-08:00).
    pub trivia_day_offset: i64,
    /// Held on every failed login so guessing costs wall-clock time as well as attempts.
    pub login_delay: Duration,
}

pub struct AppState {
    pub state: Mutex<State>,
    pub config: Config,
    pub bank: Mutex<trivia::QuestionBank>,
    pub buddy_bank: Mutex<buddy::BuddyBank>,
    pub login_limiter: auth::LoginLimiter,
    pub writer: store::WriteQueue,
    pub events: tokio::sync::broadcast::Sender<()>,
}

impl AppState {
    /// Lock the trivia bank even if an earlier handler panicked while holding it.
    /// The bank is swappable so an admin rebuild can replace it in place.
    pub fn bank(&self) -> MutexGuard<'_, trivia::QuestionBank> {
        self.bank
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Lock the buddy bank even if an earlier handler panicked while holding it.
    /// Never hold this guard while acquiring the state lock.
    pub fn buddy_bank(&self) -> MutexGuard<'_, buddy::BuddyBank> {
        self.buddy_bank
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

fn env_flag(name: &str) -> bool {
    matches!(
        env::var(name).ok().as_deref(),
        Some("true") | Some("TRUE") | Some("1")
    )
}

pub fn config_from_env() -> Config {
    let admin_password = env::var("ADMIN_PASSWORD").unwrap_or_default();
    if admin_password.is_empty() {
        tracing::error!("FATAL: ADMIN_PASSWORD must be set");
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
                tracing::error!(error = %err, "FATAL: invalid CATEGORIES");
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
        trivia_day_offset: env::var("TRIVIA_DAY_OFFSET_MINUTES")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(0)
            .clamp(-1440, 1440),
        login_delay: Duration::from_millis(400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_state_lock_is_recovered() {
        let state = Mutex::new(State::new());
        let result = std::panic::catch_unwind(|| {
            let _guard = state.lock().expect("first lock");
            panic!("simulate a handler panic");
        });
        assert!(result.is_err());
        assert!(state.is_poisoned());
        let guard = state.lock_state();
        assert!(guard.games.is_empty());
    }
}
