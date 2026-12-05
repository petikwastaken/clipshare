//! Work that needs the network, run on a short-lived thread after the game
//! ended: ask the backend for auto-tags, decide per clip, encode, upload.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::api::{Api, ApiError, Edit, Tag};
use crate::config::Config;
use crate::msg::{self, Pair, Worker};
use crate::queue::{Clip, Decision, Queue, State, UploadProgress};
use crate::{transcode, util};

const PART_SIZE: u64 = 8 * 1024 * 1024;
const MAX_ATTEMPTS: u32 = 5;

/// `/api/autotag` caps the range at one hour.
const MAX_AUTOTAG_RANGE: f64 = 3600.0;

/// What to do with one clip, given its auto-tags (client/CLAUDE.md rule 7).
/// The backend always includes the author when they were in voice, so an
/// empty list means "not in voice" (or the bot has no data): no auto-upload.
pub fn decide(tags: Option<&[Tag]>) -> Decision {
    match tags {
        None => Decision::ManualNoContext,
        Some([]) => Decision::ManualNoVoice,
        Some(_) => Decision::Upload,
    }
}

pub fn spawn_uploads(hwnd: usize, queue: Arc<Mutex<Queue>>, cfg: Config, token: String) {
    let _ = thread::Builder::new()
        .name("upload".into())
        .spawn(move || {
            run(hwnd, queue, cfg, token);
            // The game has ended, so the network is free: keep Discord's game list fresh.
            crate::games::refresh_if_old();
        });
}

