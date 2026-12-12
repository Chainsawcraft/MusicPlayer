use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

pub mod color;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub appearance: AppearanceConfig,
    pub window: WindowConfig,
    pub library: LibraryConfig,
    pub artwork: ArtworkConfig,
    pub last_track: Option<PathBuf>,
    pub shuffle: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            general: GeneralConfig::default(),
            appearance: AppearanceConfig::default(),
            window: WindowConfig::default(),
            library: LibraryConfig::default(),
            artwork: ArtworkConfig::default(),
            last_track: None,
            shuffle: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub language: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            language: "es".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub transparent: bool,
    pub blur_enabled: bool,
    pub background_opacity: f32,
    pub panel_opacity: f32,
    pub show_top_actions: bool,
    pub colors: ThemeColors,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            transparent: true,
            blur_enabled: true,
            background_opacity: 0.82,
            panel_opacity: 0.68,
            show_top_actions: true,
            colors: ThemeColors::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeColors {
    pub background: String,
    pub panel: String,
    pub panel_hover: String,
    pub text: String,
    pub text_secondary: String,
    pub accent: String,
    pub border: String,
}

impl Default for ThemeColors {
    fn default() -> Self {
        Self {
            background: "#111216".into(),
            panel: "#1B1D23".into(),
            panel_hover: "#292B34".into(),
            text: "#E8E9ED".into(),
            text_secondary: "#999BA5".into(),
            accent: "#8B83E8".into(),
            border: "#34353B".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub width: u32,
    pub height: u32,
    pub resizable: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            width: 1100,
            height: 720,
            resizable: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryConfig {
    pub music_directory: String,
    pub scan_on_startup: bool,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            music_directory: "~/Music".into(),
            scan_on_startup: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtworkConfig {
    pub enabled: bool,
    pub directory: String,
    pub search_by_filename: bool,
    pub search_in_song_directory: bool,
    pub extensions: Vec<String>,
    pub fallback: String,
}

impl Default for ArtworkConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            directory: "~/Pictures/MusicPlayer/Covers".into(),
            search_by_filename: true,
            search_in_song_directory: true,
            extensions: vec!["png".into(), "jpg".into(), "jpeg".into(), "webp".into()],
            fallback: "default".into(),
        }
    }
}

#[derive(Debug)]
pub struct LoadResult {
    pub config: AppConfig,
    pub warning: Option<String>,
}

pub fn config_directory() -> Option<PathBuf> {
    BaseDirs::new().map(|dirs| dirs.config_dir().join("MusicPlayer"))
}

pub fn config_file() -> Option<PathBuf> {
    config_directory().map(|dir| dir.join("config.toml"))
}

pub fn load() -> LoadResult {
    let Some(file) = config_file() else {
        return LoadResult {
            config: AppConfig::default(),
            warning: Some(
                "no se pudo localizar el directorio de configuración del usuario; se usarán valores predeterminados"
                    .into(),
            ),
        };
    };

    let Some(directory) = file.parent() else {
        return LoadResult {
            config: AppConfig::default(),
            warning: Some(format!(
                "no se pudo determinar el directorio de {}",
                file.display()
            )),
        };
    };

    if let Err(error) = fs::create_dir_all(directory) {
        return LoadResult {
            config: AppConfig::default(),
            warning: Some(format!("no se pudo crear {}: {error}", directory.display())),
        };
    }

    if !file.exists() {
        let defaults = AppConfig::default();
        match toml::to_string_pretty(&defaults) {
            Ok(contents) => {
                if let Err(error) = fs::write(&file, contents) {
                    return LoadResult {
                        config: defaults,
                        warning: Some(format!("no se pudo escribir {}: {error}", file.display())),
                    };
                }
            }
            Err(error) => {
                return LoadResult {
                    config: defaults,
                    warning: Some(format!(
                        "no se pudieron serializar los valores predeterminados: {error}"
                    )),
                };
            }
        }
    }

    match fs::read_to_string(&file) {
        Ok(contents) => match toml::from_str::<AppConfig>(&contents) {
            Ok(config) => LoadResult {
                config,
                warning: None,
            },
            Err(error) => LoadResult {
                config: AppConfig::default(),
                warning: Some(format!(
                    "config.toml no es válido ({error}); se usarán valores predeterminados. El archivo original no se modificó."
                )),
            },
        },
        Err(error) => LoadResult {
            config: AppConfig::default(),
            warning: Some(format!("no se pudo leer {}: {error}", file.display())),
        },
    }
}

pub fn save(config: &AppConfig) -> Result<(), String> {
    let file = config_file()
        .ok_or_else(|| "no se pudo localizar el directorio de configuración".to_string())?;

    if let Some(directory) = file.parent() {
        fs::create_dir_all(directory)
            .map_err(|error| format!("no se pudo crear {}: {error}", directory.display()))?;
    }

    let contents = toml::to_string_pretty(config)
        .map_err(|error| format!("no se pudo serializar config.toml: {error}"))?;

    fs::write(&file, contents)
        .map_err(|error| format!("no se pudo escribir {}: {error}", file.display()))
}

/// Expande únicamente `~` y `~/...`; no interpreta variables de shell.
pub fn expand_home(value: &str) -> PathBuf {
    if value == "~" {
        if let Some(home) = BaseDirs::new() {
            return home.home_dir().to_path_buf();
        }
    } else if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = BaseDirs::new() {
            return home.home_dir().join(rest);
        }
    }
    PathBuf::from(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_include_requested_artwork_directory() {
        let config = AppConfig::default();
        assert_eq!(config.artwork.directory, "~/Pictures/MusicPlayer/Covers");
        assert!(config.appearance.transparent);
        assert!(config.appearance.show_top_actions);
    }

    #[test]
    fn toml_round_trip_works() {
        let original = AppConfig::default();
        let encoded = toml::to_string(&original).expect("serialize config");
        let decoded: AppConfig = toml::from_str(&encoded).expect("deserialize config");
        assert_eq!(decoded.window.width, original.window.width);
        assert_eq!(
            decoded.appearance.colors.accent,
            original.appearance.colors.accent
        );
    }
}