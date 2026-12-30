//! A Dropbox for tests, in memory: the requests of [`crate::dropbox_client`],
//! called directly or over HTTP ([`FakeDropbox::serve`]).

use crate::dropbox_client::{Answer, Host, Request};
use hanstat_sync::sync_assets::content_hash;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
struct Stored {
    path: String,
    data: Vec<u8>,
    server_ms: u64,
    client_ms: u64,
}

#[derive(Default)]
pub struct State {
    files: BTreeMap<String, Stored>,
    sessions: BTreeMap<String, Vec<u8>>,
    /// What was asked: the end of the address, then the path if there is one.
    pub log: Vec<String>,
    /// Bytes of files that arrived.
    pub received: u64,
    /// The access token that counts.
    pub token: u32,
    pub signed_out: bool,
    /// The sign-in has no permission `account_info.read`.
    pub no_account_info: bool,
    pub offline: bool,
    /// Go offline after so many more requests.
    pub offline_after: Option<u32>,
    pub cancelled: bool,
    /// Answer "too many requests" so many times.
    pub busy: u32,
    /// Lose the answer to the n-th request from now.
    pub lose_answer: u32,
    /// So many times, the next list breaks off in the middle.
    pub reset_list: u32,
    /// Requests about this path fail.
    pub refuse: Option<String>,
    pub full: bool,
    pub free: Option<u64>,
}

#[derive(Default)]
pub struct FakeDropbox(Mutex<State>);

fn failed(what: &str) -> Answer {
    let tag = what.split('/').next();
    let body = json!({"error_summary": format!("{what}/.."), "error": {".tag": tag}});
    answer(409, &body)
}

fn answer(status: u16, body: &Value) -> Answer {
    Answer {
        status,
        body: body.to_string().into_bytes(),
        ..Answer::default()
    }
}

fn now_ms() -> u64 {
    jiff::Timestamp::now().as_millisecond() as u64
}

fn time(ms: u64) -> String {
    jiff::Timestamp::from_second((ms / 1000) as i64)
        .unwrap()
        .to_string()
}

impl State {
    fn entry(f: &Stored) -> Value {
        json!({
            ".tag": "file", "path_lower": f.path.to_lowercase(), "path_display": f.path,
            "size": f.data.len(), "content_hash": content_hash(f.data.as_slice()).unwrap(),
            "server_modified": time(f.server_ms), "client_modified": time(f.client_ms),
        })
    }

    fn list(&mut self, folder: &str, recursive: bool, from: usize) -> Answer {
        let folder = format!("{}/", folder.to_lowercase());
        let all: Vec<Value> = self
            .files
            .iter()
            .filter(|(p, _)| {
                p.strip_prefix(&folder)
                    .is_some_and(|rest| recursive || !rest.contains('/'))
            })
            .map(|(_, f)| Self::entry(f))
            .collect();
        if all.is_empty() {
            return failed("path/not_found");
        }
        if from > 0 && self.reset_list > 0 {
            self.reset_list -= 1;
            return failed("reset");
        }
        let to = (from + 2).min(all.len());
        answer(
            200,
            &json!({
                "entries": &all[from.min(to)..to], "has_more": to < all.len(),
                "cursor": json!([folder.trim_end_matches('/'), recursive, to]).to_string(),
            }),
        )
    }

    fn store(&mut self, commit: &Value, data: Vec<u8>) -> Answer {
        if self.full {
            return failed("path/insufficient_space");
        }
        let path = commit["path"].as_str().unwrap().to_owned();
        assert!(path.starts_with('/') && commit["mode"] == "overwrite");
        let server_ms = now_ms();
        let client = commit["client_modified"].as_str();
        let client = client.map(|t| t.parse::<jiff::Timestamp>().unwrap());
        let file = Stored {
            data,
            server_ms,
            client_ms: client.map_or(server_ms, |t| t.as_millisecond() as u64),
            path,
        };
        let entry = Self::entry(&file);
        self.files.insert(file.path.to_lowercase(), file);
        answer(200, &entry)
    }

