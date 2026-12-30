//! Work that needs the network, run on a short-lived thread after the game
//! ended: ask the backend for auto-tags, decide per clip, encode, upload.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::api::{Api, ApiError, Edit, Tag, Voice};
use crate::config::Config;
use crate::msg::{self, Pair, Worker};
use crate::queue::{Clip, Decision, Queue, State, Thumb, UploadProgress};
use crate::{transcode, util};

pub const PART_SIZE: u64 = 8 * 1024 * 1024;
const MAX_ATTEMPTS: u32 = 5;

/// `/api/autotag` caps the range at one hour.
const MAX_AUTOTAG_RANGE: f64 = 3600.0;

/// What to do with one clip, given its auto-tags (docs/recorder.md part 15, stricter than client rule 7).
/// It uploads by itself only when the author was in voice with somebody else and shared something with them:
/// not deafened for at least a moment, or the same game as somebody in the channel.
/// The backend always includes the author when they were in voice, so an empty list means "not in voice"
/// (or the bot has no data). Without `voice` (older backend) two people tags (the author and somebody else) are
/// the best guess: it misses a talk while only the author plays, and counts a deafened author whose friends talk.
pub fn decide(tags: Option<&[Tag]>, voice: Option<Voice>) -> Decision {
    let Some(tags) = tags else { return Decision::ManualNoContext };
    if tags.is_empty() {
        return Decision::ManualNoVoice;
    }
    match voice {
        Some(v) if !v.with_others => Decision::ManualAlone,
        Some(v) if v.listening || v.same_game => Decision::Upload,
        Some(_) => Decision::ManualAfk,
        None if tags.iter().filter(|t| t.category.as_deref() == Some("members")).count() >= 2 => Decision::Upload,
        None => Decision::ManualAlone,
    }
}

/// A party the user is signed in to.
#[derive(Clone)]
pub struct Account {
    pub api: String,
    pub token: String,
    pub uid: Option<String>,
}

/// One party during a run. `out`: it refused the sign-in or does not answer, so the rest of the run goes without it.
struct Server {
    account: Account,
    api: Api,
    out: bool,
}

impl Server {
    /// Who was in voice with the author between the two times.
    fn voice(&mut self, start: f64, end: f64) -> Result<(Vec<Tag>, Option<Voice>), ApiError> {
        let uid = match &self.account.uid {
            Some(u) => u.clone(),
            None => {
                let u = self.api.me()?.discord_uid;
                self.account.uid = Some(u.clone());
                u
            }
        };
        self.api.autotag(&uid, &util::iso(start), &util::iso(end))
    }
}

pub fn spawn_uploads(hwnd: usize, queue: Arc<Mutex<Queue>>, cfg: Config, accounts: Vec<Account>) {
    let _ = thread::Builder::new()
        .name("upload".into())
        .spawn(move || {
            util::STOP.store(false, std::sync::atomic::Ordering::Relaxed);
            run(hwnd, queue, cfg, accounts);
            // The game has ended, so the network is free: keep Discord's game list fresh.
            crate::games::refresh_if_old();
        });
}

/// What a party said about a clip: its place among the servers, the tags and who was there.
type Found = (usize, Vec<Tag>, Option<Voice>);

/// A server that has not answered is not worth waiting for when the clip is older than this and another one has.
const WAIT_FOR_SERVER: f64 = 3600.0;

/// Which party a clip belongs to: the one whose bot saw the author in voice. Somebody can be in voice only at one place
/// at a time, so two answers mean they moved during the clip; then the one where they were at its end gets it.
/// No party = in voice nowhere. The second value is false when no server could tell (an older one).
fn route(hwnd: usize, servers: &mut [Server], clip: &Clip, home: &str) -> Result<(Option<Found>, bool), ApiError> {
    let start = clip.end_unix - clip.duration.clamp(1.0, MAX_AUTOTAG_RANGE);
    let (mut found, mut answered, mut failed): (Vec<Found>, bool, Option<ApiError>) = (Vec::new(), false, None);
    for (i, s) in servers.iter_mut().enumerate() {
        if s.out || clip.api.as_ref().is_some_and(|a| *a != s.account.api) {
            continue;
        }
        match s.voice(start, clip.end_unix) {
            Ok((tags, voice)) => {
                answered = true;
                if !tags.is_empty() {
                    found.push((i, tags, voice));
                }
            }
            Err(ApiError::Unauthorized) => {
                s.out = true;
                msg::post(hwnd, msg::WM_WORKER, Worker::Unauthorized { api: s.account.api.clone() });
            }
            // Older server or bad request: never guess, keep the clip for manual upload.
            Err(e) if !e.is_temporary() => util::log(&format!("autotag failed at {}: {e}", s.account.api)),
            Err(e) => failed = Some(e),
        }
    }
    if let Some(e) = failed.filter(|_| !answered || util::now_unix() - clip.end_unix < WAIT_FOR_SERVER) {
        return Err(e);
    }
    let at_end: Vec<bool> = match found.len() {
        0 | 1 => vec![true; found.len()],
        _ => found.iter().map(|f| servers[f.0].voice(clip.end_unix - 2.0, clip.end_unix).is_ok_and(|(t, _)| !t.is_empty())).collect(),
    };
    let homes: Vec<bool> = found.iter().map(|f| servers[f.0].account.api == home).collect();
    Ok((best(&found, &at_end, &homes).map(|i| found.swap_remove(i)), answered))
}

