//! Simplified/Traditional converter for Hanstat (夜读).
//!
//! Three parts, each checked against the Python training code (training/, not in Git): an OpenCC
//! 1.4.2 port ([`opencc`]), the INT8 bidirectional GRU ([`model`]) and the V3.1 decision policy
//! ([`policy`]), followed by the lexicon check ([`lexicon`]) and the Taiwan common-forms fold. The
//! reader uses [`reader::convert_lines`] on the converter from [`runtime::Converter::embedded`].
pub mod bundle;
pub mod kernels;
pub mod lexicon;
pub mod model;
pub mod npy;
pub mod opencc;
pub mod policy;
pub mod reader;
pub mod runtime;

pub use runtime::{Converter, Style};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Model window length in characters.
pub const LENGTH: usize = 128;

/// The bundled data (`hanconv bundle` in training/converter writes it).
#[cfg(feature = "embedded")]
pub(crate) static EMBEDDED: &[u8] = include_bytes!("../data/converter.bin.zst");

/// Bump when a code change alters the output for the same data.
#[cfg(feature = "embedded")]
const CODE_VERSION: u64 = 1;

/// Changes whenever the converter's output may change (data or code): put it in cache keys.
#[cfg(feature = "embedded")]
pub fn version() -> u64 {
    static V: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| {
        let mut h: u64 = 0xcbf29ce484222325 ^ CODE_VERSION;
        for &b in EMBEDDED
            .iter()
            .chain(include_bytes!("../data/variants.tsv"))
            .chain(include_bytes!("../data/words.tsv"))
        {
            h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
        h
    });
    *V
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    S2tw,
    Tw2s,
}

impl Direction {
    pub const ALL: [Direction; 2] = [Direction::S2tw, Direction::Tw2s];

    pub fn name(self) -> &'static str {
        match self {
            Direction::S2tw => "s2tw",
            Direction::Tw2s => "tw2s",
        }
    }

    pub fn parse(s: &str) -> Result<Direction, Error> {
        Direction::ALL
            .into_iter()
            .find(|d| d.name() == s)
            .ok_or_else(|| format!("unknown direction {s}").into())
    }
}
