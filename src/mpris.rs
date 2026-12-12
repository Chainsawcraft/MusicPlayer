use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
};

use mpris_server::{
    zbus::zvariant::ObjectPath, Metadata, PlaybackStatus, Player, Time, TrackId,
};
use tokio::sync::mpsc as tokio_mpsc;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MprisState {
    pub track_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork_path: Option<PathBuf>,
    pub is_playing: bool,
    pub shuffle: bool,
    pub position_us: i64,
    pub duration_us: Option<i64>,
}

impl MprisState {
    #[inline]
    fn same_track_metadata(&self, other: &Self) -> bool {
        self.track_id == other.track_id
            && self.title == other.title
            && self.artist == other.artist
            && self.album == other.album
            && self.artwork_path == other.artwork_path
            && self.duration_us == other.duration_us
    }
}

#[derive(Debug, Clone)]
pub enum MprisCommand {
    PlayPause,
    Next,
    Previous,
    SetShuffle(bool),
    SeekOffset(i64),
    SetPosition(i64),
}

pub struct MprisBridge {
    state_tx: tokio_mpsc::UnboundedSender<MprisState>,
    cmd_rx: Receiver<MprisCommand>,
}

fn build_track_id(raw: Option<&str>, fallback_idx: u64) -> TrackId {
    let path_str = match raw {
        Some(s) if !s.trim().is_empty() => {
            if s.starts_with('/') {
                let mut out = String::with_capacity(s.len());
                for c in s.chars() {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '/' {
                        out.push(c);
                    } else {
                        out.push('_');
                    }
                }
                out
            } else {
                let mut out = String::with_capacity(32 + s.len());
                out.push_str("/org/mpris/MediaPlayer2/Track/");
                for c in s.chars() {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        out.push(c);
                    } else {
                        out.push('_');
                    }
                }
                out
            }
        }
        _ => format!("/org/mpris/MediaPlayer2/Track/{fallback_idx}"),
    };

    ObjectPath::try_from(path_str)
        .map(TrackId::from)
        .unwrap_or_else(|_| TrackId::NO_TRACK)
}

struct ArtCache {
    src_path: Option<PathBuf>,
    url: Option<String>,
}

impl ArtCache {
    fn new() -> Self {
        Self {
            src_path: None,
            url: None,
        }
    }

    fn resolve(&mut self, path: Option<&PathBuf>) -> Option<&str> {
        if self.src_path.as_ref() != path {
            self.src_path = path.cloned();
            self.url = path.map(|p| {
                let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
                let encoded = abs.to_string_lossy().replace(' ', "%20");
                format!("file://{encoded}")
            });
        }
        self.url.as_deref()
    }
}

fn build_metadata(state: &MprisState, track_idx: u64, art_url: Option<&str>) -> Metadata {
    let mut meta = Metadata::new();

    meta.set_trackid(Some(build_track_id(state.track_id.as_deref(), track_idx)));

    if !state.title.is_empty() {
        meta.set_title(Some(state.title.as_str()));
    }
    if !state.artist.is_empty() {
        meta.set_artist(Some(vec![state.artist.as_str()]));
    }
    if !state.album.is_empty() {
        meta.set_album(Some(state.album.as_str()));
    }
    if let Some(len_us) = state.duration_us.filter(|&d| d > 0) {
        meta.set_length(Some(Time::from_micros(len_us)));
    }
    if let Some(url) = art_url {
        meta.set_art_url(Some(url));
    }

    meta
}

fn recv_latest_state(
    first: MprisState,
    rx: &mut tokio_mpsc::UnboundedReceiver<MprisState>,
) -> MprisState {
    let mut latest = first;
    while let Ok(newer) = rx.try_recv() {
        latest = newer;
    }
    latest
}

impl MprisBridge {
    pub fn spawn() -> Self {
        let (state_tx, mut state_rx) = tokio_mpsc::unbounded_channel::<MprisState>();
        let (cmd_tx, cmd_rx) = mpsc::channel::<MprisCommand>();

        thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };

