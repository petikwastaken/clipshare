//! The own recorder in the daemon (docs/recorder.md, part 15): when it runs, what it says and what happens with its clips.
//! The process itself and its lines are in `recorder.rs`.

use super::*;

/// `Videos\Clipshare\Clipshare <time>.mp4` -> `Videos\Clipshare\<game>\<game> <time>.mp4`. It stays where it was when that fails.
fn into_folder(path: PathBuf, game: &str) -> PathBuf {
    let Some((dir, file)) = path.parent().zip(path.file_name().and_then(|f| f.to_str())) else { return path };
    let dir = dir.join(game);
    let new = dir.join(file.strip_prefix("Clipshare ").map_or(file.to_string(), |time| format!("{game} {time}")));
    if new.exists() || std::fs::create_dir_all(&dir).is_err() || std::fs::rename(&path, &new).is_err() {
        util::log(&format!("{} stays outside of the folder {game}", path.display()));
        return path;
    }
    new
}

impl App {
    fn recording_wanted(&self) -> bool {
        self.cfg.source.as_ref().is_some_and(|s| s.kind == config::SourceKind::Clipshare) && !self.cfg.recording.is_paused()
    }

    /// Starts or stops the recorder to match the settings. While a run is ending, waits for it (it holds the key).
    pub(super) fn sync_recorder(&mut self) {
        if !self.encoder_lost() || !self.recording_wanted() {
            // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
            unsafe { KillTimer(self.hwnd, TIMER_REC) }; // else the next try is waiting in it
        }
        if self.rec_stopping {
            return;
        }
        let wanted = self.recording_wanted();
        if wanted && self.recorder.is_none() {
            if matches!(&self.rec, Rec::Failed { code } if recorder::is_final(code)) {
                return; // waits for a change in the settings
            }
            let folder = self.cfg.source.as_ref().map(|s| s.folder.clone()).unwrap_or_else(|| config::recorder_source().folder);
            self.rec_run += 1;
            self.rec_started = std::time::Instant::now();
            self.rec_sound_failed = false;
            self.rec_no_microphone = false;
            match recorder::Recorder::start(self.hwnd as usize, self.rec_run, &self.cfg.recording, &folder) {
                Ok(r) => {
                    util::log(&format!("recorder started ({})", recorder::args(&self.cfg.recording, &folder).join(" ")));
                    self.recorder = Some(r);
                    self.rec = Rec::Starting;
                }
                Err(e) => {
                    util::log(&format!("recorder not started: {e}"));
                    self.rec = Rec::Failed { code: "missing".into() };
                }
            }
        } else if !wanted && self.recorder.is_some() {
            self.stop_recorder();
        } else if !wanted {
            self.rec = if self.recording_wanted_but_paused() { Rec::Paused { until: self.cfg.recording.paused_until } } else { Rec::Off };
        }
        self.write_rec_status();
        self.refresh();
    }

    /// There is no encoder now, but recording has worked on this PC.
    pub(super) fn encoder_lost(&self) -> bool {
        self.cfg.recording_worked && matches!(&self.rec, Rec::Failed { code } if code == "no_encoder")
    }

    pub(super) fn arm_encoder_retry(&mut self) {
        if let Some(secs) = recorder::encoder_retry(self.rec_encoder_tries) {
            self.rec_encoder_tries += 1;
            util::log(&format!("the encoder is gone, trying again in {secs} s"));
            // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
            unsafe { SetTimer(self.hwnd, TIMER_REC, secs * 1000, None) };
        }
    }

    fn recording_wanted_but_paused(&self) -> bool {
        self.cfg.source.as_ref().is_some_and(|s| s.kind == config::SourceKind::Clipshare) && self.cfg.recording.is_paused()
    }

    /// Asks the recorder to end (its buffer goes away with it); `on_recorder` gets `Exited` and syncs again.
    fn stop_recorder(&mut self) {
        if self.recorder.take().is_some() {
            self.rec_stopping = true;
        }
    }

    /// New settings: the recorder starts again with them (and an error waiting for a change is forgotten).
    pub(super) fn restart_recorder(&mut self) {
        if matches!(self.rec, Rec::Failed { .. }) {
            self.rec = Rec::Off;
        }
        self.rec_failures = 0;
        self.rec_encoder_tries = 0;
        self.stop_recorder();
        self.sync_recorder();
    }

