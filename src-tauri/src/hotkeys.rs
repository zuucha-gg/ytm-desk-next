use crate::playback::{Command, Playback};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Mutex};
#[cfg(target_os = "windows")]
use std::{
    ptr::null_mut,
    sync::mpsc,
    thread::{self, JoinHandle},
};
use tauri::{AppHandle, Manager, State};
#[cfg(target_os = "windows")]
use windows_sys::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
            VK_DOWN, VK_END, VK_F1, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RIGHT, VK_SPACE,
            VK_UP,
        },
        WindowsAndMessaging::{
            GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
        },
    },
};

#[cfg(target_os = "windows")]
const ACTIONS: [&str; 7] = [
    "播放／暂停",
    "下一首",
    "上一首",
    "快转",
    "倒转",
    "切换随机播放",
    "切换循环模式",
];

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub(crate) struct Binding {
    code: String,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl Binding {
    fn new(code: &str, ctrl: bool, alt: bool, shift: bool) -> Self {
        Self {
            code: code.into(),
            ctrl,
            alt,
            shift,
        }
    }

    #[cfg(target_os = "windows")]
    fn native(&self) -> Result<(u32, u32), String> {
        let key = match self.code.as_str() {
            "Space" => Some(VK_SPACE),
            "ArrowLeft" => Some(VK_LEFT),
            "ArrowRight" => Some(VK_RIGHT),
            "ArrowUp" => Some(VK_UP),
            "ArrowDown" => Some(VK_DOWN),
            "PageUp" => Some(VK_PRIOR),
            "PageDown" => Some(VK_NEXT),
            "Home" => Some(VK_HOME),
            "End" => Some(VK_END),
            code if code.starts_with("Key")
                && code.len() == 4
                && code.as_bytes()[3].is_ascii_uppercase() =>
            {
                Some(u16::from(code.as_bytes()[3]))
            }
            code if code.starts_with("Digit")
                && code.len() == 6
                && code.as_bytes()[5].is_ascii_digit() =>
            {
                Some(u16::from(code.as_bytes()[5]))
            }
            code => code
                .strip_prefix('F')
                .and_then(|index| index.parse::<u16>().ok())
                .filter(|index| (1..=11).contains(index))
                .map(|index| VK_F1 + index - 1),
        }
        .filter(|_| self.ctrl || self.alt)
        .ok_or("请选择含 Ctrl 或 Alt 的字母、数字、方向键、翻页键(PageUp/PageDown)、Home/End、空格或 F1–F11 组合。")?;
        let mut modifiers = MOD_NOREPEAT;
        if self.ctrl {
            modifiers |= MOD_CONTROL;
        }
        if self.alt {
            modifiers |= MOD_ALT;
        }
        if self.shift {
            modifiers |= MOD_SHIFT;
        }
        Ok((modifiers, u32::from(key)))
    }

    #[cfg(not(target_os = "windows"))]
    fn native(&self) -> Result<(u32, u32), String> {
        let key: Option<u32> = match self.code.as_str() {
            "Space" => Some(0x20),
            "ArrowLeft" => Some(0x25),
            "ArrowUp" => Some(0x26),
            "ArrowRight" => Some(0x27),
            "ArrowDown" => Some(0x28),
            "PageUp" => Some(0x21),
            "PageDown" => Some(0x22),
            "Home" => Some(0x24),
            "End" => Some(0x23),
            code if code.starts_with("Key")
                && code.len() == 4
                && code.as_bytes()[3].is_ascii_uppercase() =>
            {
                Some(u32::from(code.as_bytes()[3]))
            }
            code if code.starts_with("Digit")
                && code.len() == 6
                && code.as_bytes()[5].is_ascii_digit() =>
            {
                Some(u32::from(code.as_bytes()[5]))
            }
            code => code
                .strip_prefix('F')
                .and_then(|index| index.parse::<u32>().ok())
                .filter(|index| (1..=11).contains(index))
                .map(|index| 0x70 + index - 1),
        };
        let key = key
            .filter(|_| self.ctrl || self.alt)
            .ok_or("请选择含 Ctrl 或 Alt 的字母、数字、方向键、翻页键(PageUp/PageDown)、Home/End、空格或 F1–F11 组合。")?;
        let mut modifiers = 0u32;
        if self.ctrl {
            modifiers |= 1;
        }
        if self.alt {
            modifiers |= 2;
        }
        if self.shift {
            modifiers |= 4;
        }
        Ok((modifiers, key))
    }
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct Preferences {
    enabled: bool,
    bindings: [Option<Binding>; 7],
}

#[derive(Deserialize)]
struct LegacyPreferences {
    enabled: bool,
    bindings: [Binding; 3],
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: false,
            bindings: [
                Some(Binding::new("Space", true, true, false)),
                Some(Binding::new("ArrowRight", true, true, false)),
                Some(Binding::new("ArrowLeft", true, true, false)),
                Some(Binding::new("PageUp", true, true, false)),
                Some(Binding::new("PageDown", true, true, false)),
                None,
                None,
            ],
        }
    }
}