            rt.block_on(async move {
                let Ok(player) = Player::builder("musicplayer").build().await else {
                    return;
                };

                let _ = player.set_can_quit(false).await;
                let _ = player.set_can_play(true).await;
                let _ = player.set_can_pause(true).await;
                let _ = player.set_can_go_next(true).await;
                let _ = player.set_can_go_previous(true).await;
                let _ = player.set_can_seek(true).await;

                {
                    let tx = cmd_tx.clone();
                    player.connect_play_pause(move |_| {
                        let _ = tx.send(MprisCommand::PlayPause);
                    });
                }
                {
                    let tx = cmd_tx.clone();
                    player.connect_next(move |_| {
                        let _ = tx.send(MprisCommand::Next);
                    });
                }
                {
                    let tx = cmd_tx.clone();
                    player.connect_previous(move |_| {
                        let _ = tx.send(MprisCommand::Previous);
                    });
                }
                {
                    let tx = cmd_tx.clone();
                    player.connect_set_shuffle(move |_player, enabled| {
                        let _ = tx.send(MprisCommand::SetShuffle(enabled));
                    });
                }
                {
                    let tx = cmd_tx.clone();
                    player.connect_seek(move |_player, offset| {
                        let _ = tx.send(MprisCommand::SeekOffset(offset.as_micros()));
                    });
                }
                {
                    let tx = cmd_tx.clone();
                    player.connect_set_position(move |_player, _track_id, pos| {
                        let _ = tx.send(MprisCommand::SetPosition(pos.as_micros()));
                    });
                }

                let mut runner = Box::pin(player.run());
                let mut art_cache = ArtCache::new();
                let mut prev_state: Option<MprisState> = None;
                let mut last_pos_us: i64 = -1;
                let mut track_idx: u64 = 0;

                loop {
                    let next_state = tokio::select! {
                        _ = runner.as_mut() => break,
                        msg = state_rx.recv() => match msg {
                            Some(st) => recv_latest_state(st, &mut state_rx),
                            None => break,
                        }
                    };

                    let status = if next_state.is_playing {
                        PlaybackStatus::Playing
                    } else {
                        PlaybackStatus::Paused
                    };

                    let track_changed = prev_state
                        .as_ref()
                        .map_or(true, |prev| !prev.same_track_metadata(&next_state));

                    let status_changed = prev_state
                        .as_ref()
                        .map_or(true, |prev| prev.is_playing != next_state.is_playing);

                    let shuffle_changed = prev_state
                        .as_ref()
                        .map_or(true, |prev| prev.shuffle != next_state.shuffle);

                    let pos_us = next_state.position_us.max(0);
                    let pos_time = Time::from_micros(pos_us);

                    let pos_jumped = track_changed
                        || last_pos_us < 0
                        || (pos_us - last_pos_us) < 0
                        || (pos_us - last_pos_us) > 1_500_000;
                    let pos_updated =
                        pos_jumped || (pos_us - last_pos_us).abs() >= 250_000 || pos_us == 0;

                    if track_changed {
                        track_idx += 1;
                        let art_url = art_cache.resolve(next_state.artwork_path.as_ref());
                        let meta = build_metadata(&next_state, track_idx, art_url);
                        let _ = player.set_metadata(meta).await;
                    }

                    if status_changed {
                        let _ = player.set_playback_status(status).await;
                    }

                    if shuffle_changed {
                        let _ = player.set_shuffle(next_state.shuffle).await;
                    }

                    if pos_updated {
                        last_pos_us = pos_us;
                        let _ = player.set_position(pos_time);
                        if pos_jumped {
                            let _ = player.seeked(pos_time).await;
                        }
                    }

                    prev_state = Some(next_state);
                }
            });
        });

        Self { state_tx, cmd_rx }
    }

    #[inline]
    pub fn push_state(&self, state: MprisState) {
        let _ = self.state_tx.send(state);
    }

    pub fn poll_commands(&self) -> Vec<MprisCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            out.push(cmd);
        }
        out
    }
}