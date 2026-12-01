use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const MAX_BYTES: u64 = 512 * 1024;
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn logs_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("logs"))
}

fn timestamp_iso_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn log_event(app: &AppHandle, event: &str, details: Value) {
    let Some(dir) = logs_dir(app) else {
        return;
    };
    let _guard = LOG_LOCK.lock().ok();
    let _ = fs::create_dir_all(&dir);
    let active = dir.join("ytm-desk.log");
    if let Ok(meta) = fs::metadata(&active) {
        if meta.len() >= MAX_BYTES {
            let p2 = dir.join("ytm-desk.log.2");
            let p1 = dir.join("ytm-desk.log.1");
            let _ = fs::remove_file(&p2);
            if p1.exists() {
                let _ = fs::rename(&p1, &p2);
            }
            let _ = fs::rename(&active, &p1);
        }
    }
    let mut entry = json!({
        "at": timestamp_iso_secs(),
        "event": event,
    });
    if let (Some(dst), Some(src)) = (entry.as_object_mut(), details.as_object()) {
        for (k, v) in src {
            // Never log sensitive lyrics text or API keys
            if !matches!(k.as_str(), "apiKey" | "token" | "lyrics" | "text" | "title") {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&active) {
        let _ = writeln!(file, "{entry}");
    }
}

#[tauri::command]
pub fn open_logs_folder(app: AppHandle) -> Result<(), String> {
    let dir = logs_dir(&app).ok_or("无法定位日志目录")?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open::that(dir).map_err(|e| format!("无法打开日志目录：{e}"))
}

#[tauri::command]
pub fn read_recent_logs(app: AppHandle) -> Result<String, String> {
    let dir = logs_dir(&app).ok_or("无法定位日志目录")?;
    let mut lines = Vec::new();
    for name in ["ytm-desk.log.1", "ytm-desk.log"] {
        let path = dir.join(name);
        if let Ok(content) = fs::read_to_string(path) {
            for line in content.lines() {
                lines.push(line.to_owned());
            }
        }
    }
    let start = lines.len().saturating_sub(150);
    Ok(lines[start..].join("\n"))
}
