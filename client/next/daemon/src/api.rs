//! HTTP client for the Clipshare backend (API.md in the repo root).
//! Created only while there is work to do and dropped afterwards.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug)]
pub enum ApiError {
    /// Token missing, revoked or expired. The client becomes unpaired.
    Unauthorized,
    /// Endpoint does not exist on this server (older backend).
    NotFound,
    Http(u16, String),
    /// No connection, timeout, DNS, TLS. Retry later.
    Network(String),
    Parse(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Unauthorized => write!(f, "unauthorized"),
            ApiError::NotFound => write!(f, "not found"),
            ApiError::Http(c, b) => write!(f, "HTTP {c}: {}", b.chars().take(200).collect::<String>()),
            ApiError::Network(e) => write!(f, "network: {e}"),
            ApiError::Parse(e) => write!(f, "parse: {e}"),
        }
    }
}

impl ApiError {
    /// Errors worth retrying later (network, server 5xx, Cloudflare HTML).
    pub fn is_temporary(&self) -> bool {
        match self {
            ApiError::Network(_) | ApiError::Parse(_) => true,
            ApiError::Http(c, _) => *c >= 500 || *c == 429,
            _ => false,
        }
    }
}

fn map_err(e: ureq::Error) -> ApiError {
    match e {
        ureq::Error::Status(401, _) => ApiError::Unauthorized,
        ureq::Error::Status(404, _) => ApiError::NotFound,
        ureq::Error::Status(code, resp) => ApiError::Http(code, resp.into_string().unwrap_or_default()),
        ureq::Error::Transport(t) => ApiError::Network(t.to_string()),
    }
}

pub struct Api {
    base: String,
    token: Option<String>,
    agent: ureq::Agent,
}

// ---------- payloads ----------

#[derive(Deserialize, Debug)]
pub struct Me {
    pub discord_uid: String,
    /// Display name (global name, else username), shown in the window.
    pub name: Option<String>,
}

/// Tag from `/api/autotag` (API.md 20.3). Only what the client needs.
#[derive(Deserialize, Debug, Clone)]
pub struct Tag {
    pub id: i64,
    pub label: String,
    #[serde(default)]
    pub category: Option<String>,
    /// Only `/api/tags` sends them (API.md 10.7).
    #[serde(default)]
    pub links: Vec<crate::config::TagLink>,
}

impl Tag {
    /// The same thing as an own tag: the same name, or linked with the same game.
    pub fn is(&self, own: &crate::config::LocalTag) -> bool {
        self.label.trim().to_lowercase() == own.label.trim().to_lowercase() || self.links.iter().any(|l| own.links.contains(l))
    }
}

#[derive(Deserialize)]
struct Tags {
    tags: Vec<Tag>,
    #[serde(default)]
    voice: Option<Voice>,
}

/// Who the author was with in voice during the clip (`/api/autotag`, the backend change in docs/recorder.md part 15).
/// An older backend leaves it out; then the client guesses from the people tags.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Default)]
pub struct Voice {
    /// Somebody else was in the same voice channel.
    #[serde(default)]
    pub with_others: bool,
    /// With somebody else and not deafened, at least for a moment.
    #[serde(default)]
    pub listening: bool,
    /// Somebody else in the channel played the same game.
    #[serde(default)]
    pub same_game: bool,
}

#[derive(Deserialize)]
pub struct UploadStart {
    #[serde(rename = "uploadId")]
    pub upload_id: String,
    pub key: String,
}

#[derive(Deserialize)]
struct PartUrl {
    url: String,
}

#[derive(Serialize)]
struct Part<'a> {
    #[serde(rename = "PartNumber")]
    part_number: u32,
    #[serde(rename = "ETag")]
    etag: &'a str,
}

#[derive(Deserialize)]
struct Complete {
    clip_id: String,
}

#[derive(Serialize)]
pub struct Edit<'a> {
    pub public_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<&'a str>,
    pub clipped_at: String,
    pub can_be_public: bool,
    pub start_time: f64,
    pub end_time: f64,
}

