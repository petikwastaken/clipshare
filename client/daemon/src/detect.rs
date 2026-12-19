//! Which recording program does the user clip with? Pick the folder that holds
//! the newest clip. Most people use one program, so we never ask.
//! Where each program saves clips (and how it names them, see `names.rs`):
//!  - NVIDIA: `Videos\<game>\<game> 2026.12.05 - 22.20.18.07.DVR.mp4`; only such names
//!    count, so other videos in Videos do not look like NVIDIA clips.
//!  - Medal: `C:\Medal\Clips\<game>\` (default), older installs `Videos\Medal\Clips`.
//!  - SteelSeries Moments: one folder for all games, `Videos\Clips` with names
//!    `<game>_2026-12-07_21-46-00.mp4`, older installs `Videos\SteelSeries Moments`.
//!  - AMD Adrenalin: `Videos\Radeon ReLive\<game>\<game>_replay_2026.10.15-22.36.mp4`; the
//!    same folder holds full recordings, so only replay names count.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::config::{Source, SourceKind};
use crate::{names, util};

/// Folders inside Videos that belong to other programs (not NVIDIA game folders).
pub const NVIDIA_IGNORE: &[&str] = &["Medal", "SteelSeries Moments", "Clips", "Captures", "Radeon ReLive"];

fn newest_clip(dir: &Path, depth: u32, ignore: &[&str], matches: fn(&Path) -> bool) -> Option<SystemTime> {
    let mut best: Option<SystemTime> = None;
    let entries = fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            let name = e.file_name().to_string_lossy().to_string();
            if depth > 0 && !ignore.iter().any(|i| i.eq_ignore_ascii_case(&name)) {
                if let Some(t) = newest_clip(&path, depth - 1, ignore, matches) {
                    best = Some(best.map_or(t, |b| b.max(t)));
                }
            }
        } else if is_clip(&path) && matches(&path) {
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

fn any(_: &Path) -> bool {
    true
}

/// Where to look: (source, how deep, which files count).
fn candidates() -> Vec<(Source, u32, fn(&Path) -> bool)> {
    let videos = util::videos_dir();
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let src = |kind, folder: PathBuf| Source { kind, folder };
    vec![
        (src(SourceKind::Medal, PathBuf::from(format!("{drive}\\")).join("Medal").join("Clips")), 1, any),
        (src(SourceKind::Medal, videos.join("Medal").join("Clips")), 1, any),
        (src(SourceKind::SteelSeries, videos.join("Clips")), 0, names::is_steelseries),
        (src(SourceKind::SteelSeries, videos.join("SteelSeries Moments")), 1, any),
        (src(SourceKind::Amd, videos.join("Radeon ReLive")), 2, names::is_amd),
        (src(SourceKind::Nvidia, videos), 2, names::is_nvidia),
    ]
}

/// The source whose folder holds the most recent clip.
pub fn detect() -> Option<Source> {
    let mut best: Option<(SystemTime, Source)> = None;
    for (s, depth, matches) in candidates() {
        let ignore: &[&str] = if s.kind == SourceKind::Nvidia { NVIDIA_IGNORE } else { &[] };
        if let Some(t) = newest_clip(&s.folder, depth, ignore, matches) {
            if best.as_ref().map_or(true, |(bt, _)| t > *bt) {
                best = Some((t, s));
            }
        }
    }
    best.map(|(_, s)| s)
}

/// A folder the user picked by hand: which program fills it? Decided by the clip names
/// (NVIDIA in game sub-folders, Medal, SteelSeries, AMD); none of them = a custom folder.
pub fn classify(folder: &Path) -> SourceKind {
    let mut counts = [0usize; 4]; // nvidia, medal, steelseries, amd
    count_names(folder, 2, &mut counts);
    let best = (0..counts.len()).max_by_key(|i| counts[*i]).unwrap_or(0);
    if counts[best] == 0 {
        return SourceKind::Custom;
    }
    [SourceKind::Nvidia, SourceKind::Medal, SourceKind::SteelSeries, SourceKind::Amd][best]
}

fn count_names(dir: &Path, depth: u32, counts: &mut [usize; 4]) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten().take(5000) {
        let path = e.path();
        if path.is_dir() {
            if depth > 0 {
                count_names(&path, depth - 1, counts);
            }
        } else if is_clip(&path) {
            if names::is_nvidia(&path) {
                counts[0] += 1;
            } else if names::is_medal(&path) {
                counts[1] += 1;
            } else if names::is_steelseries(&path) {
                counts[2] += 1;
            } else if names::is_amd(&path) {
                counts[3] += 1;
            }
        }
    }
}

/// Sub-folders to skip while watching (only NVIDIA watches all of Videos).
pub fn ignored_dirs(source: &Source) -> Vec<PathBuf> {
    if source.kind == SourceKind::Nvidia {
        NVIDIA_IGNORE.iter().map(|n| source.folder.join(n)).collect()
    } else {
        Vec::new()
    }
}

/// Which new files count as clips: NVIDIA watches a whole folder of other videos and AMD saves
/// full recordings next to replays, so only their own clip names.
pub fn name_filter(source: &Source) -> fn(&Path) -> bool {
    match source.kind {
        SourceKind::Nvidia => names::is_nvidia,
        SourceKind::Amd => names::is_amd,
        _ => any,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder picked by hand is recognized as AMD, and its full recordings are not clips.
    #[test]
    fn amd_folder() {
        let dir = std::env::temp_dir().join(format!("cs-amd-{}", util::random_hex(4)));
        let game = dir.join("World of Tanks");
        fs::create_dir_all(&game).unwrap();
        let (replay, recording) = (game.join("World of Tanks_replay_2026.10.15-22.36.mp4"), game.join("World of Tanks_2026.10.15-22.36.mp4"));
        fs::write(&replay, "").unwrap();
        fs::write(&recording, "").unwrap();
        let kind = classify(&dir);
        let found = newest_clip(&dir, 2, &[], names::is_amd).is_some();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(kind, SourceKind::Amd);
        assert!(found);
        let filter = name_filter(&Source { kind, folder: dir });
        assert!(filter(&replay) && !filter(&recording));
    }
}
