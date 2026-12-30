//! The Dropbox API for both apps. The app brings the HTTP call ([`Host`]); what
//! to ask, when to ask again and what an answer means is decided here.

use crate::cloud::{Cloud, CloudFile, Uploaded};
use hanstat_sync::dropbox::{APP_KEY, OAUTH_TOKEN_URL, api_arg_header};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const API: &str = "https://api.dropboxapi.com/2/";
const CONTENT: &str = "https://content.dropboxapi.com/2/files/";

/// One POST request.
pub struct Request<'a> {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: &'a [u8],
    /// The longest it may take. With a whole part of a file, that is.
    pub seconds: u64,
    /// The most the answer may have. More is an error.
    pub max: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    /// The header `Retry-After`.
    pub retry_after: Option<u64>,
    /// The header `Date`: the time there.
    pub date: Option<String>,
}

/// The app around the client.
pub trait Host: Send + Sync {
    /// Any answer is fine, also an error of Dropbox. `Err`: there was none.
    fn post(&self, request: &Request) -> Result<Answer, String>;
    /// The user has stopped the sync, or signed out.
    fn cancelled(&self) -> bool {
        false
    }
    fn progress(&self, _sends: bool, _what: &str, _done: u64, _total: u64) {}
    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// Why the whole sync has to stop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum End {
    Cancelled,
    /// The user has to sign in again.
    SignIn,
    Offline,
}

impl End {
    pub fn text(self) -> &'static str {
        match self {
            End::Cancelled => "Sync cancelled.",
            End::SignIn => "The Dropbox sign-in has expired. Connect Dropbox again.",
            End::Offline => "Dropbox can’t be reached. Is this device online?",
        }
    }
}

pub struct Client {
    host: Arc<dyn Host>,
    refresh_token: String,
    access: Mutex<String>,
    end: Mutex<Option<End>>,
    /// Requests without an answer since the last one with.
    lost: AtomicU32,
    /// How far this device's clock is ahead of the one there, in seconds.
    ahead: AtomicI64,
}

fn encode(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        out
    })
}

fn refused(status: u16, body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    let what = v["error_summary"]
        .as_str()
        .unwrap_or("")
        .trim_matches(['/', '.', ' ']);
    if what.contains("insufficient_space") {
        "There is not enough free space in Dropbox.".into()
    } else if what.contains("not_found") {
        "It is no longer in Dropbox.".into()
    } else if what.contains("disallowed_name") || what.contains("malformed_path") {
        "Dropbox doesn’t accept this file name.".into()
    } else if what.starts_with("missing_scope") {
        "This Dropbox sign-in doesn’t allow it. Connect Dropbox again.".into()
    } else {
        format!("Dropbox refused it ({status} {what}).")
    }
}

/// The sign-in is good, but was not given the permission for this request.
fn lacks_permission(a: &Answer) -> bool {
    let v: Value = serde_json::from_slice(&a.body).unwrap_or_default();
    let what = v["error_summary"].as_str().unwrap_or("");
    a.status == 401 && (v["error"][".tag"] == "missing_scope" || what.starts_with("missing_scope"))
}

/// What Dropbox says about an upload session.
fn session_answer(status: u16, body: &[u8]) -> Result<Uploaded, String> {
    fn offset(v: &Value) -> Option<u64> {
        let v = v.as_object()?;
        v.get("correct_offset")
            .and_then(Value::as_u64)
            .or_else(|| v.values().find_map(offset))
    }
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    if let Some(at) = offset(&v["error"]) {
        return Ok(Uploaded::At(at));
    }
    let what = v["error_summary"].as_str().unwrap_or("");
    let session = what.strip_prefix("lookup_failed/").unwrap_or(what);
    if session.starts_with("not_found") || session.starts_with("closed") {
        return Ok(Uploaded::Gone);
    }
    Err(refused(status, body))
}

fn time_ms(v: &Value) -> u64 {
    v.as_str()
        .and_then(|s| s.parse::<jiff::Timestamp>().ok())
        .map_or(0, |t| t.as_millisecond().max(0) as u64)
}

