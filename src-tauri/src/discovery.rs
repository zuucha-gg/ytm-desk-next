use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

#[derive(Serialize)]
pub struct Item {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) cover: String,
    #[serde(rename = "coverAlternatives", skip_serializing_if = "Vec::is_empty")]
    cover_alternatives: Vec<String>,
    kind: &'static str,
    #[serde(rename = "artistId", skip_serializing_if = "Option::is_none")]
    artist_id: Option<String>,
}

#[derive(Serialize)]
pub struct CollectionDetails {
    cover: String,
    #[serde(rename = "coverAlternatives", skip_serializing_if = "Vec::is_empty")]
    cover_alternatives: Vec<String>,
    tracks: Vec<Item>,
}

#[derive(Serialize)]
pub struct ArtistSection {
    title: String,
    kind: &'static str,
    items: Vec<Item>,
    #[serde(rename = "browseId", skip_serializing_if = "Option::is_none")]
    browse_id: Option<String>,
    #[serde(rename = "browseParams", skip_serializing_if = "Option::is_none")]
    browse_params: Option<String>,
    #[serde(rename = "playPlaylistId", skip_serializing_if = "Option::is_none")]
    play_playlist_id: Option<String>,
}

#[derive(Serialize)]
pub struct ArtistPage {
    id: String,
    name: String,
    banner: String,
    subscribers: String,
    #[serde(rename = "monthlyListeners")]
    monthly_listeners: String,
    #[serde(rename = "shufflePlaylistId", skip_serializing_if = "Option::is_none")]
    shuffle_playlist_id: Option<String>,
    #[serde(rename = "radioPlaylistId", skip_serializing_if = "Option::is_none")]
    radio_playlist_id: Option<String>,
    sections: Vec<ArtistSection>,
}

fn artwork(value: &Value) -> (String, Vec<String>) {
    fn collect(node: &Value, urls: &mut Vec<(u64, String)>) {
        if let Some(items) = node.as_array() {
            for item in items {
                collect(item, urls);
            }
            return;
        }
        let Some(object) = node.as_object() else { return };
        if let Some(raw) = object.get("url").and_then(Value::as_str) {
            let url = if raw.starts_with("//") { format!("https:{raw}") } else { raw.to_owned() };
            if url.starts_with("https://") && url.len() <= 4096 {
                urls.push((node["width"].as_u64().unwrap_or(0), url));
            }
        }
        for (key, child) in object {
            if matches!(key.as_str(), "thumbnail" | "thumbnails" | "sources" | "image")
                || (key.ends_with("Renderer") && key.to_ascii_lowercase().contains("thumbnail"))
            {
                collect(child, urls);
            }
        }
    }

    let mut urls = Vec::new();
    for key in ["thumbnailRenderer", "thumbnail", "thumbnails", "image"] {
        collect(&value[key], &mut urls);
    }
    // Pick a thumbnail large enough for the shelf without downloading the full-size header.
    urls.sort_by_key(|(width, _)| {
        if *width >= 220 { (0, *width) } else if *width > 0 { (1, 220 - width) } else { (2, 0) }
    });
    let mut seen = HashSet::new();
    let mut urls = urls.into_iter().map(|(_, url)| url).filter(|url| seen.insert(url.clone())).take(3);
    (urls.next().unwrap_or_default(), urls.collect())
}

#[derive(Serialize)]
pub struct Shelf {
    title: String,
    pub(crate) items: Vec<Item>,
}

pub(crate) fn request(endpoint: &str, mut body: Value) -> Result<Value, String> {
    body["context"] =
        json!({"client":{"clientName":"WEB_REMIX","clientVersion":"1.20251119.01.00","hl":"en"}});
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    agent
        .post(format!("https://music.youtube.com/youtubei/v1/{endpoint}"))
        .send_json(body)
        .map_err(|e| format!("音乐服务请求失败 · {e}"))?
        .body_mut()
        .with_config()
        .limit(8_000_000)
        .read_json()
        .map_err(|e| e.to_string())
}

