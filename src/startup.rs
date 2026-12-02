//! Startup resilience, crash logging, native Windows error dialogs, and
//! system/graphics diagnostics for the Settings window.

use eframe::egui;
use eframe::egui_wgpu::{SurfaceConfig, WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu;
use std::cell::{Cell, RefCell};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Maximum size of `crash.log` before older entries are trimmed on append.
const MAX_CRASH_LOG_BYTES: u64 = 256 * 1024;
/// How much of the tail to keep when trimming an oversized `crash.log`.
const TRIM_CRASH_LOG_BYTES: usize = 128 * 1024;
/// Maximum character length of the error body shown in a native dialog.
const MAX_DIALOG_ERROR_CHARS: usize = 1200;

thread_local! {
    /// Suppresses immediate crash-log writes while probing fallback graphics
    /// backends before the app has started; the panic details are still
    /// captured in [`LAST_PANIC`] so the attempt failure can be recorded.
    static SUPPRESS_PANIC_LOG: Cell<bool> = const { Cell::new(false) };
    static LAST_PANIC: RefCell<Option<PanicReport>> = const { RefCell::new(None) };
}

static CRASH_LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static PANIC_HOOK_GUARD: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug)]
struct PanicReport {
    thread: String,
    location: Option<String>,
    message: String,
    backtrace: String,
    logged: bool,
}

impl PanicReport {
    fn summary(&self) -> String {
        match &self.location {
            Some(loc) => format!("{} (at {loc})", self.message),
            None => self.message.clone(),
        }
    }

    fn detail_body(&self) -> String {
        let mut out = format!("Thread: {}\n", self.thread);
        if let Some(loc) = &self.location {
            out.push_str("Location: ");
            out.push_str(loc);
            out.push('\n');
        }
        out.push_str("Message: ");
        out.push_str(&self.message);
        if !self.backtrace.trim().is_empty() {
            out.push_str("\n\nBacktrace:\n");
            out.push_str(&self.backtrace);
        }
        out
    }
}

/// Graphics and runtime information collected at startup and shown at the
/// bottom of the Settings window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GraphicsInfo {
    pub backend: String,
    pub adapter: String,
    pub device_type: String,
    pub driver: String,
    /// Name of the fallback mode if the default graphics setup failed.
    pub fallback: Option<String>,
    /// Failure messages from earlier attempts when a fallback succeeded.
    pub prior_failures: Vec<String>,
    /// The running attempt waits for vsync ([`GpuAttempt::vsync`]).
    pub vsync: bool,
}

impl GraphicsInfo {
    pub(crate) fn from_adapter_info(
        info: &wgpu::AdapterInfo,
        fallback: Option<String>,
        prior_failures: Vec<String>,
        vsync: bool,
    ) -> Self {
        Self {
            backend: backend_label(info.backend).to_owned(),
            adapter: info.name.clone(),
            device_type: device_type_label(info.device_type).to_owned(),
            driver: format_driver(&info.driver, &info.driver_info),
            fallback,
            prior_failures,
            vsync,
        }
    }

    /// Plain-text summary suitable for pasting into a bug report.
    pub(crate) fn summary(&self) -> String {
        let mut lines = vec![
            format!("夜读 {}", hanstat::update::version_string()),
            format!("System: {}", system_label()),
        ];
        if !self.backend.is_empty() {
            let backend = match &self.fallback {
                Some(fb) => format!("{} (fallback: {fb})", self.backend),
                None => self.backend.clone(),
            };
            lines.push(format!("Backend: {backend}"));
        }
        if !self.adapter.is_empty() {
            let gpu = if self.device_type.is_empty() {
                self.adapter.clone()
            } else {
                format!("{} ({})", self.adapter, self.device_type)
            };
            lines.push(format!("Graphics: {gpu}"));
        }
        if !self.driver.is_empty() {
            lines.push(format!("Driver: {}", self.driver));
        }
        if !self.backend.is_empty() {
            lines.push(format!("Vsync: {}", if self.vsync { "on" } else { "off" }));
        }
        if !self.prior_failures.is_empty() {
            lines.push(format!(
                "Earlier attempts failed: {}",
                self.prior_failures.join(" | ")
            ));
        }
        lines.join("\n")
    }
}

pub(crate) fn backend_label(backend: wgpu::Backend) -> &'static str {
    match backend {
        wgpu::Backend::Dx12 => "DirectX 12",
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Gl => "OpenGL",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::BrowserWebGpu => "WebGPU",
        wgpu::Backend::Noop => "Noop",
    }
}

pub(crate) fn device_type_label(kind: wgpu::DeviceType) -> &'static str {
    match kind {
        wgpu::DeviceType::DiscreteGpu => "discrete",
        wgpu::DeviceType::IntegratedGpu => "integrated",
        wgpu::DeviceType::VirtualGpu => "virtual",
        wgpu::DeviceType::Cpu => "software",
        wgpu::DeviceType::Other => "other",
    }
}

pub(crate) fn format_driver(driver: &str, info: &str) -> String {
    let driver = driver.trim();
    let info = info.trim();
    match (driver.is_empty(), info.is_empty()) {
        (true, true) => String::new(),
        (false, true) => driver.to_owned(),
        (true, false) => info.to_owned(),
        (false, false) => {
            if info.starts_with(driver) {
                info.to_owned()
            } else {
                format!("{driver} ({info})")
            }
        }
    }
}

