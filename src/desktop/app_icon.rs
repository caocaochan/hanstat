//! Appearance > App icon: the designs in `assets/icons`, applied to the running
//! app. The default design is built into each package (the Windows executable's
//! icon resource 1, the macOS bundle's `hanstat.icns`, the Flatpak's hicolor
//! icons); another design is put over it at startup and when it is chosen:
//!
//! * Windows: the window's big and small icons (`WM_SETICON`), from the icon
//!   resources `build.rs` embeds, at the window's DPI. The title bar, taskbar
//!   and Alt+Tab show it; Explorer and pinned shortcuts keep the executable's.
//! * macOS: the Dock icon of the running app, from `Contents/Resources/icons`
//!   (`macos/bundle.sh`). Finder and a Dock icon kept while the app is closed
//!   show the bundle's, as changing those would break the bundle's signature.
//! * Linux: the design's hicolor PNGs in the user's icon theme folder, under
//!   the app ID, which the launcher, dock and window list look up before the
//!   installed default. Choosing Default removes them.

use gpui::{RenderImage, Window};
use hanstat::settings::AppIcon;
use image::Frame;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The design's rounded 256 px tile (`icon.png`), for the setting's previews.
fn tile_png(icon: AppIcon) -> &'static [u8] {
    match icon {
        AppIcon::Default => include_bytes!("../../assets/icons/default/icon.png"),
        AppIcon::Moonrise => include_bytes!("../../assets/icons/moonrise/icon.png"),
        AppIcon::Echo => include_bytes!("../../assets/icons/echo/icon.png"),
        AppIcon::Rooftop => include_bytes!("../../assets/icons/rooftop/icon.png"),
        AppIcon::BlossomLake => include_bytes!("../../assets/icons/blossom-lake/icon.png"),
    }
}

/// The design's tile, decoded once.
pub fn preview_image(icon: AppIcon) -> Option<Arc<RenderImage>> {
    type Cache = Mutex<HashMap<AppIcon, Arc<RenderImage>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(img) = cache.lock().ok()?.get(&icon) {
        return Some(img.clone());
    }
    let mut rgba = image::load_from_memory(tile_png(icon)).ok()?.to_rgba8();
    // GPUI's images are BGRA.
    for p in rgba.pixels_mut() {
        p.0.swap(0, 2);
    }
    let img = Arc::new(RenderImage::new(vec![Frame::new(rgba)]));
    cache.lock().ok()?.insert(icon, img.clone());
    Some(img)
}

/// Show `icon` as the running app's icon (see the module docs for where).
pub fn apply(window: &Window, icon: AppIcon) {
    platform::apply(window, icon);
}