impl Preferences {
    fn checked(&self) -> Result<[Option<(u32, u32)>; 7], String> {
        let mut keys: [Option<(u32, u32)>; 7] = [None; 7];
        for (i, slot) in self.bindings.iter().enumerate() {
            if let Some(binding) = slot {
                let native = binding.native()?;
                if keys[..i].iter().flatten().any(|&prev| prev == native) {
                    return Err("每项操作需使用不同的组合键。".into());
                }
                keys[i] = Some(native);
            }
        }
        Ok(keys)
    }
}

#[derive(Default)]
pub(crate) struct Hotkeys(Mutex<Registration>);

#[derive(Default)]
struct Registration {
    worker: Option<Worker>,
    error: Option<String>,
    preferences: Preferences,
}

#[derive(Serialize)]
pub(crate) struct Status {
    enabled: bool,
    bindings: [Option<Binding>; 7],
    error: Option<String>,
}

#[cfg(target_os = "windows")]
struct Worker {
    thread_id: u32,
    handle: JoinHandle<()>,
}

#[cfg(not(target_os = "windows"))]
struct Worker;

#[cfg(target_os = "windows")]
impl Worker {
    fn start(playback: Playback, keys: [Option<(u32, u32)>; 7]) -> Result<Self, String> {
        let (ready, status) = mpsc::sync_channel(1);
        let handle = thread::spawn(move || run(playback, keys, ready));
        match status.recv() {
            Ok(Ok(thread_id)) => Ok(Self { thread_id, handle }),
            Ok(Err(error)) => {
                let _ = handle.join();
                Err(error)
            }
            Err(_) => Err("全局快捷键组件未启动。".into()),
        }
    }

    fn stop(self) {
        // The worker initializes its message queue before reporting ready.
        if unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) } != 0 {
            let _ = self.handle.join();
        }
    }
}

#[cfg(not(target_os = "windows"))]
impl Worker {
    fn start(_playback: Playback, _keys: [Option<(u32, u32)>; 7]) -> Result<Self, String> {
        Ok(Self)
    }

    fn stop(self) {}
}

#[cfg(target_os = "windows")]
fn run(
    playback: Playback,
    keys: [Option<(u32, u32)>; 7],
    ready: mpsc::SyncSender<Result<u32, String>>,
) {
    let mut message = MSG::default();
    unsafe {
        PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
    }
    let mut registered_ids = Vec::with_capacity(7);
    for (i, slot) in keys.into_iter().enumerate() {
        let Some((modifiers, key)) = slot else {
            continue;
        };
        let id = i as i32;
        if unsafe { RegisterHotKey(null_mut(), id, modifiers, key) } == 0 {
            unregister(&registered_ids);
            let _ = ready.send(Err(format!(
                "「{}」的组合键无法注册，可能已被其他程序占用。",
                ACTIONS[i]
            )));
            return;
        }
        registered_ids.push(id);
    }
    if ready.send(Ok(unsafe { GetCurrentThreadId() })).is_ok() {
        while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
            if message.message == WM_HOTKEY {
                match message.wParam {
                    0 => playback.post(Command::Toggle),
                    1 => playback.post(Command::Next),
                    2 => playback.post(Command::Previous),
                    3 => playback.post(Command::SeekBy(10.0)),
                    4 => playback.post(Command::SeekBy(-10.0)),
                    5 => playback.post(Command::Shuffle),
                    6 => playback.post(Command::CycleRepeat),
                    _ => {}
                }
            }
        }
    }
    unregister(&registered_ids);
}

#[cfg(target_os = "windows")]
fn unregister(ids: &[i32]) {
    for &id in ids {
        unsafe {
            UnregisterHotKey(null_mut(), id);
        }
    }
}

fn preference(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("global-hotkeys"))
}

