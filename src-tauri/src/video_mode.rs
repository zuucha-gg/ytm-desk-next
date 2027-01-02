use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

struct ProxyEntry {
    url: String,
    ua: String,
    mime: String,
}

struct VideoProxy {
    port: u16,
    entries: Mutex<HashMap<String, ProxyEntry>>,
}

fn video_proxy() -> Option<&'static VideoProxy> {
    static PROXY: OnceLock<Option<VideoProxy>> = OnceLock::new();
    PROXY
        .get_or_init(|| {
            let server = tiny_http::Server::http("127.0.0.1:0").ok()?;
            let port = server.server_addr().to_ip()?.port();
            let proxy = VideoProxy {
                port,
                entries: Mutex::new(HashMap::new()),
            };
            std::thread::spawn(move || {
                for req in server.incoming_requests() {
                    std::thread::spawn(move || handle_proxy_request(req));
                }
            });
            Some(proxy)
        })
        .as_ref()
}

fn register_proxied_stream(url: String, ua: String, mime: String) -> String {
    let Some(proxy) = video_proxy() else {
        return url;
    };
    let token = format!("{:016x}", fastrand::u64(..));
    if let Ok(mut guard) = proxy.entries.lock() {
        if guard.len() > 96 {
            guard.clear();
        }
        guard.insert(token.clone(), ProxyEntry { url, ua, mime });
    }
    format!("http://127.0.0.1:{}/v/{token}", proxy.port)
}

