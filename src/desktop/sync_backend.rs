//! Live background Sync workers for the GPUI desktop app, using the exact
//! production protocols & on-disk formats shared with legacy desktop & Android:
//! 1. Android LAN sync via `hanstat::android_lan_core` (`yedu://pair?v=...`,
//!    persistent `android-lan/identity.json` & `android-lan/peers.json`, mDNS
//!    `_yedu._tcp.local.`, and TLS 1.3 `PersistentServer` / `Pairing`).
//! 2. Dropbox App Folder OAuth 2.0 PKCE + real cloud sync (`/devices/<id>.json`
//!    and `/books/`), storing the refresh token encrypted via `hanstat::secret::Slot`.

use hanstat::android_lan_core::peers::{DesktopIdentity, PairedPeer, PeerStore};
use hanstat::android_lan_core::revisions::Revisions;
use hanstat::android_lan_core::saved as lan_saved;
use hanstat::android_lan_core::server::PersistentServer;
use hanstat::android_lan_core::transport::{LocalOffer, Pairing};
use hanstat::secret::Slot;
use hanstat_reading_core::dropbox::{
    self, APP_KEY, CloudBookState, DESKTOP_REDIRECT_PORT, DESKTOP_REDIRECT_URI, DEVICES_FOLDER,
    DeviceCloudState, OAUTH_TOKEN_URL, STATE_VERSION,
};
use hanstat_reading_core::lan::{self, BookFormat, PeerSyncPrefs, PlaceChange, PortableSettings};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DROPBOX_SLOT: Slot = Slot {
    what: "Dropbox sync token",
    file: "dropbox-token.dpapi",
    entropy: b"yedu-dropbox-refresh-v1",
    service: "io.github.caocaochan.hanstat",
    account: "dropbox-refresh",
    purpose: "dropbox-sync",
    label: "Yedu Dropbox sync token",
};

/// Active Android LAN TLS 1.3 pairing & persistent sync controller using
/// the canonical `hanstat::android_lan_core` engine (`android-lan/identity.json`
/// & `android-lan/peers.json`).
pub struct LanSyncServer {
    pub identity: DesktopIdentity,
    pub peers: Arc<Mutex<PeerStore>>,
    pub persistent: Option<PersistentServer>,
    pub pairing: Option<Pairing>,
    pub ip: Ipv4Addr,
    pub cert_fingerprint: String,
    pub pairing_uri: String,
    pub pin: String,
    pub status: String,
}

impl LanSyncServer {
    /// Load or create the persistent desktop identity, start the persistent TLS 1.3
    /// + mDNS listener if peers exist (and start a fresh `yedu://pair?...` QR session).
    pub fn start() -> Result<Self, String> {
        let identity = DesktopIdentity::load_or_create()?;
        let peers = Arc::new(Mutex::new(PeerStore::load()));
        let ip = first_lan_ipv4_addr().unwrap_or(Ipv4Addr::LOCALHOST);

        let persistent = if peers.lock().unwrap().has_active_peers() {
            PersistentServer::start(
                identity.clone(),
                Arc::clone(&peers),
                hanstat::noop_repaint(),
            )
            .ok()
        } else {
            None
        };
        let persistent_port = persistent
            .as_ref()
            .map_or(lan::DEFAULT_PERSISTENT_PORT, |s| s.port);

        let books_dir = hanstat::models::app_dir().join("books");
        let pairing = Pairing::start(
            ip,
            &identity,
            persistent_port,
            true,
            Vec::<LocalOffer>::new(),
            PortableSettings::default(),
            Vec::new(),
            BTreeMap::new(),
            books_dir,
            hanstat::noop_repaint(),
        )?;

        let pairing_uri = pairing.code.clone();
        let cert_fingerprint = identity.fingerprint.clone();
        // Short 6-hex display token excerpt for quick visual verification
        let pin = pairing_uri
            .split("token=")
            .nth(1)
            .and_then(|s| s.split('&').next())
            .map(|t| t.chars().take(6).collect::<String>())
            .unwrap_or_else(|| "------".to_owned());
        let status =
            format!("TLS 1.3 ready on {ip} (persistent port {persistent_port}) · mDNS active");

        Ok(Self {
            identity,
            peers,
            persistent,
            pairing: Some(pairing),
            ip,
            cert_fingerprint,
            pairing_uri,
            pin,
            status,
        })
    }

