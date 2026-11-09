//! HTTP-level tests: every request goes through the real router, middleware,
//! extractors and JSON contracts against a temporary data directory.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::Router;
use games::auth::LoginLimiter;
use games::model::{Categories, Game, GameKind, State, Status};
use games::routes::build_router;
use games::{trivia, AppState, Config, LockState};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

/// A syntactically valid session id reused by every request, so `games_sid` never
/// rotates and player tokens stay bound to one identity.
const SID: &str = "0123456789abcdef0123456789abcdef";
const CLIENT: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 40000);

struct Server {
    app: Router,
    state: Arc<AppState>,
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
    let writer = games::store::WriteQueue::start(dir.path().to_path_buf());
    let state = Arc::new(AppState {
        state: Mutex::new(State::new()),
        config,
        bank: Mutex::new(bank),
        login_limiter: LoginLimiter::new(),
        writer,
        events: tokio::sync::broadcast::channel(64).0,
    });
    Server {
        app: build_router(state.clone()),
        state,
        dir,
    }
}

fn request(method: &str, uri: &str, body: Option<Value>, cookies: &[&str]) -> Request<Body> {
    let mut cookie = format!("games_sid={SID}");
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

async fn next_sse_state_event(body: &mut Body) -> String {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
            .await
            .expect("SSE frame before timeout")
            .expect("SSE body has a frame")
            .expect("SSE frame is readable");
        let bytes = frame.into_data().unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes).to_string();
        if text.contains("event: state") {
            return text;
        }
    }
}

fn assert_security_headers(reply: &Reply) {
    let header = |name: &str| {
        reply
            .headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
    };
    assert!(
        header("content-security-policy").contains("default-src 'self'"),
        "missing strict CSP"
    );
    assert_eq!(header("x-content-type-options"), "nosniff");
    assert_eq!(header("referrer-policy"), "no-referrer");
    assert_eq!(header("x-frame-options"), "DENY");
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
    cookie(&reply.headers, "games_admin")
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
    cookie(&reply.headers, "games_player")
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
    assert_security_headers(&reply);

    let reply = send(&server.app, request("GET", "/", None, &[])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.content_type().starts_with("text/html"));
    assert_security_headers(&reply);

    let reply = send(&server.app, request("GET", "/app.js", None, &[])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.content_type().starts_with("text/javascript"));

    let reply = send(&server.app, request("GET", "/robots.txt", None, &[])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.content_type(), "text/plain; charset=utf-8");
    assert!(reply.text.contains("Disallow: /admin"));

    let reply = send(&server.app, request("GET", "/api/meta", None, &[])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.json["categories"]
            .as_array()
            .expect("categories")
            .len(),
        14
    );
    assert_eq!(reply.json["categories"][0]["key"], "jaldi5");
    let columns = reply.json["columns"].as_array().expect("columns");
    assert_eq!(columns.len(), 5);
    assert_eq!(columns[0], json!({ "letter": "B", "lo": 1 }));
    assert_eq!(columns[4], json!({ "letter": "O", "lo": 61 }));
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

    let flags = set_cookie(&reply.headers, "games_admin");
    assert!(flags.contains("HttpOnly"), "{flags}");
    assert!(flags.contains("SameSite=Lax"), "{flags}");
    assert!(flags.contains("Max-Age=43200"), "{flags}");

    let admin = cookie(&reply.headers, "games_admin");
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
async fn player_names_strip_control_characters_and_are_capped() {
    let server = server();
    create_bingo_game(&server).await;

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/player/login",
            Some(json!({ "password": "game-one", "username": "  Ada\nEVIL\tName  " })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let player = cookie(&reply.headers, "games_player");
    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    assert_eq!(state.json["me"]["name"], "AdaEVILName");

    let long = "x".repeat(40);
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/player/login",
            Some(json!({ "password": "game-one", "username": long })),
            &[],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let player = cookie(&reply.headers, "games_player");
    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    assert_eq!(
        state.json["me"]["name"]
            .as_str()
            .expect("name")
            .chars()
            .count(),
        24
    );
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
async fn daub_is_rejected_after_the_game_is_finished() {
    let server = server();
    let game_id = create_bingo_game(&server).await;
    let player = player_cookie(&server, "ada").await;
    admin_start(&server, &game_id).await;

    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    let ticket_id = state.json["me"]["tickets"][0]["id"]
        .as_str()
        .expect("ticket id")
        .to_string();
    {
        let mut state = server.state.state.lock_state();
        let game = state
            .games
            .iter_mut()
            .find(|game| game.id == game_id)
            .expect("test game");
        game.status = Status::Finished;
    }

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
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text);
    assert_eq!(reply.json["error"], "Game is finished");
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
    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    let claimable = state.json["me"]["claimable"].as_array().expect("claimable");
    assert!(
        claimable.iter().any(|category| category == "row1"),
        "server should mark the completed row claimable: {claimable:?}"
    );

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
    assert!(
        claims[0]["responseMs"].is_u64(),
        "claim should record a response time: {}",
        claims[0]
    );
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

fn category_remaining(state: &Value, category: &str, difficulty: &str) -> u64 {
    state["triviaCategoryCounts"]
        .as_array()
        .expect("category counts")
        .iter()
        .find(|entry| entry["name"] == json!(category))
        .expect("category counts entry")["difficulties"]
        .as_array()
        .expect("difficulty counts")
        .iter()
        .find(|row| row["difficulty"] == json!(difficulty))
        .expect("difficulty counts entry")["remaining"]
        .as_u64()
        .expect("remaining count")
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

#[tokio::test]
async fn untimed_trivia_still_records_elapsed_time() {
    let server = server();
    let admin = admin_cookie(&server).await;
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/games",
            Some(json!({ "password": "game-one", "kind": "trivia" })),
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
                "questionCount": 1,
                "timed": false,
                "seconds": 0,
            })),
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    admin_start(&server, &game_id).await;

    let player = player_cookie(&server, "ada").await;
    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    assert!(
        state.json["trivia"]["question"]["endsAt"].is_null(),
        "untimed questions must not expose an auto-reveal deadline"
    );
    let question_index = state.json["trivia"]["question"]["number"]
        .as_u64()
        .expect("question number")
        - 1;

    let bytes = std::fs::read(server.dir.path().join("state.json")).expect("state file");
    let raw: Value = serde_json::from_slice(&bytes).expect("state json");
    let answer = raw["games"]
        .as_array()
        .expect("games")
        .iter()
        .find(|game| game["id"] == json!(game_id))
        .expect("game in state")["trivia"]["questions"][question_index as usize]["answer"]
        .as_u64()
        .expect("answer index");

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/trivia/answer",
            Some(json!({ "question": question_index, "choice": answer })),
            &[&player],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);

    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{game_id}/reveal"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);

    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    let answers = state.json["trivia"]["result"]["correctAnswers"]
        .as_array()
        .expect("correct answers");
    assert_eq!(answers.len(), 1);
    assert!(answers[0]["elapsedMs"].is_u64());
}