pub(crate) fn system_label() -> String {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" if std::env::var_os("FLATPAK_ID").is_some() => "Linux (Flatpak)",
        "linux" => "Linux",
        other => other,
    };
    format!("{os} ({})", std::env::consts::ARCH)
}

/// Path to the crash log (`%LOCALAPPDATA%\hanstat\crash.log` on Windows).
pub(crate) fn crash_log_path() -> PathBuf {
    CRASH_LOG_PATH
        .get()
        .cloned()
        .unwrap_or_else(|| hanstat::models::app_dir().join("crash.log"))
}

/// Install the panic hook that writes fatal panics to `crash.log` (in
/// `app_dir`). Call once at the start of `main`.
pub(crate) fn install_panic_hook(app_dir: &Path) {
    let path = app_dir.join("crash.log");
    let _ = CRASH_LOG_PATH.set(path.clone());
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Guard against recursive panics inside the hook itself.
        if PANIC_HOOK_GUARD.swap(true, Ordering::SeqCst) {
            return;
        }
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let message = panic_payload_message(info.payload());
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let suppress = SUPPRESS_PANIC_LOG.with(Cell::get);
        let mut report = PanicReport {
            thread: thread.clone(),
            location,
            message,
            backtrace,
            logged: false,
        };
        if !suppress {
            prev(info);
            let _ = append_crash_log(
                &path,
                &format!("panic on thread {thread:?}"),
                &report.detail_body(),
            );
            report.logged = true;
        }
        LAST_PANIC.with(|slot| *slot.borrow_mut() = Some(report));
        PANIC_HOOK_GUARD.store(false, Ordering::SeqCst);
    }));
}

fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "Box<dyn Any>".to_owned()
    }
}

/// Append one timestamped entry to `path`, creating parent folders as needed
/// and trimming older content if the file exceeds [`MAX_CRASH_LOG_BYTES`].
pub(crate) fn append_crash_log(path: &Path, kind: &str, details: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    trim_log_if_large(path);
    let now = jiff::Zoned::now();
    let header = format!(
        "=== {} | 夜读 {} ({}) | {kind} ===\n",
        now.strftime("%Y-%m-%d %H:%M:%S %z"),
        hanstat::update::version_string(),
        system_label(),
    );
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(header.as_bytes())?;
    f.write_all(details.as_bytes())?;
    if !details.ends_with('\n') {
        f.write_all(b"\n")?;
    }
    f.write_all(b"\n")?;
    Ok(())
}

fn trim_log_if_large(path: &Path) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() <= MAX_CRASH_LOG_BYTES {
        return;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    if bytes.len() <= TRIM_CRASH_LOG_BYTES {
        return;
    }
    let mut start = bytes.len() - TRIM_CRASH_LOG_BYTES;
    // Align to the next newline so we don't split a UTF-8 character or line.
    if let Some(nl) = bytes[start..].iter().position(|&b| b == b'\n') {
        start += nl + 1;
    }
    let _ = std::fs::write(path, &bytes[start..]);
}

/// A graphics configuration to try during startup.
#[derive(Clone, Debug)]
pub(crate) struct GpuAttempt {
    /// `None` for the default configuration; `Some(...)` for a fallback.
    pub fallback_name: Option<&'static str>,
    pub backends: Option<wgpu::Backends>,
    pub power_preference: Option<wgpu::PowerPreference>,
    pub software_only: bool,
    pub vsync: bool,
    pub present_mode: wgpu::PresentMode,
    pub relaxed_limits: bool,
}

impl GpuAttempt {
    pub(crate) fn label(&self) -> &'static str {
        self.fallback_name.unwrap_or("default")
    }

    /// True when the swapchain uses non-blocking tear-free presentation
    /// (`Mailbox`) and the app paces animations/pointer motion to the display's
    /// refresh rate in software (Windows DX12 with vsync on).
    pub(crate) fn paces_frames(&self) -> bool {
        self.vsync && self.present_mode == wgpu::PresentMode::Mailbox
    }

    pub(crate) fn to_wgpu_configuration(&self) -> WgpuConfiguration {
        let surface = SurfaceConfig {
            present_mode: self.present_mode,
            // One queued frame, not HIGH_THROUGHPUT's two: with vsync each
            // queued frame waits a whole refresh, so two made input feel ~2
            // frames late. egui-wgpu still raises it to 2 while resizing.
            ..SurfaceConfig::LOW_LATENCY
        };
        let mut create_new = WgpuSetupCreateNew::without_display_handle();
        if let Some(backends) = self.backends {
            create_new.instance_descriptor.backends = backends;
        }
        if let Some(pref) = self.power_preference {
            create_new.power_preference = pref;
        }
        if self.software_only {
            create_new.native_adapter_selector = Some(Arc::new(select_software_adapter));
        }
        if self.relaxed_limits {
            create_new.device_descriptor = Arc::new(relaxed_device_descriptor);
        }
        WgpuConfiguration {
            surface,
            wgpu_setup: WgpuSetup::CreateNew(create_new),
            ..Default::default()
        }
    }
}

