//! Pure GitHub Releases version/metadata parsing and `CHANGELOG.md` parser
//! shared by desktop (`src/update.rs`, `src/desktop/views/extra_modals.rs`) and
//! Android (`UpdatesScreen.kt`).

use serde::Deserialize;

/// GitHub repository numeric ID (survives repository renames).
pub const REPO_ID: u64 = 1458135302;
/// Accepted `owner/name` repository slugs for release download URLs.
pub const REPOS: [&str; 2] = ["caocaochan/hanstat", "caocaochan/yedu"];
pub const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repositories/1458135302/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/caocaochan/hanstat/releases/latest";
pub const WEBSITE: &str = "https://github.com/caocaochan/hanstat";
/// Allowed HTTPS hosts when following GitHub release asset redirects.
pub const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Dated release version `yyyy.mm.dd.nn` (or legacy `(0, x, y, 0)`).
pub type Version = (u64, u64, u64, u64);

/// Parse `2026.11.18.00` (or `2026.11.15.0`) or legacy `v0.8.0`/`0.8.0`.
pub fn parse_version(s: &str) -> Option<Version> {
    let trimmed = s.trim();
    let stripped = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let parts: Vec<u64> = stripped
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    match parts[..] {
        [y, m, d, n] if (1..=12).contains(&m) && (1..=31).contains(&d) => Some((y, m, d, n)),
        [a, b, c] => Some((a, b, c, 0)),
        _ => None,
    }
}

/// Parse Cargo.toml SemVer `yyyy.Mdd.n` (`2026.1115.0` → `(2026, 11, 15, 0)`).
pub fn from_cargo_version(s: &str) -> Option<Version> {
    let mut it = s.trim().split('.').map(|p| p.parse::<u64>().ok());
    let (y, md, n) = (it.next()??, it.next()??, it.next()??);
    if it.next().is_some() {
        return None;
    }
    let (m, d) = (md / 100, md % 100);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d, n))
}

/// Format as `2026.11.15.00` (or legacy `0.8.0`).
pub fn format_version((a, b, c, n): Version) -> String {
    if a == 0 {
        format!("{a}.{b}.{c}")
    } else {
        format!("{a}.{b:02}.{c:02}.{n:02}")
    }
}

/// Normalize a display tag (`"v2026.12.16.01-beta"` → `"2026.12.16.01"`).
pub fn normalize_version_tag(raw: &str) -> String {
    let t = raw.trim();
    let t = t.strip_prefix('v').unwrap_or(t);
    t.split('-').next().unwrap_or(t).trim().to_owned()
}

/// Whether `host` is on the HTTPS release download allowlist.
pub fn is_allowed_download_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    ALLOWED_DOWNLOAD_HOSTS.iter().any(|&a| a == h)
}

