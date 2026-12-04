use crate::{
    catalog::{Song, play_song, queue_path, valid_id},
    playback::{Command, Playback, QueueMode},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, ChildStdin, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
pub(crate) struct ListenTogether(Mutex<Option<LtRuntime>>);

type Input = Arc<Mutex<ChildStdin>>;

struct LtRuntime {
    child: Child,
    input: Input,
    state: Arc<Mutex<Value>>,
    sync_volume: Arc<AtomicBool>,
    #[allow(dead_code)]
    apply_gen: Arc<AtomicU64>,
    #[allow(dead_code)]
    suppress_until: Arc<Mutex<Instant>>,
}

fn default_state() -> Value {
    json!({
        "connectionState": "disconnected",
        "role": "none",
        "roomCode": "",
        "inviteCode": "",
        "serverUrl": "wss://metroserverx.meowery.eu/ws",
        "userId": "",
        "hostId": "",
        "users": [],
        "pendingJoins": [],
        "pendingSuggestions": [],
        "currentTrack": null,
        "isPlaying": false,
        "positionMs": 0,
        "lastUpdateMs": 0,
        "volume": 1.0,
        "queue": [],
        "revision": 0,
        "autoApprove": true,
        "syncVolume": false,
        "waitingApproval": false,
        "error": "",
        "statusMessage": ""
    })
}

fn send_cmd(input: &Input, value: Value) -> Result<(), String> {
    let mut guard = input.lock().map_err(|e| e.to_string())?;
    writeln!(guard, "{value}").map_err(|e| e.to_string())?;
    guard.flush().map_err(|e| e.to_string())
}

fn snapshot_to_track_json(song: &Song, duration_sec: Option<f64>) -> Value {
    json!({
        "id": song.id,
        "title": song.title,
        "artist": song.detail,
        "album": "",
        "duration": duration_sec.map(|d| (d.max(0.0) * 1000.0).round() as u64).unwrap_or(0),
        "thumbnail": song.cover
    })
}

fn build_queue_json(queue_songs: &[Option<Song>]) -> Vec<Value> {
    queue_songs
        .iter()
        .flatten()
        .filter(|s| valid_id(&s.id))
        .take(200)
        .map(|s| snapshot_to_track_json(s, None))
        .collect()
}

fn push_full_host_sync(app: &AppHandle, input: &Input, action: &str) {
    let playback = app.state::<Playback>().inner().clone();
    let Ok(snap) = playback.request_blocking(Command::Snapshot) else {
        return;
    };
    let Some(song) = snap.current_song.as_ref().filter(|s| valid_id(&s.id)) else {
        return;
    };
    let pos_ms = (snap.position.max(0.0) * 1000.0).round() as u64;
    let queue_items = build_queue_json(&snap.queue_songs);
    let _ = send_cmd(
        input,
        json!({
            "op": "playback_action",
            "action": action,
            "trackId": song.id,
            "position": pos_ms,
            "trackInfo": snapshot_to_track_json(song, snap.duration),
            "queue": queue_items,
            "volume": snap.volume,
        }),
    );
    if !snap.playing && action == "change_track" {
        let _ = send_cmd(
            input,
            json!({
                "op": "playback_action",
                "action": "pause",
                "trackId": song.id,
                "position": pos_ms,
            }),
        );
    }
}

fn apply_guest_sync(
    app: &AppHandle,
    input: &Input,
    sync: Value,
    apply_gen: &Arc<AtomicU64>,
    sync_volume: &Arc<AtomicBool>,
    suppress_until: &Arc<Mutex<Instant>>,
) {
    let gen_id = apply_gen.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    let input = Arc::clone(input);
    let gen_ref = Arc::clone(apply_gen);
    let sync_vol_ref = Arc::clone(sync_volume);
    let suppress_ref = Arc::clone(suppress_until);

    tauri::async_runtime::spawn(async move {
        let playback = app.state::<Playback>().inner().clone();
        let track_val = &sync["currentTrack"];
        let action_name = sync["action"].as_str().unwrap_or("");
        let target_id = sync["trackId"]
            .as_str()
            .filter(|s| valid_id(s))
            .or_else(|| track_val["id"].as_str().filter(|s| valid_id(s)))
            .map(|s| s.to_owned());

        let is_playing = sync["isPlaying"].as_bool().unwrap_or(false);
        let pos_ms = sync["positionMs"].as_u64().unwrap_or(0);
        let volume = sync["volume"].as_f64();

        if let Ok(mut guard) = suppress_ref.lock() {
            *guard = Instant::now() + Duration::from_millis(1800);
        }

        if let Some(vol) = volume.filter(|_| sync_vol_ref.load(Ordering::Relaxed)) {
            let _ = playback
                .request(Command::Volume((vol as f32).clamp(0.0, 1.0)))
                .await;
        }

        let Ok(snap) = playback.request(Command::Snapshot).await else {
            return;
        };
        if gen_ref.load(Ordering::Relaxed) != gen_id {
            return;
        }

        let current_id = snap.current_song.as_ref().map(|s| s.id.as_str());
        if let Some(tid) = target_id {
            let need_switch = current_id != Some(tid.as_str());
            if need_switch {
                let info = if track_val["id"].as_str() == Some(tid.as_str()) {
                    track_val
                } else {
                    &sync["trackInfo"]
                };
                let mut title = info["title"].as_str().unwrap_or("").trim().to_owned();
                let mut artist = info["artist"].as_str().unwrap_or("").trim().to_owned();
                let thumb = info["thumbnail"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_owned())
                    .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{tid}/hqdefault.jpg"));

                if title.is_empty() || title == tid {
                    let looked = crate::phone::lookup_song(tid.clone()).await;
                    if gen_ref.load(Ordering::Relaxed) != gen_id {
                        return;
                    }
                    if !looked.title.is_empty() {
                        title = looked.title;
                    }
                    if artist.is_empty() && !looked.detail.is_empty() {
                        artist = looked.detail;
                    }
                }
                if title.is_empty() {
                    title = tid.clone();
                }

                let song = Song {
                    id: tid.clone(),
                    title,
                    detail: artist,
                    cover: thumb,
                };
                let load_started = Instant::now();
                if play_song(app.clone(), song, playback.clone()).await.is_ok() {
                    if gen_ref.load(Ordering::Relaxed) != gen_id {
                        return;
                    }
                    let target_ms = if is_playing {
                        pos_ms
                            .saturating_add(load_started.elapsed().as_millis() as u64)
                            .saturating_add(250)
                    } else {
                        pos_ms
                    };
                    if target_ms > 500 {
                        let _ = playback.request(Command::Seek(target_ms as f64 / 1000.0)).await;
                    }
                    if !is_playing {
                        let _ = playback.request(Command::Pause).await;
                    }
                    let _ = send_cmd(&input, json!({"op": "buffer_ready", "trackId": tid}));
                    let _ = app.emit("lt-playback-synced", ());
                }
                return;
            }
        }

        // Same track: reconcile play/pause and seek drift
        let mut changed = false;
        if action_name == "pause" || (!is_playing && snap.playing) {
            let _ = playback.request(Command::Pause).await;
            changed = true;
        } else if (action_name == "play" || is_playing) && !snap.playing {
            let _ = playback.request(Command::Resume).await;
            changed = true;
        }

        let local_ms = (snap.position.max(0.0) * 1000.0).round() as i64;
        let diff_ms = (pos_ms as i64 - local_ms).abs();
        if diff_ms > 350 {
            let _ = playback.request(Command::Seek(pos_ms as f64 / 1000.0)).await;
            changed = true;
        }
        if changed {
            let _ = app.emit("lt-playback-synced", ());
        }
    });
}

fn ensure_lt(
    app: &AppHandle,
    lt: &State<'_, ListenTogether>,
) -> Result<(Input, Arc<Mutex<Value>>, Arc<AtomicBool>), String> {
    let mut guard = lt.0.lock().map_err(|e| e.to_string())?;
    if let Some(rt) = guard.as_mut() {
        if rt.child.try_wait().map_err(|e| e.to_string())?.is_none() {
            return Ok((
                Arc::clone(&rt.input),
                Arc::clone(&rt.state),
                Arc::clone(&rt.sync_volume),
            ));
        }
    }

    let mut script = app
        .path()
        .resource_dir()
        .map_err(|e| e.to_string())?
        .join("connect/lt-bridge.cjs");
    if !script.is_file() {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let alt = dir.join("connect/lt-bridge.cjs");
                if alt.is_file() {
                    script = alt;
                }
            }
        }
    }
    if !script.is_file() {
        return Err("找不到共同收听组件 (connect/lt-bridge.cjs)。".into());
    }

    let node_bin = crate::runtime_deps::ensure_node_exe(app)
        .map_err(|e| format!("共同收听运行库自动安装失败：{e}"))?;

    let mut cmd = std::process::Command::new(&node_bin);
    cmd.creation_flags(0x08000000)
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        cmd.env("HTTP_PROXY", &proxy_url).env("HTTPS_PROXY", &proxy_url);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动共同收听服务：{e}"))?;

    let input = Arc::new(Mutex::new(child.stdin.take().ok_or("共同收听输入不可用")?));
    let stdout = child.stdout.take().ok_or("共同收听输出不可用")?;
    let state = Arc::new(Mutex::new(default_state()));
    let sync_volume = Arc::new(AtomicBool::new(false));
    let apply_gen = Arc::new(AtomicU64::new(1));
    let suppress_until = Arc::new(Mutex::new(Instant::now()));

    // Stdout event pump
    {
        let app_handle = app.clone();
        let worker_input = Arc::clone(&input);
        let worker_state = Arc::clone(&state);
        let worker_sync_vol = Arc::clone(&sync_volume);
        let worker_gen = Arc::clone(&apply_gen);
        let worker_suppress = Arc::clone(&suppress_until);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(event) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                match event["type"].as_str() {
                    Some("state") => {
                        let mut st = event["state"].clone();
                        if let Some(obj) = st.as_object_mut() {
                            obj.insert(
                                "syncVolume".into(),
                                json!(worker_sync_vol.load(Ordering::Relaxed)),
                            );
                        }
                        if let Ok(mut guard) = worker_state.lock() {
                            *guard = st;
                        }
                    }
                    Some("host-sync-needed") => {
                        push_full_host_sync(&app_handle, &worker_input, "change_track");
                    }
                    Some("apply-sync") => {
                        apply_guest_sync(
                            &app_handle,
                            &worker_input,
                            event["sync"].clone(),
                            &worker_gen,
                            &worker_sync_vol,
                            &worker_suppress,
                        );
                    }
                    _ => {}
                }
            }
        });
    }

    // Host playback monitor thread (broadcasts host track/play/pause/seek changes every 450ms)
    {
        let app_handle = app.clone();
        let monitor_input = Arc::clone(&input);
        let monitor_state = Arc::clone(&state);
        let monitor_suppress = Arc::clone(&suppress_until);
        std::thread::spawn(move || {
            let mut prev_track: Option<String> = None;
            let mut prev_playing: Option<bool> = None;
            let mut prev_pos: f64 = 0.0;
            let mut prev_vol: f32 = -1.0;
            let mut prev_tick = Instant::now();
            let mut last_heartbeat = Instant::now();

            loop {
                std::thread::sleep(Duration::from_millis(450));
                if Arc::strong_count(&monitor_input) <= 1 {
                    break;
                }
                let role = monitor_state
                    .lock()
                    .ok()
                    .and_then(|s| s["role"].as_str().map(|r| r.to_owned()))
                    .unwrap_or_default();
                if role != "host" {
                    prev_track = None;
                    prev_playing = None;
                    prev_tick = Instant::now();
                    last_heartbeat = Instant::now();
                    continue;
                }
                if monitor_suppress
                    .lock()
                    .ok()
                    .is_some_and(|until| Instant::now() < *until)
                {
                    continue;
                }

                let playback = app_handle.state::<Playback>().inner().clone();
                let Ok(snap) = playback.request_blocking(Command::Snapshot) else {
                    continue;
                };
                let cur_id = snap
                    .current_song
                    .as_ref()
                    .filter(|s| valid_id(&s.id))
                    .map(|s| s.id.clone());
                let Some(tid) = cur_id else {
                    continue;
                };
                let elapsed = prev_tick.elapsed().as_secs_f64();
                prev_tick = Instant::now();
                let pos_ms = (snap.position.max(0.0) * 1000.0).round() as u64;

                if prev_track.as_deref() != Some(tid.as_str()) {
                    prev_track = Some(tid.clone());
                    prev_playing = Some(snap.playing);
                    prev_pos = snap.position;
                    last_heartbeat = Instant::now();
                    push_full_host_sync(&app_handle, &monitor_input, "change_track");
                    continue;
                }

                if prev_playing != Some(snap.playing) {
                    prev_playing = Some(snap.playing);
                    prev_pos = snap.position;
                    last_heartbeat = Instant::now();
                    let _ = send_cmd(
                        &monitor_input,
                        json!({
                            "op": "playback_action",
                            "action": if snap.playing { "play" } else { "pause" },
                            "trackId": tid,
                            "position": pos_ms,
                        }),
                    );
                } else {
                    let expected = if snap.playing {
                        prev_pos + elapsed * (snap.speed as f64)
                    } else {
                        prev_pos
                    };
                    let jumped = (snap.position - expected).abs() > 1.2;
                    let heartbeat = snap.playing && last_heartbeat.elapsed() >= Duration::from_secs(4);
                    if jumped || heartbeat {
                        last_heartbeat = Instant::now();
                        let _ = send_cmd(
                            &monitor_input,
                            json!({
                                "op": "playback_action",
                                "action": if jumped { "seek" } else { "play" },
                                "trackId": tid,
                                "position": pos_ms,
                            }),
                        );
                    }
                    prev_pos = snap.position;
                }

                if prev_vol >= 0.0 && (snap.volume - prev_vol).abs() > 0.03 {
                    let _ = send_cmd(
                        &monitor_input,
                        json!({
                            "op": "playback_action",
                            "action": "set_volume",
                            "trackId": tid,
                            "volume": snap.volume,
                        }),
                    );
                }
                prev_vol = snap.volume;
            }
        });
    }

    *guard = Some(LtRuntime {
        child,
        input: Arc::clone(&input),
        state: Arc::clone(&state),
        sync_volume: Arc::clone(&sync_volume),
        apply_gen,
        suppress_until,
    });

    Ok((input, state, sync_volume))
}

