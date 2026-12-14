//! The converter's data files packed into one zstd stream: the INT8 model (`model-int8.npz`), the
//! OpenCC dictionaries (`opencc/<name>.txt`) and the lexicon check (`lexicon-colloc.tsv`, optionally
//! `lexicon-words.txt`). Format inside the stream: `HCB1`, then per file a u16 name length, the name,
//! a u32 data length and the data (little endian).
use std::collections::HashMap;

use crate::Error;

const MAGIC: &[u8; 4] = b"HCB1";

pub struct Bundle {
    files: HashMap<String, Vec<u8>>,
}

impl Bundle {
    pub fn unpack(compressed: &[u8]) -> Result<Bundle, Error> {
        let raw = zstd::decode_all(compressed)?;
        if raw.get(..4) != Some(MAGIC) {
            return Err("not a converter bundle".into());
        }
        let mut files = HashMap::new();
        let mut at = 4;
        let take = |at: &mut usize, n: usize| -> Result<&[u8], Error> {
            let s = raw.get(*at..*at + n).ok_or("truncated converter bundle")?;
            *at += n;
            Ok(s)
        };
        while at < raw.len() {
            let n = u16::from_le_bytes(take(&mut at, 2)?.try_into()?) as usize;
            let name = std::str::from_utf8(take(&mut at, n)?)?.to_owned();
            let len = u32::from_le_bytes(take(&mut at, 4)?.try_into()?) as usize;
            files.insert(name, take(&mut at, len)?.to_vec());
        }
        Ok(Bundle { files })
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.files.get(name).map(Vec::as_slice)
    }

    pub fn text(&self, name: &str) -> Result<&str, Error> {
        Ok(std::str::from_utf8(
            self.get(name)
                .ok_or_else(|| format!("bundle lacks {name}"))?,
        )?)
    }
}

/// Packs `(name, data)` pairs, in the order given, at zstd level 19.
pub fn pack(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, Error> {
    let mut raw = MAGIC.to_vec();
    for (name, data) in files {
        raw.extend_from_slice(&u16::try_from(name.len())?.to_le_bytes());
        raw.extend_from_slice(name.as_bytes());
        raw.extend_from_slice(&u32::try_from(data.len())?.to_le_bytes());
        raw.extend_from_slice(data);
    }
    Ok(zstd::encode_all(&raw[..], 19)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let files = vec![
            ("a.txt".to_owned(), b"one".to_vec()),
            ("opencc/b.txt".to_owned(), vec![0; 1000]),
        ];
        let b = Bundle::unpack(&pack(&files).unwrap()).unwrap();
        assert_eq!(b.get("a.txt"), Some(&b"one"[..]));
        assert_eq!(b.get("opencc/b.txt").map(<[u8]>::len), Some(1000));
        assert!(b.get("c").is_none());
    }
}
