#![allow(dead_code)]
//! Custom motion, easing curves, and damped-spring physics for 夜读 GPUI.
//!
//! All transitions honor `reduce_motion`: when enabled, spatial offsets collapse
//! to 0 and durations shorten to an instant opacity snap.

use gpui::Animation;
use std::time::Duration;

/// Ease-out cubic: snappy deceleration for buttons, popovers, and chips.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Ease-out quint: ultra-smooth editorial settle for view entrances & drawers.
pub fn ease_out_quint(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(5)
}

/// Ease-in-out cubic: calm ambient sweeps (progress rings, theme flips).
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Analytically evaluated underdamped/critically-damped spring curve mapped over `t in [0, 1]`.
pub fn spring_overshoot(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        return 1.0;
    }
    // Tuned smooth spring (subtle ~3% organic settle without bouncy distraction)
    let decay = (-6.5 * t).exp();
    let osc = (t * std::f32::consts::TAU * 0.85).cos();
    (1.0 - decay * osc).clamp(0.0, 1.03)
}

/// Preset 1: Snappy micro-reveal (dropdowns, popovers, badges).
pub fn snappy(reduce_motion: bool) -> Animation {
    let ms = if reduce_motion { 40 } else { 150 };
    Animation::new(Duration::from_millis(ms)).with_easing(ease_out_cubic)
}

/// Preset 2: Smooth editorial view/drawer/modal entrance.
pub fn editorial(reduce_motion: bool) -> Animation {
    let ms = if reduce_motion { 50 } else { 260 };
    Animation::new(Duration::from_millis(ms)).with_easing(ease_out_quint)
}

/// Preset 3: Ambient ring sweep & chart reveal.
pub fn ambient(reduce_motion: bool) -> Animation {
    let ms = if reduce_motion { 60 } else { 480 };
    Animation::new(Duration::from_millis(ms)).with_easing(ease_in_out_cubic)
}

/// Preset 4: Organic spring reveal for hero cards and interactive toggles.
pub fn spring(reduce_motion: bool) -> Animation {
    if reduce_motion {
        Animation::new(Duration::from_millis(50)).with_easing(ease_out_cubic)
    } else {
        Animation::new(Duration::from_millis(300)).with_easing(spring_overshoot)
    }
}

/// Linearly interpolate `f32` from `a` to `b`.
#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
