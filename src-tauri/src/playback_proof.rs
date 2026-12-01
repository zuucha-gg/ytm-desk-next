use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, WebviewWindow};

const MAX_BYTES: u64 = 32 * 1024;
pub(crate) const MAX_AGE: u64 = 12 * 60 * 60;

#[derive(Deserialize, Serialize)]
struct CachedProof {
    scope: [u8; 32],
    visitor: String,
    proof: String,
    expires_at: u64,
}

impl CachedProof {
    fn valid_for(&self, scope: &[u8; 32], now: u64) -> bool {
        &self.scope == scope
            && !self.visitor.is_empty()
            && !self.proof.is_empty()
            && self.expires_at > now
            && self.expires_at - now <= MAX_AGE
    }
}

pub(crate) fn scope(window: &WebviewWindow) -> Option<[u8; 32]> {
    let cookies = window
        .cookies_for_url("https://music.youtube.com/".parse().ok()?)
        .ok()?;
    let value = |name| {
        cookies
            .iter()
            .find(|cookie| cookie.name() == name && !cookie.value().is_empty())
            .map(|cookie| cookie.value())
    };
    let auth = value("__Secure-3PAPISID").or_else(|| value("SAPISID"));
    let (kind, identity) = match auth {
        Some(auth) => (b"account".as_slice(), auth),
        None => {
            // Avoid treating an incomplete signed-in cookie set as a guest session.
            if value("SID").is_some() || value("__Secure-3PSID").is_some() {
                return None;
            }
            (b"visitor".as_slice(), value("VISITOR_INFO1_LIVE")?)
        }
    };
    let proxy = crate::settings_tools::current_proxy().unwrap_or_default();
    let mut hash = Sha256::new();
    for part in [kind, identity.as_bytes(), proxy.as_bytes()] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    Some(hash.finalize().into())
}

fn path(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_local_data_dir().ok()?.join("playback-proof.bin"))
}

fn unix_now() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn load_from(path: &Path, scope: &[u8; 32], now: u64) -> Option<CachedProof> {
    let file = File::open(path).ok()?;
    let mut sealed = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut sealed).ok()?;
    if sealed.len() as u64 > MAX_BYTES {
        return None;
    }
    let json = crate::audio_source::crypt(&mut sealed, false)?;
    let cached: CachedProof = serde_json::from_slice(&json).ok()?;
    cached.valid_for(scope, now).then_some(cached)
}

pub(crate) fn load(app: &AppHandle, scope: &[u8; 32]) -> Option<(String, String, u64)> {
    let now = unix_now()?;
    let cached = load_from(&path(app)?, scope, now)?;
    Some((cached.visitor, cached.proof, cached.expires_at - now))
}

fn save_to(path: &Path, cached: &CachedProof) -> Option<()> {
    let mut json = serde_json::to_vec(cached).ok()?;
    let sealed = crate::audio_source::crypt(&mut json, true)?;
    if sealed.len() as u64 > MAX_BYTES {
        return None;
    }
    crate::resume::write(path, &sealed).ok()
}

pub(crate) fn save(app: &AppHandle, scope: [u8; 32], visitor: &str, proof: &str, seconds: u64) {
    let Some((path, now)) = path(app).zip(unix_now()) else { return };
    let cached = CachedProof {
        scope,
        visitor: visitor.to_owned(),
        proof: proof.to_owned(),
        expires_at: now + seconds.min(MAX_AGE),
    };
    if cached.valid_for(&scope, now) {
        let _ = save_to(&path, &cached);
    }
}

pub(crate) fn clear(app: &AppHandle) {
    if let Some(path) = path(app) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_cache_requires_matching_live_scope_and_unexpired_proof() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playback-proof.bin");
        let proof = CachedProof {
            scope: [7; 32],
            visitor: "synthetic-visitor-id".into(),
            proof: "synthetic-session-proof".into(),
            expires_at: 10_000,
        };
        save_to(&path, &proof).unwrap();
        let sealed = fs::read(&path).unwrap();
        assert!(!sealed.windows(proof.proof.len()).any(|bytes| bytes == proof.proof.as_bytes()));
        assert!(!sealed.windows(proof.visitor.len()).any(|bytes| bytes == proof.visitor.as_bytes()));
        assert_eq!(load_from(&path, &proof.scope, 9_999).unwrap().visitor, proof.visitor);
        assert!(load_from(&path, &[8; 32], 9_999).is_none());
        assert!(load_from(&path, &proof.scope, 10_000).is_none());
        fs::write(&path, b"invalid encrypted file").unwrap();
        assert!(load_from(&path, &proof.scope, 1).is_none());
        fs::write(&path, vec![0u8; MAX_BYTES as usize + 1]).unwrap();
        assert!(load_from(&path, &proof.scope, 1).is_none());
    }
}