fn runs(value: &Value) -> String {
    if let Some(text) = value.as_str().or_else(|| value["simpleText"].as_str()) {
        return text.to_owned();
    }
    value["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["text"].as_str())
        .collect()
}

fn card(raw: &Value) -> Option<Item> {
    let row = raw
        .get("musicTwoRowItemRenderer")
        .or_else(|| raw.get("musicResponsiveListItemRenderer"))
        .or_else(|| raw.get("musicMultiRowListItemRenderer"))
        .or_else(|| raw.get("playlistPanelVideoRenderer"))
        .or_else(|| raw.get("musicCardShelfRenderer"))
        .or_else(|| raw.get("musicNavigationButtonRenderer"))?;
    let cols = &row["flexColumns"];
    let text = |i: usize| &cols[i]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let title_field = row
        .get("title")
        .or_else(|| row.get("buttonText"))
        .unwrap_or_else(|| text(0));
    let title = runs(title_field);
    if title.is_empty() {
        return None;
    }
    let endpoints = [
        &row["navigationEndpoint"],
        &title_field["runs"][0]["navigationEndpoint"],
        &row["overlay"],
        &row["thumbnailOverlay"],
        &row["onTap"],
        &row["clickCommand"],
    ];
    let direct_video = row
        .pointer("/playlistItemData/videoId")
        .or_else(|| row.get("videoId"))
        .and_then(Value::as_str)
        .filter(|id| crate::catalog::valid_id(id));
    let browse = endpoints.iter().find_map(|node| {
        find_text(node, "browseId")
            .filter(|id| id.starts_with("MPRE") || id.starts_with("VL") || id.starts_with("UC"))
    });
    let video = endpoints
        .iter()
        .find_map(|node| find_text(node, "videoId").filter(|id| crate::catalog::valid_id(id)));
    let playlist = endpoints
        .iter()
        .find_map(|node| find_text(node, "playlistId"));
    let is_video = row
        .get("aspectRatio")
        .and_then(Value::as_str)
        .is_some_and(|r| r.contains("RECTANGLE"))
        || find_text(row, "musicVideoType").is_some_and(|t| t == "MUSIC_VIDEO_TYPE_OMV" || t == "MUSIC_VIDEO_TYPE_UGC");
    let (id, kind) = match (direct_video, browse, video, playlist) {
        (Some(id), _, _, _) | (_, None, Some(id), _) => {
            (id.to_owned(), if is_video { "video" } else { "song" })
        }
        (_, Some(id), _, _) => (
            id.to_owned(),
            if id.starts_with("UC") {
                "artist"
            } else if id.starts_with("MPRE") {
                "album"
            } else {
                "playlist"
            },
        ),
        (_, _, _, Some(id)) => (
            if id.starts_with("VL") {
                id.to_owned()
            } else {
                format!("VL{id}")
            },
            "playlist",
        ),
        _ => return None,
    };
    let artist_id = if kind == "artist" {
        Some(id.clone())
    } else {
        extract_artist_browse_id(row)
    };
    let (cover, cover_alternatives) = artwork(row);
    let detail_candidates = [
        row.get("subtitle").map(runs).unwrap_or_default(),
        runs(text(1)),
        row.get("shortBylineText").map(runs).unwrap_or_default(),
        row.get("longBylineText").map(runs).unwrap_or_default(),
        row.get("secondTitle").map(runs).unwrap_or_default(),
        runs(text(2)),
    ];
    let detail = detail_candidates
        .into_iter()
        .map(|s| s.trim().to_owned())
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    Some(Item {
        id,
        title,
        detail,
        cover,
        cover_alternatives,
        kind,
        artist_id,
    })
}

fn valid_channel_id(id: &str) -> bool {
    id.starts_with("UC")
        && id.len() >= 10
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn extract_artist_browse_id(node: &Value) -> Option<String> {
    let mut found = None;
    visit(node, "browseEndpoint", &mut |ep| {
        if found.is_some() {
            return;
        }
        let page_type = ep["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"]
            .as_str()
            .unwrap_or_default();
        if let Some(bid) = ep["browseId"].as_str().filter(|id| valid_channel_id(id)) {
            if page_type.is_empty() || page_type == "MUSIC_PAGE_TYPE_ARTIST" || page_type == "MUSIC_PAGE_TYPE_USER_CHANNEL" {
                found = Some(bid.to_owned());
            }
        }
    });
    found
}

fn find_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    if let Some(obj) = value.as_object() {
        return obj
            .get(key)
            .and_then(Value::as_str)
            .or_else(|| obj.values().find_map(|v| find_text(v, key)));
    }
    value.as_array()?.iter().find_map(|v| find_text(v, key))
}

fn items(rows: &Value) -> Vec<Item> {
    let mut seen = HashSet::new();
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(card)
        .filter(|i| seen.insert(i.id.clone()))
        .collect()
}

pub(crate) fn visit(value: &Value, key: &str, f: &mut impl FnMut(&Value)) {
    match value {
        Value::Object(map) => {
            if let Some(v) = map.get(key) {
                f(v)
            } else {
                for v in map.values() {
                    visit(v, key, f)
                }
            }
        }
        Value::Array(list) => {
            for v in list {
                visit(v, key, f)
            }
        }
        _ => {}
    }
}

#[tauri::command]
pub async fn radio_tracks(id: String) -> Result<Vec<Item>, String> {
    if !crate::catalog::valid_id(&id) {
        return Err("无效的歌曲编号".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let response = request("next", json!({"videoId": id, "playlistId": format!("RDAMVM{id}")}))?;
        let mut tracks = Vec::new();
        let mut seen = HashSet::from([id]);
        visit(&response, "playlistPanelVideoRenderer", &mut |row| {
            if tracks.len() < 25 {
                let raw = json!({"playlistPanelVideoRenderer": row});
                if let Some(item) = card(&raw).filter(|item| item.kind == "song" && seen.insert(item.id.clone())) {
                    tracks.push(item);
                }
            }
        });
        Ok(tracks)
    }).await.map_err(|error| error.to_string())?
}

pub(crate) fn home_shelves(j: &Value) -> Vec<Shelf> {
    let mut shelves = Vec::new();
    walk_shelves(j, &mut shelves);
    shelves
}

fn walk_shelves(value: &Value, shelves: &mut Vec<Shelf>) {
    if let Some(list) = value.as_array() {
        for child in list {
            walk_shelves(child, shelves);
        }
        return;
    }
    let Some(map) = value.as_object() else { return };
    for (key, child) in map {
        let (title, rows) = match key.as_str() {
            "musicCarouselShelfRenderer" => (
                runs(&child["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]),
                &child["contents"],
            ),
            "musicImmersiveCarouselShelfRenderer" => (
                {
                    let t1 = runs(&child["header"]["musicImmersiveCarouselShelfBasicHeaderRenderer"]["title"]);
                    if !t1.is_empty() {
                        t1
                    } else {
                        let t2 = runs(&child["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]);
                        if !t2.is_empty() { t2 } else { runs(&child["title"]) }
                    }
                },
                &child["contents"],
            ),
            "musicShelfRenderer" | "musicPlaylistShelfRenderer" => (runs(&child["title"]), &child["contents"]),
            "gridRenderer" => (
                runs(&child["header"]["gridHeaderRenderer"]["title"]),
                &child["items"],
            ),
            _ => {
                walk_shelves(child, shelves);
                continue;
            }
        };
        let cards = items(rows);
        if !cards.is_empty() {
            shelves.push(Shelf {
                title: if title.is_empty() {
                    "推荐".into()
                } else {
                    title
                },
                items: cards,
            });
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RichSuggestions {
    pub queries: Vec<String>,
    pub items: Vec<Item>,
}

#[tauri::command]
pub async fn search_suggestions(query: String) -> Result<Vec<String>, String> {
    Ok(search_suggestions_rich(query).await?.queries)
}

#[tauri::command]
pub async fn search_suggestions_rich(query: String) -> Result<RichSuggestions, String> {
    let query = query.trim().to_owned();
    if query.is_empty() || query.chars().count() > 160 {
        return Ok(RichSuggestions {
            queries: vec![],
            items: vec![],
        });
    }
    tauri::async_runtime::spawn_blocking(move || {
        let payload = request("music/get_search_suggestions", json!({"input":query}))?;
        let mut queries = Vec::new();
        visit(&payload, "searchSuggestionRenderer", &mut |row| {
            let text = runs(&row["suggestion"]);
            if !text.is_empty() && queries.len() < 8 && !queries.contains(&text) {
                queries.push(text)
            }
        });
        let mut entity_items = Vec::new();
        let mut seen_ids = HashSet::new();
        visit(&payload, "musicResponsiveListItemRenderer", &mut |row| {
            if entity_items.len() >= 6 {
                return;
            }
            let wrapped = Value::Array(vec![json!({ "musicResponsiveListItemRenderer": row })]);
            for item in items(&wrapped) {
                if !item.id.is_empty() && seen_ids.insert(item.id.clone()) {
                    entity_items.push(item);
                }
            }
        });
        Ok(RichSuggestions {
            queries,
            items: entity_items,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn browse_shelves(explore: bool, releases: Option<bool>) -> Result<Vec<Shelf>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let j = request(
            "browse",
            json!({"browseId":if releases.unwrap_or(false) {"FEmusic_new_releases_albums"} else if explore {"FEmusic_explore"} else {"FEmusic_home"}}),
        )?;
        let out = home_shelves(&j);
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn browse_explore_section(section: String) -> Result<Vec<Shelf>, String> {
    let browse_id = match section.as_str() {
        "explore" => "FEmusic_explore",
        "charts" => "FEmusic_charts",
        "moods" => "FEmusic_moods_and_genres",
        "releases" => "FEmusic_new_releases_albums",
        _ => return Err("未知的探索栏目".into()),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let j = request("browse", json!({"browseId": browse_id}))?;
        Ok(home_shelves(&j))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn discover_cards(query: String, kind: String) -> Result<Vec<Item>, String> {
    if query.trim().is_empty() || query.chars().count() > 200 {
        return Err("无效的查询".into());
    }
    if kind == "playlist" {
        return tauri::async_runtime::spawn_blocking(move || {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for p in [
                "EgeKAQQoAEABagoQAxAEEAoQCRAF",
                "EgeKAQQoADgBagwQDhAKEAMQBRAJEAQ%3D",
            ] {
                if let Ok(j) = request("search", json!({"query": &query, "params": p})) {
                    visit(&j, "musicShelfRenderer", &mut |s| {
                        for item in items(&s["contents"]) {
                            if !item.id.is_empty() && seen.insert(item.id.clone()) {
                                out.push(item);
                            }
                        }
                    });
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    let params = match kind.as_str() {
        "song" => "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
        "video" => "EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D",
        "album" => "EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D",
        "community" => "EgeKAQQoAEABagoQAxAEEAoQCRAF",
        "artist" => "EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D",
        _ => return Err("未知的栏目类型".into()),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let j = request("search", json!({"query":query,"params":params}))?;
        let mut out = Vec::new();
        visit(&j, "musicShelfRenderer", &mut |s| {
            out.extend(items(&s["contents"]))
        });
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn collection_tracks(id: String) -> Result<Vec<Item>, String> {
    Ok(collection_details(id).await?.tracks)
}

#[tauri::command]
pub async fn collection_details(id: String) -> Result<CollectionDetails, String> {
    if !(id.starts_with("VL") || id.starts_with("MPRE"))
        || id.len() > 180
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("无效的合辑".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let j = request("browse", json!({"browseId":id}))?;
        Ok(collection_from_response(&j))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn collection_from_response(j: &Value) -> CollectionDetails {
    let (mut cover, mut cover_alternatives) = (String::new(), Vec::new());
    let mut header_artist = String::new();
    for key in ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer", "musicImmersiveHeaderRenderer", "musicEditablePlaylistDetailHeaderRenderer"] {
        visit(j, key, &mut |header| {
            let h = if key == "musicEditablePlaylistDetailHeaderRenderer" && header.get("header").is_some() {
                &header["header"]["musicDetailHeaderRenderer"]
            } else {
                header
            };
            if cover.is_empty() {
                (cover, cover_alternatives) = artwork(header);
                if cover.is_empty() && key == "musicEditablePlaylistDetailHeaderRenderer" {
                    (cover, cover_alternatives) = artwork(h);
                }
            }
            if header_artist.is_empty() {
                let candidate = runs(&h["straplineTextOne"]);
                if !candidate.trim().is_empty() {
                    header_artist = candidate.trim().to_owned();
                } else {
                    let sub = runs(&h["subtitle"]);
                    let parts: Vec<&str> = sub
                        .split(['•', '·'])
                        .map(str::trim)
                        .filter(|p| !p.is_empty() && !matches!(*p, "Album" | "EP" | "Single" | "Playlist" | "专辑" | "单曲" | "播放列表" | "合辑") && !p.ends_with("年") && !p.chars().all(|c| c.is_ascii_digit()))
                        .collect();
                    if let Some(first) = parts.first() {
                        header_artist = (*first).to_owned();
                    }
                }
            }
        });
    }
    let mut tracks = Vec::new();
    for key in ["musicPlaylistShelfRenderer", "musicShelfRenderer"] {
        visit(j, key, &mut |s| {
            for mut track in items(&s["contents"]).into_iter().filter(|i| i.kind == "song") {
                if !header_artist.is_empty()
                    && (track.detail.trim().is_empty()
                        || track.detail.trim().ends_with("次播放")
                        || track.detail.trim().ends_with("plays")
                        || track.detail.trim().contains(':'))
                {
                    if track.detail.trim().is_empty() {
                        track.detail = header_artist.clone();
                    } else if !track.detail.contains(&header_artist) {
                        track.detail = format!("{header_artist} • {}", track.detail.trim());
                    }
                }
                tracks.push(track);
            }
        });
    }
    CollectionDetails { cover, cover_alternatives, tracks }
}

#[allow(dead_code)]
pub(crate) fn song_artist_fallback(video_id: &str) -> Option<String> {
    let next = request("next", json!({ "videoId": video_id })).ok()?;
    let mut found = None;
    visit(&next, "playlistPanelVideoRenderer", &mut |node| {
        if found.is_none() && node["videoId"].as_str() == Some(video_id) {
            let candidate = runs(&node["shortBylineText"]);
            if !candidate.trim().is_empty() {
                found = Some(candidate.trim().to_owned());
            }
        }
    });
    found
}

#[derive(Serialize)]
pub struct CommentItem {
    id: String,
    author: String,
    avatar: String,
    text: String,
    published: String,
    likes: String,
}

#[derive(Serialize)]
pub struct CommentsResult {
    total: String,
    comments: Vec<CommentItem>,
}

fn youtube_web_next(body: Value) -> Result<Value, String> {
    let mut payload = body;
    payload["context"] = json!({
        "client": {
            "clientName": "WEB",
            "clientVersion": "2.20250101.00.00",
            "hl": "zh-CN",
            "gl": "JP"
        }
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    agent
        .post("https://www.youtube.com/youtubei/v1/next")
        .send_json(payload)
        .map_err(|e| format!("留言服务请求失败 · {e}"))?
        .body_mut()
        .with_config()
        .limit(8_000_000)
        .read_json()
        .map_err(|e| e.to_string())
}

fn find_comments_continuation(next_json: &Value, newest_first: bool) -> Option<String> {
    let panels = next_json["engagementPanels"].as_array()?;
    let mut fallback = None;
    for panel in panels {
        let renderer = &panel["engagementPanelSectionListRenderer"];
        let id = renderer["panelIdentifier"].as_str().unwrap_or_default();
        if !id.contains("comment") {
            continue;
        }
        if newest_first {
            let mut sort_token = None;
            visit(renderer, "sortFilterSubMenuRenderer", &mut |menu| {
                if sort_token.is_none() {
                    if let Some(items) = menu["subMenuItems"].as_array() {
                        if let Some(second) = items.get(1) {
                            sort_token = second["serviceEndpoint"]["continuationCommand"]["token"]
                                .as_str()
                                .map(str::to_owned);
                        }
                    }
                }
            });
            if sort_token.is_some() {
                return sort_token;
            }
        }
        if fallback.is_none() {
            fallback = find_text(renderer, "token").map(str::to_owned);
        }
    }
    fallback
}

fn parse_comments_response(payload: &Value) -> CommentsResult {
    let mut total = String::new();
    visit(payload, "commentsHeaderRenderer", &mut |header| {
        if total.is_empty() {
            total = runs(&header["countText"]);
            if total.is_empty() {
                total = runs(&header["commentsCount"]);
            }
        }
    });

    let mut likes_by_key = std::collections::HashMap::<String, String>::new();
    visit(payload, "engagementToolbarStateEntityPayload", &mut |node| {
        if let Some(key) = node["key"].as_str() {
            let count = node["likeCountNotliked"]
                .as_str()
                .or_else(|| node["likeCount"].as_str())
                .unwrap_or_default()
                .trim();
            if !count.is_empty() && count != "0" {
                likes_by_key.insert(key.to_owned(), count.to_owned());
            }
        }
    });

    let mut comments = Vec::new();
    let mut seen = HashSet::new();

    // Modern YouTube Web comment entity payloads
    visit(payload, "commentEntityPayload", &mut |node| {
        if comments.len() >= 40 {
            return;
        }
        let id = node["properties"]["commentId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let text = node["properties"]["content"]["content"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if text.is_empty() || (!id.is_empty() && !seen.insert(id.clone())) {
            return;
        }
        let author = node["author"]["displayName"]
            .as_str()
            .unwrap_or("听众")
            .trim()
            .to_owned();
        let avatar = node["author"]["avatarThumbnailUrl"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let published = node["properties"]["publishedTime"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let toolbar_key = node["properties"]["toolbarStateKey"].as_str().unwrap_or_default();
        let likes = likes_by_key
            .get(toolbar_key)
            .cloned()
            .or_else(|| {
                node["toolbar"]["likeCountNotliked"]
                    .as_str()
                    .filter(|s| !s.is_empty() && *s != "0")
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        comments.push(CommentItem {
            id: if id.is_empty() { format!("c-{}", comments.len()) } else { id },
            author,
            avatar,
            text,
            published,
            likes,
        });
    });

    // Legacy commentRenderer fallback
    if comments.is_empty() {
        visit(payload, "commentRenderer", &mut |node| {
            if comments.len() >= 40 {
                return;
            }
            let id = node["commentId"].as_str().unwrap_or_default().to_owned();
            let text = runs(&node["contentText"]).trim().to_owned();
            if text.is_empty() || (!id.is_empty() && !seen.insert(id.clone())) {
                return;
            }
            let author = runs(&node["authorText"]).trim().to_owned();
            let (avatar, _) = artwork(&node["authorThumbnail"]);
            let published = runs(&node["publishedTimeText"]).trim().to_owned();
            let likes = runs(&node["voteCount"]).trim().to_owned();
            comments.push(CommentItem {
                id: if id.is_empty() { format!("c-{}", comments.len()) } else { id },
                author: if author.is_empty() { "听众".into() } else { author },
                avatar,
                text,
                published,
                likes,
            });
        });
    }

    CommentsResult { total, comments }
}

#[tauri::command]
pub async fn track_comments(id: String, sort: Option<String>) -> Result<CommentsResult, String> {
    if !crate::catalog::valid_id(&id) {
        return Err("当前曲目暂不支持留言加载".into());
    }
    let newest = sort.as_deref() == Some("newest");
    tauri::async_runtime::spawn_blocking(move || {
        let initial = youtube_web_next(json!({ "videoId": id }))?;
        let Some(token) = find_comments_continuation(&initial, newest) else {
            return Ok(CommentsResult {
                total: String::new(),
                comments: vec![],
            });
        };
        let page = youtube_web_next(json!({ "continuation": token }))?;
        Ok(parse_comments_response(&page))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod artwork_tests {
    use super::*;

    #[test]
    fn reads_nested_playlist_and_modern_image_sources() {
        let row = json!({
            "thumbnailRenderer": {},
            "thumbnail": {"croppedSquareThumbnailRenderer": {"thumbnail": {"thumbnails": [
                {"url": "//yt3.googleusercontent.com/small", "width": 120},
                {"url": "https://yt3.googleusercontent.com/large", "width": 360}
            ]}}},
            "image": {"sources": [
                {"url": "https://i.ytimg.com/medium", "width": 240},
                {"url": "https://i.ytimg.com/medium", "width": 240},
                {"url": "javascript:bad", "width": 240}
            ]}
        });
        let (cover, alternatives) = artwork(&row);
        assert_eq!(cover, "https://i.ytimg.com/medium");
        assert_eq!(alternatives, ["https://yt3.googleusercontent.com/large", "https://yt3.googleusercontent.com/small"]);
    }

    #[test]
    fn retrieves_the_album_header_and_tracks_together() {
        let response = json!({"header":{"musicResponsiveHeaderRenderer":{"thumbnail":{
            "musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":"https://yt3.googleusercontent.com/album","width":240}]}}
        }}}, "contents":{"musicPlaylistShelfRenderer":{"contents":[{
            "musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"12345678901"},"title":{"simpleText":"A song"}}
        }]}}});
        let details = collection_from_response(&response);
        assert_eq!(details.cover, "https://yt3.googleusercontent.com/album");
        assert_eq!(details.tracks[0].title, "A song");
    }

    #[test]
    fn parses_artist_page_header_and_sections() {
        let response = json!({
            "header": {
                "musicImmersiveHeaderRenderer": {
                    "title": {"runs": [{"text": "millsage"}]},
                    "monthlyListenerCount": {"runs": [{"text": "37.3万位每月观众"}]},
                    "subscriptionButton": {
                        "subscribeButtonRenderer": {
                            "subscriberCountText": {"runs": [{"text": "6.37万位订阅者"}]}
                        }
                    },
                    "playButton": {
                        "buttonRenderer": {
                            "navigationEndpoint": {"watchEndpoint": {"playlistId": "OLAK5uy_shuffle"}}
                        }
                    },
                    "startRadioButton": {
                        "buttonRenderer": {
                            "navigationEndpoint": {"watchEndpoint": {"playlistId": "RDAMPL_radio"}}
                        }
                    },
                    "thumbnail": {
                        "musicThumbnailRenderer": {
                            "thumbnail": {
                                "thumbnails": [
                                    {"url": "https://yt3.googleusercontent.com/small", "width": 200},
                                    {"url": "https://yt3.googleusercontent.com/banner", "width": 1440}
                                ]
                            }
                        }
                    }
                }
            },
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [
                                        {
                                            "musicShelfRenderer": {
                                                "title": {"runs": [{"text": "Top songs"}]},
                                                "bottomEndpoint": {"browseEndpoint": {"browseId": "VLOLAK_top", "params": "gg%3D"}},
                                                "contents": [
                                                    {"musicResponsiveListItemRenderer": {
                                                        "playlistItemData": {"videoId": "abcdefghijk"},
                                                        "title": {"runs": [{"text": "Odd Dice"}]},
                                                        "flexColumns": []
                                                    }}
                                                ]
                                            }
                                        },
                                        {
                                            "musicCarouselShelfRenderer": {
                                                "header": {"musicCarouselShelfBasicHeaderRenderer": {
                                                    "title": {"runs": [{"text": "Featured on"}]}
                                                }},
                                                "contents": [
                                                    {"musicTwoRowItemRenderer": {
                                                        "title": {"runs": [{"text": "QUEENS OF J-ROCK"}]},
                                                        "subtitle": {"runs": [{"text": "Playlist • YouTube Music"}]},
                                                        "navigationEndpoint": {"browseEndpoint": {"browseId": "VLRDCLAK5uy_123"}}
                                                    }}
                                                ]
                                            }
                                        },
                                        {
                                            "musicCarouselShelfRenderer": {
                                                "header": {"musicCarouselShelfBasicHeaderRenderer": {
                                                    "title": {"runs": [{"text": "Fans might also like"}]}
                                                }},
                                                "contents": [
                                                    {"musicTwoRowItemRenderer": {
                                                        "title": {"runs": [{"text": "MyGO!!!!!"}]},
                                                        "subtitle": {"runs": [{"text": "64.8万位每月观众"}]},
                                                        "navigationEndpoint": {"browseEndpoint": {"browseId": "UC_mygo_channel_1"}}
                                                    }}
                                                ]
                                            }
                                        }
                                    ]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let page = artist_page_from_response("UC_millsage_01", &response);
        assert_eq!(page.name, "millsage");
        assert_eq!(page.banner, "https://yt3.googleusercontent.com/banner");
        assert_eq!(page.subscribers, "6.37万位订阅者");
        assert_eq!(page.monthly_listeners, "37.3万位每月观众");
        assert_eq!(page.shuffle_playlist_id.as_deref(), Some("OLAK5uy_shuffle"));
        assert_eq!(page.radio_playlist_id.as_deref(), Some("RDAMPL_radio"));
        assert_eq!(page.sections.len(), 3);
        assert_eq!(page.sections[0].kind, "songs");
        assert_eq!(page.sections[0].browse_id.as_deref(), Some("VLOLAK_top"));
        assert_eq!(page.sections[1].kind, "playlists");
        assert_eq!(page.sections[2].kind, "artists");
        assert_eq!(page.sections[2].items[0].kind, "artist");
    }
}

fn best_large_artwork(node: &Value) -> String {
    let mut urls = Vec::<(u64, String)>::new();
    fn collect_all(v: &Value, urls: &mut Vec<(u64, String)>) {
        if let Some(arr) = v.as_array() {
            for c in arr {
                collect_all(c, urls);
            }
            return;
        }
        let Some(obj) = v.as_object() else { return };
        if let Some(raw) = obj.get("url").and_then(Value::as_str) {
            let url = if raw.starts_with("//") { format!("https:{raw}") } else { raw.to_owned() };
            if url.starts_with("https://") && url.len() <= 4096 {
                let w = obj.get("width").and_then(Value::as_u64).unwrap_or(0);
                urls.push((w, url));
            }
        }
        for child in obj.values() {
            collect_all(child, urls);
        }
    }
    collect_all(node, &mut urls);
    urls.sort_by(|a, b| b.0.cmp(&a.0));
    urls.into_iter().next().map(|(_, u)| u).unwrap_or_default()
}

fn artist_section_kind(title: &str, items: &[Item]) -> &'static str {
    let lower = title.to_lowercase();
    if lower.contains("fans might also like")
        || lower.contains("similar")
        || lower.contains("粉絲")
        || lower.contains("粉丝")
        || items.first().is_some_and(|i| i.kind == "artist")
    {
        "artists"
    } else if lower.contains("video")
        || lower.contains("影片")
        || lower.contains("视频")
        || lower.contains("live")
        || lower.contains("現場")
        || lower.contains("现场")
    {
        "videos"
    } else if lower.contains("featured on")
        || lower.contains("playlist")
        || lower.contains("播放清單")
        || lower.contains("播放列表")
        || lower.contains("精选收录")
        || lower.contains("精選收錄")
        || (!items.is_empty() && items.iter().all(|i| i.kind == "playlist"))
    {
        "playlists"
    } else if lower.contains("album")
        || lower.contains("single")
        || lower.contains("專輯")
        || lower.contains("专辑")
        || lower.contains("單曲")
        || lower.contains("单曲")
        || (!items.is_empty() && items.iter().all(|i| i.kind == "album"))
    {
        "albums"
    } else {
        "songs"
    }
}

fn artist_page_from_response(channel_id: &str, j: &Value) -> ArtistPage {
    let mut name = String::new();
    let mut banner = String::new();
    let mut subscribers = String::new();
    let mut monthly_listeners = String::new();
    let mut shuffle_playlist_id = None;
    let mut radio_playlist_id = None;

    for key in [
        "musicImmersiveHeaderRenderer",
        "musicVisualHeaderRenderer",
        "musicResponsiveHeaderRenderer",
        "musicDetailHeaderRenderer",
    ] {
        visit(j, key, &mut |h| {
            if name.is_empty() {
                name = runs(&h["title"]).trim().to_owned();
            }
            if banner.is_empty() {
                banner = best_large_artwork(&h["thumbnail"]);
                if banner.is_empty() {
                    banner = best_large_artwork(&h["foregroundThumbnail"]);
                }
            }
            if subscribers.is_empty() {
                subscribers = runs(&h["subscriptionButton"]["subscribeButtonRenderer"]["subscriberCountText"]).trim().to_owned();
                if subscribers.is_empty() {
                    subscribers = runs(&h["subscriptionButton"]["subscribeButtonRenderer"]["longSubscriberCountText"]).trim().to_owned();
                }
            }
            if monthly_listeners.is_empty() {
                monthly_listeners = runs(&h["monthlyListenerCount"]).trim().to_owned();
                if monthly_listeners.is_empty() {
                    let sub = runs(&h["subtitle"]).trim().to_owned();
                    if !sub.is_empty() {
                        monthly_listeners = sub;
                    }
                }
            }
            if shuffle_playlist_id.is_none() {
                shuffle_playlist_id = find_text(&h["playButton"], "playlistId").map(str::to_owned);
            }
            if radio_playlist_id.is_none() {
                radio_playlist_id = find_text(&h["startRadioButton"], "playlistId").map(str::to_owned);
            }
        });
    }

    let mut sections = Vec::new();
    fn collect_section(node: &Value, sections: &mut Vec<ArtistSection>) {
        if let Some(shelf) = node.get("musicShelfRenderer") {
            let title = runs(&shelf["title"]).trim().to_owned();
            let list = items(&shelf["contents"]);
            if !list.is_empty() {
                let browse_id = find_text(&shelf["bottomEndpoint"], "browseId").map(str::to_owned);
                let browse_params = find_text(&shelf["bottomEndpoint"], "params").map(str::to_owned);
                let kind = artist_section_kind(&title, &list);
                sections.push(ArtistSection {
                    title: if title.is_empty() { "热门歌曲".into() } else { title },
                    kind,
                    items: list,
                    browse_id,
                    browse_params,
                    play_playlist_id: None,
                });
            }
        } else if let Some(carousel) = node.get("musicCarouselShelfRenderer") {
            let header = &carousel["header"]["musicCarouselShelfBasicHeaderRenderer"];
            let title = runs(&header["title"]).trim().to_owned();
            let list = items(&carousel["contents"]);
            if !list.is_empty() {
                let more_ep = &header["moreContentButton"]["buttonRenderer"]["navigationEndpoint"];
                let browse_id = find_text(more_ep, "browseId")
                    .or_else(|| find_text(&header["title"], "browseId"))
                    .map(str::to_owned);
                let browse_params = find_text(more_ep, "params")
                    .or_else(|| find_text(&header["title"], "params"))
                    .map(str::to_owned);
                let play_playlist_id = find_text(more_ep, "playlistId").map(str::to_owned);
                let kind = artist_section_kind(&title, &list);
                sections.push(ArtistSection {
                    title: if title.is_empty() { "更多内容".into() } else { title },
                    kind,
                    items: list,
                    browse_id,
                    browse_params,
                    play_playlist_id,
                });
            }
        }
    }

    if let Some(tabs) = j["contents"]["singleColumnBrowseResultsRenderer"]["tabs"].as_array() {
        for tab in tabs {
            if let Some(contents) = tab["tabRenderer"]["content"]["sectionListRenderer"]["contents"].as_array() {
                for node in contents {
                    collect_section(node, &mut sections);
                }
            }
        }
    }
    if sections.is_empty() {
        visit(j, "sectionListRenderer", &mut |sl| {
            if let Some(contents) = sl["contents"].as_array() {
                for node in contents {
                    collect_section(node, &mut sections);
                }
            }
        });
    }

    ArtistPage {
        id: channel_id.to_owned(),
        name: if name.is_empty() { channel_id.to_owned() } else { name },
        banner,
        subscribers,
        monthly_listeners,
        shuffle_playlist_id,
        radio_playlist_id,
        sections,
    }
}

#[tauri::command]
pub async fn discover_artist(
    id_or_name: String,
    is_id: Option<bool>,
    video_id: Option<String>,
) -> Result<ArtistPage, String> {
    let input = id_or_name.trim().to_owned();
    if input.is_empty() || input.chars().count() > 200 {
        return Err("无效的艺人信息".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut channel_id = if is_id.unwrap_or_else(|| valid_channel_id(&input)) && valid_channel_id(&input) {
            input.clone()
        } else {
            String::new()
        };

        if channel_id.is_empty() {
            if let Some(vid) = video_id.as_deref().filter(|id| crate::catalog::valid_id(id)) {
                if let Ok(next_json) = request("next", json!({ "videoId": vid })) {
                    if let Some(cid) = extract_artist_browse_id(&next_json) {
                        channel_id = cid;
                    }
                }
            }
        }

        if channel_id.is_empty() {
            let search_json = request(
                "search",
                json!({ "query": input, "params": "EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D" }),
            )?;
            if let Some(cid) = extract_artist_browse_id(&search_json) {
                channel_id = cid;
            }
        }

        if !valid_channel_id(&channel_id) {
            return Err("未找到该艺人的主页".into());
        }

        let j = request("browse", json!({ "browseId": channel_id }))?;
        Ok(artist_page_from_response(&channel_id, &j))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn browse_section_more(browse_id: String, params: Option<String>) -> Result<Vec<Item>, String> {
    let bid = browse_id.trim().to_owned();
    if bid.is_empty()
        || bid.len() > 180
        || !bid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("无效的浏览编号".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut payload = json!({ "browseId": bid });
        if let Some(p) = params.filter(|s| !s.is_empty() && s.len() <= 200) {
            payload["params"] = json!(p);
        }
        let j = request("browse", payload)?;
        let mut out = Vec::new();
        for key in ["musicShelfRenderer", "musicPlaylistShelfRenderer", "gridRenderer"] {
            visit(&j, key, &mut |node| {
                if let Some(c) = node.get("contents").or_else(|| node.get("items")) {
                    out.extend(items(c));
                }
            });
        }
        let mut seen = HashSet::new();
        out.retain(|i| seen.insert(i.id.clone()));
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}
