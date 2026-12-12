use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use iced::{
    mouse, time,
    widget::{
        button, canvas, column, container, image, mouse_area, row, scrollable, text,
        text_input, Space,
    },
    Alignment, Color, Element, Length, Rectangle, Renderer, Subscription, Theme,
};
use rfd::FileDialog;

use crate::{
    artwork,
    audio::AudioEngine,
    config::{self, color::ToIcedColor, expand_home, AppConfig, ThemeColors},
    discord_rpc::{self, DiscordPresenceState, DiscordRpcBridge},
    library::{self, Track},
    mpris::{MprisBridge, MprisCommand, MprisState},
    playlists::{self, Playlist, PlaylistStore},
};

static SHUFFLE_COUNTER: AtomicU64 = AtomicU64::new(1);

const SONG_ROW_HEIGHT: f32 = 58.0;
const SONG_OVERSCAN_ROWS: usize = 6;
const DEFAULT_VIEWPORT_HEIGHT: f32 = 540.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Home,
    Songs,
    Albums,
    Artists,
    Playlists,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorField {
    Background,
    Panel,
    PanelHover,
    Text,
    TextSecondary,
    Accent,
    Border,
}

pub struct App {
    config: AppConfig,
    audio: Option<AudioEngine>,
    mpris: MprisBridge,
    last_mpris_state: Option<MprisState>,
    discord: Option<DiscordRpcBridge>,
    last_discord_state: Option<DiscordPresenceState>,
    section: Section,
    tracks: Vec<Track>,
    queue: Vec<usize>,
    priority_queue: Vec<usize>,
    queue_pos: Option<usize>,
    selected_track: Option<usize>,
    current_artwork: Option<PathBuf>,
    elapsed: Duration,
    duration: Option<Duration>,
    is_paused: bool,
    shuffle: bool,
    songs_scroll_y: f32,
    songs_viewport_h: f32,
    selected_album: Option<String>,
    selected_artist: Option<String>,
    playlist_store: PlaylistStore,
    selected_playlist: Option<usize>,
    new_playlist_name: String,
    context_menu_song: Option<usize>,
    context_submenu_playlists: bool,
    status_message: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Navigate(Section),
    SongsScrolled(scrollable::Viewport),
    PickMusicFolder,
    PickArtworkFolder,
    RescanLibrary,
    SelectAndPlay(usize),
    PlayPath(PathBuf),
    TogglePlayPause,
    ToggleShuffle,
    ReshuffleQueue,
    PreviousTrack,
    NextTrack,
    SeekTo(f32),
    SelectAlbum(Option<String>),
    SelectArtist(Option<String>),
    NewPlaylistNameChanged(String),
    CreatePlaylist,
    SelectPlaylist(usize),
    DeletePlaylist(usize),
    AddTrackToPlaylist(usize, PathBuf),
    OpenSongContextMenu(usize),
    CloseContextMenu,
    ToggleContextPlaylistSubmenu,
    QueueAsNext(usize),
    ToggleTopActions,
    ToggleTransparent,
    AdjustBackgroundOpacity(f32),
    AdjustPanelOpacity(f32),
    ColorFieldChanged(ColorField, String),
    ResetDefaultColors,
    Tick,
}

impl App {
    pub fn new(config: AppConfig) -> Self {
        let (audio, audio_warning) = match AudioEngine::new() {
            Ok(engine) => (Some(engine), None),
            Err(err) => (None, Some(err)),
        };

        let mpris = MprisBridge::spawn();
        let discord_client_id = std::env::var("MUSICPLAYER_DISCORD_CLIENT_ID")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            option_env!("MUSICPLAYER_DISCORD_CLIENT_ID")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_default();
        let discord = if discord_client_id.trim().is_empty() {
            None
        } else {
            Some(DiscordRpcBridge::spawn(
                discord_client_id,
                Some("cover_default".to_string()),
            ))
        };

        let playlist_store = playlists::load();
        let selected_playlist = if playlist_store.playlists.is_empty() {
            None
        } else {
            Some(0)
        };

        let initial_shuffle = config.shuffle;

        let mut app = Self {
            config,
            audio,
            mpris,
            last_mpris_state: None,
            discord,
            last_discord_state: None,
            section: Section::Home,
            tracks: Vec::new(),
            queue: Vec::new(),
            priority_queue: Vec::new(),
            queue_pos: None,
            selected_track: None,
            current_artwork: None,
            elapsed: Duration::ZERO,
            duration: None,
            is_paused: true,
            shuffle: initial_shuffle,
            songs_scroll_y: 0.0,
            songs_viewport_h: DEFAULT_VIEWPORT_HEIGHT,
            selected_album: None,
            selected_artist: None,
            playlist_store,
            selected_playlist,
            new_playlist_name: String::new(),
            context_menu_song: None,
            context_submenu_playlists: false,
            status_message: audio_warning,
        };

        if app.config.library.scan_on_startup {
            app.refresh_library();
        }
        app.push_mpris_state();
        app.push_discord_state();

        app
    }

    pub fn subscription(&self) -> Subscription<Message> {
        time::every(Duration::from_millis(250)).map(|_| Message::Tick)
    }

    /// Libera estados y buffers asociados a la pestaña que se está abandonando.
    fn release_unused_tab_state(&mut self, leaving: Section, entering: Section) {
        if leaving == entering {
            return;
        }

        self.context_menu_song = None;
        self.context_submenu_playlists = false;

        match leaving {
            Section::Albums => {
                self.selected_album = None;
            }
            Section::Artists => {
                self.selected_artist = None;
            }
            Section::Playlists => {
                if !self.new_playlist_name.is_empty() {
                    self.new_playlist_name = String::new();
                }
            }
            Section::Songs => {
                self.songs_scroll_y = 0.0;
                self.priority_queue.shrink_to_fit();
            }
            Section::Home | Section::Settings => {}
        }
    }

    fn save_config_quiet(&mut self) {
        if let Err(err) = config::save(&self.config) {
            self.status_message = Some(err);
        }
    }

    fn persist_session(&mut self) {
        self.config.shuffle = self.shuffle;
        self.config.last_track = self
            .selected_track
            .and_then(|idx| self.tracks.get(idx))
            .map(|track| track.path.clone());

        self.save_config_quiet();
    }

    fn rebuild_queue(&mut self, keep_current: bool) {
        let count = self.tracks.len();
        self.priority_queue.retain(|&idx| idx < count);

        if count == 0 {
            self.queue = Vec::new();
            self.priority_queue = Vec::new();
            self.queue_pos = None;
            return;
        }

        let current = if keep_current {
            self.selected_track.filter(|&idx| idx < count)
        } else {
            None
        };

        let mut indices: Vec<usize> = (0..count).collect();
        if self.shuffle {
            shuffle_indices(&mut indices);
            if let Some(curr) = current {
                if let Some(pos) = indices.iter().position(|&i| i == curr) {
                    indices.swap(0, pos);
                }
                self.queue_pos = Some(0);
            } else {
                self.queue_pos = None;
            }
        } else {
            self.queue_pos = current.and_then(|curr| indices.iter().position(|&i| i == curr));
        }

        self.queue = indices;
        self.queue.shrink_to_fit();
        self.priority_queue.shrink_to_fit();
    }

