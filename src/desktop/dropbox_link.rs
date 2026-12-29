//! The Dropbox sign-in of this computer: its settings, the HTTP call for the
//! shared client ([`hanstat::dict::dropbox_client`]), and what the window
//! shows about a running sync.

use crate::sync_status::Live;
use hanstat::android_lan_core::transport::{Progress, Step, Turn};
use hanstat::dict::dropbox_client::{Answer, Client, End, Host, Request};
use hanstat::secret::Slot;
use hanstat_sync::lan::PeerSyncPrefs;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DROPBOX_SLOT: Slot = Slot {
    what: "Dropbox sync token",
    target: "Yedu/Dropbox",
    file: "dropbox-token.dpapi",
    entropy: b"yedu-dropbox-refresh-v1",
    service: "io.github.caocaochan.hanstat",
    account: "dropbox-refresh",
    purpose: "dropbox-sync",
    label: "Yedu Dropbox sync token",
};

pub const DROPBOX_CONFIG_VERSION: u32 = 4;

/// `dropbox/config.json`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct DropboxDesktopConfig {
    /// 0 in a file from before the versions.
    #[serde(default)]
    pub config_version: u32,
    pub connected: bool,
    pub device_name: String,
    pub account_label: String,
    pub auto_sync: bool,
    pub last_sync_unix: u64,
    pub prefs: PeerSyncPrefs,
    /// The user agreed to dictionaries of this size, although they take more
    /// than half of the free space.
    pub dict_bytes_allowed: u64,
}

impl Default for DropboxDesktopConfig {
    fn default() -> Self {
        let device_name = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "Desktop".to_owned());
        Self {
            config_version: DROPBOX_CONFIG_VERSION,
            connected: false,
            device_name,
            account_label: String::new(),
            auto_sync: true,
            last_sync_unix: 0,
            prefs: PeerSyncPrefs::default(),
            dict_bytes_allowed: 0,
        }
    }
}

static CONFIG: Mutex<()> = Mutex::new(());

fn config_path() -> PathBuf {
    hanstat::models::app_dir().join("dropbox/config.json")
}

fn write_config(cfg: &DropboxDesktopConfig) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(cfg).map_err(|e| e.to_string())?;
    let path = config_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    hanstat::saver::write(&path, json)?;
    invalidate_dropbox_connected_cache();
    Ok(())
}

fn read_config() -> DropboxDesktopConfig {
    let raw = hanstat::saver::read(&config_path()).ok();
    let mut cfg: DropboxDesktopConfig = raw
        .as_deref()
        .and_then(|s| serde_json::from_slice(s).ok())
        .unwrap_or_default();
    if cfg.device_name.trim().is_empty() {
        cfg.device_name = DropboxDesktopConfig::default().device_name;
    }
    if cfg.config_version < DROPBOX_CONFIG_VERSION {
        cfg.prefs.migrate_to_v3(cfg.config_version);
        cfg.config_version = DROPBOX_CONFIG_VERSION;
        let _ = write_config(&cfg);
    }
    cfg
}

pub fn load_dropbox_config() -> DropboxDesktopConfig {
    let _lock = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    read_config()
}

/// Change some of the settings. The rest stay as they are on disk: the window
/// and a sync both write here.
pub fn update_dropbox_config(
    change: impl FnOnce(&mut DropboxDesktopConfig),
) -> Result<DropboxDesktopConfig, String> {
    let _lock = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = read_config();
    change(&mut cfg);
    write_config(&cfg).map(|()| cfg)
}

static CONNECTED: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

pub fn invalidate_dropbox_connected_cache() {
    if let Ok(mut g) = CONNECTED.lock() {
        *g = None;
    }
}

/// `HANSTAT_NO_SYNC` set: no Dropbox sync at all. For test runs on a scratch
/// profile, which would otherwise find the user's Dropbox sign-in in the
/// system credential store and sync as a new device.
pub fn sync_disabled() -> bool {
    std::env::var_os("HANSTAT_NO_SYNC").is_some()
}

/// Kept for 15 s, so that drawing the window never waits for the disk.
pub fn is_dropbox_connected() -> bool {
    if sync_disabled() {
        return false;
    }
    if let Ok(g) = CONNECTED.lock()
        && let Some((at, v)) = *g
        && at.elapsed() < Duration::from_secs(15)
    {
        return v;
    }
    let val = load_dropbox_config().connected || refresh_token().is_some();
    if let Ok(mut g) = CONNECTED.lock() {
        *g = Some((Instant::now(), val));
    }
    val
}

pub fn refresh_token() -> Option<String> {
    DROPBOX_SLOT.load().ok()?.filter(|s| !s.trim().is_empty())
}

/// Remove the sign-in. A running sync stops at its next step.
pub fn disconnect_dropbox() -> Result<(), String> {
    cancel_dropbox();
    DROPBOX_SLOT.store("")?;
    update_dropbox_config(|c| {
        c.connected = false;
        c.account_label.clear();
        c.dict_bytes_allowed = 0;
    })?;
    crate::sync_status::forget(crate::sync_status::DROPBOX);
    Ok(())
}

