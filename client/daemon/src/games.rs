//! Discord's list of games: the same public list the Discord app uses to detect
//! what you play (`/applications/detectable`). Only the Windows exe names are
//! kept, one per line, in `%LOCALAPPDATA%\Clipshare\games.txt`.
//! Downloaded when older than 3 days, never while a game is waiting to end
//! (at start and after an upload run). Read only when a clip appears.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::Deserialize;

use crate::util;

const URL: &str = "https://discord.com/api/v9/applications/detectable";
const MAX_AGE: Duration = Duration::from_secs(3 * 24 * 3600);

#[derive(Deserialize)]
struct App {
    #[serde(default)]
    executables: Option<Vec<Exe>>,
}

#[derive(Deserialize)]
struct Exe {
    name: String,
    os: String,
    #[serde(default)]
    is_launcher: bool,
    #[serde(default)]
    arguments: Option<String>,
}

fn file() -> PathBuf {
    util::data_dir().join("games.txt")
}

fn is_fresh() -> bool {
    std::fs::metadata(file())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < MAX_AGE)
}

/// Exe patterns from the JSON: Windows, not launchers, no argument-only matches
/// (`>hl2.exe` + arguments). Lowercase, `/` as separator, like Discord stores them.
fn parse(apps: Vec<App>) -> Vec<String> {
    let mut out: Vec<String> = apps
        .into_iter()
        .flat_map(|a| a.executables.unwrap_or_default())
        .filter(|e| e.os == "win32" && !e.is_launcher && e.arguments.is_none() && !e.name.starts_with('>'))
        .map(|e| e.name.to_lowercase().replace('\\', "/"))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Download the list when it is missing or older than 3 days. Blocking; call it
/// on a worker thread.
pub fn refresh_if_old() {
    if is_fresh() {
        return;
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .user_agent(concat!("clipshare-client/", env!("CARGO_PKG_VERSION")))
        .build();
    let apps: Vec<App> = match agent.get(URL).call() {
        Ok(r) => match serde_json::from_reader(r.into_reader()) {
            Ok(a) => a,
            Err(e) => return util::log(&format!("games list: bad JSON: {e}")),
        },
        Err(e) => return util::log(&format!("games list: download failed: {e}")),
    };
    let list = parse(apps);
    if list.is_empty() {
        return util::log("games list: empty, keeping the old one");
    }
    let tmp = file().with_extension("tmp");
    if std::fs::write(&tmp, list.join("\n")).is_ok() && std::fs::rename(&tmp, file()).is_ok() {
        util::log(&format!("games list: {} exe names", list.len()));
    }
}

pub fn spawn_refresh() {
    let _ = std::thread::Builder::new().name("games".into()).spawn(refresh_if_old);
}

/// The saved list (empty when it was never downloaded).
pub fn load() -> Vec<String> {
    std::fs::read_to_string(file()).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default()
}

/// Does a process match an entry? Discord's way: the exe path ends with the
/// entry (`win64/cs2.exe` matches `...\game\bin\win64\cs2.exe`). Without the
/// full path (anti-cheat can block reading it) the exe name alone decides.
pub fn matches(list: &[String], exe: &str, full_path: Option<&str>) -> bool {
    let path = full_path.map(|p| format!("/{}", p.to_lowercase().replace('\\', "/")));
    list.iter().any(|entry| {
        let name = entry.rsplit('/').next().unwrap_or(entry);
        name == exe && path.as_ref().map_or(true, |p| p.ends_with(&format!("/{entry}")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_matches_like_discord() {
        let json = r#"[
            {"name":"Counter-Strike 2","executables":[{"is_launcher":false,"name":"win64/cs2.exe","os":"win32"}]},
            {"name":"Squad","executables":[{"is_launcher":true,"name":"squad/squad_launcher.exe","os":"win32"}]},
            {"name":"HL2 mod","executables":[{"is_launcher":false,"name":">hl2.exe","os":"win32","arguments":"-game x"}]},
            {"name":"Mac only","executables":[{"is_launcher":false,"name":"game.app","os":"darwin"}]},
            {"name":"No exes","executables":null}
        ]"#;
        let list = parse(serde_json::from_str(json).unwrap());
        assert_eq!(list, vec!["win64/cs2.exe".to_string()]);
        let cs2 = r"D:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe";
        assert!(matches(&list, "cs2.exe", Some(cs2)));
        assert!(matches(&list, "cs2.exe", None));
        assert!(!matches(&list, "cs2.exe", Some(r"C:\Other\cs2.exe")));
        assert!(!matches(&list, "notepad.exe", None));
        // a hand-added game is stored as a full path and matches only that exe
        let custom = vec!["d:/games/mygame/mygame.exe".to_string()];
        assert!(matches(&custom, "mygame.exe", Some(r"D:\Games\MyGame\MyGame.exe")));
        assert!(!matches(&custom, "mygame.exe", Some(r"C:\Other\mygame.exe")));
    }
}