/// Ordered list of graphics configurations to try at startup.
///
/// If the user explicitly set `WGPU_BACKEND`, only the default attempt (which
/// honours that environment variable) is tried.
///
/// `vsync` (the Settings window's choice) applies to the default attempt;
/// fallbacks always wait for vsync.
///
/// On Windows, the default attempt uses DirectX 12 instead of wgpu's default
/// Vulkan pick: NVIDIA's Windows Vulkan driver layers `VkSwapchainKHR` onto an
/// internal DXGI swapchain that queues 3–4+ frames even with
/// `desired_maximum_frame_latency = 1`. With vsync on, DX12 uses tear-free
/// `PresentMode::Mailbox` (`Present(0, 0)`) paired with [`FramePacer`] so
/// scrolling stays under 1 frame of latency, dragging the window never blocks
/// `WM_MOVE`, and hover/scroll animations stay paced to the monitor's refresh
/// rate without coil whine.
pub(crate) fn gpu_attempts(has_backend_override: bool, vsync: bool) -> Vec<GpuAttempt> {
    if has_backend_override {
        return vec![GpuAttempt {
            fallback_name: None,
            backends: None,
            power_preference: None,
            software_only: false,
            vsync,
            present_mode: if vsync {
                wgpu::PresentMode::AutoVsync
            } else {
                wgpu::PresentMode::AutoNoVsync
            },
            relaxed_limits: false,
        }];
    }
    #[cfg(windows)]
    let default = GpuAttempt {
        fallback_name: None,
        backends: Some(wgpu::Backends::DX12),
        power_preference: None,
        software_only: false,
        vsync,
        present_mode: if vsync {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::AutoNoVsync
        },
        relaxed_limits: false,
    };
    #[cfg(not(windows))]
    let default = GpuAttempt {
        fallback_name: None,
        backends: None,
        power_preference: None,
        software_only: false,
        vsync,
        present_mode: if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        },
        relaxed_limits: false,
    };
    let mut attempts = vec![default];
    #[cfg(windows)]
    {
        // Fall back to low-power DirectX 12 with relaxed limits (handles
        // hybrid/discrete GPU issues), then Vulkan, OpenGL, and Windows'
        // built-in software renderer (WARP / Microsoft Basic Render Driver).
        attempts.push(GpuAttempt {
            fallback_name: Some("DirectX 12 (compatibility)"),
            backends: Some(wgpu::Backends::DX12),
            power_preference: Some(wgpu::PowerPreference::LowPower),
            software_only: false,
            vsync: true,
            present_mode: wgpu::PresentMode::AutoVsync,
            relaxed_limits: true,
        });
        attempts.push(GpuAttempt {
            fallback_name: Some("Vulkan"),
            backends: Some(wgpu::Backends::VULKAN),
            power_preference: Some(wgpu::PowerPreference::LowPower),
            software_only: false,
            vsync: true,
            present_mode: wgpu::PresentMode::AutoVsync,
            relaxed_limits: true,
        });
        attempts.push(GpuAttempt {
            fallback_name: Some("OpenGL"),
            backends: Some(wgpu::Backends::GL),
            power_preference: Some(wgpu::PowerPreference::LowPower),
            software_only: false,
            vsync: true,
            present_mode: wgpu::PresentMode::AutoVsync,
            relaxed_limits: true,
        });
        attempts.push(GpuAttempt {
            fallback_name: Some("Software renderer"),
            backends: Some(wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::GL),
            power_preference: Some(wgpu::PowerPreference::LowPower),
            software_only: true,
            vsync: true,
            present_mode: wgpu::PresentMode::AutoVsync,
            relaxed_limits: true,
        });
    }
    #[cfg(target_os = "linux")]
    {
        attempts.push(GpuAttempt {
            fallback_name: Some("OpenGL"),
            backends: Some(wgpu::Backends::GL),
            power_preference: Some(wgpu::PowerPreference::LowPower),
            software_only: false,
            vsync: true,
            present_mode: wgpu::PresentMode::AutoVsync,
            relaxed_limits: true,
        });
        attempts.push(GpuAttempt {
            fallback_name: Some("Software renderer"),
            backends: Some(wgpu::Backends::PRIMARY | wgpu::Backends::GL),
            power_preference: Some(wgpu::PowerPreference::LowPower),
            software_only: true,
            vsync: true,
            present_mode: wgpu::PresentMode::AutoVsync,
            relaxed_limits: true,
        });
    }
    #[cfg(target_os = "macos")]
    {
        attempts.push(GpuAttempt {
            fallback_name: Some("Metal (compatibility)"),
            backends: Some(wgpu::Backends::METAL),
            power_preference: Some(wgpu::PowerPreference::LowPower),
            software_only: false,
            vsync: true,
            present_mode: wgpu::PresentMode::AutoVsync,
            relaxed_limits: true,
        });
    }
    attempts
}

fn relaxed_device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let supported = adapter.limits();
    let mut limits = wgpu::Limits::downlevel_webgl2_defaults()
        .using_resolution(supported.clone())
        .using_alignment(supported.clone());
    limits.max_texture_dimension_2d = supported.max_texture_dimension_2d.min(8192);
    wgpu::DeviceDescriptor {
        label: Some("egui wgpu device"),
        required_limits: limits,
        ..Default::default()
    }
}

