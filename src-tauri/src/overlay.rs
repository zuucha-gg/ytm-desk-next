use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl,
    WebviewWindowBuilder,
};

fn default_align() -> String {
    "center".into()
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct OverlayConfig {
    pub enabled: bool,
    pub font_size: u32,
    pub opacity: u32,
    pub bg_opacity: u32,
    pub color: String,
    pub width: u32,
    pub layout: String,
    #[serde(default = "default_align")]
    pub align: String,
    pub show_translation: bool,
    pub show_romanization: bool,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            font_size: 32,
            opacity: 100,
            bg_opacity: 0,
            color: "#ffffff".into(),
            width: 900,
            layout: "horizontal".into(),
            align: "center".into(),
            show_translation: true,
            show_romanization: true,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct SavedPosition {
    x: f64,
    y: f64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayStatus {
    pub config: OverlayConfig,
    pub editing: bool,
}

#[derive(Clone, Copy)]
pub struct DragState {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    cursor_px: i32,
    cursor_py: i32,
    scale: f64,
}

pub struct OverlayState {
    pub config: Mutex<OverlayConfig>,
    pub editing: Mutex<bool>,
    pub last_payload: Mutex<Option<Value>>,
    pub fit_height: Mutex<f64>,
    pub near_top: Mutex<bool>,
    pub drag: Mutex<Option<DragState>>,
    pub push_lock: tauri::async_runtime::Mutex<()>,
}

impl OverlayState {
    pub fn load(app: &AppHandle) -> Self {
        let cfg = data_path(app, "overlay-config.json")
            .ok()
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<OverlayConfig>(&b).ok())
            .unwrap_or_default();
        Self {
            config: Mutex::new(sanitize(cfg)),
            editing: Mutex::new(false),
            last_payload: Mutex::new(None),
            fit_height: Mutex::new(0.0),
            near_top: Mutex::new(false),
            drag: Mutex::new(None),
            push_lock: tauri::async_runtime::Mutex::new(()),
        }
    }
}

#[cfg(target_os = "windows")]
fn cursor_screen_px() -> Option<(i32, i32)> {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut pt = POINT { x: 0, y: 0 };
    let ok = unsafe { GetCursorPos(&mut pt) } != 0;
    ok.then_some((pt.x, pt.y))
}

#[cfg(not(target_os = "windows"))]
fn cursor_screen_px() -> Option<(i32, i32)> {
    None
}

fn data_path(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|d| d.join(name))
        .map_err(|_| "找不到应用数据目录".into())
}

fn sanitize(mut c: OverlayConfig) -> OverlayConfig {
    c.font_size = c.font_size.clamp(18, 64);
    c.opacity = c.opacity.clamp(25, 100);
    c.bg_opacity = c.bg_opacity.clamp(0, 90);
    c.width = c.width.clamp(240, 1400);
    if c.layout != "vertical" {
        c.layout = "horizontal".into();
    }
    if c.align != "left" && c.align != "right" {
        c.align = "center".into();
    }
    if !c.color.starts_with('#') || (c.color.len() != 7 && c.color.len() != 4) {
        c.color = "#ffffff".into();
    }
    c
}

fn dimensions(cfg: &OverlayConfig, _editing: bool) -> (f64, f64) {
    let short = (f64::from(cfg.font_size) * 4.5 + 76.0).clamp(160.0, 380.0);
    if cfg.layout == "vertical" {
        (short, f64::from(cfg.width).min(1000.0))
    } else {
        (f64::from(cfg.width), short)
    }
}

fn viewport_info(app: &AppHandle, win: &tauri::WebviewWindow) -> (bool, Value) {
    let (Ok(pos), Ok(sz), Ok(sc)) = (win.outer_position(), win.outer_size(), win.scale_factor()) else {
        return (false, serde_json::json!({ "left": 0, "top": 0, "width": 900, "height": 200 }));
    };
    let bx = f64::from(pos.x) / sc;
    let by = f64::from(pos.y) / sc;
    let bw = f64::from(sz.width) / sc;
    let bh = f64::from(sz.height) / sc;

    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(m) = monitor else {
        return (by <= 100.0, serde_json::json!({ "left": 0, "top": 0, "width": bw, "height": bh }));
    };
    let msc = m.scale_factor();
    let mpos = m.position();
    let msz = m.size();
    let ax = f64::from(mpos.x) / msc;
    let ay = f64::from(mpos.y) / msc;
    let aw = f64::from(msz.width) / msc;
    let ah = f64::from(msz.height) / msc;

    let left = bx.max(ax);
    let top = by.max(ay);
    let right = (bx + bw).min(ax + aw);
    let bottom = (by + bh).min(ay + ah);
    let vp_left = (left - bx).max(0.0);
    let vp_top = (top - by).max(0.0);
    let vp_width = (right - left).max(0.0);
    let vp_height = (bottom - top).max(0.0);
    let near_top = by <= ay + 100.0;

    (
        near_top,
        serde_json::json!({
            "left": vp_left.round(),
            "top": vp_top.round(),
            "width": vp_width.round(),
            "height": vp_height.round(),
        }),
    )
}

fn ensure_overlay_window(app: &AppHandle, cfg: &OverlayConfig) -> Result<tauri::WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window("overlay") {
        return Ok(existing);
    }
    let (w, h) = dimensions(cfg, false);
    let saved = data_path(app, "overlay-position.json")
        .ok()
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<SavedPosition>(&b).ok());

    let mut builder =
        WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("overlay.html".into()))
            .title("YTM Desk 桌面歌词")
            .transparent(true)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .shadow(false)
            .resizable(false)
            .visible(false)
            .inner_size(w, h);

    if let Some(pos) = saved {
        builder = builder.position(pos.x, pos.y);
    } else if let Ok(Some(monitor)) = app.primary_monitor() {
        let size = monitor.size();
        let scale = monitor.scale_factor();
        let screen_w = f64::from(size.width) / scale;
        let screen_h = f64::from(size.height) / scale;
        let x = ((screen_w - w) / 2.0).max(16.0);
        let y = (screen_h - h - 72.0).max(24.0);
        builder = builder.position(x, y);
    }

    let win = builder.build().map_err(|e| e.to_string())?;
    let initial_editing = app
        .try_state::<OverlayState>()
        .and_then(|s| s.editing.lock().ok().map(|v| *v))
        .unwrap_or(false);
    crate::now_widget::apply_window_interactive(&win, initial_editing);

    let app_handle = app.clone();
    win.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            tauri::async_runtime::spawn(overlay_close(app_handle.clone()));
        }
        tauri::WindowEvent::Moved(_) => {
            if let Some(state) = app_handle.try_state::<OverlayState>() {
                let editing = state.editing.lock().map(|v| *v).unwrap_or(false);
                if editing {
                    if let Some(w) = app_handle.get_webview_window("overlay") {
                        if let (Ok(pos), Ok(scale)) = (w.outer_position(), w.scale_factor()) {
                            let saved = SavedPosition {
                                x: f64::from(pos.x) / scale,
                                y: f64::from(pos.y) / scale,
                            };
                            if let Ok(file) = data_path(&app_handle, "overlay-position.json") {
                                if let Ok(bytes) = serde_json::to_vec(&saved) {
                                    let _ = crate::resume::write(&file, &bytes);
                                }
                            }
                        }
                        let (nt, vp) = viewport_info(&app_handle, &w);
                        if let Ok(mut slot) = state.near_top.lock() {
                            *slot = nt;
                        }
                        if let Ok(vp_json) = serde_json::to_string(&vp) {
                            let _ = w.eval(&format!(
                                "window.__ytmOverlaySetEdge && window.__ytmOverlaySetEdge({nt}, {vp_json});"
                            ));
                        }
                    }
                }
            }
        }
        _ => {}
    });
    Ok(win)
}

