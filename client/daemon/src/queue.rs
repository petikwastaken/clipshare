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
    Uploading,
    /// Not uploaded automatically (rules said no). Stays for manual upload.
    Manual,
    Done,
    /// Gave up after several attempts.
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    Upload,
    ManualNoVoice,
    ManualAfk,
    ManualNoContext,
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
}

impl Clip {
    pub fn new(path: PathBuf) -> Clip {
        Clip {
            id: util::new_id(),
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
        fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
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
