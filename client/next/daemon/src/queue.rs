//! Local clip queue, persisted to %LOCALAPPDATA%\Clipshare\queue.json so nothing
//! is lost when the PC restarts mid-upload.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::util;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Recorder may still be writing the file.
    Finalizing,
    /// File is complete; the game is still running.
    WaitingGame,
    /// Game ended; waiting for the upload worker.
    Ready,
    /// Being converted to AV1 before the upload (`convert_pct`).
    Converting,
    Uploading,
    /// Not uploaded automatically (rules said no). Stays for manual upload.
    Manual,
    Done,
    /// Gave up after several attempts.
    Failed,
    /// The user does not want it uploaded. Kept (and remembered by file hash),
    /// so it can be brought back and is not picked up again when renamed.
    Ignored,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    Upload,
    ManualNoVoice,
    /// In voice, but deafened the whole clip and no game shared with anyone (docs/recorder.md part 15).
    ManualAfk,
    /// In voice with nobody else.
    ManualAlone,
    /// No game was running and the user wants only clips from games uploaded by themselves.
    ManualNoGame,
    ManualNoContext,
    /// Added by hand in the window ("Nahrát klip"): never uploaded automatically.
    Picked,
}

/// Thumbnail chosen in the editor. `None` on the clip = the animated GIF.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Thumb {
    /// Still frame at this second of the clip.
    Frame(f64),
    /// Animated GIF (same as the web) starting at this second instead of the default place.
    Gif(f64),
    /// Image file picked by the user (jpg/png/webp/gif, at most 1 MiB).
    Image(PathBuf),
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct UploadProgress {
    pub upload_id: String,
    pub key: String,
    /// ETag per finished part, in order. Lets an upload resume after a restart.
    pub etags: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Clip {
    pub id: String,
    pub path: PathBuf,
    pub state: State,
    /// When the clip was saved (end of the clip), unix seconds.
    pub end_unix: f64,
    pub duration: f64,
    pub size: u64,
    pub game_pid: Option<u32>,
    pub game_exe: Option<String>,
    pub game_name: Option<String>,
    pub decision: Option<Decision>,
    pub tag_ids: Vec<i64>,
    pub upload: Option<UploadProgress>,
    pub public_id: Option<String>,
    pub attempts: u32,
    pub done_unix: f64,
    // Edits from the UI. Applied on upload (or sent by the UI itself after upload).
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Tags chosen by the user; replaces the automatic `tag_ids` when set.
    #[serde(default)]
    pub user_tags: Option<Vec<i64>>,
    #[serde(default)]
    pub can_be_public: Option<bool>,
    /// (start, end) in seconds.
    #[serde(default)]
    pub trim: Option<(f64, f64)>,
    /// File that gets uploaded: the AV1 encode, or the original when encoding
    /// did not help. Set once, so a resumed upload keeps the same file.
    #[serde(default)]
    pub encoded: Option<PathBuf>,
    /// The part of the clip `encoded` holds when it was cut (`cut` clips); the trim then starts at 0 on the server.
    #[serde(default)]
    pub encoded_range: Option<(f64, f64)>,
    /// From the own recorder: the whole clip stays on the disk, the party gets only the trimmed part
    /// (the last N seconds by default, docs/recorder.md part 12), cut out before the upload.
    #[serde(default)]
    pub cut: bool,
    /// Identity of the file content (size + start + end), so an ignored clip
    /// stays ignored after a rename or copy.
    #[serde(default)]
    pub hash: Option<String>,
    /// Added by hand in the window, not by the clip folder watcher.
    #[serde(default)]
    pub manual: bool,
    /// "Nahrát hned" on a clip waiting for the game: upload now, even without the party rule
    /// (auto-tags are still fetched first).
    #[serde(default)]
    pub upload_now: bool,
    /// Place in the upload order set by dragging in the window (1 = first); 0 = not set.
    #[serde(default)]
    pub order: u64,
    /// AV1 conversion progress while `Converting`, 0-100.
    #[serde(default)]
    pub convert_pct: Option<u8>,
    /// "Čas natočení" changed in the editor (unix seconds); `end_unix` otherwise.
    #[serde(default)]
    pub clipped_override: Option<f64>,
    #[serde(default)]
    pub thumb: Option<Thumb>,
    /// Bytes of the upload file already on the server and the speed (B/s), while `Uploading`.
    #[serde(default)]
    pub up_sent: u64,
    #[serde(default)]
    pub up_bps: u64,
    /// From the own recorder with no game running (only games on a list count, docs/recorder.md part 14).
    #[serde(default)]
    pub no_game: bool,
    /// Why the last upload attempt failed (`network`, `server`, `file`, `rejected`) and when the next one runs.
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub retry_unix: f64,
}

impl Clip {
    /// Sort key for the upload order: dragged clips by their place, the rest after them
    /// in queue order (`index` = position in the queue).
    pub fn order_key(&self, index: usize) -> u64 {
        if self.order > 0 { self.order } else { (1 << 32) + index as u64 }
    }

    pub fn new(path: PathBuf) -> Clip {
        Clip {
            id: util::new_id(),
            upload_now: false,
            order: 0,
            path,
            state: State::Finalizing,
            end_unix: util::now_unix(),
            duration: 0.0,
            size: 0,
            game_pid: None,
            game_exe: None,
            game_name: None,
            decision: None,
            tag_ids: Vec::new(),
            upload: None,
            public_id: None,
            attempts: 0,
            done_unix: 0.0,
            title: None,
            description: None,
            user_tags: None,
            can_be_public: None,
            trim: None,
            encoded: None,
            encoded_range: None,
            cut: false,
            hash: None,
            manual: false,
            convert_pct: None,
            clipped_override: None,
            thumb: None,
            up_sent: 0,
            up_bps: 0,
            no_game: false,
            error: None,
            retry_unix: 0.0,
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct Queue {
    pub clips: Vec<Clip>,
}

impl Queue {
    fn path() -> PathBuf {
        util::data_dir().join("queue.json")
    }

    pub fn load() -> Queue {
        util::load_json(&Self::path())
    }

    pub fn save(&self) {
        let path = Self::path();
        let tmp = path.with_extension("json.tmp");
        if let Ok(bytes) = serde_json::to_vec(self) {
            if fs::write(&tmp, bytes).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    pub fn has_path(&self, p: &Path) -> bool {
        self.clips.iter().any(|c| c.path == p)
    }

    /// Is a clip with this content hash ignored?
    pub fn ignored_hash(&self, hash: &str) -> bool {
        self.clips.iter().any(|c| c.state == State::Ignored && c.hash.as_deref() == Some(hash))
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    pub fn count(&self, s: State) -> usize {
        self.clips.iter().filter(|c| c.state == s).count()
    }

    /// Forget finished clips after a week so the file stays small.
    pub fn prune(&mut self) {
        let cutoff = util::now_unix() - 7.0 * 86_400.0;
        self.clips.retain(|c| !(c.state == State::Done && c.done_unix < cutoff));
    }
}
