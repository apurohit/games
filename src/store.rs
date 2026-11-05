use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tokio::sync::{mpsc, oneshot};

use crate::model::{now_ms, Categories, Game, GameArchive, State, TriviaUsage, CATEGORY_SCHEMA};

/// Owner-only mode for the data directory and the archive directory.
const PRIVATE_DIR_MODE: u32 = 0o700;
/// Owner-only mode for `state.json` and the game archives.
const PRIVATE_FILE_MODE: u32 = 0o600;

/// Create a directory only its owner can enter, when it does not exist yet.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(PRIVATE_DIR_MODE);
    }
    builder.create(path)
}

/// Make a rename durable by syncing the directory entry on Unix. Other
/// platforms have no directory handle to sync here.
fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(PRIVATE_FILE_MODE);
    }
    options.open(path)
}

/// Tighten the permissions of state written before they were private.
///
/// `state.json` holds the session secret and every open game's password hash, so a
/// file readable by other local accounts is a credential leak. Only Unix has mode
/// bits; elsewhere this is a no-op.
pub fn harden_permissions(data_dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let archives = archives_dir(data_dir);
        let mut targets = vec![(data_dir.to_path_buf(), PRIVATE_DIR_MODE)];
        if archives.is_dir() {
            targets.push((archives.clone(), PRIVATE_DIR_MODE));
        }
        let state = data_dir.join("state.json");
        if state.is_file() {
            targets.push((state, PRIVATE_FILE_MODE));
        }
        if let Ok(entries) = fs::read_dir(&archives) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                    targets.push((path, PRIVATE_FILE_MODE));
                }
            }
        }

        for (path, mode) in targets {
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if metadata.permissions().mode() & 0o777 == mode {
                continue;
            }
            if let Err(err) = fs::set_permissions(&path, fs::Permissions::from_mode(mode)) {
                tracing::warn!(
                    path = %path.display(),
                    mode = mode,
                    error = %err,
                    "could not tighten file mode"
                );
            }
        }
    }
    #[cfg(not(unix))]
    let _ = data_dir;
}

/// On-disk shape, including the single-game fields used before multi-game rooms.
#[derive(Default, Deserialize)]
#[serde(default)]
struct RawState {
    secret: String,
    category_schema: u32,
    next_game_number: u32,
    trivia_usage: TriviaUsage,
    games: Vec<Game>,
    game: Option<Game>,
    categories: Option<Categories>,
}

fn migrate(raw: RawState) -> State {
    let mut games = raw.games;
    if games.is_empty() {
        if let Some(mut game) = raw.game {
            game.password_hash = String::new();
            game.categories = if raw.category_schema < 2 {
                Categories::default()
            } else {
                raw.categories.unwrap_or_default()
            };
            games.push(game);
        }
    }
    if raw.category_schema < 2 {
        for game in &mut games {
            game.categories = Categories::default();
        }
    }
    let max_number = games.iter().map(|game| game.number).max().unwrap_or(0);
    let next_game_number = raw
        .next_game_number
        .max(1)
        .max(max_number.saturating_add(1));
    State {
        secret: raw.secret,
        category_schema: CATEGORY_SCHEMA,
        next_game_number,
        trivia_usage: raw.trivia_usage,
        games,
    }
}

