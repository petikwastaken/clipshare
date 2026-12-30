//! Clip file names of the recording programs. Their time stamp is the moment the
//! clip was saved (= its end, rule 8) and survives copying or downloading the file,
//! so it beats the file's modified time, which stays only as the fallback.
//!  - NVIDIA instant replay: `RUST 2026.12.05 - 22.20.18.07.DVR.mp4` (in `Videos\<game>`)
//!  - Medal:                 `MedalTVLeagueofLegends20251201211329433.mp4` (yyyyMMddHHmmssSSS)
//!  - SteelSeries Moments:   `Counter-Strike_2_2026-12-07_21-46-00.mp4` (one folder for all games)
//!  - AMD Adrenalin replay:  `World of Tanks_replay_2026.10.15-22.36.mp4` (in `Videos\Radeon ReLive\<game>`)
//!  - Clipshare's recorder:  `Valorant 2026.12.16 - 21.25.34.349.mp4` (the moment of the key press, in `Videos\Clipshare\<game>`,
//!    `Desktop` without a game; before that `Clipshare 2026…` right in `Videos\Clipshare`)
//!
//! The time in the name is local time.

use std::path::Path;

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};

/// Local date and time from a name: (year, month, day, hour, minute, second, millisecond).
type Stamp = (u16, u16, u16, u16, u16, u16, u16);

fn num(s: &str) -> Option<u16> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

fn valid(t: Stamp) -> Option<Stamp> {
    let (y, mo, d, h, mi, s, ms) = t;
    ((2000..2100).contains(&y) && (1..=12).contains(&mo) && (1..=31).contains(&d) && h < 24 && mi < 60 && s < 60 && ms < 1000).then_some(t)
}

fn stem(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    matches!(ext.as_str(), "mp4" | "webm").then(|| path.file_stem()?.to_str().map(String::from)).flatten()
}

/// `… 2026.12.05 - 22.20.18.07.DVR`
pub fn nvidia(path: &Path) -> Option<Stamp> {
    let s = stem(path)?;
    let s = s.strip_suffix(".DVR")?;
    let t = s.get(s.len().checked_sub(25)?..)?.strip_prefix(' ')?; // " 2026.12.05 - 22.20.18.07"
    let (date, time) = t.split_once(" - ")?;
    let d: Vec<&str> = date.split('.').collect();
    let c: Vec<&str> = time.split('.').collect();
    if d.len() != 3 || c.len() != 4 {
        return None;
    }
    valid((num(d[0])?, num(d[1])?, num(d[2])?, num(c[0])?, num(c[1])?, num(c[2])?, num(c[3])? * 10))
}

/// `Valorant 2026.12.16 - 21.25.34.349` (the recorder writes "Clipshare", the daemon puts the game there)
pub fn clipshare(path: &Path) -> Option<Stamp> {
    let s = stem(path)?;
    let (date, time) = s.get(s.len().checked_sub(26)?..)?.strip_prefix(' ')?.split_once(" - ")?;
    let d: Vec<&str> = date.split('.').collect();
    let c: Vec<&str> = time.split('.').collect();
    if d.len() != 3 || c.len() != 4 || c[3].len() != 3 {
        return None;
    }
    valid((num(d[0])?, num(d[1])?, num(d[2])?, num(c[0])?, num(c[1])?, num(c[2])?, num(c[3])?))
}

/// `MedalTV<game><yyyyMMddHHmmssSSS>`
pub fn medal(path: &Path) -> Option<Stamp> {
    let s = stem(path)?;
    if !s.starts_with("MedalTV") {
        return None;
    }
    let digits = s.bytes().rev().take_while(|b| b.is_ascii_digit()).count();
    if digits < 17 {
        return None;
    }
    let t = &s[s.len() - 17..];
    valid((num(&t[0..4])?, num(&t[4..6])?, num(&t[6..8])?, num(&t[8..10])?, num(&t[10..12])?, num(&t[12..14])?, num(&t[14..17])?))
}

/// `<game>_YYYY-MM-DD_HH-MM-SS`
pub fn steelseries(path: &Path) -> Option<Stamp> {
    let s = stem(path)?;
    let t = s.get(s.len().checked_sub(20)?..)?;
    let t = t.strip_prefix('_')?;
    let (date, time) = t.split_once('_')?;
    let d: Vec<&str> = date.split('-').collect();
    let c: Vec<&str> = time.split('-').collect();
    if d.len() != 3 || c.len() != 3 || d[0].len() != 4 {
        return None;
    }
    valid((num(d[0])?, num(d[1])?, num(d[2])?, num(c[0])?, num(c[1])?, num(c[2])?, 0))
}

/// `<game>_replay_YYYY.MM.DD-HH.MM` (no seconds). Full recordings have no `_replay_`, so they are not clips.
pub fn amd(path: &Path) -> Option<Stamp> {
    let s = stem(path)?;
    let (_, t) = s.rsplit_once("_replay_")?;
    let (date, time) = t.split_once('-')?;
    let d: Vec<&str> = date.split('.').collect();
    let c: Vec<&str> = time.split('.').collect();
    if d.len() != 3 || c.len() < 2 {
        return None;
    }
    // Two replays in one minute may get a suffix after the minutes.
    valid((num(d[0])?, num(d[1])?, num(d[2])?, num(c[0])?, num(c[1].get(..2)?)?, 0, 0))
}

