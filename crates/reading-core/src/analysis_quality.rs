//! Canonical analyzer identities and strict quality ranking shared by desktop,
//! Android, sync, and analysis crates.
//!
//! Higher-tier analyzers always win over lesser local fallbacks during sync and
//! local background analysis:
//! - Chinese: `LtpLlm (40) > Ltp (30) > Jieba (10)`
//! - Korean: `Kiwi (30) > KoreanFallback (10)`
//! - Japanese: `Sudachi (30) > JapaneseFallback (10)`
//! - European: `European (30) > Fallback (10)`

use crate::lang::Lang;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

pub const TIER_FALLBACK: u8 = 10;
pub const TIER_FULL: u8 = 30;
pub const TIER_ENHANCED: u8 = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalyzerKind {
    LtpLlm,
    Ltp,
    Jieba,
    Kiwi,
    KoreanFallback,
    Sudachi,
    JapaneseFallback,
    European,
    #[default]
    Fallback,
}

impl AnalyzerKind {
    /// Canonical wire identifier.
    pub fn id(self) -> &'static str {
        match self {
            Self::LtpLlm => "ltp_llm",
            Self::Ltp => "ltp",
            Self::Jieba => "jieba",
            Self::Kiwi => "kiwi",
            Self::KoreanFallback => "ko_fallback",
            Self::Sudachi => "sudachi",
            Self::JapaneseFallback => "ja_fallback",
            Self::European => "european",
            Self::Fallback => "fallback",
        }
    }

    /// Strict quality tier: higher always wins over lower.
    pub fn quality_tier(self) -> u8 {
        match self {
            Self::LtpLlm => TIER_ENHANCED,
            Self::Ltp | Self::Kiwi | Self::Sudachi | Self::European => TIER_FULL,
            Self::Jieba | Self::KoreanFallback | Self::JapaneseFallback | Self::Fallback => {
                TIER_FALLBACK
            }
        }
    }

    /// Whether this analyzer is a lightweight fallback rather than a full morphological
    /// or neural segmenter for its language.
    pub fn is_fallback(self) -> bool {
        self.quality_tier() < TIER_FULL
    }

    /// Human-readable label shown in Book Analysis provenance lines.
    pub fn label(self) -> &'static str {
        match self {
            Self::LtpLlm => "LTP + LLM review",
            Self::Ltp => "LTP perceptron",
            Self::Jieba => "jieba",
            Self::Kiwi => "Kiwi CoNg",
            Self::KoreanFallback => "Fallback word matching",
            Self::Sudachi => "Sudachi",
            Self::JapaneseFallback => "Fallback character matching",
            Self::European => "European morphology",
            Self::Fallback => "Fallback word matching",
        }
    }

    /// Parse a canonical wire identifier.
    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ltp_llm" | "ltp+llm" => Some(Self::LtpLlm),
            "ltp" => Some(Self::Ltp),
            "jieba" => Some(Self::Jieba),
            "kiwi" => Some(Self::Kiwi),
            "ko_fallback" | "korean_fallback" => Some(Self::KoreanFallback),
            "sudachi" => Some(Self::Sudachi),
            "ja_fallback" | "japanese_fallback" => Some(Self::JapaneseFallback),
            "european" => Some(Self::European),
            "fallback" => Some(Self::Fallback),
            _ => None,
        }
    }

    /// Infer [`AnalyzerKind`] from a desktop `Profile::segmenter` label (such as
    /// `"Kiwi CoNg"`, `"LTP perceptron"`, `"Auto (LTP)"`, `"jieba"`, `"Sudachi"`,
    /// `"European morphology"`, or fallback labels) together with the book's language.
    pub fn from_label(label: &str, lang: Lang) -> Self {
        let lower = label.trim().to_ascii_lowercase();
        if let Some(id) = Self::from_id(&lower) {
            return id;
        }
        if lower.contains("llm") && lower.contains("ltp") {
            return Self::LtpLlm;
        }
        if lower.contains("ltp") {
            return Self::Ltp;
        }
        if lower.contains("jieba") {
            return Self::Jieba;
        }
        if lower.contains("kiwi") {
            return if lower.contains("fallback") || lower.contains("no kiwi") {
                Self::KoreanFallback
            } else {
                Self::Kiwi
            };
        }
        if lower.contains("sudachi") {
            return if lower.contains("fallback") || lower.contains("no sudachi") {
                Self::JapaneseFallback
            } else {
                Self::Sudachi
            };
        }
        if lower.contains("european") {
            return Self::European;
        }
        if lower.contains("fallback") {
            return Self::fallback_for(lang);
        }
        Self::fallback_for(lang)
    }

    /// Fallback analyzer for `lang` when no model is loaded.
    pub fn fallback_for(lang: Lang) -> Self {
        match lang {
            Lang::Zh => Self::Jieba,
            Lang::Ko => Self::KoreanFallback,
            Lang::Ja => Self::JapaneseFallback,
            l if l.is_latin() => Self::European,
            _ => Self::Fallback,
        }
    }

    /// Best standard non-LLM analyzer for `lang`.
    pub fn full_for(lang: Lang) -> Self {
        match lang {
            Lang::Zh => Self::Ltp,
            Lang::Ko => Self::Kiwi,
            Lang::Ja => Self::Sudachi,
            l if l.is_latin() => Self::European,
            _ => Self::Fallback,
        }
    }
}