fn handle_proxy_request(req: tiny_http::Request) {
    let path = req.url().to_owned();
    let token = path.strip_prefix("/v/").unwrap_or("").split('?').next().unwrap_or("");
    let entry = video_proxy().and_then(|p| {
        p.entries.lock().ok().and_then(|g| {
            g.get(token).map(|e| ProxyEntry {
                url: e.url.clone(),
                ua: e.ua.clone(),
                mime: e.mime.clone(),
            })
        })
    });
    let Some(entry) = entry else {
        let _ = req.respond(tiny_http::Response::empty(404));
        return;
    };
    let range_hdr = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .map(|h| h.value.as_str().to_owned());

    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false);
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(p) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(p));
        }
    }
    let http_agent = builder.build().new_agent();
    let mut up = http_agent.get(&entry.url).header("User-Agent", &entry.ua);
    if let Some(ref r) = range_hdr {
        up = up.header("Range", r);
    }
    let Ok(resp) = up.call() else {
        let _ = req.respond(tiny_http::Response::empty(502));
        return;
    };
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_else(|| entry.mime.split(';').next().unwrap_or("video/mp4").to_owned());
    let content_length = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok());
    let content_range = resp
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let mut headers = Vec::new();
    if let Ok(h) = tiny_http::Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()) {
        headers.push(h);
    }
    if let Ok(h) = tiny_http::Header::from_bytes(&b"Accept-Ranges"[..], &b"bytes"[..]) {
        headers.push(h);
    }
    if let Ok(h) = tiny_http::Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]) {
        headers.push(h);
    }
    if let Some(cr) = content_range {
        if let Ok(h) = tiny_http::Header::from_bytes(&b"Content-Range"[..], cr.as_bytes()) {
            headers.push(h);
        }
    }
    let reader = resp.into_body().into_reader();
    let out = tiny_http::Response::new(
        tiny_http::StatusCode(status),
        headers,
        reader,
        content_length,
        None,
    );
    let _ = req.respond(out);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoItem {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub views: String,
    pub published: String,
    pub duration: String,
    pub thumbnail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoStream {
    pub label: String,
    pub url: String,
    pub mime: String,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SponsorSegment {
    pub start: f64,
    pub end: f64,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoCaption {
    pub label: String,
    pub lang: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDetails {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub views: String,
    pub description: String,
    pub duration_sec: f64,
    pub thumbnail: String,
    pub streams: Vec<VideoStream>,
    pub captions: Vec<VideoCaption>,
    pub hls_url: Option<String>,
    pub fallback_embed_url: String,
    pub likes: Option<u64>,
    pub dislikes: Option<u64>,
    pub sponsor_segments: Vec<SponsorSegment>,
    pub related: Vec<VideoItem>,
}

fn agent() -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    builder.build().new_agent()
}

fn text_of(v: &Value) -> String {
    if let Some(s) = v["simpleText"].as_str() {
        return s.trim().to_owned();
    }
    if let Some(runs) = v["runs"].as_array() {
        let joined: String = runs
            .iter()
            .filter_map(|r| r["text"].as_str())
            .collect::<Vec<_>>()
            .join("");
        return joined.trim().to_owned();
    }
    String::new()
}

fn best_thumb(v: &Value, video_id: &str) -> String {
    if let Some(arr) = v["thumbnails"].as_array() {
        if let Some(last) = arr.last().and_then(|t| t["url"].as_str()) {
            if last.starts_with("//") {
                return format!("https:{last}");
            }
            if last.starts_with("http") {
                return last.to_owned();
            }
        }
    }
    format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
}

fn visit_videos(node: &Value, out: &mut Vec<VideoItem>, seen: &mut HashSet<String>) {
    match node {
        Value::Object(map) => {
            for key in ["videoRenderer", "gridVideoRenderer", "compactVideoRenderer"] {
                if let Some(v) = map.get(key) {
                    if let Some(id) = v["videoId"].as_str() {
                        if id.len() == 11 && seen.insert(id.to_owned()) {
                            let title = text_of(&v["title"]);
                            if !title.is_empty() {
                                let channel = {
                                    let c = text_of(&v["ownerText"]);
                                    if !c.is_empty() {
                                        c
                                    } else {
                                        let c2 = text_of(&v["longBylineText"]);
                                        if !c2.is_empty() {
                                            c2
                                        } else {
                                            text_of(&v["shortBylineText"])
                                        }
                                    }
                                };
                                let views = {
                                    let s = text_of(&v["shortViewCountText"]);
                                    if !s.is_empty() { s } else { text_of(&v["viewCountText"]) }
                                };
                                let published = text_of(&v["publishedTimeText"]);
                                let duration = text_of(&v["lengthText"]);
                                let thumbnail = best_thumb(&v["thumbnail"], id);
                                out.push(VideoItem {
                                    id: id.to_owned(),
                                    title,
                                    channel,
                                    views,
                                    published,
                                    duration,
                                    thumbnail,
                                });
                            }
                        }
                    }
                }
            }
            if let Some(lockup) = map.get("lockupViewModel") {
                if let Some(id) = lockup["contentId"].as_str() {
                    if id.len() == 11 && seen.insert(id.to_owned()) {
                        let title = lockup["metadata"]["lockupMetadataViewModel"]["title"]["content"]
                            .as_str()
                            .unwrap_or_default()
                            .trim()
                            .to_owned();
                        if !title.is_empty() {
                            let rows = lockup["metadata"]["lockupMetadataViewModel"]["metadata"]["contentMetadataViewModel"]["metadataRows"]
                                .as_array();
                            let channel = rows
                                .and_then(|r| r.first())
                                .and_then(|r| r["metadataParts"].as_array())
                                .and_then(|p| p.first())
                                .and_then(|p| p["text"]["content"].as_str())
                                .unwrap_or_default()
                                .trim()
                                .to_owned();
                            let views = rows
                                .and_then(|r| r.get(1))
                                .and_then(|r| r["metadataParts"].as_array())
                                .and_then(|p| p.first())
                                .and_then(|p| p["text"]["content"].as_str())
                                .unwrap_or_default()
                                .trim()
                                .to_owned();
                            let published = rows
                                .and_then(|r| r.get(1))
                                .and_then(|r| r["metadataParts"].as_array())
                                .and_then(|p| p.get(1))
                                .and_then(|p| p["text"]["content"].as_str())
                                .unwrap_or_default()
                                .trim()
                                .to_owned();
                            let thumbnail = lockup["contentImage"]["thumbnailViewModel"]["image"]["sources"]
                                .as_array()
                                .and_then(|s| s.last())
                                .and_then(|s| s["url"].as_str())
                                .filter(|u| u.starts_with("http"))
                                .map(str::to_owned)
                                .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
                            out.push(VideoItem {
                                id: id.to_owned(),
                                title,
                                channel,
                                views,
                                published,
                                duration: String::new(),
                                thumbnail,
                            });
                        }
                    }
                }
            }
            for child in map.values() {
                visit_videos(child, out, seen);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                visit_videos(child, out, seen);
            }
        }
        _ => {}
    }
}

fn innertube_web_post(endpoint: &str, mut body: Value) -> Result<Value, String> {
    if let Some(obj) = body.as_object_mut() {
        obj.insert(
            "context".to_owned(),
            json!({
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20250101.00.00",
                    "hl": "zh-CN",
                    "gl": "US"
                }
            }),
        );
    }
    let url = format!("https://www.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false");
    let resp = agent()
        .post(&url)
        .header("Content-Type", "application/json")
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .send_json(&body)
        .map_err(|e| format!("YouTube 视频接口请求失败: {e}"))?;
    resp.into_body()
        .read_json::<Value>()
        .map_err(|e| format!("解析 YouTube 视频响应失败: {e}"))
}

fn resolve_player_streams(
    video_id: &str,
) -> (
    String,
    String,
    String,
    String,
    f64,
    Vec<VideoStream>,
    Vec<VideoCaption>,
    Option<String>,
) {
    let clients = [
        (
            "ANDROID_VR",
            "1.60.19",
            "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        ),
        (
            "IOS",
            "19.45.4",
            "com.google.ios.youtube/19.45.4 (iPhone16,2; U; CPU iOS 18_1_0 like Mac OS X;)",
        ),
    ];

    let mut title = String::new();
    let mut channel = String::new();
    let mut views = String::new();
    let mut description = String::new();
    let mut duration_sec = 0.0_f64;
    let mut streams: Vec<VideoStream> = Vec::new();
    let mut captions: Vec<VideoCaption> = Vec::new();
    let mut hls_url: Option<String> = None;

    for (name, version, ua) in clients {
        let payload = json!({
            "videoId": video_id,
            "contentCheckOk": true,
            "racyCheckOk": true,
            "context": {
                "client": {
                    "clientName": name,
                    "clientVersion": version,
                    "hl": "zh-CN",
                    "gl": "US"
                }
            }
        });
        let Ok(resp) = agent()
            .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .header("Content-Type", "application/json")
            .header("User-Agent", ua)
            .send_json(&payload)
        else {
            continue;
        };
        let Ok(j) = resp.into_body().read_json::<Value>() else {
            continue;
        };
        let details = &j["videoDetails"];
        if title.is_empty() {
            title = details["title"].as_str().unwrap_or_default().to_owned();
            channel = details["author"].as_str().unwrap_or_default().to_owned();
            views = details["viewCount"].as_str().unwrap_or_default().to_owned();
            description = details["shortDescription"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(1200)
                .collect();
            duration_sec = details["lengthSeconds"]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
        }
        if captions.is_empty() {
            if let Some(tracks) = j["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"].as_array() {
                for tr in tracks.iter().take(12) {
                    let Some(base_url) = tr["baseUrl"].as_str() else { continue };
                    let lang = tr["languageCode"].as_str().unwrap_or("und").to_owned();
                    let label = {
                        let t = text_of(&tr["name"]);
                        if t.is_empty() { lang.clone() } else { t }
                    };
                    let vtt_url = if base_url.contains("fmt=") {
                        base_url.to_owned()
                    } else if base_url.contains('?') {
                        format!("{base_url}&fmt=vtt")
                    } else {
                        format!("{base_url}?fmt=vtt")
                    };
                    let proxied = register_proxied_stream(
                        vtt_url,
                        ua.to_owned(),
                        "text/vtt; charset=utf-8".to_owned(),
                    );
                    if !captions.iter().any(|c| c.lang == lang && c.label == label) {
                        captions.push(VideoCaption { label, lang, url: proxied });
                    }
                }
            }
        }
        let sd = &j["streamingData"];
        if hls_url.is_none() {
            hls_url = sd["hlsManifestUrl"].as_str().map(str::to_owned);
        }
        if let Some(formats) = sd["formats"].as_array() {
            for f in formats {
                let Some(url) = f["url"].as_str() else { continue };
                let mime = f["mimeType"].as_str().unwrap_or("video/mp4").to_owned();
                let height = f["height"].as_u64().unwrap_or(0) as u32;
                let label = f["qualityLabel"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| if height > 0 { format!("{height}p") } else { "SD".to_owned() });
                if !streams.iter().any(|s| s.label == label) {
                    let proxied = register_proxied_stream(
                        url.to_owned(),
                        ua.to_owned(),
                        mime.clone(),
                    );
                    streams.push(VideoStream {
                        label,
                        url: proxied,
                        mime,
                        height,
                    });
                }
            }
        }
        if !streams.is_empty() {
            break;
        }
    }
    streams.sort_by(|a, b| b.height.cmp(&a.height));
    (title, channel, views, description, duration_sec, streams, captions, hls_url)
}

fn fetch_ryd_votes(video_id: &str) -> (Option<u64>, Option<u64>) {
    let url = format!("https://returnyoutubedislikeapi.com/votes?videoId={video_id}");
    let Ok(resp) = agent().get(&url).call() else {
        return (None, None);
    };
    let Ok(j) = resp.into_body().read_json::<Value>() else {
        return (None, None);
    };
    (j["likes"].as_u64(), j["dislikes"].as_u64())
}

fn fetch_sponsorblock_segments(video_id: &str) -> Vec<SponsorSegment> {
    let url = format!(
        "https://sponsor.ajay.app/api/skipSegments?videoID={video_id}&categories=%5B%22sponsor%22%2C%22intro%22%2C%22outro%22%2C%22selfpromo%22%2C%22interaction%22%2C%22music_offtopic%22%5D"
    );
    let Ok(resp) = agent().get(&url).call() else {
        return Vec::new();
    };
    let Ok(j) = resp.into_body().read_json::<Value>() else {
        return Vec::new();
    };
    parse_sponsor_segments(&j)
}

fn parse_sponsor_segments(j: &Value) -> Vec<SponsorSegment> {
    let Some(arr) = j.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let seg = item["segment"].as_array()?;
            let start = seg.first()?.as_f64()?;
            let end = seg.get(1)?.as_f64()?;
            if !start.is_finite() || !end.is_finite() || end <= start {
                return None;
            }
            Some(SponsorSegment {
                start,
                end,
                category: item["category"].as_str().unwrap_or("sponsor").to_owned(),
            })
        })
        .collect()
}

fn fetch_account_feed_direct(app: &AppHandle, tab: Option<&str>) -> Option<Vec<VideoItem>> {
    let (cookie, auth) = crate::discovery::youtube_auth_headers(app)?;
    let browse_id = match tab {
        Some("subscriptions") => "FEsubscriptions",
        _ => "FEwhat_to_watch",
    };
    let body = json!({
        "browseId": browse_id,
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250101.00.00",
                "hl": "zh-CN",
                "gl": "US"
            }
        }
    });
    let resp = agent()
        .post("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .header("X-Origin", "https://www.youtube.com")
        .header("X-Goog-AuthUser", "0")
        .header("Cookie", &cookie)
        .header("Authorization", &auth)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .send_json(&body)
        .ok()?;
    let j = resp.into_body().read_json::<Value>().ok()?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    visit_videos(&j, &mut out, &mut seen);
    out.truncate(48);
    if out.is_empty() { None } else { Some(out) }
}

#[tauri::command]
pub async fn video_account_feed(
    app: AppHandle,
    tab: Option<String>,
) -> Result<Vec<VideoItem>, String> {
    static VIDEO_ACCOUNT_LOCK: std::sync::OnceLock<tauri::async_runtime::Mutex<()>> =
        std::sync::OnceLock::new();
    let _lock = VIDEO_ACCOUNT_LOCK
        .get_or_init(|| tauri::async_runtime::Mutex::new(()))
        .lock()
        .await;

    // Fast path: direct authenticated InnerTube WEB browse using the signed-in session cookies + SAPISIDHASH
    let app_direct = app.clone();
    let tab_direct = tab.clone();
    if let Ok(Some(items)) = tauri::async_runtime::spawn_blocking(move || {
        fetch_account_feed_direct(&app_direct, tab_direct.as_deref())
    })
    .await
    {
        return Ok(items);
    }

    let directory = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("music-account");
    if !directory.exists() {
        return Ok(vec![]);
    }
    #[cfg(target_os = "macos")]
    {
        let probe_app = app.clone();
        let signed_in = tauri::async_runtime::spawn_blocking(move || {
            crate::discovery::shared_store_has_session(&probe_app)
        })
        .await
        .unwrap_or(false);
        if !signed_in {
            return Ok(vec![]);
        }
    }
    let url_str = match tab.as_deref() {
        Some("subscriptions") => "https://www.youtube.com/feed/subscriptions",
        _ => "https://www.youtube.com/",
    };
    let label = "video-account-feed";
    if let Some(existing) = app.get_webview_window(label) {
        let _ = existing.close();
        let _ = tauri::async_runtime::spawn_blocking(|| {
            std::thread::sleep(Duration::from_millis(120));
        })
        .await;
    }
    let mut builder = WebviewWindowBuilder::new(
        &app,
        label,
        WebviewUrl::External(url_str.parse().unwrap()),
    )
    .visible(false)
    .focused(false)
    .data_directory(directory)
    .on_navigation(|u| {
        u.scheme() == "https"
            && u.host_str().is_some_and(|h| {
                h == "youtube.com"
                    || h.ends_with(".youtube.com")
                    || h == "google.com"
                    || h.ends_with(".google.com")
            })
    });
    #[cfg(not(target_os = "windows"))]
    {
        builder = builder.user_agent(crate::COMPAT_WEBVIEW_UA);
    }
    let win = builder.build().map_err(|e| e.to_string())?;
    let script = r#"(() => {
      try {
        const loggedIn = window.ytcfg?.get?.('LOGGED_IN') === true || Boolean(document.querySelector('#avatar-btn img, ytd-topbar-menu-button-renderer img#img'));
        if (!loggedIn) {
          return JSON.stringify({ loggedIn: false, waiting: true, items: [] });
        }
        const out = [];
        const seen = new Set();
        const pushItem = (id, title, channel, views, published, duration, thumb) => {
          if (!id || id.length !== 11 || seen.has(id) || !title) return;
          seen.add(id);
          out.push({
            id,
            title: title.trim(),
            channel: (channel || '').trim(),
            views: (views || '').trim(),
            published: (published || '').trim(),
            duration: (duration || '').trim(),
            thumbnail: thumb && /^https?:\/\//i.test(thumb) ? thumb : ('https://i.ytimg.com/vi/' + id + '/hqdefault.jpg')
          });
        };
        const textOf = (v) => {
          if (!v) return '';
          if (typeof v === 'string') return v;
          if (typeof v.simpleText === 'string') return v.simpleText;
          if (Array.isArray(v.runs)) return v.runs.map(r => r.text || '').join('');
          return '';
        };
        const walk = (node) => {
          if (!node || typeof node !== 'object' || out.length >= 48) return;
          if (Array.isArray(node)) { for (const c of node) walk(c); return; }
          const vr = node.videoRenderer || node.gridVideoRenderer || node.compactVideoRenderer;
          if (vr && typeof vr.videoId === 'string') {
            const thumbs = vr.thumbnail?.thumbnails;
            const thumb = Array.isArray(thumbs) && thumbs.length ? thumbs[thumbs.length - 1].url : '';
            pushItem(
              vr.videoId,
              textOf(vr.title),
              textOf(vr.ownerText) || textOf(vr.longBylineText) || textOf(vr.shortBylineText),
              textOf(vr.shortViewCountText) || textOf(vr.viewCountText),
              textOf(vr.publishedTimeText),
              textOf(vr.lengthText),
              thumb
            );
          }
          const lockup = node.lockupViewModel;
          if (lockup && typeof lockup.contentId === 'string' && lockup.contentId.length === 11) {
            const title = lockup.metadata?.lockupMetadataViewModel?.title?.content || '';
            const rows = lockup.metadata?.lockupMetadataViewModel?.metadata?.contentMetadataViewModel?.metadataRows || [];
            const channel = rows[0]?.metadataParts?.[0]?.text?.content || '';
            const views = rows[1]?.metadataParts?.[0]?.text?.content || '';
            const published = rows[1]?.metadataParts?.[1]?.text?.content || '';
            const srcs = lockup.contentImage?.thumbnailViewModel?.image?.sources || [];
            const thumb = srcs.length ? srcs[srcs.length - 1].url : '';
            pushItem(lockup.contentId, title, channel, views, published, '', thumb);
          }
          for (const k of Object.keys(node)) walk(node[k]);
        };
        if (window.ytInitialData) walk(window.ytInitialData);
        if (out.length < 8) {
          document.querySelectorAll('ytd-rich-item-renderer, ytd-grid-video-renderer, ytd-video-renderer').forEach(el => {
            if (out.length >= 48) return;
            const a = el.querySelector('a#video-title-link, a#video-title, a[href*="/watch?v="]');
            const href = a?.getAttribute('href') || '';
            const m = href.match(/[?&]v=([\w-]{11})/);
            if (!m) return;
            const title = (a?.getAttribute('title') || a?.textContent || '').trim();
            const ch = (el.querySelector('ytd-channel-name a, #channel-name a, #text.ytd-channel-name')?.textContent || '').trim();
            const meta = Array.from(el.querySelectorAll('#metadata-line span')).map(s => (s.textContent || '').trim()).filter(Boolean);
            const dur = (el.querySelector('ytd-thumbnail-overlay-time-status-renderer, badge-shape')?.textContent || '').trim();
            const img = el.querySelector('img')?.getAttribute('src') || '';
            pushItem(m[1], title, ch, meta[0] || '', meta[1] || '', dur, img);
          });
        }
        return JSON.stringify({ loggedIn: true, items: out });
      } catch (e) {
        return JSON.stringify({ loggedIn: false, items: [], err: String(e) });
      }
    })()"#;

    let res = tauri::async_runtime::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(14);
        while Instant::now() < deadline {
            if win.url().ok().is_some_and(|u| u.host_str() == Some("www.youtube.com")) {
                let (tx, rx) = std::sync::mpsc::channel();
                if win
                    .eval_with_callback(script, move |raw| {
                        let _ = tx.send(raw);
                    })
                    .is_ok()
                {
                    if let Ok(raw) = rx.recv_timeout(Duration::from_secs(2)) {
                        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                            if let Ok(items) = serde_json::from_value::<Vec<VideoItem>>(val["items"].clone()) {
                                if !items.is_empty() {
                                    let _ = win.close();
                                    return Ok(items);
                                }
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(450));
        }
        let _ = win.close();
        Ok(vec![])
    })
    .await
    .map_err(|e| e.to_string())?;
    res
}

