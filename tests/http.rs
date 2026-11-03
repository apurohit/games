//! HTTP-level tests: every request goes through the real router, middleware,
//! extractors and JSON contracts against a temporary data directory.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::Router;
use bingo::auth::LoginLimiter;
use bingo::model::{Categories, State};
use bingo::routes::build_router;
use bingo::{trivia, AppState, Config};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

/// A syntactically valid session id reused by every request, so `bingo_sid` never
/// rotates and player tokens stay bound to one identity.
const SID: &str = "0123456789abcdef0123456789abcdef";
const CLIENT: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 40000);

struct Server {
    app: Router,
    dir: TempDir,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    json: Value,
    text: String,
}

impl Reply {
    fn content_type(&self) -> String {
        self.headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string()
    }
}

fn server() -> Server {
    server_with_trivia_seed(None)
}

fn server_with_trivia_seed(seed: Option<&str>) -> Server {
    let dir = tempfile::tempdir().expect("temp dir");
    if let Some(seed) = seed {
        std::fs::write(dir.path().join("trivia.json"), seed).expect("write trivia seed");
    }
    let config = Config {
        admin_password: "admin-pass".to_string(),
        session_secret: "test-secret".to_string(),
        tickets_per_player: 2,
        categories: Some(Categories::default()),
        trust_proxy: false,
        cookie_secure: false,
        data_dir: dir.path().to_path_buf(),
        port: 0,
        trivia_day_offset: 0,
        login_delay: Duration::ZERO,
    };
    let bank = trivia::load(dir.path()).expect("bundled trivia seed");
    let state = Arc::new(AppState {
        state: Mutex::new(State::new()),
        config,
        bank,
        login_limiter: LoginLimiter::new(),
    });
    Server {
        app: build_router(state),
        dir,
    }
}

fn request(method: &str, uri: &str, body: Option<Value>, cookies: &[&str]) -> Request<Body> {
    let mut cookie = format!("bingo_sid={SID}");
    for extra in cookies {
        cookie.push_str("; ");
        cookie.push_str(extra);
    }
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie);
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let mut request = builder.body(body).expect("request builds");
    request.extensions_mut().insert(ConnectInfo(CLIENT));
    request
}

async fn send(app: &Router, request: Request<Body>) -> Reply {
    let response = app.clone().oneshot(request).await.expect("infallible");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body collects")
        .to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();
    Reply {
        status,
        headers,
        json: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        text,
    }
}

fn set_cookie(headers: &HeaderMap, name: &str) -> String {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with(&format!("{name}=")))
        .unwrap_or_else(|| panic!("missing {name} cookie"))
        .to_string()
}

fn cookie(headers: &HeaderMap, name: &str) -> String {
    let raw = set_cookie(headers, name);
    format!(
        "{name}={}",
        raw.split(';')
            .next()
            .unwrap_or_default()
            .split_once('=')
            .map(|(_, value)| value)
            .unwrap_or_default()
    )
}