fn clamp_overlay_position(
    app: &AppHandle,
    win: &tauri::WebviewWindow,
    next_w: f64,
    next_h: f64,
) {
    let cur = (
        win.outer_position().ok(),
        win.outer_size().ok(),
        win.scale_factor().ok(),
    );
    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(m) = monitor else {
        let _ = win.set_size(LogicalSize::new(next_w, next_h));
        return;
    };
    let m_scale = m.scale_factor();
    let mpos = m.position();
    let msz = m.size();
    let ax = f64::from(mpos.x) / m_scale;
    let ay = f64::from(mpos.y) / m_scale;
    let aw = f64::from(msz.width) / m_scale;
    let ah = f64::from(msz.height) / m_scale;
    let w = next_w.min(aw);
    let h = next_h.min(ah);

    let (x, y) = if let (Some(pos), Some(sz), Some(sc)) = cur {
        let cur_x = f64::from(pos.x) / sc;
        let cur_y = f64::from(pos.y) / sc;
        let cur_w = f64::from(sz.width) / sc;
        (cur_x + (cur_w - w) / 2.0, cur_y)
    } else {
        (ax + (aw - w) / 2.0, ay + ah - h - 72.0)
    };
    let min_vx = w.min(120.0);
    let min_vy = h.min(80.0);
    let clamped_x = x.clamp(ax - w + min_vx, ax + aw - min_vx);
    let clamped_y = y.clamp(ay - h + min_vy, ay + ah - min_vy);
    let _ = win.set_size(LogicalSize::new(w, h));
    let _ = win.set_position(LogicalPosition::new(clamped_x, clamped_y));
}