/// There at the end of the clip, then with somebody, then the main party, then the first one.
fn best(found: &[Found], at_end: &[bool], home: &[bool]) -> Option<usize> {
    (0..found.len()).max_by_key(|&i| (at_end[i], decide(Some(&found[i].1), found[i].2) == Decision::Upload, home[i], std::cmp::Reverse(i)))
}

fn run(hwnd: usize, queue: Arc<Mutex<Queue>>, cfg: Config, accounts: Vec<Account>) {
    let mut servers: Vec<Server> = accounts.into_iter().map(|a| Server { api: Api::new(&a.api, Some(a.token.clone())), account: a, out: false }).collect();
    // Auto-upload paused: only the clips the user asked for ("Nahrát", "Nahrát hned").
    let only_now = cfg.is_paused();
    let wanted = |c: &Clip| !only_now || c.upload_now;
    let mut later = false;
    // Clips whose upload failed in this run; the rest goes on.
    let mut failed: Vec<String> = Vec::new();

    // 1. The party and the auto-tags for clips that have no decision or no party yet. Also during the game: one small
    // request does not make it lag, and a clip that stays here goes to the library right away.
    let need: Vec<Clip> = {
        let q = queue.lock().unwrap();
        // (A clip whose party is signed out waits for the sign-in.)
        let reachable = |c: &Clip| c.api.as_ref().is_none_or(|a| servers.iter().any(|s| *a == s.account.api));
        let open = |c: &Clip| c.state == State::Ready && (c.decision.is_none() || c.api.is_none()) || c.state == State::WaitingGame && c.decision.is_none();
        q.clips.iter().filter(|c| open(c) && wanted(c) && reachable(c)).cloned().collect()
    };
    for c in &need {
        if util::stopping() {
            break;
        }
        let (found, answered) = match route(hwnd, &mut servers, c, &cfg.api_base) {
            Ok(r) => r,
            Err(e) => {
                util::log(&format!("autotag failed, retry later: {e}"));
                later = true;
                if c.upload_now {
                    let mut q = queue.lock().unwrap();
                    if let Some(clip) = q.get_mut(&c.id) {
                        clip.attempts = clip.attempts.max(1);
                        clip.error = Some(error_kind(&e).into());
                    }
                    q.save();
                }
                continue;
            }
        };
        // Every sign-in is over: the clip waits for the next one.
        if servers.iter().all(|s| s.out) {
            break;
        }
        let (party, tags, voice) = match found {
            Some((i, t, v)) => (Some(servers[i].account.api.clone()), t, v),
            None => (None, Vec::new(), None),
        };
        let decision = if c.upload_now || c.decision == Some(Decision::Upload) {
            Decision::Upload
        } else if c.no_game && cfg.recording.game_only {
            Decision::ManualNoGame
        } else {
            decide(answered.then_some(&tags[..]), voice)
        };
        // In voice nowhere: with one party there is nothing to choose, else it is decided when the user sends it.
        let signed: Vec<&Server> = servers.iter().filter(|s| !s.out).collect();
        let default = signed.iter().find(|s| s.account.api == cfg.api_base).or(signed.first()).map(|s| s.account.api.clone());
        let party = party.or_else(|| c.api.clone()).or(default.filter(|_| decision == Decision::Upload || signed.len() == 1));
        util::log(&format!("clip {}: {decision:?} ({voice:?}) for {}", c.path.display(), party.as_deref().unwrap_or("no party yet")));
        let mut q = queue.lock().unwrap();
        // While the server was answering the user may have removed the clip, stopped it, or sent it by hand.
        if let Some(clip) = q.get_mut(&c.id).filter(|c| matches!(c.state, State::Ready | State::WaitingGame)) {
            let decision = if clip.upload_now { Decision::Upload } else { decision };
            clip.decision = Some(decision);
            // The user may have picked another party meanwhile.
            if clip.api.is_none() || clip.api == party {
                clip.api = party;
                clip.tag_ids = tags.iter().map(|t| t.id).collect();
                if let Some(t) = tags.iter().find(|t| t.category.as_deref() == Some("games")) {
                    clip.game_name = Some(t.label.clone());
                    // The bot knows the game: the tag this app gave the clip by itself is not needed.
                    clip.drop_own_game(|id| cfg.local_tags.iter().any(|l| l.id == id && !l.links.is_empty()));
                }
            }
            if decision != Decision::Upload {
                clip.state = State::Manual;
            }
        }
        q.save();
    }

    // 2. Encode and upload, one clip at a time.
    let mut encoders: Option<Vec<String>> = None; // detected once per run, only when needed
    let mut summary: Vec<(String, usize)> = Vec::new();
    loop {
        if util::stopping() {
            break;
        }
        // A game has started meanwhile: only what the user sends by hand goes, the daemon lets the rest wait for its end.
        let playing = crate::game::other_running(&cfg, 0).is_some();
        let next = {
            let mut q = queue.lock().unwrap();
            // Upload order: the one dragged highest in the window first, else the oldest in the queue.
            let pick = q
                .clips
                .iter()
                .enumerate()
                .filter(|(_, c)| c.state == State::Ready && c.decision == Some(Decision::Upload) && wanted(c) && (!playing || c.upload_now) && !failed.contains(&c.id))
                .filter(|(_, c)| servers.iter().any(|s| !s.out && c.api.as_ref() == Some(&s.account.api)))
                .min_by_key(|(i, c)| c.order_key(*i))
                .map(|(i, _)| i);
            let next = pick
                .and_then(|i| q.clips.get_mut(i))
                .map(|c| {
                    // The converted file is gone (cleaned up, deleted by hand).
                    if c.encoded.as_ref().is_some_and(|e| !e.exists()) {
                        if c.public_id.is_some() {
                            // Already on the server, only the edits are left: the thumbnail can use the original.
                            c.encoded = Some(c.path.clone());
                        } else {
                            // Its started upload has parts of that file: start over.
                            c.encoded = None;
                            c.upload = None;
                        }
                    }
                    let convert = cfg.convert && c.encoded.is_none() && c.upload.is_none();
                    c.state = if convert { State::Converting } else { State::Uploading };
                    c.convert_pct = convert.then_some(0);
                    c.clone()
                });
            // The window reads queue.json: save so it shows the new state.
            if next.is_some() {
                q.save();
            }
            next
        };
        let Some(mut clip) = next else { break };
        msg::post(hwnd, msg::WM_WORKER, Worker::Progress);

        // Encode once; a started upload keeps the file it started with. A cut clip whose trim changed in the
        // editor since is cut again, and so is one that was mixed again.
        let range = wanted_range(&clip);
        if clip.upload.is_none() && clip.encoded.is_some() && (clip.encoded_range != range || clip.encoded_sound != clip.sound) {
            if let Some(old) = clip.encoded.take().filter(|e| *e != clip.path) {
                let _ = std::fs::remove_file(old);
            }
        }
        let mut unreadable = false;
        if clip.encoded.is_none() && clip.upload.is_none() {
            let file = if cfg.convert {
                let list = encoders.get_or_insert_with(|| transcode::encoders_for(cfg.encoder.as_deref()));
                let progress = |pct: u8| {
                    let mut q = queue.lock().unwrap();
                    if let Some(c) = q.get_mut(&clip.id) {
                        c.convert_pct = Some(pct);
                    }
                    q.save();
                    drop(q);
                    msg::post(hwnd, msg::WM_WORKER, Worker::Progress);
                };
                match transcode::convert(&clip.path, &clip.id, list, range, clip.sound.as_ref(), &progress) {
                    transcode::Converted::File(f) => f,
                    transcode::Converted::Original => clip.path.clone(),
                    transcode::Converted::Stopped => {
                        let mut q = queue.lock().unwrap();
                        if let Some(c) = q.get_mut(&clip.id) {
                            // Cancelled clips are already moved to the manual queue by the daemon.
                            if c.state == State::Converting {
                                c.state = State::Ready;
                            }
                            c.convert_pct = None;
                        }
                        q.save();
                        drop(q);
                        util::log("paused: conversion stopped");
                        break;
                    }
                    transcode::Converted::Failed => {
                        // Driver or GPU changed? Probe the encoders again next run.
                        util::log("every AV1 encoder failed, uploading original");
                        transcode::forget();
                        clip.path.clone()
                    }
                }
            } else {
                clip.path.clone()
            };
            // Not converted: the part goes out with the picture copied; if even that fails, the whole clip with the trim
            // done on the server. But not one with more sound tracks: those are only for this PC.
            let tracks = file == clip.path && transcode::has_tracks(&clip.path);
            let (file, cut) = if file == clip.path && (range.is_some() || tracks) {
                match transcode::cut_copy(&clip.path, &clip.id, range, clip.sound.as_ref()) {
                    Some(f) => (f, range),
                    None => {
                        unreadable = tracks;
                        (file, None)
                    }
                }
            } else {
                (file, range)
            };
            let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(clip.size);
            let mut q = queue.lock().unwrap();
            let mut cancelled = true;
            if let Some(c) = q.get_mut(&clip.id) {
                // The converted file is kept either way (a later upload uses it).
                c.encoded = (!unreadable).then(|| file.clone());
                c.encoded_range = cut;
                c.encoded_sound = clip.sound.clone();
                c.orig_size = (file != clip.path).then(|| std::fs::metadata(&clip.path).map_or(clip.size, |m| m.len()));
                c.size = size;
                c.convert_pct = None;
                // Stopped ("Zastavit") or paused while ffmpeg was finishing: keep that state.
                // (Without a conversion it is Uploading from the start.)
                if matches!(c.state, State::Converting | State::Uploading) {
                    c.state = State::Uploading;
                    cancelled = false;
                }
            }
            q.save();
            drop(q);
            if cancelled {
                msg::post(hwnd, msg::WM_WORKER, Worker::Progress);
                continue;
            }
            msg::post(hwnd, msg::WM_WORKER, Worker::Progress);
            clip.encoded = Some(file);
            clip.encoded_range = cut;
            clip.size = size;
        }

        let Some(server) = servers.iter_mut().find(|s| clip.api.as_ref() == Some(&s.account.api)) else { break };
        let sent = if unreadable {
            Err(ApiError::Parse("read clip: ffmpeg failed".into()))
        } else {
            upload_one(&server.api, &queue, &clip, &cfg)
        };
        match sent {
            Ok(public_id) => {
                let mut q = queue.lock().unwrap();
                if let Some(c) = q.get_mut(&clip.id) {
                    c.state = State::Done;
                    c.upload_now = false;
                    c.order = 0;
                    c.public_id = Some(public_id);
                    c.done_unix = util::now_unix();
                    c.upload = None;
                    c.attempts = 0;
                    c.error = None;
                    c.up_sent = 0;
                    c.up_bps = 0;
                    if let Some(e) = c.encoded.take() {
                        if e != c.path {
                            let _ = std::fs::remove_file(e);
                        }
                    }
                }
                q.save();
                let game = clip.game_name.clone().unwrap_or_default();
                match summary.iter_mut().find(|(g, _)| *g == game) {
                    Some(s) => s.1 += 1,
                    None => summary.push((game, 1)),
                }
            }
            Err(_) if util::stopping() => {
                // Paused (or cancelled) mid-upload: not an error. The finished parts are kept for later.
                let mut q = queue.lock().unwrap();
                if let Some(c) = q.get_mut(&clip.id) {
                    if c.state == State::Uploading {
                        c.state = State::Ready;
                    }
                    let done = c.upload.as_ref().map_or(0, |u| u.etags.len() as u64 * PART_SIZE);
                    c.up_sent = done.min(c.size);
                    c.up_bps = 0;
                }
                q.save();
                drop(q);
                util::log("paused: upload stopped");
                break;
            }
            Err(e) => {
                let unauthorized = matches!(e, ApiError::Unauthorized);
                let outage = matches!(error_kind(&e), "network" | "server");
                let mut q = queue.lock().unwrap();
                if let Some(c) = q.get_mut(&clip.id) {
                    // No internet or server down is not the clip's fault: keep retrying (with backoff)
                    // and never mark it failed. Counted once, so the window warns once, not every try.
                    c.attempts = if outage { c.attempts.max(1) } else { c.attempts + 1 };
                    c.state = if c.attempts >= MAX_ATTEMPTS && !unauthorized && !outage { State::Failed } else { State::Ready };
                    c.error = Some(error_kind(&e).into());
                    c.up_bps = 0;
                }
                q.save();
                drop(q);
                util::log(&format!("upload failed {}: {e}", clip.path.display()));
                // The server is the problem: nothing else goes there now, the other parties go on.
                server.out |= unauthorized || outage;
                later |= !unauthorized;
                failed.push(clip.id.clone());
                if unauthorized {
                    msg::post(hwnd, msg::WM_WORKER, Worker::Unauthorized { api: server.account.api.clone() });
                }
                msg::post(hwnd, msg::WM_WORKER, Worker::Progress);
            }
        }
    }
    let keep: Vec<PathBuf> = queue.lock().unwrap().clips.iter().filter_map(|c| c.encoded.clone()).collect();
    transcode::cleanup(&keep);
    if later && !util::stopping() {
        return msg::post(hwnd, msg::WM_WORKER, Worker::Retry { secs: 60, summary });
    }
    // Stopped (pause, "Zastavit"): the summary waits for the end of the next run.
    msg::post(hwnd, msg::WM_WORKER, Worker::Finished { summary, stopped: util::stopping() });
}

