//! Which recording program does the user clip with? Pick the folder that holds
//! the newest clip. Most people use one program, so we never ask.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::config::{Source, SourceKind};
use crate::util;

/// Folders inside Videos that belong to other programs (not NVIDIA game folders).
pub const NVIDIA_IGNORE: &[&str] = &["Medal", "SteelSeries Moments", "Captures"];

fn newest_clip(dir: &Path, depth: u32, ignore: &[&str]) -> Option<SystemTime> {
    let mut best: Option<SystemTime> = None;
    let entries = fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            let name = e.file_name().to_string_lossy().to_string();
            if depth > 0 && !ignore.iter().any(|i| i.eq_ignore_ascii_case(&name)) {
                if let Some(t) = newest_clip(&path, depth - 1, ignore) {
                    best = Some(best.map_or(t, |b| b.max(t)));
                }
            }
        } else if is_clip(&path) {
            if let Ok(t) = meta.modified() {
                best = Some(best.map_or(t, |b| b.max(t)));
            }
        }
    }
    best
}

pub fn is_clip(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("mp4"))
        .unwrap_or(false)
}

pub fn candidates() -> Vec<Source> {
    let videos = util::videos_dir();
    vec![
        Source { kind: SourceKind::Medal, folder: videos.join("Medal").join("Clips") },
        Source { kind: SourceKind::SteelSeries, folder: videos.join("SteelSeries Moments") },
        Source { kind: SourceKind::Nvidia, folder: videos },
    ]
}

/// The source whose folder holds the most recent clip.
pub fn detect() -> Option<Source> {
    let mut best: Option<(SystemTime, Source)> = None;
    for s in candidates() {
        let ignore: &[&str] = if s.kind == SourceKind::Nvidia { NVIDIA_IGNORE } else { &[] };
        if let Some(t) = newest_clip(&s.folder, 2, ignore) {
            if best.as_ref().map_or(true, |(bt, _)| t > *bt) {
                best = Some((t, s));
            }
        }
    }
    best.map(|(_, s)| s)
}

/// Sub-folders to skip while watching (only NVIDIA watches all of Videos).
pub fn ignored_dirs(source: &Source) -> Vec<PathBuf> {
    if source.kind == SourceKind::Nvidia {
        NVIDIA_IGNORE.iter().map(|n| source.folder.join(n)).collect()
    } else {
        Vec::new()
    }
}