fn current_status(app: &AppHandle) -> OverlayStatus {
    let state = app.state::<OverlayState>();
    let config = state.config.lock().map(|c| c.clone()).unwrap_or_default();
    let editing = state.editing.lock().map(|e| *e).unwrap_or(false);
    OverlayStatus { config, editing }
}

fn push_to_overlay(app: &AppHandle, relayout: bool, focus_on_edit: bool) -> Result<(), String> {
    let status = current_status(app);
    let has_window = app.get_webview_window("overlay").is_some();
    let state = app.state::<OverlayState>();
    let mut payload = state
        .last_payload
        .lock()
        .ok()
        .and_then(|p| p.clone())
        .unwrap_or_else(|| serde_json::json!({}));
    let has_song = payload["title"]
        .as_str()
        .is_some_and(|t| !t.trim().is_empty());
    let should_show = status.config.enabled && (status.editing || has_song);
    if !should_show && !has_window {
        return Ok(());
    }
    let win = ensure_overlay_window(app, &status.config)?;

    let was_visible = win.is_visible().unwrap_or(false);

    if relayout || (!was_visible && status.config.enabled) {
        let (w, h) = dimensions(&status.config, status.editing);
        clamp_overlay_position(app, &win, w, h);
    }

    let (near_top, vp) = viewport_info(app, &win);
    if let Ok(mut slot) = state.near_top.lock() {
        *slot = near_top;
    }

    if let Some(obj) = payload.as_object_mut() {
        obj.insert("editing".into(), Value::Bool(status.editing));
        obj.insert("nearTop".into(), Value::Bool(near_top));
        obj.insert("viewport".into(), vp);
        obj.insert(
            "config".into(),
            serde_json::to_value(&status.config).unwrap_or_default(),
        );
    }

    if should_show {
        if let Ok(serialized) = serde_json::to_string(&payload) {
            let js = format!("window.__ytmOverlaySetState && window.__ytmOverlaySetState({serialized});");
            let _ = win.eval(&js);
        }
        if !was_visible || relayout {
            let _ = win.unminimize();
            let _ = win.show();
            crate::now_widget::apply_window_interactive(&win, status.editing);
            if status.editing && focus_on_edit {
                let _ = win.set_focus();
            } else if !status.editing {
                crate::now_widget::ensure_topmost_no_activate(&win);
            }
        }
    } else if was_visible {
        let _ = win.hide();
    }
    Ok(())
}