/// How to store an uploaded file.
fn commit(path: &str, modified_at: u64) -> Value {
    let mut v = json!({"path": path, "mode": "overwrite", "autorename": false, "mute": true});
    // Dropbox takes whole seconds only.
    let at = jiff::Timestamp::from_second((modified_at / 1000) as i64);
    if let Some(at) = at.ok().filter(|_| modified_at >= 1000) {
        v["client_modified"] = at.to_string().into();
    }
    v
}

impl Client {
    pub fn new(host: Arc<dyn Host>, refresh_token: &str) -> Self {
        Self {
            host,
            refresh_token: refresh_token.trim().to_owned(),
            access: Mutex::default(),
            end: Mutex::default(),
            lost: AtomicU32::new(0),
            ahead: AtomicI64::new(0),
        }
    }

    /// The newest change wins, so a wrong clock is worth a word.
    pub fn clock_warning(&self) -> Option<String> {
        let ahead = self.ahead.load(Ordering::Relaxed);
        let minutes = ahead.unsigned_abs() / 60;
        let way = if ahead > 0 { "ahead" } else { "behind" };
        (minutes >= 5).then(|| {
            let by = match minutes {
                0..120 => format!("{minutes} minutes"),
                120..2880 => format!("{} hours", minutes / 60),
                _ => format!("{} days", minutes / 1440),
            };
            format!(
                "The clock of this device is {by} {way}, so older changes may win over newer ones. Set the time automatically."
            )
        })
    }

    fn note_time(&self, a: &Answer) {
        let there = a.date.as_deref().and_then(|d| {
            let time = jiff::fmt::rfc2822::DateTimeParser::new().parse_timestamp(d.trim());
            time.ok()
        });
        if let Some(there) = there {
            let ahead = jiff::Timestamp::now().as_second() - there.as_second();
            self.ahead.store(ahead, Ordering::Relaxed);
        }
    }

    /// Why everything from here on fails. `None`: only single files do.
    pub fn ended(&self) -> Option<End> {
        if self.host.cancelled() {
            self.end.lock().unwrap().get_or_insert(End::Cancelled);
        }
        *self.end.lock().unwrap()
    }

    /// To be asked between steps whose errors are only noted.
    pub fn check(&self) -> Result<(), String> {
        self.ended().map_or(Ok(()), |e| Err(e.text().into()))
    }

    fn stop(&self, why: End) -> String {
        let why = *self.end.lock().unwrap().get_or_insert(why);
        why.text().into()
    }

    fn pause(&self, seconds: u64) -> Result<(), String> {
        for _ in 0..seconds * 5 {
            self.check()?;
            self.host.sleep(Duration::from_millis(200));
        }
        self.check()
    }

    /// Ask, and ask again while Dropbox is busy or the connection breaks.
    fn send(&self, request: &Request) -> Result<Answer, String> {
        let mut tries = 0;
        loop {
            self.check()?;
            tries += 1;
            match self.host.post(request) {
                Ok(a) => {
                    self.lost.store(0, Ordering::Relaxed);
                    self.note_time(&a);
                    let busy = matches!(a.status, 429 | 500..=599)
                        || a.status == 409
                            && String::from_utf8_lossy(&a.body)
                                .contains("too_many_write_operations");
                    if !busy || tries >= 5 {
                        return Ok(a);
                    }
                    self.pause(a.retry_after.unwrap_or(1 << tries).clamp(1, 60))?;
                }
                Err(e) if tries >= 3 => {
                    self.check()?;
                    // One request may be at fault, two in a row are not.
                    if self.lost.fetch_add(1, Ordering::Relaxed) > 0 {
                        return Err(self.stop(End::Offline));
                    }
                    return Err(format!("The connection to Dropbox broke off ({e})."));
                }
                Err(_) => self.pause(2 * tries)?,
            }
        }
    }