#[tokio::test]
async fn true_false_questions_expose_two_choices_and_reject_index_two() {
    let seed = json!({
        "questions": [{
            "id": "tf-1",
            "category": "Science",
            "difficulty": "easy",
            "prompt": "The Sun is a star.",
            "choices": ["False", "True"],
            "answer": 1
        }]
    })
    .to_string();
    let server = server_with_trivia_seed(Some(&seed));
    let admin = admin_cookie(&server).await;
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/games",
            Some(json!({ "password": "game-one", "kind": "trivia" })),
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
                "questionCount": 1,
                "timed": false,
                "seconds": 0,
            })),
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    admin_start(&server, &game_id).await;

    let player = player_cookie(&server, "ada").await;
    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    assert_eq!(
        state.json["trivia"]["question"]["choices"],
        json!(["False", "True"])
    );

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/trivia/answer",
            Some(json!({ "question": 0, "choice": 2 })),
            &[&player],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.json["error"], "Invalid choice");

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/trivia/answer",
            Some(json!({ "question": 0, "choice": 0 })),
            &[&player],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);

    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{game_id}/reveal"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);

    let state = send(&server.app, request("GET", "/api/state", None, &[&player])).await;
    assert_eq!(state.json["trivia"]["result"]["counts"], json!([1, 0]));
    assert_eq!(state.json["trivia"]["result"]["correct"], 1);
    assert_eq!(state.json["trivia"]["result"]["myCorrect"], false);
}

