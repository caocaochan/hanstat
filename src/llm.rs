//! Shared local language model (`Qwen3.5-4B`, Q4_K_M, run by `llama.cpp`'s
//! `llama-server`): one process for the whole app, shared between background
//! writing-style rating ([`crate::style`]) and interactive reader sentence
//! translation, so hanstat never spawns a second `llama-server` or doubles
//! memory usage.
//!
//! **Priority and lifecycle.** Interactive requests (reader translation) take
//! priority over queued background requests (style rating), which yield
//! between calls. After [`IDLE`] with no requests from either caller, the
//! server stops automatically to free GPU and system memory.
//!
//! **VRAM and RAM safety.** Before starting on the GPU, the pool checks both
//! system memory ([`free_memory`]) and whether another local model in hanstat
//! (the local TTS voice) is holding VRAM ([`external_vram`]). On a discrete
//! GPU that cannot comfortably hold both models plus [`GPU_MARGIN`] for the
//! desktop, the server automatically runs on the CPU (`--n-gpu-layers 0`,
//! zero VRAM) instead of competing with TTS or crashing, without overwriting
//! the user's saved GPU mode. Conversely, when local TTS needs VRAM on a
//! small GPU, it calls [`release_gpu`] to cleanly unload an idle (or
//! finishing) GPU `llama-server` first.

use crate::gpu::{self, Gpu};
use crate::models::{self, LLAMA_CPP, LLAMA_SERVER, STYLE_LLM};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Approximate VRAM held by `Qwen3.5-4B-Q4_K_M` when fully offloaded to a GPU
/// with `--ctx-size 8192` (measured ~4.1 GB private bytes on Windows).
pub const GPU_VRAM_ESTIMATE: u64 = 4 << 30;

/// Graphics memory left free for the desktop and hanstat's own window
/// (`--fit-target 1024`).
pub const GPU_MARGIN: u64 = 1 << 30;
const GPU_MARGIN_MIB: &str = "1024";

/// How long the shared server stays loaded after the last request.
pub const IDLE: Duration = Duration::from_secs(60);

/// Physical memory the server's working set needs (3.2 GB measured) not to
/// run from the page file.
const NEED_PHYSICAL: u64 = 3 << 30;

/// With less commit left than this, an already-loaded server is stopped so
/// hanstat itself does not run out of memory.
pub const LOW_COMMIT: u64 = 1 << 30;

const GPU_ARGS: [&str; 6] = [
    "--n-gpu-layers",
    "auto",
    "--fit",
    "on",
    "--fit-target",
    GPU_MARGIN_MIB,
];

const GPU_NO_FA_ARGS: [&str; 8] = [
    "--n-gpu-layers",
    "auto",
    "--fit",
    "on",
    "--fit-target",
    GPU_MARGIN_MIB,
    "--flash-attn",
    "off",
];

/// Keeps llama.cpp's memory bounded and logs layer placement (`-lv 4`).
/// See `src/style.rs` for the measurements behind `--cache-ram 0` and
/// `--ctx-checkpoints 4`.
const BASE_ARGS: [&str; 6] = ["--cache-ram", "0", "--ctx-checkpoints", "4", "-lv", "4"];

/// Whether this platform has a build of llama.cpp's server.
pub fn supported() -> bool {
    LLAMA_SERVER.is_some()
}

/// Bytes to download before first use (0 once both llama.cpp and the model are cached).
pub fn download_size() -> u64 {
    [&LLAMA_CPP, &STYLE_LLM]
        .iter()
        .filter(|m| !m.is_cached())
        .map(|m| m.total_size())
        .sum()
}

/// Download any missing files (`LLAMA_CPP` and `STYLE_LLM`), reporting
/// `(done_bytes, total_bytes)` across the missing files.
pub fn download(progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    if !supported() {
        return Err("llama.cpp has no build for this platform".into());
    }
    let total = download_size();
    if total == 0 {
        return Ok(());
    }
    let mut base = 0u64;
    for model in [&LLAMA_CPP, &STYLE_LLM] {
        if model.is_cached() {
            continue;
        }
        model.ensure(&|d, _| progress(base + d, total))?;
        base += model.total_size();
        progress(base, total);
    }
    Ok(())
}

/// VRAM currently held (or being allocated) by another local model in hanstat
/// (specifically `tts-server`).
static EXTERNAL_VRAM: AtomicU64 = AtomicU64::new(0);

/// VRAM currently held by the shared `llama-server` (`GPU_VRAM_ESTIMATE` when
/// loaded with GPU layers, `0` when unloaded or running on CPU).
static LLM_GPU_VRAM: AtomicU64 = AtomicU64::new(0);

/// Record how many bytes of GPU VRAM another local model (e.g. local TTS) is
/// currently holding. Call with `0` when unloaded.
pub fn set_external_vram(bytes: u64) {
    EXTERNAL_VRAM.store(bytes, Ordering::Relaxed);
}

/// Bytes of GPU VRAM currently held by other local models in hanstat.
pub fn external_vram() -> u64 {
    EXTERNAL_VRAM.load(Ordering::Relaxed)
}

/// Bytes of GPU VRAM currently held by the shared `llama-server` (`0` if
/// unloaded or running on CPU only).
pub fn gpu_vram_used() -> u64 {
    LLM_GPU_VRAM.load(Ordering::Relaxed)
}

/// Whether `gpu` has enough VRAM to comfortably hold `other_vram` alongside
/// `llama-server` and [`GPU_MARGIN`] for the desktop.
///
/// For integrated GPUs (shared system memory), VRAM is not separate from RAM,
/// so system memory checks ([`free_memory`]) govern instead.
pub fn fits_gpu_alongside(gpu: &Gpu, other_vram: u64) -> bool {
    if other_vram == 0 || gpu.integrated {
        return true;
    }
    gpu.memory
        >= other_vram
            .saturating_add(GPU_VRAM_ESTIMATE)
            .saturating_add(GPU_MARGIN)
}

