//! Saved games. A save holds the latest state for resuming, and the seed and
//! moves from which the whole game can be replayed.

use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::random::Seed;

const FORMAT: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
pub struct Save {
    pub format: u32,
    /// The id of the exact game this was played with.
    pub game: String,
    pub game_name: String,
    pub game_version: String,
    pub seed: Seed,
    pub view_seed: Seed,
    pub screen: u64,
    pub seats: Vec<Seat>,
    pub moves: Vec<Move>,
    pub state: Box<RawValue>,
}

/// A player's place in the game. Whoever has the key controls it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Seat {
    pub id: String,
    pub name: String,
    pub key: String,
    /// The latest screen this player made an accepted move from.
    pub moved_from: u64,
}

/// A move as `update` receives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub player: String,
    pub name: String,
    pub value: String,
}

impl Save {
    pub const FORMAT: u32 = FORMAT;

    pub fn read(path: &Path) -> Result<Option<Self>, String> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let save: Self =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if save.format != FORMAT {
            return Err(format!(
                "{}: unknown save format {}",
                path.display(),
                save.format
            ));
        }
        Ok(Some(save))
    }

    /// Replaces the file in one step, so that losing power halfway leaves the
    /// previous save intact.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let mut partial = path.as_os_str().to_owned();
        partial.push(".partial");
        let write = || -> std::io::Result<()> {
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            // The save holds every hand and every seat's key.
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&partial)?;
            file.write_all(&serde_json::to_vec(self)?)?;
            file.sync_all()?;
            fs::rename(&partial, path)
        };
        write().map_err(|e| format!("could not save to {}: {e}", path.display()))
    }
}
