use crate::playback::{Command, Playback, Snapshot, is_local_audio};
use serde::Serialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
use symphonia::core::{
    formats::FormatOptions,
    io::MediaSourceStream,
    meta::{MetadataOptions, MetadataRevision, StandardTagKey},
    probe::Hint,
};
use tauri::State;

const MAX_TRACKS: usize = 5000;
const MAX_DIRECTORIES: usize = 4000;
const MAX_ENTRIES: usize = 100_000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalTrack {
    path: PathBuf,
    title: String,
    artist: String,
    album: String,
    disc_number: u32,
    track_number: u32,
}

#[derive(Serialize)]
pub(crate) struct Scan {
    tracks: Vec<LocalTrack>,
    unavailable: Vec<PathBuf>,
    limited: bool,
}

#[tauri::command]
pub(crate) async fn scan_local_music(roots: Vec<PathBuf>) -> Result<Scan, String> {
    if roots.len() > 20 || roots.iter().any(|root| !root.is_absolute()) {
        return Err("请选择最多 20 个本地音乐目录".into());
    }
    tauri::async_runtime::spawn_blocking(move || scan(roots))
        .await
        .map_err(|error| error.to_string())
}

fn scan(roots: Vec<PathBuf>) -> Scan {
    #[cfg(target_os = "windows")]
    use std::os::windows::fs::MetadataExt;
    let mut result = Scan {
        tracks: Vec::new(),
        unavailable: Vec::new(),
        limited: false,
    };
    let mut visited = HashSet::new();
    let mut files = HashSet::new();
    let mut entries = 0;
    let mut folders: Vec<_> = roots.into_iter().rev().map(|path| (path, 0)).collect();
    'directories: while let Some((folder, depth)) = folders.pop() {
        if visited.contains(&folder) {
            continue;
        }
        if depth > 24 || visited.len() >= MAX_DIRECTORIES {
            result.limited = true;
            continue;
        }
        visited.insert(folder.clone());
        let Ok(children) = fs::read_dir(&folder) else {
            if depth == 0 {
                result.unavailable.push(folder);
            }
            continue;
        };
        for child in children.flatten() {
            entries += 1;
            if entries > MAX_ENTRIES || result.tracks.len() >= MAX_TRACKS {
                result.limited = true;
                break 'directories;
            }
            let Ok(metadata) = child.metadata() else {
                continue;
            };
            // Skip symbolic links and junctions when walking a chosen directory.
            #[cfg(target_os = "windows")]
            if metadata.file_attributes() & 0x400 != 0 {
                continue;
            }
            #[cfg(not(target_os = "windows"))]
            if child.file_type().is_ok_and(|t| t.is_symlink()) {
                continue;
            }
            let path = child.path();
            if metadata.is_dir() {
                folders.push((path, depth + 1));
            } else if metadata.is_file() && is_local_audio(&path) && files.insert(path.clone()) {
                result.tracks.push(read_track(path));
            }
        }
    }
    result.tracks.sort_by(|a, b| {
        (&a.album, &a.disc_number, &a.track_number, &a.title).cmp(&(
            &b.album,
            &b.disc_number,
            &b.track_number,
            &b.title,
        ))
    });
    result
}

fn read_track(path: PathBuf) -> LocalTrack {
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut track = LocalTrack {
        path,
        title,
        artist: String::new(),
        album: String::new(),
        disc_number: 0,
        track_number: 0,
    };
    if let Some(mut audio) = probe(&track.path) {
        if let Some(metadata) = audio
            .metadata
            .get()
            .and_then(|meta| meta.current().cloned())
        {
            apply_tags(&mut track, &metadata);
        }
        if let Some(metadata) = audio.format.metadata().current() {
            apply_tags(&mut track, metadata);
        }
    }
    track
}

fn probe(path: &Path) -> Option<symphonia::core::probe::ProbeResult> {
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(ext);
    }
    symphonia::default::get_probe()
        .format(
            &hint,
            MediaSourceStream::new(Box::new(fs::File::open(path).ok()?), Default::default()),
            &FormatOptions::default(),
            &MetadataOptions {
                limit_metadata_bytes: symphonia::core::meta::Limit::Maximum(512 * 1024),
                limit_visual_bytes: symphonia::core::meta::Limit::Maximum(2 * 1024 * 1024),
            },
        )
        .ok()
}

fn apply_tags(track: &mut LocalTrack, revision: &MetadataRevision) {
    for tag in revision.tags() {
        let text = tag.value.to_string();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let number = || text.split('/').next()?.trim().parse::<u32>().ok();
        match tag.std_key {
            Some(StandardTagKey::TrackTitle) => track.title = text.chars().take(250).collect(),
            Some(StandardTagKey::Artist) => track.artist = text.chars().take(250).collect(),
            Some(StandardTagKey::AlbumArtist) if track.artist.is_empty() => {
                track.artist = text.chars().take(250).collect()
            }
            Some(StandardTagKey::Album) => track.album = text.chars().take(250).collect(),
            Some(StandardTagKey::DiscNumber) => {
                track.disc_number = number().unwrap_or(track.disc_number)
            }
            Some(StandardTagKey::TrackNumber) => {
                track.track_number = number().unwrap_or(track.track_number)
            }
            _ => {}
        }
    }
}

#[tauri::command]
pub(crate) async fn play_local_tracks(
    paths: Vec<PathBuf>,
    index: usize,
    shuffle: bool,
    playback: State<'_, Playback>,
) -> Result<Snapshot, String> {
    if paths.is_empty() || paths.len() > 2000 || index >= paths.len() {
        return Err("本地播放队列须包含 1 至 2,000 首歌曲".into());
    }
    playback
        .request(Command::QueueLocal(paths, index, shuffle))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_nested_music_and_reports_unavailable_folders() {
        let root = tempfile::tempdir().unwrap();
        let album = root.path().join("album");
        fs::create_dir(&album).unwrap();
        fs::write(album.join("track.MP3"), []).unwrap();
        fs::write(album.join("track.lrc"), []).unwrap();
        let missing = root.path().join("missing");
        let result = scan(vec![root.path().to_path_buf(), album, missing.clone()]);
        assert_eq!(result.tracks.len(), 1);
        assert_eq!(result.tracks[0].title, "track");
        assert_eq!(result.unavailable, [missing]);
        assert!(!result.limited);
    }
}
