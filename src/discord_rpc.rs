use std::{
    env,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordPresenceState {
    pub title: String,
    pub artist: String,
    pub artwork_url: Option<String>,
    pub is_playing: bool,
    pub elapsed: Duration,
    pub duration: Option<Duration>,
}

enum RpcMsg {
    Update(DiscordPresenceState),
    Clear,
    Shutdown,
}

pub struct DiscordRpcBridge {
    tx: Sender<RpcMsg>,
}

impl DiscordRpcBridge {
    pub fn spawn(client_id: String, fallback_image_key: Option<String>) -> Self {
        let (tx, rx) = mpsc::channel();

        let _ = thread::Builder::new()
            .name("discord-rpc".into())
            .spawn(move || {
                run_rpc_loop(client_id, fallback_image_key, rx);
            });

        Self { tx }
    }

    pub fn push_state(&self, state: DiscordPresenceState) {
        let _ = self.tx.send(RpcMsg::Update(state));
    }

    pub fn clear(&self) {
        let _ = self.tx.send(RpcMsg::Clear);
    }
}

impl Drop for DiscordRpcBridge {
    fn drop(&mut self) {
        let _ = self.tx.send(RpcMsg::Shutdown);
    }
}

fn ipc_paths() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(xdg) = env::var("XDG_RUNTIME_DIR") {
        dirs.push(PathBuf::from(xdg));
    }
    if let Ok(tmp) = env::var("TMPDIR") {
        dirs.push(PathBuf::from(tmp));
    }
    dirs.push(PathBuf::from("/tmp"));

    let mut paths = Vec::new();
    for dir in dirs {
        for i in 0..10 {
            paths.push(dir.join(format!("discord-ipc-{i}")));
        }
    }
    paths
}

fn connect_ipc(client_id: &str) -> Option<UnixStream> {
    for path in ipc_paths() {
        if !path.exists() {
            continue;
        }
        if let Ok(mut stream) = UnixStream::connect(&path) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));

            let handshake = format!(r#"{{"v":1,"client_id":"{}"}}"#, escape_json(client_id));
            if write_frame(&mut stream, 0, &handshake).is_ok() {
                let _ = read_frame_nonblocking(&mut stream);
                return Some(stream);
            }
        }
    }
    None
}

fn write_frame(stream: &mut UnixStream, op: u32, payload: &str) -> std::io::Result<()> {
    let bytes = payload.as_bytes();
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    let mut header = [0u8; 8];
    header[0..4].copy_from_slice(&op.to_le_bytes());
    header[4..8].copy_from_slice(&len.to_le_bytes());
    stream.write_all(&header)?;
    stream.write_all(bytes)?;
    stream.flush()
}

fn read_frame_nonblocking(stream: &mut UnixStream) -> Option<(u32, String)> {
    let mut header = [0u8; 8];
    if stream.read_exact(&mut header).is_err() {
        return None;
    }
    let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; len];
    if stream.read_exact(&mut buf).is_err() {
        return None;
    }
    String::from_utf8(buf).ok().map(|s| (op, s))
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn build_activity_payload(
    state: &DiscordPresenceState,
    started_at_unix: u64,
    fallback_image_key: Option<&str>,
) -> String {
    let pid = std::process::id();
    let nonce = unix_now_secs();

    let details = escape_json(&state.title);
    let artist_text = if state.artist.trim().is_empty() {
        "Artista desconocido"
    } else {
        state.artist.as_str()
    };
    let state_str = escape_json(artist_text);

    let image_value = state
        .artwork_url
        .as_deref()
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .or(fallback_image_key);

    let assets_json = match image_value {
        Some(img) => format!(
            r#","assets":{{"large_image":"{}","large_text":"{}"}}"#,
            escape_json(img),
            details
        ),
        None => String::new(),
    };

    let timestamps_json = if state.is_playing {
        match state.duration {
            Some(total) if !total.is_zero() => {
                let end = started_at_unix.saturating_add(total.as_secs());
                format!(r#","timestamps":{{"start":{started_at_unix},"end":{end}}}"#)
            }
            _ => format!(r#","timestamps":{{"start":{started_at_unix}}}"#),
        }
    } else {
        String::new()
    };

    format!(
        r#"{{"cmd":"SET_ACTIVITY","args":{{"pid":{pid},"activity":{{"name":"My MusicPlayer","type":2,"details":"{details}","state":"{state_str}"{timestamps_json}{assets_json}}}}},"nonce":"{nonce}"}}"#
    )
}

fn build_clear_payload() -> String {
    let pid = std::process::id();
    let nonce = unix_now_secs();
    format!(
        r#"{{"cmd":"SET_ACTIVITY","args":{{"pid":{pid},"activity":null}},"nonce":"{nonce}"}}"#
    )
}

fn run_rpc_loop(
    client_id: String,
    fallback_image_key: Option<String>,
    rx: Receiver<RpcMsg>,
) {
    let mut stream: Option<UnixStream> = None;
    let mut desired: Option<(DiscordPresenceState, u64)> = None;
    let mut dirty = false;
    let mut last_reconnect_try = SystemTime::UNIX_EPOCH;

    loop {
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(RpcMsg::Shutdown) => {
                if let Some(s) = stream.as_mut() {
                    let _ = write_frame(s, 1, &build_clear_payload());
                }
                break;
            }
            Ok(RpcMsg::Update(st)) => {
                let started_at = unix_now_secs().saturating_sub(st.elapsed.as_secs());
                desired = Some((st, started_at));
                dirty = true;
            }
            Ok(RpcMsg::Clear) => {
                desired = None;
                dirty = false;
                if let Some(s) = stream.as_mut() {
                    if write_frame(s, 1, &build_clear_payload()).is_err() {
                        stream = None;
                    } else {
                        let _ = read_frame_nonblocking(s);
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if stream.is_none() {
            let elapsed_try = SystemTime::now()
                .duration_since(last_reconnect_try)
                .unwrap_or(Duration::from_secs(10));
            if elapsed_try >= Duration::from_secs(5) {
                last_reconnect_try = SystemTime::now();
                stream = connect_ipc(&client_id);
                if stream.is_some() && desired.is_some() {
                    dirty = true;
                }
            }
        }

        if dirty {
            if let (Some(s), Some((st, started_at))) = (stream.as_mut(), desired.as_ref()) {
                let payload =
                    build_activity_payload(st, *started_at, fallback_image_key.as_deref());
                if write_frame(s, 1, &payload).is_err() {
                    stream = None;
                } else {
                    let _ = read_frame_nonblocking(s);
                    dirty = false;
                }
            }
        }
    }
}

pub fn resolve_artwork_url(_local_path: &Option<PathBuf>) -> Option<String> {
    None
}