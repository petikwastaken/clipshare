//! User settings, stored as JSON in %APPDATA%\Clipshare Next\config.json.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::util;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SourceKind {
    Nvidia,
    Medal,
    SteelSeries,
    Amd,
    Custom,
    /// Clipshare's own recorder (`clipshare-capture.exe`, docs/recorder.md part 15): it reports new clips itself, the folder
    /// is watched only for deleted and renamed ones.
    Clipshare,
}

/// Settings of the own recorder. Most of them change while it runs (`recorder::live_changes`), the others start it again
/// with an empty buffer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Recording {
    /// Clip key from the settings; `None` = F8, or F9 / F7 when another program holds it.
    pub key: Option<String>,
    /// Seconds one press saves; the whole clip stays on this PC.
    pub len: u32,
    /// Second key for a longer clip and how many seconds it saves; `None` = not used.
    pub long_key: Option<String>,
    pub long_len: u32,
    /// The key it had when it was turned off, to have it back.
    pub long_was: Option<String>,
    /// Key that starts a party clip. The server cannot do it yet (docs/recorder.md part 6), so only this PC is saved.
    pub party_key: Option<String>,
    /// Seconds at the end of the clip that auto-upload sends; `None` = the whole clip.
    pub send_len: Option<u32>,
    /// "clip" = the size of the screen at 60 FPS, "game" = 720p, 60 FPS, 7 Mbit/s, "custom" = `fps` to `codec` below.
    pub prefer: String,
    /// Windows id of the monitor to record; `None` = the primary one, also while this one is not connected.
    pub monitor: Option<String>,
    /// 0 = as the monitor.
    pub fps: u32,
    /// At most this many lines; 0 = as the screen.
    pub height: u32,
    /// Mbit/s; 0 = by the resolution, codec and FPS.
    pub bitrate: u32,
    /// `av1`, `hevc`, `h264`; `None` = the best one the graphics card has.
    pub codec: Option<String>,
    pub microphone: bool,
    /// Windows id of the microphone; `None` = the default one.
    pub mic_device: Option<String>,
    /// Mixer: how loud each one is in the clip, in percent (at most 200).
    pub computer_volume: u32,
    pub voice_volume: u32,
    pub mic_volume: u32,
    /// Keep the game, Discord, other programs and the microphone also apart, to mix the clip later. Off by default: it
    /// takes more memory.
    pub tracks: bool,
    /// Built-in sound id of the recorder (`clipshare`, `sklo`...), `mix-<seed>` (mixed in the window), `file:<name>`
    /// (a file of the user, copied to `%LOCALAPPDATA%\Clipshare Next\sounds`) or `off`.
    pub sound: String,
    /// The same for a party clip.
    pub party_sound: String,
    /// What the user mixed or added, as many as they like.
    pub sounds: Vec<Sound>,
    /// Older settings with one own file for each, moved to `sounds` at start.
    #[serde(skip_serializing)]
    pub own_sound: Option<String>,
    #[serde(skip_serializing)]
    pub party_own_sound: Option<String>,
    /// Volume of both sounds in percent, at most 100 (older settings may have up to 200).
    pub volume: u32,
    /// Auto-upload only clips with a game running (off by default, docs/recorder.md part 15).
    pub game_only: bool,
    /// Unix seconds until which recording is paused; 0 = recording, `PAUSED_FOREVER` = until turned back on.
    pub paused_until: u64,
}

/// A sound of the user: `mix-<seed>` or `file:<name>`. Without a name the window shows the seed or the file name.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Sound {
    pub id: String,
    pub name: String,
}

/// File name of an own sound. Only a plain name: the id comes from the window and the file can be deleted by it.
pub fn sound_file(id: &str) -> Option<&str> {
    id.strip_prefix("file:").filter(|n| !n.is_empty() && !n.starts_with('.') && !n.contains(['\\', '/', ':', '"']))
}

fn is_own(id: &str) -> bool {
    sound_file(id).is_some() || id.strip_prefix("mix-").is_some_and(|n| n.parse::<u32>().is_ok())
}