fn select_software_adapter(
    adapters: &[wgpu::Adapter],
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let compatible = |a: &&wgpu::Adapter| surface.is_none_or(|s| a.is_surface_supported(s));
    let cpu = |a: &&wgpu::Adapter| a.get_info().device_type == wgpu::DeviceType::Cpu;
    // Prefer DX12 software (Windows WARP) over Vulkan/GL software renderers.
    let picked = adapters
        .iter()
        .find(|a| compatible(a) && cpu(a) && a.get_info().backend == wgpu::Backend::Dx12)
        .or_else(|| adapters.iter().find(|a| compatible(a) && cpu(a)));
    if let Some(adapter) = picked {
        return Ok(adapter.clone());
    }
    let listed = if adapters.is_empty() {
        "none".to_owned()
    } else {
        adapters
            .iter()
            .map(|a| {
                let i = a.get_info();
                format!(
                    "{} ({}, {})",
                    i.name,
                    backend_label(i.backend),
                    device_type_label(i.device_type)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    Err(format!(
        "No compatible software graphics adapter found (available: {listed})"
    ))
}

/// Outcome of running the GUI with automatic graphics fallback.
pub(crate) enum RunOutcome {
    Ok,
    StartupError {
        error: eframe::Error,
        attempts: Vec<String>,
        graphics_related: bool,
    },
    Panic {
        summary: String,
        details: String,
        already_logged: bool,
    },
}

/// Run `eframe::run_native` across the configured graphics attempts, retrying
/// with fallback backends if graphics initialization fails before the app
/// creator runs.
pub(crate) fn run_with_fallback<F>(vsync: bool, run_attempt: F) -> RunOutcome
where
    F: FnMut(&GpuAttempt, &[String], Arc<AtomicBool>) -> eframe::Result,
{
    let attempts = gpu_attempts(std::env::var_os("WGPU_BACKEND").is_some(), vsync);
    run_with_attempts(&attempts, run_attempt)
}

fn run_with_attempts<F>(attempts: &[GpuAttempt], mut run_attempt: F) -> RunOutcome
where
    F: FnMut(&GpuAttempt, &[String], Arc<AtomicBool>) -> eframe::Result,
{
    let mut failures: Vec<String> = Vec::new();
    let mut last_err: Option<eframe::Error> = None;
    let total = attempts.len();

    for (idx, attempt) in attempts.iter().enumerate() {
        let has_more = idx + 1 < total;
        let app_started = Arc::new(AtomicBool::new(false));
        LAST_PANIC.with(|slot| *slot.borrow_mut() = None);
        SUPPRESS_PANIC_LOG.with(|flag| flag.set(has_more));

        let started_flag = Arc::clone(&app_started);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_attempt(attempt, &failures, started_flag)
        }));
        SUPPRESS_PANIC_LOG.with(|flag| flag.set(false));

        match outcome {
            Ok(Ok(())) => return RunOutcome::Ok,
            Ok(Err(err)) => {
                let is_wgpu = matches!(err, eframe::Error::Wgpu(_));
                failures.push(format!("{}: {err}", attempt.label()));
                if is_wgpu && has_more && !app_started.load(Ordering::SeqCst) {
                    last_err = Some(err);
                    continue;
                }
                return RunOutcome::StartupError {
                    error: err,
                    attempts: failures,
                    graphics_related: is_wgpu,
                };
            }
            Err(payload) => {
                let recorded = LAST_PANIC.with(|slot| slot.borrow_mut().take());
                let (summary, details, logged) = match recorded {
                    Some(r) => (r.summary(), r.detail_body(), r.logged),
                    None => {
                        let msg = panic_payload_message(payload.as_ref());
                        (msg.clone(), format!("Message: {msg}"), false)
                    }
                };
                if has_more && !app_started.load(Ordering::SeqCst) {
                    failures.push(format!("{}: panic: {summary}", attempt.label()));
                    continue;
                }
                return RunOutcome::Panic {
                    summary,
                    details,
                    already_logged: logged,
                };
            }
        }
    }

    // All attempts failed with pre-startup panics/errors.
    if let Some(error) = last_err {
        RunOutcome::StartupError {
            error,
            attempts: failures,
            graphics_related: true,
        }
    } else {
        let summary = failures
            .last()
            .cloned()
            .unwrap_or_else(|| "Graphics initialization failed.".to_owned());
        let details = failures.join("\n");
        RunOutcome::Panic {
            summary,
            details,
            already_logged: false,
        }
    }
}

/// Mark that graphics initialization succeeded and the app creator has started;
/// any subsequent panic should be logged normally instead of triggering a
/// graphics fallback retry.
pub(crate) fn mark_app_started(flag: &AtomicBool) {
    flag.store(true, Ordering::SeqCst);
    SUPPRESS_PANIC_LOG.with(|s| s.set(false));
}

/// Log and present a fatal startup error or panic to the user.
pub(crate) fn report_fatal(outcome: &RunOutcome) {
    let log_path = crash_log_path();
    match outcome {
        RunOutcome::Ok => {}
        RunOutcome::StartupError {
            error,
            attempts,
            graphics_related,
        } => {
            let log_body = if attempts.is_empty() {
                error.to_string()
            } else {
                attempts.join("\n")
            };
            let _ = append_crash_log(&log_path, "startup error", &log_body);
            eprintln!("夜读 could not start:\n{log_body}");
            let dialog = format_dialog_message(
                "夜读 could not start.",
                &log_body,
                *graphics_related,
                &log_path,
            );
            show_error_dialog("夜读", &dialog);
        }
        RunOutcome::Panic {
            summary,
            details,
            already_logged,
        } => {
            if !already_logged {
                let _ = append_crash_log(&log_path, "panic", details);
            }
            eprintln!("夜读 crashed: {summary}");
            let dialog = format_dialog_message(
                "夜读 ran into an unexpected error and had to close.",
                summary,
                false,
                &log_path,
            );
            show_error_dialog("夜读", &dialog);
        }
    }
}

pub(crate) fn format_dialog_message(
    lead: &str,
    error: &str,
    graphics_hint: bool,
    log_path: &Path,
) -> String {
    let mut out = String::from(lead);
    let trimmed = error.trim();
    if !trimmed.is_empty() {
        out.push_str("\n\n");
        let clipped: String = trimmed.chars().take(MAX_DIALOG_ERROR_CHARS).collect();
        out.push_str(&clipped);
        if trimmed.chars().count() > MAX_DIALOG_ERROR_CHARS {
            out.push('…');
        }
    }
    if graphics_hint {
        out.push_str("\n\nUpdating your graphics drivers may fix this.");
    }
    out.push_str("\n\nDetails were saved to:\n");
    out.push_str(&log_path.display().to_string());
    out
}

#[cfg(windows)]
fn show_error_dialog(title: &str, message: &str) {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32)
        -> i32;
    }
    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONERROR: u32 = 0x0000_0010;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    let wide = |s: &str| -> Vec<u16> {
        let clean: String = s.chars().filter(|&c| c != '\0').collect();
        std::ffi::OsStr::new(&clean)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let text = wide(message);
    let caption = wide(title);
    // SAFETY: `text` and `caption` are valid NUL-terminated UTF-16 buffers for
    // the duration of the call; a null HWND opens a top-level modal dialog.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

/// Default refresh interval when the OS doesn't report one (60 Hz).
const DEFAULT_REFRESH_INTERVAL: Duration = Duration::from_nanos(16_666_667);
/// Minimum interval for continuous pointer-motion pacing (240 Hz cap).
const MIN_POINTER_INTERVAL: Duration = Duration::from_nanos(4_166_667);
/// How often to re-query the current monitor's refresh rate while stationary.
const REFRESH_RECHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Classification of what triggered a frame, used by [`FramePacer`] when
/// running with non-blocking `PresentMode::Mailbox`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameKind {
    /// Window move/resize or discrete user input (clicks, wheel notches, keys):
    /// present immediately so response lands on the very next vblank.
    Immediate,
    /// Pure pointer motion (hovering / dragging a scrollbar): pace to 2×
    /// monitor refresh (capped at 240 Hz) so latency stays <0.5 frame while
    /// preventing 1,000 Hz mice from causing GPU coil whine.
    PointerMotion,
    /// Pure animation / scroll-smoothing / repaint frame with no input: pace to
    /// the monitor's refresh rate (e.g. 60 Hz / 144 Hz).
    Animation,
}