/// Whether `url` is a canonical release asset download URL for this repository.
pub fn is_repo_asset_url(url: &str, tag: &str, asset_name: &str) -> bool {
    REPOS.iter().any(|repo| {
        url == format!("https://github.com/{repo}/releases/download/{tag}/{asset_name}")
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedRelease {
    pub version: Version,
    pub tag: String,
    pub notes: String,
    pub asset_name: String,
    pub download_url: String,
    pub sha256_url: Option<String>,
    pub sha256_digest: Option<String>,
    pub size: u64,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    size: u64,
    browser_download_url: String,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    digest: Option<String>,
}

/// Parse GitHub's `releases/latest` JSON response for a target `asset_name`.
///
/// Enforces:
/// - not `draft` and not `prerelease`
/// - recognized dated/legacy version tag
/// - asset URL strictly matches one of [`REPOS`]
/// - if `state` is present on the asset, it must be `"uploaded"`
/// - extracts inline GitHub `digest: "sha256:..."` when valid AND optional `<asset_name>.sha256` sidecar URL.
pub fn parse_github_release(
    json: &str,
    asset_name: &str,
    require_sha256_sidecar: bool,
) -> Result<ParsedRelease, String> {
    let r: ApiRelease =
        serde_json::from_str(json).map_err(|e| format!("Unexpected GitHub response: {e}"))?;
    if r.draft || r.prerelease {
        return Err(format!("{} is not a final release", r.tag_name));
    }
    let version = parse_version(&r.tag_name)
        .ok_or_else(|| format!("Unrecognised release tag {:?}", r.tag_name))?;
    let find = |name: &str| {
        r.assets.iter().find(|a| {
            a.name == name
                && is_repo_asset_url(&a.browser_download_url, &r.tag_name, name)
                && a.state.as_deref().is_none_or(|s| s == "uploaded")
        })
    };
    let asset =
        find(asset_name).ok_or_else(|| format!("Release {} has no {asset_name}", r.tag_name))?;
    let sha_name = format!("{asset_name}.sha256");
    let sha_sidecar = find(&sha_name).map(|a| a.browser_download_url.clone());
    if require_sha256_sidecar && sha_sidecar.is_none() {
        return Err(format!("Release {} has no {sha_name}", r.tag_name));
    }
    let sha256_digest = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|h| h.to_ascii_lowercase());
    Ok(ParsedRelease {
        version,
        tag: r.tag_name,
        notes: r.body.unwrap_or_default().trim().to_owned(),
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        sha256_url: sha_sidecar,
        sha256_digest,
        size: asset.size,
    })
}

/// Extract the lowercase 64-hex SHA-256 hash for `file` from a `sha256sum` text file.
pub fn parse_sha256_file(text: &str, file: &str) -> Result<String, String> {
    let text = text.trim_start_matches('\u{feff}');
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(hash), Some(name)) = (parts.next(), parts.next())
            && name.trim_start_matches('*') == file
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    Err(format!(
        "No SHA-256 for {file} in the release's checksum file"
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangelogSection {
    pub heading: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangelogRelease {
    pub version_str: String,
    pub version: Option<Version>,
    pub date: String,
    pub heading: String,
    pub sections: Vec<ChangelogSection>,
}

/// Parse Keep-a-Changelog Markdown (`## [version] - date`, `### Section`,
/// `- ` / `* ` bullets with nested sub-bullets preserved as `\n  • ...`).
pub fn parse_changelog(markdown: &str) -> Vec<ChangelogRelease> {
    let mut releases = Vec::new();
    let mut cur_ver: Option<(String, Option<Version>, String, String)> = None;
    let mut cur_sections: Vec<ChangelogSection> = Vec::new();
    let mut cur_sec_heading: Option<String> = None;
    let mut cur_items: Vec<String> = Vec::new();

    let flush_section = |sec_heading: &mut Option<String>,
                         items: &mut Vec<String>,
                         sections: &mut Vec<ChangelogSection>| {
        if let Some(h) = sec_heading.take()
            && !items.is_empty()
        {
            sections.push(ChangelogSection {
                heading: h,
                items: std::mem::take(items),
            });
        } else {
            items.clear();
        }
    };

    let flush_release = |ver: &mut Option<(String, Option<Version>, String, String)>,
                         sec_heading: &mut Option<String>,
                         items: &mut Vec<String>,
                         sections: &mut Vec<ChangelogSection>,
                         out: &mut Vec<ChangelogRelease>| {
        flush_section(sec_heading, items, sections);
        if let Some((version_str, version, date, heading)) = ver.take()
            && !sections.is_empty()
        {
            out.push(ChangelogRelease {
                version_str,
                version,
                date,
                heading,
                sections: std::mem::take(sections),
            });
        } else {
            sections.clear();
        }
    };

    for raw_line in markdown.lines() {
        let line = raw_line.trim_end();
        if let Some(rest) = line.strip_prefix("## ") {
            let rest = rest.trim();
            if let Some(after_open) = rest.strip_prefix('[')
                && let Some((v, tail)) = after_open.split_once(']')
            {
                flush_release(
                    &mut cur_ver,
                    &mut cur_sec_heading,
                    &mut cur_items,
                    &mut cur_sections,
                    &mut releases,
                );
                let v = v.trim().to_owned();
                let parsed = parse_version(&v);
                if parsed.is_some() {
                    let date = tail
                        .trim()
                        .strip_prefix('-')
                        .map(str::trim)
                        .unwrap_or("")
                        .to_owned();
                    let heading = rest.replace(['[', ']'], "");
                    cur_ver = Some((v, parsed, date, heading));
                }
                continue;
            }
        }
        if cur_ver.is_none() {
            continue;
        }
        if let Some(sec) = line.strip_prefix("### ") {
            flush_section(&mut cur_sec_heading, &mut cur_items, &mut cur_sections);
            let h = sec.trim();
            if !h.is_empty() {
                cur_sec_heading = Some(h.to_owned());
            }
            continue;
        }
        let trimmed = line.trim_start();
        if let Some(body) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let indent = line.len() - trimmed.len();
            let text = body.trim();
            if !text.is_empty() {
                if cur_sec_heading.is_none() {
                    cur_sec_heading = Some("Changes".to_owned());
                }
                if indent >= 2 && !cur_items.is_empty() {
                    if let Some(last) = cur_items.last_mut() {
                        last.push_str("\n  • ");
                        last.push_str(text);
                    }
                } else {
                    cur_items.push(text.to_owned());
                }
            }
        }
    }
    flush_release(
        &mut cur_ver,
        &mut cur_sec_heading,
        &mut cur_items,
        &mut cur_sections,
        &mut releases,
    );
    releases
}

/// Return releases in `(previous, current]` (up to `max_count`), comparing numerically
/// when both parse as [`Version`] and falling back to normalized tag matching otherwise.
pub fn releases_since(
    all: &[ChangelogRelease],
    previous: Option<&str>,
    current: &str,
    max_count: usize,
) -> Vec<ChangelogRelease> {
    let Some(prev_raw) = previous else {
        return Vec::new();
    };
    let prev_norm = normalize_version_tag(prev_raw);
    let curr_norm = normalize_version_tag(current);
    if prev_norm.is_empty() || curr_norm.is_empty() || prev_norm == curr_norm {
        return Vec::new();
    }
    if let (Some(pv), Some(cv)) = (parse_version(&prev_norm), parse_version(&curr_norm)) {
        if pv >= cv {
            return Vec::new();
        }
        return all
            .iter()
            .filter(|r| r.version.is_some_and(|v| pv < v && v <= cv))
            .take(max_count)
            .cloned()
            .collect();
    }
    let mut out = Vec::new();
    for rel in all {
        if normalize_version_tag(&rel.version_str) == prev_norm {
            break;
        }
        out.push(rel.clone());
        if out.len() >= max_count {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions_and_changelog_with_sub_bullets() {
        assert_eq!(parse_version("2026.12.16.01"), Some((2026, 12, 16, 1)));
        assert_eq!(parse_version("v0.7.1"), Some((0, 7, 1, 0)));
        assert_eq!(from_cargo_version("2026.1216.1"), Some((2026, 12, 16, 1)));
        assert_eq!(format_version((2026, 12, 16, 1)), "2026.12.16.01");

        let md = "\
## [Unreleased]
- ignored
## [2026.12.16.01] - 2026-12-16
### Added
- **Shared** core
  - Sub item
## [2026.12.15.00] - 2026-12-15
### Fixed
* Bug fix
";
        let rels = parse_changelog(md);
        assert_eq!(rels.len(), 2);
        assert_eq!(rels[0].date, "2026-12-16");
        assert_eq!(
            rels[0].sections[0].items[0],
            "**Shared** core\n  • Sub item"
        );
        let newer = releases_since(&rels, Some("2026.12.15.00"), "2026.12.16.01", 5);
        assert_eq!(newer.len(), 1);
        assert_eq!(newer[0].version_str, "2026.12.16.01");
    }

    #[test]
    fn github_release_validates_repo_state_and_digest() {
        let json = r#"{
            "tag_name": "2026.12.16.01",
            "body": "Notes",
            "draft": false,
            "prerelease": false,
            "assets": [{
                "name": "yedu-arm64.apk",
                "size": 12345,
                "state": "uploaded",
                "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "browser_download_url": "https://github.com/caocaochan/hanstat/releases/download/2026.12.16.01/yedu-arm64.apk"
            }]
        }"#;
        let parsed = parse_github_release(json, "yedu-arm64.apk", false).unwrap();
        assert_eq!(parsed.version, (2026, 12, 16, 1));
        assert!(parsed.sha256_digest.is_some());
    }
}