pub fn load(data_dir: &Path) -> io::Result<State> {
    let path = data_dir.join("state.json");
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<RawState>(&bytes) {
            Ok(raw) => Ok(migrate(raw)),
            Err(err) => {
                tracing::error!(path = %path.display(), error = %err, "could not parse state");
                let backup = data_dir.join(format!("state.json.corrupt-{}", now_ms()));
                if let Err(rename_err) = fs::rename(&path, &backup) {
                    tracing::error!(
                        path = %path.display(),
                        backup = %backup.display(),
                        error = %rename_err,
                        "could not move corrupt state aside"
                    );
                }
                Ok(State::new())
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(State::new()),
        Err(err) => Err(err),
    }
}

pub fn save(state: &State, data_dir: &Path) -> io::Result<()> {
    create_private_dir(data_dir)?;
    let bytes =
        serde_json::to_vec(state).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let tmp = data_dir.join("state.json.tmp");
    {
        let mut file = create_private_file(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, data_dir.join("state.json"))?;
    sync_dir(data_dir)
}

struct WriteJob {
    state: State,
    ack: oneshot::Sender<io::Result<()>>,
}

/// One background writer for `state.json`.
///
/// Handlers clone the state while they still hold the state mutex and enqueue the
/// snapshot; the queue preserves that order. The write itself runs on the blocking
/// pool, so no async worker and no state lock waits on disk.
pub struct WriteQueue {
    tx: mpsc::UnboundedSender<WriteJob>,
}

const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<WriteQueue>();
    assert_send_sync::<oneshot::Receiver<std::io::Result<()>>>();
};

impl WriteQueue {
    pub fn start(data_dir: PathBuf) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<WriteJob>();
        tokio::spawn(async move {
            while let Some(job) = rx.recv().await {
                let WriteJob { state, ack } = job;
                let dir = data_dir.clone();
                let result = tokio::task::spawn_blocking(move || save(&state, &dir))
                    .await
                    .unwrap_or_else(|err| Err(io::Error::other(err)));
                let _ = ack.send(result);
            }
        });
        WriteQueue { tx }
    }

    /// Queue a snapshot and return the acknowledgement future. Call this while
    /// holding the state lock so snapshots reach the writer in mutation order.
    pub fn enqueue(&self, state: State) -> oneshot::Receiver<io::Result<()>> {
        let (ack_tx, ack_rx) = oneshot::channel();
        if let Err(err) = self.tx.send(WriteJob { state, ack: ack_tx }) {
            let WriteJob { ack, .. } = err.0;
            let _ = ack.send(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "state writer stopped",
            )));
        }
        ack_rx
    }
}

pub fn archives_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("games")
}

fn archive_name(game_id: &str) -> String {
    let safe: String = game_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}.json")
}

pub fn is_archived(data_dir: &Path, game_id: &str) -> bool {
    archives_dir(data_dir).join(archive_name(game_id)).exists()
}

pub fn archive_game(game: &Game, categories: &Categories, data_dir: &Path) -> io::Result<()> {
    let dir = archives_dir(data_dir);
    create_private_dir(&dir)?;
    let mut archived_game = game.clone();
    archived_game.password_hash.clear();
    let archive = GameArchive {
        game: archived_game,
        categories: categories.clone(),
        archived_at: now_ms(),
    };
    let bytes = serde_json::to_vec_pretty(&archive)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let path = dir.join(archive_name(&game.id));
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = create_private_file(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, &path)?;
    sync_dir(&dir)
}