fn classify_frame(geometry_changed: bool, events: &[egui::Event]) -> FrameKind {
    if geometry_changed {
        return FrameKind::Immediate;
    }
    if events.is_empty() {
        return FrameKind::Animation;
    }
    let only_pointer_motion = events
        .iter()
        .all(|e| matches!(e, egui::Event::PointerMoved(_) | egui::Event::MouseMoved(_)));
    if only_pointer_motion {
        FrameKind::PointerMotion
    } else {
        FrameKind::Immediate
    }
}

fn refresh_interval_from_millihertz(mhz: Option<u32>) -> Duration {
    match mhz {
        // Guard against bogus driver values (< 30 Hz or > 500 Hz).
        Some(hz) if (30_000..=500_000).contains(&hz) => {
            Duration::from_nanos(1_000_000_000_000u64 / hz as u64)
        }
        _ => DEFAULT_REFRESH_INTERVAL,
    }
}

fn target_interval(kind: FrameKind, refresh_interval: Duration) -> Duration {
    match kind {
        FrameKind::Immediate => Duration::ZERO,
        FrameKind::PointerMotion => (refresh_interval / 2)
            .max(MIN_POINTER_INTERVAL)
            .min(refresh_interval),
        FrameKind::Animation => refresh_interval,
    }
}

/// Software frame pacer for non-blocking `PresentMode::Mailbox` on Windows.
///
/// With `Mailbox`, `IDXGISwapChain3::Present(0, 0)` is tear-free via DWM and
/// never stalls `WM_MOVE` or builds a multi-frame FIFO queue, but continuous
/// egui animations (`animate_bool`, `WheelState::Smoothing`) would otherwise
/// render at 1,000+ FPS and trigger GPU coil whine. This paces animation and
/// pointer-motion frames with a Windows high-resolution waitable timer that
/// wakes immediately if fresh input arrives.
pub(crate) struct FramePacer {
    enabled: bool,
    last_frame: Option<Instant>,
    last_geometry: Option<(Option<egui::Rect>, Option<egui::Rect>)>,
    refresh_interval: Duration,
    refresh_checked: Option<Instant>,
    #[cfg(windows)]
    timer: Option<WaitableTimer>,
}

impl Default for FramePacer {
    fn default() -> Self {
        Self::new(false)
    }
}