    #[allow(dead_code)]
    pub fn paired_peers(&self) -> Vec<PairedPeer> {
        self.peers
            .lock()
            .map(|p| p.active_peers())
            .unwrap_or_default()
    }

    #[allow(dead_code)]
    pub fn set_peer_prefs(&self, peer_id: &str, prefs: PeerSyncPrefs) -> Result<(), String> {
        let mut store = self.peers.lock().map_err(|_| "Peer lock poisoned")?;
        store.update_prefs(peer_id, prefs)
    }

    #[allow(dead_code)]
    pub fn forget_peer(&mut self, peer_id: &str) -> Result<(), String> {
        let mut store = self.peers.lock().map_err(|_| "Peer lock poisoned")?;
        store.forget(peer_id)?;
        let has_active = store.has_active_peers();
        drop(store);
        if !has_active {
            self.persistent = None;
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn refresh_pairing(&mut self) -> Result<(), String> {
        let persistent_port = self
            .persistent
            .as_ref()
            .map_or(lan::DEFAULT_PERSISTENT_PORT, |s| s.port);
        let books_dir = hanstat::models::app_dir().join("books");
        let pairing = Pairing::start(
            self.ip,
            &self.identity,
            persistent_port,
            true,
            Vec::<LocalOffer>::new(),
            PortableSettings::default(),
            Vec::new(),
            BTreeMap::new(),
            books_dir,
            hanstat::noop_repaint(),
        )?;
        self.pairing_uri = pairing.code.clone();
        self.pin = self
            .pairing_uri
            .split("token=")
            .nth(1)
            .and_then(|s| s.split('&').next())
            .map(|t| t.chars().take(6).collect::<String>())
            .unwrap_or_else(|| "------".to_owned());
        self.pairing = Some(pairing);
        Ok(())
    }

    pub fn status_text(&self) -> String {
        self.status.clone()
    }
}

/// Check whether Dropbox sync is currently connected (both config and secret token exist).
#[allow(dead_code)]
pub fn is_dropbox_connected() -> bool {
    let cfg_path = hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json");
    let cfg_ok = std::fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("connected").and_then(|b| b.as_bool()))
        .unwrap_or(false);
    cfg_ok || DROPBOX_SLOT.load().ok().flatten().is_some()
}

/// One unresolved reading-position conflict between desktop and a synced phone/cloud device.
#[derive(Clone, Debug)]
pub struct SyncConflict {
    pub book_id: String,
    pub title: String,
    pub source_device: String,
    pub local_chapter: usize,
    pub remote_chapter: usize,
    pub remote_place: lan::Place,
}

pub fn resolve_conflict_keep_desktop(book_id: &str, remote_rev: &str) -> Result<(), String> {
    let mut revs = Revisions::load();
    revs.adopt_base(book_id, remote_rev);
    revs.save()
}

pub fn resolve_conflict_use_remote(book_id: &str, remote_place: lan::Place) -> Result<(), String> {
    let mut revs = Revisions::load();
    revs.accept(book_id, remote_place, 0)
}

/// Execute a full bidirectional Dropbox App Folder sync:
/// 1. Refresh access token from encrypted DPAPI/Keychain refresh token.
/// 2. Upload this desktop's `/devices/<device_id>.json`.
/// 3. Download all peer `/devices/*.json` files and merge reading positions,
///    sessions, and saved items idempotently (returning any position conflicts).
pub fn sync_dropbox_now_blocking(
    books: &[(String, String, std::path::PathBuf)],
) -> Result<(String, Vec<SyncConflict>), String> {
    let refresh_token = DROPBOX_SLOT
        .load()?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Dropbox is not connected yet. Sign in first.".to_owned())?;

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();

    // 1. Exchange refresh token for fresh short-lived access token
    let form = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        refresh_token.trim(),
        APP_KEY
    );
    let mut tok_resp = agent
        .post(OAUTH_TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form)
        .map_err(|e| format!("Dropbox token refresh failed: {e}"))?;
    let tok_status = tok_resp.status().as_u16();
    let tok_body = tok_resp.body_mut().read_to_string().unwrap_or_default();
    if tok_status != 200 {
        return Err(format!(
            "Dropbox auth error (HTTP {tok_status}): reconnect Dropbox"
        ));
    }
    let tok_json: serde_json::Value =
        serde_json::from_str(&tok_body).map_err(|e| format!("Invalid token JSON: {e}"))?;
    let access_token = tok_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Dropbox did not return an access_token".to_owned())?
        .to_owned();
    let auth_header = format!("Bearer {access_token}");

