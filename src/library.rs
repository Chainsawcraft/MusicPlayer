use std::{
    fs,
    path::{Path, PathBuf},
};

use lofty::{
    file::TaggedFileExt,
    prelude::Accessor,
    read_from_path,
};

const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "opus", "wav", "m4a", "aac", "wma",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub path: PathBuf,
    pub extension: &'static str,
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub tracks: Vec<Track>,
    pub warning: Option<String>,
}

pub fn scan_directory(root: &Path) -> ScanResult {
    if !root.exists() {
        return ScanResult {
            tracks: Vec::new(),
            warning: Some(format!(
                "El directorio '{}' no existe todavía.",
                root.display()
            )),
        };
    }

    let mut tracks = Vec::new();
    let mut skipped_errors = 0usize;

    collect_tracks(root, &mut tracks, &mut skipped_errors);

    tracks.sort_by_cached_key(|t| (t.title.to_lowercase(), t.path.clone()));

    let warning = if skipped_errors > 0 {
        Some(format!(
            "Se omitieron {} elementos sin permisos o con error de lectura.",
            skipped_errors
        ))
    } else {
        None
    };

    ScanResult { tracks, warning }
}

fn match_audio_extension(ext: &str) -> Option<&'static str> {
    for &supported in AUDIO_EXTENSIONS {
        if ext.eq_ignore_ascii_case(supported) {
            return Some(supported);
        }
    }
    None
}

fn read_track_metadata(file_path: &Path) -> (String, String, String) {
    let fallback_title = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Sin título")
        .trim()
        .to_string();

    let mut title = fallback_title;
    let mut artist = "Artista desconocido".to_string();
    let mut album = "Álbum desconocido".to_string();

    if let Ok(tagged) = read_from_path(file_path) {
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag
                .title()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                title = t;
            }
            if let Some(a) = tag
                .artist()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                artist = a;
            }
            if let Some(al) = tag
                .album()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                album = al;
            }
        }
    }

    (title, artist, album)
}

fn collect_tracks(
    dir: &Path,
    tracks: &mut Vec<Track>,
    skipped_errors: &mut usize,
) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => {
            *skipped_errors += 1;
            return;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                *skipped_errors += 1;
                continue;
            }
        };

        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => {
                *skipped_errors += 1;
                continue;
            }
        };

        if file_type.is_dir() {
            collect_tracks(&path, tracks, skipped_errors);
        } else if file_type.is_file() {
            if let Some(ext_str) = path.extension().and_then(|s| s.to_str()) {
                if let Some(ext_static) = match_audio_extension(ext_str) {
                    let (title, artist, album) = read_track_metadata(&path);

                    tracks.push(Track {
                        title,
                        artist,
                        album,
                        path,
                        extension: ext_static,
                    });
                }
            }
        }
    }
}