use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipSegment {
    pub category: String,
    pub start: f64,
    pub end: f64,
    pub uuid: String,
}

struct CachedEntry {
    fetched_at: Instant,
    segments: Vec<SkipSegment>,
}

static CACHE: OnceLock<Mutex<HashMap<String, CachedEntry>>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<String, CachedEntry>> {
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[tauri::command]
pub async fn sponsorblock_segments(
    video_id: String,
    categories: Option<Vec<String>>,
) -> Result<Vec<SkipSegment>, String> {
    if !valid_video_id(&video_id) {
        return Ok(Vec::new());
    }
    let cats = categories.unwrap_or_else(|| {
        vec![
            "music_offtopic".to_string(),
            "intro".to_string(),
            "outro".to_string(),
            "sponsor".to_string(),
            "selfpromo".to_string(),
            "interaction".to_string(),
        ]
    });
    if cats.is_empty() {
        return Ok(Vec::new());
    }
    let cache_key = format!("{}:{}", video_id, cats.join(","));
    if let Ok(guard) = cache().lock() {
        if let Some(entry) = guard.get(&cache_key) {
            if entry.fetched_at.elapsed() < Duration::from_secs(30 * 60) {
                return Ok(entry.segments.clone());
            }
        }
    }

    tauri::async_runtime::spawn_blocking(move || {
        let mut builder = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(4)));
        if let Some(proxy_url) = crate::settings_tools::current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                builder = builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = builder.build().into();
        let cat_json = serde_json::to_string(&cats).unwrap_or_else(|_| "[\"music_offtopic\"]".into());
        let encoded_cats = urlencoding_minimal(&cat_json);
        let url = format!(
            "https://sponsor.ajay.app/api/skipSegments?videoID={video_id}&categories={encoded_cats}"
        );
        let mut segments = Vec::new();
        if let Ok(mut resp) = agent
            .get(&url)
            .header("User-Agent", "YTM-Desk-Next/1.1")
            .call()
        {
            if resp.status().is_success() {
                if let Ok(rows) = resp.body_mut().read_json::<Vec<serde_json::Value>>() {
                    for row in rows {
                        let cat = row["category"].as_str().unwrap_or("").to_string();
                        let uuid = row["UUID"].as_str().unwrap_or("").to_string();
                        if let Some(arr) = row["segment"].as_array() {
                            if arr.len() >= 2 {
                                let start = arr[0].as_f64().unwrap_or(0.0);
                                let end = arr[1].as_f64().unwrap_or(0.0);
                                if end > start + 0.4 {
                                    segments.push(SkipSegment {
                                        category: cat,
                                        start,
                                        end,
                                        uuid,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        segments.sort_by(|a, b| a.start.total_cmp(&b.start));
        if let Ok(mut guard) = cache().lock() {
            if guard.len() > 200 {
                guard.clear();
            }
            guard.insert(
                cache_key,
                CachedEntry {
                    fetched_at: Instant::now(),
                    segments: segments.clone(),
                },
            );
        }
        Ok(segments)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn urlencoding_minimal(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}