    fn next_track_index(&mut self) -> Option<usize> {
        while let Some(&prio_idx) = self.priority_queue.first() {
            self.priority_queue.remove(0);
            if prio_idx < self.tracks.len() {
                if self.priority_queue.is_empty() {
                    self.priority_queue = Vec::new();
                }
                return Some(prio_idx);
            }
        }

        if self.queue.is_empty() {
            return None;
        }

        let next_pos = match self.queue_pos {
            Some(pos) if pos + 1 < self.queue.len() => pos + 1,
            _ => 0,
        };
        self.queue.get(next_pos).copied()
    }

    fn refresh_library(&mut self) {
        let target_dir = expand_home(&self.config.library.music_directory);
        let result = library::scan_directory(&target_dir);
        self.tracks = result.tracks;
        self.tracks.shrink_to_fit();
        self.context_menu_song = None;
        self.context_submenu_playlists = false;
        self.selected_album = None;
        self.selected_artist = None;
        self.songs_scroll_y = 0.0;

        if let Some(existing) = self.selected_track {
            self.selected_track = if existing < self.tracks.len() {
                Some(existing)
            } else {
                None
            };
        } else if let Some(saved_path) = &self.config.last_track {
            self.selected_track = self.tracks.iter().position(|t| &t.path == saved_path);
        }

        self.rebuild_queue(true);
        self.refresh_current_artwork();

        if result.warning.is_some() {
            self.status_message = result.warning;
        }
    }

    fn refresh_current_artwork(&mut self) {
        self.current_artwork = self
            .selected_track
            .and_then(|idx| self.tracks.get(idx))
            .and_then(|track| artwork::resolve_artwork(&track.path, &self.config.artwork));
    }

    fn play_index(&mut self, index: usize) {
        let Some(track_path) = self.tracks.get(index).map(|t| t.path.clone()) else {
            return;
        };

        self.selected_track = Some(index);
        if self.queue.len() != self.tracks.len() {
            self.rebuild_queue(true);
        }
        self.queue_pos = self.queue.iter().position(|&i| i == index);
        self.elapsed = Duration::ZERO;
        self.refresh_current_artwork();
        self.persist_session();

        if let Some(engine) = &mut self.audio {
            match engine.play_file(&track_path) {
                Ok(total) => {
                    self.duration = total;
                    self.is_paused = false;
                    self.status_message = None;
                }
                Err(err) => {
                    self.duration = None;
                    self.is_paused = true;
                    self.status_message = Some(err);
                }
            }
        } else {
            self.status_message = Some("Salida de audio no disponible en este sistema.".into());
        }

        self.push_mpris_state();
        self.push_discord_state();
    }

    fn seek_to_duration(&mut self, target: Duration) {
        let clamped_target = match self.duration {
            Some(total) if target > total => total,
            _ => target,
        };

        if let Some(engine) = &mut self.audio {
            if let Err(err) = engine.seek(clamped_target) {
                self.status_message = Some(err);
                return;
            }
        }

        self.elapsed = clamped_target;
        self.push_mpris_state();
        self.push_discord_state();
    }

    fn push_mpris_state(&mut self) {
        let current = self.selected_track.and_then(|idx| self.tracks.get(idx));
        let (track_id, title, artist, album) = match current {
            Some(t) => (
                Some(t.path.to_string_lossy().into_owned()),
                t.title.clone(),
                t.artist.clone(),
                t.album.clone(),
            ),
            None => (
                None,
                "Sin reproducción activa".to_string(),
                String::new(),
                String::new(),
            ),
        };

        let next_state = MprisState {
            track_id,
            title,
            artist,
            album,
            artwork_path: self.current_artwork.clone(),
            is_playing: !self.is_paused && current.is_some(),
            shuffle: self.shuffle,
            position_us: self.elapsed.as_micros() as i64,
            duration_us: self.duration.map(|d| d.as_micros() as i64),
        };

        if self.last_mpris_state.as_ref() != Some(&next_state) {
            self.mpris.push_state(next_state.clone());
            self.last_mpris_state = Some(next_state);
        }
    }

    fn push_discord_state(&mut self) {
        let Some(discord) = &self.discord else {
            return;
        };

        let Some(track) = self.selected_track.and_then(|idx| self.tracks.get(idx)) else {
            if self.last_discord_state.is_some() {
                discord.clear();
                self.last_discord_state = None;
            }
            return;
        };

        let next_state = DiscordPresenceState {
            title: track.title.clone(),
            artist: track.artist.clone(),
            artwork_url: discord_rpc::resolve_artwork_url(&self.current_artwork),
            is_playing: !self.is_paused,
            elapsed: self.elapsed,
            duration: self.duration,
        };

        if self.last_discord_state.as_ref() != Some(&next_state) {
            discord.push_state(next_state.clone());
            self.last_discord_state = Some(next_state);
        }
    }

    fn poll_mpris(&mut self) {
        let commands = self.mpris.poll_commands();
        for cmd in commands {
            match cmd {
                MprisCommand::PlayPause => self.update(Message::TogglePlayPause),
                MprisCommand::Next => self.update(Message::NextTrack),
                MprisCommand::Previous => self.update(Message::PreviousTrack),
                MprisCommand::SetShuffle(enabled) => {
                    if self.shuffle != enabled {
                        self.shuffle = enabled;
                        self.rebuild_queue(true);
                        self.persist_session();
                        self.push_mpris_state();
                    }
                }
                MprisCommand::SeekOffset(offset_us) => {
                    let current_us = self.elapsed.as_micros() as i128;
                    let target_us = (current_us + offset_us as i128).max(0) as u64;
                    self.seek_to_duration(Duration::from_micros(target_us));
                }
                MprisCommand::SetPosition(pos_us) => {
                    let target_us = pos_us.max(0) as u64;
                    self.seek_to_duration(Duration::from_micros(target_us));
                }
            }
        }
    }