/// Why a server start is running on CPU instead of the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CpuReason {
    #[default]
    None,
    /// User's saved/fallback mode is already CPU.
    SavedCpu,
    /// Another local model (local TTS) is using the GPU and VRAM is too tight for both.
    GpuBusyWithTts,
    /// System commit memory is too tight for GPU mode, but enough for CPU mode.
    LowMemory,
    /// Starting on the GPU failed, so this run fell back to CPU.
    GpuFallback,
}

/// How llama.cpp is run, fastest first. Each is tried after llama.cpp
/// crashed with the one before: on an RX 7600 XT (Windows, Adrenalin
/// 32.0.32015.7029, 2026-11-17) the Vulkan build crashed with an access
/// violation on the first prompt unless cooperative matrices or flash
/// attention were off, while every setting worked on an RTX 5070.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Gpu,
    /// `GGML_VK_DISABLE_COOPMAT=1`.
    GpuNoCoopmat,
    /// Both off: `GGML_VK_DISABLE_COOPMAT=1` and `-fa off`.
    GpuNoFlashAttn,
    Cpu,
}

impl Mode {
    /// The one to try after a crash with this one.
    pub fn next(self) -> Option<Mode> {
        match self {
            Mode::Gpu => Some(Mode::GpuNoCoopmat),
            Mode::GpuNoCoopmat => Some(Mode::GpuNoFlashAttn),
            Mode::GpuNoFlashAttn => Some(Mode::Cpu),
            Mode::Cpu => None,
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Mode::Gpu => "on the GPU",
            Mode::GpuNoCoopmat => "on the GPU without cooperative matrices",
            Mode::GpuNoFlashAttn => "on the GPU without cooperative matrices or flash attention",
            Mode::Cpu => "on the CPU only",
        }
    }

    /// `style-llama.json` next to `style.json`: the mode that last worked
    /// with this build of llama.cpp (a new build starts again from the GPU).
    fn path() -> PathBuf {
        models::app_dir().join("style-llama.json")
    }

    pub fn load() -> Mode {
        #[derive(Deserialize)]
        struct Saved {
            llama: String,
            mode: Mode,
        }
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
            .filter(|s| s.llama == LLAMA_CPP.id)
            .map_or(Mode::Gpu, |s| s.mode)
    }

    pub fn save(self) -> Result<(), String> {
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let json = serde_json::json!({"llama": LLAMA_CPP.id, "mode": self});
        std::fs::write(&p, serde_json::to_vec_pretty(&json).unwrap())
            .map_err(|e| format!("Cannot save {}: {e}", p.display()))
    }
}

/// Memory the server needs before it starts, by where it runs: its private
/// bytes level off at 4.1 GB with the whole model on the GPU (Windows
/// charges graphics memory to the process) and at about 2.1 GB on the CPU
/// or split between both (measured 2026-11-25, b12464). Free means
/// commit left (Windows) or available memory plus swap (Linux).
pub fn memory_needed(mode: Mode) -> u64 {
    match mode {
        Mode::Cpu => 3 << 30,
        _ => 9 << 29, // 4.5 GiB
    }
}

/// Free memory as the system counts it, in bytes; `None` where it is not
/// asked (macOS, or the call failed).
#[derive(Clone, Copy, Debug)]
pub struct FreeMemory {
    /// Physical memory available (free and standby).
    pub physical: u64,
    /// What can still be committed before allocations fail: commit limit
    /// minus commit charge on Windows, available memory plus free swap on
    /// Linux.
    pub commit: u64,
}

impl FreeMemory {
    /// Why the server can't start now, `None` if it can.
    pub fn short_for(self, mode: Mode) -> Option<String> {
        let need = memory_needed(mode);
        let gb = |b: u64| b as f64 / 1e9;
        if self.commit < need {
            Some(format!(
                "{:.1} GB of memory free, {:.1} GB needed",
                gb(self.commit),
                gb(need)
            ))
        } else if self.physical < NEED_PHYSICAL {
            Some(format!(
                "{:.1} GB of RAM available, {:.1} GB needed",
                gb(self.physical),
                gb(NEED_PHYSICAL)
            ))
        } else {
            None
        }
    }
}

/// Pick the actual [`Mode`] to launch with given the saved preference,
/// any VRAM held by local TTS, the Vulkan GPU probe, and system memory.
pub fn effective_mode(
    preferred: Mode,
    other_vram: u64,
    gpu: Option<&Gpu>,
    mem: Option<FreeMemory>,
) -> (Mode, CpuReason) {
    if preferred == Mode::Cpu {
        return (Mode::Cpu, CpuReason::SavedCpu);
    }
    if other_vram > 0
        && let Some(g) = gpu
        && !fits_gpu_alongside(g, other_vram)
    {
        return (Mode::Cpu, CpuReason::GpuBusyWithTts);
    }
    if let Some(f) = mem
        && f.short_for(preferred).is_some()
        && f.short_for(Mode::Cpu).is_none()
    {
        return (Mode::Cpu, CpuReason::LowMemory);
    }
    (preferred, CpuReason::None)
}

#[cfg(windows)]
pub fn free_memory() -> Option<FreeMemory> {
    // `MEMORYSTATUSEX`. Declared here rather than through windows-sys,
    // whose feature list is in Cargo.toml and so in every user's analysis
    // fingerprint.
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut m = MemoryStatusEx {
        length: size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    // SAFETY: `m` is a MEMORYSTATUSEX with its length set, as the call requires.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(FreeMemory {
        physical: m.avail_phys,
        commit: m.avail_page_file,
    })
}

