use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::model::{now_ms, Categories, Game, GameArchive, State};

pub fn load(data_dir: &Path) -> State {
    let path = data_dir.join("state.json");
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<State>(&bytes) {
            Ok(state) => state,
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
    fs::create_dir_all(data_dir)?;
    let bytes =
        serde_json::to_vec(state).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let tmp = data_dir.join("state.json.tmp");
    {
        let mut file = File::create(&tmp)?;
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

pub fn archive_game(game: &Game, categories: &Categories, data_dir: &Path) -> io::Result<()> {
    let dir = archives_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let archive = GameArchive {
        game: game.clone(),
        categories: categories.clone(),
        archived_at: now_ms(),
    };
    let bytes = serde_json::to_vec_pretty(&archive)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let path = dir.join(archive_name(&game.id));
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = File::create(&tmp)?;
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
    use crate::model::{random_hex, Call, Category, Claim, ClaimStatus};

    #[test]
    fn store_round_trip_preserves_game_state() {
        let dir = std::env::temp_dir().join(format!("bingo-store-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();

        let mut state = State::new();
        state.game.called.push(Call {
            n: 42,
            at: 1_700_000_000_000,
        });
        state.game.claims.push(Claim {
            id: "C-12345678".to_string(),
            player_id: "P-ABCDEF12".to_string(),
            category: Category::Row1,
            at: 1_700_000_000_001,
            status: ClaimStatus::Pending,
            reason: None,
        });
        state.game.winners.row1 = Some("C-12345678".to_string());

        save(&state, &dir).unwrap();
        let loaded = load(&dir);

        assert_eq!(loaded.game.id, state.game.id);
        assert_eq!(loaded.game.called.len(), 1);
        assert_eq!(loaded.game.called[0].n, 42);
        assert_eq!(loaded.game.claims.len(), 1);
        assert_eq!(loaded.game.winners.row1, state.game.winners.row1);
        assert_eq!(loaded.categories.row1, state.categories.row1);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn archive_round_trip_and_overwrite() {
        let dir = std::env::temp_dir().join(format!("bingo-archive-test-{}", random_hex(8)));
        fs::create_dir_all(&dir).unwrap();

        let mut state = State::new();
        state.game.id = "G-1700000000000-abcd".to_string();
        state.game.started = true;
        state.game.status = crate::model::Status::Finished;
        state.game.called.push(Call { n: 5, at: 1 });

        archive_game(&state.game, &state.categories, &dir).unwrap();
        let archives = load_archives(&dir).unwrap();
        assert_eq!(archives.len(), 1);
        assert_eq!(archives[0].game.id, "G-1700000000000-abcd");
        assert_eq!(archives[0].game.status, crate::model::Status::Finished);
        assert_eq!(archives[0].game.called.len(), 1);
        assert_eq!(archives[0].categories.row1, state.categories.row1);

        archive_game(&state.game, &state.categories, &dir).unwrap();
        assert_eq!(load_archives(&dir).unwrap().len(), 1);

        fs::remove_dir_all(&dir).unwrap();
    }
}