impl FramePacer {
    pub(crate) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            last_frame: None,
            last_geometry: None,
            refresh_interval: DEFAULT_REFRESH_INTERVAL,
            refresh_checked: None,
            #[cfg(windows)]
            timer: if enabled { WaitableTimer::new() } else { None },
        }
    }

    pub(crate) fn pace(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.enabled {
            return;
        }
        let now = Instant::now();
        let (geometry, kind) = ctx.input(|i| {
            let vp = i.viewport();
            let geom = (vp.outer_rect, vp.inner_rect);
            let moved_or_resized = self.last_geometry.is_some_and(|prev| prev != geom);
            (geom, classify_frame(moved_or_resized, &i.events))
        });
        let moved_or_resized = self.last_geometry.is_some_and(|prev| prev != geometry);
        self.last_geometry = Some(geometry);

        // Refresh the monitor's Hz when first run, after moving windows
        // (possible cross-monitor drag), or periodically.
        let need_refresh = moved_or_resized
            || self
                .refresh_checked
                .is_none_or(|t| now.saturating_duration_since(t) >= REFRESH_RECHECK_INTERVAL);
        if need_refresh {
            let mhz = frame
                .winit_window()
                .and_then(|w| w.current_monitor())
                .and_then(|m| m.refresh_rate_millihertz());
            self.refresh_interval = refresh_interval_from_millihertz(mhz);
            self.refresh_checked = Some(now);
        }

        let interval = target_interval(kind, self.refresh_interval);
        if interval.is_zero() {
            self.last_frame = Some(now);
            return;
        }
        let Some(prev) = self.last_frame else {
            self.last_frame = Some(now);
            return;
        };
        let deadline = prev + interval;
        let Some(remaining) = deadline.checked_duration_since(now) else {
            self.last_frame = Some(now);
            return;
        };
        if remaining < Duration::from_micros(500) {
            self.last_frame = Some(now);
            return;
        }

        let woke_on_timer = self.wait(remaining, kind);
        let after = Instant::now();
        // Anchor to `deadline` when woken cleanly by the timer so small OS
        // timer overshoots (~0.3 ms) don't drift steady-state FPS below Hz.
        if woke_on_timer
            && after >= deadline
            && after.saturating_duration_since(deadline) < Duration::from_millis(4)
        {
            self.last_frame = Some(deadline);
        } else {
            self.last_frame = Some(after);
        }
    }

    #[cfg(windows)]
    fn wait(&self, remaining: Duration, kind: FrameKind) -> bool {
        // Wake immediately on key presses or mouse clicks/wheel (and on mouse
        // movement too when we're only pacing an idle animation frame).
        const QS_KEY: u32 = 0x0001;
        const QS_MOUSEMOVE: u32 = 0x0002;
        const QS_MOUSEBUTTON: u32 = 0x0004;
        let wake_mask = match kind {
            FrameKind::Animation => QS_KEY | QS_MOUSEMOVE | QS_MOUSEBUTTON,
            FrameKind::PointerMotion => QS_KEY | QS_MOUSEBUTTON,
            FrameKind::Immediate => return false,
        };
        if let Some(timer) = &self.timer {
            timer.wait_or_input(remaining, wake_mask)
        } else {
            std::thread::sleep(remaining);
            true
        }
    }

    #[cfg(not(windows))]
    fn wait(&self, remaining: Duration, _kind: FrameKind) -> bool {
        std::thread::sleep(remaining);
        true
    }
}

#[cfg(windows)]
struct WaitableTimer {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl WaitableTimer {
    fn new() -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW,
            SYNCHRONIZATION_SYNCHRONIZE, TIMER_MODIFY_STATE,
        };
        let access = TIMER_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE;
        // High-resolution timers (Windows 10 1803+) give ~0.5 ms sleep
        // precision without altering the global system timer period.
        // Fall back to a standard waitable timer on older Windows builds.
        let handle = unsafe {
            let h = CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                access,
            );
            if h.is_null() {
                CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), 0, access)
            } else {
                h
            }
        };
        if handle.is_null() {
            None
        } else {
            Some(Self { handle })
        }
    }

    /// Wait up to `duration` for the timer, waking early if matching UI input
    /// is available in the thread's message queue. Returns `true` if the timer
    /// expired, `false` if woken early by input or on error.
    fn wait_or_input(&self, duration: Duration, wake_mask: u32) -> bool {
        use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{INFINITE, SetWaitableTimer};
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MsgWaitForMultipleObjectsEx(
                n_count: u32,
                p_handles: *const HANDLE,
                dw_milliseconds: u32,
                dw_wake_mask: u32,
                dw_flags: u32,
            ) -> u32;
        }
        const MWMO_INPUTAVAILABLE: u32 = 0x0004;
        // Relative due time in 100-nanosecond intervals (negative = relative).
        let due_100ns = -((duration.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
        let ok = unsafe { SetWaitableTimer(self.handle, &due_100ns, 0, None, std::ptr::null(), 0) };
        if ok == 0 {
            return false;
        }
        let handles = [self.handle];
        let res = unsafe {
            MsgWaitForMultipleObjectsEx(
                1,
                handles.as_ptr(),
                INFINITE,
                wake_mask,
                MWMO_INPUTAVAILABLE,
            )
        };
        res == WAIT_OBJECT_0
    }
}

