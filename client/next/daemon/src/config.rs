//! User settings, stored as JSON in %APPDATA%\Clipshare\config.json.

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
    /// Clipshare's own recorder (`clipshare-capture.exe`, docs/recorder.md part 15): clips come from it, no folder is watched.
    Clipshare,
}

/// Settings of the own recorder. Changing them restarts the recorder (its buffer starts again).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Recording {
    /// Clip key from the settings; `None` = F8, or F9 / F7 when another program holds it.
    pub key: Option<String>,
    /// Seconds one press saves; the whole clip stays on this PC.
    pub len: u32,
    /// Seconds at the end of the clip that auto-upload sends; `None` = the whole clip.
    pub send_len: Option<u32>,
    /// "clip" = smooth 60 FPS, "game" = 30 FPS and a bit more FPS in the game.
    pub prefer: String,
    pub microphone: bool,
    /// Built-in sound id (`ping`, `cink`, `bubl`, `klap`, `party`), `own` or `off`.
    pub sound: String,
    /// File name of the own sound in `%LOCALAPPDATA%\Clipshare Next\sounds`.
    pub own_sound: Option<String>,
    /// Sound volume in percent.
    pub volume: u32,
    /// Auto-upload only clips with a game running (off by default, docs/recorder.md part 15).
    pub game_only: bool,
    /// Unix seconds until which recording is paused; 0 = recording, `PAUSED_FOREVER` = until turned back on.
    pub paused_until: u64,
}

impl Default for Recording {
    fn default() -> Self {
        Recording {
            key: None,
            len: 30,
            send_len: Some(20),
            prefer: "clip".into(),
            microphone: true,
            sound: "ping".into(),
            own_sound: None,
            volume: 100,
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

/// Where the recorder saves clips: `Videos\Clipshare`.
pub fn recorder_source() -> Source {
    Source { kind: SourceKind::Clipshare, folder: util::videos_dir().join("Clipshare") }
}

/// `paused_until` for a pause with no end time.
pub const PAUSED_FOREVER: u64 = u64::MAX;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Source {
    pub kind: SourceKind,
    pub folder: PathBuf,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// API origin, chosen on first start (self-hosted instances use their own).
    pub api_base: String,
    /// Set after the Discord login (from `/api/me`); needed for `/api/autotag`.
    pub discord_uid: Option<String>,
    /// Discord name of the logged-in account, shown in the window.
    pub account_name: Option<String>,
    /// False until the user confirmed the server address in the window.
    pub setup_done: bool,
    pub source: Option<Source>,
    /// Visibility for auto-uploaded clips. Public by default.
    pub default_public: bool,
    pub notify_summary: bool,
    /// Unix seconds until which auto-upload is paused; 0 = not paused, `PAUSED_FOREVER` = until the user turns it on.
    pub paused_until: u64,
    /// Games the user added by hand (full exe paths), like Discord's "Registered
    /// games". They count as games even when Discord's list does not know them.
    pub custom_games: Vec<String>,
    /// Convert clips to AV1 before upload (on by default).
    pub convert: bool,
    /// Encoder chosen in settings; `None` = the best detected one.
    pub encoder: Option<String>,
    pub recording: Recording,
}

/// Server address of a new install: the only place it is written is `client/server.txt`.
pub const DEFAULT_API: &str = include_str!("../../../server.txt");

impl Default for Config {
    fn default() -> Self {
        Config {
            api_base: DEFAULT_API.trim().into(),
            discord_uid: None,
            account_name: None,
            setup_done: false,
            source: None,
            default_public: true,
            notify_summary: true,
            paused_until: 0,
            custom_games: Vec::new(),
            convert: true,
            encoder: None,
            recording: Recording::default(),
        }
    }
}

impl Config {
    fn path() -> PathBuf {
        util::config_dir().join("config.json")
    }

    pub fn load() -> Config {
        util::load_json(&Self::path())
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
}
