//! Discord's list of games: the same public list the Discord app uses to detect
//! what you play (`/applications/detectable`). Only the Windows exe names are
//! kept, one per line as `<exe>\t<game name>`, in `%LOCALAPPDATA%\Clipshare Next\games.txt`
//! (the window shows the name, e.g. "R.E.P.O." instead of the changing window title).
//! Downloaded once a day: at start (when no known game runs) and after an upload run,
//! never while a game is waiting to end. Read only when a clip appears.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::Deserialize;

use crate::config::HiddenGame;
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

/// The saved exe patterns without the games the user removed (empty when the list was never downloaded), and the
/// exe names that are not games: those of the removed ones, whichever of them runs.
pub fn load(hidden: &[HiddenGame]) -> (Vec<String>, Vec<String>) {
    split(&std::fs::read_to_string(file()).unwrap_or_default(), hidden)
}

fn split(text: &str, hidden: &[HiddenGame]) -> (Vec<String>, Vec<String>) {
    let names: Vec<String> = hidden.iter().map(|h| h.name.trim().to_lowercase()).filter(|n| !n.is_empty()).collect();
    let mut not_games: Vec<String> = hidden.iter().map(|h| h.exe.trim().to_lowercase()).filter(|e| !e.is_empty()).collect();
    let mut list = Vec::new();
    for line in text.lines() {
        let (exe, name) = line.split_once('\t').unwrap_or((line, ""));
        if !names.is_empty() && names.contains(&name.to_lowercase()) {
            not_games.push(exe.rsplit('/').next().unwrap_or(exe).to_string());
        } else {
            list.push(exe.to_string());
        }
    }
    (list, not_games)
}

/// A running game that is surely a game: on Discord's list or added by hand.
#[derive(Debug, PartialEq)]
pub struct Known {
    /// Discord's ID, when its list has the game.
    pub id: Option<String>,
    pub name: String,
}

pub fn known(exe: &str, path: Option<&str>, custom: &[String]) -> Option<Known> {
    let ids = std::fs::read_to_string(ids_file()).unwrap_or_default();
    known_in(&std::fs::read_to_string(file()).unwrap_or_default(), &ids, exe, path, custom)
}

fn known_in(list: &str, ids: &str, exe: &str, path: Option<&str>, custom: &[String]) -> Option<Known> {
    let named = list.lines().filter_map(|l| l.split_once('\t')).find(|(e, n)| !n.is_empty() && matches(&[e.to_string()], exe, path)).map(|(_, n)| n);
    match named {
        Some(n) => {
            let id = ids.lines().filter_map(|l| l.split_once('\t')).find(|(_, rest)| rest.split('\t').next() == Some(n)).map(|(id, _)| id.to_string());
            Some(Known { id, name: n.to_string() })
        }
        None => {
            let file = custom.iter().filter_map(|p| p.rsplit(['\\', '/']).next()).find(|f| f.eq_ignore_ascii_case(exe))?;
            Some(Known { id: None, name: file.strip_suffix(".exe").or(file.strip_suffix(".EXE")).unwrap_or(file).to_string() })
        }
    }
}

/// Name of a running game for people: Discord's, else the one of its file.
pub fn name_of(exe: &str, path: Option<&str>, custom: &[String]) -> String {
    let text = std::fs::read_to_string(file()).unwrap_or_default();
    let named = text.lines().filter_map(|l| l.split_once('\t')).find(|(e, n)| !n.is_empty() && matches(&[e.to_string()], exe, path)).map(|(_, n)| n.to_string());
    named.unwrap_or_else(|| {
        let file = custom.iter().filter_map(|p| p.rsplit(['\\', '/']).next()).find(|f| f.eq_ignore_ascii_case(exe)).unwrap_or(exe);
        file.strip_suffix(".exe").or(file.strip_suffix(".EXE")).unwrap_or(file).to_string()
    })
}

/// A game's name as a folder: without what Windows does not allow there.
pub fn folder_name(game: &str) -> String {
    let clean: String = game.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).filter(|c| !"™®©".contains(*c)).collect();
    let clean: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    let clean = clean.trim_matches(|c| c == '.' || c == ' ');
    let device = ["con", "prn", "aux", "nul"].iter().any(|d| clean.eq_ignore_ascii_case(d));
    if clean.is_empty() || device { format!("{clean}_") } else { clean.to_string() }
}

/// Does a process match an entry? Discord's way: the exe path ends with the
/// entry (`win64/cs2.exe` matches `...\game\bin\win64\cs2.exe`). Without the
/// full path (anti-cheat can block reading it) the exe name alone decides.
pub fn matches(list: &[String], exe: &str, full_path: Option<&str>) -> bool {
    let path = full_path.map(|p| format!("/{}", p.to_lowercase().replace('\\', "/")));
    list.iter().any(|entry| {
        let name = entry.rsplit('/').next().unwrap_or(entry);
        name == exe && path.as_ref().is_none_or(|p| p.ends_with(&format!("/{entry}")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_game_goes_with_all_its_programs() {
        let text = "robloxplayerbeta.exe\tRoblox\nroblox/windows10universal.exe\tRoblox\nwin64/cs2.exe\tCounter-Strike 2";
        let hidden = [HiddenGame { name: "Roblox".into(), exe: String::new() }, HiddenGame { name: "Malování".into(), exe: "MSPaint.exe".into() }];
        let (list, not_games) = split(text, &hidden);
        assert_eq!(list, ["win64/cs2.exe"]);
        assert_eq!(not_games, ["mspaint.exe", "robloxplayerbeta.exe", "windows10universal.exe"]);
        assert_eq!(split(text, &[]).0.len(), 3);
    }

    #[test]
    fn only_a_known_game_gets_a_tag() {
        let list = "win64/cs2.exe\tCounter-Strike 2\nosu!.exe\tosu!";
        let ids = "1\tCounter-Strike\t\t\n730\tCounter-Strike 2\tCS2\tabc";
        let of = |exe: &str, path: Option<&str>| known_in(list, ids, exe, path, &["D:\\Hry\\MojeHra.exe".into()]);
        assert_eq!(of("cs2.exe", Some("C:\\g\\bin\\win64\\cs2.exe")), Some(Known { id: Some("730".into()), name: "Counter-Strike 2".into() }));
        assert_eq!(of("osu!.exe", None), Some(Known { id: None, name: "osu!".into() }));
        assert_eq!(of("mojehra.exe", None), Some(Known { id: None, name: "MojeHra".into() }));
        assert_eq!(of("discord.exe", None), None);
    }

    #[test]
    fn names_of_folders() {
        assert_eq!(folder_name("Tom Clancy's Rainbow Six®: Siege"), "Tom Clancy's Rainbow Six Siege");
        assert_eq!(folder_name("Portal 2..."), "Portal 2");
        assert_eq!((folder_name("???"), folder_name("CON")), ("_".to_string(), "CON_".to_string()));
        assert_eq!(name_of("nejakahra.exe", None, &["D:\\Hry\\NejakaHra.exe".into()]), "NejakaHra");
    }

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