/// Sounds of the recorder that the window offers (`capture/src/sound.rs`).
const BUILT_IN: [&str; 8] = ["clipshare", "cvak", "ticho", "zpet", "sklo", "medaile", "garmin", "party"];

impl Recording {
    /// New settings from the window. Its `paused_until` is not even read: "until I turn it on" is `u64::MAX`,
    /// which JavaScript rounds up, and the whole change would be refused.
    pub fn changed(&self, mut new: serde_json::Value) -> serde_json::Result<Recording> {
        if let Some(o) = new.as_object_mut() {
            o.remove("paused_until");
        }
        let mut r: Recording = serde_json::from_value(new)?;
        r.paused_until = self.paused_until;
        r.len = r.len.clamp(5, 900);
        r.long_len = r.long_len.clamp(5, 900);
        r.volume = r.volume.min(100);
        r.send_len = r.send_len.filter(|n| *n < r.len);
        r.tidy();
        Ok(r)
    }

    /// One key cannot save two kinds of a clip: the clip key wins, then the long one.
    /// Sounds that are gone become the nearest one there is, otherwise the recorder would be silent.
    pub fn tidy(&mut self) {
        for (s, file) in [(&mut self.sound, self.own_sound.take()), (&mut self.party_sound, self.party_own_sound.take())] {
            if let Some(id) = file.map(|f| format!("file:{f}")).filter(|id| is_own(id)) {
                if s == "own" {
                    *s = id.clone();
                }
                self.sounds.push(Sound { id, name: String::new() });
            }
            let new = match s.as_str() {
                "basa" | "kick" => "medaile",
                "off" => continue,
                id if is_own(id) => {
                    // The one in use is always in the list.
                    self.sounds.push(Sound { id: id.into(), name: String::new() });
                    continue;
                }
                "klakson" => "party",
                _ if BUILT_IN.contains(&s.as_str()) => continue,
                _ => "clipshare",
            };
            *s = new.into();
        }
        let mut seen = std::collections::HashSet::new();
        self.sounds.retain(|s| is_own(&s.id) && seen.insert(s.id.clone()));
        for s in &mut self.sounds {
            s.name = s.name.trim().chars().take(40).collect();
        }
        self.long_key = self.long_key.take().filter(|k| Some(k) != self.key.as_ref());
        self.party_key = self.party_key.take().filter(|k| Some(k) != self.key.as_ref() && Some(k) != self.long_key.as_ref());
    }
}

impl Default for Recording {
    fn default() -> Self {
        Recording {
            key: None,
            len: 30,
            long_key: Some("Ctrl+F8".into()),
            long_len: 120,
            long_was: None,
            party_key: Some("Alt+F8".into()),
            send_len: Some(20),
            prefer: "clip".into(),
            monitor: None,
            fps: 60,
            height: 0,
            bitrate: 0,
            codec: None,
            microphone: true,
            mic_device: None,
            computer_volume: 100,
            voice_volume: 100,
            mic_volume: 100,
            tracks: false,
            sound: "clipshare".into(),
            party_sound: "party".into(),
            sounds: Vec::new(),
            own_sound: None,
            party_own_sound: None,
            volume: 70,
            game_only: false,
            paused_until: 0,
        }
    }
}

impl Recording {
    pub fn is_paused(&self) -> bool {
        self.paused_until as f64 > util::now_unix()
    }
}

/// A removed game: the whole game by its name on Discord's list (Roblox has two programs), or a program by its exe.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HiddenGame {
    pub name: String,
    /// `robloxplayerbeta.exe`; empty when it was picked from the list by name.
    pub exe: String,
}

/// Where the recorder saves clips: `Videos\Clipshare`.
pub fn recorder_source() -> Source {
    Source { kind: SourceKind::Clipshare, folder: util::videos_dir().join("Clipshare") }
}

/// `paused_until` for a pause with no end time.
pub const PAUSED_FOREVER: u64 = u64::MAX;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Source {
    pub kind: SourceKind,
    pub folder: PathBuf,
}