fn local_to_unix(t: Stamp) -> Option<f64> {
    let local = SYSTEMTIME { wYear: t.0, wMonth: t.1, wDayOfWeek: 0, wDay: t.2, wHour: t.3, wMinute: t.4, wSecond: t.5, wMilliseconds: t.6 };
    // SAFETY: zeros are a valid SYSTEMTIME, it is only numbers.
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let mut ft = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: all three structures live through the calls; null means the time zone of this PC.
    unsafe {
        if TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc) == 0 || SystemTimeToFileTime(&utc, &mut ft) == 0 {
            return None;
        }
    }
    let ticks = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64; // 100 ns since 1601
    Some(ticks as f64 / 1e7 - 11_644_473_600.0)
}

/// When the clip was saved, from its name (any of the known programs), as unix seconds.
/// AMD names have only minutes: the file's `modified` time is exact when it fits the name
/// (not a downloaded copy), otherwise the middle of that minute.
pub fn clip_time(path: &Path, modified: Option<f64>) -> Option<f64> {
    let known = |u: &f64| *u <= crate::util::now_unix() + 86_400.0;
    if let Some(t) = clipshare(path).or_else(|| nvidia(path)).or_else(|| medal(path)).or_else(|| steelseries(path)) {
        return local_to_unix(t).filter(known);
    }
    let minute = local_to_unix(amd(path)?).filter(known)?;
    Some(modified.filter(|m| (minute..minute + 180.0).contains(m)).unwrap_or(minute + 30.0))
}

/// Does the name look like a clip of this program (used to recognize the program's folder)?
pub fn is_nvidia(path: &Path) -> bool {
    nvidia(path).is_some()
}
pub fn is_steelseries(path: &Path) -> bool {
    steelseries(path).is_some()
}
pub fn is_medal(path: &Path) -> bool {
    medal(path).is_some()
}
pub fn is_amd(path: &Path) -> bool {
    amd(path).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_programs() {
        assert_eq!(nvidia(Path::new(r"C:\v\Rust\RUST 2026.12.05 - 22.20.18.07.DVR.mp4")), Some((2026, 12, 5, 22, 20, 18, 70)));
        assert_eq!(nvidia(Path::new("REPO 2026.12.06 - 21.48.17.05.DVR.mp4")), Some((2026, 12, 6, 21, 48, 17, 50)));
        assert_eq!(nvidia(Path::new("RUST 2026.12.05 - 22.20.18.07.mp4")), None); // a recording, not a clip
        assert_eq!(medal(Path::new("MedalTVLeagueofLegends20251201211329433.mp4")), Some((2025, 12, 1, 21, 13, 29, 433)));
        assert_eq!(medal(Path::new("MedalTVCounterStrike220260507211030561.mp4")), Some((2026, 5, 7, 21, 10, 30, 561)));
        assert_eq!(steelseries(Path::new("Counter-Strike_2_2026-12-07_21-46-00.mp4")), Some((2026, 12, 7, 21, 46, 0, 0)));
        assert_eq!(steelseries(Path::new("clip.mp4")), None);
        assert_eq!(medal(Path::new("MedalTVValorant2025.mp4")), None);
        assert_eq!(amd(Path::new(r"C:\v\World of Tanks\World of Tanks_replay_2026.10.15-22.36.mp4")), Some((2026, 10, 15, 22, 36, 0, 0)));
        assert_eq!(amd(Path::new("unknown_replay_2026.11.12-00.16.mp4")), Some((2026, 11, 12, 0, 16, 0, 0)));
        assert_eq!(amd(Path::new("World of Tanks_2026.10.15-22.36.mp4")), None); // a recording, not a replay
        assert_eq!(amd(Path::new("my_replay_best.mp4")), None);
        assert_eq!(clipshare(Path::new(r"C:\v\Clipshare\Clipshare 2026.12.16 - 21.25.34.349.mp4")), Some((2026, 12, 16, 21, 25, 34, 349)));
        assert_eq!(clipshare(Path::new("Clipshare 2026.12.16 - 21.25.34.mp4")), None);
        assert_eq!(clipshare(Path::new("Clipshare 2026.12.16 - 21.25.34.349.part")), None);
    }

    /// No seconds in AMD names: the modified time adds them, unless the file was copied later.
    #[test]
    fn amd_time_uses_modified_when_it_fits() {
        let p = Path::new("World of Tanks_replay_2026.10.15-22.36.mp4");
        let minute = local_to_unix((2026, 10, 15, 22, 36, 0, 0)).unwrap();
        assert_eq!(clip_time(p, Some(minute + 41.5)), Some(minute + 41.5));
        assert_eq!(clip_time(p, Some(minute + 86_400.0)), Some(minute + 30.0));
        assert_eq!(clip_time(p, None), Some(minute + 30.0));
    }

    #[test]
    fn local_time_becomes_unix() {
        let a = local_to_unix((2026, 12, 7, 21, 46, 0, 0)).unwrap();
        let b = local_to_unix((2026, 12, 7, 21, 46, 1, 500)).unwrap();
        assert!((b - a - 1.5).abs() < 1e-6);
        assert!(clip_time(Path::new("Counter-Strike_2_2026-12-07_21-46-00.mp4"), None).is_some());
    }
}
