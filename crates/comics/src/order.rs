//! Page order, and which files of a comic are pages.

use std::cmp::Ordering;

/// Names in the order people number pages: 2 before 10, letter case ignored,
/// folder by folder.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.split('/'), b.split('/'));
    loop {
        let order = match (x.next(), y.next()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(p), Some(q)) => part(p, q),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

fn part(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.len().cmp(&b.len());
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let number = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
            let (n, m) = (number(a), number(b));
            let (p, q) = (
                a[..n].trim_start_matches('0'),
                b[..m].trim_start_matches('0'),
            );
            let order = p.len().cmp(&q.len()).then_with(|| p.cmp(q));
            if order != Ordering::Equal {
                return order;
            }
            (a, b) = (&a[n..], &b[m..]);
        } else {
            let order = x.to_lowercase().cmp(y.to_lowercase());
            if order != Ordering::Equal {
                return order;
            }
            (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]);
        }
    }
}

/// Files that systems and tools leave beside the pages.
pub fn is_junk(path: &str) -> bool {
    path.split('/').any(|p| {
        p.starts_with('.')
            || ["__MACOSX", "Thumbs.db", "desktop.ini", "@eaDir"]
                .iter()
                .any(|j| p.eq_ignore_ascii_case(j))
    })
}

pub(crate) fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// `path` without its extension.
pub(crate) fn stem(path: &str) -> &str {
    let name = path.rfind('/').map_or(0, |i| i + 1);
    match path[name..].rfind('.') {
        Some(dot) if dot > 0 => &path[..name + dot],
        _ => path,
    }
}

pub fn is_picture(path: &str) -> bool {
    matches!(
        extension(path).as_str(),
        "jpg" | "jpeg" | "jpe" | "jfif" | "png" | "webp" | "gif" | "bmp" | "jxl" | "avif"
    )
}

/// How many leading folders all of `paths` share.
pub(crate) fn shared_root<'a>(paths: impl IntoIterator<Item = &'a str>) -> usize {
    let mut paths = paths.into_iter();
    let Some(first) = paths.next() else { return 0 };
    let folder = |p: &'a str| p.rfind('/').map_or("", |i| &p[..=i]);
    let mut root = folder(first);
    for p in paths {
        while !p.starts_with(root) {
            root = folder(root.strip_suffix('/').unwrap_or(""));
        }
    }
    root.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_sort_as_people_number_them() {
        let mut names = [
            "Vol 1/ch10/1.jpg",
            "Vol 1/ch2/010.jpg",
            "Vol 1/ch2/9b.jpg",
            "Vol 1/ch2/9.jpg",
            "Vol 1/ch2/9a.JPG",
            "vol 1/ch2/009c.jpg",
            "Vol 1/cover.jpg",
        ];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(
            names,
            [
                "Vol 1/ch2/9.jpg",
                "Vol 1/ch2/9a.JPG",
                "Vol 1/ch2/9b.jpg",
                "vol 1/ch2/009c.jpg",
                "Vol 1/ch2/010.jpg",
                "Vol 1/ch10/1.jpg",
                "Vol 1/cover.jpg",
            ]
        );
    }

    #[test]
    fn junk_and_roots() {
        assert!(is_junk("__MACOSX/._001.jpg") && is_junk("a/Thumbs.db") && is_junk(".x/1.png"));
        assert!(!is_junk("a/1.jpg"));
        assert_eq!(shared_root(["a/b/1.jpg", "a/b/2.jpg"]), 4);
        assert_eq!(shared_root(["a/b/1.jpg", "a/bc/2.jpg"]), 2);
        assert_eq!(shared_root(["1.jpg", "a/2.jpg"]), 0);
        assert_eq!(stem("a.b/c.d.jpg"), "a.b/c.d");
        assert_eq!(stem("a.b/c"), "a.b/c");
    }
}