    /// Get an access token, which lasts for some hours.
    pub fn sign_in(&self) -> Result<(), String> {
        if self.refresh_token.is_empty() {
            return Err(self.stop(End::SignIn));
        }
        let form = format!(
            "grant_type=refresh_token&refresh_token={}&client_id={APP_KEY}",
            encode(&self.refresh_token)
        );
        let kind = "application/x-www-form-urlencoded".to_owned();
        let answer = self.send(&Request {
            url: OAUTH_TOKEN_URL.into(),
            headers: vec![("Content-Type", kind)],
            body: form.as_bytes(),
            seconds: 30,
            max: 1 << 20,
        });
        let answer = answer.map_err(|e| match self.ended() {
            Some(_) => e,
            None => self.stop(End::Offline),
        })?;
        if matches!(answer.status, 400 | 401) {
            return Err(self.stop(End::SignIn));
        }
        let v: Value = serde_json::from_slice(&answer.body).unwrap_or_default();
        let token = v["access_token"].as_str().filter(|t| !t.is_empty());
        let token = token.ok_or_else(|| refused(answer.status, &answer.body))?;
        *self.access.lock().unwrap() = format!("Bearer {token}");
        Ok(())
    }

    fn signed(
        &self,
        url: String,
        headers: &[(&'static str, String)],
        body: &[u8],
        seconds: u64,
        max: u64,
    ) -> Result<Answer, String> {
        for again in [false, true] {
            if again || self.access.lock().unwrap().is_empty() {
                self.sign_in()?;
            }
            let mut headers = headers.to_vec();
            headers.push(("Authorization", self.access.lock().unwrap().clone()));
            let answer = self.send(&Request {
                url: url.clone(),
                headers,
                body,
                seconds,
                max,
            })?;
            // A new access token has the same permissions as the old one.
            if answer.status != 401 || lacks_permission(&answer) {
                return Ok(answer);
            }
        }
        Err(self.stop(End::SignIn))
    }

    fn rpc(&self, what: &str, body: Option<Value>) -> Result<Answer, String> {
        let headers = body
            .is_some()
            .then(|| ("Content-Type", "application/json".to_owned()));
        let body = body.map_or_else(String::new, |b| b.to_string());
        let headers: Vec<_> = headers.into_iter().collect();
        self.signed(
            format!("{API}{what}"),
            &headers,
            body.as_bytes(),
            60,
            32 << 20,
        )
    }

    fn content(&self, what: &str, arg: &Value, data: &[u8]) -> Result<Answer, String> {
        let headers = [
            ("Dropbox-API-Arg", api_arg_header(&arg.to_string())),
            ("Content-Type", "application/octet-stream".to_owned()),
        ];
        self.signed(format!("{CONTENT}{what}"), &headers, data, 300, 1 << 20)
    }

    /// The files of a folder. Only one that isn't there is empty.
    pub fn list_all(&self, folder: &str, recursive: bool) -> Result<Vec<CloudFile>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        let mut relisted = false;
        loop {
            let a = match &cursor {
                None => self.rpc(
                    "files/list_folder",
                    Some(json!({"path": folder, "recursive": recursive})),
                )?,
                Some(c) => self.rpc("files/list_folder/continue", Some(json!({"cursor": c})))?,
            };
            let text = String::from_utf8_lossy(&a.body);
            if a.status == 409 && cursor.is_some() && !relisted && text.contains("reset") {
                relisted = true;
                out.clear();
                cursor = None;
                continue;
            }
            if a.status == 409 && cursor.is_none() && text.contains("not_found") {
                return Ok(Vec::new());
            }
            if a.status != 200 {
                return Err(refused(a.status, &a.body));
            }
            let v: Value = serde_json::from_slice(&a.body).map_err(|e| e.to_string())?;
            let entries = v["entries"].as_array().ok_or("Dropbox sent no list.")?;
            for e in entries.iter().filter(|e| e[".tag"] == "file") {
                let path = e["path_display"].as_str().or(e["path_lower"].as_str());
                if let Some(path) = path.filter(|p| !p.is_empty()) {
                    out.push(CloudFile {
                        path: path.to_owned(),
                        bytes: e["size"].as_u64().unwrap_or(0),
                        hash: e["content_hash"].as_str().unwrap_or("").to_owned(),
                        server_ms: time_ms(&e["server_modified"]),
                        client_ms: time_ms(&e["client_modified"]),
                    });
                }
            }
            if !v["has_more"].as_bool().ok_or("Dropbox sent half a list.")? {
                return Ok(out);
            }
            let next = v["cursor"].as_str().filter(|c| !c.is_empty());
            let next = next.filter(|c| Some(*c) != cursor.as_deref());
            cursor = Some(next.ok_or("Dropbox sent half a list.")?.to_owned());
        }
    }

    /// A small file, whole.
    pub fn get(&self, path: &str, max: u64) -> Result<Vec<u8>, String> {
        let arg = [(
            "Dropbox-API-Arg",
            api_arg_header(&json!({"path": path}).to_string()),
        )];
        let a = self.signed(format!("{CONTENT}download"), &arg, &[], 300, max)?;
        if a.status == 200 {
            Ok(a.body)
        } else {
            Err(refused(a.status, &a.body))
        }
    }

    pub fn put(&self, path: &str, data: &[u8]) -> Result<(), String> {
        self.write(path, data, 0)
    }

    /// False if there is nothing to move, or something at the new place.
    pub fn rename(&self, from: &str, to: &str) -> Result<bool, String> {
        let arg = json!({"from_path": from, "to_path": to, "autorename": false});
        let a = self.rpc("files/move_v2", Some(arg))?;
        let text = String::from_utf8_lossy(&a.body);
        match a.status {
            200 => Ok(true),
            409 if text.contains("not_found") || text.contains("conflict") => Ok(false),
            _ => Err(refused(a.status, &a.body)),
        }
    }

    /// Whose Dropbox it is: `Name (address)`. `None` also for a sign-in that
    /// may not know.
    pub fn account(&self) -> Option<String> {
        let a = self.rpc("users/get_current_account", None).ok()?;
        let v: Value = serde_json::from_slice(&a.body).ok()?;
        let name = v["name"]["display_name"].as_str().unwrap_or("").trim();
        let mail = v["email"].as_str().unwrap_or("").trim();
        match (name, mail) {
            ("", "") => None,
            ("", one) | (one, "") => Some(one.to_owned()),
            _ => Some(format!("{name} ({mail})")),
        }
    }
}

impl Cloud for Client {
    fn list(&self, folder: &str) -> Result<Vec<CloudFile>, String> {
        self.list_all(folder, false)
    }

