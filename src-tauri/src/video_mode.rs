use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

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
pub struct VideoDetails {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub views: String,
    pub description: String,
    pub duration_sec: f64,
    pub thumbnail: String,
    pub streams: Vec<VideoStream>,
    pub hls_url: Option<String>,
    pub fallback_embed_url: String,
    pub likes: Option<u64>,
    pub dislikes: Option<u64>,
    pub sponsor_segments: Vec<SponsorSegment>,
    pub related: Vec<VideoItem>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .new_agent()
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
            for key in ["videoRenderer", "compactVideoRenderer"] {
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

fn resolve_player_streams(video_id: &str) -> (String, String, String, String, f64, Vec<VideoStream>, Option<String>) {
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
                    streams.push(VideoStream {
                        label,
                        url: url.to_owned(),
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
    (title, channel, views, description, duration_sec, streams, hls_url)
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
        let (title, channel, views, description, duration_sec, streams, hls_url) =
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