#[cfg(windows)]
impl Drop for WaitableTimer {
    fn drop(&mut self) {
        // SAFETY: `self.handle` is a valid non-null handle owned by `Self`.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(not(windows))]
fn show_error_dialog(_title: &str, _message: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_attempts_respect_override() {
        let overridden = gpu_attempts(true, true);
        assert_eq!(overridden.len(), 1);
        assert_eq!(overridden[0].fallback_name, None);
        assert!(overridden[0].vsync);
        assert!(!gpu_attempts(true, false)[0].vsync);

        let default = gpu_attempts(false, true);
        assert!(default.len() >= 2);
        assert_eq!(default[0].fallback_name, None);
        assert!(default[0].vsync);
        // Vsync off by choice: the default attempt only.
        let no_vsync = gpu_attempts(false, false);
        assert!(!no_vsync[0].vsync);
        assert!(no_vsync[1..].iter().all(|fb| fb.vsync));
        for fb in &default[1..] {
            assert!(fb.fallback_name.is_some());
            assert!(fb.vsync);
            assert!(fb.relaxed_limits);
        }
        #[cfg(windows)]
        {
            assert_eq!(default[0].backends, Some(wgpu::Backends::DX12));
            assert_eq!(default[0].present_mode, wgpu::PresentMode::Mailbox);
            assert!(default[0].paces_frames());
            assert_eq!(no_vsync[0].backends, Some(wgpu::Backends::DX12));
            assert_eq!(no_vsync[0].present_mode, wgpu::PresentMode::AutoNoVsync);
            assert!(!no_vsync[0].paces_frames());
            assert_eq!(overridden[0].backends, None);
            assert_eq!(overridden[0].present_mode, wgpu::PresentMode::AutoVsync);
            assert!(!overridden[0].paces_frames());

            let names: Vec<_> = default.iter().filter_map(|a| a.fallback_name).collect();
            assert_eq!(
                names,
                [
                    "DirectX 12 (compatibility)",
                    "Vulkan",
                    "OpenGL",
                    "Software renderer",
                ]
            );
            assert!(default.last().unwrap().software_only);
        }
    }

    #[test]
    fn surface_queues_one_frame_with_and_without_vsync() {
        for attempt in gpu_attempts(false, true)
            .iter()
            .chain(&gpu_attempts(false, false))
            .chain(&gpu_attempts(true, true))
            .chain(&gpu_attempts(true, false))
        {
            let surface = attempt.to_wgpu_configuration().surface;
            assert_eq!(
                surface.desired_maximum_frame_latency,
                Some(1),
                "{}",
                attempt.label()
            );
            assert_eq!(
                surface.present_mode,
                attempt.present_mode,
                "{}",
                attempt.label()
            );
            if !attempt.vsync {
                assert_eq!(surface.present_mode, wgpu::PresentMode::AutoNoVsync);
                assert!(!attempt.paces_frames());
            } else if attempt.fallback_name.is_some() {
                assert_eq!(surface.present_mode, wgpu::PresentMode::AutoVsync);
                assert!(!attempt.paces_frames());
            }
        }
    }

    #[test]
    fn frame_pacer_classifies_events_and_intervals() {
        use egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Vec2};

        assert_eq!(classify_frame(true, &[]), FrameKind::Immediate);
        assert_eq!(classify_frame(false, &[]), FrameKind::Animation);
        assert_eq!(
            classify_frame(false, &[Event::PointerMoved(Pos2::new(10.0, 20.0))]),
            FrameKind::PointerMotion
        );
        assert_eq!(
            classify_frame(
                false,
                &[
                    Event::PointerMoved(Pos2::new(10.0, 20.0)),
                    Event::MouseMoved(Vec2::new(1.0, 0.0)),
                ]
            ),
            FrameKind::PointerMotion
        );
        assert_eq!(
            classify_frame(
                false,
                &[
                    Event::PointerMoved(Pos2::new(10.0, 20.0)),
                    Event::PointerButton {
                        pos: Pos2::new(10.0, 20.0),
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ]
            ),
            FrameKind::Immediate
        );
        assert_eq!(
            classify_frame(
                false,
                &[Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, -3.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                }]
            ),
            FrameKind::Immediate
        );
        assert_eq!(
            classify_frame(
                false,
                &[Event::Key {
                    key: Key::PageDown,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]
            ),
            FrameKind::Immediate
        );

        let hz60 = refresh_interval_from_millihertz(Some(60_000));
        assert!((hz60.as_secs_f64() - 1.0 / 60.0).abs() < 1e-6);
        assert_eq!(
            refresh_interval_from_millihertz(None),
            DEFAULT_REFRESH_INTERVAL
        );
        assert_eq!(
            refresh_interval_from_millihertz(Some(0)),
            DEFAULT_REFRESH_INTERVAL
        );
        assert_eq!(
            refresh_interval_from_millihertz(Some(1_000_000)),
            DEFAULT_REFRESH_INTERVAL
        );

        assert_eq!(target_interval(FrameKind::Immediate, hz60), Duration::ZERO);
        assert_eq!(target_interval(FrameKind::Animation, hz60), hz60);
        // 60 Hz -> 120 Hz pointer motion pacing (~8.33 ms).
        let ptr60 = target_interval(FrameKind::PointerMotion, hz60);
        assert!((ptr60.as_secs_f64() - 1.0 / 120.0).abs() < 1e-5);
        // 144 Hz -> capped at 240 Hz (~4.17 ms), never faster.
        let hz144 = refresh_interval_from_millihertz(Some(144_000));
        assert_eq!(
            target_interval(FrameKind::PointerMotion, hz144),
            MIN_POINTER_INTERVAL
        );
        // 360 Hz -> never slower than the display's own refresh rate.
        let hz360 = refresh_interval_from_millihertz(Some(360_000));
        assert_eq!(target_interval(FrameKind::PointerMotion, hz360), hz360);
    }

    #[cfg(windows)]
    #[test]
    fn windows_waitable_timer_sleeps_with_high_resolution() {
        let timer = WaitableTimer::new().expect("high-res waitable timer available");
        let start = Instant::now();
        // Mask 0 so queued thread messages can't wake this unit test early.
        assert!(timer.wait_or_input(Duration::from_millis(8), 0));
        let elapsed = start.elapsed();
        assert!(
            elapsed >= Duration::from_millis(6) && elapsed < Duration::from_millis(30),
            "unexpected timer wait: {elapsed:?}"
        );
    }

    #[test]
    fn format_driver_deduplicates_and_handles_empty() {
        assert_eq!(format_driver("", ""), "");
        assert_eq!(format_driver("NVIDIA", ""), "NVIDIA");
        assert_eq!(format_driver("", "566.36"), "566.36");
        assert_eq!(format_driver("NVIDIA", "566.36"), "NVIDIA (566.36)");
        assert_eq!(
            format_driver("Intel", "Intel 31.0.101.5186"),
            "Intel 31.0.101.5186"
        );
    }

    #[test]
    fn graphics_info_summary_formats_cleanly() {
        let info = GraphicsInfo {
            backend: "DirectX 12".into(),
            adapter: "Microsoft Basic Render Driver".into(),
            device_type: "software".into(),
            driver: String::new(),
            fallback: Some("Software renderer".into()),
            prior_failures: vec!["default: WGPU error: no adapter".into()],
            vsync: true,
        };
        let s = info.summary();
        assert!(s.contains("夜读 "), "{s}");
        assert!(s.contains("Vsync: on"), "{s}");
        assert!(
            s.contains("Backend: DirectX 12 (fallback: Software renderer)"),
            "{s}"
        );
        assert!(
            s.contains("Graphics: Microsoft Basic Render Driver (software)"),
            "{s}"
        );
        assert!(!s.contains("Driver:"), "{s}");
        assert!(
            s.contains("Earlier attempts failed: default: WGPU error: no adapter"),
            "{s}"
        );
    }

    #[test]
    fn crash_log_appends_and_trims() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("crash.log");
        append_crash_log(&path, "startup error", "first failure").unwrap();
        append_crash_log(&path, "panic", "second failure").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("startup error"));
        assert!(text.contains("first failure"));
        assert!(text.contains("panic"));
        assert!(text.contains("second failure"));

        // Oversized log is trimmed on the next append without corrupting UTF-8.
        let big = "line of previous log\n".repeat(20_000);
        std::fs::write(&path, big).unwrap();
        append_crash_log(&path, "startup error", "after trim").unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.len() < 200_000, "len = {}", after.len());
        assert!(after.contains("after trim"));
    }

    #[test]
    fn dialog_message_includes_hint_and_truncates() {
        let path = Path::new(r"C:\Users\Test\AppData\Local\hanstat\crash.log");
        let msg = format_dialog_message("夜读 could not start.", "No adapter", true, path);
        assert!(msg.contains("Updating your graphics drivers may fix this."));
        assert!(msg.contains("crash.log"));

        let huge = "x".repeat(MAX_DIALOG_ERROR_CHARS + 500);
        let clipped = format_dialog_message("夜读 crashed.", &huge, false, path);
        assert!(clipped.contains('…'));
        assert!(!clipped.contains("graphics drivers"));
    }

    #[test]
    fn fallback_retries_on_wgpu_error_and_stops_on_success() {
        let attempts = gpu_attempts(false, true);
        let mut seen = Vec::new();
        let outcome = run_with_attempts(&attempts, |attempt, prior, started| {
            seen.push((attempt.label(), prior.len()));
            if seen.len() == 1 {
                return Err(eframe::Error::Wgpu(
                    eframe::egui_wgpu::WgpuError::NoSurfaceFormatsAvailable,
                ));
            }
            mark_app_started(&started);
            Ok(())
        });
        assert!(matches!(outcome, RunOutcome::Ok));
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], ("default", 0));
        assert_eq!(seen[1].1, 1);
    }

    #[test]
    fn fallback_retries_on_pre_startup_panic() {
        let attempts = gpu_attempts(false, true);
        let mut seen_prior = Vec::new();
        let outcome = run_with_attempts(&attempts, |_attempt, prior, started| {
            seen_prior.push(prior.to_vec());
            if seen_prior.len() == 1 {
                panic!("surface not supported");
            }
            mark_app_started(&started);
            Ok(())
        });
        assert!(matches!(outcome, RunOutcome::Ok));
        assert_eq!(seen_prior.len(), 2);
        assert_eq!(seen_prior[1].len(), 1);
        assert!(seen_prior[1][0].contains("surface not supported"));
    }

    #[test]
    fn fallback_does_not_retry_after_app_started() {
        let attempts = gpu_attempts(false, true);
        let mut calls = 0;
        let outcome = run_with_attempts(&attempts, |_attempt, _prior, started| {
            calls += 1;
            mark_app_started(&started);
            panic!("boom inside app");
        });
        assert_eq!(calls, 1);
        assert!(matches!(outcome, RunOutcome::Panic { .. }));
    }

    #[test]
    fn fallback_does_not_retry_app_creation_error() {
        let attempts = gpu_attempts(false, true);
        let mut calls = 0;
        let outcome = run_with_attempts(&attempts, |_attempt, _prior, started| {
            calls += 1;
            mark_app_started(&started);
            Err(eframe::Error::AppCreation(Box::from("bad config")))
        });
        assert_eq!(calls, 1);
        assert!(matches!(
            outcome,
            RunOutcome::StartupError {
                graphics_related: false,
                ..
            }
        ));
    }
}