    fn respond(&mut self, r: &Request) -> Answer {
        let header = |name: &str| {
            let mut all = r.headers.iter();
            all.find(|h| h.0.eq_ignore_ascii_case(name))
                .map(|h| h.1.clone())
        };
        let what = r.url.split_once(".com/").map_or("", |u| u.1);
        let what = what.trim_start_matches("2/");
        if what == "oauth2/token" {
            self.log.push(what.to_owned());
            if self.signed_out {
                return answer(400, &json!({"error": "invalid_grant"}));
            }
            assert!(String::from_utf8_lossy(r.body).contains("refresh_token=refresh"));
            return answer(200, &json!({"access_token": format!("t{}", self.token)}));
        }
        let arg = header("Dropbox-API-Arg");
        let arg = arg.map_or_else(|| r.body.to_vec(), String::into_bytes);
        let arg: Value = serde_json::from_slice(&arg).unwrap_or_default();
        let path = arg["path"].as_str().or(arg["commit"]["path"].as_str());
        let path = path.unwrap_or("").to_owned();
        let at = arg["cursor"]["offset"]
            .as_u64()
            .map_or(String::new(), |n| format!("@{n}"));
        self.log
            .push(format!("{what}{at} {path}").trim_end().to_owned());
        if header("Authorization") != Some(format!("Bearer t{}", self.token)) {
            return answer(401, &json!({"error_summary": "expired_access_token/"}));
        }
        if self.no_account_info && what.starts_with("users/") {
            let scope = json!({".tag": "missing_scope", "required_scope": "account_info.read"});
            let body = json!({"error_summary": "missing_scope/..", "error": scope});
            return answer(401, &body);
        }
        if self.busy > 0 {
            self.busy -= 1;
            return answer(429, &Value::Null);
        }
        if self.refuse.as_deref() == Some(path.as_str()) {
            return failed("other");
        }
        let key = path.to_lowercase();
        self.received += r.body.len() as u64;
        match what {
            "files/list_folder" => self.list(&path, arg["recursive"] == true, 0),
            "files/list_folder/continue" => {
                let at: Value = serde_json::from_str(arg["cursor"].as_str().unwrap()).unwrap();
                let from = at[2].as_u64().unwrap() as usize;
                self.list(at[0].as_str().unwrap(), at[1] == true, from)
            }
            "files/delete_v2" => {
                let inside = format!("{key}/");
                let before = self.files.len();
                self.files
                    .retain(|p, _| *p != key && !p.starts_with(&inside));
                if self.files.len() < before {
                    answer(200, &json!({}))
                } else {
                    failed("path_lookup/not_found")
                }
            }
            "files/move_v2" => {
                let place = |k: &str| arg[k].as_str().unwrap().to_owned();
                let (from, to) = (place("from_path"), place("to_path"));
                if self.files.contains_key(&to.to_lowercase()) {
                    return failed("to/conflict/file");
                }
                let Some(mut f) = self.files.remove(&from.to_lowercase()) else {
                    return failed("from_lookup/not_found");
                };
                f.path = to;
                self.files.insert(f.path.to_lowercase(), f);
                answer(200, &json!({}))
            }
            "files/download" => {
                let Some(f) = self.files.get(&key) else {
                    return failed("path/not_found");
                };
                let range = header("Range").map(|r| {
                    let r = r.strip_prefix("bytes=").unwrap().to_owned();
                    let (a, b) = r.split_once('-').unwrap();
                    (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())
                });
                let body = match range {
                    Some((a, b)) => f.data[a..=b.min(f.data.len() - 1)].to_vec(),
                    None => f.data.clone(),
                };
                Answer {
                    status: if range.is_some() { 206 } else { 200 },
                    body,
                    ..Answer::default()
                }
            }
            "files/upload" => self.store(&arg, r.body.to_vec()),
            "files/upload_session/start" => {
                let id = format!("session{}", self.log.len());
                self.sessions.insert(id.clone(), r.body.to_vec());
                answer(200, &json!({"session_id": id}))
            }
            "files/upload_session/append_v2" | "files/upload_session/finish" => {
                let finish = what.ends_with("finish");
                let lookup = if finish { "lookup_failed/" } else { "" };
                let at = &arg["cursor"];
                let id = at["session_id"].as_str().unwrap();
                let Some(there) = self.sessions.get_mut(id) else {
                    return failed(&format!("{lookup}not_found"));
                };
                if at["offset"] != there.len() {
                    let e = json!({".tag": "incorrect_offset", "correct_offset": there.len()});
                    let e = if finish {
                        json!({".tag": "lookup_failed", "lookup_failed": e})
                    } else {
                        e
                    };
                    let what = format!("{lookup}incorrect_offset/");
                    return answer(409, &json!({"error_summary": what, "error": e}));
                }
                there.extend_from_slice(r.body);
                if !finish {
                    return answer(200, &Value::Null);
                }
                let data = self.sessions.remove(id).unwrap();
                self.store(&arg["commit"], data)
            }
            "users/get_current_account" => answer(
                200,
                &json!({"name": {"display_name": "Test"}, "email": "test@example.com"}),
            ),
            "users/get_space_usage" => {
                let free = self.free.unwrap_or(1 << 40);
                let of = json!({".tag": "individual", "allocated": free + 7});
                answer(200, &json!({"used": 7, "allocation": of}))
            }
            other => panic!("unknown request {other}"),
        }
    }
}

