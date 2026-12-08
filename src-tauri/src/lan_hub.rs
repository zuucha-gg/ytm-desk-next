use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Manager};

pub const LAN_HUB_PORT: u16 = 27188;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artwork: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LastPlaybackSync {
    pub song_id: String,
    pub title: String,
    pub artist: String,
    pub artwork: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub updated_at: u64,
    pub device_name: String,
    pub queue: Vec<SyncTrack>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LanSyncVault {
    pub updated_at: u64,
    pub pinned_ids: Vec<String>,
    pub blocked_artists: Vec<String>,
    pub lyric_offsets: BTreeMap<String, f64>,
    pub custom_eq_presets: BTreeMap<String, serde_json::Value>,
    pub recap_play_counts: BTreeMap<String, u64>,
    pub last_playback: Option<LastPlaybackSync>,
}

static VAULT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn vault_lock() -> &'static Mutex<()> {
    VAULT_LOCK.get_or_init(|| Mutex::new(()))
}

fn vault_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("lan-sync-vault.json"))
}

fn load_vault(app: &AppHandle) -> LanSyncVault {
    vault_path(app)
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<LanSyncVault>(&s).ok())
        .unwrap_or_default()
}

fn save_vault(app: &AppHandle, v: &LanSyncVault) -> Result<(), String> {
    let p = vault_path(app)?;
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let json = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    std::fs::write(p, json).map_err(|e| e.to_string())
}

fn merge_vaults(local: &LanSyncVault, incoming: &LanSyncVault) -> LanSyncVault {
    let mut pins: BTreeSet<String> = local.pinned_ids.iter().cloned().collect();
    for id in &incoming.pinned_ids {
        if !id.trim().is_empty() {
            pins.insert(id.clone());
        }
    }
    let mut blocked: BTreeSet<String> = local.blocked_artists.iter().cloned().collect();
    for a in &incoming.blocked_artists {
        if !a.trim().is_empty() {
            blocked.insert(a.clone());
        }
    }
    let mut offsets = local.lyric_offsets.clone();
    for (k, v) in &incoming.lyric_offsets {
        if v.is_finite() {
            offsets.insert(k.clone(), *v);
        }
    }
    let mut eqs = local.custom_eq_presets.clone();
    for (k, v) in &incoming.custom_eq_presets {
        eqs.insert(k.clone(), v.clone());
    }
    let mut recap = local.recap_play_counts.clone();
    for (k, v) in &incoming.recap_play_counts {
        let cur = recap.entry(k.clone()).or_insert(0);
        *cur = (*cur).max(*v);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last_playback = match (&local.last_playback, &incoming.last_playback) {
        (Some(a), Some(b)) => {
            if !b.song_id.trim().is_empty() && b.updated_at >= a.updated_at {
                Some(b.clone())
            } else if !a.song_id.trim().is_empty() {
                Some(a.clone())
            } else {
                None
            }
        }
        (Some(a), None) if !a.song_id.trim().is_empty() => Some(a.clone()),
        (None, Some(b)) if !b.song_id.trim().is_empty() => Some(b.clone()),
        _ => None,
    };
    LanSyncVault {
        updated_at: now.max(local.updated_at).max(incoming.updated_at),
        pinned_ids: pins.into_iter().collect(),
        blocked_artists: blocked.into_iter().collect(),
        lyric_offsets: offsets,
        custom_eq_presets: eqs,
        recap_play_counts: recap,
        last_playback,
    }
}

#[tauri::command]
pub fn lan_sync_get(app: AppHandle) -> LanSyncVault {
    let _g = vault_lock().lock();
    load_vault(&app)
}

#[tauri::command]
pub fn lan_sync_merge(app: AppHandle, patch: LanSyncVault) -> Result<LanSyncVault, String> {
    let _g = vault_lock().lock();
    let cur = load_vault(&app);
    let merged = merge_vaults(&cur, &patch);
    save_vault(&app, &merged)?;
    Ok(merged)
}

#[tauri::command]
pub fn lan_hub_info() -> serde_json::Value {
    let host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "YTM-Desk-PC".into());
    serde_json::json!({
        "port": LAN_HUB_PORT,
        "hostName": host,
        "localIps": detect_lan_ips(),
    })
}

fn detect_lan_ips() -> Vec<String> {
    let mut ips = Vec::new();
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let s = addr.ip().to_string();
                if !s.starts_with("127.") {
                    ips.push(s);
                }
            }
        }
    }
    ips
}