    // 2. Build local DeviceCloudState using canonical Revisions + sessions + saved items
    let identity = DesktopIdentity::load_or_create()?;
    let device_id = identity.device_id.clone();
    let device_name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Desktop".to_owned());

    let mut revisions = Revisions::load();
    let mut cloud_books = BTreeMap::new();
    for (id, title, path) in books {
        if !lan::is_book_id(id) {
            continue;
        }
        let format = if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
        {
            BookFormat::Txt
        } else {
            BookFormat::Epub
        };
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.{}", &id[..id.len().min(12)], format.extension()));
        let place = revisions.get(id);
        let saved_items = lan_saved::load_book(id);
        cloud_books.insert(
            id.clone(),
            CloudBookState {
                id: id.clone(),
                title: title.chars().take(250).collect(),
                filename,
                format,
                bytes: std::fs::metadata(path).ok().map(|m| m.len()),
                has_cloud_file: false,
                place,
                options: None,
                shelf: None,
                saved_items,
            },
        );
    }
    let _ = revisions.save();

    let local_state = DeviceCloudState {
        version: STATE_VERSION,
        device_id: device_id.clone(),
        device_name,
        platform: "desktop".to_owned(),
        updated_at: crate::store::now_unix(),
        books: cloud_books,
        settings: PortableSettings::default(),
        sessions: hanstat::reading_stats::export_sync_sessions(),
    };
    let payload = serde_json::to_vec(&local_state).map_err(|e| e.to_string())?;
    let my_path = format!("{DEVICES_FOLDER}/{device_id}.json");
    let up_arg = serde_json::json!({
        "path": my_path,
        "mode": "overwrite",
        "mute": true,
    })
    .to_string();

    let mut up_resp = agent
        .post("https://content.dropboxapi.com/2/files/upload")
        .header("Authorization", &auth_header)
        .header("Dropbox-API-Arg", &up_arg)
        .header("Content-Type", "application/octet-stream")
        .send(payload)
        .map_err(|e| format!("Dropbox upload failed: {e}"))?;
    if up_resp.status().as_u16() != 200 {
        let body = up_resp.body_mut().read_to_string().unwrap_or_default();
        return Err(format!(
            "Dropbox upload HTTP {}: {body}",
            up_resp.status().as_u16()
        ));
    }

    // 3. List `/devices` and merge every remote device's JSON
    let mut list_resp = agent
        .post("https://api.dropboxapi.com/2/files/list_folder")
        .header("Authorization", &auth_header)
        .header("Content-Type", "application/json")
        .send(serde_json::json!({ "path": DEVICES_FOLDER }).to_string())
        .map_err(|e| format!("Dropbox list_folder failed: {e}"))?;
    let list_body = list_resp.body_mut().read_to_string().unwrap_or_default();
    let list_json: serde_json::Value =
        serde_json::from_str(&list_body).unwrap_or(serde_json::Value::Null);

    let mut peers_synced = 0usize;
    let mut places_applied = 0usize;
    let mut sessions_added = 0usize;
    let mut saved_merged = 0usize;
    let mut conflicts = Vec::new();

