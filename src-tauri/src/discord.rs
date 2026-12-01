use crate::playback::Snapshot;
use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use serde::Deserialize;
use std::{
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const APPLICATION_ID: &str = "1564484730005626991";
const PROVIDER_BADGE_URL: &str = "https://music.youtube.com/img/favicon_144.png";

#[derive(Clone, PartialEq)]
struct TrackActivity {
    id: String,
    app_name: Option<String>,
    status_display: String,
    line1: Option<String>,
    line2: Option<String>,
    line3: Option<String>,
    times: Option<(i64, i64)>,
    cover: Option<String>,
    badge_label: String,
    options: Options,
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Options {
    hide_details: bool,
    status_display: String,
    custom_app_name: String,
    line1: String,
    line2: String,
    show_cover: bool,
    provider_badge: bool,
    line3: String,
    show_progress: bool,
    title_link: bool,
    status_link: bool,
    cover_link: bool,
    button1: String,
    button2: String,
    // Legacy field kept for smooth migration from <= 0.8.2 configs
    watch_button: Option<bool>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            hide_details: false,
            status_display: "state".into(),
            custom_app_name: String::new(),
            line1: "title".into(),
            line2: "artist".into(),
            show_cover: true,
            provider_badge: true,
            line3: "album".into(),
            show_progress: true,
            title_link: false,
            status_link: false,
            cover_link: false,
            button1: "ytm".into(),
            button2: "none".into(),
            watch_button: None,
        }
    }
}

impl Options {
    fn normalized(mut self) -> Self {
        if let Some(legacy_watch) = self.watch_button.take() {
            if !legacy_watch && self.button1 == "ytm" {
                self.button1 = "none".into();
            }
        }
        self.custom_app_name = self
            .custom_app_name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        self
    }

    fn effective_button1(&self) -> &str {
        self.button1.as_str()
    }

    fn effective_button2(&self) -> &str {
        self.button2.as_str()
    }
}

#[derive(Default)]
struct State {
    enabled: bool,
    hide_paused: bool,
    options: Options,
    activity: Option<TrackActivity>,
}

pub(crate) struct Presence(Arc<Mutex<State>>);

impl Presence {
    pub(crate) fn spawn() -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let worker = Arc::clone(&state);
        thread::spawn(move || run(worker));
        Self(state)
    }

    fn configure(&self, enabled: bool, show_paused: bool, options: Option<Options>) {
        if let Ok(mut state) = self.0.lock() {
            state.enabled = enabled;
            state.hide_paused = !show_paused;
            if let Some(options) = options {
                state.options = options.normalized();
            }
            if !enabled {
                state.activity = None;
            }
        }
    }

    pub(crate) fn update(&self, playback: &Snapshot) {
        let Ok(mut state) = self.0.lock() else { return };
        if !state.enabled || (state.hide_paused && !playback.playing) {
            state.activity = None;
            return;
        }
        let opts = state.options.clone();
        let app_name = (!opts.custom_app_name.is_empty()).then(|| opts.custom_app_name.clone());
        let badge_label = app_name.clone().unwrap_or_else(|| "YTM Desk Next".into());

        state.activity = playback.current_song.as_ref().map(|song| {
            if opts.hide_details {
                return TrackActivity {
                    id: song.id.clone(),
                    app_name: app_name.clone(),
                    status_display: "name".into(),
                    line1: Some("正在播放音乐".into()),
                    line2: None,
                    line3: None,
                    times: None,
                    cover: None,
                    badge_label: badge_label.clone(),
                    options: opts.clone(),
                };
            }

            let artist = crate::lyrics::artist_name(&song.detail);
            let album = album_name(&song.detail).unwrap_or(&song.title);
            let status = if playback.playing { "正在听" } else { "已暂停" };
            let status_artist = if artist.is_empty() {
                status.to_owned()
            } else {
                format!("{status} · {artist}")
            };

            let pick_line = |kind: &str| -> Option<String> {
                match kind {
                    "title" => Some(field(&song.title)),
                    "artist" => (!artist.is_empty()).then(|| field(artist)),
                    "album" => (!album.is_empty()).then(|| field(album)),
                    "statusArtist" => Some(field(&status_artist)),
                    "none" => None,
                    _ => Some(field(&song.title)),
                }
            };

            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |value| value.as_secs_f64() as i64);
            let times = playback
                .duration
                .filter(|length| {
                    opts.show_progress && playback.playing && *length > playback.position
                })
                .map(|length| {
                    let start = now - playback.position.max(0.0).round() as i64;
                    (start, now + (length - playback.position).round() as i64)
                });

            TrackActivity {
                id: song.id.clone(),
                app_name,
                status_display: opts.status_display.clone(),
                line1: pick_line(&opts.line1),
                line2: pick_line(&opts.line2),
                line3: pick_line(&opts.line3),
                times,
                cover: opts
                    .show_cover
                    .then(|| cover_url(&song.cover))
                    .flatten(),
                badge_label,
                options: opts,
            }
        });
    }
}

fn album_name(detail: &str) -> Option<&str> {
    let mut parts = detail
        .split(['•', '·'])
        .map(str::trim)
        .filter(|part| {
            !part.is_empty() && !matches!(*part, "Song" | "Video" | "歌曲" | "音乐视频" | "影片")
        });
    let _artist = parts.next()?;
    parts.find(|part| {
        let is_duration = part.contains(':') && part.bytes().all(|b| b.is_ascii_digit() || b == b':');
        let is_views = part.ends_with("plays") || part.ends_with("次播放") || part.ends_with("次观看");
        !is_duration && !is_views
    })
}