/// A party the user is in: one Clipshare server. The sign-in itself is in the Credential Manager (`creds.rs`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Party {
    pub api: String,
    /// What the user (or later the server) calls it; the window shows the address without it.
    pub name: Option<String>,
    /// From `/api/me`; needed for `/api/autotag`.
    pub discord_uid: Option<String>,
    /// Discord name of the account.
    pub account_name: Option<String>,
}

/// A tag only for this user: it stays in this app. Same fields as a tag from the server, the id is below zero.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LocalTag {
    pub id: i64,
    pub label: String,
    pub category: String,
    pub background_color: String,
    pub text_color: String,
    /// What it belongs to, like the links of a tag of the party (API.md 10.7): only games here.
    #[serde(default)]
    pub links: Vec<TagLink>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TagLink {
    /// `game` (Discord's ID) or `game_name` (small letters).
    pub kind: String,
    pub external_id: String,
}

/// The longest name of a tag the backend takes (API.md 10.2).
const TAG_LABEL_MAX: usize = 32;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// The main party: a clip goes there when nothing says which one it belongs to. Empty without a party.
    pub api_base: String,
    /// All parties the user is in. Which one a clip goes to is decided by who was in voice (`pipeline::route`).
    pub parties: Vec<Party>,
    /// Older settings with one party, moved to `parties` at start.
    #[serde(skip_serializing)]
    pub discord_uid: Option<String>,
    #[serde(skip_serializing)]
    pub account_name: Option<String>,
    /// False until the user confirmed the server address in the window.
    pub setup_done: bool,
    /// Clips only for themselves: no server, no sign-in, nothing is uploaded.
    pub solo: bool,
    pub source: Option<Source>,
    /// Folders with older clips of other programs: the library shows them too, nothing is copied or watched.
    pub library: Vec<Source>,
    /// Visibility for auto-uploaded clips. Public by default.
    pub default_public: bool,
    pub notify_summary: bool,
    /// Starting with Windows was turned on once, at the first start. After that only the user changes it.
    pub autostart_set: bool,
    /// The own recorder has already recorded on this PC, so a missing encoder is not for good.
    pub recording_worked: bool,
    /// Unix seconds until which auto-upload is paused; 0 = not paused, `PAUSED_FOREVER` = until the user turns it on.
    pub paused_until: u64,
    /// Games the user added by hand (full exe paths), like Discord's "Registered
    /// games". They count as games even when Discord's list does not know them.
    pub custom_games: Vec<String>,
    /// Programs that are not games for this user, whatever Discord's list says. They win over `custom_games`.
    pub hidden_games: Vec<HiddenGame>,
    /// Convert clips to AV1 before upload (on by default).
    pub convert: bool,
    /// Encoder chosen in settings; `None` = the best detected one.
    pub encoder: Option<String>,
    pub recording: Recording,
    pub local_tags: Vec<LocalTag>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            api_base: String::new(),
            parties: Vec::new(),
            discord_uid: None,
            account_name: None,
            setup_done: false,
            solo: false,
            source: None,
            library: Vec::new(),
            default_public: true,
            notify_summary: true,
            autostart_set: false,
            recording_worked: false,
            paused_until: 0,
            custom_games: Vec::new(),
            hidden_games: Vec::new(),
            convert: true,
            encoder: None,
            recording: Recording::default(),
            local_tags: Vec::new(),
        }
    }
}

impl Config {
    /// The own tag that is the same thing as this one of a party, made when there is none (for a clip the party is gone from).
    pub fn own_copy(&mut self, tag: &LocalTag) -> i64 {
        let label = tag.label.trim().to_lowercase();
        let links: Vec<TagLink> = tag.links.iter().filter(|l| l.kind == "game" || l.kind == "game_name").cloned().collect();
        if let Some(t) = self.local_tags.iter().find(|t| t.label.trim().to_lowercase() == label || t.links.iter().any(|l| links.contains(l))) {
            return t.id;
        }
        let id = self.new_tag_id();
        self.local_tags.push(LocalTag { id, links, ..tag.clone() });
        id
    }

    fn new_tag_id(&self) -> i64 {
        let lowest = self.local_tags.iter().map(|t| t.id).min().unwrap_or(0);
        (-(crate::util::now_unix() * 1000.0) as i64).min(lowest - 1)
    }