pub fn load_archives(data_dir: &Path) -> io::Result<Vec<GameArchive>> {
    let dir = archives_dir(data_dir);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };

    let mut archives = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let parsed = fs::read(&path).and_then(|bytes| {
            serde_json::from_slice::<GameArchive>(&bytes)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
        });
        match parsed {
            Ok(archive) => archives.push(archive),
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "could not read archive");
            }
        }
    }
    Ok(archives)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{random_hex, Call, Category, Claim, ClaimStatus, GameKind, CATEGORY_SCHEMA};

    #[test]
    fn store_round_trip_preserves_game_state() {
        let dir = std::env::temp_dir().join(format!("games-store-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();

        let mut state = State::new();
        let mut game = Game::new(1, GameKind::Bingo, Categories::default());
        game.called.push(Call {
            n: 42,
            at: 1_700_000_000_000,
        });
        game.claims.push(Claim {
            id: "C-12345678".to_string(),
            player_id: "P-ABCDEF12".to_string(),
            category: Category::Row1,
            at: 1_700_000_000_001,
            response_ms: Some(2_300),
            status: ClaimStatus::Pending,
            reason: None,
        });
        game.winners
            .set(Category::Row1, Some("C-12345678".to_string()));
        state.games.push(game);

        save(&state, &dir).unwrap();
        let loaded = load(&dir).expect("load state");

        assert_eq!(loaded.games.len(), 1);
        assert_eq!(loaded.games[0].id, state.games[0].id);
        assert_eq!(loaded.games[0].called.len(), 1);
        assert_eq!(loaded.games[0].called[0].n, 42);
        assert_eq!(loaded.games[0].claims.len(), 1);
        assert_eq!(
            loaded.games[0].winners.get(Category::Row1),
            state.games[0].winners.get(Category::Row1)
        );
        assert_eq!(
            loaded.games[0].categories.get(Category::Row1),
            state.games[0].categories.get(Category::Row1)
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn legacy_state_migrates_into_one_room() {
        let dir = std::env::temp_dir().join(format!("games-legacy-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();
        let legacy = serde_json::json!({
            "secret": "s",
            "category_schema": 2,
            "categories": { "jaldi5": true, "row1": false, "row2": false, "row3": false,
                "row4": false, "row5": false, "col1": false, "col2": false, "col3": false,
                "col4": false, "col5": false, "diagdown": false, "diagup": false,
                "fullhouse": false },
            "game": {
                "id": "G-1", "number": 4, "started_at": 1, "started": false,
                "status": "active", "called": [], "players": {}, "claims": [],
                "winners": {}
            }
        });
        fs::write(dir.join("state.json"), legacy.to_string()).unwrap();

        let state = load(&dir).expect("load state");
        assert_eq!(state.games.len(), 1);
        assert_eq!(state.games[0].number, 4);
        assert_eq!(state.games[0].id, "G-1");
        assert!(state.games[0].password_hash.is_empty());
        assert!(state.games[0].categories.get(Category::Jaldi5));
        assert_eq!(state.games[0].kind, GameKind::Bingo);
        assert_eq!(state.next_game_number, 5);
        assert_eq!(state.category_schema, CATEGORY_SCHEMA);

        save(&state, &dir).unwrap();
        let written = fs::read_to_string(dir.join("state.json")).unwrap();
        assert!(
            !written.contains("\"game\":{"),
            "legacy field is not reserialized"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn legacy_categories_reset_below_schema_two() {
        let dir = std::env::temp_dir().join(format!("games-legacy-schema-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();
        let legacy = serde_json::json!({
            "secret": "s",
            "category_schema": 1,
            "categories": { "jaldi5": true, "row1": false, "row2": false, "row3": false,
                "row4": false, "row5": false, "col1": false, "col2": false, "col3": false,
                "col4": false, "col5": false, "diagdown": false, "diagup": false,
                "fullhouse": false },
            "game": {
                "id": "G-1", "number": 2, "started_at": 1, "started": false,
                "status": "active", "called": [], "players": {}, "claims": [],
                "winners": {}
            }
        });
        fs::write(dir.join("state.json"), legacy.to_string()).unwrap();

        let state = load(&dir).expect("load state");
        assert!(
            !state.games[0].categories.get(Category::Jaldi5),
            "old schema resets categories"
        );
        assert!(
            state.games[0].categories.get(Category::Row1),
            "default categories apply"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn trivia_game_round_trips() {
        let dir = std::env::temp_dir().join(format!("games-trivia-store-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();

        let mut state = State::new();
        let mut game = Game::new(1, GameKind::Trivia, Categories::default());
        game.started = true;
        game.trivia.questions.push(crate::model::TriviaQuestion {
            id: "q1".to_string(),
            category: "Science".to_string(),
            difficulty: Some(crate::model::TriviaDifficulty::Easy),
            prompt: "Which planet is closest to the Sun?".to_string(),
            choices: vec![
                "Venus".to_string(),
                "Mercury".to_string(),
                "Mars".to_string(),
                "Earth".to_string(),
            ],
            answer: 1,
        });
        game.trivia.answers.push(std::collections::BTreeMap::new());
        state.games.push(game);
        state.games[0].trivia.answers[0].insert(
            "k1".to_string(),
            crate::model::TriviaAnswer { at: 42, choice: 1 },
        );
        state.games[0].trivia.phase = crate::model::TriviaPhase::Revealed;

        save(&state, &dir).unwrap();
        let loaded = load(&dir).expect("load state");
        assert_eq!(loaded.games[0].kind, GameKind::Trivia);
        assert_eq!(loaded.games[0].trivia.questions.len(), 1);
        assert_eq!(
            loaded.games[0].trivia.phase,
            crate::model::TriviaPhase::Revealed
        );
        assert_eq!(loaded.games[0].trivia.answers[0]["k1"].choice, 1);
        assert_eq!(loaded.games[0].trivia.answers[0]["k1"].at, 42);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn archive_round_trip_and_overwrite() {
        let dir = std::env::temp_dir().join(format!("games-archive-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();

        let mut state = State::new();
        let mut game = Game::new(1, GameKind::Bingo, Categories::default());
        game.id = "G-1700000000000-abcd".to_string();
        game.started = true;
        game.status = crate::model::Status::Finished;
        game.called.push(Call { n: 5, at: 1 });
        game.password_hash = "secret-hash".to_string();
        state.games.push(game);

        archive_game(&state.games[0], &state.games[0].categories, &dir).unwrap();
        assert!(is_archived(&dir, "G-1700000000000-abcd"));
        let archives = load_archives(&dir).unwrap();
        assert_eq!(archives.len(), 1);
        assert_eq!(archives[0].game.id, "G-1700000000000-abcd");
        assert_eq!(archives[0].game.status, crate::model::Status::Finished);
        assert_eq!(archives[0].game.called.len(), 1);
        assert_eq!(
            archives[0].categories.get(Category::Row1),
            state.games[0].categories.get(Category::Row1)
        );
        assert!(
            archives[0].game.password_hash.is_empty(),
            "archives must not contain password hashes"
        );

        archive_game(&state.games[0], &state.games[0].categories, &dir).unwrap();
        assert_eq!(load_archives(&dir).unwrap().len(), 1);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn state_without_trivia_usage_loads() {
        let dir = std::env::temp_dir().join(format!("games-legacy-usage-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("state.json"), r#"{"secret":"s","games":[]}"#).unwrap();

        let state = load(&dir).expect("load state");

        assert_eq!(state.secret, "s");
        assert!(state.games.is_empty());
        assert_eq!(state.trivia_usage.day, 0);
        assert!(state.trivia_usage.used.is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn state_and_archives_stay_private() {
        use std::os::unix::fs::PermissionsExt;

        let parent = std::env::temp_dir().join(format!("games-perms-test-{}", random_hex(8)));
        fs::create_dir_all(&parent).unwrap();
        let dir = parent.join("data");

        let mut state = State::new();
        let mut game = Game::new(1, GameKind::Bingo, Categories::default());
        game.id = "G-1700000000000-abcd".to_string();
        state.games.push(game);
        let game = state.games[0].clone();

        save(&state, &dir).unwrap();
        archive_game(&game, &game.categories, &dir).unwrap();

        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700, "data directory must be owner-only");
        assert_eq!(mode(&dir.join("state.json")), 0o600);
        assert_eq!(mode(&archives_dir(&dir)), 0o700);
        assert_eq!(
            mode(&archives_dir(&dir).join(archive_name(&game.id))),
            0o600
        );

        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(dir.join("state.json"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(
            archives_dir(&dir).join(archive_name(&game.id)),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();

        harden_permissions(&dir);

        assert_eq!(mode(&dir), 0o700, "existing data directory is tightened");
        assert_eq!(mode(&dir.join("state.json")), 0o600);
        assert_eq!(
            mode(&archives_dir(&dir).join(archive_name(&game.id))),
            0o600
        );

        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn missing_state_starts_empty_but_unreadable_state_is_an_error() {
        let dir = std::env::temp_dir().join(format!("games-load-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();

        let state = load(&dir).expect("missing state loads empty");
        assert!(state.games.is_empty());

        fs::create_dir(dir.join("state.json")).unwrap();
        assert!(
            load(&dir).is_err(),
            "a non-NotFound read error must not become an empty state"
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn write_queue_flushes_snapshots_in_order() {
        let parent = std::env::temp_dir().join(format!("games-writer-test-{}", random_hex(8)));
        fs::create_dir_all(&parent).unwrap();
        let dir = parent.join("data");
        let queue = WriteQueue::start(dir.clone());

        let mut first = State::new();
        first.next_game_number = 10;
        let mut second = State::new();
        second.next_game_number = 11;
        queue
            .enqueue(first)
            .await
            .expect("writer ack")
            .expect("first save");
        queue
            .enqueue(second)
            .await
            .expect("writer ack")
            .expect("second save");

        assert_eq!(load(&dir).expect("load state").next_game_number, 11);
        fs::remove_dir_all(&parent).unwrap();
    }
}