/// Short reason for the window, which shows it in the user's language.
fn error_kind(e: &ApiError) -> &'static str {
    match e {
        ApiError::Network(_) => "network",
        ApiError::Http(c, _) if *c >= 500 || *c == 429 => "server",
        ApiError::Parse(m) if m.starts_with("open clip") || m.starts_with("read clip") => "file",
        ApiError::Unauthorized => "auth",
        _ => "rejected",
    }
}

/// The part to send, when it is not the whole clip.
fn wanted_range(clip: &Clip) -> Option<(f64, f64)> {
    let (s, e) = clip.part?;
    (s > 0.05 || e < clip.duration - 0.05).then_some((s, e))
}

/// When the sent video ends (`clipped_at`, API.md 21: the server counts its beginning from it). Of a clip cut before the
/// upload that is sooner than the moment it was saved.
fn sent_end(clip: &Clip) -> f64 {
    let cut_off = clip.encoded_range.map_or(0.0, |(_, e)| (clip.duration - e).max(0.0));
    clip.clipped_override.unwrap_or(clip.end_unix) - cut_off
}

/// The best part as the uploaded file has it: it starts at `offset` and is `length` long.
fn best_part(clip: &Clip, (length, offset): (f64, f64)) -> (f64, f64) {
    match clip.trim {
        Some((s, e)) if e - offset > 0.5 && s - offset < length - 0.5 => ((s - offset).max(0.0), (e - offset).min(length)),
        _ => (0.0, length),
    }
}

