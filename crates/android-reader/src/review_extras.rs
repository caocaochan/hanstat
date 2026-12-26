//! UniFFI bridges for M11 Review extras: bundled stroke-order lookup & checking
//! and controller bindings.

use crate::ReaderError;
use crate::review::error;
use hanstat_review::controls::{Action, ControllerMap, PadButton};
use hanstat_review::rules::Rules;
use hanstat_review::strokes::{StrokeLibrary, StrokeOutcome, check_stroke, drawable_chars};

#[uniffi::export]
pub fn review_drawable_chars(word: String) -> Vec<String> {
    drawable_chars(&word)
        .into_iter()
        .map(|c| c.to_string())
        .collect()
}

/// Looks up bundled stroke medians for a single character `ch`, returning JSON
/// `[[[x,y], ...], ...]` in `0..=1024` top-down coordinates, or `None`.
#[uniffi::export]
pub fn review_lookup_strokes_json(ch: String, prefer_ja: bool) -> Option<String> {
    let c = ch.chars().next()?;
    let strokes = StrokeLibrary::bundled().get(c, prefer_ja)?;
    serde_json::to_string(strokes).ok()
}

/// Checks a drawn polyline JSON `[[x,y],...]` against an expected stroke JSON.
/// Returns `"matched"`, `"backwards"`, or `"missed"`.
#[uniffi::export]
pub fn review_check_stroke(drawn_json: String, expected_json: String) -> String {
    let drawn: Vec<[f32; 2]> = serde_json::from_str(&drawn_json).unwrap_or_default();
    let expected: Vec<[f32; 2]> = serde_json::from_str(&expected_json).unwrap_or_default();
    match check_stroke(&drawn, &expected) {
        StrokeOutcome::Matched => "matched".to_owned(),
        StrokeOutcome::Missed { backwards: true } => "backwards".to_owned(),
        StrokeOutcome::Missed { backwards: false } => "missed".to_owned(),
    }
}

fn parse_action(name: &str) -> Result<Action, ReaderError> {
    serde_json::from_value(serde_json::Value::String(name.to_owned()))
        .map_err(|e| error(format!("unknown controller action {name}: {e}")))
}

/// Resolves a gamepad button name (`"a"`, `"b"`, `"dpad_left"`, ...) against
/// `rules_json`'s `controller` mapping.
#[uniffi::export]
pub fn review_controller_resolve(
    rules_json: String,
    button: String,
    answered: bool,
    four_buttons: bool,
) -> Option<String> {
    let btn = PadButton::from_name(&button)?;
    let rules: Rules = serde_json::from_str(&rules_json).unwrap_or_default();
    let action = rules.controller.resolve(btn, answered, four_buttons)?;
    serde_json::to_value(action)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
}

/// Rebinds a controller action inside `rules_json` and returns the updated JSON.
#[uniffi::export]
pub fn review_controller_bind(
    rules_json: String,
    action: String,
    button: String,
) -> Result<String, ReaderError> {
    let act = parse_action(&action)?;
    let btn =
        PadButton::from_name(&button).ok_or_else(|| error(format!("unknown button {button}")))?;
    let mut rules: Rules = serde_json::from_str(&rules_json).unwrap_or_default();
    rules.controller.bind(act, btn);
    serde_json::to_string(&rules).map_err(error)
}

/// Resets controller bindings inside `rules_json` to defaults.
#[uniffi::export]
pub fn review_controller_reset(rules_json: String) -> Result<String, ReaderError> {
    let mut rules: Rules = serde_json::from_str(&rules_json).unwrap_or_default();
    rules.controller = ControllerMap::default();
    serde_json::to_string(&rules).map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_extras_bridge_strokes_controls_and_mascot() {
        assert_eq!(
            review_drawable_chars("忘掉 (test)".into()),
            vec!["忘", "掉"]
        );
        let mu_zh = review_lookup_strokes_json("木".into(), false).expect("木 zh strokes");
        assert!(mu_zh.starts_with("[[["));
        let mu_ja = review_lookup_strokes_json("木".into(), true).expect("木 ja strokes");
        assert!(mu_ja.starts_with("[[["));

        let target = "[[180,380],[512,370],[840,360]]";
        let good = "[[200,390],[500,380],[810,375]]";
        let back = "[[820,365],[500,375],[195,385]]";
        assert_eq!(review_check_stroke(good.into(), target.into()), "matched");
        assert_eq!(review_check_stroke(back.into(), target.into()), "backwards");

        let rules = serde_json::to_string(&Rules::default()).unwrap();
        assert_eq!(
            review_controller_resolve(rules.clone(), "a".into(), false, false).as_deref(),
            Some("show_or_good")
        );
        let rebound = review_controller_bind(rules, "again".into(), "a".into()).unwrap();
        assert_eq!(
            review_controller_resolve(rebound.clone(), "a".into(), true, false).as_deref(),
            Some("again")
        );
        let reset = review_controller_reset(rebound).unwrap();
        assert_eq!(
            review_controller_resolve(reset, "a".into(), true, false).as_deref(),
            Some("show_or_good")
        );
    }
}
