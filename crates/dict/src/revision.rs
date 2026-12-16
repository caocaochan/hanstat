//! Whether a dictionary's announced revision is newer than the installed one.
//!
//! Pure dot-separated integers (`2026.9.1` → `2026.10.1.1`, `1.0` == `1`) are
//! compared part by part as numbers (missing trailing parts are 0). Other
//! revisions (`2026-11-16`, `2026-11-13T14:02:01Z`, `v2.2` → `v2.10`,
//! `1.0.0-alpha` → `1.0.0-beta`) are compared naturally by alternating numeric
//! and non-numeric chunks.

use std::cmp::Ordering;

fn dotted(s: &str) -> Option<Vec<u64>> {
    if s.is_empty() {
        return None;
    }
    s.split('.')
        .map(|p| {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                None
            } else {
                p.parse().ok()
            }
        })
        .collect()
}

fn natural_chunks(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let digit = bytes[i].is_ascii_digit();
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() == digit {
            i += 1;
        }
        out.push(&s[start..i]);
    }
    out
}

fn cmp_ascii_num(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// `latest` is newer than `current`.
pub fn is_newer(current: &str, latest: &str) -> bool {
    let (c, l) = (current.trim(), latest.trim());
    if l.is_empty() || c == l {
        return false;
    }
    if c.is_empty() {
        return true;
    }
    if let (Some(a), Some(b)) = (dotted(c), dotted(l)) {
        let n = a.len().max(b.len());
        for i in 0..n {
            let (x, y) = (
                a.get(i).copied().unwrap_or(0),
                b.get(i).copied().unwrap_or(0),
            );
            match x.cmp(&y) {
                Ordering::Less => return true,
                Ordering::Greater => return false,
                Ordering::Equal => {}
            }
        }
        return false;
    }
    let ta = natural_chunks(c);
    let tb = natural_chunks(l);
    for (pa, pb) in ta.iter().zip(tb.iter()) {
        if pa == pb {
            continue;
        }
        let da = pa.as_bytes()[0].is_ascii_digit();
        let db = pb.as_bytes()[0].is_ascii_digit();
        let ord = if da && db {
            cmp_ascii_num(pa, pb)
        } else {
            pa.cmp(pb)
        };
        return ord == Ordering::Less;
    }
    ta.len() < tb.len()
}

/// Index files are a few hundred bytes; anything larger is not one.
pub const MAX_INDEX_BYTES: u64 = 1 << 20;
/// No dictionary zip is larger than 8 GiB.
pub const MAX_ZIP_BYTES: u64 = 8 << 30;

/// What a dictionary's remote `indexUrl` announces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteIndex {
    pub revision: String,
    /// The zip to download; the dictionary's own `downloadUrl` if absent.
    pub download_url: Option<String>,
}

/// Parse a remote Yomitan `index.json`: accepts both string and numeric JSON
/// `revision` fields, and validates `downloadUrl` (`https://` when `https_only`).
pub fn parse_remote_index(text: &str, https_only: bool) -> Result<RemoteIndex, String> {
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("not a dictionary index ({e})"))?;
    let revision = match v.get("revision") {
        Some(serde_json::Value::String(r)) if !r.trim().is_empty() => r.trim().to_owned(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => return Err("the index has no revision".into()),
    };
    let download_url = match v.get("downloadUrl") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(u))
            if crate::import::valid_url(u) && (!https_only || u.starts_with("https://")) =>
        {
            Some(u.clone())
        }
        Some(_) => return Err("the index's downloadUrl is not a web address".into()),
    };
    Ok(RemoteIndex {
        revision,
        download_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The revision formats of the dictionaries in `dicts/` (2026-11-18).
    #[test]
    fn real_formats() {
        assert!(is_newer("2026-11-16", "2026-11-17"), "CC-CEDICT");
        assert!(!is_newer("2026-11-17", "2026-11-16"));
        assert!(!is_newer("2026-11-16", "2026-11-16"));
        assert!(is_newer("2026-11-13T14:02:01Z", "2026-11-14T00:00:00Z"));
        assert!(!is_newer("2026-11-13T14:02:01Z", "2026-11-13T14:02:01Z"));
        assert!(
            is_newer("2026.11.16.3", "2026.11.16.10"),
            "numbers, not strings"
        );
        assert!(!is_newer("2026.11.16.10", "2026.11.16.3"));
        assert!(is_newer("2026.11.08.2.3.1", "2026.11.08.2.3.2"));
        assert!(is_newer("2025.12.13.9.1", "2026.1.2"), "different lengths");
        assert!(
            is_newer("2026.9.1", "2026.10.1.1"),
            "Yomitan misses this one"
        );
        assert!(!is_newer("2026.10.1.1", "2026.9.1"));
        assert!(!is_newer("1.0", "1"), "missing parts are 0");
        assert!(!is_newer("1", "1.0"), "missing parts are 0");
        assert!(is_newer("2023.7.11.7.1", "2023.7.11.7.2"));
        assert!(!is_newer("2026.09.06", "2026.09.06"));
        assert!(!is_newer("2026.04.10", ""));
        assert!(is_newer("", "1"));
    }

    #[test]
    fn prefixed_and_non_numeric_revisions_compare_naturally() {
        assert!(is_newer("v1", "v2"));
        assert!(is_newer("v2", "v10"));
        assert!(is_newer("v2.2", "v2.10"));
        assert!(!is_newer("v2.10", "v2.2"));
        assert!(is_newer("1.0.0-alpha", "1.0.0-beta"));
    }
}
