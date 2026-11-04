use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::{
    password_hash::{phc::PasswordHash, PasswordHasher, PasswordVerifier},
    Argon2,
};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::model::{now_ms, random_hex};
use crate::{AppState, LockState};

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct SessionId(pub String);

/// Login attempts allowed per client address inside one [`LOGIN_WINDOW`].
pub const LOGIN_ATTEMPTS: u32 = 10;
/// How long one batch of login attempts lasts before the budget refills.
pub const LOGIN_WINDOW: Duration = Duration::from_secs(300);

struct Attempts {
    remaining: u32,
    reset_at: Instant,
}

/// Fixed-window limiter for login attempts, keyed by role and client address.
///
/// A wrong password costs one attempt; the budget refills when the window ends or
/// as soon as the same client logs in successfully.
pub struct LoginLimiter {
    attempts: u32,
    window: Duration,
    entries: Mutex<HashMap<String, Attempts>>,
}

impl LoginLimiter {
    pub fn new() -> Self {
        LoginLimiter::with_policy(LOGIN_ATTEMPTS, LOGIN_WINDOW)
    }

    pub fn with_policy(attempts: u32, window: Duration) -> Self {
        LoginLimiter {
            attempts,
            window,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// Spend one attempt, or report how many seconds until the window resets.
    pub fn check(&self, key: &str) -> Result<(), u64> {
        let now = Instant::now();
        let mut entries = self.entries.lock().unwrap_or_else(|err| err.into_inner());
        if entries.len() > 1024 {
            entries.retain(|_, entry| entry.reset_at > now);
        }
        let entry = entries.entry(key.to_string()).or_insert(Attempts {
            remaining: self.attempts,
            reset_at: now + self.window,
        });
        if entry.reset_at <= now {
            entry.remaining = self.attempts;
            entry.reset_at = now + self.window;
        }
        if entry.remaining == 0 {
            let retry_after = entry.reset_at.saturating_duration_since(now).as_secs();
            return Err(retry_after.max(1));
        }
        entry.remaining -= 1;
        Ok(())
    }

    /// Forget a key's attempts after a successful login.
    pub fn clear(&self, key: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|err| err.into_inner());
        entries.remove(key);
    }
}

impl Default for LoginLimiter {
    fn default() -> Self {
        LoginLimiter::new()
    }
}

/// Response for a client that has spent its login attempts.
pub fn too_many_attempts(retry_after: u64) -> Response {
    let mut response = ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many attempts, try again later",
    )
    .into_response();
    let value = HeaderValue::from_str(&retry_after.to_string())
        .unwrap_or_else(|_| HeaderValue::from_static("60"));
    response.headers_mut().insert(header::RETRY_AFTER, value);
    response
}

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        ApiError {
            status,
            message: message.into(),
        }
    }

    pub fn bad(message: impl Into<String>) -> Self {
        ApiError::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn unauth() -> Self {
        ApiError::new(StatusCode::UNAUTHORIZED, "Login required")
    }

    pub fn admin_unauth() -> Self {
        ApiError::new(StatusCode::UNAUTHORIZED, "Admin login required")
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        ApiError::new(StatusCode::NOT_FOUND, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        ApiError::new(StatusCode::CONFLICT, message)
    }

    pub fn server(message: impl Into<String>) -> Self {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

pub fn parse_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=') {
            if key.trim() == name {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

pub fn valid_sid(sid: &str) -> bool {
    sid.len() == 32
        && sid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn hmac_hex(secret: &str, payload: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac accepts any key");
    mac.update(payload.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub fn issue_token(secret: &str, role: &str, subject: &str, ttl_ms: u64) -> String {
    let expires = now_ms() + ttl_ms;
    let payload = format!("v1.{role}.{subject}.{expires}");
    format!("{payload}.{}", hmac_hex(secret, &payload))
}

pub fn verify_token(secret: &str, role: &str, subject: &str, token: &str) -> bool {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 5 || parts[0] != "v1" || parts[1] != role || parts[2] != subject {
        return false;
    }
    let Ok(expires) = parts[3].parse::<u64>() else {
        return false;
    };
    if expires <= now_ms() {
        return false;
    }
    let Ok(signature) = hex::decode(parts[4]) else {
        return false;
    };
    let payload = format!("{}.{}.{}.{}", parts[0], parts[1], parts[2], parts[3]);
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac accepts any key");
    mac.update(payload.as_bytes());
    mac.verify_slice(&signature).is_ok()
}

/// Verify a token and return its subject when the role matches.
pub fn token_subject(secret: &str, role: &str, token: &str) -> Option<String> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 5 || parts[0] != "v1" || parts[1] != role {
        return None;
    }
    let subject = parts[2];
    if verify_token(secret, role, subject, token) {
        Some(subject.to_string())
    } else {
        None
    }
}

pub fn hash_password(password: &str) -> String {
    hex::encode(Sha256::digest(password.as_bytes()))
}

pub fn hashes_match(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn password_matches(provided: &str, expected: &str) -> bool {
    hashes_match(&hash_password(provided), &hash_password(expected))
}

/// Hash a game password with Argon2id and a fresh random salt (PHC string).
pub fn hash_game_password(password: &str) -> String {
    Argon2::default()
        .hash_password(password.as_bytes())
        .expect("argon2 accepts 1-64 byte passwords")
        .to_string()
}

/// Verify a game password against a stored Argon2id PHC string. Legacy SHA-256
/// hashes deliberately do not match: the 2026 review replaced that format and no
/// deployment carries the old format forward.
pub fn game_password_matches(provided: &str, stored: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(stored) else {
        return false;
    };
    Argon2::default()
        .verify_password(provided.as_bytes(), &parsed)
        .is_ok()
}

pub fn identity_key(ip: &str, sid: &str) -> String {
    hex::encode(Sha256::digest(format!("{ip}|{sid}").as_bytes()))
}

pub fn client_ip(headers: &HeaderMap, addr: SocketAddr, trust_proxy: bool) -> String {
    if trust_proxy {
        if let Some(value) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = value.split(',').map(str::trim).find(|v| !v.is_empty()) {
                return first.to_string();
            }
        }
    }
    addr.ip().to_string()
}

pub fn cookie_header(name: &str, value: &str, max_age_secs: i64, secure: bool) -> HeaderValue {
    let secure_part = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{secure_part}"
    ))
    .expect("cookie value is header-safe")
}

pub fn require_player_key(
    app: &AppState,
    headers: &HeaderMap,
    sid: &str,
    ip: &str,
) -> Result<(String, String), ApiError> {
    let token = parse_cookie(headers, "games_player").ok_or_else(ApiError::unauth)?;
    let game_id =
        token_subject(&app.config.session_secret, "player", &token).ok_or_else(ApiError::unauth)?;
    let key = identity_key(ip, sid);
    let state = app.state.lock_state();
    let game = state
        .games
        .iter()
        .find(|game| game.id == game_id)
        .ok_or_else(ApiError::unauth)?;
    if !game.players.contains_key(&key) {
        return Err(ApiError::unauth());
    }
    Ok((game_id, key))
}

pub fn is_admin(app: &AppState, headers: &HeaderMap) -> bool {
    parse_cookie(headers, "games_admin")
        .map(|token| verify_token(&app.config.session_secret, "admin", "", &token))
        .unwrap_or(false)
}

pub fn require_admin(app: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    if is_admin(app, headers) {
        Ok(())
    } else {
        Err(ApiError::admin_unauth())
    }
}

pub async fn session_middleware(
    State(app): State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Response {
    let existing = parse_cookie(req.headers(), "games_sid").filter(|sid| valid_sid(sid));
    let generated = existing.is_none();
    let sid = existing.unwrap_or_else(|| random_hex(16));
    req.extensions_mut().insert(SessionId(sid.clone()));
    let mut response = next.run(req).await;
    if generated {
        response.headers_mut().append(
            header::SET_COOKIE,
            cookie_header("games_sid", &sid, 31_536_000, app.config.cookie_secure),
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_validate_and_expire() {
        let secret = "test-secret";
        let token = issue_token(secret, "player", "G-1", 60_000);
        assert!(verify_token(secret, "player", "G-1", &token));
        assert!(!verify_token(secret, "admin", "G-1", &token));
        assert!(!verify_token("other", "player", "G-1", &token));

        let expired = issue_token(secret, "player", "G-1", 0);
        assert!(!verify_token(secret, "player", "G-1", &expired));
    }

    #[test]
    fn tokens_are_bound_to_their_subject() {
        let token = issue_token("s", "player", "G-1", 60_000);
        assert!(verify_token("s", "player", "G-1", &token));
        assert!(!verify_token("s", "player", "G-2", &token));
        assert_eq!(token_subject("s", "player", &token).as_deref(), Some("G-1"));
        assert!(token_subject("s", "admin", &token).is_none());
        assert!(token_subject("s", "player", "garbage").is_none());
    }

    #[test]
    fn passwords_match_only_when_equal() {
        assert!(password_matches("hunter2", "hunter2"));
        assert!(!password_matches("hunter2", "hunter3"));
    }

    #[test]
    fn game_passwords_are_salted_and_verify() {
        let first = hash_game_password("alpha");
        let second = hash_game_password("alpha");
        assert!(first.starts_with("$argon2id$"), "{first}");
        assert_ne!(first, second, "each hash uses a fresh salt");
        assert!(game_password_matches("alpha", &first));
        assert!(!game_password_matches("beta", &first));
        assert!(!game_password_matches("alpha", "legacy-sha256-hex"));
        assert!(!game_password_matches("alpha", ""));
    }

    #[test]
    fn password_hashes_compare_in_constant_time() {
        let hash = hash_password("alpha");
        assert!(hashes_match(&hash, &hash));
        assert!(!hashes_match(&hash, &hash_password("beta")));
        assert!(!hashes_match(&hash, "short"));
    }

    #[test]
    fn sid_validation() {
        assert!(valid_sid(&random_hex(16)));
        assert!(!valid_sid("ABC"));
        assert!(!valid_sid(&"z".repeat(32)));
    }

    #[test]
    fn login_limiter_exhausts_then_resets_on_success() {
        let limiter = LoginLimiter::with_policy(2, Duration::from_secs(60));
        assert!(limiter.check("player:10.0.0.1").is_ok());
        assert!(limiter.check("player:10.0.0.1").is_ok());
        assert!(limiter.check("player:10.0.0.1").unwrap_err() >= 1);
        assert!(
            limiter.check("player:10.0.0.2").is_ok(),
            "other clients keep their own budget"
        );

        limiter.clear("player:10.0.0.1");
        assert!(limiter.check("player:10.0.0.1").is_ok());
    }

    #[test]
    fn login_limiter_refills_when_the_window_ends() {
        let limiter = LoginLimiter::with_policy(1, Duration::from_millis(20));
        assert!(limiter.check("admin:10.0.0.1").is_ok());
        assert!(limiter.check("admin:10.0.0.1").is_err());
        std::thread::sleep(Duration::from_millis(30));
        assert!(limiter.check("admin:10.0.0.1").is_ok());
    }
}
