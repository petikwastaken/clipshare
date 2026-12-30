//! Local clip queue, persisted to %LOCALAPPDATA%\Clipshare Next\queue.json so nothing
//! is lost when the PC restarts mid-upload.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::tracks::{Volumes, MAX_VOLUME};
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
    /// Its upload was stopped by the user ("Zastavit"): it waits until they upload it.
    Stopped,
    /// The user clips alone (`Config::solo`): the clip only goes to the library.
    Solo,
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
    /// The party (`config::Party::api`) it belongs to; tag ids above zero are from there. `None` = not known yet.
    #[serde(default)]
    pub api: Option<String>,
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
    /// The best part, (start, end) in seconds: the website plays it first, the copy for a chat is this part.
    #[serde(default)]
    pub trim: Option<(f64, f64)>,
    /// What goes to Clipshare, (start, end) in seconds; `None` = all of it. Cut out of a copy just before the upload,
    /// the file here stays whole (docs/recorder.md, "Okno po dvanáctém zkoušení").
    #[serde(default)]
    pub part: Option<(f64, f64)>,
    /// `trim` and `part` are apart. Before, a recorder clip's `trim` was the part sent (`Queue::split_parts`).
    #[serde(default)]
    pub split: bool,
    /// Nothing is cut away by default any more (0.2.7, `Queue::split_parts`).
    #[serde(default)]
    pub whole: bool,
    /// File that gets uploaded: the AV1 encode, or the original when encoding
    /// did not help. Set once, so a resumed upload keeps the same file.
    #[serde(default)]
    pub encoded: Option<PathBuf>,
    /// Size of the file before it was converted for the upload; `size` is then the converted one.
    #[serde(default)]
    pub orig_size: Option<u64>,
    /// The part of the clip `encoded` holds when it was cut (`cut` clips); the trim then starts at 0 on the server.
    #[serde(default)]
    pub encoded_range: Option<(f64, f64)>,
    /// Volumes of the sound tracks picked in the player, and those `encoded` was made with.
    #[serde(default)]
    pub sound: Option<Volumes>,
    #[serde(default)]
    pub encoded_sound: Option<Volumes>,
    /// From the own recorder: the party gets the last N seconds of it by default (`part`, docs/recorder.md part 12).
    #[serde(default)]
    pub cut: bool,
    /// Key of the own recorder that saved it: `clip`, `long` or `party`.
    #[serde(default)]
    pub slot: String,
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
    /// The user does not want to name and tag it: it is not among the clips waiting for that.
    #[serde(default)]
    pub no_tags: bool,
    /// Why the last upload attempt failed (`network`, `server`, `file`, `rejected`) and when the next one runs.
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub retry_unix: f64,
}

/// Whose file is gone, is gone from the list: but not one on Clipshare, or one the worker is sending right now.
pub fn forgets_missing(c: &Clip) -> bool {
    c.public_id.is_none() && !matches!(c.state, State::Uploading | State::Converting | State::Finalizing)
}

impl Clip {
    /// Sort key for the upload order: dragged clips by their place, the rest after them
    /// in queue order (`index` = position in the queue).
    pub fn order_key(&self, index: usize) -> u64 {
        if self.order > 0 { self.order } else { (1 << 32) + index as u64 }
    }

