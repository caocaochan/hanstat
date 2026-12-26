//! Game controller polling for Review (`gilrs` 0.11.2).
//!
//! Rule 1: Only spawned while Review is ON and the user is studying or viewing
//! the "Controller and keys" modal. Stops immediately when done.
//! On Linux without `/dev/input`, `Gilrs::new()` returns an error which silently
//! means "no controller" (never an error banner).

use hanstat_review::controls::PadButton;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub enum ControllerEvent {
    /// Connected gamepad name (or `None` when none connected).
    Connected(Option<String>),
    /// Logical button pressed on any connected gamepad.
    Pressed(PadButton),
}

pub struct ControllerHandle {
    stop: Arc<AtomicBool>,
    pub rx: async_channel::Receiver<ControllerEvent>,
}

impl ControllerHandle {
    /// Spawns the background polling thread (`review-controller`).
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let (tx, rx) = async_channel::bounded(64);
        let _ = std::thread::Builder::new()
            .name("review-controller".into())
            .spawn(move || poll_loop(stop_bg, tx));
        Self { stop, rx }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for ControllerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn map_button(btn: gilrs::Button) -> Option<PadButton> {
    use gilrs::Button as B;
    match btn {
        B::South => Some(PadButton::A),
        B::East => Some(PadButton::B),
        B::West => Some(PadButton::X),
        B::North => Some(PadButton::Y),
        B::LeftTrigger => Some(PadButton::Lb),
        B::RightTrigger => Some(PadButton::Rb),
        B::Start => Some(PadButton::Menu),
        B::Select => Some(PadButton::View),
        B::DPadLeft => Some(PadButton::DpadLeft),
        B::DPadUp => Some(PadButton::DpadUp),
        B::DPadRight => Some(PadButton::DpadRight),
        B::DPadDown => Some(PadButton::DpadDown),
        B::LeftThumb => Some(PadButton::LeftStick),
        B::RightThumb => Some(PadButton::RightStick),
        _ => None,
    }
}

fn active_name(gilrs: &gilrs::Gilrs) -> Option<String> {
    gilrs
        .gamepads()
        .find(|(_, gp)| gp.is_connected())
        .map(|(_, gp)| {
            let name = gp.name().trim();
            if name.is_empty() {
                "Game controller".to_owned()
            } else {
                name.to_owned()
            }
        })
}

fn poll_loop(stop: Arc<AtomicBool>, tx: async_channel::Sender<ControllerEvent>) {
    let Ok(mut gilrs) = gilrs::Gilrs::new() else {
        // Without /dev/input (e.g. Linux sandbox/Flatpak without device), treat
        // silently as "no controller".
        let _ = tx.try_send(ControllerEvent::Connected(None));
        return;
    };

    let mut current = active_name(&gilrs);
    let _ = tx.try_send(ControllerEvent::Connected(current.clone()));
    let mut last_stick = Instant::now() - Duration::from_secs(1);

    while !stop.load(Ordering::Relaxed) {
        let mut status_dirty = false;
        while let Some(ev) = gilrs.next_event() {
            match ev.event {
                gilrs::EventType::Connected | gilrs::EventType::Disconnected => {
                    status_dirty = true;
                }
                gilrs::EventType::ButtonPressed(btn, _) => {
                    if let Some(mapped) = map_button(btn) {
                        let _ = tx.try_send(ControllerEvent::Pressed(mapped));
                    }
                }
                gilrs::EventType::AxisChanged(
                    gilrs::Axis::LeftStickX | gilrs::Axis::LeftStickY,
                    val,
                    _,
                ) if val.abs() > 0.72 && last_stick.elapsed() >= Duration::from_millis(280) => {
                    last_stick = Instant::now();
                    let _ = tx.try_send(ControllerEvent::Pressed(PadButton::LeftStick));
                }
                _ => {}
            }
        }
        if status_dirty {
            let next = active_name(&gilrs);
            if next != current {
                current = next;
                let _ = tx.try_send(ControllerEvent::Connected(current.clone()));
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}