/// Length and offset of what was uploaded: a cut file starts at the trim start.
fn uploaded(clip: &Clip) -> (f64, f64) {
    match clip.encoded_range {
        Some((s, e)) => (e - s, s),
        None => (clip.duration, 0.0),
    }
}

fn upload_one(api: &Api, queue: &Arc<Mutex<Queue>>, clip: &Clip, cfg: &Config) -> Result<String, ApiError> {
    let source = clip.encoded.clone().unwrap_or_else(|| clip.path.clone());
    // `complete` already went through (the daemon stopped before the edits): only the edits are left.
    // Completing the same multipart upload again fails on the server.
    if let (Some(id), Some(_)) = (&clip.public_id, &clip.upload) {
        return finish(api, clip, cfg, &source, id.clone());
    }
    let filename = clip
        .path
        .file_stem()
        .map(|n| format!("{}.mp4", n.to_string_lossy()))
        .unwrap_or_else(|| "clip.mp4".into());
    let mut progress = match &clip.upload {
        Some(p) => p.clone(),
        None => {
            let s = api.upload_start(&filename, uploaded(clip).0)?;
            let p = UploadProgress { upload_id: s.upload_id, key: s.key, etags: Vec::new() };
            save_progress(queue, &clip.id, &p);
            p
        }
    };

    let mut file = File::open(&source).map_err(|e| ApiError::Parse(format!("open clip: {e}")))?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(clip.size);
    let parts = size.div_ceil(PART_SIZE).max(1) as u32;
    let mut buf = Vec::with_capacity(PART_SIZE as usize);
    let started = std::time::Instant::now();
    let resumed_at = progress.etags.len() as u64 * PART_SIZE;
    let mut last_save = std::time::Instant::now();
    for part in (progress.etags.len() as u32 + 1)..=parts {
        let offset = (part as u64 - 1) * PART_SIZE;
        let len = PART_SIZE.min(size - offset);
        buf.resize(len as usize, 0);
        file.seek(SeekFrom::Start(offset)).and_then(|_| file.read_exact(&mut buf)).map_err(|e| ApiError::Parse(format!("read clip: {e}")))?;
        let url = api.part_url(&progress.upload_id, &progress.key, part)?;
        // Bytes on the way and the speed since this run started, for the window (it reads queue.json every 1.5 s).
        let mut report = |sent: u64| {
            if last_save.elapsed() < Duration::from_millis(700) && sent < len {
                return;
            }
            last_save = std::time::Instant::now();
            let total = offset + sent;
            let secs = started.elapsed().as_secs_f64().max(0.5);
            let mut q = queue.lock().unwrap();
            if let Some(c) = q.get_mut(&clip.id) {
                c.up_sent = total.min(size);
                c.up_bps = ((total.saturating_sub(resumed_at)) as f64 / secs) as u64;
            }
            q.save();
        };
        let etag = api.put_part(&url, &buf, &mut report)?;
        progress.etags.push(etag);
        save_progress(queue, &clip.id, &progress);
    }
    drop(buf);

    // The user may have changed it during the upload.
    let public = queue.lock().unwrap().get_mut(&clip.id).map_or(clip.can_be_public, |c| c.can_be_public).unwrap_or(cfg.default_public);
    let public_id = api.complete(&progress.upload_id, &progress.key, &progress.etags, public)?;
    // Persist right away: from here on the clip exists on the server. Re-read the
    // entry so edits the user made in the UI during the upload are included.
    let clip = {
        let mut q = queue.lock().unwrap();
        let fresh = q.get_mut(&clip.id).map(|c| {
            c.public_id = Some(public_id.clone());
            c.clone()
        });
        q.save();
        fresh.unwrap_or_else(|| clip.clone())
    };
    finish(api, &clip, cfg, &source, public_id)
}

