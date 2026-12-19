//! Discord's list of games: the same public list the Discord app uses to detect
//! what you play (`/applications/detectable`). Only the Windows exe names are
//! kept, one per line as `<exe>\t<game name>`, in `%LOCALAPPDATA%\Clipshare\games.txt`
//! (the window shows the name, e.g. "R.E.P.O." instead of the changing window title).
//! Downloaded once a day: at start (when no known game runs) and after an upload run,
//! never while a game is waiting to end. Read only when a clip appears.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::Deserialize;

use crate::util;

const URL: &str = "https://discord.com/api/v9/applications/detectable";
const MAX_AGE: Duration = Duration::from_secs(24 * 3600);

#[derive(Deserialize)]
struct App {
    #[serde(default)]
    id: String,
    #[serde(default)]
    aliases: Option<Vec<String>>,
    #[serde(default)]
    icon_hash: Option<String>,
    #[serde(default)]
    name: String,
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

/// Every game with its Discord ID (`<id>\t<name>\t<alias|alias>\t<icon hash>`), for linking a games tag in the window.
fn ids_file() -> PathBuf {
    util::data_dir().join("games-ids.txt")
}

fn is_fresh() -> bool {
    // A list from an older client has no names (or no ID list): download again.
    let named = std::fs::read_to_string(file()).is_ok_and(|s| s.lines().next().is_some_and(|l| l.contains('\t'))) && std::fs::read_to_string(ids_file()).is_ok_and(|s| s.lines().next().is_some_and(|l| l.matches('\t').count() == 3));
    named
        && std::fs::metadata(file())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < MAX_AGE)
}

/// Exe patterns from the JSON: Windows, not launchers, no argument-only matches
/// (`>hl2.exe` + arguments). Lowercase, `/` as separator, like Discord stores them.
/// One `<exe>\t<game name>` line per exe (tabs and newlines in names become spaces).
fn parse(apps: &[App]) -> Vec<String> {
    let mut out: Vec<String> = apps
        .iter()
        .flat_map(|a| {
            let name = a.name.replace(['\t', '\n', '\r'], " ");
            a.executables
                .iter()
                .flatten()
                .filter(|e| e.os == "win32" && !e.is_launcher && e.arguments.is_none() && !e.name.starts_with('>'))
                .map(move |e| format!("{}\t{}", e.name.to_lowercase().replace('\\', "/"), name.trim()))
        })
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.split('\t').next() == b.split('\t').next());
    out
}

/// `<id>\t<name>\t<aliases>\t<icon hash>` for every game (also those without a Windows exe).
fn parse_ids(apps: &[App]) -> Vec<String> {
    let clean = |s: &str| s.replace(['\t', '\n', '\r', '|'], " ").trim().to_string();
    apps.iter()
        .filter(|a| !a.id.is_empty() && !a.name.trim().is_empty())
        .map(|a| {
            let aliases = a.aliases.iter().flatten().map(|x| clean(x)).collect::<Vec<_>>().join("|");
            format!("{}\t{}\t{}\t{}", a.id, clean(&a.name), aliases, a.icon_hash.as_deref().map(clean).unwrap_or_default())
        })
        .collect()
}

/// Download the list when it is missing or older than a day. Blocking; call it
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
    let list = parse(&apps);
    if list.is_empty() {
        return util::log("games list: empty, keeping the old one");
    }
    let ids = ids_file().with_extension("tmp");
    if std::fs::write(&ids, parse_ids(&apps).join("\n")).is_ok() {
        let _ = std::fs::rename(&ids, ids_file());
    }
    let tmp = file().with_extension("tmp");
    if std::fs::write(&tmp, list.join("\n")).is_ok() && std::fs::rename(&tmp, file()).is_ok() {
        util::log(&format!("games list: {} exe names", list.len()));
    }
}

pub fn spawn_refresh() {
    let _ = std::thread::Builder::new().name("games".into()).spawn(refresh_if_old);
}

/// The saved exe patterns (empty when the list was never downloaded).
pub fn load() -> Vec<String> {
    std::fs::read_to_string(file())
        .map(|s| s.lines().map(|l| l.split('\t').next().unwrap_or(l).to_string()).collect())
        .unwrap_or_default()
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
        let apps: Vec<App> = serde_json::from_str(json).unwrap();
        let lines = parse(&apps);
        assert!(parse_ids(&apps).is_empty()); // the test JSON has no IDs
        assert_eq!(lines, vec!["win64/cs2.exe\tCounter-Strike 2".to_string()]);
        let list: Vec<String> = lines.iter().map(|l| l.split('\t').next().unwrap().to_string()).collect();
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
