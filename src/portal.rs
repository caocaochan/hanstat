//! Files saved through the document portal, as the Flatpak's file chooser
//! returns them where the app has no write access of its own: a path such as
//! /run/user/1000/doc/9d8f53d5/book.m4b. The grant is for that one file. Its
//! folder is virtual: subfolders are refused, and any other name in it is a
//! temporary file, hidden on the host, that only lasts if it is renamed to
//! the granted name (xdg-desktop-portal, document-portal-fuse.c).

use std::path::Path;

/// Whether `path` is such a grant: the name must be kept as it is, and no
/// other file can be saved beside it. (A folder grant, .../doc/ID/folder, has
/// its files one level deeper and is an ordinary folder.)
pub fn single_file(path: &Path) -> bool {
    cfg!(target_os = "linux") && is_grant(path)
}

fn is_grant(path: &Path) -> bool {
    let Some(docs) = path.parent().and_then(Path::parent) else {
        return false;
    };
    docs == Path::new("/run/flatpak/doc")
        || docs.file_name().is_some_and(|name| name == "doc")
            && docs.parent().and_then(Path::parent) == Some(Path::new("/run/user"))
}

/// A saved file as the user knows it: a grant's folder means nothing to them.
pub fn shown(path: &Path) -> String {
    if single_file(path) {
        path.file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| path.display().to_string())
    } else {
        path.display().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_only_grants_of_one_file() {
        for grant in [
            "/run/user/1000/doc/9d8f53d5/书.m4b",
            "/run/flatpak/doc/9d8f53d5/书.m4b",
        ] {
            assert!(is_grant(Path::new(grant)), "{grant}");
        }
        for other in [
            "/run/user/1000/doc/9d8f53d5/Audiobooks/书.m4b",
            "/run/user/1000/doc/9d8f53d5",
            "/home/me/doc/books/书.m4b",
            "/run/media/me/doc/usb/书.m4b",
            "书.m4b",
        ] {
            assert!(!is_grant(Path::new(other)), "{other}");
        }
    }
}
