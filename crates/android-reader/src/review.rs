//! Flashcards for the Kotlin side: what a card shows, and its formulas and
//! drawings as pixels ([`hanstat_review::card`], shared with the desktop).
use crate::ReaderError;
use crate::gloss::GlossLine;
use hanstat_review::Store;
use hanstat_review::card::formula::{self, Fonts};
use hanstat_review::card::{self as cards, Place, picture, typed};
use hanstat_review::store::{Card, Kind, Note};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub(crate) fn error(e: impl ToString) -> ReaderError {
    ReaderError::Open {
        detail: e.to_string(),
    }
}

/// Both sides of a card. `blocks` is [`cards::Drawn`] as JSON; the glossaries
/// come as the popup's lines, which it names by their place.
#[derive(uniffi::Record)]
pub struct ReviewCard {
    pub blocks: String,
    pub glosses: Vec<Vec<GlossLine>>,
}

#[derive(uniffi::Object)]
pub struct ReviewStore {
    store: Mutex<Store>,
    media: PathBuf,
}

#[uniffi::export]
impl ReviewStore {
    /// `folder` holds `review.db` and `media`.
    #[uniffi::constructor]
    pub fn open(folder: String) -> Result<Self, ReaderError> {
        let folder = PathBuf::from(folder);
        Ok(Self {
            store: Mutex::new(Store::open(&folder.join("review.db")).map_err(error)?),
            media: folder.join("media"),
        })
    }

    /// The cards of one note type, or all.
    pub fn cards(&self, kind: Option<String>) -> Result<Vec<i64>, ReaderError> {
        let store = self.store.lock().map_err(error)?;
        let mut q = store
            .prepare(
                "SELECT c.id FROM cards c JOIN notes n ON n.id = c.note JOIN kinds k ON k.id = n.kind \
                 WHERE ?1 IS NULL OR k.name = ?1 ORDER BY c.id",
            )
            .map_err(error)?;
        let ids = q.query_map([kind], |r| r.get(0)).map_err(error)?;
        ids.collect::<Result<_, _>>().map_err(error)
    }

    /// Off the UI thread.
    pub fn card(&self, id: i64) -> Result<ReviewCard, ReaderError> {
        let store = self.store.lock().map_err(error)?;
        let gone = || error("This card is gone");
        let card = Card::read(&store, id).map_err(error)?.ok_or_else(gone)?;
        let note = Note::read(&store, card.note)
            .map_err(error)?
            .ok_or_else(gone)?;
        let kind = Kind::read(&store, note.kind)
            .map_err(error)?
            .ok_or_else(gone)?;
        let place = Place::default();
        let drawn =
            cards::draw(&store, &self.media, &kind, &note, card.ord, &place).map_err(error)?;
        card_of(drawn)
    }
}

pub(crate) fn card_of(mut drawn: cards::Drawn) -> Result<ReviewCard, ReaderError> {
    let glosses = std::mem::take(&mut drawn.glosses);
    let blocks = serde_json::to_string(&drawn).map_err(error)?;
    Ok(ReviewCard { blocks, glosses })
}

/// RGBA, colours multiplied by alpha, as Android's bitmaps have them.
#[derive(uniffi::Record)]
pub struct ReviewPicture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// Pixels from the top to the line the text stands on. 0 for a drawing.
    pub baseline: f32,
}

/// For what formulas and drawings write that the maths fonts lack.
fn fonts() -> &'static Arc<Fonts> {
    static FONTS: OnceLock<Arc<Fonts>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let known = [
            "NotoSansCJK-Regular.ttc",
            "NotoSansSC-Regular.otf",
            "Roboto-Regular.ttf",
        ];
        let files = known.map(|f| PathBuf::from("/system/fonts").join(f));
        let files: Vec<PathBuf> = files.into_iter().filter(|f| f.exists()).collect();
        Arc::new(Fonts::load(&files))
    })
}

fn picture(image: picture::Image, baseline: f32) -> ReviewPicture {
    ReviewPicture {
        width: image.width,
        height: image.height,
        pixels: image.pixels,
        baseline,
    }
}

/// `size` in pixels, colours as `0xRRGGBB`. None: show the source.
#[uniffi::export]
pub fn review_formula(
    tex: String,
    display: bool,
    size: f32,
    color: u32,
    accent: u32,
) -> Option<ReviewPicture> {
    let made = formula::draw(&tex, display, size, color, accent, fonts())?;
    Some(picture(made.image, made.baseline))
}

/// An SVG file, `width` pixels wide.
#[uniffi::export]
pub fn review_drawing(file: String, width: u32) -> Option<ReviewPicture> {
    picture::svg(std::path::Path::new(&file), width, fonts()).map(|i| picture(i, 0.0))
}

/// How large a word is written. `widest`: its widest line in heights of its
/// letters, from [`review_ems`].
#[uniffi::export]
pub fn review_word_size(widest: f32, room: f32, question: bool) -> f32 {
    cards::word_size(widest, room, question)
}

/// Auto-fit headword size honouring user-configured base size, scale, and question boost.
#[uniffi::export]
pub fn review_word_size_for(
    widest: f32,
    room: f32,
    question: bool,
    base_size: f32,
    scale: f32,
    larger_question: bool,
) -> f32 {
    hanstat_review::typography::word_size_for(
        widest,
        room,
        question,
        base_size,
        scale,
        larger_question,
    )
}

/// Rich sample card containing all 6 configurable parts for live previews in Settings / Deck Options.
#[uniffi::export]
pub fn review_sample_card(script: String) -> Result<ReviewCard, ReaderError> {
    let key = hanstat_review::typography::ScriptKey::from_tag(&script)
        .unwrap_or(hanstat_review::typography::ScriptKey::Latin);
    card_of(hanstat_review::typography::sample_card(key))
}

#[uniffi::export]
pub fn review_ems(lines: Vec<String>) -> f32 {
    cards::text_ems(lines.iter().map(String::as_str))
}

#[derive(uniffi::Enum)]
pub enum ReviewMark {
    Right,
    Wrong,
    /// In the answer, but not typed.
    Missing,
}

#[derive(uniffi::Record)]
pub struct ReviewPart {
    pub mark: ReviewMark,
    pub text: String,
}

#[derive(uniffi::Record)]
pub struct ReviewCompared {
    pub same: bool,
    pub typed: Vec<ReviewPart>,
    pub right: Vec<ReviewPart>,
}

/// What was typed beside the answer.
#[uniffi::export]
pub fn review_compare(right: String, typed: String, loose: bool) -> ReviewCompared {
    let c = typed::compare(&right, &typed, loose);
    let parts = |of: Vec<(typed::Mark, String)>| {
        of.into_iter()
            .map(|(mark, text)| ReviewPart {
                mark: match mark {
                    typed::Mark::Right => ReviewMark::Right,
                    typed::Mark::Wrong => ReviewMark::Wrong,
                    typed::Mark::Missing => ReviewMark::Missing,
                },
                text,
            })
            .collect()
    };
    ReviewCompared {
        same: c.same,
        typed: parts(c.typed),
        right: parts(c.right),
    }
}
