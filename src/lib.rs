extern crate self as hanstat;

/// Toolkit-agnostic wakeup callback passed to background workers.
pub type Repaint = std::sync::Arc<dyn Fn() + Send + Sync>;

/// No-op wakeup callback (for tests or polled UIs).
pub fn noop_repaint() -> Repaint {
    std::sync::Arc::new(|| {})
}

pub mod analyze;
pub mod anki;
pub mod anki_connect;
pub mod book_cache;
pub mod books;
pub mod cache;
pub use hanstat_reading_core::chars;
pub mod child_guard;
pub mod data_dir;
pub mod dict;
pub use hanstat_analysis::discover;
pub mod extract;
pub mod gpu;
pub mod history;
pub mod japanese;
pub mod known;
pub mod korean;
#[cfg(feature = "lastingtales")]
pub mod lastingtales;
pub use hanstat_analysis::lexicon;
pub mod comics;
pub mod covers;
pub mod library_columns;
pub mod llm;
pub mod models;
pub mod ocr;
pub mod plan;
pub mod portal;
pub mod profile;
pub mod progress_history;
pub mod reading_stats;
pub mod saver;
pub use hanstat_reading_core::script;
pub mod search;
pub mod secret;
pub mod seg_llm;
pub mod segment;
pub mod series;
pub mod settings;
pub mod study_list;
pub mod style;
pub mod style_scale;
pub mod update;

/// Pure-Rust DuChinese API, data model, EPUB builder, and record store.
#[path = "duchinese"]
pub mod duchinese_core {
    pub mod api;
    pub mod data;
    pub mod epub;
    pub mod store;

    /// `2026-11-20…` as seconds since the Unix epoch (that day's UTC midnight).
    pub fn date_secs(date: &str) -> Option<u64> {
        let d = date.get(..10)?;
        let mut it = d.split('-');
        let y: i64 = it.next()?.parse().ok()?;
        let m: i64 = it.next()?.parse().ok()?;
        let day: i64 = it.next()?.parse().ok()?;
        if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
            return None;
        }
        let days = crate::reading_stats::days_from_civil(y, m, day);
        u64::try_from(days * 86_400).ok()
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn dates() {
            assert_eq!(super::date_secs("1970-01-02T00:00:00Z"), Some(86_400));
            assert_eq!(super::date_secs("2026-11-20"), Some(1_795_132_800));
            assert_eq!(super::date_secs("soon"), None);
        }
    }
}

/// Pure-Rust JJWXC client, VIP font decoder, EPUB 3 builder, store, and WebView helper.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "jjwxc"]
pub mod jjwxc_core {
    pub mod client;
    pub mod epub;
    pub mod font;
    pub mod store;
    pub mod web;
    #[cfg(target_os = "linux")]
    pub mod web_gtk;
    #[cfg(target_os = "macos")]
    pub(crate) mod web_mac;
}

/// Pure-Rust Gongzicp (长佩文学) client and chapter store.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "gongzicp"]
pub mod gongzicp_core {
    pub mod client;
    pub mod store;
}

/// Pure-Rust Myrics (米國度) client and chapter store.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "myrics"]
pub mod myrics_core {
    pub mod client;
    pub mod store;
}

#[cfg(target_os = "linux")]
pub mod web_page;

/// Pure-Rust Slow Chinese archive scraper, timing verifier, and EPUB 3 + SMIL builder.
#[path = "slow_chinese/core.rs"]
pub mod slow_chinese_core;

/// Pure-Rust 두루책방 (Duru) catalogue & SHA-256 verified downloader.
pub mod duru_core;

/// Pure-Rust Read Aloud core: Azure REST, encrypted key, local GPU Qwen3-TTS,
/// Ogg Opus codec, and WSOLA pitch-preserving audio output.
#[path = "reader/tts"]
pub mod tts_core {
    pub mod audio;
    pub mod azure;
    pub mod key;
    pub mod local;
    pub mod opus;
    pub mod system;
}

/// Pure-Rust Android LAN sync protocol (TLS 1.3, mDNS, peers, revisions, saved items).
#[path = "android_lan"]
pub mod android_lan_core {
    pub mod mdns;
    pub mod pake;
    pub mod peers;
    pub mod revisions;
    pub mod saved;
    pub mod seal;
    pub mod server;
    pub mod tombstones;
    pub mod transport;
}

/// Read a user dictionary: one word per line; anything after the first
/// whitespace (jieba-style frequency/tag) is ignored; `#` starts a comment.
pub fn read_user_dict(path: &std::path::Path) -> Result<Vec<String>, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("Cannot read dictionary {}: {e}", path.display()))?;
    let (text, _, _, _) = extract::txt::decode(&bytes, extract::EncodingChoice::Auto);
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_whitespace().next().map(str::to_owned))
        .collect())
}

/// Where the app keeps the forced words: `dictionary.txt` in the app folder,
/// in the format [`read_user_dict`] reads, so the file also works with
/// `hanstat-cli --dict`.
pub fn user_dict_path() -> std::path::PathBuf {
    models::app_dir().join("dictionary.txt")
}

/// The app's saved forced words (none if the file doesn't exist), with a
/// warning if it exists but can't be read.
pub fn load_user_dict() -> (Vec<String>, Option<String>) {
    load_user_dict_from(&user_dict_path())
}

fn load_user_dict_from(p: &std::path::Path) -> (Vec<String>, Option<String>) {
    if !p.exists() {
        return (Vec::new(), None);
    }
    match read_user_dict(p) {
        Ok(mut w) => {
            let mut seen = std::collections::HashSet::new();
            w.retain(|x| seen.insert(x.clone()));
            (w, None)
        }
        Err(e) => (Vec::new(), Some(e)),
    }
}

/// Save the forced words (an empty list removes the file).
pub fn save_user_dict(words: &[String]) -> Result<(), String> {
    save_user_dict_to(&user_dict_path(), words)
}

fn save_user_dict_to(p: &std::path::Path, words: &[String]) -> Result<(), String> {
    let err = |e: std::io::Error| format!("Cannot save {}: {e}", p.display());
    if words.is_empty() {
        return match std::fs::remove_file(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(err(e)),
            _ => Ok(()),
        };
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(err)?;
    }
    let mut text = String::from(
        "# 夜读 forced words: each is always counted as one word. One per line; # starts a comment.\n",
    );
    for w in words {
        text.push_str(w);
        text.push('\n');
    }
    std::fs::write(p, text).map_err(err)
}

#[cfg(test)]
mod tests {
    #[test]
    fn user_dict_round_trip() {
        let dir = std::env::temp_dir().join(format!("hanstat-dict-{}", std::process::id()));
        let p = dir.join("sub").join("dictionary.txt");
        let words: Vec<String> = ["蒋舸", "林原", "蒋舸"].map(str::to_owned).to_vec();
        super::save_user_dict_to(&p, &words).unwrap();
        let (back, warn) = super::load_user_dict_from(&p);
        assert_eq!(back, ["蒋舸", "林原"]);
        assert!(warn.is_none());
        assert_eq!(
            super::read_user_dict(&p).unwrap().len(),
            3,
            "the format --dict reads"
        );
        super::save_user_dict_to(&p, &[]).unwrap();
        assert!(!p.exists());
        assert_eq!(super::load_user_dict_from(&p), (Vec::new(), None));
        let _ = std::fs::remove_dir_all(dir);
    }
}
