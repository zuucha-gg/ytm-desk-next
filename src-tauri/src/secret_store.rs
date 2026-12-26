use std::fmt::Display;

#[cfg(target_os = "windows")]
pub(crate) fn get(service: &str, key: &str) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(service, key).map_err(|e| e.to_string())?;
    match entry.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn set(service: &str, key: &str, value: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(service, key).map_err(|e| e.to_string())?;
    entry.set_password(value).map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
pub(crate) fn delete(service: &str, key: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(service, key).map_err(|e| e.to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(not(target_os = "windows"))]
mod unix_store {
    use std::{
        collections::HashMap,
        fs,
        path::PathBuf,
        sync::{LazyLock, Mutex},
    };

    static LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

    fn store_path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(std::env::temp_dir);
        base.join("ytm-desk-next").join("secrets.json")
    }

    fn load_map(path: &PathBuf) -> HashMap<String, String> {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save_map(path: &PathBuf, map: &HashMap<String, String>) -> Result<(), String> {
        let bytes = serde_json::to_vec(map).map_err(|e| e.to_string())?;
        crate::resume::write(path, &bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    fn full_key(service: &str, key: &str) -> String {
        format!("{service}\0{key}")
    }

    pub(super) fn get(service: &str, key: &str) -> Result<Option<String>, String> {
        let _guard = LOCK.lock().map_err(|e| e.to_string())?;
        let path = store_path();
        Ok(load_map(&path).remove(&full_key(service, key)))
    }

    pub(super) fn set(service: &str, key: &str, value: &str) -> Result<(), String> {
        let _guard = LOCK.lock().map_err(|e| e.to_string())?;
        let path = store_path();
        let mut map = load_map(&path);
        map.insert(full_key(service, key), value.to_owned());
        save_map(&path, &map)
    }

    pub(super) fn delete(service: &str, key: &str) -> Result<(), String> {
        let _guard = LOCK.lock().map_err(|e| e.to_string())?;
        let path = store_path();
        let mut map = load_map(&path);
        if map.remove(&full_key(service, key)).is_some() {
            save_map(&path, &map)?;
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn get(service: &str, key: &str) -> Result<Option<String>, String> {
    unix_store::get(service, key)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn set(service: &str, key: &str, value: &str) -> Result<(), String> {
    unix_store::set(service, key, value)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn delete(service: &str, key: &str) -> Result<(), String> {
    unix_store::delete(service, key)
}

#[allow(dead_code)]
pub(crate) fn err_text(err: impl Display) -> String {
    err.to_string()
}
