use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::config_directory;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlaylistStore {
    pub playlists: Vec<Playlist>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<PathBuf>,
}

impl Default for Playlist {
    fn default() -> Self {
        Self {
            name: "Nueva lista".to_string(),
            tracks: Vec::new(),
        }
    }
}

pub fn playlists_file() -> Option<PathBuf> {
    config_directory().map(|dir| dir.join("playlists.toml"))
}

pub fn load() -> PlaylistStore {
    let Some(file) = playlists_file() else {
        return PlaylistStore::default();
    };

    if !file.exists() {
        return PlaylistStore::default();
    }

    match fs::read_to_string(&file) {
        Ok(content) => toml::from_str::<PlaylistStore>(&content).unwrap_or_default(),
        Err(_) => PlaylistStore::default(),
    }
}

pub fn save(store: &PlaylistStore) -> Result<(), String> {
    let file = playlists_file()
        .ok_or_else(|| "No se pudo localizar el directorio de configuración".to_string())?;

    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("No se pudo crear {}: {err}", parent.display()))?;
    }

    let encoded = toml::to_string_pretty(store)
        .map_err(|err| format!("No se pudo serializar playlists.toml: {err}"))?;

    fs::write(&file, encoded)
        .map_err(|err| format!("No se pudo escribir {}: {err}", file.display()))
}