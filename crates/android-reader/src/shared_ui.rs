//! UniFFI bridges for shared themes, `BookColors`, mascot data/timing, and
//! GitHub Releases + `CHANGELOG.md` parsing (`hanstat_reading_core::{theme, mascot, update}`).

use crate::ReaderError;
use hanstat_reading_core::{mascot, reminders, seasonal, theme, update};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Reader themes & BookColors
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SharedReaderTheme {
    pub id: String,
    pub name: String,
    pub dark: bool,
    /// `[page, desk, bar, ink, text, subtle, muted, accent, yellow, cyan, red, orange]` (0x00RRGGBB).
    pub colors: Vec<u32>,
    /// `[unseen, new, learning, young, mature]` (0x00RRGGBB).
    pub words: Vec<u32>,
}

fn to_shared_theme(t: &theme::ReaderTheme) -> SharedReaderTheme {
    SharedReaderTheme {
        id: t.id.to_owned(),
        name: t.name.to_owned(),
        dark: t.dark,
        colors: vec![
            t.page, t.desk, t.bar, t.ink, t.text, t.subtle, t.muted, t.accent, t.yellow, t.cyan,
            t.red, t.orange,
        ],
        words: t.words.to_vec(),
    }
}

#[uniffi::export]
pub fn theme_built_in_list() -> Vec<SharedReaderTheme> {
    theme::READER_THEMES.iter().map(to_shared_theme).collect()
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SharedYeduPalette {
    pub reader: SharedReaderTheme,
    pub surface: u32,
    pub border: u32,
    pub accent_ink: u32,
    pub on_accent: u32,
    pub gradient_end: u32,
    pub teal_ink: u32,
    pub peach_ink: u32,
    pub yellow_ink: u32,
}

#[uniffi::export]
pub fn theme_yedu_palette(id: String) -> Option<SharedYeduPalette> {
    let p = theme::yedu_palette(&id)?;
    Some(SharedYeduPalette {
        reader: to_shared_theme(&p.reader),
        surface: p.surface,
        border: p.border,
        accent_ink: p.accent_ink,
        on_accent: p.on_accent,
        gradient_end: p.gradient_end,
        teal_ink: p.teal_ink,
        peach_ink: p.peach_ink,
        yellow_ink: p.yellow_ink,
    })
}

#[uniffi::export]
pub fn theme_by_id(id: String) -> Option<SharedReaderTheme> {
    theme::reader_theme_by_id_opt(&id).map(to_shared_theme)
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SharedCatppuccinPalette {
    pub reader: SharedReaderTheme,
    pub surface: u32,
    pub border: u32,
    pub mauve: u32,
    pub lavender: u32,
    pub sapphire: u32,
}

#[uniffi::export]
pub fn theme_catppuccin_dark(id: String) -> Option<SharedCatppuccinPalette> {
    let p = theme::CatppuccinDark::ALL
        .into_iter()
        .find(|f| f.id() == id)?
        .palette();
    Some(SharedCatppuccinPalette {
        reader: to_shared_theme(p.reader),
        surface: p.surface0,
        border: p.surface1,
        mauve: p.mauve,
        lavender: p.lavender,
        sapphire: p.sapphire,
    })
}

#[uniffi::export]
pub fn theme_luminance(argb: u32) -> f32 {
    theme::relative_luminance(argb) as f32
}

#[uniffi::export]
pub fn theme_contrast(a: u32, b: u32) -> f32 {
    theme::contrast_ratio(a, b) as f32
}

#[uniffi::export]
pub fn theme_is_dark_surface(rgb: u32) -> bool {
    theme::is_dark_surface(rgb)
}

#[uniffi::export]
pub fn theme_flip_argb(argb: u32) -> u32 {
    theme::flip_argb(argb)
}

#[uniffi::export]
pub fn theme_book_text_argb(argb: u32, page_argb: u32, dark: bool) -> u32 {
    theme::book_text_argb(argb, page_argb, dark)
}

#[uniffi::export]
pub fn theme_book_fill_argb(argb: u32, dark: bool) -> u32 {
    theme::book_fill_argb(argb, dark)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FrequencyBadgeColors {
    pub tint_rgb: u32,
    pub ink_rgb: u32,
}

#[uniffi::export]
pub fn theme_frequency_badge_colors(
    accent_rgb: u32,
    word_new_rgb: u32,
    surface_rgb: u32,
    dark: bool,
    slot: Option<u32>,
) -> FrequencyBadgeColors {
    let (tint_rgb, ink_rgb) = theme::frequency_badge_colors(
        accent_rgb,
        word_new_rgb,
        surface_rgb,
        dark,
        slot.map(|s| s as usize),
    );
    FrequencyBadgeColors { tint_rgb, ink_rgb }
}

/// Derive a complete 17-role custom theme JSON object from a `(paper, ink)` pair.
#[uniffi::export]
pub fn theme_custom_from_paper_ink_json(paper: String, ink: String) -> String {
    let spec = theme::CustomThemeSpec::from_paper_ink(&paper, &ink);
    serde_json::to_string(&spec).unwrap_or_default()
}

/// Shared grammatical gender RGB colour (`0xRRGGBB`) for `"m"`, `"f"`, `"n"`, `"mf"`.
/// Returns `None` when the active theme palette should be used (`palette == "theme"`).
#[uniffi::export]
pub fn theme_gender_color_rgb(gender: String, palette: String, dark: bool) -> Option<u32> {
    theme::gender_color_rgb(&gender, &palette, dark)
}

/// Shared default fallback reading speed (units/min) for a BCP-47 language tag (`"zh"`, `"ko"`, `"ja"`, `"en"`, `"de"`, `"fr"`, `"es"`).
#[uniffi::export]
pub fn lang_default_speed(lang_tag: String) -> f32 {
    hanstat_reading_core::lang::Lang::from_code(&lang_tag)
        .unwrap_or(hanstat_reading_core::lang::Lang::Zh)
        .spec()
        .default_speed
}

// ---------------------------------------------------------------------------
// Mascot
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct MascotIdlePose {
    pub row: u8,
    pub frame: u32,
    pub next_change_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MascotLangGroup {
    pub tag: String,
    pub name: String,
    pub native_name: String,
    pub designs: Vec<u8>,
}

#[uniffi::export]
pub fn mascot_lang_groups() -> Vec<MascotLangGroup> {
    hanstat_reading_core::lang::Lang::ALL
        .into_iter()
        .map(|lang| {
            let spec = lang.spec();
            MascotLangGroup {
                tag: spec.tag.to_owned(),
                name: spec.name.to_owned(),
                native_name: spec.native.to_owned(),
                designs: mascot::designs_for_lang(lang).collect(),
            }
        })
        .collect()
}

#[uniffi::export]
pub fn mascot_design_lang_tag(design: u8) -> String {
    mascot::design_lang(design).tag().to_owned()
}

#[uniffi::export]
pub fn mascot_design_name(design: u8) -> String {
    mascot::design_name(design).to_owned()
}

#[uniffi::export]
pub fn mascot_line_text(design: u8, index: u32) -> String {
    mascot::line_text(design, index as usize).to_owned()
}

#[uniffi::export]
pub fn mascot_goal_met_text(design: u8) -> String {
    mascot::goal_met_text(design).to_owned()
}

#[uniffi::export]
pub fn mascot_review_finish_text(
    design: u8,
    cards: u32,
    remembered: u32,
    practice_or_deck: bool,
    has_new_medal: bool,
    streak: u32,
    seed: u64,
) -> String {
    let mood = mascot::review_mood(cards, remembered, practice_or_deck, has_new_medal, streak);
    mascot::review_finish_text(design, mood, seed).to_owned()
}

#[uniffi::export]
pub fn mascot_source_density(design: u8) -> u8 {
    mascot::source_density(design)
}

#[uniffi::export]
pub fn mascot_exclusive_clip(design: u8, index: u32) -> Option<String> {
    let i = (index as usize).checked_sub(mascot::DAY_LINES + mascot::NIGHT_LINES)?;
    let voice = mascot::exclusive_voice(design)?;
    (i < mascot::EXCLUSIVE_COUNT).then(|| format!("mascot_{}_{:02}", voice.stem(), i + 1))
}

#[derive(uniffi::Object)]
pub struct MascotLineBags(Mutex<mascot::LineBags>);

#[uniffi::export]
impl MascotLineBags {
    #[uniffi::constructor]
    pub fn new(seed: u64) -> Arc<Self> {
        Arc::new(Self(Mutex::new(mascot::LineBags::new(seed))))
    }

    pub fn next_for(&self, design: u8, night: bool) -> u32 {
        self.0.lock().unwrap().next_for(design, night) as u32
    }
}

#[uniffi::export]
pub fn mascot_is_japanese(design: u8) -> bool {
    mascot::is_japanese(design)
}

#[uniffi::export]
pub fn mascot_is_korean(design: u8) -> bool {
    mascot::is_korean(design)
}

#[uniffi::export]
pub fn mascot_is_english(design: u8) -> bool {
    mascot::is_english(design)
}

#[uniffi::export]
pub fn mascot_is_spanish(design: u8) -> bool {
    mascot::is_spanish(design)
}

#[uniffi::export]
pub fn mascot_is_german(design: u8) -> bool {
    mascot::is_german(design)
}

#[uniffi::export]
pub fn mascot_is_french(design: u8) -> bool {
    mascot::is_french(design)
}

#[uniffi::export]
pub fn mascot_is_indonesian(design: u8) -> bool {
    mascot::is_indonesian(design)
}

#[uniffi::export]
pub fn mascot_is_female(design: u8) -> bool {
    mascot::is_female(design)
}

#[uniffi::export]
pub fn mascot_is_musical(design: u8) -> bool {
    mascot::is_musical_design(design)
}

#[uniffi::export]
pub fn mascot_is_night(start_min: u16, end_min: u16, now_min: u16) -> bool {
    mascot::is_night(start_min, end_min, now_min)
}

#[uniffi::export]
pub fn mascot_shuffle_minutes(step: u32) -> u32 {
    mascot::shuffle_minutes(step)
}

#[uniffi::export]
pub fn mascot_shuffle_step(minutes: u32) -> u32 {
    mascot::shuffle_step(minutes)
}

#[uniffi::export]
pub fn mascot_shuffle_label(minutes: u32) -> String {
    mascot::shuffle_label(minutes)
}

#[uniffi::export]
pub fn mascot_idle_at(t_seconds: f64) -> MascotIdlePose {
    let (row, frame, secs) = mascot::idle_at(t_seconds);
    MascotIdlePose {
        row,
        frame: frame as u32,
        next_change_ms: (secs * 1000.0).ceil().max(16.0) as u64,
    }
}

// ---------------------------------------------------------------------------
// Break reminders
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SharedReminderSettings {
    pub on: bool,
    pub aloud: bool,
    pub cat_id: String,
    pub eyes_on: bool,
    pub eyes_mins: u16,
    pub posture_on: bool,
    pub posture_mins: u16,
    pub water_on: bool,
    pub water_mins: u16,
}

impl SharedReminderSettings {
    fn to_core(&self) -> reminders::Settings {
        reminders::Settings {
            on: self.on,
            aloud: self.aloud,
            cat: reminders::ReminderCat::from_id(&self.cat_id).unwrap_or_default(),
            every: [
                reminders::Every::new(self.eyes_on, self.eyes_mins),
                reminders::Every::new(self.posture_on, self.posture_mins),
                reminders::Every::new(self.water_on, self.water_mins),
            ],
        }
        .normalized()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SharedReminder {
    pub kind_id: String,
    pub kind_index: u8,
    pub line: u32,
}

fn to_shared_reminder(r: reminders::Reminder) -> SharedReminder {
    SharedReminder {
        kind_id: r.kind.id().to_owned(),
        kind_index: r.kind.index() as u8,
        line: r.line as u32,
    }
}

#[derive(uniffi::Object)]
pub struct NativeReminderClock {
    inner: Mutex<reminders::Clock>,
}

#[uniffi::export]
impl NativeReminderClock {
    #[uniffi::constructor]
    pub fn new(seed: u64) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(reminders::Clock::new(seed)),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &self,
        ms: u64,
        reading: bool,
        listened_ms: u64,
        taken_back_ms: u64,
        free: bool,
        settings: SharedReminderSettings,
    ) -> Option<SharedReminder> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.tick(
            reminders::Now {
                ms,
                reading,
                listened_ms,
                taken_back_ms,
                free,
            },
            &settings.to_core(),
        )
        .map(to_shared_reminder)
    }

    pub fn preview(&self) -> SharedReminder {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        to_shared_reminder(g.preview())
    }

    pub fn elapsed_ms(&self, kind_index: u8) -> u64 {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let kind =
            reminders::Kind::from_index(kind_index as usize).unwrap_or(reminders::Kind::Eyes);
        g.elapsed_ms(kind)
    }
}

#[uniffi::export]
pub fn reminder_line_text(design: u8, kind_index: u8, line: u32) -> String {
    let kind = reminders::Kind::from_index(kind_index as usize).unwrap_or(reminders::Kind::Eyes);
    reminders::line_text(design, kind, line as usize).to_owned()
}

#[uniffi::export]
pub fn reminder_clip_name(design: u8, kind_index: u8, line: u32) -> String {
    let kind = reminders::Kind::from_index(kind_index as usize).unwrap_or(reminders::Kind::Eyes);
    reminders::clip_name(design, kind, line as usize)
}

#[uniffi::export]
pub fn reminder_plain_text(kind_index: u8) -> String {
    let kind = reminders::Kind::from_index(kind_index as usize).unwrap_or(reminders::Kind::Eyes);
    reminders::plain_text(kind).to_owned()
}

#[uniffi::export]
pub fn reminder_cat_valid_id(id: String) -> Option<String> {
    reminders::ReminderCat::from_id(&id).map(|c| c.id().to_owned())
}

// ---------------------------------------------------------------------------
// Seasonal Home decorations
// ---------------------------------------------------------------------------

/// The season of a day, or none.
#[derive(Clone, uniffi::Record)]
pub struct SeasonNow {
    pub kind: u8,
    pub step: u8,
    /// Something on the cards moves in a dark or a light theme.
    pub live_dark: bool,
    pub live_light: bool,
    /// The scene behind the cards depends on where they are.
    pub follows_cards: bool,
    /// For the line under the greeting on Home.
    pub greeting: String,
}

impl SeasonNow {
    fn season(&self) -> seasonal::Season {
        seasonal::Season::from_code(self.kind, self.step)
    }
}

#[uniffi::export]
pub fn season_on(year: i16, month: u8, day: u8) -> Option<SeasonNow> {
    let season = seasonal::Season::on(year, month, day)?;
    let (kind, step) = season.code();
    Some(SeasonNow {
        kind,
        step,
        live_dark: season.lives_on_cards(true),
        live_light: season.lives_on_cards(false),
        follows_cards: season.follows_cards(),
        greeting: season.greeting(month, day),
    })
}

/// [`seasonal::Stage`]; `cards` has x, y, width and height of each, NaN for one not laid out.
#[derive(uniffi::Record)]
pub struct SeasonStage {
    pub width: f32,
    pub height: f32,
    pub dark: bool,
    pub animate: bool,
    pub margin: f32,
    pub bar: f32,
    pub header: f32,
    pub cards: Vec<f32>,
    pub seconds: f32,
}

/// One packed transfer per draw, avoiding lists and a JVM object for each mark.
/// Little endian: the numbers of glows, dots, shapes and points, then
/// x, y, radius, ARGB of each glow and dot; top ARGB, bottom ARGB, line width
/// (negative fills), number of contours and their ends of each shape; x, y of each point.
fn pack(drawing: &seasonal::Drawing) -> Vec<u8> {
    fn argb((rgb, alpha): (u32, f32)) -> u32 {
        ((alpha * 255.0).round() as u32) << 24 | rgb
    }
    let marks = drawing.glows.len() + drawing.dots.len();
    let mut out = Vec::with_capacity(16 + marks * 16 + drawing.points.len() * 9);
    let mut put = |bits: u32| out.extend_from_slice(&bits.to_le_bytes());
    for count in [
        drawing.glows.len(),
        drawing.dots.len(),
        drawing.shapes.len(),
        drawing.points.len(),
    ] {
        put(count as u32);
    }
    let glows = drawing
        .glows
        .iter()
        .map(|g| (g.at, g.radius, g.rgb, g.alpha));
    let dots = drawing
        .dots
        .iter()
        .map(|d| (d.at, d.radius, d.rgb, d.alpha));
    for ([x, y], radius, rgb, alpha) in glows.chain(dots) {
        for bits in [
            x.to_bits(),
            y.to_bits(),
            radius.to_bits(),
            argb((rgb, alpha)),
        ] {
            put(bits);
        }
    }
    for shape in &drawing.shapes {
        put(argb(shape.paint.top));
        put(argb(shape.paint.bottom));
        put(shape.stroke.unwrap_or(-1.0).to_bits());
        put(shape.ends.len() as u32);
        for &end in &shape.ends {
            put(end);
        }
    }
    for point in &drawing.points {
        put(point[0].to_bits());
        put(point[1].to_bits());
    }
    out
}

/// What is drawn behind the cards.
#[uniffi::export]
pub fn season_behind(season: SeasonNow, stage: SeasonStage) -> Vec<u8> {
    let cards = std::array::from_fn(|i| {
        let card = stage.cards.get(i * 4..i * 4 + 4)?;
        card.iter()
            .all(|value| value.is_finite())
            .then(|| seasonal::Card {
                x: card[0],
                y: card[1],
                width: card[2],
                height: card[3],
            })
    });
    pack(&seasonal::behind(
        season.season(),
        &seasonal::Stage {
            width: stage.width,
            height: stage.height,
            dark: stage.dark,
            animate: stage.animate,
            margin: stage.margin,
            // Only the link to the Library is up there, on the right.
            free_corner: true,
            bar: stage.bar,
            header: stage.header,
            cards,
            seconds: stage.seconds,
        },
    ))
}

/// What lies on a card, relative to it.
#[uniffi::export]
pub fn season_top(season: SeasonNow, card: u8, width: f32, dark: bool) -> Vec<u8> {
    pack(&seasonal::tops(season.season(), card, width, dark))
}

/// What moves on a card, relative to it, so that it scrolls along exactly.
#[uniffi::export]
pub fn season_live(
    season: SeasonNow,
    card: u8,
    width: f32,
    seconds: f32,
    dark: bool,
    animate: bool,
) -> Vec<u8> {
    let mut cards = [None; 4];
    if let Some(slot) = cards.get_mut(usize::from(card)) {
        *slot = Some(seasonal::Card {
            x: 0.0,
            y: 0.0,
            width,
            height: 0.0,
        });
    }
    pack(&seasonal::live(
        season.season(),
        &seasonal::Stage {
            width,
            height: 0.0,
            dark,
            animate,
            margin: 0.0,
            free_corner: true,
            bar: 0.0,
            header: 0.0,
            cards,
            seconds,
        },
    ))
}

/// Sizes and places are in pixels of the design's sheet.
#[derive(uniffi::Record)]
pub struct MascotHat {
    pub width: i32,
    pub height: i32,
    pub rgba: Vec<u8>,
    pub left: i32,
    /// For each row of the sheet, the top in each of its frames.
    pub tops: Vec<i32>,
}

#[uniffi::export]
pub fn mascot_hat(season: SeasonNow, design: u8) -> MascotHat {
    let season = season.season();
    let (width, height, rgba) = season.hat_art(design);
    MascotHat {
        width: width as i32,
        height: height as i32,
        rgba,
        left: season.hat_origin(design, mascot::ROW_IDLE, 0).0.into(),
        tops: (0..=mascot::ROW_FLUTE)
            .flat_map(|row| (0..mascot::FRAMES).map(move |frame| (row, frame)))
            .map(|(row, frame)| season.hat_origin(design, row, frame).1.into())
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// Updates & Changelog
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SharedReleaseInfo {
    pub tag: String,
    pub version_formatted: String,
    pub notes: String,
    pub asset_name: String,
    pub download_url: String,
    pub sha256_url: Option<String>,
    pub sha256_digest: Option<String>,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SharedChangelogSection {
    pub heading: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SharedChangelogRelease {
    pub version: String,
    pub date: String,
    pub sections: Vec<SharedChangelogSection>,
}

#[uniffi::export]
pub fn update_latest_api_url() -> String {
    update::LATEST_RELEASE_API_URL.to_owned()
}

#[uniffi::export]
pub fn update_releases_page_url() -> String {
    update::RELEASES_PAGE.to_owned()
}

#[uniffi::export]
pub fn update_is_allowed_download_host(host: String) -> bool {
    update::is_allowed_download_host(&host)
}

#[uniffi::export]
pub fn update_normalize_version_tag(raw: String) -> String {
    update::normalize_version_tag(&raw)
}

/// Compare two version strings (`-1` if `a < b`, `0` if equal, `1` if `a > b`), or `None` if unparseable.
#[uniffi::export]
pub fn update_compare_versions(a: String, b: String) -> Option<i32> {
    let va = update::parse_version(&update::normalize_version_tag(&a))?;
    let vb = update::parse_version(&update::normalize_version_tag(&b))?;
    Some(match va.cmp(&vb) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    })
}

#[uniffi::export]
pub fn update_parse_github_release(
    json: String,
    asset_name: String,
) -> Result<SharedReleaseInfo, ReaderError> {
    let parsed = update::parse_github_release(&json, &asset_name, false)
        .map_err(|detail| ReaderError::Open { detail })?;
    Ok(SharedReleaseInfo {
        tag: parsed.tag,
        version_formatted: update::format_version(parsed.version),
        notes: parsed.notes,
        asset_name: parsed.asset_name,
        download_url: parsed.download_url,
        sha256_url: parsed.sha256_url,
        sha256_digest: parsed.sha256_digest,
        size: parsed.size,
    })
}

fn to_shared_changelog(r: update::ChangelogRelease) -> SharedChangelogRelease {
    SharedChangelogRelease {
        version: r.version_str,
        date: r.date,
        sections: r
            .sections
            .into_iter()
            .map(|s| SharedChangelogSection {
                heading: s.heading,
                items: s.items,
            })
            .collect(),
    }
}

#[uniffi::export]
pub fn update_parse_changelog(markdown: String) -> Vec<SharedChangelogRelease> {
    update::parse_changelog(&markdown)
        .into_iter()
        .map(to_shared_changelog)
        .collect()
}

#[uniffi::export]
pub fn update_releases_since(
    markdown: String,
    previous: Option<String>,
    current: String,
    max_count: u32,
) -> Vec<SharedChangelogRelease> {
    let all = update::parse_changelog(&markdown);
    update::releases_since(&all, previous.as_deref(), &current, max_count as usize)
        .into_iter()
        .map(to_shared_changelog)
        .collect()
}