    /// The own tag of a game, made when there is none: the one linked with it, else the one with its name. The second
    /// value says that the tags have changed. When a party has a tag of the same game, the window shows that one and
    /// the upload sends it (`LocalTag::is`).
    pub fn game_tag(&mut self, game: &crate::games::Known) -> (Option<i64>, bool) {
        let mut links: Vec<TagLink> = game.id.iter().map(|id| TagLink { kind: "game".into(), external_id: id.clone() }).collect();
        links.push(TagLink { kind: "game_name".into(), external_id: game.name.to_lowercase() });
        if let Some(t) = self.local_tags.iter().find(|t| t.links.iter().any(|l| links.contains(l))) {
            return (Some(t.id), false);
        }
        let label: String = game.name.trim().chars().take(TAG_LABEL_MAX).collect::<String>().trim().to_string();
        if let Some(t) = self.local_tags.iter_mut().find(|t| t.label.trim().to_lowercase() == label.to_lowercase()) {
            // The same word can mean something else ("Clutch" the event): then the clip stays without a tag.
            if t.category != "games" {
                return (None, false);
            }
            t.links.extend(links);
            return (Some(t.id), true);
        }
        let id = self.new_tag_id();
        self.local_tags.push(LocalTag { id, label, category: "games".into(), background_color: "#1d4ed8".into(), text_color: "#ffffff".into(), links });
        (Some(id), true)
    }

    pub fn path() -> PathBuf {
        util::config_dir().join("config.json")
    }

    pub fn load() -> Config {
        let mut c: Config = util::load_json(&Self::path());
        let before = c.recording.clone();
        c.recording.tidy();
        if before != c.recording {
            c.save(); // the window reads the file
        }
        c
    }

    pub fn save(&self) {
        let path = Self::path();
        let tmp = path.with_extension("json.tmp");
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            if fs::write(&tmp, bytes).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused_until as f64 > util::now_unix()
    }

    /// Settings from before there could be more parties. `signed`: there is a sign-in for `api_base`.
    /// An address nobody ever signed in to is forgotten: older versions had one built in.
    pub fn adopt_party(&mut self, signed: bool) -> bool {
        let (discord_uid, account_name) = (self.discord_uid.take(), self.account_name.take());
        if !self.parties.is_empty() {
            return false;
        }
        if !(signed || discord_uid.is_some()) {
            return !std::mem::take(&mut self.api_base).is_empty();
        }
        self.parties.push(Party { api: self.api_base.clone(), name: None, discord_uid, account_name });
        true
    }