impl Api {
    pub fn new(base: &str, token: Option<String>) -> Api {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(120))
            .timeout_write(Duration::from_secs(120))
            .user_agent(concat!("clipshare-client/", env!("CARGO_PKG_VERSION")))
            .build();
        Api { base: base.trim_end_matches('/').to_string(), token, agent }
    }

    fn req(&self, method: &str, path: &str) -> ureq::Request {
        let r = self.agent.request(method, &format!("{}{}", self.base, path));
        match &self.token {
            // The session key travels like the web's cookie (client/docs/backend-zmeny.md).
            Some(t) => r.set("Cookie", &format!("relace={t}")),
            None => r,
        }
    }

    fn post<B: Serialize, R: DeserializeOwned>(&self, path: &str, body: &B) -> Result<R, ApiError> {
        let resp = self.req("POST", path).send_json(body).map_err(map_err)?;
        resp.into_json::<R>().map_err(|e| ApiError::Parse(e.to_string()))
    }

    pub fn me(&self) -> Result<Me, ApiError> {
        let resp = self.req("GET", "/api/me").call().map_err(map_err)?;
        let v: serde_json::Value = resp.into_json().map_err(|e| ApiError::Parse(e.to_string()))?;
        // `/api/me` nests the user; accept both shapes.
        let user = if v["user"].is_object() { &v["user"] } else { &v };
        let uid = user["discord_uid"].as_str().or_else(|| user["id"].as_str());
        let name = user["global_name"].as_str().or_else(|| user["username"].as_str()).map(String::from);
        uid.map(|u| Me { discord_uid: u.to_string(), name }).ok_or_else(|| ApiError::Parse("no discord_uid in /api/me".into()))
    }

    /// Name of the party from `/health` (docs/backend-zmeny.md part 4). An older server does not send it, then `None`.
    pub fn party_name(&self) -> Option<String> {
        let v: serde_json::Value = self.req("GET", "/health").call().ok()?.into_json().ok()?;
        v["name"].as_str().map(|n| n.trim().chars().take(40).collect::<String>()).filter(|n| !n.is_empty())
    }

    /// All tags of the party.
    pub fn tags(&self) -> Result<Vec<Tag>, ApiError> {
        self.req("GET", "/api/tags").call().map_err(map_err)?.into_json().map_err(|e| ApiError::Parse(e.to_string()))
    }

    // ---------- auto-tagging (API.md 20.3) ----------

    /// Tags for a clip from the bot's voice reports. Empty = the author was not
    /// in voice (or the bot has no data), which means: no auto-upload.
    pub fn autotag(&self, discord_uid: &str, start: &str, end: &str) -> Result<(Vec<Tag>, Option<Voice>), ApiError> {
        let r: Tags = self.post("/api/autotag", &serde_json::json!({ "discord_uid": discord_uid, "start": start, "end": end }))?;
        Ok((r.tags, r.voice))
    }

    // ---------- upload (existing backend, API.md section 8) ----------

    pub fn upload_start(&self, filename: &str, duration: f64) -> Result<UploadStart, ApiError> {
        self.post("/api/upload/start", &serde_json::json!({ "filename": filename, "duration": duration }))
    }

    pub fn part_url(&self, upload_id: &str, key: &str, part: u32) -> Result<String, ApiError> {
        let r: PartUrl = self.post(
            "/api/upload/part-url",
            &serde_json::json!({ "uploadId": upload_id, "key": key, "partNumber": part }),
        )?;
        Ok(r.url)
    }

    /// PUT one part straight to R2 (no auth header). Returns the ETag.
    /// `sent` is called with the bytes of this part sent so far.
    pub fn put_part(&self, url: &str, data: &[u8], sent: &mut dyn FnMut(u64)) -> Result<String, ApiError> {
        let body = Counting { data, pos: 0, sent };
        let resp = self
            .agent
            .put(url)
            .set("Content-Type", "video/mp4")
            .set("Content-Length", &data.len().to_string())
            .send(body)
            .map_err(map_err)?;
        resp.header("ETag")
            .map(|s| s.to_string())
            .ok_or_else(|| ApiError::Parse("R2 did not return ETag".into()))
    }

    /// `public`: who may see the clip from its first moment (docs/backend-zmeny.md part 7). An older server ignores it, there
    /// the edit right after this decides.
    pub fn complete(&self, upload_id: &str, key: &str, etags: &[String], public: bool) -> Result<String, ApiError> {
        let parts: Vec<Part> = etags
            .iter()
            .enumerate()
            .map(|(i, e)| Part { part_number: i as u32 + 1, etag: e })
            .collect();
        let r: Complete = self.post(
            "/api/upload/complete",
            &serde_json::json!({ "uploadId": upload_id, "key": key, "parts": parts, "can_be_public": public }),
        )?;
        Ok(r.clip_id)
    }

    pub fn edit(&self, e: &Edit) -> Result<(), ApiError> {
        let _: serde_json::Value = self.post("/api/clip/edit", e)?;
        Ok(())
    }

    pub fn set_tags(&self, public_id: &str, tag_ids: &[i64]) -> Result<(), ApiError> {
        let _: serde_json::Value =
            self.post("/api/clip/tags", &serde_json::json!({ "public_id": public_id, "tag_ids": tag_ids }))?;
        Ok(())
    }

    // ---------- thumbnail (API.md 12) ----------

    pub fn thumbnail(&self, public_id: &str, img: &[u8], ext: &str) -> Result<(), ApiError> {
        // One request: the backend checks the picture, stores it and gives it a name.
        let boundary = format!("----clipshare{}", crate::util::new_id());
        let mut body = Vec::with_capacity(img.len() + 512);
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"public_id\"\r\n\r\n{public_id}\r\n").as_bytes());
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"thumb.{ext}\"\r\nContent-Type: image/{}\r\n\r\n", match ext { "jpg" | "jpeg" => "jpeg", e => e }).as_bytes(),
        );
        body.extend_from_slice(img);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        self.req("POST", "/api/clip/thumbnail")
            .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
            .send_bytes(&body)
            .map_err(map_err)?;
        Ok(())
    }
}

/// Request body that reports how much of it was read (= sent).
struct Counting<'a> {
    data: &'a [u8],
    pos: usize,
    sent: &'a mut dyn FnMut(u64),
}

impl std::io::Read for Counting<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // Paused: end this part now (it is sent again on resume). Not `Interrupted`:
        // readers retry on that kind forever (the upload spun at 100 % CPU).
        if crate::util::stopping() {
            return Err(std::io::Error::other("paused"));
        }
        // Small pieces, so the progress moves smoothly even on a slow line.
        let n = buf.len().min(self.data.len() - self.pos).min(64 * 1024);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        (self.sent)(self.pos as u64);
        Ok(n)
    }
}