#[cfg(target_os = "linux")]
pub fn free_memory() -> Option<FreeMemory> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .map(|k| k * 1024)
    };
    let available = kb("MemAvailable")?;
    Some(FreeMemory {
        physical: available,
        commit: available + kb("SwapFree").unwrap_or(0),
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn free_memory() -> Option<FreeMemory> {
    None
}

/// `style-running` next to `style.json`: present while llama.cpp runs for a
/// [`Server`], removed when the server stops. Left over at the next start,
/// hanstat ended with the model loaded (a crash or forced exit), so automatic
/// background rating waits for the user to start it again.
pub(crate) struct Running(PathBuf);

impl Running {
    pub(crate) fn path() -> PathBuf {
        models::app_dir().join("style-running")
    }

    pub(crate) fn mark() -> Running {
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&p, format!("{}\n", std::process::id()));
        Running(p)
    }

    /// Whether the last run left its mark; the mark is removed.
    pub(crate) fn left_over(path: &Path) -> bool {
        path.is_file() && std::fs::remove_file(path).is_ok()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Where llama.cpp put the model, from its log (`-lv 4`): "33 of 33 layers
/// on NVIDIA GeForce RTX 5070". `None` without a GPU line (on the CPU only).
pub(crate) fn placement(server_log: &str) -> Option<String> {
    let layers = server_log.lines().rev().find_map(|l| {
        let rest = l.split_once("offloaded ")?.1;
        let (n, rest) = rest.split_once('/')?;
        let total = rest.split_once(' ')?.0;
        Some((n.trim().parse::<u32>().ok()?, total.parse::<u32>().ok()?))
    })?;
    if layers.0 == 0 {
        return None;
    }
    // "using device Vulkan0 (NVIDIA GeForce RTX 5070) (0000:08:00.0) - 11172 MiB free"
    let device = server_log.lines().rev().find_map(|l| {
        let rest = l.split_once("using device ")?.1;
        let rest = rest.rsplit_once(" - ").map_or(rest, |r| r.0);
        let desc = rest.split_once(" (")?.1;
        let desc = match desc.rsplit_once(") (") {
            Some((name, _)) => name,
            None => desc.strip_suffix(')').unwrap_or(desc),
        };
        Some(desc.trim().to_owned())
    });
    Some(match device {
        Some(d) => format!("{} of {} layers on {d}", layers.0, layers.1),
        None => format!("{} of {} layers on the GPU", layers.0, layers.1),
    })
}

/// llama.cpp's own list of the devices it can use, for the log.
pub fn list_devices() -> String {
    let Some(name) = LLAMA_SERVER else {
        return String::new();
    };
    let mut cmd = Command::new(LLAMA_CPP.dir().join(name));
    cmd.current_dir(LLAMA_CPP.dir())
        .arg("--list-devices")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    match cmd.output() {
        Ok(o) => {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
            lines.join("\n")
        }
        Err(e) => format!("llama.cpp --list-devices: {e}"),
    }
}

/// How a process ended, with Windows' NTSTATUS in hex (0xC0000005 is an
/// access violation).
fn describe_exit(st: std::process::ExitStatus) -> String {
    match st.code() {
        #[cfg(windows)]
        Some(c) => format!("exit code {:#010X}", c as u32),
        #[cfg(not(windows))]
        Some(c) => format!("exit code {c}"),
        None => st.to_string(),
    }
}

/// At most the last `n` characters of `s`, for error messages.
pub(crate) fn tail_chars(s: &str, n: usize) -> &str {
    let k = s.chars().count();
    match s.char_indices().nth(k.saturating_sub(n)) {
        Some((i, _)) if k > n => &s[i..],
        _ => s,
    }
}

/// llama.cpp's server with [`STYLE_LLM`] loaded, on a free local port. It is
/// stopped when dropped.
pub struct Server {
    child: Arc<Mutex<Child>>,
    url: String,
    agent: ureq::Agent,
    /// llama.cpp's own output.
    pub(crate) server_log: PathBuf,
    pub(crate) log: crate::style::Log,
    /// Where the model's layers are ([`placement`]); `None` on the CPU.
    pub placement: Option<String>,
    /// Removed with the server, after the process is killed (fields drop
    /// after `Drop::drop`).
    _running: Running,
}

impl Server {
    /// Start the server and wait until the model is loaded, run as `mode`
    /// (on a GPU mode without a GPU, llama.cpp uses the CPU). Both downloads
    /// must be in the cache. What happens goes to `log`.
    pub fn start(mode: Mode, log: &crate::style::Log) -> Result<Server, String> {
        Self::start_with(mode, log, |_| {})
    }

    /// [`Server::start`], handing the process to `spawned` as soon as it
    /// exists, so that it can be killed while the model loads. The process
    /// dies with hanstat even if hanstat is killed ([`crate::child_guard`]).
    pub fn start_with(
        mode: Mode,
        log: &crate::style::Log,
        spawned: impl FnOnce(&Arc<Mutex<Child>>),
    ) -> Result<Server, String> {
        let name = LLAMA_SERVER.ok_or("llama.cpp has no build for this platform")?;
        let exe = LLAMA_CPP.dir().join(name);
        let model = STYLE_LLM.dir().join(STYLE_LLM.files[0].name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| format!("Cannot make {} executable: {e}", exe.display()))?;
        }
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("No free local port: {e}"))?
            .port();
        let log_path = models::cache_root().join("llama-server.log");
        if let Some(d) = log_path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let out = std::fs::File::create(&log_path)
            .map_err(|e| format!("Cannot create {}: {e}", log_path.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(&exe);
        cmd.current_dir(LLAMA_CPP.dir())
            .arg("--model")
            .arg(&model)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            // A style sample is about 2,600 tokens and instructions 600; 8192
            // serves both style rating and reader translation on one server.
            .args(["--ctx-size", "8192", "--parallel", "1", "--no-ui"])
            .args(BASE_ARGS)
            .args(match mode {
                // As many layers as fit the card's free memory, leaving
                // GPU_MARGIN_MIB for hanstat's own window and the desktop;
                // the rest run on the CPU.
                Mode::Gpu | Mode::GpuNoCoopmat => &GPU_ARGS[..],
                Mode::GpuNoFlashAttn => &GPU_NO_FA_ARGS[..],
                Mode::Cpu => &["--n-gpu-layers", "0", "--device", "none"][..],
            })
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        if matches!(mode, Mode::GpuNoCoopmat | Mode::GpuNoFlashAttn) {
            cmd.env("GGML_VK_DISABLE_COOPMAT", "1");
        }
        log.line(format!("Starting llama.cpp {}: {cmd:?}", mode.describe()));
        let running = Running::mark();
        let child = crate::child_guard::spawn(&mut cmd, |w| log.line(w))
            .map_err(|e| format!("Cannot start {}: {e}", exe.display()))?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(600)))
            // Read the body of an error answer: it says what went wrong.
            .http_status_as_error(false)
            .build()
            .into();
        let child = Arc::new(Mutex::new(child));
        spawned(&child);
        let mut s = Server {
            child,
            url: format!("http://127.0.0.1:{port}"),
            agent,
            server_log: log_path,
            log: log.clone(),
            placement: None,
            _running: running,
        };
        let t = Instant::now();
        match s.wait_ready(Duration::from_secs(600)) {
            Ok(()) => {
                let text = std::fs::read(&s.server_log)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                s.placement = placement(&text);
                log.line(format!(
                    "llama.cpp loaded the model in {:.1} s ({})",
                    t.elapsed().as_secs_f64(),
                    s.placement.as_deref().unwrap_or("on the CPU")
                ));
                Ok(s)
            }
            Err(e) => {
                log.line(format!(
                    "llama.cpp failed: {}\nIts output ({}) ends:\n{}",
                    e.lines().next().unwrap_or(""),
                    s.server_log.display(),
                    s.log_lines(80)
                ));
                Err(e)
            }
        }
    }

    pub(crate) fn alive(&self) -> bool {
        matches!(self.child.lock().unwrap().try_wait(), Ok(None))
    }

    /// The end of the server's log, for error messages.
    fn log_tail(&self) -> String {
        self.log_lines(6)
    }

    /// The last `n` lines of the server's log that are not empty.
    pub(crate) fn log_lines(&self, n: usize) -> String {
        let text = std::fs::read(&self.server_log)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(n)..].join("\n")
    }

    /// How the server's process ended, if it does within `limit`. A crash
    /// closes the connection before the process is gone, so a failed
    /// request waits a moment before deciding the server is still alive.
    pub(crate) fn exited_within(&self, limit: Duration) -> Option<String> {
        let t = Instant::now();
        loop {
            match self.child.lock().unwrap().try_wait() {
                Ok(Some(st)) => return Some(describe_exit(st)),
                Err(e) => return Some(e.to_string()),
                Ok(None) => {}
            }
            if t.elapsed() >= limit {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn wait_ready(&mut self, limit: Duration) -> Result<(), String> {
        let t = Instant::now();
        loop {
            if let Ok(Some(st)) = self.child.lock().unwrap().try_wait() {
                return Err(format!("llama.cpp stopped ({st}):\n{}", self.log_tail()));
            }
            // 503 while the model loads.
            if self
                .agent
                .get(format!("{}/health", self.url))
                .call()
                .is_ok_and(|r| r.status().is_success())
            {
                return Ok(());
            }
            if t.elapsed() > limit {
                return Err(format!(
                    "llama.cpp did not load the model in time:\n{}",
                    self.log_tail()
                ));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Send a non-streaming `/v1/chat/completions` JSON request and parse the JSON response.
    pub(crate) fn chat_json(&self, req: &serde_json::Value) -> Result<serde_json::Value, String> {
        let body = serde_json::to_vec(req).unwrap();
        let (status, text) = self
            .agent
            .post(format!("{}/v1/chat/completions", self.url))
            .header("Content-Type", "application/json")
            .send(&body[..])
            .and_then(|mut r| Ok((r.status(), r.body_mut().read_to_string()?)))
            .map_err(|e| format!("llama.cpp: {e}"))?;
        if !status.is_success() {
            return Err(format!(
                "llama.cpp answered with HTTP {status}: {}",
                tail_chars(text.trim(), 2000)
            ));
        }
        serde_json::from_str(&text).map_err(|e| {
            format!(
                "llama.cpp's answer is not JSON ({e}): {}",
                tail_chars(&text, 2000)
            )
        })
    }

    /// Send a streaming `/v1/chat/completions` request (`"stream": true`),
    /// calling `on_delta` with each content piece and stopping early if
    /// `cancel` becomes true. Returns the full accumulated text.
    pub fn chat_stream(
        &self,
        req: &serde_json::Value,
        cancel: &AtomicBool,
        mut on_delta: impl FnMut(&str),
    ) -> Result<String, String> {
        let body = serde_json::to_vec(req).unwrap();
        let mut resp = self
            .agent
            .post(format!("{}/v1/chat/completions", self.url))
            .header("Content-Type", "application/json")
            .send(&body[..])
            .map_err(|e| format!("llama.cpp: {e}"))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.body_mut().read_to_string().unwrap_or_default();
            return Err(format!(
                "llama.cpp answered with HTTP {status}: {}",
                tail_chars(text.trim(), 2000)
            ));
        }
        let mut reader = BufReader::new(resp.body_mut().as_reader());
        let mut line = String::new();
        let mut full = String::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(full);
            }
            line.clear();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| format!("llama.cpp stream interrupted: {e}"))?;
            if n == 0 {
                break;
            }
            match parse_sse_line(&line) {
                SseEvent::Done => break,
                SseEvent::Delta(piece) => {
                    full.push_str(&piece);
                    on_delta(&piece);
                }
                SseEvent::Ignore => {}
            }
        }
        Ok(full)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let mut c = self.child.lock().unwrap();
        let _ = c.kill();
        let _ = c.wait();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SseEvent {
    Delta(String),
    Done,
    Ignore,
}

fn parse_sse_line(line: &str) -> SseEvent {
    let trimmed = line.trim();
    let Some(data) = trimmed.strip_prefix("data:") else {
        return SseEvent::Ignore;
    };
    let data = data.trim();
    if data == "[DONE]" {
        return SseEvent::Done;
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else {
        return SseEvent::Ignore;
    };
    if let Some(s) = v["choices"][0]["delta"]["content"].as_str()
        && !s.is_empty()
    {
        return SseEvent::Delta(s.to_owned());
    }
    SseEvent::Ignore
}

// ---------------------------------------------------------------------------
// Process-wide shared `llama-server` pool.

struct ManagedServer {
    server: Server,
    on_gpu: bool,
    cpu_reason: CpuReason,
    mode_used: Mode,
}

struct Slot {
    server: Option<ManagedServer>,
    /// A caller currently owns the server (running a request or starting it).
    busy: bool,
    /// When the last request finished (for idle auto-unload).
    last_used: Option<Instant>,
    /// Saved/current preferred mode (`Mode::load()`).
    mode: Mode,
    /// `release_gpu()` was called while `busy`: unload GPU server on release.
    release_gpu_pending: bool,
    /// True once the idle reaper thread has been spawned.
    reaper_started: bool,
    /// True once `--list-devices` has been logged.
    devices_listed: bool,
}

struct Pool {
    slot: Mutex<Slot>,
    ready: Condvar,
    /// Interactive callers (reader translation) waiting for the slot.
    interactive_waiters: AtomicUsize,
    /// Currently spawned child process, so shutdown can kill it while loading.
    active_child: Mutex<Option<Arc<Mutex<Child>>>>,
}

static POOL: OnceLock<Pool> = OnceLock::new();

fn pool() -> &'static Pool {
    POOL.get_or_init(|| Pool {
        slot: Mutex::new(Slot {
            server: None,
            busy: false,
            last_used: None,
            mode: Mode::load(),
            release_gpu_pending: false,
            reaper_started: false,
            devices_listed: false,
        }),
        ready: Condvar::new(),
        interactive_waiters: AtomicUsize::new(0),
        active_child: Mutex::new(None),
    })
}

fn ensure_reaper(p: &'static Pool, st: &mut Slot) {
    if st.reaper_started {
        return;
    }
    st.reaper_started = true;
    let _ = std::thread::Builder::new()
        .name("llm-idle-reaper".into())
        .spawn(move || {
            let mut st = p.slot.lock().unwrap();
            loop {
                if st.busy || st.server.is_none() {
                    st = p.ready.wait(st).unwrap();
                    continue;
                }
                let elapsed = st.last_used.map_or(Duration::ZERO, |t| t.elapsed());
                if elapsed >= IDLE {
                    let dropped = st.server.take();
                    st.last_used = None;
                    LLM_GPU_VRAM.store(0, Ordering::Relaxed);
                    *p.active_child.lock().unwrap() = None;
                    drop(st);
                    drop(dropped);
                    st = p.slot.lock().unwrap();
                    continue;
                }
                let wait = IDLE - elapsed;
                let (g, _) = p.ready.wait_timeout(st, wait).unwrap();
                st = g;
            }
        });
}

/// Whether an interactive caller (reader translation) is waiting for the server.
/// Background callers (style rating) can yield between calls when true.
pub fn has_interactive_waiter() -> bool {
    pool().interactive_waiters.load(Ordering::Acquire) > 0
}

/// The saved/current preferred [`Mode`] of the shared pool.
pub fn current_mode() -> Mode {
    pool().slot.lock().unwrap().mode
}

/// Reset the shared pool's preferred mode from disk (`Mode::load()`).
pub fn reload_mode() -> Mode {
    let m = Mode::load();
    pool().slot.lock().unwrap().mode = m;
    m
}

/// Release GPU memory held by the shared `llama-server` (if it is running on
/// the GPU). Called by local TTS before starting on a GPU that cannot hold
/// both models at once.
///
/// If a request is currently running on the server, waits for that single
/// request to finish and then stops the GPU server before returning.
pub fn release_gpu() {
    let p = pool();
    let mut st = p.slot.lock().unwrap();
    loop {
        if !st.busy {
            if st.server.as_ref().is_some_and(|s| s.on_gpu) {
                let dropped = st.server.take();
                st.last_used = None;
                LLM_GPU_VRAM.store(0, Ordering::Relaxed);
                *p.active_child.lock().unwrap() = None;
                st.release_gpu_pending = false;
                drop(st);
                drop(dropped);
                p.ready.notify_all();
                return;
            }
            st.release_gpu_pending = false;
            return;
        }
        st.release_gpu_pending = true;
        st = p.ready.wait(st).unwrap();
    }
}

/// Stop the shared `llama-server` if it is currently idle (not in use).
pub fn unload_if_idle() {
    let p = pool();
    let mut st = p.slot.lock().unwrap();
    if !st.busy && st.server.is_some() {
        let dropped = st.server.take();
        st.last_used = None;
        LLM_GPU_VRAM.store(0, Ordering::Relaxed);
        *p.active_child.lock().unwrap() = None;
        drop(st);
        drop(dropped);
        p.ready.notify_all();
    }
}

/// Shut down the shared `llama-server` cleanly when the app exits so its
/// process and `style-running` marker are removed.
pub fn shutdown() {
    let Some(p) = POOL.get() else { return };
    kill_active_child();
    let mut st = p.slot.lock().unwrap();
    let dropped = st.server.take();
    st.last_used = None;
    LLM_GPU_VRAM.store(0, Ordering::Relaxed);
    *p.active_child.lock().unwrap() = None;
    drop(st);
    drop(dropped);
    let _ = std::fs::remove_file(Running::path());
    p.ready.notify_all();
}

/// Kill any currently running `llama-server` process (used when the style
/// rater is stopped/dropped and no interactive translation is using it).
pub(crate) fn kill_active_child() {
    if let Some(c) = pool().active_child.lock().unwrap().as_ref() {
        let _ = c.lock().unwrap().kill();
    }
}

/// Information about the server running a request.
#[derive(Clone, Debug)]
pub struct RunInfo {
    pub placement: Option<String>,
    pub mode: Mode,
    pub cpu_reason: CpuReason,
}

/// Outcome of acquiring and running a closure against the shared `llama-server`.
pub(crate) enum PoolCall<T> {
    /// Closure succeeded.
    Ok(T, RunInfo),
    /// Closure returned an application error (the server itself stayed alive).
    AppErr(String),
    /// Not enough free memory to start right now (caller may wait or display).
    InsufficientMemory(String),
    /// Server failed to start or crashed even after exhausting fallback modes.
    ServerFailed(String),
    /// Cancelled before or during startup/wait.
    Cancelled,
}

/// Execute `f` on the single process-wide `llama-server`, starting it if
/// needed and reusing it if already running.
///
/// - `interactive`: true for reader translation (higher priority), false for
///   background style rating.
/// - `cancel`: checked while waiting for the slot or starting.
/// - `on_starting`: called right before loading a cold model (not called when
///   reusing a warm server).
/// - `on_ready`: called once the server is ready, with its [`RunInfo`].
/// - `log`: optional log sink (style rater passes its `style.log`, translation
///   passes `Log::default()`).
pub(crate) fn with_shared_server<T>(
    interactive: bool,
    cancel: &AtomicBool,
    log: &crate::style::Log,
    on_starting: impl Fn(),
    on_ready: impl Fn(&RunInfo),
    mut f: impl FnMut(&Server) -> Result<T, String>,
) -> PoolCall<T> {
    let p = pool();
    if interactive {
        p.interactive_waiters.fetch_add(1, Ordering::AcqRel);
    }

    // Acquire exclusive slot, letting interactive callers jump ahead of background ones.
    let managed: Option<ManagedServer>;
    let preferred: Mode;
    let list_devices_now: bool;
    {
        let mut st = p.slot.lock().unwrap();
        loop {
            if cancel.load(Ordering::Relaxed) {
                if interactive {
                    p.interactive_waiters.fetch_sub(1, Ordering::AcqRel);
                    p.ready.notify_all();
                }
                return PoolCall::Cancelled;
            }
            let yield_to_interactive =
                !interactive && p.interactive_waiters.load(Ordering::Acquire) > 0;
            if !st.busy && !yield_to_interactive {
                st.busy = true;
                if interactive {
                    p.interactive_waiters.fetch_sub(1, Ordering::AcqRel);
                }
                ensure_reaper(p, &mut st);
                managed = st.server.take();
                preferred = st.mode;
                list_devices_now = !st.devices_listed;
                if list_devices_now {
                    st.devices_listed = true;
                }
                break;
            }
            let (g, _) = p
                .ready
                .wait_timeout(st, Duration::from_millis(100))
                .unwrap();
            st = g;
        }
    }

    // Guard ensures `busy` is always cleared and any surviving server is returned to the pool.
    struct Lease<'a> {
        p: &'a Pool,
        managed: Option<ManagedServer>,
        preferred: Mode,
    }
    impl Drop for Lease<'_> {
        fn drop(&mut self) {
            let mut st = self.p.slot.lock().unwrap();
            st.mode = self.preferred;
            if let Some(m) = self.managed.take() {
                if m.on_gpu && st.release_gpu_pending {
                    // TTS asked us to free VRAM while this request was in flight.
                    LLM_GPU_VRAM.store(0, Ordering::Relaxed);
                    *self.p.active_child.lock().unwrap() = None;
                    st.release_gpu_pending = false;
                    st.busy = false;
                    drop(st);
                    drop(m);
                    self.p.ready.notify_all();
                    return;
                }
                LLM_GPU_VRAM.store(
                    if m.on_gpu { GPU_VRAM_ESTIMATE } else { 0 },
                    Ordering::Relaxed,
                );
                st.server = Some(m);
                st.last_used = Some(Instant::now());
            } else {
                LLM_GPU_VRAM.store(0, Ordering::Relaxed);
                *self.p.active_child.lock().unwrap() = None;
                st.last_used = None;
            }
            st.release_gpu_pending = false;
            st.busy = false;
            drop(st);
            self.p.ready.notify_all();
        }
    }

    let mut lease = Lease {
        p,
        managed,
        preferred,
    };

    if list_devices_now {
        log.line(format!("llama.cpp --list-devices:\n{}", list_devices()));
    }

    loop {
        if cancel.load(Ordering::Relaxed) {
            return PoolCall::Cancelled;
        }

        // Drop a dead server, one that is pushing commit too low, or a GPU server
        // when TTS now needs the card, or a TTS-forced CPU server now that TTS is gone.
        if let Some(m) = &lease.managed {
            let dead = !m.server.alive();
            let low_commit = free_memory().is_some_and(|f| f.commit < LOW_COMMIT);
            let ext = external_vram();
            let gpu_now_tight =
                m.on_gpu && ext > 0 && gpu::gpu().is_some_and(|g| !fits_gpu_alongside(g, ext));
            let can_upgrade_to_gpu = !m.on_gpu
                && m.cpu_reason == CpuReason::GpuBusyWithTts
                && ext == 0
                && lease.preferred != Mode::Cpu;
            if dead || low_commit || gpu_now_tight || can_upgrade_to_gpu {
                if low_commit {
                    log.line("Low free memory: stopping llama.cpp before next request");
                } else if gpu_now_tight {
                    log.line("Local voice is using the GPU: moving llama.cpp off the GPU");
                }
                lease.managed = None;
                LLM_GPU_VRAM.store(0, Ordering::Relaxed);
                *p.active_child.lock().unwrap() = None;
            }
        }

        // Start a server if none is running.
        if lease.managed.is_none() {
            let ext = external_vram();
            let gpu = gpu::gpu();
            let mem = free_memory();
            let (launch_mode, mut cpu_reason) = effective_mode(lease.preferred, ext, gpu, mem);

            if let Some(why) = mem.and_then(|f| f.short_for(launch_mode)) {
                return PoolCall::InsufficientMemory(why);
            }

            on_starting();
            let spawned = |c: &Arc<Mutex<Child>>| {
                *p.active_child.lock().unwrap() = Some(c.clone());
                if cancel.load(Ordering::Relaxed) {
                    let _ = c.lock().unwrap().kill();
                }
            };

            let mut used_mode = launch_mode;
            let started = Server::start_with(launch_mode, log, spawned).or_else(|gpu_err| {
                if launch_mode == Mode::Cpu || cancel.load(Ordering::Relaxed) {
                    return Err(gpu_err);
                }
                log.line("Trying again on the CPU only");
                // Re-check CPU memory before falling back.
                if let Some(why) = free_memory().and_then(|f| f.short_for(Mode::Cpu)) {
                    return Err(format!("{gpu_err}\n\nCannot fall back to CPU: {why}"));
                }
                let s = Server::start_with(Mode::Cpu, log, spawned)
                    .map_err(|cpu_err| format!("{gpu_err}\n\nOn the CPU only: {cpu_err}"))?;
                used_mode = Mode::Cpu;
                cpu_reason = CpuReason::GpuFallback;
                Ok(s)
            });

            if cancel.load(Ordering::Relaxed) {
                return PoolCall::Cancelled;
            }

            match started {
                Ok(server) => {
                    let on_gpu = server.placement.is_some();
                    LLM_GPU_VRAM.store(
                        if on_gpu { GPU_VRAM_ESTIMATE } else { 0 },
                        Ordering::Relaxed,
                    );
                    lease.managed = Some(ManagedServer {
                        server,
                        on_gpu,
                        cpu_reason,
                        mode_used: used_mode,
                    });
                }
                Err(e) => {
                    *p.active_child.lock().unwrap() = None;
                    return PoolCall::ServerFailed(e);
                }
            }
        }

        let m = lease.managed.as_ref().unwrap();
        let info = RunInfo {
            placement: m.server.placement.clone(),
            mode: m.mode_used,
            cpu_reason: m.cpu_reason,
        };
        on_ready(&info);

        let res = f(&m.server);

        if cancel.load(Ordering::Relaxed) {
            // If we broke out of an SSE stream mid-response, make sure server is still alive.
            if !m.server.alive() {
                lease.managed = None;
            }
            return PoolCall::Cancelled;
        }

        match res {
            Ok(val) => return PoolCall::Ok(val, info),
            Err(err) => {
                let exit = m.server.exited_within(Duration::from_secs(3));
                let Some(how) = exit else {
                    return PoolCall::AppErr(err);
                };
                log.line(format!(
                    "llama.cpp stopped ({how}); its output ({}) ends:\n{}",
                    m.server.server_log.display(),
                    m.server.log_lines(80)
                ));
                let crashed_mode = m.mode_used;
                lease.managed = None;
                LLM_GPU_VRAM.store(0, Ordering::Relaxed);
                *p.active_child.lock().unwrap() = None;

                // Try the next safer mode (persisting it when it came from preferred).
                match crashed_mode.next() {
                    Some(next) => {
                        if crashed_mode == lease.preferred {
                            lease.preferred = next;
                            if let Err(e) = next.save() {
                                log.line(e);
                            }
                        }
                        log.line(format!(
                            "llama.cpp crashed {}: retrying {}",
                            crashed_mode.describe(),
                            next.describe()
                        ));
                        continue;
                    }
                    None => {
                        return PoolCall::ServerFailed(format!(
                            "llama.cpp crashed ({how}) with every setting tried, on the GPU and on the CPU."
                        ));
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Sentence / selection translation prompt & helper.

const TRANSLATE_SYSTEM: &str = "Translate the given Chinese text into clear, faithful English for a language learner. Stay close to the original wording and structure rather than paraphrasing freely, while still reading naturally. Do not add or omit meaning. If preceding context is given, use it only to resolve pronouns, names, and tone—translate ONLY the target text. Output only the English translation.";

/// Build the `/v1/chat/completions` JSON request for translating `target`
/// (with optional preceding context from the same chapter).
pub fn translation_request(target: &str, context: Option<&str>, stream: bool) -> serde_json::Value {
    let user = match context.map(str::trim).filter(|c| !c.is_empty()) {
        Some(ctx) => {
            format!("Preceding context (do not translate):\n{ctx}\n\nTarget text:\n{target}")
        }
        None => target.to_owned(),
    };
    // Generous token ceiling: ~3 English tokens per Chinese character, clamped.
    let chars = target.chars().count();
    let max_tokens = (chars * 4).clamp(256, 2048);
    serde_json::json!({
        "messages": [
            {"role": "system", "content": TRANSLATE_SYSTEM},
            {"role": "user", "content": user},
        ],
        "temperature": 0,
        "max_tokens": max_tokens,
        "stream": stream,
        "chat_template_kwargs": {"enable_thinking": false},
    })
}

/// Progress updates sent while translating a sentence or selection.
#[derive(Clone, Debug)]
pub enum TranslateEvent {
    /// Loading `llama-server` from disk into memory.
    Starting,
    /// Server is ready; includes GPU/CPU placement info.
    Ready(RunInfo),
    /// A streamed piece of the English translation.
    Delta(String),
}

/// Translate Chinese `target` text into English using the shared `llama-server`,
/// streaming pieces to `on_event`. Both `LLAMA_CPP` and `STYLE_LLM` must already
/// be downloaded.
pub fn translate_stream(
    target: &str,
    context: Option<&str>,
    cancel: &AtomicBool,
    on_event: impl Fn(TranslateEvent),
) -> Result<(String, RunInfo), String> {
    if !supported() {
        return Err("Local translation is not available on this platform.".into());
    }
    let req = translation_request(target, context, true);
    let log = crate::style::Log::default();
    match with_shared_server(
        true,
        cancel,
        &log,
        || on_event(TranslateEvent::Starting),
        |info| on_event(TranslateEvent::Ready(info.clone())),
        |srv| {
            srv.chat_stream(&req, cancel, |piece| {
                on_event(TranslateEvent::Delta(piece.to_owned()));
            })
        },
    ) {
        PoolCall::Ok(text, info) => Ok((text.trim().to_owned(), info)),
        PoolCall::AppErr(e) | PoolCall::ServerFailed(e) => Err(e),
        PoolCall::InsufficientMemory(why) => Err(format!(
            "Not enough free memory to load the local model ({why}). Close other programs and try again."
        )),
        PoolCall::Cancelled => Err(String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gb(x: f64) -> u64 {
        (x * (1u64 << 30) as f64) as u64
    }

    #[test]
    fn gpu_sharing_protects_weak_gpus() {
        let tts_1 = 3700 * (1u64 << 20); // ~3.61 GiB
        let tts_4 = tts_1 + 3 * 896 * (1u64 << 20); // ~6.24 GiB
        let plenty_ram = Some(FreeMemory {
            physical: gb(16.0),
            commit: gb(20.0),
        });

        let card_4 = Gpu {
            name: "GTX 1650".into(),
            memory: gb(4.0),
            integrated: false,
        };
        let card_8 = Gpu {
            name: "RTX 3070".into(),
            memory: gb(8.0),
            integrated: false,
        };
        let card_12 = Gpu {
            name: "RTX 5070".into(),
            memory: gb(12.0),
            integrated: false,
        };

        // Without TTS, even a 4 GB card uses GPU (llama.cpp --fit handles partial offload).
        assert_eq!(
            effective_mode(Mode::Gpu, 0, Some(&card_4), plenty_ram),
            (Mode::Gpu, CpuReason::None)
        );
        // With TTS active, 4 GB and 8 GB cards force CPU so TTS doesn't OOM.
        assert_eq!(
            effective_mode(Mode::Gpu, tts_1, Some(&card_4), plenty_ram),
            (Mode::Cpu, CpuReason::GpuBusyWithTts)
        );
        assert_eq!(
            effective_mode(Mode::Gpu, tts_1, Some(&card_8), plenty_ram),
            (Mode::Cpu, CpuReason::GpuBusyWithTts)
        );
        // On a 12 GB card, both fit alongside desktop margin.
        assert_eq!(
            effective_mode(Mode::Gpu, tts_1, Some(&card_12), plenty_ram),
            (Mode::Gpu, CpuReason::None)
        );
        assert_eq!(
            effective_mode(Mode::Gpu, tts_4, Some(&card_12), plenty_ram),
            (Mode::Gpu, CpuReason::None)
        );
    }

    #[test]
    fn tight_commit_falls_back_to_cpu_mode() {
        let card_12 = Gpu {
            name: "RTX 5070".into(),
            memory: gb(12.0),
            integrated: false,
        };
        let tight = Some(FreeMemory {
            physical: gb(4.0),
            commit: gb(3.8), // below 4.5 GiB GPU need, above 3.0 GiB CPU need
        });
        assert_eq!(
            effective_mode(Mode::Gpu, 0, Some(&card_12), tight),
            (Mode::Cpu, CpuReason::LowMemory)
        );
    }

    #[test]
    fn placement_from_the_server_log() {
        let full = "0.00.624 I llama_prepare_model_devices: using device Vulkan0 (NVIDIA GeForce RTX 5070) (0000:08:00.0) - 11172 MiB free\n\
                    0.00.994 I load_tensors: offloaded 33/33 layers to GPU\n";
        assert_eq!(
            placement(full).as_deref(),
            Some("33 of 33 layers on NVIDIA GeForce RTX 5070")
        );
        let split = "I llama_prepare_model_devices: using device Vulkan0 (AMD Radeon(TM) Graphics) - 2900 MiB free\n\
                     I load_tensors: offloaded 12/33 layers to GPU\n";
        assert_eq!(
            placement(split).as_deref(),
            Some("12 of 33 layers on AMD Radeon(TM) Graphics")
        );
        assert_eq!(
            placement("I load_tensors: offloaded 7/33 layers to GPU\n").as_deref(),
            Some("7 of 33 layers on the GPU")
        );
        assert_eq!(
            placement("I load_tensors: offloaded 0/33 layers to GPU\n"),
            None
        );
        assert_eq!(placement("I load_tensors: loading model tensors\n"), None);
    }

    #[test]
    fn left_over_mark_is_taken_once() {
        let dir = std::env::temp_dir().join(format!("hanstat-style-mark-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("style-running");
        assert!(!Running::left_over(&p));
        drop(Running(p.clone()));
        std::fs::write(&p, "1\n").unwrap();
        assert!(Running::left_over(&p));
        assert!(!Running::left_over(&p));
        let r = Running(p.clone());
        std::fs::write(&p, "1\n").unwrap();
        drop(r);
        assert!(!p.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_gate() {
        let gb_dec = |x: f64| (x * 1e9) as u64;
        let plenty = FreeMemory {
            physical: gb_dec(8.0),
            commit: gb_dec(10.0),
        };
        assert_eq!(plenty.short_for(Mode::Gpu), None);
        let low_commit = FreeMemory {
            physical: gb_dec(8.0),
            commit: gb_dec(4.0),
        };
        assert!(
            low_commit
                .short_for(Mode::Gpu)
                .unwrap()
                .contains("4.0 GB of memory free")
        );
        assert_eq!(low_commit.short_for(Mode::Cpu), None);
        let low_ram = FreeMemory {
            physical: gb_dec(2.0),
            commit: gb_dec(10.0),
        };
        assert!(
            low_ram
                .short_for(Mode::Cpu)
                .unwrap()
                .contains("of RAM available")
        );
        #[cfg(any(windows, target_os = "linux"))]
        {
            let f = free_memory().expect("the system's free memory");
            assert!(f.physical > 0 && f.commit >= f.physical / 4, "{f:?}");
        }
    }

    #[test]
    fn sse_delta_parsing() {
        assert_eq!(
            parse_sse_line("data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n"),
            SseEvent::Delta("Hello".into())
        );
        assert_eq!(parse_sse_line("data: [DONE]\n"), SseEvent::Done);
        assert_eq!(
            parse_sse_line("data: {\"choices\":[{\"delta\":{}}]}\n"),
            SseEvent::Ignore
        );
        assert_eq!(parse_sse_line("\n"), SseEvent::Ignore);
    }

    #[test]
    fn translation_request_formats_context_cleanly() {
        let bare = translation_request("你好。", None, true);
        assert_eq!(bare["messages"][1]["content"], "你好。");
        assert_eq!(bare["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(bare["stream"], true);

        let with_ctx = translation_request("她笑了。", Some("林小雨看着他。"), false);
        let user = with_ctx["messages"][1]["content"].as_str().unwrap();
        assert!(user.contains("Preceding context (do not translate):\n林小雨看着他。"));
        assert!(user.contains("Target text:\n她笑了。"));
    }
}