/// After `complete`: title, visibility, trim, tags and the thumbnail.
fn finish(api: &Api, clip: &Clip, cfg: &Config, source: &std::path::Path, public_id: String) -> Result<String, ApiError> {
    let (start, end) = best_part(clip, uploaded(clip));
    api.edit(&Edit {
        public_id: &public_id,
        title: clip.title.as_deref(),
        description: clip.description.as_deref(),
        clipped_at: util::iso(sent_end(clip)),
        can_be_public: clip.can_be_public.unwrap_or(cfg.default_public),
        start_time: start,
        end_time: end,
    })?;
    let tags = match clip.user_tags.iter().flatten().any(|t| *t < 0) {
        true => {
            let there = api.tags()?;
            clip.party_tags(|own| {
                let own = cfg.local_tags.iter().find(|t| t.id == own)?;
                there.iter().find(|t| t.is(own)).map(|t| t.id)
            })
        }
        false => clip.party_tags(|_| None),
    };
    if !tags.is_empty() {
        api.set_tags(&public_id, &tags)?;
    }
    // Thumbnail is a nice-to-have: a failure does not fail the upload.
    if let Some((img, ext)) = thumbnail_for(clip, source) {
        match api.thumbnail(&public_id, &img, &ext) {
            Err(ApiError::Unauthorized) => return Err(ApiError::Unauthorized),
            Err(e) => util::log(&format!("thumbnail failed {public_id}: {e}")),
            Ok(()) => {}
        }
    }
    Ok(public_id)
}

