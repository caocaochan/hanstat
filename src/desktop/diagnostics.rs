use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

fn crash_path() -> PathBuf {
    hanstat::models::app_dir().join("logs/last_crash.txt")
}

/// Write the first panic of this run fresh and append up to two follow-up panics
/// (e.g. a `panic in a function that cannot unwind` abort across an FFI boundary)
/// so the root-cause panic is never overwritten.
fn record_crash_report(path: &Path, report: &str, seen: &AtomicUsize) {
    let n = seen.fetch_add(1, Ordering::SeqCst);
    if n >= 3 {
        return;
    }
    let Some(dir) = path.parent() else {
        return;
    };
    let _ = fs::create_dir_all(dir);
    if n == 0 {
        let _ = fs::write(path, report);
    } else if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "\n--- secondary panic ---\n{report}");
    }
}

pub fn install_panic_log() {
    static SEEN: AtomicUsize = AtomicUsize::new(0);
    let path = crash_path();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The normal saver may be deferred, or the panic may have occurred inside it.
        let report = format!(
            "夜读 {} · {} {} · Unix time {}\nThread {}\n{info}\n{}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            crate::store::now_unix(),
            std::thread::current().name().unwrap_or("unnamed"),
            std::backtrace::Backtrace::force_capture(),
        );
        record_crash_report(&path, &report, &SEEN);
        previous(info);
    }));
}

pub fn last_crash() -> Option<String> {
    fs::read_to_string(crash_path()).ok()
}

pub fn clear_crash() -> std::io::Result<()> {
    fs::remove_file(crash_path())
}

#[derive(Default)]
pub struct Usage {
    pub categories: BTreeMap<&'static str, u64>,
    pub incomplete: bool,
}

impl Usage {
    pub fn scan() -> Self {
        let mut usage = Usage::default();
        let app = hanstat::models::app_dir();
        let cache = hanstat::models::cache_dir();
        let analysis = hanstat::cache::Cache::default_dir();
        usage.walk(&app, &analysis, None);
        if cache != app {
            usage.walk(&cache, &analysis, None);
        }
        let bytes = hanstat::cache::Cache::at(analysis).usage().1;
        usage.categories.insert("Analysis cache", bytes);
        usage
    }

    fn walk(&mut self, root: &Path, analysis: &Path, category: Option<&'static str>) {
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) => {
                self.incomplete |= e.kind() != std::io::ErrorKind::NotFound;
                return;
            }
        };
        for item in entries {
            let Ok(entry) = item else {
                self.incomplete = true;
                continue;
            };
            let path = entry.path();
            if path == analysis {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                self.incomplete = true;
                continue;
            };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    continue;
                } // Reparse points, including junctions.
            }
            let label =
                category.unwrap_or_else(|| match entry.file_name().to_str().unwrap_or_default() {
                    "books" | "DuChinese books" | "covers" | "covers-large" => "Books and covers",
                    "dictionaries" => "Dictionaries",
                    "fonts" | "vn-backgrounds" => "Custom fonts and backgrounds",
                    "models" => "Downloaded models and fonts",
                    "tts" | "gpui-tts-cache" | "voice-previews" => "Audio",
                    "duchinese" | "jjwxc" | "duru" | "slow-chinese" => "Catalogues",
                    "review.db" | "review.db-wal" | "review.db-shm" => "Review cards",
                    "review-media" => "Review media",
                    "review-backups" => "Review backups",
                    _ => "Profile and other files",
                });
            if meta.is_dir() {
                self.walk(&path, analysis, Some(label));
            } else if meta.is_file() {
                *self.categories.entry(label).or_default() += meta.len();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_nested_files_once_and_leaves_analysis_to_cache() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("books/id")).unwrap();
        fs::write(root.join("books/id/book.txt"), b"abcd").unwrap();
        fs::create_dir(root.join("cache")).unwrap();
        fs::write(root.join("cache/analysis.json.gz"), b"test").unwrap();
        fs::write(root.join("settings.json"), b"{}").unwrap();
        let mut usage = Usage::default();
        usage.walk(root, &root.join("cache"), None);
        assert_eq!(usage.categories["Books and covers"], 4);
        assert_eq!(usage.categories.values().sum::<u64>(), 6);
        assert!(!usage.incomplete);
    }

    #[test]
    fn secondary_panic_appends_instead_of_overwriting_root_cause() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs/last_crash.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "stale crash from previous run").unwrap();

        let seen = AtomicUsize::new(0);
        record_crash_report(&path, "first panic: BorrowMutError", &seen);
        record_crash_report(&path, "second panic: cannot unwind", &seen);
        record_crash_report(&path, "third panic", &seen);
        record_crash_report(&path, "fourth panic ignored", &seen);

        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("stale crash"));
        assert!(text.contains("first panic: BorrowMutError"));
        assert!(text.contains("--- secondary panic ---"));
        assert!(text.contains("second panic: cannot unwind"));
        assert!(text.contains("third panic"));
        assert!(!text.contains("fourth panic ignored"));
    }
}