#[tauri::command]
pub(crate) async fn set_discord_presence(
    enabled: bool,
    show_paused: Option<bool>,
    options: Option<Options>,
    presence: tauri::State<'_, Presence>,
    playback: tauri::State<'_, crate::playback::Playback>,
) -> Result<(), String> {
    presence.configure(enabled, show_paused.unwrap_or(true), options);
    presence.update(&playback.request(crate::playback::Command::Snapshot).await?);
    Ok(())
}

pub(crate) fn cover_url(value: &str) -> Option<String> {
    let url = url::Url::parse(value).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !["ytimg.com", "googleusercontent.com", "ggpht.com"]
            .into_iter()
            .any(|domain| {
                host == domain
                    || host
                        .strip_suffix(domain)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            })
    {
        return None;
    }
    Some(url.to_string())
}

fn field(value: &str) -> String {
    let cropped: String = value
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    match cropped.chars().count() {
        0 => "YTM Desk".into(),
        1 => format!("{cropped} ♪"),
        _ => cropped,
    }
}

fn build_button<'a>(kind: &str, ytm_url: &'a str, yt_url: &'a str) -> Option<activity::Button<'a>> {
    match kind {
        "ytm" => Some(activity::Button::new("Listen on YouTube Music", ytm_url)),
        "youtube" => Some(activity::Button::new("Watch on YouTube", yt_url)),
        "app" => Some(activity::Button::new("Get YTM Desk Next", "https://music.youtube.com/")),
        _ => None,
    }
}

fn run(state: Arc<Mutex<State>>) {
    let mut client = DiscordIpcClient::new(APPLICATION_ID);
    let mut connected = false;
    let mut previous: Option<TrackActivity> = None;
    loop {
        let current = state.lock().ok().and_then(|state| state.activity.clone());
        if let Some(track) = current {
            if !connected {
                connected = client.connect().is_ok();
            }
            if connected
                && !previous
                    .as_ref()
                    .is_some_and(|previous| similar(previous, &track))
            {
                let ytm_url = format!("https://music.youtube.com/watch?v={}", track.id);
                let yt_url = format!("https://www.youtube.com/watch?v={}", track.id);
                let mut value = activity::Activity::new().activity_type(activity::ActivityType::Listening);
                if let Some(name) = &track.app_name {
                    value = value.name(name.as_str());
                }
                let display = match track.status_display.as_str() {
                    "details" => activity::StatusDisplayType::Details,
                    "name" => activity::StatusDisplayType::Name,
                    _ => activity::StatusDisplayType::State,
                };
                value = value.status_display_type(display);

                if !track.options.hide_details {
                    if let Some(line1) = &track.line1 {
                        value = value.details(line1.as_str());
                        if track.options.title_link {
                            value = value.details_url(ytm_url.as_str());
                        }
                    }
                    if let Some(line2) = &track.line2 {
                        value = value.state(line2.as_str());
                        if track.options.status_link {
                            value = value.state_url(ytm_url.as_str());
                        }
                    }
                    if let Some(cover) = &track.cover {
                        let mut assets = activity::Assets::new().large_image(cover.as_str());
                        if let Some(line3) = &track.line3 {
                            assets = assets.large_text(line3.as_str());
                        }
                        if track.options.cover_link {
                            assets = assets.large_url(ytm_url.as_str());
                        }
                        if track.options.provider_badge {
                            assets = assets
                                .small_image(PROVIDER_BADGE_URL)
                                .small_text(track.badge_label.as_str());
                        }
                        value = value.assets(assets);
                    }
                    let mut buttons = Vec::new();
                    if let Some(b1) = build_button(track.options.effective_button1(), &ytm_url, &yt_url) {
                        buttons.push(b1);
                    }
                    if let Some(b2) = build_button(track.options.effective_button2(), &ytm_url, &yt_url) {
                        buttons.push(b2);
                    }
                    if !buttons.is_empty() {
                        value = value.buttons(buttons);
                    }
                    if let Some((start, end)) = track.times {
                        value = value.timestamps(activity::Timestamps::new().start(start).end(end));
                    }
                } else if let Some(line1) = &track.line1 {
                    value = value.details(line1.as_str());
                }

                if client.set_activity(value).is_ok() {
                    previous = Some(track);
                } else {
                    let _ = client.close();
                    connected = false;
                    previous = None;
                }
            }
        } else if connected {
            let _ = client.clear_activity();
            let _ = client.close();
            connected = false;
            previous = None;
        }
        thread::sleep(Duration::from_secs(if connected { 2 } else { 5 }));
    }
}

fn similar(previous: &TrackActivity, next: &TrackActivity) -> bool {
    previous.id == next.id
        && previous.app_name == next.app_name
        && previous.status_display == next.status_display
        && previous.line1 == next.line1
        && previous.line2 == next.line2
        && previous.line3 == next.line3
        && previous.cover == next.cover
        && previous.options == next.options
        && match (previous.times, next.times) {
            (Some((a, c)), Some((b, d))) => a.abs_diff(b) <= 2 && c.abs_diff(d) <= 2,
            (None, None) => true,
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_legacy_watch_button_and_extracts_album() {
        let legacy: Options = serde_json::from_str(r#"{"watchButton":false}"#).unwrap();
        assert_eq!(legacy.normalized().button1, "none");
        assert_eq!(
            album_name("Song • cinnamons • summertime • 4:12"),
            Some("summertime")
        );
        assert_eq!(album_name("Song • Artist • 3:45"), None);
    }
}