/// Image types `/api/clip/thumbnail` accepts and its size limit (API.md 12).
const THUMB_EXTS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "gif"];
const THUMB_MAX: u64 = 1024 * 1024;

/// Thumbnail the user picked in the editor: a frame, an own image, or the animated GIF.
fn thumbnail_for(clip: &Clip, source: &std::path::Path) -> Option<(Vec<u8>, String)> {
    // Times in the editor count from the start of the whole clip; a cut file starts later (after the upload
    // the cut file is gone and the thumbnail comes from the whole clip again).
    let (length, offset) = if *source == clip.path { (clip.duration, 0.0) } else { uploaded(clip) };
    let at = |t: f64| (t - offset).clamp(0.0, (length - 0.1).max(0.0));
    match &clip.thumb {
        Some(Thumb::Frame(t)) => transcode::frame(source, at(*t)).map(|j| (j, "jpg".to_string())),
        Some(Thumb::Image(p)) => {
            let ext = p.extension()?.to_string_lossy().to_lowercase();
            let size = std::fs::metadata(p).ok()?.len();
            if !THUMB_EXTS.contains(&ext.as_str()) || size > THUMB_MAX {
                util::log(&format!("thumbnail {} is not jpg/png/webp/gif under 1 MiB", p.display()));
                return None;
            }
            std::fs::read(p).ok().map(|b| (b, ext))
        }
        Some(Thumb::Gif(t)) => transcode::thumbnail(source, length, Some(at(*t))).map(|(b, e)| (b, e.to_string())),
        None => transcode::thumbnail(source, length, None).map(|(b, e)| (b, e.to_string())),
    }
}

