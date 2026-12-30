//! Commands of the window: JSON in WM_COPYDATA, `cmd` says which one. The window only reads queue.json and config.json;
//! every change goes through here, so the daemon stays the only one that writes them.

use super::*;

/// A folder with clips that the window sent: one picked by hand gets recognized by the names of its clips.
fn picked_source(v: &serde_json::Value) -> Option<config::Source> {
    let folder = PathBuf::from(v["folder"].as_str()?);
    let kind = match v["kind"].as_str() {
        Some("Clipshare") => config::SourceKind::Clipshare,
        Some("Nvidia") => config::SourceKind::Nvidia,
        Some("Medal") => config::SourceKind::Medal,
        Some("SteelSeries") => config::SourceKind::SteelSeries,
        Some("Amd") => config::SourceKind::Amd,
        _ => detect::classify(&folder),
    };
    folder.is_dir().then_some(config::Source { kind, folder })
}

impl App {
    pub(super) fn on_ui_command(&mut self, v: &serde_json::Value) {
        let id = v["id"].as_str().unwrap_or("");
        let cmd = v["cmd"].as_str().unwrap_or("");
        util::log(&format!("ui command {cmd} {id}"));
        match cmd {
            "upload" => self.upload(id),
            "reorder" => {
                // Upload order from dragging in the window: the listed clips in this order.
                if let Some(ids) = v["ids"].as_array() {
                    let mut q = self.queue.lock().unwrap();
                    for (i, id) in ids.iter().filter_map(|i| i.as_str()).enumerate() {
                        if let Some(c) = q.get_mut(id) {
                            c.order = i as u64 + 1;
                        }
                    }
                    q.save();
                }
            }
            "cancel" => self.cancel(id),
            "local_tag" => {
                // A tag of somebody without a party: only in this app. New ones get their (negative) id from the window.
                if let Ok(tag) = serde_json::from_value::<config::LocalTag>(v["tag"].clone()) {
                    if tag.id < 0 && !tag.label.trim().is_empty() {
                        self.cfg.local_tags.retain(|t| t.id != tag.id);
                        self.cfg.local_tags.push(tag);
                        self.cfg.save();
                    }
                }
            }
            "tag_deleted" => self.forget_tag(v),
            "remote_gone" => self.forget_uploaded(v),
            "ignore" => {
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    if !matches!(c.state, State::Uploading | State::Converting) {
                        c.state = State::Ignored;
                        if c.hash.is_none() {
                            c.hash = util::quick_hash(&c.path);
                        }
                    }
                }
                q.save();
            }
            "unignore" => {
                let mut q = self.queue.lock().unwrap();
                if let Some(c) = q.get_mut(id) {
                    c.bring_back();
                }
                q.save();
            }
            "add_files" => self.add_files(v),
            "edit" => self.edit(id, v),
            "pause" => {
                // "until": unix seconds when auto-upload turns back on; missing = until the user turns it on.
                let until = v["until"].as_u64().filter(|u| *u as f64 > util::now_unix());
                self.pause(until.unwrap_or(config::PAUSED_FOREVER));
            }
            "resume" => self.on_command(CMD_RESUME),
            "login" => {
                // The window checked /health of a new address.
                let api = v["api"].as_str().unwrap_or(&self.cfg.api_base).trim().trim_end_matches('/').to_string();
                // Without encryption only to this PC, and not to `localhost.somewhere.com`.
                let here = ["http://127.0.0.1", "http://localhost"].iter().any(|l| api.strip_prefix(l).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])));
                if api.starts_with("https://") || here {
                    self.login(api);
                }
            }
            // The window got 401 from the backend.
            "expired" => self.signed_out(v["api"].as_str().unwrap_or(&self.cfg.api_base.clone()), false),
            "unpair" => match v["api"].as_str() {
                Some(api) => self.leave(api),
                None => self.on_command(CMD_UNPAIR),
            },
            "party_name" => {
                if let Some(p) = self.cfg.parties.iter_mut().find(|p| Some(p.api.as_str()) == v["api"].as_str()) {
                    p.name = v["name"].as_str().map(|n| n.trim().chars().take(40).collect::<String>()).filter(|n| !n.is_empty());
                    self.cfg.save();
                }
            }
            "set" => self.change_settings(v),
            "reprobe" => {
                // Look again what the graphics card can encode, in the background.
                let _ = std::thread::Builder::new().name("probe".into()).spawn(|| {
                    transcode::forget();
                    transcode::detected();
                });
            }
            "rec_pause" => {
                let until = if v["forever"].as_bool() == Some(true) { config::PAUSED_FOREVER } else { v["until"].as_u64().unwrap_or(0) };
                self.pause_recording(until);
            }
            "set_source" if v["kind"].as_str() == Some("Clipshare") => {
                // Its clips may go anywhere, another disk for example.
                let mut source = config::recorder_source();
                if let Some(f) = v["folder"].as_str().map(PathBuf::from).filter(|f| f.is_dir()) {
                    source.folder = f;
                }
                // The recorder would make it, but only after the watcher has not found it.
                let _ = std::fs::create_dir_all(&source.folder);
                self.cfg.change_source(source);
                self.cfg.save();
                self.start_watcher();
                self.restart_recorder();
            }
            "recording" => {
                // Settings of the own recorder from the window; the pause stays as it is.
                match self.cfg.recording.changed(v["recording"].clone()) {
                    Ok(r) => self.apply_recording(r),
                    Err(e) => util::log(&format!("recording settings refused: {e}")),
                }
            }
            "practice" => {
                let on = v["on"].as_bool() == Some(true);
                self.practice_until = on.then(|| std::time::Instant::now() + std::time::Duration::from_secs(300));
            }
            "delete" => self.delete_clip(id),
            "key_capture" => self.capture_key(v["on"].as_bool() == Some(true)),
            "set_source" => {
                if let Some(source) = picked_source(v) {
                    self.cfg.change_source(source);
                    self.cfg.save();
                    self.start_watcher();
                    self.sync_recorder();
                }
            }
            "library_add" => {
                // Older clips of another program: the library shows them, nothing else happens with them.
                if let Some(s) = picked_source(v) {
                    if !self.cfg.source.iter().chain(&self.cfg.library).any(|l| l.folder == s.folder) {
                        self.cfg.library.push(s);
                        self.cfg.save();
                    }
                }
            }
            "library_remove" => {
                self.cfg.library.retain(|l| Some(l.folder.to_string_lossy().as_ref()) != v["folder"].as_str());
                self.cfg.save();
            }
            "delete_file" => self.delete_file(v),
            "language" => util::language_changed(), // the tray is drawn again below
            "reset" => self.reset(v),
            _ => {}
        }
        self.refresh();
        self.maybe_start_worker();
        self.schedule_trim();
    }

    /// The user sends a clip now, whatever was decided about it.
    fn upload(&mut self, id: &str) {
        self.hold = false;
        let mut q = self.queue.lock().unwrap();
        if let Some(c) = q.get_mut(id) {
            if c.state == State::WaitingGame || (c.state == State::Ready && c.decision.is_none()) {
                // Waiting for the game to end: the user wants it now. Auto-tags still run first.
                c.upload_now = true;
                c.state = State::Ready;
            } else if matches!(c.state, State::Manual | State::Failed | State::Ready) {
                c.send_now();
            }
        }
        q.save();
    }

    /// Stops a clip that is converted, uploaded or queued: it stays in the library (kept parts of a started upload stay for
    /// later) and the worker moves on.
    fn cancel(&mut self, id: &str) {
        let mut q = self.queue.lock().unwrap();
        if let Some(c) = q.get_mut(id) {
            if matches!(c.state, State::Converting | State::Uploading | State::Ready) {
                let running = matches!(c.state, State::Converting | State::Uploading);
                c.state = State::Manual;
                c.decision = Some(queue::Decision::Stopped);
                c.upload_now = false;
                // A later upload puts it at the end, not at its old dragged place.
                c.order = 0;
                c.convert_pct = None;
                c.up_bps = 0;
                c.error = None;
                if running && self.worker_busy {
                    util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
        q.save();
    }

    /// A tag deleted in the window: clips waiting for upload must not send its ID (the server would reject the upload).
    fn forget_tag(&mut self, v: &serde_json::Value) {
        if let Some(tag) = v["id"].as_i64() {
            if tag < 0 {
                self.cfg.local_tags.retain(|t| t.id != tag);
                self.cfg.save();
            }
            let mut q = self.queue.lock().unwrap();
            // Numbers above zero mean something else in each party.
            for c in q.clips.iter_mut().filter(|c| tag < 0 || c.api.as_deref() == v["api"].as_str()) {
                c.tag_ids.retain(|t| *t != tag);
                if let Some(u) = c.user_tags.as_mut() {
                    u.retain(|t| *t != tag);
                }
            }
            q.save();
        }
    }

    /// Deleted on Clipshare, here or on the web: the clip stays in the library while its file is here, without the server
    /// copy, so it can be uploaded again.
    fn forget_uploaded(&mut self, v: &serde_json::Value) {
        let ids: Vec<&str> = v["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str()).collect();
        let mut q = self.queue.lock().unwrap();
        q.clips.retain(|c| !(c.state == State::Done && !c.path.exists() && c.public_id.as_deref().is_some_and(|p| ids.contains(&p))));
        for c in q.clips.iter_mut().filter(|c| c.public_id.as_deref().is_some_and(|p| ids.contains(&p))) {
            util::log(&format!("{} was deleted on the server", c.path.display()));
            c.public_id = None;
            c.upload = None;
            c.done_unix = 0.0;
            if c.state == State::Done {
                c.state = State::Manual;
                c.decision = Some(queue::Decision::Solo);
            }
        }
        q.save();
    }

    /// Files picked or dropped in the window: the same checks as folder clips (finished file), then the manual queue, never
    /// auto-upload. `then`: "upload" = the user sends a file from the library, so it goes as soon as it is checked;
    /// "keep" = saved in the player, with its title and tags, and it stays on this PC.
    fn add_files(&mut self, v: &serde_json::Value) {
        let then = v["then"].as_str().unwrap_or("");
        if then == "upload" {
            self.hold = false;
        }
        let paths: Vec<PathBuf> = v["paths"].as_array().map(|a| a.iter().filter_map(|p| p.as_str()).map(PathBuf::from).collect()).unwrap_or_default();
        let mut q = self.queue.lock().unwrap();
        for p in paths {
            let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase());
            if !p.is_file() || !matches!(ext.as_deref(), Some("mp4") | Some("webm")) {
                continue;
            }
            if let Some(c) = q.clips.iter_mut().find(|c| c.path == p) {
                // Already known (also ignored ones): bring it to the manual queue.
                if c.state == State::Ignored {
                    c.state = if c.public_id.is_some() && c.upload.is_none() { State::Done } else { State::Manual };
                }
                if !then.is_empty() {
                    c.edit(v);
                }
                if then == "upload" && c.state == State::Manual {
                    c.send_now();
                }
                continue;
            }
            let mut clip = Clip::new(p.clone());
            clip.manual = true;
            clip.edit(v);
            clip.upload_now = then == "upload";
            clip.decision = (then == "keep").then_some(queue::Decision::Solo);
            q.clips.push(clip);
            let _ = self.finalizer.send(finalize::Job { path: p, done: false });
        }
        q.save();
    }

    /// Title, tags, the best part... written in the player.
    fn edit(&mut self, id: &str, v: &serde_json::Value) {
        let mut q = self.queue.lock().unwrap();
        if let Some(c) = q.get_mut(id) {
            let thumb = c.thumb.clone();
            c.edit(v);
            // Already on the server: replace its thumbnail now.
            if c.thumb != thumb {
                let api = c.api.clone().unwrap_or_else(|| self.cfg.api_base.clone());
                if let (Some(pid), Some(token)) = (c.public_id.clone(), self.tokens.get(&api).cloned()) {
                    pipeline::spawn_thumbnail(api, token, c.clone(), pid);
                }
            }
        }
        q.save();
    }

    /// Only the file here, and only to the Recycle Bin. A clip on Clipshare stays there (and in the list).
    fn delete_clip(&mut self, id: &str) {
        let found = self.queue.lock().unwrap().clips.iter().find(|c| c.id == id).map(|c| (c.path.clone(), c.state));
        if let Some((path, state)) = found {
            if !matches!(state, State::Uploading | State::Converting) {
                if !path.exists() || util::to_recycle_bin(&path) {
                    let alone = !self.signed();
                    let mut q = self.queue.lock().unwrap();
                    q.clips.retain(|c| c.id != id || (c.public_id.is_some() && !alone));
                    q.save();
                    util::log(&format!("{} moved to the Recycle Bin", path.display()));
                } else {
                    util::log(&format!("{} cannot be deleted", path.display()));
                }
            }
        }
    }

    /// A clip that is only a file in the library. Only from folders the library shows, and only clips.
    fn delete_file(&self, v: &serde_json::Value) {
        let path = PathBuf::from(v["path"].as_str().unwrap_or(""));
        let ours = self.cfg.source.iter().chain(&self.cfg.library).any(|s| path.starts_with(&s.folder)) && !path.components().any(|c| c == std::path::Component::ParentDir);
        if ours && path.is_file() && detect::is_clip(&path) && !self.queue.lock().unwrap().has_path(&path) {
            let gone = util::to_recycle_bin(&path);
            util::log(&format!("{} {}", path.display(), if gone { "moved to the Recycle Bin" } else { "cannot be deleted" }));
        }
    }

    /// Changes in the settings: only what came is changed.
    fn change_settings(&mut self, v: &serde_json::Value) {
        // The main party, one of those the user is in.
        if let Some(p) = self.cfg.parties.iter().find(|p| Some(p.api.as_str()) == v["api_base"].as_str()) {
            self.cfg.api_base = p.api.clone();
        }
        if let Some(b) = v["setup_done"].as_bool() {
            self.cfg.setup_done = b;
        }
        if v["solo"].as_bool() == Some(true) {
            self.go_solo();
        }
        if let Some(b) = v["default_public"].as_bool() {
            self.cfg.default_public = b;
        }
        if let Some(b) = v["notify_summary"].as_bool() {
            self.cfg.notify_summary = b;
        }
        if let Some(b) = v["convert"].as_bool() {
            self.cfg.convert = b;
        }
        if let Some(e) = v.get("encoder") {
            // "auto" or null = the best detected encoder
            self.cfg.encoder = e.as_str().filter(|e| transcode::ENCODERS.contains(e)).map(String::from);
        }
        if let Some(list) = v["custom_games"].as_array() {
            let mut games: Vec<String> = list.iter().filter_map(|g| g.as_str()).map(|g| g.trim().to_string()).filter(|g| g.to_lowercase().ends_with(".exe")).collect();
            games.dedup();
            self.cfg.custom_games = games;
        }
        if let Ok(hidden) = serde_json::from_value::<Vec<config::HiddenGame>>(v["hidden_games"].clone()) {
            self.cfg.hidden_games = hidden.into_iter().filter(|h| !h.name.trim().is_empty() || !h.exe.trim().is_empty()).collect();
            // Clips waiting for the end of something that is no game any more do not wait.
            let waiting: Vec<(u32, String)> = {
                let q = self.queue.lock().unwrap();
                q.clips.iter().filter(|c| c.state == State::WaitingGame).filter_map(|c| Some((c.game_pid?, c.game_exe.clone()?))).collect()
            };
            for (pid, exe) in waiting {
                if self.game_running(pid) && game::is_hidden(&self.cfg, &exe) {
                    self.on_game_ended(pid);
                }
            }
        }
        self.cfg.save();
    }

    /// The app like after a fresh install: signed out, settings forgotten, converted copies deleted. Clip files are never
    /// touched, and what the user gave the clips (name, tags, best part) stays.
    /// `tags` from the window: { party: its tags }. Those on clips become own ones.
    fn reset(&mut self, v: &serde_json::Value) {
        let tags: std::collections::HashMap<String, Vec<config::LocalTag>> = v["tags"].as_object().into_iter().flatten()
            .map(|(api, l)| (api.clone(), l.as_array().into_iter().flatten().filter_map(|t| serde_json::from_value(t.clone()).ok()).collect()))
            .collect();
        util::log("reset to first run");
        util::STOP.store(true, std::sync::atomic::Ordering::Relaxed);
        self.cfg.parties.iter().for_each(|p| creds::delete(&p.api));
        self.tokens.clear();
        self.watcher = None;
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
        unsafe {
            KillTimer(self.hwnd, TIMER_PAUSE);
            KillTimer(self.hwnd, TIMER_RETRY);
            KillTimer(self.hwnd, TIMER_WATCH);
        }
        self.retry_secs = 60;
        let main = std::mem::take(&mut self.cfg.api_base);
        self.cfg = Config { local_tags: std::mem::take(&mut self.cfg.local_tags), ..Config::default() };
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
        unsafe { KillTimer(self.hwnd, TIMER_REC_PAUSE) };
        self.restart_recorder();
        {
            let mut q = self.queue.lock().unwrap();
            q.clips.retain(|c| c.state != State::Finalizing); // seconds old, nothing is written to it yet
            for c in q.clips.iter_mut() {
                let of = tags.get(c.api.as_ref().unwrap_or(&main));
                c.after_reset(|id| of?.iter().find(|t| t.id == id).map(|t| self.cfg.own_copy(t)));
            }
            q.save();
        }
        self.cfg.save();
        transcode::cleanup(&[]);
    }
}