    fn delete(&self, path: &str) -> Result<(), String> {
        let a = self.rpc("files/delete_v2", Some(json!({"path": path})))?;
        let gone = a.status == 409 && String::from_utf8_lossy(&a.body).contains("not_found");
        if a.status == 200 || gone {
            Ok(())
        } else {
            Err(refused(a.status, &a.body))
        }
    }

    fn read(&self, path: &str, start: u64, len: u64) -> Result<Vec<u8>, String> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let headers = [
            (
                "Dropbox-API-Arg",
                api_arg_header(&json!({"path": path}).to_string()),
            ),
            ("Range", format!("bytes={start}-{}", start + len - 1)),
        ];
        let a = self.signed(format!("{CONTENT}download"), &headers, &[], 300, len)?;
        if a.status == 206 || a.status == 200 && start == 0 {
            Ok(a.body)
        } else {
            Err(refused(a.status, &a.body))
        }
    }

    fn write(&self, path: &str, data: &[u8], modified_at: u64) -> Result<(), String> {
        let a = self.content("upload", &commit(path, modified_at), data)?;
        if a.status == 200 {
            Ok(())
        } else {
            Err(refused(a.status, &a.body))
        }
    }

    fn append(&self, session: Option<&str>, offset: u64, data: &[u8]) -> Result<Uploaded, String> {
        let Some(id) = session else {
            let a = self.content("upload_session/start", &json!({"close": false}), data)?;
            let v: Value = serde_json::from_slice(&a.body).unwrap_or_default();
            return match v["session_id"].as_str().filter(|_| a.status == 200) {
                Some(id) => Ok(Uploaded::Session(id.to_owned())),
                None => Err(refused(a.status, &a.body)),
            };
        };
        let arg = json!({"cursor": {"session_id": id, "offset": offset}, "close": false});
        let a = self.content("upload_session/append_v2", &arg, data)?;
        if a.status == 200 {
            Ok(Uploaded::Session(id.to_owned()))
        } else {
            session_answer(a.status, &a.body)
        }
    }