#[tokio::test]
async fn admin_state_reports_category_counts_by_difficulty() {
    let seed = json!({
        "questions": [
            {"id":"s1","category":"Science","difficulty":"easy","prompt":"S1","choices":["a","b","c","d"],"answer":0},
            {"id":"s2","category":"Science","difficulty":"easy","prompt":"S2","choices":["a","b"],"answer":1},
            {"id":"s3","category":"Science","difficulty":"medium","prompt":"S3","choices":["a","b","c","d"],"answer":2},
            {"id":"h1","category":"History","difficulty":"easy","prompt":"H1","choices":["a","b"],"answer":0}
        ]
    })
    .to_string();
    let server = server_with_trivia_seed(Some(&seed));
    let admin = admin_cookie(&server).await;
    let state = send(
        &server.app,
        request("GET", "/api/admin/state", None, &[&admin]),
    )
    .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.text);

    let counts = state.json["triviaCategoryCounts"]
        .as_array()
        .expect("category counts");
    assert_eq!(counts.len(), 2);
    assert_eq!(counts[0]["name"], "History");
    assert_eq!(counts[1]["name"], "Science");

    let science_easy = counts[1]["difficulties"]
        .as_array()
        .expect("difficulty counts")
        .iter()
        .find(|row| row["difficulty"] == "easy")
        .expect("easy counts");
    assert_eq!(science_easy["total"], 2);
    assert_eq!(science_easy["remaining"], 2);
    let science_medium = counts[1]["difficulties"]
        .as_array()
        .expect("difficulty counts")
        .iter()
        .find(|row| row["difficulty"] == "medium")
        .expect("medium counts");
    assert_eq!(science_medium["total"], 1);
    assert_eq!(science_medium["remaining"], 1);

    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/games",
            Some(json!({ "password": "game-one", "kind": "trivia" })),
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
                "questionCount": 1,
                "timed": false,
                "seconds": 0,
            })),
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    admin_start(&server, &game_id).await;

    let state = send(
        &server.app,
        request("GET", "/api/admin/state", None, &[&admin]),
    )
    .await;
    let counts = state.json["triviaCategoryCounts"]
        .as_array()
        .expect("category counts");
    let science_easy = counts
        .iter()
        .find(|entry| entry["name"] == "Science")
        .unwrap()["difficulties"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["difficulty"] == "easy")
        .expect("easy counts");
    assert_eq!(science_easy["total"], 2);
    assert_eq!(science_easy["remaining"], 1);
}

#[tokio::test]
async fn clearing_the_trivia_cache_forgets_asked_questions() {
    let questions: Vec<Value> = (0..4)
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
    let game_id = create_trivia_game(&server, "trivia-cache", 2).await;

    assert_eq!(
        server.state.state.lock_state().trivia_usage.used.len(),
        2,
        "starting a game records its questions"
    );

    let admin = admin_cookie(&server).await;
    let state = send(
        &server.app,
        request("GET", "/api/admin/state", None, &[&admin]),
    )
    .await;
    assert_eq!(
        category_remaining(&state.json, "Science", "easy"),
        2,
        "two of the four questions were dealt"
    );

    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/trivia/clear-cache?game={game_id}"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(reply.json["selectedId"], json!(game_id));
    assert_eq!(
        category_remaining(&reply.json, "Science", "easy"),
        4,
        "clearing the cache makes the whole pool count as remaining again"
    );

    {
        let state = server.state.state.lock_state();
        assert_eq!(state.trivia_usage.day, 0);
        assert!(state.trivia_usage.used.is_empty());
    }
    let saved: Value = serde_json::from_slice(
        &std::fs::read(server.dir.path().join("state.json")).expect("state file"),
    )
    .expect("state json");
    assert_eq!(saved["trivia_usage"]["used"], json!([]));

    // The cleared pool is usable again by the next game.
    let next_game = create_trivia_game(&server, "trivia-after-clear", 2).await;
    assert_eq!(game_question_ids(&server, &next_game).len(), 2);
}

#[tokio::test]
async fn rebuilding_the_trivia_database_swaps_in_the_json_seed() {
    let before = json!({
        "questions": [{
            "id": "old-1",
            "category": "Science",
            "difficulty": "easy",
            "prompt": "Old?",
            "choices": ["a", "b", "c", "d"],
            "answer": 0,
        }]
    })
    .to_string();
    let server = server_with_trivia_seed(Some(&before));
    let admin = admin_cookie(&server).await;
    let game_id = create_trivia_game(&server, "trivia-rebuild", 1).await;

    // A lobby game configured against the old bank, left unstarted.
    let reply = send(
        &server.app,
        request(
            "POST",
            "/api/admin/games",
            Some(json!({ "password": "trivia-lobby", "kind": "trivia" })),
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let lobby_id = reply.json["selectedId"]
        .as_str()
        .expect("selected game id")
        .to_string();
    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{lobby_id}/trivia"),
            Some(json!({
                "categories": ["Science"],
                "difficulties": ["easy"],
                "questionCount": 1,
                "timed": false,
                "seconds": 0,
            })),
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);

    let after = json!({
        "questions": [
            {
                "id": "new-1",
                "category": "History",
                "difficulty": "hard",
                "prompt": "New history?",
                "choices": ["a", "b", "c", "d"],
                "answer": 1,
            },
            {
                "id": "new-2",
                "category": "Music",
                "difficulty": "medium",
                "prompt": "New music?",
                "choices": ["a", "b", "c", "d"],
                "answer": 2,
            }
        ]
    })
    .to_string();
    std::fs::write(server.dir.path().join("trivia.json"), &after).expect("rewrite seed");

    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{lobby_id}/trivia/rebuild-db"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(
        reply.json["game"]["trivia"]["config"]["categories"],
        json!(["History", "Music"]),
        "a lobby configured for the old bank follows the rebuilt bank"
    );
    assert_eq!(reply.json["game"]["trivia"]["config"]["questionCount"], 1);
    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{lobby_id}/start"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);

    let saved: Value = serde_json::from_slice(
        &std::fs::read(server.dir.path().join("state.json")).expect("state file"),
    )
    .expect("state json");
    let saved_lobby = saved["games"]
        .as_array()
        .expect("games")
        .iter()
        .find(|game| game["id"] == json!(lobby_id))
        .expect("lobby in state");
    assert_eq!(
        saved_lobby["trivia"]["config"]["categories"],
        json!(["History", "Music"]),
        "the reconciled setup is persisted"
    );

    {
        let bank = server.state.bank();
        assert_eq!(bank.count, 2);
        assert_eq!(
            bank.categories,
            ["History".to_string(), "Music".to_string()].to_vec()
        );
    }

    let state = send(
        &server.app,
        request("GET", "/api/admin/state", None, &[&admin]),
    )
    .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.text);
    assert_eq!(state.json["triviaCategories"], json!(["History", "Music"]));
    assert_eq!(state.json["triviaCategoryCounts"][0]["name"], "History");

    // A bad seed rejects the rebuild and leaves the working bank in place.
    std::fs::write(server.dir.path().join("trivia.json"), "{ not json").expect("bad seed");
    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{game_id}/trivia/rebuild-db"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(server.state.bank().count, 2);

    // Without a seed file the rebuild is refused, so the database (the only
    // copy of the current bank) is not replaced by the bundled questions.
    std::fs::remove_file(server.dir.path().join("trivia.json")).expect("remove seed");
    let reply = send(
        &server.app,
        request(
            "POST",
            &format!("/api/admin/games/{game_id}/trivia/rebuild-db"),
            None,
            &[&admin],
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.text);
    assert!(
        reply.json["error"]
            .as_str()
            .is_some_and(|message| message.contains("trivia.json")),
        "{}",
        reply.text
    );
    assert_eq!(server.state.bank().count, 2);
}

