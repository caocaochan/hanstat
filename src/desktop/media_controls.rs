//! OS Media Controls integration (Windows SMTC, macOS Now Playing, Linux MPRIS)
//! via `souvlaki`, publishing active Read Aloud book/chapter metadata and routing
//! hardware media keys & lock-screen buttons to `TtsController`.

use gpui::Window;
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAction {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct LastPublished {
    title: String,
    chapter: String,
    source: String,
    state: u8, // 0 = stopped, 1 = paused, 2 = playing
}

pub struct DesktopMediaControls {
    controls: MediaControls,
    queue: Arc<Mutex<VecDeque<MediaAction>>>,
    last: LastPublished,
}

impl DesktopMediaControls {
    pub fn attach(window: &Window) -> Option<Self> {
        #[cfg(windows)]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let handle = HasWindowHandle::window_handle(window).ok()?;
            match handle.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut std::ffi::c_void),
                _ => None,
            }
        };
        #[cfg(not(windows))]
        let hwnd = {
            let _ = window;
            None
        };

        let config = PlatformConfig {
            dbus_name: "io.github.caocaochan.hanstat",
            display_name: "夜读 (Yedu)",
            hwnd,
        };
        let mut controls = MediaControls::new(config).ok()?;
        let queue: Arc<Mutex<VecDeque<MediaAction>>> = Arc::new(Mutex::new(VecDeque::new()));
        let q_cb = queue.clone();
        controls
            .attach(move |event: MediaControlEvent| {
                let action = match event {
                    MediaControlEvent::Play => Some(MediaAction::Play),
                    MediaControlEvent::Pause => Some(MediaAction::Pause),
                    MediaControlEvent::Toggle => Some(MediaAction::Toggle),
                    MediaControlEvent::Next => Some(MediaAction::Next),
                    MediaControlEvent::Previous => Some(MediaAction::Previous),
                    MediaControlEvent::Stop => Some(MediaAction::Stop),
                    _ => None,
                };
                if let Some(a) = action
                    && let Ok(mut g) = q_cb.lock()
                    && g.len() < 32
                {
                    g.push_back(a);
                }
            })
            .ok()?;
        let _ = controls.set_playback(MediaPlayback::Stopped);
        Some(Self {
            controls,
            queue,
            last: LastPublished::default(),
        })
    }

    pub fn drain_actions(&self) -> Vec<MediaAction> {
        self.queue
            .lock()
            .ok()
            .map(|mut g| g.drain(..).collect())
            .unwrap_or_default()
    }

    pub fn sync_state(
        &mut self,
        active: bool,
        playing: bool,
        book_title: &str,
        chapter_title: &str,
        source_label: &str,
    ) {
        let next_state = if !active {
            0
        } else if playing {
            2
        } else {
            1
        };

        if active
            && (self.last.title != book_title
                || self.last.chapter != chapter_title
                || self.last.source != source_label)
        {
            let _ = self.controls.set_metadata(MediaMetadata {
                title: Some(if chapter_title.is_empty() {
                    book_title
                } else {
                    chapter_title
                }),
                artist: Some(if source_label.is_empty() {
                    "夜读 Read Aloud"
                } else {
                    source_label
                }),
                album: Some(book_title),
                cover_url: None,
                duration: None,
            });
            self.last.title = book_title.to_owned();
            self.last.chapter = chapter_title.to_owned();
            self.last.source = source_label.to_owned();
        }

        if self.last.state != next_state {
            let pb = match next_state {
                2 => MediaPlayback::Playing { progress: None },
                1 => MediaPlayback::Paused { progress: None },
                _ => MediaPlayback::Stopped,
            };
            let _ = self.controls.set_playback(pb);
            self.last.state = next_state;
        }
    }
}