    /// Records or watches somewhere else from now on. The clips from before stay in the library.
    pub fn change_source(&mut self, new: Source) {
        if let Some(old) = self.source.take().filter(|o| o.folder != new.folder && !self.library.iter().any(|l| l.folder == o.folder)) {
            self.library.push(old);
        }
        self.library.retain(|l| l.folder != new.folder);
        self.source = Some(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_game_has_one_tag() {
        use crate::games::Known;
        let mut c = Config::default();
        let cs = Known { id: Some("730".into()), name: "Counter-Strike 2".into() };
        let (id, changed) = c.game_tag(&cs);
        assert!(changed && id.unwrap() < 0);
        // Renamed by the user: still the tag of that game.
        c.local_tags[0].label = "csko".into();
        assert_eq!(c.game_tag(&cs), (id, false));
        // A tag of that name from before gets linked, one that means something else is left alone.
        let own = |id, label: &str, category: &str| LocalTag { id, label: label.into(), category: category.into(), background_color: String::new(), text_color: String::new(), links: Vec::new() };
        c.local_tags.extend([own(-5, "valorant", "games"), own(-6, "Rust", "events")]);
        assert_eq!(c.game_tag(&Known { id: Some("7".into()), name: "VALORANT".into() }), (Some(-5), true));
        assert_eq!(c.local_tags[1].links.len(), 2);
        assert_eq!(c.game_tag(&Known { id: None, name: "Rust".into() }), (None, false));
        assert_eq!(c.local_tags.len(), 3);
        // The party calls it otherwise, but it is linked with the same game.
        let theirs = |label: &str, kind: &str, ext: &str| -> crate::api::Tag { serde_json::from_value(serde_json::json!({ "id": 9, "label": label, "links": [{ "id": 1, "kind": kind, "external_id": ext }] })).unwrap() };
        assert!(theirs("CS", "game", "730").is(&c.local_tags[0]) && !theirs("CS", "game", "10").is(&c.local_tags[0]) && theirs("Csko", "user", "730").is(&c.local_tags[0]));
    }

    #[test]
    fn settings_can_change_while_recording_is_paused() {
        let paused = Recording { paused_until: PAUSED_FOREVER, ..Default::default() };
        // What JavaScript makes of u64::MAX.
        let new = serde_json::from_str(r#"{ "len": 45, "send_len": 60, "sound": "basa", "party_sound": "trofej", "volume": 200, "paused_until": 18446744073709552000 }"#).unwrap();
        let r = paused.changed(new).unwrap();
        assert_eq!((r.len, r.send_len, r.sound.as_str(), r.volume, r.paused_until), (45, None, "medaile", 100, PAUSED_FOREVER));
        let mixed = serde_json::from_str(r#"{ "sound": "mix-4821", "party_sound": "mix-" }"#).unwrap();
        let r = paused.changed(mixed).unwrap();
        assert_eq!((r.sound.as_str(), r.party_sound.as_str()), ("mix-4821", "clipshare"));
        assert_eq!(r.party_sound, "clipshare", "a sound that is gone");
        assert_eq!(r.sounds, [Sound { id: "mix-4821".into(), name: String::new() }], "the one in use is in the list");
    }

    #[test]
    fn own_sounds() {
        let old = r#"{ "sound": "own", "own_sound": "pípnutí.wav", "party_sound": "garmin", "party_own_sound": "b.mp3" }"#;
        let mut r: Recording = serde_json::from_str(old).unwrap();
        r.tidy();
        assert_eq!((r.sound.as_str(), r.party_sound.as_str()), ("file:pípnutí.wav", "garmin"));
        assert_eq!(r.sounds.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["file:pípnutí.wav", "file:b.mp3"]);
        let new = r#"{ "sound": "file:../x.wav", "party_sound": "own", "sounds": [{ "id": "mix-5", "name": " Petr " }, { "id": "mix-5" }, { "id": "file:C:\\a.wav" }, { "id": "sklo" }] }"#;
        let r = r.changed(serde_json::from_str(new).unwrap()).unwrap();
        assert_eq!((r.sound.as_str(), r.party_sound.as_str()), ("clipshare", "clipshare"));
        assert_eq!(r.sounds, [Sound { id: "mix-5".into(), name: "Petr".into() }]);
    }

    #[test]
    fn one_party_of_older_settings_is_kept() {
        let old = r#"{ "api_base": "https://api.a.cz", "discord_uid": "12", "account_name": "Petr" }"#;
        let mut c: Config = serde_json::from_str(old).unwrap();
        assert!(c.adopt_party(true) && !c.adopt_party(true));
        assert_eq!(c.parties, [Party { api: "https://api.a.cz".into(), name: None, discord_uid: Some("12".into()), account_name: Some("Petr".into()) }]);
        assert!(!Config::default().adopt_party(false), "never signed in");
        let mut c: Config = serde_json::from_str(r#"{ "api_base": "https://api.a.cz" }"#).unwrap();
        assert!(c.adopt_party(false) && c.api_base.is_empty() && c.parties.is_empty(), "the built-in address of older versions");
    }

    #[test]
    fn older_clips_stay_after_changing_the_program() {
        let at = |kind, f: &str| Source { kind, folder: f.into() };
        let mut c = Config::default();
        c.change_source(at(SourceKind::Nvidia, "D:\\klipy"));
        c.change_source(at(SourceKind::Clipshare, "C:\\c"));
        assert_eq!(c.library, [at(SourceKind::Nvidia, "D:\\klipy")]);
        c.change_source(at(SourceKind::Nvidia, "D:\\klipy"));
        assert_eq!(c.library, [at(SourceKind::Clipshare, "C:\\c")]);
    }
}