#[tokio::test]
async fn trivia_maintenance_endpoints_require_admin() {
    let server = server();
    let game_id = create_trivia_game(&server, "trivia-guard", 1).await;
    for path in [
        "/api/admin/trivia/clear-cache".to_string(),
        format!("/api/admin/games/{game_id}/trivia/rebuild-db"),
    ] {
        let reply = send(&server.app, request("POST", &path, None, &[])).await;
        assert_eq!(
            reply.status,
            StatusCode::UNAUTHORIZED,
            "{path}: {}",
            reply.text
        );
    }
    let used = server.state.state.lock_state().trivia_usage.used.len();
    assert_eq!(used, 1, "an unauthorized request must not clear the cache");
}

#[tokio::test]
async fn past_games_are_listed_by_odometer_number_not_start_time() {
    let server = server();
    let mut first = Game::new(1, GameKind::Bingo, Categories::default());
    first.id = "G-early".to_string();
    first.started = true;
    first.status = Status::Finished;
    first.started_at = 2_000;
    let mut second = Game::new(2, GameKind::Bingo, Categories::default());
    second.id = "G-late".to_string();
    second.started = true;
    second.status = Status::Finished;
    second.started_at = 1_000;
    games::store::archive_game(&first, &first.categories, server.dir.path()).unwrap();
    games::store::archive_game(&second, &second.categories, server.dir.path()).unwrap();

    let admin = admin_cookie(&server).await;
    let reply = send(
        &server.app,
        request("GET", "/api/admin/past-games", None, &[&admin]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let games = reply.json.as_array().expect("past games");
    assert_eq!(games.len(), 2);
    assert_eq!(games[0]["number"], 2);
    assert_eq!(games[0]["id"], "G-late");
    assert_eq!(games[1]["number"], 1);
    assert_eq!(games[1]["id"], "G-early");
}

#[tokio::test]
async fn sse_requires_login_and_streams_state_events() {
    let server = server();
    let reply = send(&server.app, request("GET", "/api/events", None, &[])).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

    let admin = admin_cookie(&server).await;
    let response = server
        .app
        .clone()
        .oneshot(request("GET", "/api/events", None, &[&admin]))
        .await
        .expect("infallible");
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .starts_with("text/event-stream"),
        "unexpected content type"
    );
    let mut body = response.into_body();

    let _game = create_bingo_game(&server).await;
    let frame = next_sse_state_event(&mut body).await;
    assert!(
        frame.contains("event: state"),
        "unexpected SSE frame: {frame:?}"
    );
}

#[tokio::test]
async fn sse_accepts_a_player_session() {
    let server = server();
    let _game = create_bingo_game(&server).await;
    let player = player_cookie(&server, "ada").await;
    let response = server
        .app
        .clone()
        .oneshot(request("GET", "/api/events", None, &[&player]))
        .await
        .expect("infallible");
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .starts_with("text/event-stream"),
        "unexpected content type"
    );
}
