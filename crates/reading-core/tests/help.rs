//! Source checks cover the two front ends and buttons emitted by the shared report engine.
//! Dynamic captions (counts, book titles, user-supplied labels) need a screen-level review.
use hanstat_reading_core::help::{controls, search};
use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn normal(s: &str) -> String {
    s.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[test]
fn categories_icons_and_example_targets_are_valid() {
    let assets: BTreeSet<_> = fs::read_dir(repo().join("assets/icons/reed"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "svg"))
        .map(|p| p.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    let mut all = BTreeSet::new();
    for mobile in [false, true] {
        let mut brands = BTreeSet::from(["anki-logo", "lastingtales-logo"]);
        let mut keys = BTreeSet::new();
        let mut topics = BTreeSet::new();
        let mut example = BTreeSet::new();
        let mut groups = BTreeSet::new();
        for c in controls(mobile) {
            assert!(!c.effect.is_empty() && !c.label.is_empty() && !c.group.is_empty());
            assert!(
                keys.insert((c.topic, c.group, c.label)),
                "duplicate {}",
                c.label
            );
            topics.insert(c.topic);
            groups.insert((c.topic, c.group));
            for icon in c
                .icons
                .split_whitespace()
                .chain([c.topic])
                .filter(|s| *s != "-")
            {
                if let Some(brand) = icon.strip_suffix("-logo") {
                    assert!(repo().join(format!("assets/{brand}.png")).is_file());
                    brands.remove(icon);
                    continue;
                }
                assert!(assets.contains(icon), "unknown glyph {icon}");
                all.insert(icon.to_owned());
            }
            if c.topic == "dictionary" {
                example.insert(c.icons.split_whitespace().next().unwrap());
            }
        }
        assert!(brands.is_empty(), "missing logos: {brands:?}");
        assert_eq!(topics.len(), 12);
        for id in [
            "known-word",
            "proper-name",
            "save-word",
            "word-history",
            "add-card",
            "pause",
            "next",
            "replay",
            "help",
            "-",
        ]
        .into_iter()
        .chain(if mobile {
            vec!["more"]
        } else {
            vec!["settings", "close", "resize"]
        }) {
            assert!(example.contains(id), "missing example {id}");
        }
        println!(
            "{}: {} entries, {} groups",
            if mobile { "Android" } else { "Desktop" },
            keys.len(),
            groups.len()
        );
    }
    assert_eq!(all, assets);
    println!("{} Reed icons", all.len());
}

#[test]
fn search_respects_location_platform_and_active_shortcut() {
    for android in [false, true] {
        let guide = controls(android);
        let hits = |q| {
            search(android, q, |id| {
                if id == "mark-known" {
                    "Alt+9".into()
                } else {
                    String::new()
                }
            })
        };
        assert_eq!(guide[hits("Alt+9")[0]].label, "Mark known");
        assert_eq!(guide[hits("bookmark")[0]].topic, "reader");
        assert!(
            hits("BOOKMARK popup")
                .iter()
                .any(|&i| guide[i].label == "Save word")
        );
        assert_eq!(hits("popup long-press").is_empty(), !android);
        assert_eq!(
            hits("jump here")
                .iter()
                .any(|&i| guide[i].label == "Jump here"),
            !android
        );
        assert!(hits("   ").is_empty());
        assert!(hits("zz-no-such-control").is_empty());
    }
}

fn files(dir: &Path, ext: &str, visit: &mut impl FnMut(&Path, &str)) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            files(&path, ext, visit);
        } else if path.extension().is_some_and(|x| x == ext) {
            let source = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            visit(&path, &source);
        }
    }
}