/// Upload a new thumbnail for a clip that is already on the server (edited later in the window).
pub fn spawn_thumbnail(api_base: String, token: String, clip: Clip, public_id: String) {
    let _ = thread::Builder::new().name("thumbnail".into()).spawn(move || {
        let source = clip.encoded.clone().filter(|p| p.exists()).unwrap_or_else(|| clip.path.clone());
        let Some((img, ext)) = thumbnail_for(&clip, &source) else { return };
        if let Err(e) = Api::new(&api_base, Some(token)).thumbnail(&public_id, &img, &ext) {
            util::log(&format!("thumbnail failed {public_id}: {e}"));
        }
    });
}

fn save_progress(queue: &Arc<Mutex<Queue>>, id: &str, p: &UploadProgress) {
    let mut q = queue.lock().unwrap();
    if let Some(c) = q.get_mut(id) {
        c.upload = Some(p.clone());
    }
    q.save();
}

/// How long the browser login may take before we give up.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

/// Discord login (API.md): open `{api}/login?desktop=<port>&state=<secret>` in the browser. When the user has authorized it,
/// the page of the backend sends a session key with a form to 127.0.0.1; only one with our `state` is taken.
pub fn spawn_login(hwnd: usize, api_base: String) {
    let _ = thread::Builder::new().name("login".into()).spawn(move || {
        let fail = |reason: &str| msg::post(hwnd, msg::WM_PAIR, Pair::Failed { api: api_base.clone(), reason: reason.to_string() });
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(e) => return fail(&format!("{} ({e}).", util::t("login.cannotOpenLocalPort"))),
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        // Secret only this client knows: it accepts a key only with it (client/docs/backend-zmeny.md).
        let state = util::random_hex(24);
        msg::post(hwnd, msg::WM_PAIR, Pair::Open { url: format!("{api_base}/login?desktop={port}&state={state}") });

        let _ = listener.set_nonblocking(true);
        let deadline = util::now_unix() + LOGIN_TIMEOUT.as_secs_f64();
        let token = loop {
            if util::now_unix() > deadline {
                return fail(util::t("login.signTimedOutTry"));
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let form = read_login_post(&stream);
                    let token = form.as_ref().and_then(|f| login_token(f, &state));
                    let (status, page) = match (&form, &token) {
                        (_, Some(_)) => ("200 OK", util::t("login.signedCanCloseTab")),
                        (Some(_), None) => ("400 Bad Request", util::t("login.invalidResponse")),
                        (None, _) => ("404 Not Found", ""),
                    };
                    let html = format!("<!doctype html><meta charset=utf-8><title>Clipshare</title><body style=\"font:16px sans-serif;background:#111;color:#eee;display:grid;place-items:center;height:90vh\">{page}");
                    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
                    if let Some(t) = token {
                        break t;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(250)),
                Err(e) => return fail(&format!("{} ({e}).", util::t("login.signFailed"))),
            }
        };
        drop(listener);

        let api = Api::new(&api_base, Some(token.clone()));
        let (discord_uid, name) = match api.me() {
            Ok(me) => (Some(me.discord_uid), me.name),
            Err(ApiError::Unauthorized) => return fail(util::t("login.serverRejectedKeyTry")),
            Err(_) => (None, None),
        };
        let party = api.party_name();
        msg::post(hwnd, msg::WM_PAIR, Pair::Token { api: api_base, token, discord_uid, name, party });
    });
}

/// Body of `POST /callback` (the form the backend's page submits), `None` for anything else.
fn read_login_post(stream: &std::net::TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    if parts.next() != Some("POST") || parts.next().map(|p| p.split('?').next() == Some("/callback")) != Some(true) {
        return None;
    }
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).ok()? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().ok()?;
            }
        }
    }
    if len == 0 || len > 4096 {
        return None;
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).ok()?;
    String::from_utf8(body).ok()
}