fn decode_preferences(data: &[u8]) -> Option<Preferences> {
    if data == b"1" {
        return Some(Preferences {
            enabled: true,
            ..Preferences::default()
        });
    }
    if let Ok(value) = serde_json::from_slice::<Preferences>(data) {
        return value.checked().is_ok().then_some(value);
    }
    if let Ok(legacy) = serde_json::from_slice::<LegacyPreferences>(data) {
        let defaults = Preferences::default();
        let [toggle, prev, next] = legacy.bindings;
        let migrated = Preferences {
            enabled: legacy.enabled,
            bindings: [
                Some(toggle),
                Some(next),
                Some(prev),
                defaults.bindings[3].clone(),
                defaults.bindings[4].clone(),
                None,
                None,
            ],
        };
        return migrated.checked().is_ok().then_some(migrated);
    }
    None
}

impl Hotkeys {
    pub(crate) fn restore(&self, app: &AppHandle, playback: Playback) {
        let saved = preference(app)
            .ok()
            .and_then(|path| std::fs::read(path).ok());
        let preferences = saved
            .as_deref()
            .and_then(decode_preferences)
            .unwrap_or_default();
        if let Ok(mut inner) = self.0.lock() {
            inner.preferences = preferences;
            inner.activate(playback);
        }
    }
}

impl Registration {
    fn activate(&mut self, playback: Playback) {
        if !self.preferences.enabled {
            return;
        }
        match self
            .preferences
            .checked()
            .and_then(|keys| Worker::start(playback, keys))
        {
            Ok(worker) => self.worker = Some(worker),
            Err(error) => self.error = Some(error),
        }
    }

    fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
    }
}

#[tauri::command]
pub(crate) async fn global_hotkeys(
    app: AppHandle,
    hotkeys: State<'_, Hotkeys>,
    playback: State<'_, Playback>,
    enabled: Option<bool>,
    bindings: Option<[Option<Binding>; 7]>,
) -> Result<Status, String> {
    let mut inner = hotkeys.0.lock().map_err(|e| e.to_string())?;
    if enabled.is_some() || bindings.is_some() {
        let old = inner.preferences.clone();
        let next = Preferences {
            enabled: enabled.unwrap_or(old.enabled),
            bindings: bindings.unwrap_or_else(|| old.bindings.clone()),
        };
        next.checked()?;
        let save_path = preference(&app)?;
        let data = serde_json::to_vec(&next).map_err(|_| "无法编码快捷键设置")?;
        let was_active = inner.worker.is_some();
        inner.error = None;
        inner.stop();
        inner.preferences = next;
        inner.activate(playback.inner().clone());
        let failed = inner
            .error
            .clone()
            .or_else(|| crate::resume::write(&save_path, &data).err());
        if let Some(error) = failed {
            inner.stop();
            inner.preferences = old;
            if was_active {
                inner.activate(playback.inner().clone());
            }
            inner.error = Some(error);
        }
    }
    Ok(Status {
        enabled: inner.worker.is_some(),
        bindings: inner.preferences.bindings.clone(),
        error: inner.error.clone(),
    })
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        if let Ok(inner) = self.0.get_mut() {
            inner.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_optional_clear_validate() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.bindings.len(), 7);
        assert!(prefs.bindings[3].as_ref().is_some_and(|b| b.code == "PageUp"));
        assert!(prefs.bindings[4].as_ref().is_some_and(|b| b.code == "PageDown"));
        assert!(prefs.bindings[5].is_none());
        assert!(prefs.bindings[6].is_none());
        assert!(prefs.checked().is_ok());

        prefs.bindings[0] = None;
        assert!(prefs.checked().is_ok());

        prefs.bindings[5] = prefs.bindings[1].clone();
        assert!(prefs.checked().is_err());
    }

    #[test]
    fn migrates_legacy_three_bindings() {
        let legacy = br#"{"enabled":true,"bindings":[{"code":"KeyP","ctrl":true,"alt":true,"shift":false},{"code":"KeyB","ctrl":true,"alt":true,"shift":false},{"code":"KeyN","ctrl":true,"alt":true,"shift":false}]}"#;
        let migrated = decode_preferences(legacy).expect("legacy format should migrate");
        assert!(migrated.enabled);
        assert_eq!(migrated.bindings[0].as_ref().unwrap().code, "KeyP");
        assert_eq!(migrated.bindings[1].as_ref().unwrap().code, "KeyN");
        assert_eq!(migrated.bindings[2].as_ref().unwrap().code, "KeyB");
        assert_eq!(migrated.bindings[3].as_ref().unwrap().code, "PageUp");
        assert_eq!(migrated.bindings[4].as_ref().unwrap().code, "PageDown");
        assert!(migrated.bindings[5].is_none());
        assert!(migrated.bindings[6].is_none());
    }
}
