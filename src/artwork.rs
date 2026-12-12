use std::path::{Path, PathBuf};

use crate::config::{expand_home, ArtworkConfig};

const FALLBACK_COVER_NAMES: &[&str] = &["cover", "folder"];

pub fn resolve_artwork(track_path: &Path, artwork_cfg: &ArtworkConfig) -> Option<PathBuf> {
    if !artwork_cfg.enabled {
        return None;
    }

    let stem = track_path.file_stem()?.to_str()?;
    let extensions: Vec<String> = if artwork_cfg.extensions.is_empty() {
        vec!["png".into(), "jpg".into(), "jpeg".into(), "webp".into()]
    } else {
        artwork_cfg
            .extensions
            .iter()
            .map(|e| e.trim_start_matches('.').to_lowercase())
            .collect()
    };

    // 1. Misma carpeta de la canción con el mismo nombre de archivo
    if artwork_cfg.search_in_song_directory {
        if let Some(song_dir) = track_path.parent() {
            if let Some(found) = find_by_stem(song_dir, stem, &extensions) {
                return Some(found);
            }
        }
    }

    // 2. Carpeta de portadas configurada buscando por el nombre de la canción
    if artwork_cfg.search_by_filename {
        let covers_dir = expand_home(&artwork_cfg.directory);
        if let Some(found) = find_by_stem(&covers_dir, stem, &extensions) {
            return Some(found);
        }
    }

    // 3. Respaldo genérico en la carpeta de la canción (cover.jpg / folder.png, etc.)
    if artwork_cfg.search_in_song_directory {
        if let Some(song_dir) = track_path.parent() {
            for name in FALLBACK_COVER_NAMES {
                if let Some(found) = find_by_stem(song_dir, name, &extensions) {
                    return Some(found);
                }
            }
        }
    }

    // 4. Ruta explícita en `fallback` (si no es la palabra reservada "default")
    if artwork_cfg.fallback != "default" && !artwork_cfg.fallback.trim().is_empty() {
        let fallback_path = expand_home(&artwork_cfg.fallback);
        if fallback_path.is_file() {
            return Some(fallback_path);
        }
    }

    None
}

fn find_by_stem(dir: &Path, stem: &str, extensions: &[String]) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }

    for ext in extensions {
        let candidate = dir.join(format!("{stem}.{ext}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}