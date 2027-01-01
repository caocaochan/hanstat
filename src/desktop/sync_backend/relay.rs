//! What this computer has no use for but passes on: a phone may reach other
//! devices only through it, and would otherwise get its own choice back
//! shortened.

use super::*;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Relay {
    /// The layouts of phones and e-readers, with the time each was set.
    layouts: BTreeMap<String, (lan::FormFactorLayoutSettings, u64)>,
    android_shortcuts: Option<(BTreeMap<String, String>, u64)>,
    /// Books set to Traditional Chinese, with the time of their options.
    traditional: BTreeMap<String, u64>,
    /// Dictionaries folded in the popup that aren't here.
    collapsed: BTreeSet<String>,
    /// The synced dictionary order, with those that aren't here.
    dict_order: Vec<String>,
    /// Of `dict_order`, the ones that aren't here and are turned off.
    dicts_off: BTreeSet<String>,
}

impl Relay {
    fn path() -> PathBuf {
        hanstat::models::app_dir().join("sync-relay.json")
    }

    pub fn load() -> Self {
        hanstat::saver::load_json(&Self::path()).unwrap_or_default()
    }

    pub fn update(f: impl FnOnce(&mut Self)) -> Result<(), String> {
        static LOCK: Mutex<()> = Mutex::new(());
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = Self::load();
        let mut new = old.clone();
        f(&mut new);
        if new == old {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&new).map_err(|e| e.to_string())?;
        hanstat::saver::write(&Self::path(), bytes)
    }

    /// Keep what is newer in `settings` than what is known here.
    pub fn take(&mut self, settings: &PortableSettings, prefs: &PeerSyncPrefs) {
        if prefs.direction || prefs.typography {
            for (form, layout) in &settings.layout_by_form {
                let at = settings.edit_time(&format!("layout:{form}"));
                let known = self.layouts.get(form).map_or(0, |l| l.1);
                if form != "desktop" && at > known {
                    self.layouts.insert(form.clone(), (*layout, at));
                }
            }
        }
        if prefs.shortcuts
            && let Some((keys, at)) = settings
                .shortcuts
                .as_ref()
                .and_then(lan::ShortcutsSync::effective_android)
        {
            let known = self.android_shortcuts.as_ref().map_or(0, |s| s.1);
            if at > known {
                self.android_shortcuts = Some((keys.clone(), at));
            }
        }
    }

    /// Put it beside this computer's own settings.
    pub fn give(&self, settings: &mut PortableSettings, prefs: &PeerSyncPrefs) {
        if prefs.direction || prefs.typography {
            for (form, (layout, at)) in &self.layouts {
                settings.layout_by_form.insert(form.clone(), *layout);
                settings.updated_at.insert(format!("layout:{form}"), *at);
            }
        }
        if let Some(own) = &mut settings.shortcuts
            && let Some((keys, at)) = &self.android_shortcuts
        {
            own.android_reader_shortcuts = Some(keys.clone());
            own.android_updated_at = *at;
        }
    }

    pub fn take_options(&mut self, id: &str, options: &BookOptions) {
        if options.traditional == Some(true) {
            self.traditional.insert(id.to_owned(), options.updated_at);
        } else if options.updated_at > self.traditional.get(id).copied().unwrap_or(0) {
            self.traditional.remove(id);
        }
    }

    /// Whether the phone that set these options of book `id` chose Traditional.
    pub fn traditional(&self, id: &str, options_at: u64) -> Option<bool> {
        (self.traditional.get(id) == Some(&options_at)).then_some(true)
    }

    pub fn take_collapsed(&mut self, all: &[String], here: impl Fn(&str) -> bool) {
        self.collapsed = all.iter().filter(|t| !here(t)).cloned().collect();
    }

    /// `own` and the folded ones of `own_all` that aren't here.
    pub fn give_collapsed(&self, own: &mut Vec<String>, here: impl Fn(&str) -> bool) {
        own.extend(self.collapsed.iter().filter(|t| !here(t)).cloned());
    }

    pub fn take_dictionaries(&mut self, cfg: &DictionaryConfig, order: bool, enabled: bool) {
        if order {
            self.dict_order.clone_from(&cfg.ordered_titles);
        }
        if enabled {
            let on: HashSet<&String> = cfg.enabled_titles.iter().collect();
            self.dicts_off = cfg
                .ordered_titles
                .iter()
                .filter(|t| !on.contains(t))
                .cloned()
                .collect();
        }
    }

    /// Put the synced dictionaries that aren't here back where they were, each
    /// after the one it followed.
    pub fn give_dictionaries(&self, cfg: &mut DictionaryConfig) {
        let key = |t: &str| lan::dict_title_key(t).to_owned();
        let here: HashSet<String> = cfg.ordered_titles.iter().map(|t| key(t)).collect();
        let mut before: Option<String> = None;
        for title in &self.dict_order {
            if !here.contains(&key(title)) && cfg.ordered_titles.len() < lan::MAX_DICTIONARIES {
                let after = before
                    .as_ref()
                    .and_then(|b| cfg.ordered_titles.iter().position(|t| key(t) == *b));
                cfg.ordered_titles
                    .insert(after.map_or(0, |i| i + 1), title.clone());
                if !self.dicts_off.contains(title) {
                    cfg.enabled_titles.push(title.clone());
                }
            }
            before = Some(key(title));
        }
    }
}

fn left_places_path() -> PathBuf {
    hanstat::models::app_dir().join("left-places.json")
}

/// The places this computer left for later ones of other devices.
pub fn left_places() -> lan::LeftPlaces {
    let mut places: lan::LeftPlaces =
        hanstat::saver::load_json(&left_places_path()).unwrap_or_default();
    places.prune(now_unix_ms());
    places
}

pub fn update_left_places<R>(f: impl FnOnce(&mut lan::LeftPlaces) -> R) -> R {
    static LOCK: Mutex<()> = Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let old = left_places();
    let mut new = old.clone();
    let result = f(&mut new);
    if new != old
        && let Ok(bytes) = serde_json::to_vec(&new)
    {
        let _ = hanstat::saver::write(&left_places_path(), bytes);
    }
    result
}

/// Move the book back to the place this computer left. It is the newest place
/// then, and every other device follows.
pub fn go_back_to_left_place(
    left: &lan::LeftPlace,
    book_path: Option<&std::path::Path>,
) -> Result<(), String> {
    let path = book_path.ok_or("The file of the book isn’t on this computer.")?;
    let (offset, _) = hanstat::android_lan_core::transport::read_position(
        path,
        &left.book_id,
        &left.place,
        None,
    )?;
    let at = left.place.locator;
    reading_stats::set_left_at_progress(
        &left.book_id,
        at.spine as usize,
        offset,
        Some(at.source),
        left.place.finished.then_some(1.0),
    );
    reading_stats::save()?;
    Revisions::update(|revs| revs.get(&left.book_id))?;
    update_left_places(|places| places.remove(&left.book_id));
    Ok(())
}