#[tauri::command]
pub(crate) fn lt_status(lt: State<'_, ListenTogether>) -> Result<Value, String> {
    let guard = lt.0.lock().map_err(|e| e.to_string())?;
    let Some(rt) = guard.as_ref() else {
        return Ok(default_state());
    };
    let mut st = rt.state.lock().map_err(|e| e.to_string())?.clone();
    if let Some(obj) = st.as_object_mut() {
        obj.insert(
            "syncVolume".into(),
            json!(rt.sync_volume.load(Ordering::Relaxed)),
        );
    }
    Ok(st)
}

#[tauri::command]
pub(crate) fn lt_create_room(
    app: AppHandle,
    username: String,
    server_url: Option<String>,
    lt: State<'_, ListenTogether>,
) -> Result<Value, String> {
    let (input, state, _) = ensure_lt(&app, &lt)?;
    send_cmd(
        &input,
        json!({
            "op": "create_room",
            "username": username,
            "serverUrl": server_url
        }),
    )?;
    state.lock().map(|s| s.clone()).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn lt_join_room(
    app: AppHandle,
    invite_code: String,
    username: String,
    lt: State<'_, ListenTogether>,
) -> Result<Value, String> {
    let (input, state, _) = ensure_lt(&app, &lt)?;
    send_cmd(
        &input,
        json!({
            "op": "join_room",
            "inviteCode": invite_code,
            "username": username
        }),
    )?;
    state.lock().map(|s| s.clone()).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn lt_leave_room(lt: State<'_, ListenTogether>) -> Result<Value, String> {
    let guard = lt.0.lock().map_err(|e| e.to_string())?;
    let Some(rt) = guard.as_ref() else {
        return Ok(default_state());
    };
    send_cmd(&rt.input, json!({"op": "leave_room"}))?;
    let reset = default_state();
    if let Ok(mut st) = rt.state.lock() {
        *st = reset.clone();
    }
    Ok(reset)
}

#[tauri::command]
pub(crate) fn lt_approve_join(user_id: String, lt: State<'_, ListenTogether>) -> Result<(), String> {
    let guard = lt.0.lock().map_err(|e| e.to_string())?;
    let rt = guard.as_ref().ok_or("共同收听未启动")?;
    send_cmd(&rt.input, json!({"op": "approve_join", "userId": user_id}))
}

#[tauri::command]
pub(crate) fn lt_reject_join(
    user_id: String,
    reason: Option<String>,
    lt: State<'_, ListenTogether>,
) -> Result<(), String> {
    let guard = lt.0.lock().map_err(|e| e.to_string())?;
    let rt = guard.as_ref().ok_or("共同收听未启动")?;
    send_cmd(
        &rt.input,
        json!({"op": "reject_join", "userId": user_id, "reason": reason}),
    )
}

#[tauri::command]
pub(crate) fn lt_kick_user(user_id: String, lt: State<'_, ListenTogether>) -> Result<(), String> {
    let guard = lt.0.lock().map_err(|e| e.to_string())?;
    let rt = guard.as_ref().ok_or("共同收听未启动")?;
    send_cmd(&rt.input, json!({"op": "kick_user", "userId": user_id}))
}

#[tauri::command]
pub(crate) fn lt_transfer_host(
    new_host_id: String,
    lt: State<'_, ListenTogether>,
) -> Result<(), String> {
    let guard = lt.0.lock().map_err(|e| e.to_string())?;
    let rt = guard.as_ref().ok_or("共同收听未启动")?;
    send_cmd(
        &rt.input,
        json!({"op": "transfer_host", "newHostId": new_host_id}),
    )
}

#[tauri::command]
pub(crate) async fn lt_suggest_current(
    app: AppHandle,
    lt: State<'_, ListenTogether>,
) -> Result<(), String> {
    let playback = app.state::<Playback>().inner().clone();
    let snap = playback.request(Command::Snapshot).await?;
    let song = snap
        .current_song
        .as_ref()
        .filter(|s| valid_id(&s.id))
        .ok_or("当前没有可推荐给主持人的在线歌曲")?;
    let input = {
        let guard = lt.0.lock().map_err(|e| e.to_string())?;
        let rt = guard.as_ref().ok_or("尚未加入任何房间")?;
        Arc::clone(&rt.input)
    };
    send_cmd(
        &input,
        json!({
            "op": "suggest_track",
            "trackInfo": snapshot_to_track_json(song, snap.duration)
        }),
    )
}

#[tauri::command]
pub(crate) async fn lt_approve_suggestion(
    suggestion_id: String,
    track: Option<Value>,
    app: AppHandle,
    lt: State<'_, ListenTogether>,
) -> Result<(), String> {
    let input = {
        let guard = lt.0.lock().map_err(|e| e.to_string())?;
        let rt = guard.as_ref().ok_or("共同收听未启动")?;
        Arc::clone(&rt.input)
    };
    send_cmd(
        &input,
        json!({"op": "approve_suggestion", "suggestionId": suggestion_id}),
    )?;
    if let Some(info) = track {
        if let Some(tid) = info["id"].as_str().filter(|s| valid_id(s)) {
            let song = Song {
                id: tid.to_owned(),
                title: info["title"].as_str().unwrap_or(tid).to_owned(),
                detail: info["artist"].as_str().unwrap_or("").to_owned(),
                cover: info["thumbnail"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_owned())
                    .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{tid}/hqdefault.jpg")),
            };
            if let Ok(path) = queue_path(&app, &song.id) {
                let playback = app.state::<Playback>().inner().clone();
                let _ = playback
                    .request(Command::QueueOnline(
                        vec![(path, song)],
                        QueueMode::Next,
                        0,
                        false,
                        None,
                    ))
                    .await;
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn lt_reject_suggestion(
    suggestion_id: String,
    lt: State<'_, ListenTogether>,
) -> Result<(), String> {
    let guard = lt.0.lock().map_err(|e| e.to_string())?;
    let rt = guard.as_ref().ok_or("共同收听未启动")?;
    send_cmd(
        &rt.input,
        json!({"op": "reject_suggestion", "suggestionId": suggestion_id}),
    )
}

#[tauri::command]
pub(crate) fn lt_request_sync(
    app: AppHandle,
    lt: State<'_, ListenTogether>,
) -> Result<(), String> {
    let guard = lt.0.lock().map_err(|e| e.to_string())?;
    let rt = guard.as_ref().ok_or("尚未连接共同收听")?;
    let role = rt
        .state
        .lock()
        .ok()
        .and_then(|s| s["role"].as_str().map(|r| r.to_owned()))
        .unwrap_or_default();
    if role == "host" {
        let input = Arc::clone(&rt.input);
        std::thread::spawn(move || push_full_host_sync(&app, &input, "change_track"));
        Ok(())
    } else {
        send_cmd(&rt.input, json!({"op": "request_sync"}))
    }
}

#[tauri::command]
pub(crate) fn lt_set_options(
    app: AppHandle,
    auto_approve: Option<bool>,
    sync_volume: Option<bool>,
    lt: State<'_, ListenTogether>,
) -> Result<(), String> {
    let (input, _, sync_vol) = ensure_lt(&app, &lt)?;
    if let Some(enabled) = auto_approve {
        send_cmd(&input, json!({"op": "set_auto_approve", "enabled": enabled}))?;
    }
    if let Some(sv) = sync_volume {
        sync_vol.store(sv, Ordering::Relaxed);
        send_cmd(&input, json!({"op": "status"}))?;
    }
    Ok(())
}
