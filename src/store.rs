use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use crate::model::{now_ms, State};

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
}
