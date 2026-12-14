//! Minimal reader for uncompressed `.npz` archives written by `numpy.savez` (C order, little endian).
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use crate::Error;

pub struct Array {
    pub descr: String,
    pub shape: Vec<usize>,
    data: Vec<u8>,
}

pub fn read_npz(path: &Path) -> Result<HashMap<String, Array>, Error> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    npz_from_bytes(&bytes)
}

/// The arrays of an `.npz` archive held in memory.
pub fn npz_from_bytes(bytes: &[u8]) -> Result<HashMap<String, Array>, Error> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut out = HashMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name()?.trim_end_matches(".npy").to_string();
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        out.insert(name, parse(bytes)?);
    }
    Ok(out)
}

fn field<'a>(header: &'a str, key: &str, open: char, close: char) -> Result<&'a str, Error> {
    let start = header
        .find(key)
        .ok_or_else(|| format!("npy header lacks {key}"))?;
    let rest = &header[start + key.len()..];
    let a = rest.find(open).ok_or("npy header")? + 1;
    let b = a + rest[a..].find(close).ok_or("npy header")?;
    Ok(&rest[a..b])
}

fn parse(bytes: Vec<u8>) -> Result<Array, Error> {
    if bytes.len() < 10 || &bytes[..6] != b"\x93NUMPY" {
        return Err("not an npy file".into());
    }
    let (len, offset) = if bytes[6] == 1 {
        (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10)
    } else {
        (u32::from_le_bytes(bytes[8..12].try_into()?) as usize, 12)
    };
    let header = std::str::from_utf8(&bytes[offset..offset + len])?;
    if !header.contains("'fortran_order': False") {
        return Err("Fortran order is unsupported".into());
    }
    let descr = field(header, "'descr'", '\'', '\'')?.to_string();
    let shape = field(header, "'shape'", '(', ')')?
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::parse)
        .collect::<Result<Vec<usize>, _>>()?;
    Ok(Array {
        descr,
        shape,
        data: bytes[offset + len..].to_vec(),
    })
}

impl Array {
    fn values<T, const N: usize>(
        &self,
        kinds: &[&str],
        f: fn([u8; N]) -> T,
    ) -> Result<Vec<T>, Error> {
        if !kinds.contains(&self.descr.as_str()) {
            return Err(format!("dtype {} is not one of {kinds:?}", self.descr).into());
        }
        Ok(self.data.as_chunks::<N>().0.iter().map(|c| f(*c)).collect())
    }
    pub fn u8(&self) -> Result<Vec<u8>, Error> {
        self.values(&["|u1", "|b1"], |b: [u8; 1]| b[0])
    }
    pub fn i8(&self) -> Result<Vec<i8>, Error> {
        self.values(&["|i1"], |b: [u8; 1]| b[0] as i8)
    }
    pub fn u16(&self) -> Result<Vec<u16>, Error> {
        self.values(&["<u2"], u16::from_le_bytes)
    }
    pub fn i32(&self) -> Result<Vec<i32>, Error> {
        self.values(&["<i4"], i32::from_le_bytes)
    }
    pub fn f32(&self) -> Result<Vec<f32>, Error> {
        self.values(&["<f4"], f32::from_le_bytes)
    }
    /// Any unsigned or signed integer array up to 32 bits, widened.
    pub fn u32(&self) -> Result<Vec<u32>, Error> {
        match self.descr.as_str() {
            "<u4" => self.values(&["<u4"], u32::from_le_bytes),
            "<i4" => Ok(self.i32()?.into_iter().map(|v| v as u32).collect()),
            "<u2" => Ok(self.u16()?.into_iter().map(u32::from).collect()),
            _ => Ok(self.u8()?.into_iter().map(u32::from).collect()),
        }
    }
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
}