fn parse_query_param(url: &str, key: &str) -> Option<String> {
    let (_, q) = url.split_once('?')?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn respond_json(req: tiny_http::Request, status: u16, body: &serde_json::Value) {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let mut resp = tiny_http::Response::from_data(bytes).with_status_code(status);
    if let Ok(h) = tiny_http::Header::from_bytes("Content-Type", "application/json; charset=utf-8") {
        resp.add_header(h);
    }
    if let Ok(h) = tiny_http::Header::from_bytes("Access-Control-Allow-Origin", "*") {
        resp.add_header(h);
    }
    let _ = req.respond(resp);
}

fn serve_file_ranged(req: tiny_http::Request, path: &Path, mime: &str) {
    let Ok(mut file) = File::open(path) else {
        respond_json(req, 404, &serde_json::json!({ "error": "file not found" }));
        return;
    };
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    if total == 0 {
        respond_json(req, 404, &serde_json::json!({ "error": "empty audio" }));
        return;
    }
    let range_hdr = req
        .headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("range"))
        .map(|h| h.value.as_str().to_string());

    let (start, end, status) = if let Some(r) = range_hdr.and_then(|s| s.strip_prefix("bytes=").map(str::to_string)) {
        let mut parts = r.split('-');
        let s = parts.next().and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
        let e = parts
            .next()
            .and_then(|x| x.parse::<u64>().ok())
            .unwrap_or(total - 1)
            .min(total - 1);
        if s <= e && s < total {
            (s, e, 206u16)
        } else {
            (0, total - 1, 200u16)
        }
    } else {
        (0, total - 1, 200u16)
    };

    let len = end - start + 1;
    let _ = file.seek(SeekFrom::Start(start));
    let reader = file.take(len);
    let mut resp = tiny_http::Response::new(
        tiny_http::StatusCode(status),
        vec![],
        reader,
        Some(len as usize),
        None,
    );
    if let Ok(h) = tiny_http::Header::from_bytes("Content-Type", mime) {
        resp.add_header(h);
    }
    if let Ok(h) = tiny_http::Header::from_bytes("Accept-Ranges", "bytes") {
        resp.add_header(h);
    }
    if status == 206 {
        if let Ok(h) = tiny_http::Header::from_bytes(
            "Content-Range",
            format!("bytes {start}-{end}/{total}"),
        ) {
            resp.add_header(h);
        }
    }
    let _ = req.respond(resp);
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let Ok(server) = tiny_http::Server::http(format!("0.0.0.0:{LAN_HUB_PORT}")) else {
            return;
        };
        for mut req in server.incoming_requests() {
            let app_clone = app.clone();
            std::thread::spawn(move || {
                let url = req.url().to_string();
                let path = url.split('?').next().unwrap_or(&url);
                match (req.method().as_str(), path) {
                    ("GET", "/api/v1/handoff") => {
                        let host = std::env::var("COMPUTERNAME")
                            .unwrap_or_else(|_| "YTM Desk PC".into());
                        let snap = app_clone
                            .state::<crate::playback::Playback>()
                            .request_blocking(crate::playback::Command::Snapshot)
                            .ok();
                        if let Some(s) = snap {
                            let song = s.current_song.as_ref();
                            let queue: Vec<_> = s
                                .queue_songs
                                .iter()
                                .flatten()
                                .filter(|x| crate::catalog::valid_id(&x.id))
                                .take(100)
                                .map(|x| {
                                    serde_json::json!({
                                        "id": x.id,
                                        "title": x.title,
                                        "artist": x.detail,
                                        "artwork": x.cover,
                                    })
                                })
                                .collect();
                            respond_json(
                                req,
                                200,
                                &serde_json::json!({
                                    "hostName": host,
                                    "port": LAN_HUB_PORT,
                                    "playing": s.playing,
                                    "position": s.position,
                                    "duration": s.duration,
                                    "songId": song.map(|x| x.id.as_str()).unwrap_or(""),
                                    "title": song.map(|x| x.title.as_str()).unwrap_or(""),
                                    "artist": song.map(|x| x.detail.as_str()).unwrap_or(""),
                                    "album": "",
                                    "artwork": song.map(|x| x.cover.as_str()).unwrap_or(""),
                                    "queue": queue,
                                    "karaokeReady": crate::karaoke::karaoke_status(app_clone.clone()).model_installed,
                                }),
                            );
                        } else {
                            respond_json(req, 200, &serde_json::json!({ "playing": false }));
                        }
                    }
                    ("GET", "/api/v1/audio-stream") => {
                        let song_id = parse_query_param(&url, "id").unwrap_or_default();
                        if !crate::catalog::valid_id(&song_id) {
                            respond_json(req, 400, &serde_json::json!({ "error": "invalid song id" }));
                            return;
                        }
                        match crate::catalog::ensure_song_file_for_karaoke(&app_clone, &song_id) {
                            Ok(file_path) => {
                                let mime = match file_path.extension().and_then(|e| e.to_str()) {
                                    Some("webm") => "audio/webm",
                                    Some("mp3") => "audio/mpeg",
                                    Some("wav") => "audio/wav",
                                    _ => "audio/mp4",
                                };
                                serve_file_ranged(req, &file_path, mime);
                            }
                            Err(e) => {
                                respond_json(req, 500, &serde_json::json!({ "error": e }));
                            }
                        }
                    }
                    ("GET", "/api/v1/karaoke") => {
                        let song_id = parse_query_param(&url, "id").unwrap_or_default();
                        let vocal_mix = parse_query_param(&url, "vocalMix")
                            .and_then(|v| v.parse::<f32>().ok())
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0);
                        match crate::karaoke::ensure_karaoke_wav_for_lan(&app_clone, &song_id, vocal_mix) {
                            Ok(wav) => serve_file_ranged(req, &wav, "audio/wav"),
                            Err(e) => respond_json(req, 500, &serde_json::json!({ "error": e })),
                        }
                    }
                    ("GET", "/api/v1/sync") => {
                        let _g = vault_lock().lock();
                        let v = load_vault(&app_clone);
                        respond_json(req, 200, &serde_json::to_value(v).unwrap_or_default());
                    }
                    ("POST", "/api/v1/sync") => {
                        let mut body = String::new();
                        let _ = req.as_reader().take(2 * 1024 * 1024).read_to_string(&mut body);
                        let incoming = serde_json::from_str::<LanSyncVault>(&body).unwrap_or_default();
                        let _g = vault_lock().lock();
                        let cur = load_vault(&app_clone);
                        let merged = merge_vaults(&cur, &incoming);
                        let _ = save_vault(&app_clone, &merged);
                        respond_json(req, 200, &serde_json::to_value(merged).unwrap_or_default());
                    }
                    _ => {
                        respond_json(req, 404, &serde_json::json!({ "error": "not found" }));
                    }
                }
            });
        }
    });
}