async fn admin_cookie(server: &Server) -> String {
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/login",
            Some(json!({ "password": "admin-pass" })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    cookie(&reply.headers, "bingo_admin")
}

async fn create_bingo_game(server: &Server) -> String {
    let admin = admin_cookie(server).await;
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/games",
            Some(json!({ "password": "game-one" })),
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    reply.json["selectedId"]
        .as_str()
        .expect("selected game id")
        .to_string()
}

async fn player_cookie(server: &Server, name: &str) -> String {
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/player/login",
            Some(json!({ "password": "game-one", "username": name })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    cookie(&reply.headers, "bingo_player")
}

async fn admin_start(server: &Server, game_id: &str) {
    let admin = admin_cookie(server).await;
    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{game_id}/start"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
}

#[tokio::test]
async fn serves_health_and_static_assets_with_their_content_types() {
    let server = server();

    let reply = send(&server.app, request("GET", "/api/health", None, &[])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json, json!({ "ok": true }));
    assert!(reply.content_type().starts_with("application/json"));

    let reply = send(&server.app, request("GET", "/", None, &[])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.content_type().starts_with("text/html"));

    let reply = send(&server.app, request("GET", "/app.js", None, &[])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.content_type().starts_with("text/javascript"));
}

#[tokio::test]
async fn admin_login_rejects_a_wrong_password_and_sets_a_hardened_cookie() {
    let server = server();

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/login",
            Some(json!({ "password": "wrong" })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.json["error"], "Wrong password");

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/login",
            Some(json!({ "password": "admin-pass" })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json, json!({ "ok": true }));

    let flags = set_cookie(&reply.headers, "bingo_admin");
    assert!(flags.contains("HttpOnly"), "{flags}");
    assert!(flags.contains("SameSite=Lax"), "{flags}");
    assert!(flags.contains("Max-Age=43200"), "{flags}");

    let admin = cookie(&reply.headers, "bingo_admin");
    let reply = send(&server.app, request("GET", "/api/admin/state", None, &[])).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

    let reply = send(
        &server.app,
        request("GET", "/api/admin/state", None, &[&admin]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json["games"], json!([]));
    assert_eq!(reply.json["selectedId"], "");
}

#[tokio::test]
async fn player_joins_gets_a_card_and_stops_at_the_card_limit() {
    let server = server();
    let game_id = create_bingo_game(&server).await;

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/player/login",
            Some(json!({ "password": "nope", "username": "ada" })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

    let player = player_cookie(&server, "ada").await;
    let reply = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json["game"]["id"], json!(game_id));
    assert_eq!(reply.json["me"]["name"], "ada");
    assert_eq!(reply.json["me"]["maxTickets"], 2);

    let tickets = reply.json["me"]["tickets"].as_array().expect("tickets");
    assert_eq!(tickets.len(), 1);
    assert_eq!(tickets[0]["grid"][2][2], Value::Null);
    let numbers: Vec<u64> = tickets[0]["grid"]
        .as_array()
        .expect("grid")
        .iter()
        .flat_map(|row| row.as_array().expect("row"))
        .filter(|cell| !cell.is_null())
        .map(|cell| cell.as_u64().expect("number"))
        .collect();
    assert_eq!(numbers.len(), 24, "a card holds 24 numbers");

    let reply = send(
        &server.app,
        request("POST", "/api/tickets", None, &[&player]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json["me"]["tickets"].as_array().unwrap().len(), 2);

    let reply = send(
        &server.app,
        request("POST", "/api/tickets", None, &[&player]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text);
    assert_eq!(reply.json["error"], "You can have at most 2 cards");
}

#[tokio::test]
async fn daubing_requires_a_started_game_and_a_called_number() {
    let server = server();
    let game_id = create_bingo_game(&server).await;
    let player = player_cookie(&server, "ada").await;

    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    let ticket_id = state.json["me"]["tickets"][0]["id"]
        .as_str()
        .expect("ticket id")
        .to_string();
    let grid = state.json["me"]["tickets"][0]["grid"].clone();

    // Nothing is called yet, and the game is still a lobby.
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/daub",
            Some(json!({ "ticketId": ticket_id, "row": 0, "col": 0 })),
            &[&player],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.json["error"], "Game has not started");

    admin_start(&server, &game_id).await;

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/daub",
            Some(json!({ "ticketId": ticket_id, "row": 0, "col": 0 })),
            &[&player],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.json["error"], "Number has not been called");

    // Call numbers until one of them sits on this card, then daub that cell.
    let mut marked = None;
    for _ in 0..75 {
        let admin = admin_cookie(&server).await;
        let reply = send(
            &server.app,
            request(
                "POST",
                &format!("/api/admin/games/{game_id}/call"),
                None,
                &[&admin],
            ),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
        let called = reply.json["game"]["called"]
            .as_array()
            .expect("called numbers")
            .last()
            .and_then(|call| call["n"].as_u64())
            .expect("called number");

        for (r, row) in grid.as_array().expect("grid").iter().enumerate() {
            for (c, cell) in row.as_array().expect("row").iter().enumerate() {
                if cell.as_u64() == Some(called) {
                    marked = Some((r, c));
                }
            }
        }
        if marked.is_some() {
            break;
        }
    }
    let (row, col) = marked.expect("one called number lands on the card");

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/daub",
            Some(json!({ "ticketId": ticket_id, "row": row, "col": col })),
            &[&player],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let daubs = reply.json["me"]["tickets"][0]["daubs"]
        .as_array()
        .expect("daubs");
    assert_eq!(daubs.len(), 1);
    assert_eq!(daubs[0], json!([row, col]));
}

#[tokio::test]
async fn a_completed_row_can_be_claimed_and_confirmed_by_the_admin() {
    let server = server();
    let game_id = create_bingo_game(&server).await;
    let player = player_cookie(&server, "ada").await;
    admin_start(&server, &game_id).await;

    // Call every number so any cell may be daubed.
    let admin = admin_cookie(&server).await;
    for _ in 1..=75 {
        let reply = send(
            &server.app,
            request(
                "POST",
                &format!("/api/admin/games/{game_id}/call"),
                None,
                &[&admin],
            ),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    }

    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    let ticket_id = state.json["me"]["tickets"][0]["id"]
        .as_str()
        .expect("ticket id")
        .to_string();

    for col in 0..5 {
        let reply = send(
            &server.app,
            request(
                "POST",
                "/api/daub",
                Some(json!({ "ticketId": ticket_id, "row": 0, "col": col })),
                &[&player],
            ),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    }

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/claim",
            Some(json!({ "category": "row1" })),
            &[&player],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let claims = reply.json["me"]["claims"].as_array().expect("claims");
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0]["category"], "row1");
    assert_eq!(claims[0]["status"], "pending");
    let claim_id = claims[0]["id"].as_str().expect("claim id").to_string();

    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{game_id}/claims/{claim_id}/winner"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(reply.json["winners"]["row1"]["claimId"], json!(claim_id));
}

#[tokio::test]
async fn repeated_wrong_passwords_are_rate_limited() {
    let server = server();

    for attempt in 1..=10 {
        let reply = send(
            &server.app,
            request(
                "POST",
                "/api/admin/login",
                Some(json!({ "password": "wrong" })),
                &[],
            ),
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::UNAUTHORIZED,
            "attempt {attempt} should still be answered"
        );
    }

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/login",
            Some(json!({ "password": "wrong" })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    let retry_after = reply
        .headers
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .expect("Retry-After seconds");
    assert!((1..=300).contains(&retry_after), "{retry_after}");

    // The correct password is refused too while the window lasts.
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/login",
            Some(json!({ "password": "admin-pass" })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn oversized_login_bodies_are_rejected() {
    let server = server();
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/login",
            Some(json!({ "password": "x".repeat(8 * 1024) })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
}

async fn create_trivia_game(server: &Server, password: &str, count: u8) -> String {
    let admin = admin_cookie(server).await;
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/games",
            Some(json!({ "password": password, "kind": "trivia" })),
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let game_id = reply.json["selectedId"]
        .as_str()
        .expect("selected game id")
        .to_string();

    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{game_id}/trivia"),
            Some(json!({
                "categories": ["Science"],
                "difficulties": ["easy"],
                "questionCount": count,
                "timed": true,
                "seconds": 15,
            })),
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);

    admin_start(server, &game_id).await;
    game_id
}

fn game_question_ids(server: &Server, game_id: &str) -> Vec<String> {
    let bytes = std::fs::read(server.dir.path().join("state.json")).expect("state file");
    let state: Value = serde_json::from_slice(&bytes).expect("state json");
    let game = state["games"]
        .as_array()
        .expect("games")
        .iter()
        .find(|game| game["id"] == json!(game_id))
        .expect("game in state");
    game["trivia"]["questions"]
        .as_array()
        .expect("questions")
        .iter()
        .map(|question| question["id"].as_str().expect("question id").to_string())
        .collect()
}

#[tokio::test]
async fn trivia_games_do_not_repeat_questions_on_the_same_day() {
    let questions: Vec<Value> = (0..6)
        .map(|i| {
            json!({
                "id": format!("q{i}"),
                "category": "Science",
                "difficulty": "easy",
                "prompt": format!("P{i}?"),
                "choices": ["a", "b", "c", "d"],
                "answer": 0,
            })
        })
        .collect();
    let seed = json!({ "questions": questions }).to_string();
    let server = server_with_trivia_seed(Some(&seed));

    let mut sets = Vec::new();
    for n in 1..=3 {
        let game_id = create_trivia_game(&server, &format!("trivia-{n}"), 2).await;
        let ids = game_question_ids(&server, &game_id);
        assert_eq!(ids.len(), 2);
        sets.push(ids);
    }

    for first in 0..sets.len() {
        for second in (first + 1)..sets.len() {
            assert!(
                sets[first].iter().all(|id| !sets[second].contains(id)),
                "games {} and {} repeat a question",
                first + 1,
                second + 1
            );
        }
    }
    let mut union: Vec<String> = sets.iter().flatten().cloned().collect();
    union.sort();
    union.dedup();
    assert_eq!(
        union,
        ["q0", "q1", "q2", "q3", "q4", "q5"]
            .map(String::from)
            .to_vec()
    );

    // Six fresh questions are gone, so a fourth game may repeat but must still start.
    let game_id = create_trivia_game(&server, "trivia-4", 2).await;
    let ids = game_question_ids(&server, &game_id);
    assert_eq!(ids.len(), 2);
    assert!(ids.iter().all(|id| union.contains(id)));
}