    fn finish(
        &self,
        session: &str,
        offset: u64,
        path: &str,
        modified_at: u64,
    ) -> Result<Uploaded, String> {
        let arg = json!({
            "cursor": {"session_id": session, "offset": offset},
            "commit": commit(path, modified_at),
        });
        let a = self.content("upload_session/finish", &arg, &[])?;
        if a.status == 200 {
            Ok(Uploaded::Done)
        } else {
            session_answer(a.status, &a.body)
        }
    }

    fn free(&self) -> Option<u64> {
        let a = self.rpc("users/get_space_usage", None).ok()?;
        let v: Value = serde_json::from_slice(&a.body).ok()?;
        let of = &v["allocation"];
        let n = |k: &str| of[k].as_u64();
        let shared = n("allocated")?.saturating_sub(n("used").or(v["used"].as_u64())?);
        // A member of a team can have a limit of their own.
        let own = n("user_within_team_space_allocated")
            .filter(|n| *n > 0)
            .map(|all| all.saturating_sub(n("user_within_team_space_used_cached").unwrap_or(0)));
        Some(own.map_or(shared, |own| own.min(shared)))
    }

    fn progress(&self, sends: bool, what: &str, done: u64, total: u64) {
        self.host.progress(sends, what, done, total);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::{self, PART, Span};
    use crate::testing::FakeDropbox;

    fn client(fake: &Arc<FakeDropbox>) -> Client {
        Client::new(Arc::clone(fake) as Arc<dyn Host>, "refresh")
    }

    #[test]
    fn a_wrong_clock_is_reported() {
        let c = client(&Arc::default());
        let there = |seconds: i64| {
            let time = jiff::Timestamp::now() - jiff::SignedDuration::from_secs(seconds);
            c.note_time(&Answer {
                date: jiff::fmt::rfc2822::DateTimePrinter::new()
                    .timestamp_to_rfc9110_string(&time)
                    .ok(),
                ..Answer::default()
            });
            c.clock_warning().unwrap_or_default()
        };
        assert_eq!(there(200), "");
        assert!(there(20 * 60 + 5).contains("is 20 minutes ahead"));
        assert!(there(-3 * 3600 - 5).contains("is 3 hours behind"));
        c.note_time(&Answer {
            date: Some("Mon, 30 Nov 2026 12:05:00 GMT".into()),
            ..Answer::default()
        });
        assert!(c.clock_warning().is_some());
    }

    #[test]
    fn lists_reads_and_writes() {
        let fake = Arc::new(FakeDropbox::default());
        let c = client(&fake);
        assert!(c.list_all("/books", false).unwrap().is_empty());
        for n in 0..5 {
            c.write(&format!("/books/书{n}"), &[n; 10], 1_500_000_000_999)
                .unwrap();
        }
        c.put("/books/in/deep", b"x").unwrap();
        // Two pages of two, then the list starts over.
        fake.set(|f| f.reset_list = 1);
        let all = c.list_all("/books", false).unwrap();
        assert_eq!(all.len(), 5);
        assert_eq!((all[1].bytes, all[1].client_ms), (10, 1_500_000_000_000));
        assert_eq!(c.list_all("/books", true).unwrap().len(), 6);
        fake.set(|f| f.reset_list = 2);
        assert!(c.list_all("/books", false).is_err(), "not for ever");
        assert_eq!(c.get("/books/书3", 100).unwrap(), [3; 10]);
        assert_eq!(c.read("/books/书3", 4, 3).unwrap(), [3; 3]);
        assert!(c.get("/books/none", 100).is_err());
        c.delete("/books/书3").unwrap();
        c.delete("/books/书3").unwrap();
        assert!(c.rename("/books/书1", "/books/new").unwrap());
        assert!(!c.rename("/books/书1", "/books/new").unwrap());
        assert_eq!(c.account().unwrap(), "Test (test@example.com)");
        assert_eq!(c.free(), Some(1 << 40));
        assert!(c.ended().is_none());
    }

    #[test]
    fn a_missing_permission_is_not_the_end() {
        let fake = Arc::new(FakeDropbox::default());
        fake.set(|f| f.no_account_info = true);
        let c = client(&fake);
        assert_eq!((c.account(), c.free()), (None, None));
        assert!(c.ended().is_none());
        let log = fake.set(|f| std::mem::take(&mut f.log));
        assert_eq!(
            log,
            [
                "oauth2/token",
                "users/get_current_account",
                "users/get_space_usage"
            ],
            "asking again doesn't help"
        );
        c.put("/a", b"1").unwrap();
        assert_eq!(c.list("").unwrap().len(), 1);

        // Access was removed in the middle.
        fake.set(|f| (f.token, f.signed_out) = (f.token + 1, true));
        assert_eq!(c.account(), None);
        assert_eq!(c.ended(), Some(End::SignIn));
        assert_eq!(c.put("/b", b"1").unwrap_err(), End::SignIn.text());
    }

    #[test]
    fn asks_again_and_knows_when_to_stop() {
        let fake = Arc::new(FakeDropbox::default());
        let c = client(&fake);
        fake.set(|f| f.busy = 3);
        c.put("/a", b"1").unwrap();
        // The access token runs out in the middle.
        fake.set(|f| f.token += 1);
        c.put("/b", b"1").unwrap();
        // A folder that can't be listed is not an empty one.
        fake.set(|f| f.refuse = Some("/a".into()));
        assert!(c.list("/a").is_err());
        fake.set(|f| f.refuse = None);
        assert!(c.ended().is_none());

        fake.set(|f| f.offline = true);
        assert!(c.put("/c", b"1").is_err());
        assert!(c.ended().is_none(), "one file can be at fault");
        assert!(c.put("/c", b"1").is_err());
        assert_eq!(c.ended(), Some(End::Offline));
        fake.set(|f| f.offline = false);
        assert!(c.put("/c", b"1").is_err(), "this sync is over");

        let c = client(&fake);
        fake.set(|f| f.signed_out = true);
        assert_eq!(c.put("/c", b"1").unwrap_err(), End::SignIn.text());
        let c = client(&fake);
        fake.set(|f| (f.signed_out, f.cancelled) = (false, true));
        assert_eq!(c.put("/c", b"1").unwrap_err(), End::Cancelled.text());
    }

    #[test]
    fn large_files_go_in_parts() {
        let t = tempfile::tempdir().unwrap();
        let fake = Arc::new(FakeDropbox::default());
        let data: Vec<u8> = (0..PART * 2 + 99).map(|n| (n % 251) as u8).collect();
        let from = t.path().join("from");
        std::fs::write(&from, &data).unwrap();
        let up =
            |c: &Client| cloud::upload(c, t.path(), "/x/大", &from, 5_000_000, Span::default());
        // The answer to the second part is lost, then the connection.
        fake.set(|f| (f.lose_answer, f.offline_after) = (3, Some(4)));
        assert!(up(&client(&fake)).is_err());
        fake.set(|f| (f.offline, f.offline_after) = (false, None));
        // The answer to the end is lost: it must not start over.
        fake.set(|f| f.lose_answer = 3);
        let c = client(&fake);
        up(&c).unwrap();
        assert!(fake.file("/x/大").unwrap() == data);
        assert!(fake.set(|f| f.received) < PART * 4);

        let f = c.list("/x").unwrap().remove(0);
        assert_eq!(f.client_ms, 5_000_000);
        let to = t.path().join("to");
        cloud::download(&c, t.path(), &f, &to, Span::default()).unwrap();
        assert!(std::fs::read(&to).unwrap() == data);
        fake.set(|f| f.full = true);
        assert!(c.put("/x/b", b"1").unwrap_err().contains("free space"));
    }
}
