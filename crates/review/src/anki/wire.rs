//! Protocol buffers, as much as Anki's files need.

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

impl<'a> Value<'a> {
    pub fn number(self) -> i64 {
        match self {
            Self::Number(n) => n as i64,
            Self::Bytes(_) => 0,
        }
    }
    pub fn bytes(self) -> &'a [u8] {
        match self {
            Self::Bytes(b) => b,
            Self::Number(_) => &[],
        }
    }
    pub fn text(self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }
}

fn varint(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (&first, rest) = b.split_first()?;
        *b = rest;
        n |= u64::from(first & 0x7F) << shift;
        if first < 0x80 {
            return Some(n);
        }
    }
    None
}

/// The fields of a message with their numbers, in the order of the file.
pub fn fields(message: &[u8]) -> Result<Vec<(u64, Value<'_>)>> {
    fn next<'a>(b: &mut &'a [u8]) -> Option<(u64, Value<'a>)> {
        let key = varint(b)?;
        let mut take = |n: usize| {
            let (head, rest) = b.split_at_checked(n)?;
            *b = rest;
            Some(head)
        };
        let value = match key & 7 {
            0 => Value::Number(varint(b)?),
            1 => Value::Number(u64::from_le_bytes(take(8)?.try_into().ok()?)),
            2 => {
                let n = usize::try_from(varint(b)?).ok()?;
                let (head, rest) = b.split_at_checked(n)?;
                *b = rest;
                Value::Bytes(head)
            }
            5 => Value::Number(u32::from_le_bytes(take(4)?.try_into().ok()?).into()),
            _ => return None,
        };
        Some((key >> 3, value))
    }
    let mut rest = message;
    let mut out = vec![];
    while !rest.is_empty() {
        out.push(next(&mut rest).ok_or(Error::Damaged)?);
    }
    Ok(out)
}

fn put_varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

pub fn put_number(out: &mut Vec<u8>, field: u64, n: u64) {
    put_varint(out, field << 3);
    put_varint(out, n);
}

pub fn put_bytes(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
    put_varint(out, field << 3 | 2);
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let mut m = vec![];
        put_number(&mut m, 1, 300);
        put_bytes(&mut m, 255, "本".as_bytes());
        put_number(&mut m, 2, u64::MAX);
        m.extend([0x1D, 1, 0, 0, 0]);
        let f = fields(&m).unwrap();
        assert_eq!(f[0], (1, Value::Number(300)));
        assert_eq!((f[1].0, f[1].1.text()), (255, "本".into()));
        assert_eq!((f[2].1.number(), f[3]), (-1, (3, Value::Number(1))));
        for cut in 1..m.len() {
            let _ = fields(&m[..cut]);
        }
        assert!(fields(&[0x0A, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F]).is_err());
    }
}