    fn upcoming_queue(&self, limit: usize) -> Vec<usize> {
        let mut result = Vec::new();
        if limit == 0 {
            return result;
        }

        let mut seen = HashSet::new();

        for &idx in &self.priority_queue {
            if idx < self.tracks.len() && seen.insert(idx) {
                result.push(idx);
                if result.len() >= limit {
                    return result;
                }
            }
        }

        let start = self.queue_pos.map_or(0, |pos| pos.saturating_add(1));
        for &idx in self.queue.iter().skip(start) {
            if idx < self.tracks.len() && seen.insert(idx) {
                result.push(idx);
                if result.len() >= limit {
                    return result;
                }
            }
        }

        result
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Navigate(section) => {
                let prev = self.section;
                self.section = section;
                self.release_unused_tab_state(prev, section);
            }
            Message::SongsScrolled(viewport) => {
                let offset_y = viewport.absolute_offset().y.max(0.0);
                let bounds_h = viewport.bounds().height.max(SONG_ROW_HEIGHT);

                if (self.songs_scroll_y - offset_y).abs() >= 1.0
                    || (self.songs_viewport_h - bounds_h).abs() >= 1.0
                {
                    self.songs_scroll_y = offset_y;
                    self.songs_viewport_h = bounds_h;
                }
            }
            Message::PickMusicFolder => {
                let start_dir = expand_home(&self.config.library.music_directory);
                let mut dialog = FileDialog::new().set_title("Seleccionar carpeta de música");
                if start_dir.is_dir() {
                    dialog = dialog.set_directory(&start_dir);
                }

                if let Some(folder) = dialog.pick_folder() {
                    self.config.library.music_directory = folder.to_string_lossy().into_owned();
                    self.save_config_quiet();
                    self.selected_album = None;
                    self.selected_artist = None;
                    self.refresh_library();
                }
            }
            Message::PickArtworkFolder => {
                let start_dir = expand_home(&self.config.artwork.directory);
                let mut dialog = FileDialog::new().set_title("Seleccionar carpeta de carátulas");
                if start_dir.is_dir() {
                    dialog = dialog.set_directory(&start_dir);
                }

                if let Some(folder) = dialog.pick_folder() {
                    self.config.artwork.directory = folder.to_string_lossy().into_owned();
                    self.config.artwork.enabled = true;
                    self.config.artwork.search_by_filename = true;
                    self.save_config_quiet();
                    self.refresh_current_artwork();
                }
            }
            Message::RescanLibrary => {
                self.refresh_library();
            }
            Message::SelectAndPlay(index) => {
                self.context_menu_song = None;
                self.context_submenu_playlists = false;
                self.play_index(index);
            }
            Message::PlayPath(path) => {
                self.context_menu_song = None;
                self.context_submenu_playlists = false;
                if let Some(idx) = self.tracks.iter().position(|t| t.path == path) {
                    self.play_index(idx);
                }
            }
            Message::TogglePlayPause => {
                if let Some(engine) = &self.audio {
                    if engine.has_active_sink() {
                        self.is_paused = engine.toggle_pause();
                        self.push_mpris_state();
                        self.push_discord_state();
                        return;
                    }
                }

                if let Some(idx) = self.selected_track {
                    self.play_index(idx);
                } else if let Some(&first_idx) = self.queue.first() {
                    self.play_index(first_idx);
                }
            }
            Message::ToggleShuffle => {
                self.shuffle = !self.shuffle;
                self.rebuild_queue(true);
                self.persist_session();
                self.push_mpris_state();
            }
            Message::ReshuffleQueue => {
                self.shuffle = true;
                self.rebuild_queue(true);
                self.persist_session();
                self.push_mpris_state();
            }
            Message::PreviousTrack => {
                if self.queue.is_empty() {
                    return;
                }
                let prev_pos = match self.queue_pos {
                    Some(0) | None => self.queue.len() - 1,
                    Some(pos) => pos - 1,
                };
                if let Some(&track_idx) = self.queue.get(prev_pos) {
                    self.play_index(track_idx);
                }
            }
            Message::NextTrack => {
                if let Some(track_idx) = self.next_track_index() {
                    self.play_index(track_idx);
                }
            }
            Message::SeekTo(ratio) => {
                if let Some(total) = self.duration {
                    let target = total.mul_f32(ratio.clamp(0.0, 1.0));
                    self.seek_to_duration(target);
                }
            }
            Message::SelectAlbum(album) => {
                self.selected_album = album;
            }
            Message::SelectArtist(artist) => {
                self.selected_artist = artist;
            }
            Message::NewPlaylistNameChanged(name) => {
                self.new_playlist_name = name;
            }
            Message::CreatePlaylist => {
                let trimmed = self.new_playlist_name.trim();
                if trimmed.is_empty() {
                    return;
                }
                self.playlist_store.playlists.push(Playlist {
                    name: trimmed.to_string(),
                    tracks: Vec::new(),
                });
                self.selected_playlist = Some(self.playlist_store.playlists.len() - 1);
                self.new_playlist_name = String::new();
                if let Err(err) = playlists::save(&self.playlist_store) {
                    self.status_message = Some(err);
                }
            }
            Message::SelectPlaylist(idx) => {
                if idx < self.playlist_store.playlists.len() {
                    self.selected_playlist = Some(idx);
                }
            }
            Message::DeletePlaylist(idx) => {
                if idx < self.playlist_store.playlists.len() {
                    self.playlist_store.playlists.remove(idx);
                    self.playlist_store.playlists.shrink_to_fit();
                    if self.playlist_store.playlists.is_empty() {
                        self.selected_playlist = None;
                    } else if let Some(sel) = self.selected_playlist {
                        if sel >= self.playlist_store.playlists.len() {
                            self.selected_playlist = Some(self.playlist_store.playlists.len() - 1);
                        } else if sel > idx {
                            self.selected_playlist = Some(sel - 1);
                        }
                    }
                    if let Err(err) = playlists::save(&self.playlist_store) {
                        self.status_message = Some(err);
                    }
                }
            }
            Message::AddTrackToPlaylist(playlist_idx, track_path) => {
                if let Some(playlist) = self.playlist_store.playlists.get_mut(playlist_idx) {
                    if !playlist.tracks.contains(&track_path) {
                        playlist.tracks.push(track_path);
                        if let Err(err) = playlists::save(&self.playlist_store) {
                            self.status_message = Some(err);
                        }
                    }
                }
                self.context_menu_song = None;
                self.context_submenu_playlists = false;
            }
            Message::OpenSongContextMenu(idx) => {
                if self.context_menu_song == Some(idx) {
                    self.context_menu_song = None;
                    self.context_submenu_playlists = false;
                } else {
                    self.context_menu_song = Some(idx);
                    self.context_submenu_playlists = false;
                }
            }
            Message::CloseContextMenu => {
                self.context_menu_song = None;
                self.context_submenu_playlists = false;
            }
            Message::ToggleContextPlaylistSubmenu => {
                self.context_submenu_playlists = !self.context_submenu_playlists;
            }
            Message::QueueAsNext(idx) => {
                if idx < self.tracks.len() {
                    if let Some(existing_pos) = self.priority_queue.iter().position(|&i| i == idx) {
                        self.priority_queue.remove(existing_pos);
                    }
                    self.priority_queue.push(idx);
                }
                self.context_menu_song = None;
                self.context_submenu_playlists = false;
            }
            Message::ToggleTopActions => {
                self.config.appearance.show_top_actions = !self.config.appearance.show_top_actions;
                self.save_config_quiet();
            }
            Message::ToggleTransparent => {
                self.config.appearance.transparent = !self.config.appearance.transparent;
                self.save_config_quiet();
            }
            Message::AdjustBackgroundOpacity(delta) => {
                self.config.appearance.background_opacity =
                    (self.config.appearance.background_opacity + delta).clamp(0.1, 1.0);
                self.save_config_quiet();
            }
            Message::AdjustPanelOpacity(delta) => {
                self.config.appearance.panel_opacity =
                    (self.config.appearance.panel_opacity + delta).clamp(0.1, 1.0);
                self.save_config_quiet();
            }
            Message::ColorFieldChanged(field, value) => {
                match field {
                    ColorField::Background => self.config.appearance.colors.background = value,
                    ColorField::Panel => self.config.appearance.colors.panel = value,
                    ColorField::PanelHover => self.config.appearance.colors.panel_hover = value,
                    ColorField::Text => self.config.appearance.colors.text = value,
                    ColorField::TextSecondary => {
                        self.config.appearance.colors.text_secondary = value
                    }
                    ColorField::Accent => self.config.appearance.colors.accent = value,
                    ColorField::Border => self.config.appearance.colors.border = value,
                }
                self.save_config_quiet();
            }
            Message::ResetDefaultColors => {
                self.config.appearance.colors = ThemeColors::default();
                self.save_config_quiet();
            }
            Message::Tick => {
                self.poll_mpris();
                if let Some(engine) = &self.audio {
                    if engine.has_active_sink() && !self.is_paused {
                        self.elapsed = engine.elapsed();
                        if self.duration.is_none() {
                            self.duration = engine.duration();
                        }
                        if engine.is_finished() {
                            self.update(Message::NextTrack);
                        }
                    }
                }
                self.push_mpris_state();
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let colors = &self.config.appearance.colors;

        let panel_color = colors
            .panel
            .to_iced_color(self.config.appearance.panel_opacity);
        let panel_hover = colors
            .panel_hover
            .to_iced_color(self.config.appearance.panel_opacity);

        let accent = colors.accent.to_iced_color(1.0);
        let primary_text = colors.text.to_iced_color(1.0);
        let secondary_text = colors.text_secondary.to_iced_color(1.0);

        let sidebar = container(
            column![
                text("MusicPlayer").size(22).color(primary_text),
                Space::new().height(24),
                text("MENÚ").size(11).color(secondary_text),
                nav_item(
                    "⌂",
                    "Inicio",
                    self.section == Section::Home,
                    Message::Navigate(Section::Home),
                    primary_text,
                    secondary_text,
                    accent,
                    panel_hover,
                ),
                nav_item(
                    "♫",
                    "Canciones",
                    self.section == Section::Songs,
                    Message::Navigate(Section::Songs),
                    primary_text,
                    secondary_text,
                    accent,
                    panel_hover,
                ),
                nav_item(
                    "◉",
                    "Álbumes",
                    self.section == Section::Albums,
                    Message::Navigate(Section::Albums),
                    primary_text,
                    secondary_text,
                    accent,
                    panel_hover,
                ),
                nav_item(
                    "♬",
                    "Artistas",
                    self.section == Section::Artists,
                    Message::Navigate(Section::Artists),
                    primary_text,
                    secondary_text,
                    accent,
                    panel_hover,
                ),
                nav_item(
                    "≡",
                    "Listas",
                    self.section == Section::Playlists,
                    Message::Navigate(Section::Playlists),
                    primary_text,
                    secondary_text,
                    accent,
                    panel_hover,
                ),
                nav_item(
                    "⚙",
                    "Personalización",
                    self.section == Section::Settings,
                    Message::Navigate(Section::Settings),
                    primary_text,
                    secondary_text,
                    accent,
                    panel_hover,
                ),
            ]
            .spacing(8)
            .padding(18),
        )
        .width(215)
        .height(Length::Fill)
        .style(move |_theme| {
            container::Style::default()
                .background(panel_color)
                .color(primary_text)
        });

        let section_body: Element<'_, Message> = match self.section {
            Section::Home => {
                self.view_home(primary_text, secondary_text, accent, panel_color, panel_hover)
            }
            Section::Songs => {
                self.view_songs(primary_text, secondary_text, accent, panel_color, panel_hover)
            }
            Section::Albums => {
                self.view_albums(primary_text, secondary_text, accent, panel_color, panel_hover)
            }
            Section::Artists => {
                self.view_artists(primary_text, secondary_text, accent, panel_color, panel_hover)
            }
            Section::Playlists => {
                self.view_playlists(primary_text, secondary_text, accent, panel_color, panel_hover)
            }
            Section::Settings => {
                self.view_settings(primary_text, secondary_text, accent, panel_color, panel_hover)
            }
        };

        let body_container: Element<'_, Message> = if self.section == Section::Songs {
            container(section_body)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_theme| {
                    container::Style::default()
                        .background(Color::TRANSPARENT)
                        .color(primary_text)
                })
                .into()
        } else {
            container(scrollable(section_body).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_theme| {
                    container::Style::default()
                        .background(Color::TRANSPARENT)
                        .color(primary_text)
                })
                .into()
        };

        let current_track = self.selected_track.and_then(|idx| self.tracks.get(idx));
        let bar_title = current_track
            .map(|t| t.title.as_str())
            .unwrap_or("Nada se está reproduciendo");
        let bar_artist = current_track
            .map(|t| t.artist.as_str())
            .unwrap_or("Selecciona una canción para empezar");

        let play_icon = if self.is_paused { "▶" } else { "❚❚" };

        let mut header_row = row![
            column![
                text(section_heading(self.section))
                    .size(28)
                    .color(primary_text),
                text(format!("Biblioteca: {}", self.config.library.music_directory))
                    .size(12)
                    .color(secondary_text),
            ]
            .spacing(4),
            Space::new().width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if self.config.appearance.show_top_actions {
            header_row = header_row
                .push(
                    button(text("Reescanear").size(13).color(secondary_text))
                        .on_press(Message::RescanLibrary),
                )
                .push(
                    button(text("Carpeta carátulas").size(13).color(secondary_text))
                        .on_press(Message::PickArtworkFolder),
                )
                .push(
                    button(text("Añadir música").size(13).color(primary_text))
                        .on_press(Message::PickMusicFolder),
                );
        }

        let main_content = column![
            header_row,
            Space::new().height(16),
            body_container,
            Space::new().height(12),
            player_bar(
                bar_title,
                bar_artist,
                self.current_artwork.as_deref(),
                self.elapsed,
                self.duration,
                play_icon,
                self.shuffle,
                primary_text,
                secondary_text,
                accent,
                panel_color,
                panel_hover,
            ),
        ]
        .spacing(8)
        .padding(24)
        .height(Length::Fill);

        row![sidebar, main_content]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_settings(
        &self,
        primary: Color,
        secondary: Color,
        accent: Color,
        panel: Color,
        panel_hover: Color,
    ) -> Element<'_, Message> {
        let top_actions_label = if self.config.appearance.show_top_actions {
            "Ocultar botones superiores"
        } else {
            "Mostrar botones superiores"
        };
        let transparent_label = if self.config.appearance.transparent {
            "Activa"
        } else {
            "Desactivada"
        };

        let mut col = column![
            text("INTERFAZ Y BARRA SUPERIOR")
                .size(11)
                .color(secondary),
            container(
                row![
                    column![
                        text("Botones superiores (Reescanear / Carátulas / Música)")
                            .size(14)
                            .color(primary),
                        text("Oculta o muestra los tres accesos rápidos arriba a la derecha.")
                            .size(12)
                            .color(secondary),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(text(top_actions_label).size(13).color(accent))
                        .on_press(Message::ToggleTopActions),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(14)
            .width(Length::Fill)
            .style(move |_theme| container::Style::default().background(panel)),
            container(
                row![
                    column![
                        text("Transparencia").size(14).color(primary),
                        text(format!("Estado actual: {transparent_label}"))
                            .size(12)
                            .color(secondary),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(text("Alternar").size(13).color(primary))
                        .on_press(Message::ToggleTransparent),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(14)
            .width(Length::Fill)
            .style(move |_theme| container::Style::default().background(panel)),
            container(
                row![
                    text(format!(
                        "Opacidad de fondo: {:.2}",
                        self.config.appearance.background_opacity
                    ))
                    .size(14)
                    .color(primary)
                    .width(Length::Fill),
                    button(text("-0.05").size(13).color(secondary))
                        .on_press(Message::AdjustBackgroundOpacity(-0.05)),
                    button(text("+0.05").size(13).color(primary))
                        .on_press(Message::AdjustBackgroundOpacity(0.05)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(14)
            .width(Length::Fill)
            .style(move |_theme| container::Style::default().background(panel)),
            container(
                row![
                    text(format!(
                        "Opacidad de paneles: {:.2}",
                        self.config.appearance.panel_opacity
                    ))
                    .size(14)
                    .color(primary)
                    .width(Length::Fill),
                    button(text("-0.05").size(13).color(secondary))
                        .on_press(Message::AdjustPanelOpacity(-0.05)),
                    button(text("+0.05").size(13).color(primary))
                        .on_press(Message::AdjustPanelOpacity(0.05)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(14)
            .width(Length::Fill)
            .style(move |_theme| container::Style::default().background(panel)),
            Space::new().height(8),
            row![
                text("COLORES DEL TEMA (HEX)")
                    .size(11)
                    .color(secondary)
                    .width(Length::Fill),
                button(text("Restaurar por defecto").size(12).color(accent))
                    .on_press(Message::ResetDefaultColors),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .padding(18);

        let color_rows = [
            (
                "Fondo",
                ColorField::Background,
                &self.config.appearance.colors.background,
            ),
            (
                "Panel",
                ColorField::Panel,
                &self.config.appearance.colors.panel,
            ),
            (
                "Panel hover",
                ColorField::PanelHover,
                &self.config.appearance.colors.panel_hover,
            ),
            (
                "Texto",
                ColorField::Text,
                &self.config.appearance.colors.text,
            ),
            (
                "Texto secundario",
                ColorField::TextSecondary,
                &self.config.appearance.colors.text_secondary,
            ),
            (
                "Acento",
                ColorField::Accent,
                &self.config.appearance.colors.accent,
            ),
            (
                "Borde",
                ColorField::Border,
                &self.config.appearance.colors.border,
            ),
        ];

        for (label, field, current_val) in color_rows {
            let preview_color = current_val.to_iced_color(1.0);
            col = col.push(
                container(
                    row![
                        container(Space::new().width(22).height(22)).style(move |_theme| {
                            container::Style::default().background(preview_color)
                        }),
                        text(label).size(14).color(primary).width(160),
                        text_input("#RRGGBB", current_val)
                            .on_input(move |v| Message::ColorFieldChanged(field, v))
                            .width(150),
                        Space::new().width(Length::Fill),
                        text(current_val.as_str()).size(12).color(secondary),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding(10)
                .width(Length::Fill)
                .style(move |_theme| container::Style::default().background(panel_hover)),
            );
        }

        col.into()
    }

    fn view_home(
        &self,
        primary: Color,
        secondary: Color,
        accent: Color,
        _panel: Color,
        panel_hover: Color,
    ) -> Element<'_, Message> {
        let current_track = self.selected_track.and_then(|idx| self.tracks.get(idx));
        let title = current_track
            .map(|t| t.title.as_str())
            .unwrap_or("Sin reproducción activa");
        let artist = current_track
            .map(|t| t.artist.as_str())
            .unwrap_or("Elige una pista en Canciones, Álbumes, Artistas o Listas");

        let cover: Element<'_, Message> = match self.current_artwork.as_deref() {
            Some(path) => container(
                image(path)
                    .width(136)
                    .height(136)
                    .content_fit(iced::ContentFit::Cover),
            )
            .width(136)
            .height(136)
            .into(),
            None => container(text("♪").size(40).color(secondary))
                .width(136)
                .height(136)
                .center_x(136)
                .center_y(136)
                .style(move |_theme| container::Style::default().background(Color::TRANSPARENT))
                .into(),
        };

        let progress_ratio = self.progress_ratio();
        let time_label = format!(
            "{} / {}",
            format_duration(self.elapsed),
            self.duration
                .map(format_duration)
                .unwrap_or_else(|| "--:--".to_string())
        );

        let mut col = column![
            text("REPRODUCIENDO AHORA").size(11).color(secondary),
            row![
                cover,
                column![
                    text(title).size(26).color(primary),
                    text(artist).size(14).color(secondary),
                    Space::new().height(8),
                    row![
                        container(seek_progress_bar(progress_ratio, 8.0, accent, panel_hover))
                            .width(Length::Fill),
                        text(time_label).size(12).color(secondary),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                ]
                .spacing(6)
                .width(Length::Fill),
            ]
            .spacing(20)
            .align_y(Alignment::Center),
            Space::new().height(12),
            text(format!(
                "Canciones en biblioteca: {}  |  Listas guardadas: {}",
                self.tracks.len(),
                self.playlist_store.playlists.len()
            ))
            .size(13)
            .color(secondary),
        ]
        .spacing(12)
        .padding(24);

        if let Some(warning) = &self.status_message {
            col = col.push(text(warning).size(12).color(accent));
        }

        col = col.push(Space::new().height(12));
        col = col.push(text("A CONTINUACIÓN").size(11).color(secondary));

        let upcoming = self.upcoming_queue(20);
        if upcoming.is_empty() {
            col = col.push(
                text("No hay más canciones en la cola.")
                    .size(13)
                    .color(secondary),
            );
        } else {
            for track_idx in upcoming {
                if let Some(track) = self.tracks.get(track_idx) {
                    col = col.push(
                        button(
                            row![
                                text(&track.title)
                                    .size(14)
                                    .color(primary)
                                    .width(Length::Fill),
                                text(&track.artist).size(12).color(secondary),
                            ]
                            .spacing(10)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .padding(10)
                        .style(move |_theme, _status| button::Style {
                            background: Some(Color::TRANSPARENT.into()),
                            text_color: primary,
                            ..button::Style::default()
                        })
                        .on_press(Message::SelectAndPlay(track_idx)),
                    );
                }
            }
        }

        col.into()
    }

    fn view_songs(
        &self,
        primary: Color,
        secondary: Color,
        accent: Color,
        panel: Color,
        panel_hover: Color,
    ) -> Element<'_, Message> {
        let total = self.tracks.len();
        if total == 0 {
            return column![
                text("No hay canciones detectadas").size(18).color(primary),
                text("Usa 'Añadir música' o revisa tu carpeta configurada.")
                    .size(13)
                    .color(secondary),
            ]
            .spacing(8)
            .padding(24)
            .into();
        }

        let max_scroll = (total as f32 * SONG_ROW_HEIGHT - self.songs_viewport_h).max(0.0);
        let clamped_scroll_y = self.songs_scroll_y.clamp(0.0, max_scroll);

        let first_visible = (clamped_scroll_y / SONG_ROW_HEIGHT).floor() as usize;
        let visible_count = (self.songs_viewport_h / SONG_ROW_HEIGHT).ceil() as usize;

        let start = first_visible.saturating_sub(SONG_OVERSCAN_ROWS).min(total);
        let end = first_visible
            .saturating_add(visible_count)
            .saturating_add(SONG_OVERSCAN_ROWS)
            .min(total);

        let top_spacer_h = start as f32 * SONG_ROW_HEIGHT;
        let bottom_spacer_h = total.saturating_sub(end) as f32 * SONG_ROW_HEIGHT;

        let mut list = column![].padding([8, 18]).width(Length::Fill);
        let has_priority = !self.priority_queue.is_empty();

        if top_spacer_h > 0.0 {
            list = list.push(Space::new().height(top_spacer_h));
        }

        for (offset, track) in self.tracks[start..end].iter().enumerate() {
            let idx = start + offset;
            let is_selected = self.selected_track == Some(idx);
            let row_bg = if is_selected { panel_hover } else { panel };
            let title_color = if is_selected { accent } else { primary };
            let prio_pos = if has_priority {
                self.priority_queue
                    .iter()
                    .position(|&i| i == idx)
                    .map(|p| p + 1)
            } else {
                None
            };

            let mut title_row = row![text(track.title.as_str()).size(14).color(title_color)]
                .spacing(8)
                .align_y(Alignment::Center);

            if let Some(num) = prio_pos {
                title_row = title_row.push(
                    container(text(format!("#{num}")).size(11).color(accent))
                        .padding([2, 6])
                        .style(move |_theme| container::Style::default().background(panel_hover)),
                );
            }

            let row_button = button(
                column![
                    title_row,
                    text(format!("{} · {}", track.artist, track.album))
                        .size(11)
                        .color(secondary),
                ]
                .spacing(2),
            )
            .width(Length::Fill)
            .height(Length::Fixed(SONG_ROW_HEIGHT - 6.0))
            .padding([6, 10])
            .style(move |_theme, _status| button::Style {
                background: Some(row_bg.into()),
                text_color: title_color,
                ..button::Style::default()
            })
            .on_press(Message::SelectAndPlay(idx));

            let interactive_row =
                mouse_area(row_button).on_right_press(Message::OpenSongContextMenu(idx));

            let mut item_row = row![interactive_row]
                .spacing(8)
                .height(Length::Fixed(SONG_ROW_HEIGHT))
                .align_y(Alignment::Center);

            if let Some(p_idx) = self.selected_playlist {
                item_row = item_row.push(
                    button(text("+ Lista").size(12).color(primary))
                        .on_press(Message::AddTrackToPlaylist(p_idx, track.path.clone())),
                );
            }

            list = list.push(item_row);

            if self.context_menu_song == Some(idx) {
                let mut menu_col = column![
                    row![
                        text("Opciones de pista")
                            .size(12)
                            .color(secondary)
                            .width(Length::Fill),
                        button(text("✕").size(11).color(secondary))
                            .on_press(Message::CloseContextMenu),
                    ]
                    .align_y(Alignment::Center),
                    button(
                        text("Agregar como siguiente en cola")
                            .size(13)
                            .color(accent),
                    )
                    .width(Length::Fill)
                    .on_press(Message::QueueAsNext(idx)),
                    button(
                        row![
                            text("Agregar a lista")
                                .size(13)
                                .color(primary)
                                .width(Length::Fill),
                            text(if self.context_submenu_playlists {
                                "▾"
                            } else {
                                "▸"
                            })
                            .size(13)
                            .color(secondary),
                        ]
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .on_press(Message::ToggleContextPlaylistSubmenu),
                ]
                .spacing(6);

                if self.context_submenu_playlists {
                    if self.playlist_store.playlists.is_empty() {
                        menu_col = menu_col.push(
                            text("No hay listas creadas aún.")
                                .size(12)
                                .color(secondary),
                        );
                    } else {
                        for (p_idx, pl) in self.playlist_store.playlists.iter().enumerate() {
                            menu_col = menu_col.push(
                                button(
                                    text(format!("  • {}", pl.name))
                                        .size(13)
                                        .color(primary),
                                )
                                .width(Length::Fill)
                                .style(move |_theme, _status| button::Style {
                                    background: Some(panel.into()),
                                    text_color: primary,
                                    ..button::Style::default()
                                })
                                .on_press(Message::AddTrackToPlaylist(p_idx, track.path.clone())),
                            );
                        }
                    }
                }

                list = list.push(
                    container(menu_col)
                        .padding(12)
                        .width(300)
                        .style(move |_theme| {
                            container::Style::default().background(panel_hover)
                        }),
                );
            }
        }

        if bottom_spacer_h > 0.0 {
            list = list.push(Space::new().height(bottom_spacer_h));
        }

        scrollable(list)
            .width(Length::Fill)
            .height(Length::Fill)
            .on_scroll(Message::SongsScrolled)
            .into()
    }

    fn view_albums(
        &self,
        primary: Color,
        secondary: Color,
        accent: Color,
        panel: Color,
        panel_hover: Color,
    ) -> Element<'_, Message> {
        let mut grouped: BTreeMap<&str, Vec<(usize, &Track)>> = BTreeMap::new();
        for (idx, track) in self.tracks.iter().enumerate() {
            grouped
                .entry(track.album.as_str())
                .or_default()
                .push((idx, track));
        }

        if grouped.is_empty() {
            return container(
                text("No hay álbumes para mostrar.")
                    .size(15)
                    .color(secondary),
            )
            .padding(24)
            .into();
        }

        let mut col = column![].spacing(10).padding(18);
        if let Some(album_name) = self.selected_album.as_deref() {
            col = col.push(
                row![
                    button(text("← Todos los álbumes").size(12).color(primary))
                        .on_press(Message::SelectAlbum(None)),
                    text(album_name).size(18).color(accent),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );

            if let Some(items) = grouped.get(album_name) {
                for (idx, track) in items {
                    col = col.push(
                        button(
                            row![
                                text(&track.title)
                                    .size(14)
                                    .color(primary)
                                    .width(Length::Fill),
                                text(&track.artist).size(12).color(secondary),
                            ]
                            .spacing(10),
                        )
                        .width(Length::Fill)
                        .padding(10)
                        .style(move |_theme, _status| button::Style {
                            background: Some(panel.into()),
                            text_color: primary,
                            ..button::Style::default()
                        })
                        .on_press(Message::SelectAndPlay(*idx)),
                    );
                }
            }
            return col.into();
        }

        for (album, items) in grouped {
            col = col.push(
                button(
                    row![
                        text(album).size(15).color(primary).width(Length::Fill),
                        text(format!("{} pistas", items.len()))
                            .size(12)
                            .color(secondary),
                    ]
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding(12)
                .style(move |_theme, _status| button::Style {
                    background: Some(panel_hover.into()),
                    text_color: primary,
                    ..button::Style::default()
                })
                .on_press(Message::SelectAlbum(Some(album.to_string()))),
            );
        }

        col.into()
    }

    fn view_artists(
        &self,
        primary: Color,
        secondary: Color,
        accent: Color,
        panel: Color,
        panel_hover: Color,
    ) -> Element<'_, Message> {
        let mut grouped: BTreeMap<&str, Vec<(usize, &Track)>> = BTreeMap::new();
        for (idx, track) in self.tracks.iter().enumerate() {
            grouped
                .entry(track.artist.as_str())
                .or_default()
                .push((idx, track));
        }

        if grouped.is_empty() {
            return container(
                text("No hay artistas para mostrar.")
                    .size(15)
                    .color(secondary),
            )
            .padding(24)
            .into();
        }

        let mut col = column![].spacing(10).padding(18);
        if let Some(artist_name) = self.selected_artist.as_deref() {
            col = col.push(
                row![
                    button(text("← Todos los artistas").size(12).color(primary))
                        .on_press(Message::SelectArtist(None)),
                    text(artist_name).size(18).color(accent),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );

            if let Some(items) = grouped.get(artist_name) {
                for (idx, track) in items {
                    col = col.push(
                        button(
                            row![
                                text(&track.title)
                                    .size(14)
                                    .color(primary)
                                    .width(Length::Fill),
                                text(&track.album).size(12).color(secondary),
                            ]
                            .spacing(10),
                        )
                        .width(Length::Fill)
                        .padding(10)
                        .style(move |_theme, _status| button::Style {
                            background: Some(panel.into()),
                            text_color: primary,
                            ..button::Style::default()
                        })
                        .on_press(Message::SelectAndPlay(*idx)),
                    );
                }
            }
            return col.into();
        }

        for (artist, items) in grouped {
            let distinct_albums: HashSet<&str> = items.iter().map(|(_, t)| t.album.as_str()).collect();
            col = col.push(
                button(
                    row![
                        text(artist).size(15).color(primary).width(Length::Fill),
                        text(format!(
                            "{} álbumes · {} pistas",
                            distinct_albums.len(),
                            items.len()
                        ))
                        .size(12)
                        .color(secondary),
                    ]
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding(12)
                .style(move |_theme, _status| button::Style {
                    background: Some(panel_hover.into()),
                    text_color: primary,
                    ..button::Style::default()
                })
                .on_press(Message::SelectArtist(Some(artist.to_string()))),
            );
        }

        col.into()
    }

    fn view_playlists(
        &self,
        primary: Color,
        secondary: Color,
        accent: Color,
        panel: Color,
        panel_hover: Color,
    ) -> Element<'_, Message> {
        let mut col = column![
            text("Guardadas en playlists.toml").size(12).color(secondary),
            row![
                text_input("Nombre de nueva lista...", &self.new_playlist_name)
                    .on_input(Message::NewPlaylistNameChanged)
                    .on_submit(Message::CreatePlaylist)
                    .width(Length::Fill),
                button(text("Crear lista").size(13).color(primary))
                    .on_press(Message::CreatePlaylist),
            ]
            .spacing(10),
        ]
        .spacing(12)
        .padding(18);

        if self.playlist_store.playlists.is_empty() {
            col = col.push(
                text("Aún no tienes listas. Crea una arriba y agrega pistas desde Canciones.")
                    .size(13)
                    .color(secondary),
            );
            return col.into();
        }

        let mut tabs = row![].spacing(8);
        for (idx, pl) in self.playlist_store.playlists.iter().enumerate() {
            let active = self.selected_playlist == Some(idx);
            let bg = if active { panel_hover } else { panel };
            let fg = if active { accent } else { primary };
            tabs = tabs.push(
                button(
                    text(format!("{} ({})", pl.name, pl.tracks.len()))
                        .size(13)
                        .color(fg),
                )
                .style(move |_theme, _status| button::Style {
                    background: Some(bg.into()),
                    text_color: fg,
                    ..button::Style::default()
                })
                .on_press(Message::SelectPlaylist(idx)),
            );
        }
        col = col.push(tabs);

        if let Some(p_idx) = self.selected_playlist {
            if let Some(playlist) = self.playlist_store.playlists.get(p_idx) {
                col = col.push(
                    row![
                        text(format!("Lista seleccionada: {}", playlist.name))
                            .size(14)
                            .color(accent)
                            .width(Length::Fill),
                        button(text("Borrar lista").size(12).color(primary))
                            .on_press(Message::DeletePlaylist(p_idx)),
                    ]
                    .align_y(Alignment::Center),
                );

                if playlist.tracks.is_empty() {
                    col = col.push(
                        text("Esta lista está vacía. Haz clic derecho en una canción para agregarla aquí.")
                            .size(13)
                            .color(secondary),
                    );
                } else {
                    for track_path in &playlist.tracks {
                        let label = track_path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Pista");
                        col = col.push(
                            button(text(label).size(14).color(primary))
                                .width(Length::Fill)
                                .padding(10)
                                .style(move |_theme, _status| button::Style {
                                    background: Some(panel.into()),
                                    text_color: primary,
                                    ..button::Style::default()
                                })
                                .on_press(Message::PlayPath(track_path.clone())),
                        );
                    }
                }
            }
        }

        col.into()
    }

    fn progress_ratio(&self) -> f32 {
        match self.duration {
            Some(total) if !total.is_zero() => {
                (self.elapsed.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }
}

struct SeekBarProgram {
    ratio: f32,
    height: f32,
    accent: Color,
    track_bg: Color,
    dragging: bool,
}

impl canvas::Program<Message> for SeekBarProgram {
    type State = bool;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let Some(pos) = cursor.position_in(bounds) else {
            if matches!(
                event,
                canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            ) {
                *state = false;
            }
            return None;
        };

        let ratio_at_cursor = || -> f32 {
            if bounds.width <= 0.0 {
                0.0
            } else {
                (pos.x / bounds.width).clamp(0.0, 1.0)
            }
        };

        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                *state = true;
                Some(canvas::Action::publish(Message::SeekTo(ratio_at_cursor())))
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) if *state => {
                Some(canvas::Action::publish(Message::SeekTo(ratio_at_cursor())))
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *state => {
                *state = false;
                Some(canvas::Action::publish(Message::SeekTo(ratio_at_cursor())))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let y_top = ((bounds.height - self.height) * 0.5).max(0.0);
        let clamped = self.ratio.clamp(0.0, 1.0);
        let fill_w = bounds.width * clamped;

        frame.fill_rectangle(
            iced::Point::new(0.0, y_top),
            iced::Size::new(bounds.width, self.height),
            self.track_bg,
        );

        if fill_w > 0.0 {
            frame.fill_rectangle(
                iced::Point::new(0.0, y_top),
                iced::Size::new(fill_w, self.height),
                self.accent,
            );
        }

        vec![frame.into_geometry()]
    }
}

fn seek_progress_bar<'a>(
    ratio: f32,
    height: f32,
    accent: Color,
    track_bg: Color,
) -> Element<'a, Message> {
    canvas(SeekBarProgram {
        ratio,
        height,
        accent,
        track_bg,
        dragging: false,
    })
    .width(Length::Fill)
    .height(height.max(14.0))
    .into()
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn shuffle_indices(indices: &mut [usize]) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let step = SHUFFLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut state = splitmix64(nanos ^ step.wrapping_mul(0xD1B5_4A32_D192_ED03));

    for i in (1..indices.len()).rev() {
        state = splitmix64(state);
        let j = (state as usize) % (i + 1);
        indices.swap(i, j);
    }
}

fn section_heading(section: Section) -> &'static str {
    match section {
        Section::Home => "Inicio",
        Section::Songs => "Canciones",
        Section::Albums => "Álbumes",
        Section::Artists => "Artistas",
        Section::Playlists => "Listas",
        Section::Settings => "Personalización",
    }
}

fn format_duration(d: Duration) -> String {
    let total_secs = d.as_secs();
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

#[allow(clippy::too_many_arguments)]
fn nav_item<'a>(
    icon: &'a str,
    label: &'a str,
    active: bool,
    on_click: Message,
    primary: Color,
    secondary: Color,
    accent: Color,
    hover: Color,
) -> Element<'a, Message> {
    let fg = if active { accent } else { primary };
    let icon_fg = if active { accent } else { secondary };
    let bg = if active { Some(hover.into()) } else { None };

    button(
        row![
            text(icon).size(16).color(icon_fg),
            text(label).size(14).color(fg),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(10)
    .style(move |_theme, _status| button::Style {
        background: bg,
        text_color: fg,
        ..button::Style::default()
    })
    .on_press(on_click)
    .into()
}

#[allow(clippy::too_many_arguments)]
fn player_bar<'a>(
    title: &'a str,
    artist: &'a str,
    artwork_path: Option<&'a std::path::Path>,
    elapsed: Duration,
    duration: Option<Duration>,
    play_icon: &'a str,
    shuffle: bool,
    primary: Color,
    secondary: Color,
    accent: Color,
    panel: Color,
    hover: Color,
) -> Element<'a, Message> {
    let cover_widget: Element<'a, Message> = match artwork_path {
        Some(path) => container(
            image(path)
                .width(48)
                .height(48)
                .content_fit(iced::ContentFit::Cover),
        )
        .width(48)
        .height(48)
        .into(),
        None => container(text("♪").size(18).color(secondary))
            .width(48)
            .height(48)
            .center_x(48)
            .center_y(48)
            .into(),
    };

    let ratio = match duration {
        Some(total) if !total.is_zero() => {
            (elapsed.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
        }
        _ => 0.0,
    };

    let time_str = format!(
        "{} / {}",
        format_duration(elapsed),
        duration
            .map(format_duration)
            .unwrap_or_else(|| "--:--".to_string())
    );

    let shuffle_color = if shuffle { accent } else { secondary };
    let shuffle_bg = if shuffle { Some(hover.into()) } else { None };

    container(
        row![
            cover_widget,
            column![
                row![
                    text(title).size(13).color(primary),
                    Space::new().width(Length::Fill),
                    text(time_str).size(11).color(secondary),
                ]
                .align_y(Alignment::Center),
                text(artist).size(11).color(secondary),
                seek_progress_bar(ratio, 6.0, accent, hover),
            ]
            .spacing(4)
            .width(Length::Fill),
            button(text("↻").size(14).color(secondary))
                .style(move |_theme, _status| button::Style {
                    background: Some(Color::TRANSPARENT.into()),
                    text_color: secondary,
                    ..button::Style::default()
                })
                .on_press(Message::ReshuffleQueue),
            button(text("⇄").size(14).color(shuffle_color))
                .style(move |_theme, _status| button::Style {
                    background: shuffle_bg,
                    text_color: shuffle_color,
                    ..button::Style::default()
                })
                .on_press(Message::ToggleShuffle),
            button(text("◀◀").color(secondary)).on_press(Message::PreviousTrack),
            button(text(play_icon).color(primary)).on_press(Message::TogglePlayPause),
            button(text("▶▶").color(secondary)).on_press(Message::NextTrack),
        ]
        .align_y(Alignment::Center)
        .spacing(12)
        .padding(14),
    )
    .width(Length::Fill)
    .style(move |_theme| {
        container::Style::default()
            .background(panel)
            .color(primary)
    })
    .into()
}
