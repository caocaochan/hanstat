//! The achievement emblems, in the style chosen under Appearance. The shared
//! core names a tier `<id>-<number>`, which is also the name of its drawing in
//! every style. The numbers and the meaning of a tier stay with the core.
use gpui::{Image, ImageFormat};
use hanstat::settings::EmblemStyle;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};

macro_rules! drawings {
    ($folder:literal: $($name:literal)*) => {
        &[$(($name, include_str!(concat!("../../assets/achievements/", $folder, "/", $name, ".svg")))),*]
    };
}
macro_rules! style {
    ($folder:literal) => {
        drawings!($folder:
            "first-1" "books-1" "books-2" "books-3" "books-4" "books-5"
            "volume-1" "volume-2" "volume-3" "volume-4" "volume-5"
            "hours-1" "hours-2" "hours-3" "hours-4"
            "again-1" "again-2" "again-3" "again-4"
            "flow-1" "flow-2" "flow-3" "authors-1" "authors-2" "authors-3" "authors-4"
            "reread-1" "reread-2" "reread-3")
    };
}
fn drawings(style: EmblemStyle) -> &'static [(&'static str, &'static str)] {
    match style {
        EmblemStyle::MoonGates => style!("moon-gates"),
        EmblemStyle::StarAtlas => style!("star-atlas"),
        EmblemStyle::NightLibrary => style!("night-library"),
    }
}
/// The emblem of one tier, or none for a tier this version does not know.
/// `size` is the largest it is shown at. A drawing is painted near that size,
/// so its numeral stays clear when it is small.
pub fn emblem(style: EmblemStyle, name: &str, size: f32) -> Option<Arc<Image>> {
    type Cache = Mutex<HashMap<(EmblemStyle, &'static str, u32), Arc<Image>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let (name, svg) = drawings(style).iter().find(|d| d.0 == name)?;
    // GPUI paints a drawing at twice the size it gives itself.
    let side = (size.max(16.) / 8.).ceil() as u32 * 8;
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    Some(
        cache
            .entry((style, name, side))
            .or_insert_with(|| {
                let own = format!("width=\"{side}\" height=\"{side}\"");
                let svg = svg.replacen("width=\"512\" height=\"512\"", &own, 1);
                Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
            })
            .clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_tier_has_a_drawing_in_every_style() {
        for style in EmblemStyle::ALL {
            let all = drawings(style);
            assert_eq!(all.len(), 29);
            for (name, svg) in all {
                assert!(svg.contains("width=\"512\" height=\"512\""), "{name}");
                assert!(emblem(style, name, 48.).is_some());
            }
        }
        assert!(emblem(EmblemStyle::MoonGates, "books-6", 48.).is_none());
        assert!(emblem(EmblemStyle::MoonGates, "unknown-1", 48.).is_none());
    }
}