    /// Changed settings: what can change while recording does, so a look around the settings does not throw the
    /// buffer away. Only another length or quality starts the recorder again.
    pub(super) fn apply_recording(&mut self, new: config::Recording) {
        let old = std::mem::replace(&mut self.cfg.recording, new);
        self.cfg.save();
        // A sound deleted in the window: its file here goes to the Recycle Bin, the original was never touched.
        for gone in old.sounds.iter().filter(|s| !self.cfg.recording.sounds.iter().any(|n| n.id == s.id)) {
            if let Some(file) = config::sound_file(&gone.id).map(|f| recorder::sounds_dir().join(f)).filter(|f| f.is_file()) {
                util::to_recycle_bin(&file);
            }
        }
        let live = recorder::live_changes(&old, &self.cfg.recording).filter(|_| matches!(self.rec, Rec::Recording { .. }));
        let (Some(lines), Some(r)) = (&live, &mut self.recorder) else {
            self.key_capture = false;
            return self.restart_recorder();
        };
        for line in lines {
            util::log(&format!("recorder <- {line}"));
            r.send(line);
            if line.starts_with("sound ") {
                self.rec_sound_failed = false;
            }
        }
        self.write_rec_status();
    }

    /// The window picks the clip key: the recorder gives its key up (otherwise the window would never see it pressed
    /// and a clip would be saved), then takes it back.
    pub(super) fn capture_key(&mut self, on: bool) {
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
        unsafe { KillTimer(self.hwnd, TIMER_KEY) };
        if let (Some(r), true) = (&mut self.recorder, on || self.key_capture) {
            if on {
                r.send("release");
            } else {
                recorder::key_lines(&self.cfg.recording).iter().for_each(|l| r.send(l));
            }
        }
        self.key_capture = on;
        if on {
            // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
            unsafe { SetTimer(self.hwnd, TIMER_KEY, KEY_CAPTURE_MS, None) };
        }
    }

    pub(super) fn on_recorder(&mut self, run: u32, ev: recorder::Event) {
        if run != self.rec_run {
            return;
        }
        match ev {
            recorder::Event::Ready { key, moved, codec, fps, bitrate } => {
                util::log(&format!("recording, key {key}, {codec}, {fps} FPS, {} Mbit/s", bitrate / 1_000_000));
                self.rec = Rec::Recording { key, moved, codec, fps, bitrate, taken: Vec::new() };
                self.rec_encoder_tries = 0;
                if !self.cfg.recording_worked {
                    self.cfg.recording_worked = true;
                    self.cfg.save();
                }
            }
            recorder::Event::Key { slot, key, moved } => {
                util::log(&format!("{slot} key {}", key.as_deref().unwrap_or("none")));
                if let Rec::Recording { key: k, moved: m, taken, .. } = &mut self.rec {
                    if slot == "clip" {
                        (*k, *m) = (key.unwrap_or_default(), moved);
                    } else {
                        taken.retain(|s| *s != slot);
                    }
                }
            }
            recorder::Event::KeyFailed { slot, code } => {
                util::log(&format!("{slot} key not set: {code}"));
                if let Rec::Recording { key, taken, .. } = &mut self.rec {
                    if slot == "clip" {
                        self.cfg.recording.key = Some(key.clone());
                        self.cfg.save();
                    } else if !taken.contains(&slot) {
                        taken.push(slot);
                    }
                }
            }
            recorder::Event::Saved { slot, path, end_ms, .. } => self.on_recorded_clip(slot, path, end_ms),
            recorder::Event::Skipped { reason, detail } => {
                util::log(&format!("clip not saved: {reason} {detail}"));
                // No sound has played, so the user knows only from this that the moment is not saved.
                match reason.as_str() {
                    "write" => {
                        let folder = self.cfg.source.as_ref().map_or(String::new(), |s| s.folder.display().to_string());
                        self.tray.notify(util::t("tray.clipNotSaved"), &util::tf("tray.clipNotWritten", &[("folder", folder), ("why", detail)]));
                    }
                    "empty" => self.tray.notify(util::t("tray.clipNotSaved"), util::t("tray.clipTooEarly")),
                    _ => {}
                }
            }
            recorder::Event::Microphone { ok } => {
                util::log(if ok { "microphone is back" } else { "no microphone to record" });
                self.rec_no_microphone = !ok;
            }
            recorder::Event::Playing { pids } => {
                let game = game::heard(&self.cfg, &pids);
                if let Some(r) = &mut self.recorder {
                    r.send(&game.map_or("game".into(), |pid| format!("game {pid}")));
                }
            }
            recorder::Event::MonitorChanged => {
                util::log("another monitor to record");
                return self.restart_recorder();
            }
            recorder::Event::SoundFailed => self.rec_sound_failed = true,
            recorder::Event::Error { code, detail } => {
                util::log(&format!("recorder error: {code}: {}", detail.split_whitespace().collect::<Vec<_>>().join(" ")));
                self.rec = Rec::Failed { code };
            }
            recorder::Event::Exited => {
                self.recorder = None;
                if std::mem::take(&mut self.rec_stopping) {
                    if !matches!(self.rec, Rec::Failed { .. }) {
                        self.rec = Rec::Off;
                    }
                    self.sync_recorder();
                    return;
                }
                if self.encoder_lost() && self.recording_wanted() {
                    self.arm_encoder_retry();
                }
                let failed_for_good = matches!(&self.rec, Rec::Failed { code } if recorder::is_final(code));
                if !failed_for_good && self.recording_wanted() {
                    // Crashed or the driver reset: start again, later each time it ends soon after starting.
                    self.rec_failures = if self.rec_started.elapsed().as_secs() > 60 { 1 } else { self.rec_failures + 1 };
                    let secs = (1u32 << self.rec_failures.min(6)).min(60);
                    util::log(&format!("recorder ended, starting again in {secs} s"));
                    self.rec = Rec::Starting;
                    // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
                    unsafe { SetTimer(self.hwnd, TIMER_REC, secs * 1000, None) };
                }
            }
        }
        self.write_rec_status();
        self.refresh();
    }