async fn push_to_overlay_async(
    app: &AppHandle,
    relayout: bool,
    focus_on_edit: bool,
) -> Result<(), String> {
    let state = app.state::<OverlayState>();
    let _guard = state.push_lock.lock().await;
    push_to_overlay(app, relayout, focus_on_edit)
}

#[tauri::command]
pub async fn overlay_config(
    app: AppHandle,
    state: State<'_, OverlayState>,
    patch: Option<OverlayConfig>,
) -> Result<OverlayStatus, String> {
    if let Some(next_raw) = patch {
        let next = sanitize(next_raw);
        let file = data_path(&app, "overlay-config.json")?;
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        crate::resume::write(&file, &bytes)?;
        let (prev_enabled, prev_width, prev_layout) = state
            .config
            .lock()
            .map(|c| (c.enabled, c.width, c.layout.clone()))
            .unwrap_or((false, 900, "horizontal".into()));
        let becoming_enabled = !prev_enabled && next.enabled;
        if !next.enabled {
            if let Ok(mut ed) = state.editing.lock() {
                *ed = false;
            }
        } else if becoming_enabled {
            if let Ok(mut ed) = state.editing.lock() {
                *ed = true;
            }
        }
        let geometry_changed =
            prev_enabled != next.enabled || prev_width != next.width || prev_layout != next.layout;
        if let Ok(mut cfg) = state.config.lock() {
            *cfg = next;
        }
        push_to_overlay_async(&app, geometry_changed, becoming_enabled).await?;
        let _ = app.emit("overlay-state-changed", current_status(&app));
    }
    Ok(current_status(&app))
}

#[tauri::command]
pub fn overlay_ready(app: AppHandle) -> Value {
    let status = current_status(&app);
    let state = app.state::<OverlayState>();
    let (near_top, vp) = app
        .get_webview_window("overlay")
        .map(|w| viewport_info(&app, &w))
        .unwrap_or_else(|| {
            (
                state.near_top.lock().map(|v| *v).unwrap_or(false),
                serde_json::json!({ "left": 0, "top": 0, "width": 900, "height": 200 }),
            )
        });
    let mut payload = state
        .last_payload
        .lock()
        .ok()
        .and_then(|p| p.clone())
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("editing".into(), Value::Bool(status.editing));
        obj.insert("nearTop".into(), Value::Bool(near_top));
        obj.insert("viewport".into(), vp);
        obj.insert(
            "config".into(),
            serde_json::to_value(&status.config).unwrap_or_default(),
        );
    }
    payload
}