/// A Dropbox sync or transfer that is waiting or running.
#[derive(Default)]
pub struct Watch {
    cancelled: AtomicBool,
    live: Mutex<Option<Live>>,
}

static RUNNING: Mutex<Vec<Arc<Watch>>> = Mutex::new(Vec::new());

/// Stop whatever is running with Dropbox. What has arrived stays.
pub fn cancel_dropbox() {
    for watch in RUNNING.lock().unwrap().iter() {
        watch.cancelled.store(true, Ordering::Relaxed);
    }
}

/// What is going on with Dropbox now, and how far it is (0 to 1).
pub fn dropbox_activity() -> Option<(String, Option<f32>)> {
    let running = RUNNING.lock().unwrap();
    let watch = running.first()?;
    let live = watch.live.lock().unwrap();
    Some(match &*live {
        None => ("Waiting for another sync…".to_owned(), None),
        Some(live) => (live.text("Dropbox"), live.part()),
    })
}

impl Watch {
    /// Show what is going on, and how far it is.
    pub fn say(&self, what: &str, done: u64, total: u64) {
        if let Some(live) = &mut *self.live.lock().unwrap() {
            live.set(Progress {
                step: Step::Preparing,
                name: what.to_owned(),
                done,
                total,
            });
        }
    }
}

/// The turn for a Dropbox sync. Keep it until the window has what it brought.
pub struct DropboxTurn {
    pub watch: Arc<Watch>,
    _turn: Turn,
}

/// Off the list of what is running.
struct Listed(Arc<Watch>);

impl Drop for Listed {
    fn drop(&mut self) {
        if let Ok(mut all) = RUNNING.lock() {
            all.retain(|w| !Arc::ptr_eq(w, &self.0));
        }
    }
}

impl Drop for DropboxTurn {
    fn drop(&mut self) {
        drop(Listed(Arc::clone(&self.watch)));
    }
}

/// Wait until no other sync is running, over LAN or with Dropbox: they all
/// work on the same data.
pub fn wait_dropbox_turn() -> Result<DropboxTurn, String> {
    let watch = Arc::new(Watch::default());
    RUNNING.lock().unwrap().push(Arc::clone(&watch));
    let listed = Listed(Arc::clone(&watch));
    loop {
        if watch.cancelled.load(Ordering::Relaxed) {
            return Err(End::Cancelled.text().to_owned());
        }
        if let Some(turn) = Turn::try_take() {
            *watch.live.lock().unwrap() = Some(Live::default());
            std::mem::forget(listed);
            return Ok(DropboxTurn { watch, _turn: turn });
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

struct Http {
    agent: ureq::Agent,
    watch: Arc<Watch>,
}

impl Host for Http {
    fn post(&self, r: &Request) -> Result<Answer, String> {
        let mut request = self.agent.post(&r.url);
        for (name, value) in &r.headers {
            request = request.header(*name, value);
        }
        let limit = Some(Duration::from_secs(r.seconds));
        let request = request.config().timeout_global(limit).build();
        let mut answer = request.send(r.body).map_err(|e| e.to_string())?;
        let header = |name: &str| {
            let value = answer.headers().get(name)?.to_str().ok()?;
            Some(value.trim().to_owned())
        };
        let retry_after = header("Retry-After").and_then(|s| s.parse().ok());
        let date = header("Date");
        let status = answer.status().as_u16();
        // One byte more shows that it is too long.
        let max = if status < 300 { r.max } else { 1 << 20 };
        let body = answer
            .body_mut()
            .with_config()
            .limit(max.saturating_add(1))
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        if body.len() as u64 > max {
            return Err("the answer is too large".into());
        }
        Ok(Answer {
            status,
            body,
            retry_after,
            date,
        })
    }

    fn cancelled(&self) -> bool {
        self.watch.cancelled.load(Ordering::Relaxed)
    }

    fn progress(&self, sends: bool, what: &str, done: u64, total: u64) {
        if let Some(live) = &mut *self.watch.live.lock().unwrap() {
            live.set(Progress {
                step: if sends {
                    Step::Sending
                } else {
                    Step::Receiving
                },
                name: what.to_owned(),
                done,
                total,
            });
        }
    }
}

/// The client for a sign-in.
pub fn client(watch: Arc<Watch>, refresh_token: &str) -> Client {
    let agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    Client::new(Arc::new(Http { agent, watch }), refresh_token)
}

/// The signed-in client, and the sign-in it belongs to.
pub fn signed_in(watch: Arc<Watch>) -> Result<(Client, String), String> {
    if sync_disabled() {
        return Err("Sync is off (HANSTAT_NO_SYNC)".to_owned());
    }
    let token = refresh_token().ok_or_else(|| End::SignIn.text().to_owned())?;
    let client = client(watch, &token);
    client.sign_in()?;
    Ok((client, token))
}
