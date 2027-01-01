mod analysis;
mod anki;
mod audio;
mod backup;
pub use backup::{backup_export, backup_inspect, backup_profile_json, backup_stage};
mod bilibili;
mod catalogues;
mod comic_files;
mod comic_time;
mod comic_view;
mod comic_web;
mod comics;
mod covers;
mod cut;
mod dict;
mod dict_legacy;
mod dropbox;
mod european;
mod fonts;
mod gloss;
mod help;
mod japanese;
mod korean;
mod library;
mod library_stats;
mod progress;
mod replace;
mod review;
mod review_bring;
mod review_browse;
mod review_desk;
mod review_edit;
mod review_extras;
mod review_link;
mod review_sync;
mod script;
mod shared_ui;
mod stats;
pub use progress::{progress_overview, progress_range};
mod sync;
mod sync_files;
mod sync_wire;
mod typeset;
mod updates;
pub use script::ScriptTarget;
mod vn;
mod vocab;
pub use analysis::{LocalAnalyzerInfo, local_analyzer_for_book};
pub use anki::{
    AnkiScriptForms, anki_default_field_template, anki_freq_marker_name, anki_resolve_scripts,
};
pub use audio::{
    AudioProfileSummary, BookAudioSummary, HbookImportResult, HbookInspectInfo, NativeAudioClip,
    NativeChapterAudio, SpokenSentence, azure_clip_filename, chapter_native_narration,
    chapter_spoken_sentences, export_hbook, import_hbook, inspect_hbook, record_azure_profile,
    scan_book_audio,
};
pub use catalogues::{
    DuChineseChapterInput, DuruEditionEntry, SlowChineseEpisodeEntry, SlowChineseTranscript,
    build_duchinese_epub, build_slow_chinese_epub, duru_catalogue_entries,
    parse_slow_chinese_archive, parse_slow_chinese_transcript,
};
pub use comic_view::{
    ComicFrame, ComicGroup, ComicPlace, ComicSheet, ComicSize, ComicStrip, ComicView,
};
pub use comics::{
    ComicBubble, ComicModelFile, ComicReader, ComicRect, ComicSpot, ComicText, comic_language,
    comic_model_files,
};
pub use dict::{
    DefaultDictInfo, DictError, DictFreqBadge, DictInfo, DictLookupGroup, DictSense,
    DictionaryEngine, dict_default_specs, dict_is_revision_newer,
};
pub use european::{
    EuropeanHighlightSpan, EuropeanReadability, compute_european_readability,
    highlight_european_utf16, load_european_pos_model, search_european_lemma_utf16,
};
pub use fonts::{
    FontArchiveMember, FontDownload, FontDownloadFile, FontFaceInfo, FontFamilyInfo,
    font_downloads, scan_font_files,
};
pub use japanese::{
    GeneratedFuriganaSpan, SudachiModelSpec, Utf16Span, japanese_format_anki_furigana,
    japanese_generate_furigana_utf16, japanese_highlight_chapter_utf16,
    japanese_search_lemma_utf16, japanese_word_level_badges, load_sudachi_model,
    sudachi_model_loaded, sudachi_model_spec, unload_sudachi_model,
};
pub use library::{
    AcrossReading, MarkReadPreview, ReadingPathBookInput, ReadingPathOptions, ReadingPathResult,
    ReadingPathStep, ShelfBookSummary, SyncedAnalysisImportResult, build_and_save_book_profile,
    build_and_save_book_profile_with_sync, compute_across_books_learned, compute_reading_path,
    compute_reading_path_v2, import_synced_book_analysis, materialize_synced_book_profile,
    preview_mark_read, read_synced_analysis_meta_json, reading_path_step_study_tsv,
    reading_path_step_study_tsv_v2, reconcile_across_books, summarize_cached_profiles,
    synced_analysis_beats_local,
};
pub use stats::{
    MergedBookSessionRecord, RawBookSessionRecord, StreakSummary, stats_compute_streaks,
    stats_count_chars_batch, stats_count_chars_lang, stats_merge_book_sessions,
    stats_merge_sessions_json, stats_short_book_title, stats_should_show_session_summary,
    stats_speed_cpm, stats_split_proportional,
};
pub use sync::{
    SyncMergeJson, SyncPlaceChange, dropbox_cloud_analysis_path, dropbox_obsolete_analysis_paths,
    sync_analysis_meta_beats, sync_anki_known_for_sync_json, sync_anki_known_langs_to_apply,
    sync_build_local_anki_known_json, sync_canonical_column_key, sync_compare_places_json,
    sync_dict_title_key, sync_dismiss_anki_known_json, sync_is_valid_audio_rel_path,
    sync_merge_anki_known_json, sync_merge_custom_columns_json, sync_merge_lastingtales_json,
    sync_merge_lookups_json, sync_merge_read_books_json, sync_merge_saved_items_json,
    sync_merge_tombstones_json, sync_parse_danmei_code,
};
pub use vn::{
    VnBuiltSlide, VnChapterBlock, VnGroupingKind, VnSlideFragment, VnTextRange, vn_build_slides,
    vn_speaker, vn_split_paragraph,
};
pub use vocab::{
    AnalyzedCharRow, AnalyzedGrammarRow, AnalyzedSectionRow, AnalyzedWordRow, BookAnalysisReport,
    BookAnalysisSession, CurriculumKind, CurriculumLevelMeta, HighlightSpan, KnownWordEntry,
    LangVocabInput, PinyinToneSpan, SuggestedWord, VocabMatcher, VocabSnapshotInput,
    WordKnowledgeStatus, curriculum_level_metas, fold_chinese_t2s, format_vocab_word_list,
    parse_imported_word_list, pinyin_tone_spans, word_level_badges_for_lang,
};

use hanstat_reading_core::epub::Epub;
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
use hanstat_reading_core::position::{BookPosition, ChapterOffsets};
use hanstat_reading_core::script::{fold_s2t, fold_t2s};
use hanstat_reading_core::search;
use hanstat_reading_core::tree::{self, Chapter, SheetCache};
use std::path::Path;
use std::sync::{Arc, Mutex};

uniffi::setup_scaffolding!();

/// Expand a dictionary lookup term into deduplicated script variants
/// (`original`, OpenCC Traditional->Simplified, OpenCC Simplified->Traditional).
#[uniffi::export]
pub fn lookup_variants(text: String) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(3);
    out.push(trimmed.to_string());
    let simp = fold_t2s(trimmed);
    if !out.contains(&simp) {
        out.push(simp);
    }
    let trad = fold_s2t(trimmed);
    if !out.contains(&trad) {
        out.push(trad);
    }
    out
}