#[cfg(windows)]
mod platform {
    use super::AppIcon;
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, IMAGE_ICON, LoadImageW, SM_CXICON, SM_CXSMICON, SM_CYICON,
        SM_CYSMICON, SendMessageW, WM_SETICON,
    };

    /// Its icon resource ID, as `build.rs` embeds it.
    pub(super) fn resource_id(icon: AppIcon) -> u16 {
        match icon {
            AppIcon::Default => 1,
            AppIcon::Moonrise => 2,
            AppIcon::Echo => 3,
            AppIcon::Rooftop => 4,
            AppIcon::BlossomLake => 5,
        }
    }

    /// An icon resource at one size, loaded once (`HICON`s as `isize`, to be
    /// `Send`). They are kept for the life of the process: a few at most.
    fn load(id: u16, cx: i32, cy: i32) -> isize {
        /// `HICON`s by resource ID and size.
        type Loaded = Mutex<HashMap<(u16, i32, i32), isize>>;
        static LOADED: OnceLock<Loaded> = OnceLock::new();
        let loaded = LOADED.get_or_init(Default::default);
        let Ok(mut loaded) = loaded.lock() else {
            return 0;
        };
        *loaded.entry((id, cx, cy)).or_insert_with(|| {
            // SAFETY: a resource of this module, named by an integer ID
            // (MAKEINTRESOURCEW); LoadImageW picks the closest size in it.
            unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                LoadImageW(module, id as usize as *const u16, IMAGE_ICON, cx, cy, 0) as isize
            }
        })
    }

    pub(super) fn apply(window: &Window, icon: AppIcon) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return;
        };
        let hwnd = win32.hwnd.get() as HWND;
        let id = resource_id(icon);
        // SAFETY: `hwnd` is this process's live window; WM_SETICON keeps the
        // handle, which stays loaded (`load`).
        unsafe {
            let dpi = GetDpiForWindow(hwnd);
            for (which, mx, my) in [
                (ICON_BIG, SM_CXICON, SM_CYICON),
                (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
            ] {
                let hicon = load(
                    id,
                    GetSystemMetricsForDpi(mx, dpi),
                    GetSystemMetricsForDpi(my, dpi),
                );
                if hicon != 0 {
                    SendMessageW(hwnd, WM_SETICON, which as usize, hicon);
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::AppIcon;
    use gpui::Window;
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSString;

    pub(super) fn apply(_window: &Window, icon: AppIcon) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let image = if icon == AppIcon::Default {
            None // the bundle's own icon
        } else {
            // Contents/MacOS/hanstat → Contents/Resources/icons/<design>.icns
            let Some(path) = std::env::current_exe().ok().and_then(|exe| {
                let p = exe
                    .parent()?
                    .parent()?
                    .join("Resources/icons")
                    .join(format!("{}.icns", icon.folder()));
                p.is_file().then_some(p)
            }) else {
                return; // not run from a bundle
            };
            let Some(path) = path.to_str() else {
                return;
            };
            let Some(image) =
                NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(path))
            else {
                return;
            };
            Some(image)
        };
        let app = NSApplication::sharedApplication(mtm);
        // SAFETY: an image or nil; nil restores the bundle's icon.
        unsafe { app.setApplicationIconImage(image.as_deref()) };
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::AppIcon;
    use gpui::Window;
    use std::path::{Path, PathBuf};

    const APP_ID: &str = "io.github.caocaochan.hanstat";

    /// The hicolor sizes of each design's `linux/hicolor` tree.
    macro_rules! tree {
        ($design:literal) => {
            tree!($design; "16x16", "22x22", "24x24", "32x32", "48x48", "64x64", "96x96",
                "128x128", "256x256", "512x512")
        };
        ($design:literal; $($size:literal),*) => {
            &[$((
                $size,
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"), "/assets/icons/", $design,
                    "/linux/hicolor/", $size, "/apps/io.github.caocaochan.hanstat.png"
                )) as &[u8],
            )),*]
        };
    }

    pub(super) const SIZES: usize = 10;

    /// The design's PNG at each size; `None` for the default, which is installed.
    pub(super) fn tree(icon: AppIcon) -> Option<&'static [(&'static str, &'static [u8]); SIZES]> {
        match icon {
            AppIcon::Default => None,
            AppIcon::Moonrise => Some(tree!("moonrise")),
            AppIcon::Echo => Some(tree!("echo")),
            AppIcon::Rooftop => Some(tree!("rooftop")),
            AppIcon::BlossomLake => Some(tree!("blossom-lake")),
        }
    }

    /// The user's hicolor theme folder on the host: in the Flatpak sandbox
    /// `XDG_DATA_HOME` is the app's own, while `--filesystem=xdg-data/icons`
    /// shares the host's at its own path.
    fn hicolor_dir() -> Option<PathBuf> {
        let abs = |v: Option<std::ffi::OsString>| {
            v.map(PathBuf::from)
                .filter(|p| p.is_absolute() && !p.as_os_str().is_empty())
        };
        let home = || abs(std::env::var_os("HOME")).map(|h| h.join(".local/share"));
        let data = if std::env::var_os("FLATPAK_ID").is_some() {
            abs(std::env::var_os("HOST_XDG_DATA_HOME")).or_else(home)
        } else {
            abs(std::env::var_os("XDG_DATA_HOME")).or_else(home)
        }?;
        Some(data.join("icons/hicolor"))
    }

    /// Put `icon`'s PNGs in `hicolor` (or take ours out, for the default).
    /// Returns whether anything changed.
    pub(super) fn write(hicolor: &Path, icon: AppIcon) -> std::io::Result<bool> {
        let file = |size: &str| {
            hicolor
                .join(size)
                .join("apps")
                .join(format!("{APP_ID}.png"))
        };
        let mut changed = false;
        match tree(icon) {
            None => {
                for (size, _) in tree(AppIcon::Moonrise).into_iter().flatten() {
                    match std::fs::remove_file(file(size)) {
                        Ok(()) => changed = true,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e),
                    }
                }
            }
            Some(pngs) => {
                for &(size, png) in pngs {
                    let path = file(size);
                    if std::fs::read(&path).is_ok_and(|old| old == png) {
                        continue;
                    }
                    std::fs::create_dir_all(path.parent().expect("has a parent"))?;
                    let tmp = path.with_extension("png.part");
                    std::fs::write(&tmp, png)?;
                    std::fs::rename(&tmp, &path)?;
                    changed = true;
                }
            }
        }
        if changed {
            // Icon themes rescan a theme folder whose time changed (and set
            // aside an icon-theme.cache older than it).
            std::fs::File::open(hicolor)?.set_modified(std::time::SystemTime::now())?;
        }
        Ok(changed)
    }

    pub(super) fn apply(_window: &Window, icon: AppIcon) {
        let Some(hicolor) = hicolor_dir() else {
            return;
        };
        // Off the UI thread: up to ten small files.
        std::thread::spawn(move || {
            if let Err(e) = write(&hicolor, icon) {
                eprintln!("app icon: {}: {e}", hicolor.display());
            }
        });
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod platform {
    pub(super) fn apply(_window: &gpui::Window, _icon: super::AppIcon) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_design_has_a_preview() {
        for icon in AppIcon::ALL {
            let img = preview_image(icon).expect("decodes");
            assert_eq!(img.size(0).width.0, 256, "{icon:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn resource_ids_follow_build_rs() {
        // build.rs embeds AppIcon::ALL in order from ID 1.
        for (i, icon) in AppIcon::ALL.into_iter().enumerate() {
            assert_eq!(platform::resource_id(icon) as usize, i + 1);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_override_is_written_and_removed() {
        let dir = std::env::temp_dir().join(format!("yedu-app-icon-{}", std::process::id()));
        let hicolor = dir.join("icons/hicolor");
        let png = |size: &str| {
            hicolor
                .join(size)
                .join("apps/io.github.caocaochan.hanstat.png")
        };
        assert!(platform::write(&hicolor, AppIcon::Echo).unwrap());
        for (size, bytes) in platform::tree(AppIcon::Echo).unwrap() {
            assert_eq!(std::fs::read(png(size)).unwrap(), *bytes);
        }
        assert!(!platform::write(&hicolor, AppIcon::Echo).unwrap());
        assert!(platform::write(&hicolor, AppIcon::Default).unwrap());
        assert!(!png("48x48").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