/// The key from the form, only when its `state` is ours.
fn login_token(form: &str, state: &str) -> Option<String> {
    let field = |name: &str| form.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v));
    // The key and state are [A-Za-z0-9_-], so the form needs no decoding.
    let ok = |v: &str| !v.is_empty() && v.len() <= 128 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let token = field("token").filter(|t| ok(t))?;
    (field("state") == Some(state)).then(|| token.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(category: &str) -> Tag {
        Tag { id: 1, label: "x".into(), category: Some(category.into()), links: Vec::new() }
    }

    #[test]
    fn reads_form_post_from_browser() {
        use std::io::Write;
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t = thread::spawn(move || {
            let mut c = std::net::TcpStream::connect(addr).unwrap();
            let body = "token=abc&state=s3cret";
            write!(c, "POST /callback HTTP/1.1\r\nHost: x\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        });
        let (s, _) = l.accept().unwrap();
        assert_eq!(read_login_post(&s).as_deref(), Some("token=abc&state=s3cret"));
        t.join().unwrap();
    }

    #[test]
    fn login_form_needs_our_state() {
        assert_eq!(login_token("token=abc_DEF-1&state=s3cret", "s3cret").as_deref(), Some("abc_DEF-1"));
        assert_eq!(login_token("state=s3cret&token=abc", "s3cret").as_deref(), Some("abc"));
        assert_eq!(login_token("token=abc&state=other", "s3cret"), None);
        assert_eq!(login_token("token=abc", "s3cret"), None);
        assert_eq!(login_token("token=a%22b&state=s3cret", "s3cret"), None);
    }

    #[test]
    fn only_the_part_goes_and_the_best_part_is_marked_in_it() {
        let mut c = Clip::new("C:\\v\\Clipshare 2026.12.16 - 21.25.34.349.mp4".into());
        c.duration = 60.0;
        c.trim = Some((45.0, 50.0));
        assert_eq!(wanted_range(&c), None, "the best part alone cuts nothing");
        assert_eq!(best_part(&c, uploaded(&c)), (45.0, 50.0));
        c.part = Some((40.0, 60.0));
        assert_eq!(wanted_range(&c), Some((40.0, 60.0)));
        c.encoded_range = Some((40.0, 60.0));
        assert_eq!(uploaded(&c), (20.0, 40.0));
        c.end_unix = 1000.0;
        assert_eq!(sent_end(&c), 1000.0, "cut only at the beginning: it ends when it was saved");
        c.encoded_range = Some((10.0, 45.0));
        assert_eq!(sent_end(&c), 985.0, "the last 15 s were not sent");
        c.clipped_override = Some(500.0);
        assert_eq!(sent_end(&c), 485.0, "also with the time set by hand");
        (c.encoded_range, c.clipped_override) = (None, None);
        assert_eq!(sent_end(&c), 1000.0, "the whole clip");
        c.encoded_range = Some((40.0, 60.0));
        assert_eq!(best_part(&c, uploaded(&c)), (5.0, 10.0), "in the uploaded file it starts 40 s earlier");
        c.trim = Some((10.0, 20.0));
        assert_eq!(best_part(&c, uploaded(&c)), (0.0, 20.0), "outside of what was sent: the whole of it");
        c.part = Some((0.0, 60.0));
        assert_eq!(wanted_range(&c), None, "the whole clip needs no cut");
    }

    /// A clip that started in voice of one party and ended in another one.
    #[test]
    fn the_party_at_the_end_of_the_clip_gets_it() {
        let alone = |i| (i, vec![tag("members")], None);
        let two = |i| (i, vec![tag("members"), tag("members")], None);
        assert_eq!(best(&[], &[], &[]), None);
        assert_eq!(best(&[two(0), alone(1)], &[false, true], &[true, false]), Some(1), "the later one");
        // Nobody or everybody says "at the end" (two parties on one Discord server).
        assert_eq!(best(&[alone(0), two(1)], &[true, true], &[true, false]), Some(1), "with somebody");
        assert_eq!(best(&[two(0), two(1)], &[false, false], &[false, true]), Some(1), "the main one");
        assert_eq!(best(&[two(0), two(1)], &[true, true], &[false, false]), Some(0));
    }

    #[test]
    fn decision_rules() {
        assert_eq!(decide(None, None), Decision::ManualNoContext);
        assert_eq!(decide(Some(&[]), None), Decision::ManualNoVoice);
        // Older backend: guessed from the people tags.
        assert_eq!(decide(Some(&[tag("members")]), None), Decision::ManualAlone);
        assert_eq!(decide(Some(&[tag("members"), tag("games")]), None), Decision::ManualAlone);
        assert_eq!(decide(Some(&[tag("members"), tag("members"), tag("games")]), None), Decision::Upload);
        // With `voice` from the backend.
        let v = |with_others, listening, same_game| Some(Voice { with_others, listening, same_game });
        let me = [tag("members")];
        assert_eq!(decide(Some(&me), v(false, false, false)), Decision::ManualAlone);
        assert_eq!(decide(Some(&me), v(true, true, false)), Decision::Upload, "talking while only the author plays");
        assert_eq!(decide(Some(&me), v(true, false, true)), Decision::Upload, "deafened, but the same game");
        assert_eq!(decide(Some(&[tag("members"), tag("members")]), v(true, false, false)), Decision::ManualAfk, "deafened, friends talk");
    }
}
