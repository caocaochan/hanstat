//! The popup's styled glossary lines ([`hanstat_dict::gloss`], shared with
//! the desktop), declared to UniFFI for the Kotlin side.

pub(crate) use hanstat_dict::gloss::*;

#[uniffi::remote(Enum)]
pub enum GlossTone {
    Plain,
    Link,
    Red,
    Yellow,
    Orange,
    Example,
}

#[uniffi::remote(Enum)]
pub enum GlossPill {
    None,
    Own,
    Simplified,
    Traditional,
    Variant,
    PartOfSpeech,
    Number,
    ExampleLabel,
    Meta,
}

#[uniffi::remote(Record)]
pub struct GlossSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub muted: bool,
    pub small: bool,
    pub tone: GlossTone,
    pub color: Option<u32>,
    pub pill: GlossPill,
    pub pill_color: Option<u32>,
    pub pill_id: u32,
    pub link: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum GlossLineKind {
    Plain,
    Example,
    Note,
    Footer,
}

#[uniffi::remote(Record)]
pub struct GlossLine {
    pub spans: Vec<GlossSpan>,
    pub depth: u32,
    pub marker: String,
    pub folds: Vec<u32>,
    pub summary: u32,
    pub open: bool,
    pub kind: GlossLineKind,
}

/// The columns of an entry's list levels in ems, outermost first
/// ([`ListColumns`]), from the depth and marker of its marked lines.
#[uniffi::export]
pub fn gloss_list_columns(depths: Vec<u32>, markers: Vec<String>) -> Vec<f32> {
    let columns = ListColumns::of(
        depths
            .iter()
            .copied()
            .zip(markers.iter().map(String::as_str)),
    );
    let deepest = depths.iter().copied().max().unwrap_or(0).min(32);
    (1..=deepest).map(|d| columns.column(d)).collect()
}
