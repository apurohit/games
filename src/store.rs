use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;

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
                eprintln!("could not set mode {mode:o} on {}: {err}", path.display());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = data_dir;
}

/// On-disk shape, including the single-game fields used before multi-game rooms.
#[derive(Deserialize)]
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

impl Default for RawState {
    fn default() -> Self {
        RawState {
            secret: String::new(),
            category_schema: 0,
            next_game_number: 0,
            trivia_usage: TriviaUsage::default(),
            games: Vec::new(),
            game: None,
            categories: None,
        }
    }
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

pub fn load(data_dir: &Path) -> State {
    let path = data_dir.join("state.json");
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<RawState>(&bytes) {
            Ok(raw) => migrate(raw),
            Err(err) => {
                eprintln!("could not parse {}: {err}", path.display());
                let backup = data_dir.join(format!("state.json.corrupt-{}", now_ms()));
                if let Err(rename_err) = fs::rename(&path, &backup) {
                    eprintln!("could not move corrupt state aside: {rename_err}");
                }
                State::new()
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => State::new(),
        Err(err) => {
            eprintln!("could not read {}: {err}", path.display());
            State::new()
        }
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
    fs::rename(&tmp, data_dir.join("state.json"))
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
    fs::rename(&tmp, &path)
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
            Err(err) => eprintln!("could not read archive {}: {err}", path.display()),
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
        let dir = std::env::temp_dir().join(format!("bingo-store-test-{}", random_hex(8)));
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
            status: ClaimStatus::Pending,
            reason: None,
        });
        game.winners.row1 = Some("C-12345678".to_string());
        state.games.push(game);

        save(&state, &dir).unwrap();
        let loaded = load(&dir);

        assert_eq!(loaded.games.len(), 1);
        assert_eq!(loaded.games[0].id, state.games[0].id);
        assert_eq!(loaded.games[0].called.len(), 1);
        assert_eq!(loaded.games[0].called[0].n, 42);
        assert_eq!(loaded.games[0].claims.len(), 1);
        assert_eq!(loaded.games[0].winners.row1, state.games[0].winners.row1);
        assert_eq!(
            loaded.games[0].categories.row1,
            state.games[0].categories.row1
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn legacy_state_migrates_into_one_room() {
        let dir = std::env::temp_dir().join(format!("bingo-legacy-test-{}", random_hex(8)));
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

        let state = load(&dir);
        assert_eq!(state.games.len(), 1);
        assert_eq!(state.games[0].number, 4);
        assert_eq!(state.games[0].id, "G-1");
        assert!(state.games[0].password_hash.is_empty());
        assert!(state.games[0].categories.jaldi5);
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
        let dir = std::env::temp_dir().join(format!("bingo-legacy-schema-test-{}", random_hex(8)));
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

        let state = load(&dir);
        assert!(
            !state.games[0].categories.jaldi5,
            "old schema resets categories"
        );
        assert!(state.games[0].categories.row1, "default categories apply");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn trivia_game_round_trips() {
        let dir = std::env::temp_dir().join(format!("bingo-trivia-store-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();

        let mut state = State::new();
        let mut game = Game::new(1, GameKind::Trivia, Categories::default());
        game.started = true;
        game.trivia.questions.push(crate::model::TriviaQuestion {
            id: "q1".to_string(),
            category: "Science".to_string(),
            difficulty: Some(crate::model::TriviaDifficulty::Easy),
            prompt: "Which planet is closest to the Sun?".to_string(),
            choices: [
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
        let loaded = load(&dir);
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
        let dir = std::env::temp_dir().join(format!("bingo-archive-test-{}", random_hex(8)));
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
        assert_eq!(archives[0].categories.row1, state.games[0].categories.row1);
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
        let dir = std::env::temp_dir().join(format!("bingo-legacy-usage-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("state.json"), r#"{"secret":"s","games":[]}"#).unwrap();

        let state = load(&dir);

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

        let parent = std::env::temp_dir().join(format!("bingo-perms-test-{}", random_hex(8)));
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
}