    /// Takes the fields the editor sent; what is missing stays.
    pub fn edit(&mut self, v: &serde_json::Value) {
        if let Some(t) = v.get("title") {
            self.title = t.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        }
        if let Some(d) = v.get("description") {
            self.description = d.as_str().map(|s| s.to_string()).filter(|s| !s.is_empty());
        }
        // Another party picked by hand: a started upload and the automatic tags were for the old one.
        if let Some(api) = v["api"].as_str().filter(|a| self.public_id.is_none() && self.api.as_deref() != Some(a)) {
            self.api = Some(api.into());
            self.upload = None;
            self.tag_ids.clear();
        }
        if let Some(tags) = v["tag_ids"].as_array() {
            let tags: Vec<i64> = tags.iter().filter_map(|t| t.as_i64()).collect();
            // The editor showed the automatic tags too: what is missing now was removed by the user.
            self.tag_ids.retain(|t| tags.contains(t));
            self.user_tags = Some(tags);
        }
        if let Some(n) = v["no_tags"].as_bool() {
            self.no_tags = n;
        }
        if let Some(p) = v["can_be_public"].as_bool() {
            self.can_be_public = Some(p);
        }
        if let (Some(s), Some(e)) = (v["start"].as_f64(), v["end"].as_f64()) {
            if e > s {
                self.trim = Some((s, e));
            }
        }
        // [start, end] or null = the whole clip. Not any more once it is on Clipshare or on its way there.
        let busy = matches!(self.state, State::Uploading | State::Converting | State::Finalizing);
        if let Some(p) = v.get("part").filter(|_| self.public_id.is_none() && !busy) {
            let part = p.as_array().and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))).filter(|(s, e)| e > s);
            // An upload stopped halfway had another part: it starts again with this one.
            if part != self.part && self.upload.is_some() {
                self.upload = None;
            }
            self.part = part;
        }
        // {"game": 100, "mic": 0} or null = as it was recorded.
        if let Some(s) = v.get("sound") {
            self.sound = s.as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()?.min(MAX_VOLUME as u64) as u32))).collect());
        }
        // "Čas natočení": unix seconds, null = the file's own time.
        if let Some(t) = v.get("clipped_at") {
            self.clipped_override = t.as_f64().filter(|t| *t > 0.0);
        }
        // Thumbnail: {"frame": s}, {"gif": s}, {"image": path} or null (animated GIF, default place).
        if let Some(t) = v.get("thumb") {
            self.thumb = if let Some(s) = t["frame"].as_f64() {
                Some(Thumb::Frame(s.max(0.0)))
            } else if let Some(s) = t["gif"].as_f64() {
                Some(Thumb::Gif(s.max(0.0)))
            } else {
                t["image"].as_str().map(|p| Thumb::Image(PathBuf::from(p)))
            };
        }
    }

    /// Tags of the party to send with it: those the user picked, with the automatic ones when they only added their own.
    /// Own tags (below zero) go as the tag of the same name there (`own`), the rest of them stays here.
    pub fn party_tags(&self, own: impl Fn(i64) -> Option<i64>) -> Vec<i64> {
        let mut out: Vec<i64> = match &self.user_tags {
            Some(t) if t.is_empty() || t.iter().any(|t| *t > 0) => t.iter().copied().filter(|t| *t > 0).collect(),
            _ => self.tag_ids.clone(),
        };
        for t in self.user_tags.iter().flatten().filter(|t| **t < 0).filter_map(|t| own(*t)) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// Takes away the own tag of a game when it is the only one the clip has, so nobody has touched its tags.
    pub fn drop_own_game(&mut self, is_game: impl Fn(i64) -> bool) {
        if self.user_tags.as_ref().is_some_and(|t| t.len() == 1 && t[0] < 0 && is_game(t[0])) {
            self.user_tags = None; // not an empty list: that would mean the user removed all of them
        }
    }

    /// The party is gone (left, or not the right one): its tags mean nothing anywhere else.
    pub fn forget_party(&mut self) {
        self.api = None;
        self.upload = None;
        self.tag_ids.clear();
        if let Some(t) = self.user_tags.as_mut() {
            t.retain(|t| *t < 0);
        }
    }

    /// The app starts from the beginning: nothing is sent any more, what the user gave the clip stays. `tag` finds the own
    /// tag for one of a party (the party is signed out).
    pub fn after_reset(&mut self, mut tag: impl FnMut(i64) -> Option<i64>) {
        if self.state == State::Done {
            return; // on Clipshare, as after signing out
        }
        // The same tags the window showed: the automatic ones too, unless the user picked others.
        let picked = self.user_tags.take();
        let mut tags = match &picked {
            Some(t) if t.is_empty() || t.iter().any(|t| *t > 0) => Vec::new(),
            _ => self.tag_ids.clone(),
        };
        tags.extend(picked.iter().flatten());
        let mut mine: Vec<i64> = Vec::new();
        for t in tags.into_iter().filter_map(|t| if t < 0 { Some(t) } else { tag(t) }) {
            if !mine.contains(&t) {
                mine.push(t);
            }
        }
        self.user_tags = (picked.is_some() || !mine.is_empty()).then_some(mine);
        self.forget_party();
        if self.state != State::Ignored {
            self.state = State::Manual;
            self.decision = Some(Decision::Solo);
        }
        self.id = util::new_id(); // an upload that is just being stopped writes to the old one
        self.public_id = None;
        self.size = self.orig_size.take().unwrap_or(self.size);
        (self.encoded, self.encoded_range, self.encoded_sound, self.convert_pct) = (None, None, None, None);
        (self.upload_now, self.order, self.attempts, self.up_sent, self.up_bps) = (false, 0, 0, 0, 0);
        (self.error, self.retry_unix) = (None, 0.0);
    }

    /// "Nahrát": skips the automatic rules, and goes even while auto-upload is paused.
    pub fn send_now(&mut self) {
        self.decision = Some(Decision::Upload);
        self.upload_now = true;
        self.state = State::Ready;
        self.attempts = 0;
        self.error = None;
        self.retry_unix = 0.0;
    }

    /// From "Odebrané". The user took it out, so it is not sent and nothing is asked: an uploaded one is uploaded again,
    /// the rest is in the library, where it can still be uploaded.
    pub fn bring_back(&mut self) {
        if self.state != State::Ignored {
            return;
        }
        if self.public_id.is_some() && self.upload.is_none() {
            self.state = State::Done;
            return;
        }
        self.state = State::Manual;
        self.upload_now = false;
        self.order = 0;
        self.error = None;
        if matches!(self.decision, None | Some(Decision::Upload) | Some(Decision::Picked)) {
            self.decision = Some(Decision::Stopped);
        }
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
            api: None,
            attempts: 0,
            done_unix: 0.0,
            title: None,
            description: None,
            user_tags: None,
            can_be_public: None,
            trim: None,
            encoded: None,
            orig_size: None,
            encoded_range: None,
            sound: None,
            encoded_sound: None,
            cut: false,
            part: None,
            split: true,
            whole: true,
            slot: String::new(),
            hash: None,
            manual: false,
            convert_pct: None,
            clipped_override: None,
            thumb: None,
            up_sent: 0,
            up_bps: 0,
            no_game: false,
            no_tags: false,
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
    pub fn path() -> PathBuf {
        util::data_dir().join("queue.json")
    }

    pub fn load() -> Queue {
        let mut q: Queue = util::load_json(&Self::path());
        q.split_parts();
        q
    }

    /// Clips from before 0.2.7. Up to 0.2.4 the trim of a recorder clip was the part that went to Clipshare, in 0.2.5
    /// and 0.2.6 that part was `part`. It was chosen for the user (the last N s), so it becomes the best part: the
    /// whole clip goes, which multi-POV moments need. Only what is on its way or sent keeps its part.
    fn split_parts(&mut self) {
        for c in self.clips.iter_mut().filter(|c| !c.whole) {
            let sent = c.public_id.is_some() || matches!(c.state, State::Uploading | State::Converting);
            if !c.split && c.cut && c.part.is_none() && sent {
                c.part = c.trim;
            }
            if !sent {
                if let Some(p) = c.part.take() {
                    c.trim = c.trim.or(Some(p));
                }
            }
            // Stopped uploads were "added by hand" before.
            if c.decision == Some(Decision::Picked) && !c.manual {
                c.decision = Some(Decision::Stopped);
            }
            c.split = true;
            c.whole = true;
        }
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

    /// The file `old`, or a folder with everything in it, is `new` now. Returns how many clips it was.
    pub fn moved(&mut self, old: &Path, new: &Path) -> usize {
        let mut n = 0;
        for c in self.clips.iter_mut() {
            if let Ok(rest) = c.path.strip_prefix(old) {
                let path = if rest.as_os_str().is_empty() { new.to_path_buf() } else { new.join(rest) };
                // The same rename may be seen twice; and a new clip can have the old name already.
                if !c.path.exists() && path.exists() {
                    if c.encoded.as_ref() == Some(&c.path) {
                        c.encoded = Some(path.clone());
                    }
                    c.path = path;
                    n += 1;
                }
            }
        }
        n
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

    /// Finished clips stay in the library of the window while their file exists (the newest `KEEP_DONE`). Without the
    /// file they are forgotten after a week, so the queue stays small.
    pub fn prune(&mut self) {
        let cutoff = util::now_unix() - 7.0 * 86_400.0;
        let mut done: Vec<f64> = self.clips.iter().filter(|c| c.state == State::Done).map(|c| c.done_unix).collect();
        done.sort_by(|a, b| b.total_cmp(a));
        let oldest = done.get(KEEP_DONE).copied().unwrap_or(0.0);
        self.clips.retain(|c| c.state != State::Done || c.done_unix >= cutoff || (c.done_unix > oldest && c.path.exists()));
    }
}

const KEEP_DONE: usize = 500;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_brought_back_is_in_the_library() {
        // Only on this PC, then "Nahrát", taken out of the queue and brought back.
        let mut c = Clip::new("a.mp4".into());
        (c.state, c.decision) = (State::Manual, Some(Decision::Solo));
        c.send_now();
        c.state = State::Ignored;
        c.bring_back();
        assert_eq!((c.state, c.decision, c.upload_now), (State::Manual, Some(Decision::Stopped), false));
        (c.state, c.decision) = (State::Ignored, Some(Decision::Solo));
        c.bring_back();
        assert_eq!((c.state, c.decision), (State::Manual, Some(Decision::Solo)), "never sent: as it was");
        (c.state, c.public_id) = (State::Ignored, Some("p".into()));
        c.bring_back();
        assert_eq!(c.state, State::Done, "it is on Clipshare");
    }

    #[test]
    fn renamed_clips_keep_what_they_have() {
        let dir = std::env::temp_dir().join(format!("cs-mv-{}", util::random_hex(4)));
        std::fs::create_dir_all(dir.join("Hra")).unwrap();
        for f in ["a.mp4", "Hra/b.mp4"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let mut q = Queue::default();
        for f in ["a.mp4", "Hra\\b.mp4"] {
            let mut c = Clip::new(dir.join(f));
            c.title = Some(f.into());
            q.clips.push(c);
        }
        std::fs::rename(dir.join("a.mp4"), dir.join("eso.mp4")).unwrap();
        std::fs::rename(dir.join("Hra"), dir.join("Jina")).unwrap();
        let n = (q.moved(&dir.join("a.mp4"), &dir.join("eso.mp4")), q.moved(&dir.join("Hra"), &dir.join("Jina")), q.moved(&dir.join("a.mp4"), &dir.join("eso.mp4")));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(n, (1, 1, 0));
        assert_eq!((q.clips[0].path.clone(), q.clips[1].path.clone()), (dir.join("eso.mp4"), dir.join("Jina").join("b.mp4")));
        assert_eq!(q.clips[0].title.as_deref(), Some("a.mp4"));
    }

    #[test]
    fn the_player_saves_only_what_it_sent() {
        let mut c = Clip::new(PathBuf::from("a.mp4"));
        c.edit(&serde_json::json!({ "title": " Clutch ", "tag_ids": [-5, 7], "start": 2.0, "end": 9.5, "thumb": { "frame": 3.0 } }));
        assert_eq!((c.title.as_deref(), c.user_tags.clone(), c.trim, c.thumb.clone()), (Some("Clutch"), Some(vec![-5, 7]), Some((2.0, 9.5)), Some(Thumb::Frame(3.0))));
        c.edit(&serde_json::json!({ "title": "", "paths": ["a.mp4"], "then": "keep" }));
        assert_eq!((c.title.clone(), c.trim, c.thumb.is_some()), (None, Some((2.0, 9.5)), true), "an empty name goes away, the rest stays");
        let before = (c.title.clone(), c.user_tags.clone(), c.trim);
        c.edit(&serde_json::json!({ "no_tags": true }));
        assert_eq!((c.no_tags, (c.title.clone(), c.user_tags.clone(), c.trim)), (true, before), "nothing else changes");
        c.edit(&serde_json::json!({ "sound": { "mic": 0, "game": 900 } }));
        assert_eq!(c.sound, Some([("mic".to_string(), 0), ("game".to_string(), 200)].into()));
        c.edit(&serde_json::json!({ "sound": null }));
        assert_eq!(c.sound, None);
    }

    #[test]
    fn the_part_for_clipshare_and_the_best_part_are_apart() {
        let mut c = Clip::new(PathBuf::from("a.mp4"));
        c.state = State::Manual;
        c.edit(&serde_json::json!({ "start": 12.0, "end": 15.0, "part": [10.0, 30.0] }));
        assert_eq!((c.trim, c.part), (Some((12.0, 15.0)), Some((10.0, 30.0))));
        c.edit(&serde_json::json!({ "part": null }));
        assert_eq!(c.part, None);
        c.upload = Some(Default::default());
        c.edit(&serde_json::json!({ "part": [5.0, 20.0] }));
        assert_eq!((c.part, c.upload.is_none()), (Some((5.0, 20.0)), true), "a stopped upload starts again with the new part");
        c.public_id = Some("abc".into());
        c.edit(&serde_json::json!({ "part": [1.0, 2.0] }));
        assert_eq!(c.part, Some((5.0, 20.0)), "uploaded: what was sent stays");
        // Saved by 0.2.4: the recorder clip's trim was the part, chosen for the user. Now the whole clip goes.
        let mut old: Clip = serde_json::from_value(serde_json::json!({ "id": "x", "path": "b.mp4", "state": "Manual", "end_unix": 0.0,
            "duration": 30.0, "size": 1, "tag_ids": [], "attempts": 0, "done_unix": 0.0, "trim": [10.0, 30.0], "cut": true, "decision": "Picked" })).unwrap();
        let mut q = Queue { clips: vec![old.clone()] };
        q.split_parts();
        assert_eq!((q.clips[0].trim, q.clips[0].part, q.clips[0].decision), (Some((10.0, 30.0)), None, Some(Decision::Stopped)));
        // 0.2.5 made it a part.
        old.trim = None;
        old.part = Some((10.0, 30.0));
        old.split = true;
        q.clips = vec![old.clone()];
        q.split_parts();
        assert_eq!((q.clips[0].trim, q.clips[0].part), (Some((10.0, 30.0)), None));
        // Uploaded: what was sent stays.
        old.public_id = Some("p".into());
        q.clips = vec![old];
        q.split_parts();
        assert_eq!(q.clips[0].part, Some((10.0, 30.0)));
    }

    #[test]
    fn a_deleted_file_is_forgotten_unless_clipshare_has_it() {
        let mut c = Clip::new(PathBuf::from("a.mp4"));
        c.state = State::Manual;
        assert!(forgets_missing(&c), "only on this PC: nothing is left of it");
        c.state = State::Uploading;
        assert!(!forgets_missing(&c), "the upload says itself that the file is gone");
        c.state = State::Done;
        c.public_id = Some("abc".into());
        assert!(!forgets_missing(&c), "it is still on Clipshare");
    }

    #[test]
    fn a_reset_keeps_what_the_user_gave_the_clip() {
        let mut c = Clip::new(PathBuf::from("a.mp4"));
        c.edit(&serde_json::json!({ "title": "Ace", "description": "Mirage", "start": 2.0, "end": 9.5 }));
        (c.api, c.tag_ids, c.user_tags) = (Some("a".into()), vec![1, 2], Some(vec![-5]));
        (c.state, c.size, c.orig_size, c.encoded, c.upload_now) = (State::Uploading, 10, Some(90), Some("b.mp4".into()), true);
        let (id, own) = (c.id.clone(), |t| (t == 1).then_some(-9));
        c.after_reset(own);
        assert_eq!((c.title.as_deref(), c.description.as_deref(), c.trim), (Some("Ace"), Some("Mirage"), Some((2.0, 9.5))));
        assert_eq!((c.state, c.decision, c.upload_now), (State::Manual, Some(Decision::Solo), false), "it is not sent by itself later");
        assert_eq!((c.user_tags.clone(), c.tag_ids.len(), c.api.clone()), (Some(vec![-9, -5]), 0, None), "2 is a tag nobody knows");
        assert_eq!((c.size, c.encoded.is_some()), (90, false));
        assert_ne!(c.id, id);

        (c.user_tags, c.tag_ids, c.state) = (Some(vec![]), vec![1], State::Ignored);
        c.after_reset(own);
        assert_eq!((c.user_tags.clone(), c.state), (Some(vec![]), State::Ignored), "tags taken off by hand stay off");
        (c.user_tags, c.tag_ids) = (None, vec![2]);
        c.after_reset(own);
        assert_eq!(c.user_tags, None);
        (c.state, c.public_id) = (State::Done, Some("p".into()));
        c.after_reset(own);
        assert!(c.public_id.is_some());
    }

    #[test]
    fn own_tags_meet_the_tags_of_a_party() {
        let mut c = Clip::new(PathBuf::from("a.mp4"));
        // Tagged alone, then sent to a party that knows "clutch" (-5) as 40.
        let own = |t| (t == -5).then_some(40);
        c.user_tags = Some(vec![-5, -6]);
        assert_eq!(c.party_tags(own), [40]);
        c.tag_ids = vec![1, 2];
        assert_eq!(c.party_tags(own), [1, 2, 40], "with the tags from Discord");
        c.edit(&serde_json::json!({ "tag_ids": [2, -6] }));
        assert_eq!(c.party_tags(own), [2], "1 was removed by hand");
        c.edit(&serde_json::json!({ "tag_ids": [-6] }));
        assert!(c.party_tags(own).is_empty(), "and then 2 as well");
        c.edit(&serde_json::json!({ "tag_ids": [] }));
        assert!(c.party_tags(own).is_empty());
        c.user_tags = Some(vec![7, -5]);
        c.api = Some("a".into());
        c.forget_party();
        assert_eq!((c.api.clone(), c.user_tags.clone()), (None, Some(vec![-5])));
    }

    #[test]
    fn uploaded_clips_stay_while_their_file_does() {
        let file = std::env::temp_dir().join(format!("cs-lib-{}.mp4", util::random_hex(4)));
        fs::write(&file, "").unwrap();
        let done = |path: &Path, days: f64| {
            let mut c = Clip::new(path.to_path_buf());
            (c.state, c.done_unix) = (State::Done, util::now_unix() - days * 86_400.0);
            c
        };
        let gone = file.with_extension("gone.mp4");
        let mut q = Queue { clips: vec![done(&file, 90.0), done(&gone, 90.0), done(&gone, 1.0)] };
        q.prune();
        let _ = fs::remove_file(&file);
        assert_eq!(q.clips.len(), 2);
        assert_eq!(q.clips[0].path, file);
    }
}