fn run(hwnd: usize, queue: Arc<Mutex<Queue>>, cfg: Config, token: String) {
    let api = Api::new(&cfg.api_base, Some(token));

    // 1. Auto-tags for clips that have no decision yet.
    let need: Vec<Clip> = {
        let q = queue.lock().unwrap();
        q.clips.iter().filter(|c| c.state == State::Ready && c.decision.is_none()).cloned().collect()
    };
    if !need.is_empty() {
        let uid = match cfg.discord_uid.clone().map(Ok).unwrap_or_else(|| api.me().map(|m| m.discord_uid)) {
            Ok(u) => u,
            Err(ApiError::Unauthorized) => return msg::post(hwnd, msg::WM_WORKER, Worker::Unauthorized),
            Err(e) => {
                util::log(&format!("/api/me failed, retry later: {e}"));
                return msg::post(hwnd, msg::WM_WORKER, Worker::Retry { secs: 60 });
            }
        };
        for c in &need {
            let start = c.end_unix - c.duration.min(MAX_AUTOTAG_RANGE).max(1.0);
            let tags = match api.autotag(&uid, &util::iso(start), &util::iso(c.end_unix)) {
                Ok(t) => Some(t),
                Err(ApiError::Unauthorized) => return msg::post(hwnd, msg::WM_WORKER, Worker::Unauthorized),
                Err(e) if e.is_temporary() => {
                    util::log(&format!("autotag failed, retry later: {e}"));
                    return msg::post(hwnd, msg::WM_WORKER, Worker::Retry { secs: 60 });
                }
                // Older server or bad request: never guess, keep the clip for manual upload.
                Err(e) => {
                    util::log(&format!("autotag failed: {e}"));
                    None
                }
            };
            let decision = decide(tags.as_deref());
            let mut q = queue.lock().unwrap();
            if let Some(clip) = q.get_mut(&c.id) {
                clip.decision = Some(decision);
                if let Some(t) = &tags {
                    clip.tag_ids = t.iter().map(|t| t.id).collect();
                    clip.game_name = t.iter().find(|t| t.category.as_deref() == Some("games")).map(|t| t.label.clone());
                }
                if decision != Decision::Upload {
                    clip.state = State::Manual;
                }
            }
            q.save();
        }
    }

    // 2. Encode and upload, one clip at a time.
    let mut encoders: Option<Vec<String>> = None; // detected once per run, only when needed
    let mut summary: Vec<(String, usize)> = Vec::new();
    loop {
        let next = {
            let mut q = queue.lock().unwrap();
            q.clips
                .iter_mut()
                .find(|c| c.state == State::Ready && c.decision == Some(Decision::Upload))
                .map(|c| {
                    c.state = State::Uploading;
                    c.clone()
                })
        };
        let Some(mut clip) = next else { break };
        msg::post(hwnd, msg::WM_WORKER, Worker::Progress);

        // Encode once; a started upload keeps the file it started with.
        if clip.encoded.is_none() && clip.upload.is_none() {
            let file = if cfg.convert {
                let list = encoders.get_or_insert_with(|| transcode::encoders_for(cfg.encoder.as_deref()));
                match transcode::convert(&clip.path, &clip.id, list) {
                    transcode::Converted::File(f) => f,
                    transcode::Converted::Original => clip.path.clone(),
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
            let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(clip.size);
            let mut q = queue.lock().unwrap();
            if let Some(c) = q.get_mut(&clip.id) {
                c.encoded = Some(file.clone());
                c.size = size;
            }
            q.save();
            clip.encoded = Some(file);
            clip.size = size;
        }

        match upload_one(&api, &queue, &clip, &cfg) {
            Ok(public_id) => {
                let mut q = queue.lock().unwrap();
                if let Some(c) = q.get_mut(&clip.id) {
                    c.state = State::Done;
                    c.public_id = Some(public_id);
                    c.done_unix = util::now_unix();
                    c.upload = None;
                    if let Some(e) = c.encoded.take() {
                        if e != c.path {
                            let _ = std::fs::remove_file(e);
                        }
                    }
                }
                q.save();
                let game = clip.game_name.clone().unwrap_or_else(|| "hry".into());
                match summary.iter_mut().find(|(g, _)| *g == game) {
                    Some(s) => s.1 += 1,
                    None => summary.push((game, 1)),
                }
            }
            Err(e) => {
                let unauthorized = matches!(e, ApiError::Unauthorized);
                let mut q = queue.lock().unwrap();
                if let Some(c) = q.get_mut(&clip.id) {
                    c.attempts += 1;
                    c.state = if c.attempts >= MAX_ATTEMPTS && !unauthorized { State::Failed } else { State::Ready };
                }
                q.save();
                drop(q);
                util::log(&format!("upload failed {}: {e}", clip.path.display()));
                if unauthorized {
                    return msg::post(hwnd, msg::WM_WORKER, Worker::Unauthorized);
                }
                return msg::post(hwnd, msg::WM_WORKER, Worker::Retry { secs: 120 });
            }
        }
    }
    let keep: Vec<PathBuf> = queue.lock().unwrap().clips.iter().filter_map(|c| c.encoded.clone()).collect();
    transcode::cleanup(&keep);
    msg::post(hwnd, msg::WM_WORKER, Worker::Finished { summary });
}

fn upload_one(api: &Api, queue: &Arc<Mutex<Queue>>, clip: &Clip, cfg: &Config) -> Result<String, ApiError> {
    let source = clip.encoded.clone().unwrap_or_else(|| clip.path.clone());
    let filename = clip
        .path
        .file_stem()
        .map(|n| format!("{}.mp4", n.to_string_lossy()))
        .unwrap_or_else(|| "clip.mp4".into());
    let mut progress = match &clip.upload {
        Some(p) => p.clone(),
        None => {
            let s = api.upload_start(&filename, clip.duration)?;
            let p = UploadProgress { upload_id: s.upload_id, key: s.key, etags: Vec::new() };
            save_progress(queue, &clip.id, &p);
            p
        }
    };

    let mut file = File::open(&source).map_err(|e| ApiError::Parse(format!("open clip: {e}")))?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(clip.size);
    let parts = size.div_ceil(PART_SIZE).max(1) as u32;
    let mut buf = Vec::with_capacity(PART_SIZE as usize);
    for part in (progress.etags.len() as u32 + 1)..=parts {
        let offset = (part as u64 - 1) * PART_SIZE;
        let len = PART_SIZE.min(size - offset);
        buf.resize(len as usize, 0);
        file.seek(SeekFrom::Start(offset)).and_then(|_| file.read_exact(&mut buf)).map_err(|e| ApiError::Parse(format!("read clip: {e}")))?;
        let url = api.part_url(&progress.upload_id, &progress.key, part)?;
        let etag = api.put_part(&url, &buf)?;
        progress.etags.push(etag);
        save_progress(queue, &clip.id, &progress);
    }
    drop(buf);

    let public_id = api.complete(&progress.upload_id, &progress.key, &progress.etags)?;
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
    let (start, end) = clip.trim.unwrap_or((0.0, clip.duration));
    api.edit(&Edit {
        public_id: &public_id,
        title: clip.title.as_deref(),
        description: clip.description.as_deref(),
        clipped_at: util::iso(clip.end_unix),
        can_be_public: clip.can_be_public.unwrap_or(cfg.default_public),
        start_time: start,
        end_time: end,
    })?;
    let tags = clip.user_tags.as_ref().unwrap_or(&clip.tag_ids);
    if !tags.is_empty() {
        api.set_tags(&public_id, tags)?;
    }
    // Thumbnail is a nice-to-have: a failure does not fail the upload.
    if let Some((img, ext)) = transcode::thumbnail(&source, clip.duration) {
        match api.thumbnail(&public_id, &img, ext) {
            Err(ApiError::Unauthorized) => return Err(ApiError::Unauthorized),
            Err(e) => util::log(&format!("thumbnail failed {public_id}: {e}")),
            Ok(()) => {}
        }
    }
    Ok(public_id)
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

/// Discord login (client/docs/backend-zmeny.md): open `{api}/login?desktop=<port>`
/// in the browser, wait for the redirect to 127.0.0.1 with a one-time code,
/// trade it for a desktop token.
pub fn spawn_login(hwnd: usize, api_base: String) {
    let _ = thread::Builder::new().name("login".into()).spawn(move || {
        let fail = |reason: &str| msg::post(hwnd, msg::WM_PAIR, Pair::Failed { reason: reason.to_string() });
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(e) => return fail(&format!("Nejde otevřít místní port ({e}).")),
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        // Secret only this client knows: it accepts a key only with it (client/docs/backend-zmeny.md).
        let state = util::random_hex(24);
        msg::post(hwnd, msg::WM_PAIR, Pair::Open { url: format!("{api_base}/login?desktop={port}&state={state}") });

        let _ = listener.set_nonblocking(true);
        let deadline = util::now_unix() + LOGIN_TIMEOUT.as_secs_f64();
        let token = loop {
            if util::now_unix() > deadline {
                return fail("Přihlášení vypršelo. Zkus to znovu.");
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let form = read_login_post(&stream);
                    let token = form.as_ref().and_then(|f| login_token(f, &state));
                    let (status, page) = match (&form, &token) {
                        (_, Some(_)) => ("200 OK", "Přihlášeno. Okno můžeš zavřít."),
                        (Some(_), None) => ("400 Bad Request", "Neplatná odpověď."),
                        (None, _) => ("404 Not Found", ""),
                    };
                    let html = format!("<!doctype html><meta charset=utf-8><title>Clipshare</title><body style=\"font:16px sans-serif;background:#111;color:#eee;display:grid;place-items:center;height:90vh\">{page}");
                    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
                    if let Some(t) = token {
                        break t;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(250)),
                Err(e) => return fail(&format!("Přihlášení selhalo ({e}).")),
            }
        };
        drop(listener);

        let api = Api::new(&api_base, Some(token.clone()));
        match api.me() {
            Ok(me) => msg::post(hwnd, msg::WM_PAIR, Pair::Token { token, discord_uid: Some(me.discord_uid), name: me.name }),
            Err(ApiError::Unauthorized) => fail("Server klíč nepřijal. Zkus se přihlásit znovu."),
            Err(_) => msg::post(hwnd, msg::WM_PAIR, Pair::Token { token, discord_uid: None, name: None }),
        }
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
        Tag { id: 1, label: "x".into(), category: Some(category.into()) }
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
    fn decision_rules() {
        assert_eq!(decide(None), Decision::ManualNoContext);
        assert_eq!(decide(Some(&[])), Decision::ManualNoVoice);
        assert_eq!(decide(Some(&[tag("members")])), Decision::Upload);
        assert_eq!(decide(Some(&[tag("members"), tag("games")])), Decision::Upload);
    }
}
