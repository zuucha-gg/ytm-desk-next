const ORIGIN: &str = "chrome-extension://laapggamhonpdhopfbhlopnikahgccfj";
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    time::{Duration, Instant},
};
use tauri::Manager;
use tiny_http::{Header, Response, Server};

#[derive(Deserialize, Serialize)]
pub struct Item {
    id: String,
    title: String,
    detail: String,
    cover: String,
    #[serde(default, rename = "coverAlternatives", skip_serializing_if = "Vec::is_empty")]
    cover_alternatives: Vec<String>,
}
#[derive(Deserialize)]
struct Transfer {
    token: String,
    items: Vec<Item>,
}
pub(crate) fn valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 180
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[tauri::command]
pub fn show_extension(app: tauri::AppHandle) -> Result<(), String> {
    open::that(
        app.path()
            .resource_dir()
            .map_err(|e| e.to_string())?
            .join("browser-sync"),
    )
    .map_err(|_| "无法打开扩展目录".into())
}

#[tauri::command]
pub async fn browser_library(playlist: Option<String>) -> Result<Vec<Item>, String> {
    if playlist.as_deref().is_some_and(|id| !valid(id)) {
        return Err("无效的歌单".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let server = Server::http("127.0.0.1:38746")
            .map_err(|_| "同步端口正忙，请关闭其他正在同步的 YTM Desk 实例")?;
        let token = uuid::Uuid::new_v4().to_string();
        let url = playlist
            .as_ref()
            .map(|id| format!("https://music.youtube.com/playlist?list={id}"))
            .unwrap_or_else(|| "https://music.youtube.com/library/playlists".into());
        open::that(url).map_err(|_| "无法打开默认浏览器")?;
        let deadline = Instant::now() + Duration::from_secs(180);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let Some(mut req) = server.recv_timeout(left).map_err(|_| "同步中断")? else {
                break;
            };
            let allowed = req
                .headers()
                .iter()
                .any(|h| h.field.equiv("Origin") && h.value.as_str() == ORIGIN);
            if !allowed {
                let _ = req.respond(Response::empty(403));
                continue;
            }
            let mut done = None;
            let (code, body) = match (req.method().as_str(), req.url()) {
                ("OPTIONS", _) => (200, String::new()),
                ("POST", "/session") => (
                    200,
                    serde_json::json!({"token":token,"playlist":playlist}).to_string(),
                ),
                ("POST", "/library") => {
                    let input = if req.body_length().is_some_and(|n| n <= 2_000_000) {
                        serde_json::from_reader::<_, Transfer>(req.as_reader().take(2_000_001)).ok()
                    } else {
                        None
                    };
                    if let Some(x) = input.filter(|v| {
                        v.token == token
                            && !v.items.is_empty()
                            && v.items.len() <= 2000
                            && v.items.iter().all(|i| {
                                valid(&i.id)
                                    && (!playlist.is_some() || crate::catalog::valid_id(&i.id))
                                    && i.title.len() <= 2048
                                    && i.detail.len() <= 8192
                                    && i.cover.len() <= 4096
                                    && i.cover_alternatives.len() <= 2
                                    && i.cover_alternatives.iter().all(|url| url.len() <= 4096)
                            })
                    }) {
                        done = Some(x.items);
                        (200, "{}".into())
                    } else {
                        (400, String::new())
                    }
                }
                _ => (404, String::new()),
            };
            let mut response = Response::from_string(body).with_status_code(code);
            for (k, v) in [
                ("Access-Control-Allow-Origin", ORIGIN),
                ("Access-Control-Allow-Methods", "POST"),
                ("Access-Control-Allow-Headers", "content-type"),
                ("Cache-Control", "no-store"),
                ("Content-Type", "application/json"),
            ] {
                response.add_header(Header::from_bytes(k, v).unwrap());
            }
            let _ = req.respond(response);
            if let Some(items) = done {
                return Ok(items);
            }
        }
        Err("浏览器同步已超时，请重新开始".into())
    })
    .await
    .map_err(|_| "同步中断".to_string())?
}
