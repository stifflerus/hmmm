//! Game files: a zip archive holding a manifest, the rules, a stylesheet and
//! assets. A folder with the same contents works too, for development.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::random::to_hex;

/// The version of the contract between engine and games.
pub const ENGINE_VERSION: u32 = 1;

/// The most a game may unpack to, so that a broken file can't fill the memory.
const MAX_SIZE: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The engine version this game was written for.
    pub hmmm: u32,
    pub name: String,
    pub version: String,
    pub players: PlayerCount,
    /// Whether `view` also draws a shared board.
    #[serde(default)]
    pub board: bool,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerCount {
    pub min: usize,
    pub max: usize,
}

/// A loaded game.
#[derive(Clone, Debug)]
pub struct Game {
    pub manifest: Manifest,
    pub rules: String,
    /// Identifies the exact contents, so a save can tell if its game changed.
    pub id: String,
    files: BTreeMap<String, Vec<u8>>,
}

impl Game {
    /// Loads a game file, or a folder laid out like one.
    pub fn load(path: &Path) -> Result<Self, String> {
        let in_path = |e: String| format!("{}: {e}", path.display());
        let files = if path.is_dir() {
            read_folder(path)
        } else {
            std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| read_zip(&bytes))
        };
        files.and_then(Self::from_files).map_err(in_path)
    }

    /// Loads a game file that is already in memory.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::from_files(read_zip(bytes)?)
    }

    fn from_files(files: BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let text = |name: &str| {
            let bytes = files.get(name).ok_or(format!("{name} is missing"))?;
            String::from_utf8(bytes.clone()).map_err(|_| format!("{name} is not UTF-8 text"))
        };
        let manifest: Manifest = serde_json::from_str(&text("manifest.json")?)
            .map_err(|e| format!("manifest.json: {e}"))?;
        if manifest.hmmm != ENGINE_VERSION {
            return Err(format!(
                "this game needs engine version {}, and this is version {ENGINE_VERSION}",
                manifest.hmmm
            ));
        }
        let PlayerCount { min, max } = manifest.players;
        if min < 1 || max < min {
            return Err(
                "manifest.json: players needs a min of at least 1 and a max no smaller".into(),
            );
        }
        let rules = text("game.js")?;

        let mut hash = Sha256::new();
        for (name, bytes) in &files {
            for part in [name.as_bytes(), bytes] {
                hash.update((part.len() as u64).to_le_bytes());
                hash.update(part);
            }
        }
        Ok(Self {
            manifest,
            rules,
            id: to_hex(&hash.finalize()),
            files,
        })
    }

    /// A file that browsers may fetch: the stylesheet or an asset.
    pub fn public_file(&self, name: &str) -> Option<&[u8]> {
        (name == "style.css" || name.starts_with("assets/"))
            .then(|| self.files.get(name).map(Vec::as_slice))
            .flatten()
    }

    /// Packs the game into the bytes of a game file. The same contents always
    /// give the same bytes.
    pub fn pack(&self) -> Result<Vec<u8>, String> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        for (name, bytes) in &self.files {
            zip.start_file(name.as_str(), options)
                .map_err(|e| e.to_string())?;
            zip.write_all(bytes).map_err(|e| e.to_string())?;
        }
        Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
    }
}

/// Whether a file belongs in a game. Anything else next to them, such as
/// TypeScript sources or notes, is left out.
fn belongs(name: &str) -> bool {
    matches!(name, "manifest.json" | "game.js" | "style.css" | "LICENSE")
        || name.starts_with("assets/")
}

fn read_zip(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "this is not a game file".to_string())?;
    let mut files = BTreeMap::new();
    let mut left = MAX_SIZE;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().to_string();
        if entry.is_dir() || !belongs(&name) {
            continue;
        }
        let mut content = Vec::new();
        entry
            .take(left + 1)
            .read_to_end(&mut content)
            .map_err(|e| format!("{name}: {e}"))?;
        left = left
            .checked_sub(content.len() as u64)
            .ok_or("the game is too big")?;
        files.insert(name, content);
    }
    Ok(files)
}

fn read_folder(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(root.join(&folder)).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let file_name = entry.file_name();
            let file_name = file_name.to_str().ok_or("a file name is not UTF-8")?;
            if file_name.starts_with('.') {
                continue;
            }
            let name = format!("{folder}{file_name}");
            let is_folder = entry.file_type().map_err(|e| e.to_string())?.is_dir();
            if is_folder && format!("{name}/").starts_with("assets/") {
                folders.push(format!("{name}/"));
            } else if !is_folder && belongs(&name) {
                let bytes = std::fs::read(entry.path()).map_err(|e| format!("{name}: {e}"))?;
                files.insert(name, bytes);
            }
        }
    }
    Ok(files)
}
