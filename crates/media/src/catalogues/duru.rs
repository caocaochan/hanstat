//! Pure-Rust 두루책방 (Duru) verified catalogue table & edition URLs.

use std::sync::LazyLock;

pub const ROOT: &str = "http://xn--hu1b40go5ck8x.com";
pub const PUBLISHER: &str = "https://see-art.org/두루책방/";

pub struct Edition {
    pub tier: u8,
    pub id: u16,
    pub file: &'static str,
    pub bytes: u64,
    pub hash: &'static str,
    pub title: &'static str,
    pub credits: &'static str,
}

pub static EDITIONS: LazyLock<Vec<Edition>> = LazyLock::new(|| {
    include_str!("../../../../data/Duru-catalogue.tsv")
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            if fields.len() < 7 {
                return None;
            }
            Some(Edition {
                tier: fields[0].trim().parse().ok()?,
                id: fields[1].trim().parse().ok()?,
                file: fields[2].trim(),
                bytes: fields[3].trim().parse().ok()?,
                hash: fields[4].trim(),
                title: fields[5].trim(),
                credits: fields[6].trim(),
            })
        })
        .collect()
});

pub fn by_hash(id: &str) -> Option<&'static Edition> {
    EDITIONS.iter().find(|e| e.hash == id)
}

impl Edition {
    pub fn source(&self) -> String {
        format!("{ROOT}/e-book/ecatalog5.php?Dir={}&catimage=1", self.id)
    }

    pub fn download_url(&self) -> String {
        format!(
            "{ROOT}/e-book/download.php?kd=down2&cimg=1&sdir=1&fn={}",
            self.file
        )
    }
}