/// Compare two model version strings segment-by-segment numerically when possible
/// (e.g., `"0.26.0"` > `"0.24.1"`, `"20261015"` > `"20250101"`), falling back to
/// lexicographical comparison for non-numeric tokens.
pub fn compare_model_versions(a: &str, b: &str) -> Ordering {
    let a = a.trim();
    let b = b.trim();
    if a == b {
        return Ordering::Equal;
    }
    if a.is_empty() {
        return Ordering::Less;
    }
    if b.is_empty() {
        return Ordering::Greater;
    }
    let mut ia = a.split(|c: char| !c.is_ascii_alphanumeric());
    let mut ib = b.split(|c: char| !c.is_ascii_alphanumeric());
    loop {
        match (ia.next(), ib.next()) {
            (Some(sa), Some(sb)) => {
                let ord = match (sa.parse::<u64>(), sb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na.cmp(&nb),
                    _ => sa.cmp(sb),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return Ordering::Equal,
        }
    }
}

/// Total precedence ordering between candidate `a` and existing `b`.
/// Higher `quality_tier` ALWAYS wins regardless of timestamp or platform.
/// At equal tier, newer `model_version` wins, then newer `analyzed_at`, then `hash`.
#[allow(clippy::too_many_arguments)]
pub fn compare_analysis_precedence(
    a_tier: u8,
    a_version: &str,
    a_at: u64,
    a_hash: &str,
    b_tier: u8,
    b_version: &str,
    b_at: u64,
    b_hash: &str,
) -> Ordering {
    a_tier
        .cmp(&b_tier)
        .then_with(|| compare_model_versions(a_version, b_version))
        .then_with(|| a_at.cmp(&b_at))
        .then_with(|| a_hash.cmp(b_hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_tiers_enforce_strict_ordering() {
        assert!(AnalyzerKind::LtpLlm.quality_tier() > AnalyzerKind::Ltp.quality_tier());
        assert!(AnalyzerKind::Ltp.quality_tier() > AnalyzerKind::Jieba.quality_tier());
        assert!(AnalyzerKind::Kiwi.quality_tier() > AnalyzerKind::KoreanFallback.quality_tier());
        assert!(
            AnalyzerKind::Sudachi.quality_tier() > AnalyzerKind::JapaneseFallback.quality_tier()
        );
        assert!(AnalyzerKind::European.quality_tier() > AnalyzerKind::Fallback.quality_tier());
        assert!(!AnalyzerKind::Kiwi.is_fallback());
        assert!(AnalyzerKind::KoreanFallback.is_fallback());
        assert!(AnalyzerKind::Jieba.is_fallback());
    }

    #[test]
    fn label_parsing_matches_desktop_segmenter_strings() {
        assert_eq!(
            AnalyzerKind::from_label("LTP perceptron", Lang::Zh),
            AnalyzerKind::Ltp
        );
        assert_eq!(
            AnalyzerKind::from_label("Auto (LTP)", Lang::Zh),
            AnalyzerKind::Ltp
        );
        assert_eq!(
            AnalyzerKind::from_label("jieba", Lang::Zh),
            AnalyzerKind::Jieba
        );
        assert_eq!(
            AnalyzerKind::from_label("Kiwi CoNg", Lang::Ko),
            AnalyzerKind::Kiwi
        );
        assert_eq!(
            AnalyzerKind::from_label("Sudachi", Lang::Ja),
            AnalyzerKind::Sudachi
        );
        assert_eq!(
            AnalyzerKind::from_label("European morphology", Lang::En),
            AnalyzerKind::European
        );
        assert_eq!(
            AnalyzerKind::from_label("Fallback word matching", Lang::Ko),
            AnalyzerKind::KoreanFallback
        );
    }

    #[test]
    fn higher_tier_beats_newer_fallback() {
        assert_eq!(
            compare_analysis_precedence(
                TIER_FULL,
                "0.26.0",
                1000,
                "aaaa",
                TIER_FALLBACK,
                "",
                9_999_999,
                "ffff"
            ),
            Ordering::Greater
        );
        assert_eq!(
            compare_analysis_precedence(
                TIER_FULL, "0.26.0", 1000, "aaaa", TIER_FULL, "0.24.1", 9_999_999, "ffff"
            ),
            Ordering::Greater
        );
        assert_eq!(
            compare_analysis_precedence(
                TIER_FULL, "0.26.0", 2000, "aaaa", TIER_FULL, "0.26.0", 1000, "ffff"
            ),
            Ordering::Greater
        );
    }
}
