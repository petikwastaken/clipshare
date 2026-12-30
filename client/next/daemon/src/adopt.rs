//! Moving from the older client (up to 0.1.1, only in the git history): `--take-over`, started by the installer.
//!
//! Its settings, sign-in and queue are read once into the new client. Nothing of it is deleted, so going back means
//! only installing it again. Both at once would upload every clip twice, so the older one is closed and no longer
//! starts with Windows.

use std::path::Path;

use crate::config::{Config, Source};
use crate::queue::Queue;
use crate::util::{self, w};
use crate::creds;

/// Name of the older client: its folders in AppData, sign-ins and autostart.
const OLD: &str = "Clipshare";
const OLD_CLASS: &str = "ClipshareDaemonWindow";

pub fn take_over() {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};
    crate::quit_window(OLD_CLASS);
    // SAFETY: both texts end with zero and live until the end of the statement.
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, w("Software\\Microsoft\\Windows\\CurrentVersion\\Run").as_ptr(), w(OLD).as_ptr()) };
    // Already used: what is set here wins.
    if Config::path().exists() {
        return;
    }
    let file = util::env_dir("APPDATA").join(OLD).join("config.json");
    let Some(old) = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Config>(&b).ok()) else { return };
    let token = creds::load_from(OLD, &old.api_base);
    if let Some(t) = &token {
        creds::store(&old.api_base, t);
    }
    settings(old, token.is_some()).save();
    let queue = Queue::path();
    if !queue.exists() {
        if let Some(q) = waiting(&util::env_dir("LOCALAPPDATA").join(OLD).join("queue.json")) {
            util::log(&format!("{} clips from the older client", q.clips.len()));
            q.save();
        }
    }
}

/// What is kept. The clipping program is asked again, because now it can be Clipshare itself; the clips in the folder
/// from before stay in the library.
fn settings(mut old: Config, signed: bool) -> Config {
    old.adopt_party(signed);
    let source: Option<Source> = old.source.take();
    old.library.extend(source);
    old.setup_done = false;
    old
}

fn waiting(file: &Path) -> Option<Queue> {
    let q: Queue = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    Some(q).filter(|q| !q.clips.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SourceKind;

    #[test]
    fn settings_of_the_older_client_are_kept() {
        let old = r#"{ "api_base": "https://api.a.cz", "discord_uid": "12", "account_name": "Petr", "setup_done": true,
            "source": { "kind": "Nvidia", "folder": "D:\\klipy" }, "default_public": false, "notify_summary": true, "paused_until": 0,
            "custom_games": ["C:\\hra.exe"], "convert": true, "encoder": null }"#;
        let c = settings(serde_json::from_str(old).unwrap(), true);
        assert_eq!((c.parties.len(), c.parties[0].api.as_str(), c.parties[0].discord_uid.as_deref()), (1, "https://api.a.cz", Some("12")));
        assert!(c.source.is_none() && !c.setup_done && !c.default_public);
        assert_eq!((c.library.len(), c.library[0].kind, c.custom_games.len()), (1, SourceKind::Nvidia, 1));
    }

    #[test]
    fn queue_of_the_older_client_is_read() {
        // A clip as the older client wrote it: without the fields that came with the recorder.
        let mut clip = serde_json::to_value(crate::queue::Clip::new("D:\\a.mp4".into())).unwrap();
        for new in ["api", "encoded_range", "sound", "encoded_sound", "cut", "slot", "no_game"] {
            clip.as_object_mut().unwrap().remove(new);
        }
        let file = std::env::temp_dir().join("clipshare-old-queue.json");
        std::fs::write(&file, serde_json::json!({ "clips": [clip] }).to_string()).unwrap();
        assert_eq!(waiting(&file).unwrap().clips.len(), 1);
        let _ = std::fs::remove_file(&file);
        assert!(waiting(&file).is_none());
    }
}