#[derive(thiserror::Error, Debug, uniffi::Error)]
pub enum ReaderError {
    #[error("{detail}")]
    Open { detail: String },
    #[error("Chapter {spine} is outside this book")]
    MissingChapter { spine: u32 },
    #[error("Could not access the current chapter")]
    ChapterUnavailable,
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum TextEncoding {
    Auto,
    Utf8,
    Windows1252,
    Gb18030,
    Big5,
    EucKr,
    Utf16Le,
    Utf16Be,
}

impl From<TextEncoding> for EncodingChoice {
    fn from(value: TextEncoding) -> Self {
        match value {
            TextEncoding::Auto => Self::Auto,
            TextEncoding::Utf8 => Self::Utf8,
            TextEncoding::Windows1252 => Self::Windows1252,
            TextEncoding::Gb18030 => Self::Gb18030,
            TextEncoding::Big5 => Self::Big5,
            TextEncoding::EucKr => Self::EucKr,
            TextEncoding::Utf16Le => Self::Utf16Le,
            TextEncoding::Utf16Be => Self::Utf16Be,
        }
    }
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum TextLanguage {
    Auto,
    Chinese,
    Korean,
    Japanese,
    English,
    German,
    French,
    Spanish,
    Indonesian,
}

impl From<TextLanguage> for LanguageChoice {
    fn from(value: TextLanguage) -> Self {
        match value {
            TextLanguage::Auto => Self::Auto,
            TextLanguage::Chinese => Self::Chinese,
            TextLanguage::Korean => Self::Korean,
            TextLanguage::Japanese => Self::Japanese,
            TextLanguage::English => Self::English,
            TextLanguage::German => Self::German,
            TextLanguage::French => Self::French,
            TextLanguage::Spanish => Self::Spanish,
            TextLanguage::Indonesian => Self::Indonesian,
        }
    }
}

#[derive(uniffi::Record)]
pub struct ContentsEntry {
    pub label: String,
    pub depth: u32,
    pub spine: u32,
    pub fragment: Option<String>,
}

#[derive(uniffi::Record)]
pub struct BookInfo {
    pub title: String,
    pub author: String,
    pub lang: String,
    pub traditional: bool,
    pub text_encoding: Option<String>,
    pub chapter_count: u32,
    pub contents: Vec<ContentsEntry>,
    /// Spine index of the EPUB 3 `bodymatter` / EPUB 2 `start` landmark, if declared.
    pub bodymatter_spine: Option<u32>,
}

#[derive(uniffi::Record)]
pub struct RubyAnnotation {
    pub start: u32,
    pub end: u32,
    pub reading: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

#[derive(uniffi::Record)]
pub struct ReaderImage {
    pub path: String,
    pub fit_page: bool,
    /// UTF-16 offset into `ChapterSource::text` where this image appears.
    pub offset: u32,
    pub inline: bool,
    /// CSS width/height in multiples of the reader's text size; 0: auto.
    pub width: f32,
    /// CSS width as a fraction of page width (0..1); 0: auto.
    pub width_pct: f32,
    pub height: f32,
    /// CSS height as a fraction of page height (0..1); 0: auto.
    pub height_pct: f32,
    /// CSS max-width as a fraction of page width (0..1); 0: auto.
    pub max_width_pct: f32,
    /// CSS float: 0 = none, 1 = left, 2 = right.
    pub float_side: u8,
    /// Enclosing block's horizontal alignment (`text-align`).
    pub align: TextAlign,
    /// Vertical space before this standalone image (base units & % of width).
    pub space_before: f32,
    pub space_before_pct: f32,
    /// Keep-together group ID (`break-inside: avoid` / `<figure>`), 0 = none.
    pub keep_group: u32,
    /// Hint to invert dark-on-transparent line-art images on dark themes.
    pub filter_invert: bool,
    /// Where a tap on it leads (`start` and `end` mean nothing).
    pub link: Option<ChapterLink>,
    /// The number of the cell it is in, counted through all tables of the chapter.
    pub cell: Option<u32>,
    /// Its own width in CSS pixels; 0: the file does not say.
    pub natural_width: f32,
    /// Its size, a multiple of the reader's text size, where it stands in its line as a
    /// character does; 0: it has a place of its own.
    pub line_width: f32,
    pub line_height: f32,
    /// The margins of the blocks around it, as those of a paragraph.
    pub inset_start: f32,
    pub inset_end: f32,
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
}

/// How the book's CSS sets a run of text (the desktop reader draws the same).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TextLook {
    /// Font size, a multiple of the reader's text size.
    pub scale: f32,
    pub bold: bool,
    pub italic: bool,
    /// CSS `opacity` (0–1), multiplied down from the ancestors.
    pub opacity: f32,
    /// CSS `letter-spacing`, a multiple of this text's own font size.
    pub letter_spacing: f32,
    /// CSS `color` as 0xAARRGGBB; None = theme ink.
    pub color: Option<u32>,
    /// Inline CSS `background-color` as 0xAARRGGBB; None = transparent.
    pub background: Option<u32>,
    pub underline: bool,
    /// `text-decoration-style: wavy` (CLREQ §5.2 书名号甲式).
    pub underline_wavy: bool,
    /// `text-decoration: overline`.
    pub overline: bool,
    pub strike: bool,
    /// CSS `text-emphasis`: "" = none, "\u{0001}" = auto filled, "\u{0002}" = auto open, else mark.
    pub emphasis: String,
    /// CSS `text-emphasis-color` as 0xAARRGGBB; None = current text color.
    pub emphasis_color: Option<u32>,
    /// CSS `text-emphasis-position` horizontal side: 0 = language default (under for Chinese,
    /// over for JA/KO), 1 = explicit `under`, -1 = explicit `over`.
    pub emphasis_under: i8,
    pub emphasis_left: bool,
    /// CSS `vertical-align`: 0 = baseline, 1 = super, 2 = sub.
    pub valign: u8,
    /// CSS `font-family` slot: 0 = default, 1 = serif, 2 = sans, 3 = kai, 4 = mono, 5 = cursive.
    pub family: u8,
    /// CSS `text-combine-upright` (tate-chu-yoko in vertical text).
    pub combine: bool,
    /// CSS `font-variant: small-caps` / `font-variant-caps: small-caps`.
    pub small_caps: bool,
    /// CSS `text-transform`: 0 = none, 1 = uppercase, 2 = lowercase, 3 = capitalize, 4 = full-width.
    pub text_transform: u8,
}

impl Default for TextLook {
    fn default() -> Self {
        hanstat_reading_core::chapter::TextLook::default().into()
    }
}

#[cfg(test)]
impl TextLook {
    fn same(&self, other: &Self) -> bool {
        let to_core = |l: &Self| hanstat_reading_core::chapter::TextLook {
            scale: l.scale,
            bold: l.bold,
            italic: l.italic,
            opacity: l.opacity,
            letter_spacing: l.letter_spacing,
            color: l.color,
            background: l.background,
            underline: l.underline,
            underline_wavy: l.underline_wavy,
            overline: l.overline,
            strike: l.strike,
            emphasis: l.emphasis.clone(),
            emphasis_color: l.emphasis_color,
            emphasis_under: l.emphasis_under,
            emphasis_left: l.emphasis_left,
            valign: l.valign,
            family: l.family,
            combine: l.combine,
            small_caps: l.small_caps,
            text_transform: l.text_transform,
        };
        to_core(self).same(&to_core(other))
    }
}

impl From<hanstat_reading_core::chapter::TextAlign> for TextAlign {
    fn from(a: hanstat_reading_core::chapter::TextAlign) -> Self {
        match a {
            hanstat_reading_core::chapter::TextAlign::Start => Self::Start,
            hanstat_reading_core::chapter::TextAlign::Center => Self::Center,
            hanstat_reading_core::chapter::TextAlign::End => Self::End,
        }
    }
}

impl From<hanstat_reading_core::chapter::TextLook> for TextLook {
    fn from(l: hanstat_reading_core::chapter::TextLook) -> Self {
        Self {
            scale: l.scale,
            bold: l.bold,
            italic: l.italic,
            opacity: l.opacity,
            letter_spacing: l.letter_spacing,
            color: l.color,
            background: l.background,
            underline: l.underline,
            underline_wavy: l.underline_wavy,
            overline: l.overline,
            strike: l.strike,
            emphasis: l.emphasis,
            emphasis_color: l.emphasis_color,
            emphasis_under: l.emphasis_under,
            emphasis_left: l.emphasis_left,
            valign: l.valign,
            family: l.family,
            combine: l.combine,
            small_caps: l.small_caps,
            text_transform: l.text_transform,
        }
    }
}

impl From<hanstat_reading_core::chapter::RubyAnnotation> for RubyAnnotation {
    fn from(r: hanstat_reading_core::chapter::RubyAnnotation) -> Self {
        Self {
            start: r.start,
            end: r.end,
            reading: r.reading,
        }
    }
}

impl From<hanstat_reading_core::chapter::ReaderImage> for ReaderImage {
    fn from(i: hanstat_reading_core::chapter::ReaderImage) -> Self {
        Self {
            path: i.path,
            fit_page: i.fit_page,
            offset: i.offset,
            inline: i.inline,
            width: i.width,
            width_pct: i.width_pct,
            height: i.height,
            height_pct: i.height_pct,
            max_width_pct: i.max_width_pct,
            float_side: i.float_side,
            align: i.align.into(),
            space_before: i.space_before,
            space_before_pct: i.space_before_pct,
            keep_group: i.keep_group,
            filter_invert: i.filter_invert,
            link: i.link.map(Into::into),
            cell: None,
            natural_width: 0.0,
            line_width: 0.0,
            line_height: 0.0,
            inset_start: i.inset_start,
            inset_end: i.inset_end,
            inset_start_pct: i.inset_start_pct,
            inset_end_pct: i.inset_end_pct,
        }
    }
}

impl From<hanstat_reading_core::chapter::ReaderRule> for ReaderRule {
    fn from(r: hanstat_reading_core::chapter::ReaderRule) -> Self {
        Self {
            offset: r.offset,
            width: r.width,
            width_pct: r.width_pct,
            thickness: r.thickness,
            opacity: r.opacity,
            space_before: r.space_before,
            space_before_pct: r.space_before_pct,
            inset_start: r.inset_start,
            inset_end: r.inset_end,
            inset_start_pct: r.inset_start_pct,
            inset_end_pct: r.inset_end_pct,
        }
    }
}

impl From<hanstat_reading_core::chapter::ChapterLink> for ChapterLink {
    fn from(l: hanstat_reading_core::chapter::ChapterLink) -> Self {
        Self {
            start: l.start,
            end: l.end,
            spine: l.spine,
            fragment: l.fragment,
            footnote: l.footnote,
        }
    }
}

impl From<hanstat_reading_core::chapter::StyledRun> for StyledRun {
    fn from(r: hanstat_reading_core::chapter::StyledRun) -> Self {
        Self {
            start: r.start,
            end: r.end,
            look: r.look.into(),
        }
    }
}

impl From<hanstat_reading_core::chapter::ReaderTableCell> for ReaderTableCell {
    fn from(c: hanstat_reading_core::chapter::ReaderTableCell) -> Self {
        Self {
            utf16_start: c.utf16_start,
            utf16_end: c.utf16_end,
            colspan: c.colspan,
            is_header: c.is_header,
            align: c.align.into(),
            look: c.look.into(),
            runs: c.runs.into_iter().map(Into::into).collect(),
            background: c.background,
            border_color: c.border_color,
            border_width: c.border_width,
        }
    }
}

impl From<hanstat_reading_core::chapter::ReaderTableRow> for ReaderTableRow {
    fn from(r: hanstat_reading_core::chapter::ReaderTableRow) -> Self {
        Self {
            cells: r.cells.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<hanstat_reading_core::chapter::ReaderTable> for ReaderTable {
    fn from(t: hanstat_reading_core::chapter::ReaderTable) -> Self {
        Self {
            offset: t.offset,
            end_offset: t.end_offset,
            space_before: t.space_before,
            space_before_pct: t.space_before_pct,
            inset_start: t.inset_start,
            inset_end: t.inset_end,
            inset_start_pct: t.inset_start_pct,
            inset_end_pct: t.inset_end_pct,
            keep_group: t.keep_group,
            border_color: t.border_color,
            columns: t.columns,
            rows: t.rows.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<hanstat_reading_core::chapter::ParagraphStyle> for ParagraphStyle {
    fn from(p: hanstat_reading_core::chapter::ParagraphStyle) -> Self {
        Self {
            start: p.start,
            heading: p.heading,
            align: p.align.into(),
            justify: p.justify,
            indent: p.indent,
            indent_em: p.indent_em,
            indent_pct: p.indent_pct,
            own_indent: p.own_indent,
            word_break: p.word_break,
            quote: p.quote,
            break_before: p.break_before,
            look: p.look.into(),
            runs: p.runs.into_iter().map(Into::into).collect(),
            line_height: p.line_height,
            space_before: p.space_before,
            space_before_pct: p.space_before_pct,
            reader_gap: p.reader_gap,
            inset_start: p.inset_start,
            inset_end: p.inset_end,
            inset_start_pct: p.inset_start_pct,
            inset_end_pct: p.inset_end_pct,
            uncounted: p.uncounted,
            break_after: p.break_after,
            background: p.background,
            border_color: p.border_color,
            border_top: p.border_top,
            border_right: p.border_right,
            border_bottom: p.border_bottom,
            border_left: p.border_left,
            border_radius: p.border_radius,
            pad_top: p.pad_top,
            pad_bottom: p.pad_bottom,
            list_item: p.list_item,
            list_depth: p.list_depth,
            box_id: p.box_id,
            keep_group: p.keep_group,
            drop_cap_chars: p.drop_cap_chars,
            drop_cap_lines: p.drop_cap_lines,
            lang: p.lang,
        }
    }
}

/// Inline text set differently from its paragraph (`<b>`, `<span style=…>`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct StyledRun {
    /// UTF-16 offsets in `ChapterSource::text`.
    pub start: u32,
    pub end: u32,
    pub look: TextLook,
}

#[derive(uniffi::Record)]
pub struct ParagraphStyle {
    /// UTF-16 start offset of the paragraph segment in `ChapterSource::text`.
    pub start: u32,
    pub heading: bool,
    pub align: TextAlign,
    /// Whether this paragraph is eligible for full justification (`false` for explicit
    /// ragged-left verses, letters, lists, captions, or headings).
    pub justify: bool,
    pub indent: bool,
    /// Exact CSS `text-indent` in em (may be negative for hanging indents; 0 when unset).
    pub indent_em: f32,
    /// Percentage CSS `text-indent` as a fraction of the containing width.
    pub indent_pct: f32,
    /// Whether the book explicitly set CSS `text-indent` (including `text-indent: 0`).
    pub own_indent: bool,
    /// CSS `word-break`: 0 = auto/unset, 1 = keep-all (Words), 2 = break-all (Syllables).
    pub word_break: u8,
    pub quote: bool,
    pub break_before: bool,
    /// The paragraph's own text look; `runs` differ from it.
    pub look: TextLook,
    pub runs: Vec<StyledRun>,
    /// CSS `line-height` as a factor of the font size; 0: the reader's.
    pub line_height: f32,
    /// The book's space before the paragraph (CSS margins, collapsed, and
    /// padding), in multiples of the reader's text size …
    pub space_before: f32,
    /// … and as a fraction of the page width (percentage margins).
    pub space_before_pct: f32,
    /// A text paragraph: the reader's paragraph spacing follows it, as on
    /// the desktop; else the book's margins do (headings, title pages).
    pub reader_gap: bool,
    /// Side margins and padding of the enclosing blocks, in multiples of
    /// the reader's text size.
    pub inset_start: f32,
    pub inset_end: f32,
    /// Percentage side margins/padding as a fraction of page width.
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
    /// Shown but never counted (an author's note, `Block::uncounted`):
    /// reading stats leave its letters out.
    pub uncounted: bool,
    /// CSS `break-after: page`.
    pub break_after: bool,
    /// Block CSS background colour (0xAARRGGBB).
    pub background: Option<u32>,
    /// Block CSS border colour (0xAARRGGBB); None = border/ink colour.
    pub border_color: Option<u32>,
    /// Block CSS border widths (top, right, bottom, left) in base units.
    pub border_top: f32,
    pub border_right: f32,
    pub border_bottom: f32,
    pub border_left: f32,
    /// Block CSS `border-radius` in base units.
    pub border_radius: f32,
    /// Inner vertical padding for boxed blocks (background or border), in base units.
    pub pad_top: f32,
    pub pad_bottom: f32,
    /// HTML `<li>` (`Display::ListItem`).
    pub list_item: bool,
    /// List nesting depth (`0` outside lists, `1+` inside `<ul>`/`<ol>`).
    pub list_depth: u8,
    /// Shared ID for consecutive paragraphs inside the same bordered/shaded box (0 = none).
    pub box_id: u32,
    /// Keep-together group ID (`break-inside: avoid` / `<figure>`), 0 = none.
    pub keep_group: u32,
    /// Floated drop-cap character count at the start of the paragraph (0 = none).
    pub drop_cap_chars: u8,
    /// Number of lines the drop cap spans (typically 2 or 3; 0 = none).
    pub drop_cap_lines: u8,
    /// Optional per-element language tag (`xml:lang` / `lang`).
    pub lang: Option<String>,
}

/// An internal `<a href>` link inside a chapter pointing to another chapter or footnote anchor.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ChapterLink {
    /// UTF-16 offsets in `ChapterSource::text`.
    pub start: u32,
    pub end: u32,
    pub spine: u32,
    pub fragment: Option<String>,
    /// True for EPUB 3 `noteref` / superscript footnote references.
    pub footnote: bool,
}

/// A horizontal rule (`<hr>`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct ReaderRule {
    /// UTF-16 offset into `ChapterSource::text`.
    pub offset: u32,
    /// CSS width in multiples of the reader's text size; 0: not given.
    pub width: f32,
    /// CSS width as a fraction of the page width; 0: not given.
    pub width_pct: f32,
    /// Line thickness in multiples of the reader's text size.
    pub thickness: f32,
    pub opacity: f32,
    /// Space before, as for [`ParagraphStyle`].
    pub space_before: f32,
    pub space_before_pct: f32,
    pub inset_start: f32,
    pub inset_end: f32,
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReaderTableCell {
    pub utf16_start: u32,
    pub utf16_end: u32,
    pub colspan: u16,
    pub is_header: bool,
    pub align: TextAlign,
    pub look: TextLook,
    pub runs: Vec<StyledRun>,
    pub background: Option<u32>,
    pub border_color: Option<u32>,
    pub border_width: f32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReaderTableRow {
    pub cells: Vec<ReaderTableCell>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ReaderTable {
    pub offset: u32,
    pub end_offset: u32,
    pub space_before: f32,
    pub space_before_pct: f32,
    pub inset_start: f32,
    pub inset_end: f32,
    pub inset_start_pct: f32,
    pub inset_end_pct: f32,
    pub keep_group: u32,
    pub border_color: Option<u32>,
    pub rows: Vec<ReaderTableRow>,
    /// The widths the columns ask for (`table_column_widths`).
    pub columns: Vec<f32>,
}

/// The widths of the columns of a table `width` wide (`ReaderTable::columns`).
#[uniffi::export]
pub fn table_column_widths(columns: Vec<f32>, width: f32, em: f32, pad: f32) -> Vec<f32> {
    hanstat_reading_core::chapter::column_widths(&columns, width, em, pad)
}

/// The text of a note, a line for each paragraph.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteText {
    /// In the script the book is shown in.
    pub shown: String,
    /// In the book's own script, letter for letter as `shown`: for lookups.
    pub original: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SpoilerRange {
    /// UTF-16 offsets in `ChapterSource::text`.
    pub start: u32,
    pub end: u32,
}

#[derive(uniffi::Record)]
pub struct ChapterSource {
    pub path: String,
    /// NUL marks non-rendered separators in the shared chapter indexing.
    pub text: String,
    /// Annotation offsets use UTF-16 for the Android text renderer.
    pub ruby: Vec<RubyAnnotation>,
    pub images: Vec<ReaderImage>,
    /// Horizontal rules (`<hr>`) and where they appear.
    pub rules: Vec<ReaderRule>,
    /// Structured HTML / CSS tables and where they appear.
    pub tables: Vec<ReaderTable>,
    /// Per-paragraph layout conventions mapped by UTF-16 start offset.
    pub paragraphs: Vec<ParagraphStyle>,
    /// Spoiler/translation ranges (UTF-16 offsets, e.g. DuChinese English translations).
    pub spoiler_ranges: Vec<SpoilerRange>,
    /// Internal EPUB `<a href>` chapter and footnote links.
    pub links: Vec<ChapterLink>,
    /// The book's own text while `text` shows the other script (same offsets):
    /// lookups, word marks and Anki sentences read this.
    pub original: Option<String>,
}

#[derive(uniffi::Record)]
pub struct SourcePosition {
    pub spine: u32,
    pub source: u32,
}

#[derive(uniffi::Record)]
pub struct ReaderMatch {
    pub spine: u32,
    pub start: u32,
    pub end: u32,
    pub utf16_start: u32,
    pub utf16_end: u32,
    pub excerpt: String,
    pub excerpt_match_start: u32,
    pub excerpt_match_end: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct QuoteDims {
    pub width: u32,
    pub height: u32,
}

/// Dimensions `(width, height)` for a quote aspect (`"square"`, `"landscape"`/`"horizontal"`,
/// `"portrait"`/`"vertical"`).
#[uniffi::export]
pub fn quote_aspect_dims(aspect: String) -> QuoteDims {
    let a = match aspect.as_str() {
        "landscape" | "horizontal" => hanstat_reading_core::quote::QuoteAspect::Horizontal,
        "portrait" | "vertical" => hanstat_reading_core::quote::QuoteAspect::Vertical,
        _ => hanstat_reading_core::quote::QuoteAspect::Square,
    };
    let (width, height) = a.dims();
    QuoteDims { width, height }
}

/// Format the optional quote card footer line (`author · chapter · date`).
#[uniffi::export]
pub fn quote_format_meta_line(
    author: Option<String>,
    chapter: Option<String>,
    date: Option<String>,
) -> Option<String> {
    hanstat_reading_core::quote::format_meta_line(
        author.as_deref(),
        chapter.as_deref(),
        date.as_deref(),
    )
}

/// Library fuzzy + `*`/`?` glob + Traditional↔Simplified search against one entry's texts.
#[uniffi::export]
pub fn search_query_matches(query: String, texts: Vec<String>) -> bool {
    let q = search::Query::new(&query);
    q.matches(texts.iter().map(String::as_str))
}

/// Batch library search: returns the 0-based indices of `entries` matching `query`.
#[uniffi::export]
pub fn search_filter_indices(query: String, entries: Vec<Vec<String>>) -> Vec<u32> {
    let q = search::Query::new(&query);
    if q.is_empty() {
        return (0..entries.len() as u32).collect();
    }
    entries
        .iter()
        .enumerate()
        .filter_map(|(i, texts)| {
            q.matches(texts.iter().map(String::as_str))
                .then_some(i as u32)
        })
        .collect()
}

pub(crate) struct CachedChapter {
    pub(crate) spine: u32,
    pub(crate) tree: Chapter,
    pub(crate) offsets: ChapterOffsets,
}

const CHAPTER_CACHE_CAP: usize = 3;

#[derive(Default)]
struct ChapterCache {
    sheets: SheetCache,
    /// Small LRU (most-recently-used at the back) so prefetching `N+1` does
    /// not evict the active chapter `N` or `N-1`.
    entries: Vec<CachedChapter>,
}

#[derive(uniffi::Object)]
pub struct ReaderBook {
    epub: Epub,
    cache: Mutex<ChapterCache>,
    /// The file and options it was opened with: analysis reads the text
    /// again the way the desktop does (`extract`).
    source: (std::path::PathBuf, EncodingChoice, LanguageChoice),
    script: Mutex<script::ScriptSlot>,
}

#[uniffi::export]
impl ReaderBook {
    #[uniffi::constructor]
    pub fn open(
        path: String,
        encoding: TextEncoding,
        language: TextLanguage,
    ) -> Result<Arc<Self>, ReaderError> {
        let epub = Epub::open_bounded(Path::new(&path), encoding.into(), language.into())
            .map_err(|detail| ReaderError::Open { detail })?;
        Ok(Arc::new(Self {
            epub,
            cache: Mutex::default(),
            source: (path.into(), encoding.into(), language.into()),
            script: Mutex::default(),
        }))
    }

    pub fn info(&self) -> BookInfo {
        BookInfo {
            title: self.epub.title.clone(),
            author: self.epub.author.clone(),
            lang: self.epub.lang.tag().to_owned(),

            traditional: self.epub.language.as_deref().is_some_and(|tag| {
                tag.split(['-', '_']).any(|part| {
                    ["Hant", "TW", "HK", "MO"]
                        .iter()
                        .any(|code| part.eq_ignore_ascii_case(code))
                })
            }),
            text_encoding: self.epub.text_encoding.map(str::to_owned),
            chapter_count: self.epub.spine.len() as u32,
            contents: self
                .epub
                .toc
                .iter()
                .map(|entry| ContentsEntry {
                    label: entry.label.clone(),
                    depth: entry.depth as u32,
                    spine: entry.spine as u32,
                    fragment: entry.fragment.clone(),
                })
                .collect(),
            bodymatter_spine: self
                .epub
                .landmarks
                .get("bodymatter")
                .map(|(sp, _)| *sp as u32),
        }
    }

    pub fn cover(&self) -> Option<Vec<u8>> {
        self.epub
            .cover
            .as_deref()
            .and_then(|path| self.epub.read_image(path))
    }

    pub fn image(&self, path: String) -> Option<Vec<u8>> {
        if path.starts_with(hanstat_reading_core::tree::INLINE_SVG) {
            let cache = self.cache.lock().ok()?;
            for entry in cache.entries.iter().rev() {
                if let Some(svg) = entry.tree.inline_svgs.get(&path) {
                    return self.epub.inline_svg_image(&path, svg, 1280);
                }
            }
            return None;
        }
        self.epub.read_image(&path)
    }

    pub fn font(&self, path: String) -> Option<Vec<u8>> {
        self.epub.read_font(&path)
    }

    /// Extract plain-text footnote content for a target `(spine, fragment)` — works for
    /// both linear chapters and `linear="no"` footnote/endnote documents.
    pub fn footnote_text(&self, spine: u32, fragment: String) -> Option<NoteText> {
        let path = self.epub.document_path(spine as usize)?;
        let original = self.epub.extract_footnote_text(path, &fragment)?;
        Some(NoteText {
            shown: self
                .in_shown_script(&original)
                .unwrap_or_else(|| original.clone()),
            original,
        })
    }

    pub fn fragment_offset(
        &self,
        spine: u32,
        fragment: String,
    ) -> Result<Option<u32>, ReaderError> {
        self.with_chapter(spine, |_, chapter| {
            chapter
                .tree
                .source_anchors
                .get(&fragment)
                .and_then(|&offset| chapter.offsets.to_utf16(offset))
        })
    }

    pub fn source_excerpt(&self, position: SourcePosition) -> Result<Option<String>, ReaderError> {
        self.with_chapter(position.spine, |_, chapter| {
            chapter.tree.source_excerpt(position.source)
        })
    }

    /// `position` as another device gave it with the text around it, in this
    /// version of the text (`Chapter::relocate`).
    pub fn relocate(
        &self,
        position: SourcePosition,
        excerpt: String,
    ) -> Result<Option<SourcePosition>, ReaderError> {
        let spine = position.spine;
        self.with_chapter(spine, |_, chapter| {
            let source = chapter.tree.relocate(position.source, &excerpt)?;
            Some(SourcePosition { spine, source })
        })
    }

    pub(crate) fn chapter_plain_text(&self, spine: u32) -> Result<String, ReaderError> {
        self.with_chapter(spine, |_, chapter| chapter.tree.chars.iter().collect())
    }

    pub fn chapter(&self, spine: u32) -> Result<ChapterSource, ReaderError> {
        let all_paths = self.epub.all_document_paths();
        self.with_chapter(spine, |path, chapter| {
            let mut annotations = hanstat_reading_core::chapter::ChapterDetails::build(
                &chapter.tree,
                &chapter.offsets,
                &all_paths,
            );
            let picture = |i: hanstat_reading_core::chapter::ReaderImage| {
                let own = match chapter.tree.inline_svgs.get(&i.path) {
                    Some(svg) => hanstat_reading_core::epub::svg_size(svg),
                    None => self.epub.image_size(&i.path),
                };
                let in_line = own.and_then(|own| i.line_size(own)).unwrap_or_default();
                ReaderImage {
                    natural_width: own.map_or(0.0, |s| s.0),
                    line_width: in_line.0,
                    line_height: in_line.1,
                    ..i.into()
                }
            };
            // Readings and images in the cells of tables, at their place in the chapter.
            let mut images: Vec<ReaderImage> = std::mem::take(&mut annotations.images)
                .into_iter()
                .map(picture)
                .collect();
            let cells = annotations
                .tables
                .iter_mut()
                .flat_map(|t| &mut t.rows)
                .flat_map(|r| &mut r.cells);
            for (number, cell) in (0u32..).zip(cells) {
                let at = cell.utf16_start;
                annotations.ruby.extend(cell.ruby.drain(..).map(|mut r| {
                    r.start += at;
                    r.end += at;
                    r
                }));
                images.extend(cell.images.drain(..).map(|i| {
                    let mut image = picture(i);
                    image.offset += at;
                    image.cell = Some(number);
                    image
                }));
            }
            annotations.ruby.sort_by_key(|r| r.start);
            images.sort_by_key(|i| i.offset);
            let mut text: String = chapter.tree.chars.iter().collect();
            let original = self
                .shown_text(spine, chapter.tree.chars.len())
                .map(|shown| std::mem::replace(&mut text, shown));
            let text_utf16_len = text.encode_utf16().count() as u32;
            let spoiler_ranges = chapter
                .tree
                .spoiler_ranges
                .iter()
                .filter_map(|r| {
                    let start = chapter.offsets.to_utf16(r.start)?;
                    let end = chapter
                        .offsets
                        .to_utf16(r.end)
                        .unwrap_or(text_utf16_len)
                        .min(text_utf16_len);
                    (end > start).then_some(SpoilerRange { start, end })
                })
                .collect();
            ChapterSource {
                path: path.to_owned(),
                text,
                ruby: annotations.ruby.into_iter().map(Into::into).collect(),
                images,
                rules: annotations.rules.into_iter().map(Into::into).collect(),
                tables: annotations.tables.into_iter().map(Into::into).collect(),
                paragraphs: annotations.paragraphs.into_iter().map(Into::into).collect(),
                spoiler_ranges,
                links: annotations.links.into_iter().map(Into::into).collect(),
                original,
            }
        })
    }

    pub fn source_position(
        &self,
        spine: u32,
        utf16: u32,
    ) -> Result<Option<SourcePosition>, ReaderError> {
        self.with_chapter(spine, |_, chapter| {
            chapter
                .offsets
                .to_source(utf16)
                .map(|source| SourcePosition { spine, source })
        })
    }

    pub fn utf16_offset(&self, position: SourcePosition) -> Result<Option<u32>, ReaderError> {
        let position = BookPosition {
            spine: position.spine,
            source: position.source,
        };
        self.with_chapter(position.spine, |_, chapter| {
            chapter.offsets.to_utf16(position.source)
        })
    }

    pub fn find(&self, query: String, max_results: u32) -> Vec<ReaderMatch> {
        let raw_query = query;
        let query = search::norm_query(&raw_query);
        // Honor caller's requested limit without the legacy 1000-hit ceiling (0 = uncapped).
        let limit = if max_results == 0 {
            usize::MAX
        } else {
            max_results as usize
        };
        let mut results = Vec::new();
        if query.is_empty() || limit == 0 {
            return results;
        }
        let ja_analyzer = if self.epub.lang.is_ja() {
            japanese::analyzer()
        } else {
            None
        };
        let ja_keys = ja_analyzer
            .as_ref()
            .map(|an| hanstat_analysis::japanese::query_lemma_keys(an, &raw_query))
            .unwrap_or_default();
        // Search has its own style cache so it does not hold the visible chapter lock.
        let mut sheets = SheetCache::default();
        for (spine, path) in self.epub.spine.iter().enumerate() {
            let chapter = tree::build(&self.epub, path, &mut sheets);
            let remaining = limit - results.len();
            let mut hits = search::find(&chapter.chars, &query, remaining);
            if let Some(an) = &ja_analyzer
                && !ja_keys.is_empty()
            {
                let mut para_start = 0usize;
                let mut lemma_hits = Vec::new();
                while para_start < chapter.chars.len() {
                    let mut para_end = para_start;
                    while para_end < chapter.chars.len() && chapter.chars[para_end] != '\0' {
                        para_end += 1;
                    }
                    if para_end > para_start {
                        let para: String = chapter.chars[para_start..para_end].iter().collect();
                        if let Ok(tokens) = an.tokens(&para) {
                            let byte_ranges =
                                hanstat_analysis::japanese::find_lemma_ranges_in_tokens(
                                    &tokens, &ja_keys,
                                );
                            if !byte_ranges.is_empty() {
                                let char_bytes: Vec<usize> = para
                                    .char_indices()
                                    .map(|(b, _)| b)
                                    .chain(std::iter::once(para.len()))
                                    .collect();
                                for br in byte_ranges {
                                    if let (Ok(rs), Ok(re)) = (
                                        char_bytes.binary_search(&br.start),
                                        char_bytes.binary_search(&br.end),
                                    ) && rs < re
                                    {
                                        lemma_hits.push(
                                            (para_start + rs) as u32..(para_start + re) as u32,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    para_start = para_end + 1;
                }
                if !lemma_hits.is_empty() {
                    hits.extend(lemma_hits);
                    hits = search::merge_ranges(hits);
                    hits.truncate(remaining);
                }
            } else if self.epub.lang.is_latin() {
                let mut para_start = 0usize;
                let mut lemma_hits = Vec::new();
                while para_start < chapter.chars.len() {
                    let mut para_end = para_start;
                    while para_end < chapter.chars.len() && chapter.chars[para_end] != '\0' {
                        para_end += 1;
                    }
                    if para_end > para_start {
                        let para: String = chapter.chars[para_start..para_end].iter().collect();
                        let byte_ranges =
                            search::find_european_lemma_ranges(self.epub.lang, &para, &raw_query);
                        if !byte_ranges.is_empty() {
                            let char_bytes: Vec<usize> = para
                                .char_indices()
                                .map(|(b, _)| b)
                                .chain(std::iter::once(para.len()))
                                .collect();
                            for br in byte_ranges {
                                if let (Ok(rs), Ok(re)) = (
                                    char_bytes.binary_search(&br.start),
                                    char_bytes.binary_search(&br.end),
                                ) && rs < re
                                {
                                    lemma_hits
                                        .push((para_start + rs) as u32..(para_start + re) as u32);
                                }
                            }
                        }
                    }
                    para_start = para_end + 1;
                }
                if !lemma_hits.is_empty() {
                    hits.extend(lemma_hits);
                    hits = search::merge_ranges(hits);
                    hits.truncate(remaining);
                }
            }
            if hits.is_empty() {
                continue;
            }
            let offsets = ChapterOffsets::new(&chapter.chars);
            let shown: Option<Vec<char>> = self
                .shown_text(spine as u32, chapter.chars.len())
                .map(|s| s.chars().collect());
            let shown_chars = shown.as_deref().unwrap_or(&chapter.chars);
            results.extend(hits.into_iter().filter_map(|range| {
                let snip = search::build_snippet(
                    shown_chars,
                    range.start as usize..range.end as usize,
                    18,
                    36,
                );
                Some(ReaderMatch {
                    spine: spine as u32,
                    start: range.start,
                    end: range.end,
                    utf16_start: offsets.to_utf16(range.start)?,
                    utf16_end: offsets.to_utf16(range.end)?,
                    excerpt: snip.text,
                    excerpt_match_start: snip.match_utf16.start,
                    excerpt_match_end: snip.match_utf16.end,
                })
            }));
            if results.len() == limit {
                break;
            }
        }
        results
    }

    /// Counted reading units (Han characters, Hangul syllables, kana+kanji, or Latin words,
    /// excluding uncounted author notes) per spine chapter.
    pub fn chapter_char_counts(&self) -> Vec<u32> {
        let mut sheets = SheetCache::default();
        self.epub
            .spine
            .iter()
            .map(|path| tree::build(&self.epub, path, &mut sheets).unit_count())
            .collect()
    }
}

impl ReaderBook {
    pub(crate) fn extract_all_chapters_for_analysis(&self) -> Vec<(u32, String, String)> {
        let mut titles: Vec<Option<String>> = vec![None; self.epub.spine.len()];
        for entry in &self.epub.toc {
            if let Some(slot) = titles.get_mut(entry.spine)
                && slot.is_none()
                && !entry.label.trim().is_empty()
            {
                *slot = Some(entry.label.trim().to_owned());
            }
        }
        let mut sheets = SheetCache::default();
        self.epub
            .spine
            .iter()
            .enumerate()
            .map(|(idx, path)| {
                let chapter = tree::build(&self.epub, path, &mut sheets);
                let text: String = chapter
                    .chars
                    .iter()
                    .copied()
                    .filter(|&c| c != '\0')
                    .collect();
                let title = titles[idx]
                    .clone()
                    .unwrap_or_else(|| format!("Chapter {}", idx + 1));
                (idx as u32, title, text)
            })
            .collect()
    }

    pub(crate) fn epub_ref(&self) -> &Epub {
        &self.epub
    }

    pub(crate) fn with_chapter<T>(
        &self,
        spine: u32,
        run: impl FnOnce(&str, &CachedChapter) -> T,
    ) -> Result<T, ReaderError> {
        let path = self
            .epub
            .spine
            .get(spine as usize)
            .ok_or(ReaderError::MissingChapter { spine })?;
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| ReaderError::ChapterUnavailable)?;
        if let Some(pos) = cache.entries.iter().position(|c| c.spine == spine) {
            let last = cache.entries.len() - 1;
            if pos != last {
                let hit = cache.entries.remove(pos);
                cache.entries.push(hit);
            }
            return Ok(run(path, cache.entries.last().unwrap()));
        }
        let tree = tree::build(&self.epub, path, &mut cache.sheets);
        let offsets = ChapterOffsets::new(&tree.chars);
        if cache.entries.len() >= CHAPTER_CACHE_CAP {
            cache.entries.remove(0);
        }
        cache.entries.push(CachedChapter {
            spine,
            tree,
            offsets,
        });
        Ok(run(path, cache.entries.last().unwrap()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn write_stored_zip(path: &std::path::Path, entries: &[(&str, &[u8])]) {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for &(name, data) in entries {
            let offset = out.len() as u32;
            let crc = crc32(data);
            let len = data.len() as u32;
            let name_bytes = name.as_bytes();
            let name_len = name_bytes.len() as u16;
            out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(data);

            central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&len.to_le_bytes());
            central.extend_from_slice(&len.to_le_bytes());
            central.extend_from_slice(&name_len.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }
        let central_offset = out.len() as u32;
        let central_len = central.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&central_len.to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn mixed_content_chapter_preserves_images_rules_and_paragraph_styles() {
        let path = std::env::temp_dir().join(format!(
            "yedu-mixed-{}-{}.epub",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        write_stored_zip(
            &path,
            &[
                (
                    "META-INF/container.xml",
                    br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
                ),
                (
                    "package.opf",
                    r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>图文混合</dc:title><dc:language>zh-Hans</dc:language></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="img1" href="fig1.png" media-type="image/png"/><item id="img2" href="fig2.png" media-type="image/png"/></manifest><spine><itemref idref="c1"/></spine></package>"#.as_bytes(),
                ),
                (
                    "ch1.xhtml",
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h2>第一章 渡口</h2><p>正文𠀀<ruby>雾<rt>wù</rt></ruby>起。</p><div><img src=\"fig1.png\" style=\"display:block\"/></div><hr/><blockquote style=\"margin-left:2em\"><p>引文一句。</p></blockquote><p style=\"text-align:center;text-indent:0\">尾声</p><div><img src=\"fig2.png\" style=\"display:block\"/></div></body></html>".as_bytes(),
                ),
                ("fig1.png", b"PNG"),
                ("fig2.png", b"PNG"),
            ],
        );

        let book = ReaderBook::open(
            path.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        let ch = book.chapter(0).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(ch.images.len(), 2);
        assert_eq!(ch.images[0].path, "fig1.png");
        assert_eq!(ch.images[1].path, "fig2.png");
        assert_eq!(ch.rules.len(), 1);

        let quote_start = ch.text.find("引文一句").unwrap();
        let quote_utf16 = ch.text[..quote_start].encode_utf16().count() as u32;
        assert_eq!(ch.images[0].offset, quote_utf16);
        assert_eq!(ch.rules[0].offset, quote_utf16);
        assert!(ch.images[1].offset >= ch.text.encode_utf16().count() as u32 - 1);

        // Paragraph styles match heading, body, quote, and centered tail.
        assert!(ch.paragraphs.len() >= 4);
        assert!(ch.paragraphs[0].heading);
        assert!(!ch.paragraphs[0].indent);
        assert!(!ch.paragraphs[1].heading);
        assert!(ch.paragraphs[1].indent);
        assert!(ch.paragraphs[2].quote);
        assert!(!ch.paragraphs[2].indent);
        assert_eq!(ch.paragraphs[3].align, TextAlign::Center);
        assert!(!ch.paragraphs[3].indent);

        // Ruby and source offsets remain exact across supplementary CJK character 𠀀.
        let ruby = ch.ruby.first().unwrap();
        let utf16: Vec<u16> = ch.text.encode_utf16().collect();
        let base = String::from_utf16(&utf16[ruby.start as usize..ruby.end as usize]).unwrap();
        assert_eq!(base, "雾");
        assert_eq!(ruby.reading, "wù");
        let pos = book.source_position(0, quote_utf16).unwrap().unwrap();
        assert_eq!(book.utf16_offset(pos).unwrap(), Some(quote_utf16));
    }

    /// The book's CSS reaches the Android renderer: sizes, weight, opacity,
    /// letter spacing, margins (collapsed, reader spacing for text
    /// paragraphs), side insets, inline runs and rule geometry.
    #[test]
    fn chapter_carries_the_books_css() {
        let path = std::env::temp_dir().join(format!(
            "yedu-css-{}-{}.epub",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let css = "p { margin: 0; text-indent: 2em; }
            header { margin: 2.6em 0 2.4em; text-align: center; }
            p.label { margin: 0 0 0.9em; font-size: 0.8em; letter-spacing: 0.4em; opacity: 0.55; text-indent: 0; }
            h2 { margin: 0 1em; font-size: 1.4em; font-weight: bold; line-height: 1.45; }
            hr.rule { width: 2.4em; margin: 1.5em auto 0; border: 0; border-top: 1px solid currentColor; opacity: 0.3; height: 0; }
            section.title { margin-top: 28%; }
            span.by { font-size: 0.85em; opacity: 0.6; }";
        let html = "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><link rel=\"stylesheet\" href=\"s.css\"/></head><body><section class=\"title\"><p>酱子贝<span class=\"by\">　著</span></p></section><header><p class=\"label\">第一章</p><h2>标题</h2><hr class=\"rule\"/></header><p>正文一。</p><p>　　</p><p>正文二。</p></body></html>";
        write_stored_zip(
            &path,
            &[
                (
                    "META-INF/container.xml",
                    br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
                ),
                (
                    "package.opf",
                    r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>样式</dc:title><dc:language>zh-Hans</dc:language></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="s" href="s.css" media-type="text/css"/></manifest><spine><itemref idref="c1"/></spine></package>"#.as_bytes(),
                ),
                ("ch1.xhtml", html.as_bytes()),
                ("s.css", css.as_bytes()),
            ],
        );
        let book = ReaderBook::open(
            path.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        let ch = book.chapter(0).unwrap();
        let _ = std::fs::remove_file(&path);
        let at = |needle: &str| {
            let i = ch.text.find(needle).unwrap();
            ch.text[..i].encode_utf16().count() as u32
        };
        let para = |needle: &str| {
            let start = at(needle);
            ch.paragraphs.iter().find(|p| p.start == start).unwrap()
        };
        let close = |a: f32, b: f32| (a - b).abs() < 0.01;

        // Title page: 28% before, the author's 著 in a smaller, fainter run.
        let author = para("酱子贝");
        assert!(
            close(author.space_before_pct, 0.28),
            "{}",
            author.space_before_pct
        );
        assert_eq!(author.runs.len(), 1);
        let by = &author.runs[0];
        assert_eq!((by.start, by.end), (at("　著"), at("　著") + 2));
        assert!(close(by.look.scale, 0.85) && close(by.look.opacity, 0.6));
        assert!(author.look.same(&TextLook::default()));

        // The label: header's 2.6em before; its own margin gives way to the
        // reader's spacing; small, spaced, faint.
        let label = para("第一章");
        assert!(close(label.space_before, 2.6), "{}", label.space_before);
        assert!(label.reader_gap);
        assert!(close(label.look.scale, 0.8));
        assert!(close(label.look.letter_spacing, 0.4));
        assert!(close(label.look.opacity, 0.55));
        assert_eq!(label.align, TextAlign::Center);

        // The title: a heading keeps its margins (none here), bold, 1.4×,
        // its own line height, 1em in from each side.
        let title = para("标题");
        assert!(!title.reader_gap && title.heading);
        assert!(title.look.bold && close(title.look.scale, 1.4));
        assert!(close(title.line_height, 1.45));
        assert!(close(title.inset_start, 1.4) && close(title.inset_end, 1.4));

        // The rule: 2.4em wide, a 1px line at 30%, 1.5em below the title.
        assert_eq!(ch.rules.len(), 1);
        let rule = &ch.rules[0];
        assert!(close(rule.width, 2.4) && close(rule.opacity, 0.3));
        assert!(rule.thickness > 0.0 && rule.thickness < 0.2);
        assert!(close(rule.space_before, 1.5), "{}", rule.space_before);

        // Body text after the header: its 2.4em bottom margin; the next
        // paragraph has none of its own (the reader's spacing).
        let first = para("正文一");
        assert!(close(first.space_before, 2.4), "{}", first.space_before);
        assert!(first.reader_gap && first.indent);
        assert!(close(para("正文二").space_before, 0.0));
        // A blank line between them is a text paragraph too: the reader folds it.
        assert!(para("　　").reader_gap);
    }

    /// Boxes in real books: `YEDU_BOX_BOOKS` is a folder of EPUBs. Prints the
    /// boxed paragraphs of the books that have any in their first chapters.
    #[test]
    #[ignore = "needs real books"]
    fn boxed_paragraphs_in_real_books() {
        let mut dirs = vec![std::path::PathBuf::from(
            std::env::var("YEDU_BOX_BOOKS").unwrap(),
        )];
        let mut files = Vec::new();
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "epub") {
                    files.push(p);
                }
            }
        }
        let (total, start) = (files.len(), std::time::Instant::now());
        println!("{total} books, 12 chapters each");
        let (mut books, mut paragraphs) = (0, 0);
        for (i, f) in files.iter().enumerate() {
            let path = f.to_string_lossy().into_owned();
            let Ok(book) = ReaderBook::open(path, TextEncoding::Auto, TextLanguage::Auto) else {
                continue;
            };
            let (mut all, mut boxed) = (0, 0);
            for c in 0..12 {
                let Ok(ch) = book.chapter(c) else { continue };
                all += ch.paragraphs.len();
                boxed += ch
                    .paragraphs
                    .iter()
                    .filter(|p| p.background.is_some() || p.border_top > 0.0)
                    .count();
            }
            paragraphs += all;
            if boxed > 0 {
                books += 1;
                let name = f.file_stem().unwrap().to_string_lossy();
                println!("{i}/{total} {:.0?} {boxed}/{all} {name}", start.elapsed());
            }
        }
        println!(
            "{books} of {total} books have boxes, {paragraphs} paragraphs read, {:.0?}",
            start.elapsed()
        );
    }

    #[test]
    fn chapter_carries_extended_css_and_internal_links() {
        let path = std::env::temp_dir().join(format!(
            "yedu-ext-css-{}-{}.epub",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let css = "div.box { background: #f0f4f8; border: 2px solid #268bd2; border-radius: 6px; padding: 0.5em; }
            p.kai { font-family: KaiTi, serif; }
            span.red { color: #cc2222; text-decoration: underline line-through; }
            span.emph { text-emphasis: filled dot #aa3300; }
            span.tcy { text-combine-upright: all; }
            p.after { page-break-after: always; }
            img.half { width: 50%; max-width: 80%; }";
        let ch1 = "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><link rel=\"stylesheet\" href=\"s.css\"/></head><body><div class=\"box\"><p>框中正文</p></div><p class=\"kai\">楷体<span class=\"red\">重点</span><span class=\"emph\">着重</span><sup>1</sup><span class=\"tcy\">23</span><a href=\"ch2.xhtml#fn1\">注释</a></p><ul><li>条目一</li><li>条目二</li></ul><p class=\"after\">分页前</p><p>分页后</p><div><img class=\"half\" src=\"fig.png\" style=\"display:block\"/></div></body></html>";
        let ch2 = "<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p id=\"fn1\">这里是脚注正文。</p></body></html>";
        write_stored_zip(
            &path,
            &[
                (
                    "META-INF/container.xml",
                    br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
                ),
                (
                    "package.opf",
                    r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>扩展样式</dc:title><dc:language>zh-Hans</dc:language></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="ch2.xhtml" media-type="application/xhtml+xml"/><item id="s" href="s.css" media-type="text/css"/><item id="fig" href="fig.png" media-type="image/png"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#.as_bytes(),
                ),
                ("ch1.xhtml", ch1.as_bytes()),
                ("ch2.xhtml", ch2.as_bytes()),
                ("s.css", css.as_bytes()),
                ("fig.png", b"PNG"),
            ],
        );
        let book = ReaderBook::open(
            path.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        let ch = book.chapter(0).unwrap();
        let _ = std::fs::remove_file(&path);
        let at = |needle: &str| {
            let i = ch.text.find(needle).unwrap();
            ch.text[..i].encode_utf16().count() as u32
        };
        let para = |needle: &str| {
            let start = at(needle);
            ch.paragraphs.iter().find(|p| p.start == start).unwrap()
        };

        let boxed = para("框中正文");
        assert_eq!(boxed.background, Some(0xFFF0_F4F8));
        assert_eq!(boxed.border_color, Some(0xFF26_8BD2));
        assert!(boxed.border_top > 0.0 && boxed.border_left > 0.0 && boxed.border_radius > 0.0);

        let kai = para("楷体");
        assert_eq!(kai.look.family, 3);
        let red_run = kai.runs.iter().find(|r| r.start == at("重点")).unwrap();
        assert_eq!(red_run.look.color, Some(0xFFCC_2222));
        assert!(red_run.look.underline && red_run.look.strike);

        let emph_run = kai.runs.iter().find(|r| r.start == at("着重")).unwrap();
        assert!(!emph_run.look.emphasis.is_empty());
        assert_eq!(emph_run.look.emphasis_color, Some(0xFFAA_3300));

        let sup_run = kai.runs.iter().find(|r| r.start == at("1")).unwrap();
        assert_eq!(sup_run.look.valign, 1);

        let tcy_run = kai.runs.iter().find(|r| r.start == at("23")).unwrap();
        assert!(tcy_run.look.combine);

        assert_eq!(ch.links.len(), 1);
        assert_eq!(ch.links[0].spine, 1);
        assert_eq!(ch.links[0].fragment.as_deref(), Some("fn1"));
        assert_eq!(
            (ch.links[0].start, ch.links[0].end),
            (at("注释"), at("注释") + 2)
        );

        let li = para("• 条目一");
        assert!(li.list_item && !li.indent);

        let after = para("分页后");
        assert!(after.break_before);

        assert_eq!(ch.images.len(), 1);
        assert!((ch.images[0].width_pct - 0.5).abs() < 0.01);
        assert!((ch.images[0].max_width_pct - 0.8).abs() < 0.01);
    }

    #[test]
    fn lookup_variants_folds_traditional_and_simplified() {
        assert_eq!(
            lookup_variants("我們說話".into()),
            vec!["我們說話".to_string(), "我们说话".to_string()]
        );
        assert_eq!(
            lookup_variants("以后头发".into()),
            vec!["以后头发".to_string(), "以後頭髮".to_string()]
        );
        assert_eq!(
            lookup_variants("겨울 바다".into()),
            vec!["겨울 바다".to_string()]
        );
        assert!(lookup_variants("   ".into()).is_empty());
    }

    #[test]
    fn dictionary_engine_imports_and_looks_up_multiple_dictionaries() {
        let root =
            std::env::temp_dir().join(format!("hanstat_android_dict_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_a = root.join("a.zip");
        let zip_b = root.join("b.zip");
        write_stored_zip(
            &zip_a,
            &[
                (
                    "index.json",
                    br#"{"title":"Dict A","format":3,"revision":"2026.12","sourceLanguage":"zh"}"#,
                ),
                (
                    "term_bank_1.json",
                    r#"[["渡口","dùkǒu","n","",10,["ferry crossing","river pier"],1,""],["薄霧","bówù","n","",5,[{"type":"structured-content","content":{"tag":"ul","content":[{"tag":"li","content":"thin mist"},{"tag":"li","content":"light fog"}]}}],2,""]]"#.as_bytes(),
                ),
                (
                    "term_meta_bank_1.json",
                    r##"[["渡口","freq",{"value":1842,"displayValue":"#1842"}]]"##.as_bytes(),
                ),
            ],
        );
        write_stored_zip(
            &zip_b,
            &[
                (
                    "index.json",
                    br#"{"title":"Dict B","format":3,"revision":"2026.12","sourceLanguage":"zh"}"#,
                ),
                (
                    "term_bank_1.json",
                    r#"[["渡口","dùkǒu","n","",20,["river crossing"],1,""]]"#.as_bytes(),
                ),
            ],
        );

        let engine =
            DictionaryEngine::open(root.join("store").to_string_lossy().into_owned()).unwrap();
        let a = engine
            .import_zip(zip_a.to_string_lossy().into_owned())
            .unwrap();
        let b = engine
            .import_zip(zip_b.to_string_lossy().into_owned())
            .unwrap();
        assert_eq!(a.term_count, 2);
        assert_eq!(a.freq_count, 1);
        assert_eq!(b.term_count, 1);

        // Longest-prefix + frequency badge + priority order.
        let hits = engine.lookup("渡口就只剩下".into());
        assert_eq!(hits[0].term, "渡口");
        assert_eq!(hits[0].freqs[0].display, "#1842");
        assert_eq!(hits[0].senses.len(), 2);
        assert_eq!(hits[0].senses[0].dictionary_title, "Dict A");
        assert_eq!(hits[0].senses[1].dictionary_title, "Dict B");

        // OpenCC S->T folding + structured-content flattening.
        let mist = engine.lookup("薄雾起时".into());
        assert_eq!(mist[0].term, "薄霧");
        assert_eq!(mist[0].senses[0].glosses, vec!["thin mist", "light fog"]);

        // Reorder and disable.
        engine.move_dictionary(b.id.clone(), -1).unwrap();
        let reordered = engine.lookup("渡口".into());
        assert_eq!(reordered[0].senses[0].dictionary_title, "Dict B");

        engine.set_enabled(a.id.clone(), false).unwrap();
        assert!(engine.lookup("薄雾".into()).is_empty());
        engine.set_enabled(a.id.clone(), true).unwrap();
        assert_eq!(engine.lookup("薄雾".into())[0].term, "薄霧");

        // Remove.
        engine.remove(b.id).unwrap();
        assert_eq!(engine.list().len(), 1);
        drop(engine);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn latin_txt_chapter_word_counts_and_single_newline_paragraphs() {
        let root = std::env::temp_dir().join(format!(
            "hanstat_latin_txt_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("stories.txt");
        let text = "\
Chapter 1 - Enchanté !

Eddy is at the grocery store. A woman smiles at him.
Eddy
Bonjour! Je m'appelle Eddy.
Marie
Je m'appelle Marie.

Chapter 30 -
";
        std::fs::write(&path, text).unwrap();

        let book = ReaderBook::open(
            path.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::French,
        )
        .unwrap();
        let counts = book.chapter_char_counts();
        // Chapter 1: Chapter(1) Enchanté(2) + 11 + Eddy(14) + Bonjour(15) Je(16) m'appelle(17) Eddy(18)
        // + Marie(19) + Je(20) m'appelle(21) Marie(22) = 22 words.
        // Chapter 30 -: Chapter(1) = 1 word (not 7 letters).
        assert_eq!(counts, vec![22, 1]);

        let ch0 = book.chapter(0).unwrap();
        let paras: Vec<&str> = ch0.text.trim_end_matches('\0').split('\0').collect();
        assert_eq!(
            paras,
            vec![
                "Chapter 1 - Enchanté !",
                "Eddy is at the grocery store. A woman smiles at him.",
                "Eddy",
                "Bonjour! Je m'appelle Eddy.",
                "Marie",
                "Je m'appelle Marie.",
            ]
        );

        drop(book);
        let _ = std::fs::remove_dir_all(&root);
    }
}