    /// The game of a new clip goes to its tags right away, without a network and without anybody in voice.
    pub(super) fn tag_game(&mut self, clip: &mut Clip, g: &game::GameProc) {
        let Some(known) = games::known(&g.exe, game::full_path(g.pid).as_deref(), &self.cfg.custom_games) else { return };
        let (tag, changed) = self.cfg.game_tag(&known);
        clip.user_tags = tag.map(|t| vec![t]);
        clip.game_name = Some(known.name);
        if changed {
            self.cfg.save();
        }
    }

    /// A clip from the own recorder goes straight to the queue. Only a game on a list counts (no foreground guess).
    fn on_recorded_clip(&mut self, slot: String, path: PathBuf, end_ms: i64) {
        if self.queue.lock().unwrap().has_path(&path) {
            return;
        }
        let game = game::detect_known(&self.cfg);
        if game.is_some() {
            self.stop_for_game();
        }
        let name = game.as_ref().map_or("Desktop".to_string(), |g| games::folder_name(&games::name_of(&g.exe, game::full_path(g.pid).as_deref(), &self.cfg.custom_games)));
        let path = into_folder(path, &name);
        let mut clip = Clip::new(path.clone());
        clip.end_unix = end_ms as f64 / 1000.0;
        clip.cut = true;
        clip.slot = slot;
        clip.manual = self.practice_until.is_some_and(|t| t > std::time::Instant::now());
        match game {
            Some(g) => {
                util::log(&format!("recorded clip {} during {} (pid {})", path.display(), g.exe, g.pid));
                self.tag_game(&mut clip, &g);
                clip.game_pid = Some(g.pid);
                clip.game_exe = Some(g.exe.clone());
                self.watch_game(g);
            }
            None => {
                util::log(&format!("recorded clip {} with no game", path.display()));
                clip.no_game = true;
            }
        }
        {
            let mut q = self.queue.lock().unwrap();
            q.clips.push(clip);
            q.save();
        }
        let _ = self.finalizer.send(finalize::Job { path, done: true });
        self.refresh();
    }

    /// `recorder.json` for the window: what the recorder does now (the window reads it, nothing else does).
    fn write_rec_status(&self) {
        let mut v = serde_json::to_value(&self.rec).unwrap_or_default();
        v["sound_failed"] = self.rec_sound_failed.into();
        v["no_microphone"] = self.rec_no_microphone.into();
        let path = util::data_dir().join("recorder.json");
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub(super) fn pause_recording(&mut self, until: u64) {
        self.cfg.recording.paused_until = until;
        self.cfg.save();
        self.arm_rec_pause_timer();
        self.sync_recorder();
    }

    pub(super) fn arm_rec_pause_timer(&self) {
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
        unsafe { KillTimer(self.hwnd, TIMER_REC_PAUSE) };
        let until = self.cfg.recording.paused_until;
        if !self.cfg.recording.is_paused() || until == config::PAUSED_FOREVER {
            return;
        }
        let left = (until as f64 - util::now_unix()).clamp(1.0, 7.0 * 86_400.0);
        // SAFETY: the window is ours and lives as long as the program; no pointers are passed.
        unsafe { SetTimer(self.hwnd, TIMER_REC_PAUSE, (left * 1000.0) as u32, None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_go_to_the_folder_of_their_game() {
        let dir = std::env::temp_dir().join(format!("cs-dir-{}", util::random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Clipshare 2026.12.16 - 21.25.34.349.mp4");
        std::fs::write(&file, "x").unwrap();
        let new = into_folder(file.clone(), "Valorant");
        let (there, time) = (new.is_file() && !file.exists(), names::clipshare(&new));
        let missing = into_folder(file.clone(), "Valorant");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(there && new.ends_with("Valorant/Valorant 2026.12.16 - 21.25.34.349.mp4"), "{}", new.display());
        assert!(time.is_some(), "the time in the name still works");
        assert_eq!(missing, file, "a failed move keeps the old path");
    }
}