    if let Some(entries) = list_json.get("entries").and_then(|e| e.as_array()) {
        for ent in entries {
            let Some(p_lower) = ent.get("path_lower").and_then(|s| s.as_str()) else {
                continue;
            };
            if !p_lower.ends_with(".json") || p_lower.eq_ignore_ascii_case(&my_path) {
                continue;
            }
            let dl_arg = serde_json::json!({ "path": p_lower }).to_string();
            let Ok(mut dl_resp) = agent
                .post("https://content.dropboxapi.com/2/files/download")
                .header("Authorization", &auth_header)
                .header("Dropbox-API-Arg", &dl_arg)
                .send(&[][..])
            else {
                continue;
            };
            if dl_resp.status().as_u16() != 200 {
                continue;
            }
            let Ok(raw) = dl_resp.body_mut().read_to_string() else {
                continue;
            };
            let Ok(remote) = serde_json::from_str::<DeviceCloudState>(&raw) else {
                continue;
            };
            if remote.device_id == device_id {
                continue;
            }
            peers_synced += 1;

            if !remote.sessions.is_empty()
                && let Ok(n) = hanstat::reading_stats::merge_sync_sessions(&remote.sessions)
            {
                sessions_added += n;
            }

            for (bid, bstate) in &remote.books {
                if !bstate.saved_items.is_empty()
                    && lan_saved::merge_book(bid, &bstate.saved_items).unwrap_or(false)
                {
                    saved_merged += 1;
                }
                if let Some(ref incoming) = bstate.place {
                    let local_place = revisions.get(bid);
                    match lan::compare_places(local_place.as_ref(), incoming) {
                        PlaceChange::Apply => {
                            if revisions.accept(bid, incoming.clone(), 0).is_ok() {
                                places_applied += 1;
                            }
                        }
                        PlaceChange::Conflict => {
                            let local_ch = local_place
                                .as_ref()
                                .map(|p| p.locator.spine as usize)
                                .unwrap_or(0);
                            conflicts.push(SyncConflict {
                                book_id: bid.clone(),
                                title: bstate.title.clone(),
                                source_device: remote.device_name.clone(),
                                local_chapter: local_ch,
                                remote_chapter: incoming.locator.spine as usize,
                                remote_place: incoming.clone(),
                            });
                        }
                        PlaceChange::Same | PlaceChange::Older => {}
                    }
                }
            }
        }
    }
    let _ = revisions.save();

    let summary = format!(
        "Synced with {peers_synced} device(s) · {places_applied} position(s) · +{sessions_added} session(s) · {saved_merged} saved-item book(s)"
    );
    Ok((summary, conflicts))
}

/// Disconnect Dropbox: delete the stored refresh token and clear `connected` in `dropbox/config.json`.
#[allow(dead_code)]
pub fn disconnect_dropbox() -> Result<(), String> {
    let _ = DROPBOX_SLOT.store("");
    let cfg_path = hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json");
    if let Ok(raw) = std::fs::read_to_string(&cfg_path)
        && let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(obj) = v.as_object_mut()
    {
        obj.insert("connected".to_owned(), serde_json::Value::Bool(false));
        if let Ok(json) = serde_json::to_string_pretty(&v) {
            let _ = std::fs::write(&cfg_path, json);
        }
    }
    Ok(())
}

