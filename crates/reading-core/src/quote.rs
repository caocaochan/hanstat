//! Shared Quote Card dimensions and footer metadata formatting for desktop
//! (`src/desktop/quote_export.rs`) and Android (`QuoteExport.kt`).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuoteAspect {
    #[default]
    Square,
    Horizontal,
    Vertical,
}

impl QuoteAspect {
    pub fn dims(self) -> (u32, u32) {
        match self {
            Self::Square => (1024, 1024),
            Self::Horizontal => (1024, 640),
            Self::Vertical => (640, 1024),
        }
    }
}

/// Format the optional footer metadata line (`author · chapter · date`),
/// omitting blank or disabled fields.
pub fn format_meta_line(
    author: Option<&str>,
    chapter: Option<&str>,
    date: Option<&str>,
) -> Option<String> {
    let mut parts = Vec::with_capacity(3);
    for part in [author, chapter, date].into_iter().flatten() {
        let trimmed = part.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed);
        }
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_dims_and_meta_line() {
        assert_eq!(QuoteAspect::Square.dims(), (1024, 1024));
        assert_eq!(QuoteAspect::Horizontal.dims(), (1024, 640));
        assert_eq!(QuoteAspect::Vertical.dims(), (640, 1024));
        assert_eq!(
            format_meta_line(Some("Author"), Some(""), Some("2026-12-16")).as_deref(),
            Some("Author · 2026-12-16")
        );
        assert_eq!(format_meta_line(None, Some("  "), None), None);
    }
}
