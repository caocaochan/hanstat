//! Pure-Rust 두루책방 (Duru) catalogue & SHA-256 verified edition downloader.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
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
    include_str!("../data/Duru-catalogue.tsv")
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            Edition {
                tier: fields[0].parse().unwrap(),
                id: fields[1].parse().unwrap(),
                file: fields[2],
                bytes: fields[3].parse().unwrap(),
                hash: fields[4],
                title: fields[5],
                credits: fields[6],
            }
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

    pub fn download(&self, http: &ureq::Agent, dir: &Path) -> Result<PathBuf, String> {
        let dest = dir.join(self.file);
        if hanstat::history::file_id(&dest).is_ok_and(|hash| hash == self.hash) {
            return Ok(dest);
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let url = format!(
            "{ROOT}/e-book/download.php?kd=down2&cimg=1&sdir=1&fn={}",
            self.file
        );
        let mut response = http.get(&url).call().map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        let n = std::io::copy(
            &mut response.body_mut().as_reader().take(self.bytes + 1),
            &mut tmp,
        )
        .map_err(|e| e.to_string())?;
        tmp.flush().map_err(|e| e.to_string())?;
        if n != self.bytes
            || !hanstat::history::file_id(tmp.path()).is_ok_and(|hash| hash == self.hash)
        {
            return Err("File differs from the verified publisher edition".into());
        }
        tmp.persist(&dest).map_err(|e| e.to_string())?;
        Ok(dest)
    }
}