#[test]
fn declared_buttons_and_icons_have_explanations() {
    // Match the public helper signatures, including controls with no icon. Check both
    // platforms independently so a desktop-only caption can't mask a missing mobile one.
    const GPUI: &str = r#"\b(?:button|compact_button|small_button|icon_text_button|menu_row|segmented_item|action_button|r_btn|chip|btn|tool|item|row|tab_button|switch_row|option_row|toggle_row|setting_toggle|check_row|toggle|switch|action|radio_row|small_btn|tool_button|pill_button|choice|button_with_icon)\(\s*(?:"[^"]*"|[a-z_]+|\([^()]{0,65}\))\s*,\s*(?:Some\()?"([^"{}\r\n]{1,90})"|\b(?:setting_row|option|choice_row|settings_row)\(\s*"([^"{}\r\n]{1,90})""#;
    const COMPOSE: &str = r#"\b(?:ActionRow|SheetRow|MenuRow|BiliMenuRow|ReviewButton|BottomButton|EditLink|ChoiceRow|ToggleRow|PreferenceRow|SettingRow|SwitchRow|SettingsSwitch|GlyphButton|GlyphToggle|ReviewAction|SheetAction|OptionSwitch|ToggleSetting|ChoiceChip|SwitchSetting|OptionRow|RadioRow|SettingToggle|PickOne|SheetButton|ReviewSwitch|SettingSwitch|SettingChoice|ActionChip|DropItem|LabeledSwitch|ReviewToggle|OptionToggle|NumberStepper|SettingSlider|ToggleLine|SwitchLine|OptionCheck|StepRow|SettingItem|PreferenceSwitch|ActionButton|ReviewChoice|DetailRow|SwitchOption|EInkOption)\(\s*(?:Glyph\.\w+,\s*)?(?:title\s*=\s*)?"([^"$\r\n]{1,90})"|\b(?:Button|TextButton|OutlinedButton|FilledTonalButton)\s*\([^;]{0,350}?\)\s*\{\s*Text\("([^"$\r\n]{1,90})""#;
    const REPORTS: &str =
        r#"\b(?:button|action|btn|choice|turn|to|own|act|link_button)\(\s*"([^"{}\r\n]{1,90})""#;
    let glyph = Regex::new(r"\b(?:Icon::|Glyph\.)([A-Z][a-zA-Z]+)").unwrap();
    let mut missing = BTreeSet::new();
    for android in [false, true] {
        let catalog = controls(android);
        let icons: BTreeSet<_> = catalog
            .iter()
            .flat_map(|c| c.icons.split_whitespace().chain([c.topic]))
            .map(normal)
            .collect();
        let labels = catalog
            .iter()
            .map(|c| normal(&c.search))
            .collect::<Vec<_>>();
        let mut names = BTreeSet::new();
        let roots = if android {
            vec![
                ("android/app/src/main/java", "kt", COMPOSE),
                ("android/app/src/standard", "kt", COMPOSE),
                ("android/app/src/ereader", "kt", COMPOSE),
            ]
        } else {
            vec![("src/desktop", "rs", GPUI)]
        };
        for (dir, ext, pattern) in roots
            .into_iter()
            .chain([("crates/progress/src", "rs", REPORTS)])
        {
            let re = Regex::new(pattern).unwrap();
            files(&repo().join(dir), ext, &mut |path, source| {
                let source = source.split("#[cfg(test)]\nmod tests").next().unwrap();
                for hit in glyph.captures_iter(source) {
                    let name = &hit[1];
                    if name != "ALL" && !icons.contains(&normal(name)) {
                        missing.insert(format!("{}: {name}", path.display()));
                    }
                }
                for hit in re.captures_iter(source) {
                    let label = hit.iter().skip(1).flatten().next().unwrap().as_str();
                    // The local catch-up option helper takes a widget ID first.
                    if label.starts_with("catchup-") && path.ends_with("catchup.rs") {
                        continue;
                    }
                    let key = normal(label);
                    if key.is_empty() {
                        continue;
                    }
                    if !labels.iter().any(|s| s.contains(&key)) {
                        missing.insert(format!("{}: {label}", path.display()));
                    }
                    names.insert(label.to_string());
                }
            });
        }
        println!(
            "{} distinct literal labels (Android = {android})",
            names.len()
        );
    }
    assert!(
        missing.is_empty(),
        "Explain these controls in help.txt:\n{}",
        missing.into_iter().collect::<Vec<_>>().join("\n")
    );
}