#[tauri::command]
pub async fn video_feed(category: String, query: Option<String>) -> Result<Vec<VideoItem>, String> {
    let q = query
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| match category.as_str() {
            "mv" => "official music video 4k".to_owned(),
            "live" => "live concert performance 4k".to_owned(),
            "anime" => "anime opening mv 4k".to_owned(),
            "gaming" => "game soundtrack official trailer".to_owned(),
            "tech" => "tech review 4k".to_owned(),
            "shorts" => "#shorts music viral".to_owned(),
            _ => "trending music video official".to_owned(),
        });
    tauri::async_runtime::spawn_blocking(move || {
        let j = innertube_web_post("search", json!({ "query": q }))?;
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        visit_videos(&j, &mut out, &mut seen);
        out.truncate(36);
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn video_details(video_id: String) -> Result<VideoDetails, String> {
    let vid = video_id.trim().to_owned();
    if vid.len() != 11 || !vid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("无效的视频编号".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let (title, channel, views, description, duration_sec, streams, captions, hls_url) =
            resolve_player_streams(&vid);
        let (likes, dislikes) = fetch_ryd_votes(&vid);
        let sponsor_segments = fetch_sponsorblock_segments(&vid);
        let mut related = Vec::new();
        let mut seen = HashSet::new();
        seen.insert(vid.clone());
        if let Ok(next_json) = innertube_web_post("next", json!({ "videoId": vid })) {
            visit_videos(&next_json, &mut related, &mut seen);
            related.truncate(20);
        }
        Ok(VideoDetails {
            id: vid.clone(),
            title: if title.is_empty() { vid.clone() } else { title },
            channel,
            views,
            description,
            duration_sec,
            thumbnail: format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"),
            streams,
            captions,
            hls_url,
            fallback_embed_url: format!("https://www.youtube-nocookie.com/embed/{vid}?autoplay=1&rel=0"),
            likes,
            dislikes,
            sponsor_segments,
            related,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sponsorblock_segments() {
        let raw = json!([
            { "segment": [12.5, 42.0], "category": "sponsor" },
            { "segment": [5.0, 2.0], "category": "invalid" },
            { "segment": [180.0, 195.5], "category": "outro" }
        ]);
        let segs = parse_sponsor_segments(&raw);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].category, "sponsor");
        assert_eq!(segs[0].start, 12.5);
        assert_eq!(segs[1].end, 195.5);
    }

    #[test]
    fn extracts_video_renderers_without_duplicates() {
        let raw = json!({
            "items": [
                {
                    "videoRenderer": {
                        "videoId": "dQw4w9WgXcQ",
                        "title": { "runs": [{ "text": "Demo MV" }] },
                        "ownerText": { "runs": [{ "text": "Demo Artist" }] },
                        "shortViewCountText": { "simpleText": "1.2M views" },
                        "lengthText": { "simpleText": "3:33" }
                    }
                },
                {
                    "compactVideoRenderer": {
                        "videoId": "dQw4w9WgXcQ",
                        "title": { "simpleText": "Duplicate" }
                    }
                }
            ]
        });
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        visit_videos(&raw, &mut out, &mut seen);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "Demo MV");
        assert_eq!(out[0].channel, "Demo Artist");
        assert_eq!(out[0].duration, "3:33");
    }
}