#[tauri::command]
pub async fn overlay_close(app: AppHandle) -> Result<OverlayStatus, String> {
    let state = app.state::<OverlayState>();
    if let Ok(mut ed) = state.editing.lock() {
        *ed = false;
    }
    if let Ok(mut cfg) = state.config.lock() {
        cfg.enabled = false;
        if let Ok(file) = data_path(&app, "overlay-config.json") {
            if let Ok(bytes) = serde_json::to_vec(&*cfg) {
                let _ = crate::resume::write(&file, &bytes);
            }
        }
    }
    let _ = push_to_overlay_async(&app, true, false).await;
    let status = current_status(&app);
    let _ = app.emit("overlay-state-changed", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn overlay_sync(
    app: AppHandle,
    state: State<'_, OverlayState>,
    payload: Value,
) -> Result<(), String> {
    if let Ok(mut slot) = state.last_payload.lock() {
        *slot = Some(payload);
    }
    let status = current_status(&app);
    if !status.config.enabled && !status.editing && app.get_webview_window("overlay").is_none() {
        return Ok(());
    }
    let _ = push_to_overlay_async(&app, false, false).await;
    Ok(())
}

#[tauri::command]
pub async fn overlay_edit(app: AppHandle) -> Result<OverlayStatus, String> {
    edit_inner_async(&app).await
}

async fn edit_inner_async(app: &AppHandle) -> Result<OverlayStatus, String> {
    let state = app.state::<OverlayState>();
    if let Ok(mut cfg) = state.config.lock() {
        if !cfg.enabled {
            cfg.enabled = true;
            if let Ok(file) = data_path(app, "overlay-config.json") {
                if let Ok(bytes) = serde_json::to_vec(&*cfg) {
                    let _ = crate::resume::write(&file, &bytes);
                }
            }
        }
    }
    if let Ok(mut ed) = state.editing.lock() {
        *ed = true;
    }
    if let Ok(mut fh) = state.fit_height.lock() {
        *fh = 0.0;
    }
    push_to_overlay_async(app, true, true).await?;
    let status = current_status(app);
    let _ = app.emit("overlay-state-changed", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn overlay_reset(app: AppHandle) -> Result<OverlayStatus, String> {
    let state = app.state::<OverlayState>();
    let cfg = {
        let mut c = state.config.lock().map_err(|_| "状态锁失败".to_string())?;
        c.enabled = true;
        if let Ok(file) = data_path(&app, "overlay-config.json") {
            if let Ok(bytes) = serde_json::to_vec(&*c) {
                let _ = crate::resume::write(&file, &bytes);
            }
        }
        c.clone()
    };
    let (w, h) = dimensions(&cfg, true);
    if let Ok(Some(m)) = app.primary_monitor() {
        let sc = m.scale_factor();
        let area = m.work_area();
        let ax = f64::from(area.position.x) / sc;
        let ay = f64::from(area.position.y) / sc;
        let aw = f64::from(area.size.width) / sc;
        let ah = f64::from(area.size.height) / sc;
        let x = ax + ((aw - w.min(aw)) / 2.0).max(0.0);
        let y = ay + (ah - h.min(ah) - 48.0).max(16.0);
        if let Ok(file) = data_path(&app, "overlay-position.json") {
            if let Ok(bytes) = serde_json::to_vec(&SavedPosition { x, y }) {
                let _ = crate::resume::write(&file, &bytes);
            }
        }
        if let Some(win) = app.get_webview_window("overlay") {
            let _ = win.set_size(LogicalSize::new(w.min(aw), h.min(ah)));
            let _ = win.set_position(LogicalPosition::new(x, y));
        }
    }
    if let Ok(mut ed) = state.editing.lock() {
        *ed = true;
    }
    push_to_overlay_async(&app, true, true).await?;
    let status = current_status(&app);
    let _ = app.emit("overlay-state-changed", status.clone());
    crate::logger::log_event(&app, "overlay.reset", serde_json::json!({}));
    Ok(status)
}

#[tauri::command]
pub fn overlay_fit(_app: AppHandle, _height: f64) {}

#[tauri::command]
pub fn overlay_drag(
    app: AppHandle,
    phase: String,
    origin_x: Option<f64>,
    origin_y: Option<f64>,
) -> Result<Value, String> {
    let state = app.state::<OverlayState>();
    if !state.editing.lock().map(|e| *e).unwrap_or(false) {
        return Err("请先进入歌词调整模式".into());
    }
    let win = app
        .get_webview_window("overlay")
        .ok_or_else(|| "悬浮歌词窗口未打开".to_string())?;
    let sc = win.scale_factor().unwrap_or(1.0);

    if phase == "begin" {
        let pos = win.outer_position().map_err(|e| e.to_string())?;
        let sz = win.outer_size().map_err(|e| e.to_string())?;
        let (cpx, cpy) = cursor_screen_px().unwrap_or_else(|| {
            (
                (origin_x.unwrap_or(0.0) * sc).round() as i32,
                (origin_y.unwrap_or(0.0) * sc).round() as i32,
            )
        });
        if let Ok(mut slot) = state.drag.lock() {
            *slot = Some(DragState {
                x: f64::from(pos.x) / sc,
                y: f64::from(pos.y) / sc,
                w: f64::from(sz.width) / sc,
                h: f64::from(sz.height) / sc,
                cursor_px: cpx,
                cursor_py: cpy,
                scale: sc,
            });
        }
        return Ok(viewport_info(&app, &win).1);
    }

    let drag_origin = state.drag.lock().ok().and_then(|s| *s);
    let Some(orig) = drag_origin else {
        return Ok(viewport_info(&app, &win).1);
    };

    let (cpx, cpy) = cursor_screen_px().unwrap_or_else(|| {
        (
            (origin_x.unwrap_or(0.0) * orig.scale).round() as i32,
            (origin_y.unwrap_or(0.0) * orig.scale).round() as i32,
        )
    });
    let dx = f64::from(cpx - orig.cursor_px) / orig.scale;
    let dy = f64::from(cpy - orig.cursor_py) / orig.scale;
    let raw_x = orig.x + dx;
    let raw_y = orig.y + dy;

    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let (nx, ny) = if let Some(m) = monitor {
        let msc = m.scale_factor();
        let mpos = m.position();
        let msz = m.size();
        let ax = f64::from(mpos.x) / msc;
        let ay = f64::from(mpos.y) / msc;
        let aw = f64::from(msz.width) / msc;
        let ah = f64::from(msz.height) / msc;
        let min_vx = orig.w.min(120.0);
        let min_vy = orig.h.min(80.0);
        (
            raw_x.clamp(ax - orig.w + min_vx, ax + aw - min_vx),
            raw_y.clamp(ay - orig.h + min_vy, ay + ah - min_vy),
        )
    } else {
        (raw_x, raw_y)
    };

    let _ = win.set_position(LogicalPosition::new(nx, ny));
    let (nt, vp) = viewport_info(&app, &win);
    if let Ok(mut slot) = state.near_top.lock() {
        *slot = nt;
    }

    if phase == "end" {
        if let Ok(mut slot) = state.drag.lock() {
            *slot = None;
        }
        if let Ok(file) = data_path(&app, "overlay-position.json") {
            if let Ok(bytes) = serde_json::to_vec(&SavedPosition { x: nx, y: ny }) {
                let _ = crate::resume::write(&file, &bytes);
            }
        }
    }
    Ok(vp)
}

#[tauri::command]
pub fn overlay_start_drag(win: tauri::WebviewWindow) -> Result<(), String> {
    crate::now_widget::apply_window_interactive(&win, true);
    win.start_dragging().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn overlay_nudge(app: AppHandle, dx: f64, dy: f64) {
    if !dx.is_finite() || !dy.is_finite() {
        return;
    }
    let state = app.state::<OverlayState>();
    if !state.editing.lock().map(|e| *e).unwrap_or(false) {
        return;
    }
    let Some(win) = app.get_webview_window("overlay") else {
        return;
    };
    if let (Ok(pos), Ok(scale)) = (win.outer_position(), win.scale_factor()) {
        let nx = f64::from(pos.x) / scale + dx.clamp(-20.0, 20.0);
        let ny = f64::from(pos.y) / scale + dy.clamp(-20.0, 20.0);
        let _ = win.set_position(LogicalPosition::new(nx, ny));
        if let Ok(file) = data_path(&app, "overlay-position.json") {
            if let Ok(bytes) = serde_json::to_vec(&SavedPosition { x: nx, y: ny }) {
                let _ = crate::resume::write(&file, &bytes);
            }
        }
        let (nt, vp) = viewport_info(&app, &win);
        if let Ok(mut slot) = state.near_top.lock() {
            *slot = nt;
        }
        if let Ok(vp_json) = serde_json::to_string(&vp) {
            let _ = win.eval(&format!(
                "window.__ytmOverlaySetEdge && window.__ytmOverlaySetEdge({nt}, {vp_json});"
            ));
        }
    }
}

#[tauri::command]
pub fn overlay_offset_delta(app: AppHandle, delta: f64) {
    if !delta.is_finite() {
        return;
    }
    let _ = app.emit("overlay-lyric-offset", serde_json::json!({ "delta": delta }));
}

#[tauri::command]
pub async fn overlay_lock(app: AppHandle, toolbar_height: Option<f64>) -> Result<OverlayStatus, String> {
    lock_inner_async(&app, toolbar_height.unwrap_or(0.0)).await
}

async fn lock_inner_async(app: &AppHandle, _toolbar_height: f64) -> Result<OverlayStatus, String> {
    let state = app.state::<OverlayState>();
    if let Ok(mut d) = state.drag.lock() {
        *d = None;
    }
    if let Some(win) = app.get_webview_window("overlay") {
        if let (Ok(pos), Ok(scale)) = (win.outer_position(), win.scale_factor()) {
            let saved = SavedPosition {
                x: f64::from(pos.x) / scale,
                y: f64::from(pos.y) / scale,
            };
            if let Ok(file) = data_path(app, "overlay-position.json") {
                if let Ok(bytes) = serde_json::to_vec(&saved) {
                    let _ = crate::resume::write(&file, &bytes);
                }
            }
            let _ = win.set_position(LogicalPosition::new(saved.x, saved.y));
        }
    }
    if let Ok(mut ed) = state.editing.lock() {
        *ed = false;
    }
    if let Ok(mut fh) = state.fit_height.lock() {
        *fh = 0.0;
    }
    let _ = push_to_overlay_async(app, true, false).await;
    let status = current_status(app);
    let _ = app.emit("overlay-state-changed", status.clone());
    Ok(status)
}

pub(crate) fn toggle_enabled(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        {
            let state = app.state::<OverlayState>();
            let mut cfg = match state.config.lock() {
                Ok(c) => c,
                Err(_) => return,
            };
            cfg.enabled = !cfg.enabled;
            if !cfg.enabled {
                if let Ok(mut ed) = state.editing.lock() {
                    *ed = false;
                }
            }
            if let Ok(file) = data_path(&app, "overlay-config.json") {
                if let Ok(bytes) = serde_json::to_vec(&*cfg) {
                    let _ = crate::resume::write(&file, &bytes);
                }
            }
        }
        let _ = push_to_overlay_async(&app, true, false).await;
        let _ = app.emit("overlay-state-changed", current_status(&app));
    });
}

pub(crate) fn toggle_edit(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let is_editing = app
            .state::<OverlayState>()
            .editing
            .lock()
            .map(|e| *e)
            .unwrap_or(false);
        if is_editing {
            let _ = lock_inner_async(&app, 0.0).await;
        } else {
            let _ = edit_inner_async(&app).await;
        }
    });
}

pub(crate) fn spawn_hotkeys(app: AppHandle) {
    std::thread::spawn(move || {
        use windows_sys::Win32::UI::{
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
            },
            WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY},
        };
        unsafe {
            // Ctrl+Alt+L (toggle lyrics overlay), Ctrl+Alt+Shift+L (toggle lyrics settings/drag)
            // Ctrl+Alt+W (toggle now-playing widget), Ctrl+Alt+Shift+W (toggle now-playing widget settings/drag)
            let ok1 = RegisterHotKey(std::ptr::null_mut(), 901, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(b'L')) != 0;
            let ok2 = RegisterHotKey(
                std::ptr::null_mut(),
                902,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                u32::from(b'L'),
            ) != 0;
            let ok3 = RegisterHotKey(std::ptr::null_mut(), 903, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(b'W')) != 0;
            let ok4 = RegisterHotKey(
                std::ptr::null_mut(),
                904,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                u32::from(b'W'),
            ) != 0;
            if !ok1 && !ok2 && !ok3 && !ok4 {
                return;
            }
            let mut msg = std::mem::zeroed::<MSG>();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_HOTKEY {
                    match msg.wParam as i32 {
                        901 => toggle_enabled(&app),
                        902 => toggle_edit(&app),
                        903 => crate::now_widget::toggle_enabled_hotkey(&app),
                        904 => crate::now_widget::toggle_edit_hotkey(&app),
                        _ => {}
                    }
                }
            }
            if ok1 {
                UnregisterHotKey(std::ptr::null_mut(), 901);
            }
            if ok2 {
                UnregisterHotKey(std::ptr::null_mut(), 902);
            }
            if ok3 {
                UnregisterHotKey(std::ptr::null_mut(), 903);
            }
            if ok4 {
                UnregisterHotKey(std::ptr::null_mut(), 904);
            }
        }
    });
}

