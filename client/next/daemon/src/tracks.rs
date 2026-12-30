//! Sound tracks of clips from the own recorder (docs/recorder.md part 4). The first one is the finished mix, the others
//! have each kind of sound alone at full volume, so the clip can be mixed again in the player.
//! The window uses this file too (`copy.rs`), so both make the same mix.

use std::collections::BTreeMap;

/// Volumes picked in the player, in percent: `game`, `voice`, `other`, `mic`. What is missing stays as it was recorded.
pub type Volumes = BTreeMap<String, u32>;

pub const MAX_VOLUME: u32 = 200;

/// A track with one kind of sound and how loud it is in the recorded mix.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub kind: &'static str,
    pub volume: u32,
}

/// Tracks after the mix, from what `ffmpeg -i` prints. Empty for clips of other programs and for those with one sound.
pub fn read(text: &str) -> Vec<Track> {
    let mut names = Vec::new();
    let mut sound = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("Stream #") {
            sound = line.contains(" Audio:");
            if sound {
                names.push("");
            }
        } else if let (true, Some(name)) = (sound, line.strip_prefix("handler_name").and_then(|l| l.split_once(':'))) {
            if let Some(last) = names.last_mut() {
                *last = name.1.trim();
            }
        }
    }
    if names.first() != Some(&"Clipshare") {
        return Vec::new();
    }
    let track = |name: &&str| {
        let (kind, volume) = match name.strip_suffix(" %").and_then(|n| n.rsplit_once(' ')) {
            Some((kind, volume)) => (kind, volume.parse().ok()?),
            None => (*name, 100),
        };
        let kind = match kind {
            "Game" => "game",
            "Discord" => "voice",
            "Other" => "other",
            "Microphone" => "mic",
            _ => return None,
        };
        Some(Track { kind, volume })
    };
    // An unknown one would shift the numbers of the tracks.
    names[1..].iter().map(track).collect::<Option<_>>().unwrap_or_default()
}

/// ffmpeg filter that mixes the tracks again and ends in `[a]`. `None` = the recorded mix is what the user wants.
pub fn filter(tracks: &[Track], volumes: Option<&Volumes>) -> Option<String> {
    let now: Vec<u32> = tracks.iter().map(|t| volumes?.get(t.kind).copied()).zip(tracks).map(|(v, t)| v.unwrap_or(t.volume).min(MAX_VOLUME)).collect();
    if now.iter().zip(tracks).all(|(v, t)| *v == t.volume) {
        return None;
    }
    let inputs: String = (1..=tracks.len()).map(|n| format!("[0:a:{n}]")).collect();
    let weights: Vec<String> = now.iter().map(|v| format!("{:.2}", *v as f64 / 100.0)).collect();
    // The limiter only holds down peaks that would be over the maximum.
    Some(format!("{inputs}amix=inputs={}:normalize=0:weights={},alimiter=limit=0.97:level=disabled:latency=1[a]", tracks.len(), weights.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: &str = "  Stream #0:0[0x1](und): Video: hevc (Main), 1920x1080\n    Metadata:\n      handler_name    : Clipshare\n  Stream #0:1[0x2](und): Audio: aac (LC) (default)\n    Metadata:\n      handler_name    : Clipshare\n  Stream #0:2[0x3](und): Audio: aac (LC)\n    Metadata:\n      handler_name    : Game\n  Stream #0:3[0x4](und): Audio: aac (LC)\n    Metadata:\n      handler_name    : Microphone 40 %\n";

    #[test]
    fn knows_its_own_tracks() {
        assert_eq!(read(OURS), [Track { kind: "game", volume: 100 }, Track { kind: "mic", volume: 40 }]);
        assert!(read(&OURS.replace(": Clipshare", ": SoundHandler")).is_empty(), "another program");
        assert!(read(&OURS.replace("Microphone 40 %", "Guitar")).is_empty());
        assert!(read("nothing").is_empty());
    }

    #[test]
    fn mixes_only_what_changed() {
        let tracks = read(OURS);
        let with = |v: &[(&str, u32)]| filter(&tracks, Some(&v.iter().map(|(k, v)| (k.to_string(), *v)).collect()));
        assert_eq!(filter(&tracks, None), None);
        assert_eq!(with(&[("game", 100), ("mic", 40)]), None);
        assert_eq!(with(&[("voice", 0)]), None, "that one is not in the clip");
        assert_eq!(
            with(&[("mic", 0)]).unwrap(),
            "[0:a:1][0:a:2]amix=inputs=2:normalize=0:weights=1.00 0.00,alimiter=limit=0.97:level=disabled:latency=1[a]"
        );
        assert!(with(&[("game", 900)]).unwrap().contains("weights=2.00 0.40"));
    }
}