/// Start a real Dropbox OAuth 2.0 PKCE authorization flow:
/// returns `(authorize_url, receiver_for_result)`.
pub fn start_dropbox_pkce_oauth()
-> Result<(String, std::sync::mpsc::Receiver<Result<String, String>>), String> {
    let mut verifier_raw = [0u8; 32];
    getrandom::fill(&mut verifier_raw).map_err(|e| format!("Random error: {e}"))?;
    let verifier = dropbox::base64url_no_pad(&verifier_raw);
    let challenge = dropbox::base64url_no_pad(&Sha256::digest(verifier.as_bytes()));
    let mut state_raw = [0u8; 16];
    getrandom::fill(&mut state_raw).map_err(|e| format!("Random error: {e}"))?;
    let state = dropbox::base64url_no_pad(&state_raw);

    // Canonical argument order: (redirect_uri, code_challenge, state)
    let url = dropbox::authorize_url(DESKTOP_REDIRECT_URI, &challenge, &state);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, DESKTOP_REDIRECT_PORT))
        .map_err(|e| format!("Cannot listen on port {DESKTOP_REDIRECT_PORT}: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Cannot configure OAuth listener: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();

    std::thread::Builder::new()
        .name("yedu-dropbox-oauth".into())
        .spawn(move || {
            let res = handle_dropbox_callback(listener, &verifier, &state);
            let _ = tx.send(res);
        })
        .ok();

    Ok((url, rx))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                && let Ok(v) = u8::from_str_radix(hex, 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn handle_dropbox_callback(
    listener: TcpListener,
    verifier: &str,
    expected_state: &str,
) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("Dropbox sign-in timed out after 3 minutes".to_owned());
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("OAuth callback failed: {e}")),
        }
    };
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(&stream);
    let mut req_line = String::new();
    let _ = reader.read_line(&mut req_line);

    let full_path = req_line.split_whitespace().nth(1).unwrap_or("");
    let (route, query) = full_path.split_once('?').unwrap_or((full_path, ""));
    if route != "/callback" {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
        return Err(format!("Unexpected OAuth callback path: {route}"));
    }

    let mut code = None;
    let mut state = None;
    let mut err_param = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let decoded = percent_decode(v);
            match k {
                "code" => code = Some(decoded),
                "state" => state = Some(decoded),
                "error" => err_param = Some(decoded),
                _ => {}
            }
        }
    }

    let reply = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
        <html><body style='font-family:sans-serif;background:#1e1e2e;color:#cdd6f4;padding:40px;text-align:center'>\
        <h2>夜读 Dropbox Sync Connected</h2><p>You can close this tab and return to 夜读.</p></body></html>";
    let _ = stream.write_all(reply.as_bytes());
    let _ = stream.flush();

    if let Some(err) = err_param {
        return Err(format!("Dropbox authorization declined: {err}"));
    }
    if state.as_deref() != Some(expected_state) {
        return Err("Dropbox OAuth state mismatch".to_owned());
    }
    let Some(code) = code else {
        return Err("No authorization code returned by Dropbox".to_owned());
    };

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into();
    let form = format!(
        "code={}&grant_type=authorization_code&client_id={}&redirect_uri={}&code_verifier={}",
        percent_encode_form(&code),
        APP_KEY,
        percent_encode_form(DESKTOP_REDIRECT_URI),
        percent_encode_form(verifier),
    );
    let mut resp = agent
        .post(OAUTH_TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form)
        .map_err(|e| format!("Dropbox token exchange failed: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("Invalid Dropbox token JSON: {e}"))?;
    let refresh = v
        .get("refresh_token")
        .and_then(|s| s.as_str())
        .ok_or_else(|| {
            v.get("error_description")
                .and_then(|s| s.as_str())
                .unwrap_or("Dropbox did not return a refresh token")
                .to_owned()
        })?;
    DROPBOX_SLOT.store(refresh)?;

    // Mark connected in dropbox/config.json (preserving existing fields)
    let cfg_path = hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json");
    if let Some(dir) = cfg_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut cfg_obj = std::fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    cfg_obj.insert("connected".to_owned(), serde_json::Value::Bool(true));
    if let Ok(json) = serde_json::to_string_pretty(&serde_json::Value::Object(cfg_obj)) {
        let _ = std::fs::write(cfg_path, json);
    }
    Ok("Dropbox connected and refresh token saved securely!".to_owned())
}

fn percent_encode_form(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn first_lan_ipv4_addr() -> Option<Ipv4Addr> {
    let ifaces = if_addrs::get_if_addrs().ok()?;
    for iface in ifaces {
        if iface.is_loopback() {
            continue;
        }
        if let std::net::IpAddr::V4(v4) = iface.ip()
            && !v4.is_link_local()
        {
            return Some(v4);
        }
    }
    None
}

pub fn first_lan_ipv4() -> Option<String> {
    first_lan_ipv4_addr().map(|ip| ip.to_string())
}