impl FakeDropbox {
    pub fn set<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        change(&mut self.0.lock().unwrap())
    }

    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        let state = self.0.lock().unwrap();
        state
            .files
            .get(&path.to_lowercase())
            .map(|f| f.data.clone())
    }

    pub fn paths(&self) -> Vec<String> {
        let state = self.0.lock().unwrap();
        state.files.values().map(|f| f.path.clone()).collect()
    }

    /// What was asked since the last time, without lists and sign-ins.
    pub fn moved(&self) -> Vec<String> {
        let mut log = self.set(|s| std::mem::take(&mut s.log));
        log.retain(|l| {
            [
                "files/download",
                "files/upload",
                "files/delete",
                "files/move",
            ]
            .iter()
            .any(|w| l.starts_with(w))
        });
        log
    }

    /// Answer HTTP requests for as long as the program runs. The address is
    /// the first path segment's rest: `POST /2/files/…` or `/oauth2/token`.
    pub fn serve(self: &Arc<Self>, listener: TcpListener) {
        let fake = Arc::clone(self);
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                let fake = Arc::clone(&fake);
                std::thread::spawn(move || fake.answer_http(socket));
            }
        });
    }

    fn answer_http(&self, socket: TcpStream) -> std::io::Result<()> {
        let mut r = BufReader::new(socket.try_clone()?);
        let mut line = String::new();
        r.read_line(&mut line)?;
        let path = line.split(' ').nth(1).unwrap_or("/").to_owned();
        let mut headers = Vec::new();
        let mut body = Vec::new();
        loop {
            line.clear();
            r.read_line(&mut line)?;
            let Some((k, v)) = line.trim_end().split_once(": ") else {
                break;
            };
            if k.eq_ignore_ascii_case("content-length") {
                body.resize(v.parse().unwrap_or(0), 0);
            }
            let known = ["Authorization", "Dropbox-API-Arg", "Range"];
            if let Some(k) = known.into_iter().find(|n| n.eq_ignore_ascii_case(k)) {
                headers.push((k, v.to_owned()));
            }
        }
        r.read_exact(&mut body)?;
        let a = self.post(&Request {
            url: format!("https://api.dropboxapi.com{path}"),
            headers,
            body: &body,
            seconds: 60,
            max: u64::MAX,
        });
        // Without an answer the connection just closes.
        if let Ok(a) = a {
            let mut w = socket;
            let head = format!(
                "HTTP/1.1 {} -\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                a.status,
                a.body.len()
            );
            w.write_all(head.as_bytes())?;
            w.write_all(&a.body)?;
            // Closed at once, Windows sometimes drops the answer.
            w.shutdown(std::net::Shutdown::Write)?;
            let _ = r.read(&mut [0]);
        }
        Ok(())
    }
}

impl Host for FakeDropbox {
    fn post(&self, r: &Request) -> Result<Answer, String> {
        let mut s = self.0.lock().unwrap();
        if s.offline_after == Some(0) {
            s.offline = true;
        }
        s.offline_after = s.offline_after.map(|n| n.saturating_sub(1));
        if s.offline {
            return Err("offline".into());
        }
        let a = s.respond(r);
        s.lose_answer = match s.lose_answer {
            1 => {
                s.lose_answer = 0;
                return Err("connection reset".into());
            }
            n => n.saturating_sub(1),
        };
        if a.body.len() as u64 > r.max && a.status < 300 {
            return Err("too large".into());
        }
        Ok(a)
    }

    fn cancelled(&self) -> bool {
        self.set(|s| s.cancelled)
    }

    fn sleep(&self, _: Duration) {}
}
