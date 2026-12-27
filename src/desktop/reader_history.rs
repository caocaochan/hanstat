//! Capture only the text covered by a committed reader action. Navigation,
//! page measurement and restoration never call the page visitor.
use crate::app::ReaderLayoutMode;
use crate::reader_state::{PageItem, PageSlice, ReaderSessionTimer, history_span};
use crate::store::{ChapterBlock, ChapterView};
use crate::vn::{VnSlide, VnSlideKind};
use hanstat_reading_core::lang::Lang;

pub struct Capture<'a> {
    pub timer: &'a ReaderSessionTimer,
    pub foreground: bool,
    pub peek: bool,
    pub book: &'a str,
    pub lang: Lang,
    pub index: usize,
}

impl Capture<'_> {
    fn active(&self) -> bool {
        self.foreground && !self.peek && !self.timer.paused && !self.timer.idle_paused
    }

    pub fn completed(&self, para: usize, offset: usize, text: &str, seconds: f64) {
        if self.active() && seconds > 0.0 {
            let sid = self.timer.active_session_id();
            history_span(
                self.book,
                self.lang,
                &sid,
                self.index,
                para,
                offset,
                text,
                seconds,
            );
        }
    }

    pub fn forward(&self, source: Pages<'_>, range: std::ops::Range<usize>) {
        if !self.active()
            || !hanstat::progress_history::DETAIL.load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let sid = self.timer.active_session_id();
        let span = |para, start, text: &str| {
            history_span(
                self.book,
                self.lang,
                &sid,
                self.index,
                para,
                start,
                text,
                0.,
            )
        };
        for page in range {
            if source.layout != ReaderLayoutMode::ContinuousScroll
                && self.timer.counted_pages.contains(&(self.index, page))
            {
                continue;
            }
            match source.layout {
                ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                    if let Some(slice) = source.pages.get(page) {
                        for item in &slice.items {
                            if let PageItem::Paragraph {
                                text,
                                para_idx,
                                byte_offset,
                                uncounted: false,
                                ..
                            } = item
                            {
                                span(*para_idx, *byte_offset, text);
                            }
                        }
                    }
                }
                ReaderLayoutMode::VisualNovel => {
                    if let Some(slide) = source.slides.get(page)
                        && let VnSlideKind::Text {
                            text, fragments, ..
                        } = &slide.kind
                    {
                        for f in fragments {
                            if let Some(part) = text.get(f.display.clone()) {
                                span(f.para, f.source_start, part);
                            }
                        }
                    }
                }
                ReaderLayoutMode::Vertical => {
                    for (i, range, pg) in source.vertical {
                        if *pg == page
                            && let Some(part) = source
                                .chapter
                                .paragraphs
                                .get(*i)
                                .and_then(|p| p.get(range.clone()))
                        {
                            span(*i, range.start, part);
                        }
                    }
                }
                ReaderLayoutMode::ContinuousScroll => {
                    self.scroll(source.chapter, source.chapter.blocks.len());
                    break;
                }
            }
        }
    }

    pub fn scroll(&self, chapter: &ChapterView, end: usize) {
        if !self.active()
            || !hanstat::progress_history::DETAIL.load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let start = self
            .timer
            .scroll_high_water
            .get(&self.index)
            .copied()
            .unwrap_or_default();
        for block in chapter.blocks.get(start..end).unwrap_or_default() {
            if let ChapterBlock::Paragraph {
                para_idx,
                uncounted: false,
                ..
            } = block
                && let Some(text) = chapter.paragraphs.get(*para_idx)
            {
                history_span(
                    self.book,
                    self.lang,
                    &self.timer.session_id,
                    self.index,
                    *para_idx,
                    0,
                    text,
                    0.,
                );
            }
        }
    }
}

pub struct Pages<'a> {
    pub layout: ReaderLayoutMode,
    pub chapter: &'a ChapterView,
    pub pages: &'a [PageSlice],
    pub slides: &'a [VnSlide],
    pub vertical: &'a [(usize, std::ops::Range<usize>, usize)],
}

impl ReaderSessionTimer {
    /// List item zero is the title. A programmatic jump establishes a floor,
    /// so the next scroll never counts the intervening paragraphs as reading.
    pub fn seek_scroll(&mut self, chapter: usize, block: usize) {
        let seen = self.scroll_high_water.entry(chapter).or_default();
        *seen = (*seen).max(block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat::progress_history as history;
    use hanstat_progress::history::Store;
    use serde_json::{Value, json};
    use std::time::Instant;

    #[test]
    fn progress_reader_capture() {
        let Some(dir) = std::env::var_os("HANSTAT_READER_FIXTURE") else {
            // The desktop writer owns global paths. Never redirect a parallel test's profile.
            let dir = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "reader_history::tests::progress_reader_capture",
                    "--nocapture",
                ])
                .env("HANSTAT_READER_FIXTURE", dir.path())
                .env("HANSTAT_DATA_DIR", dir.path())
                .env("HANSTAT_NO_SYNC", "1")
                .env("APPDATA", dir.path())
                .env("LOCALAPPDATA", dir.path())
                .status()
                .unwrap();
            assert!(status.success() && dir.path().join("passed").exists());
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        assert_eq!(dir, hanstat::models::app_dir());
        assert_eq!(dir.read_dir().unwrap().count(), 0);
        let fixture = dir.join("river.txt");
        std::fs::write(&fixture, "First light.\nA river flows.\nLast light.").unwrap();
        let chapter = ChapterView {
            paragraphs: std::fs::read_to_string(fixture)
                .unwrap()
                .lines()
                .map(str::to_string)
                .collect(),
            blocks: (0..3)
                .map(|para_idx| ChapterBlock::Paragraph {
                    para_idx,
                    uncounted: false,
                    spoiler: false,
                })
                .collect(),
            ..Default::default()
        };
        let mut timer = ReaderSessionTimer::new_at(Instant::now(), true);
        let pages =
            crate::reader_state::paginate_chapter(&chapter, Lang::En, 170., 40., 18., 1.5, None);
        assert!(pages.len() >= 2);
        let slides = crate::vn::build_vn_slides(&chapter, Lang::En, &Default::default());
        let vertical = [(1, 2..7, 0), (2, 0..4, 1)];
        let source = |layout| Pages {
            layout,
            chapter: &chapter,
            pages: &pages,
            slides: &slides,
            vertical: &vertical,
        };
        fn capture(timer: &ReaderSessionTimer, foreground: bool, peek: bool) -> Capture<'_> {
            Capture {
                timer,
                foreground,
                peek,
                book: "river",
                lang: Lang::En,
                index: 0,
            }
        }
        let rows = || {
            history::flush();
            assert_eq!(history::error(), None);
            let mut store = Store::open(&history::path()).unwrap();
            let out = store.apply(json!({"op":"inspect","lang":"en"})).unwrap();
            out["lines"]
                .as_str()
                .unwrap()
                .lines()
                .map(|s| serde_json::from_str::<Value>(s).unwrap())
                .filter(|v| v["kind"] == "span")
                .map(|v| v["extra"].clone())
                .collect::<Vec<_>>()
        };
        let status =
            || history::request(json!({"op":"status","lang":"en","postings":true})).unwrap();
        history::request(json!({"op":"settings","detail":true})).unwrap();
        use ReaderLayoutMode::*;
        for (foreground, peek, paused, idle) in [
            (false, false, false, false),
            (true, true, false, false),
            (true, false, true, false),
            (true, false, false, true),
        ] {
            timer.paused = paused;
            timer.idle_paused = idle;
            let c = capture(&timer, foreground, peek);
            c.forward(source(SinglePage), 0..1);
            c.completed(0, 0, "First light.", 1.);
        }
        timer.idle_paused = false;
        timer.seek_scroll(0, 1);
        capture(&timer, true, false).scroll(&chapter, 1);
        timer.seek_scroll(0, 2);
        timer.seek_scroll(0, 0);
        capture(&timer, true, false).scroll(&chapter, 2);
        assert!(rows().is_empty());
        capture(&timer, true, false).forward(source(SinglePage), 0..1);
        let first = rows().len();
        assert!(first > 0);
        timer.credit_page_once(0, 0, 2, false);
        capture(&timer, true, false).forward(source(TwoPageSpread), 0..2);
        let spread = rows().len();
        assert!(spread > first);
        timer.counted_pages.clear();
        capture(&timer, true, false).forward(source(Vertical), 0..1);
        let v = rows();
        assert_eq!(v.len(), spread + 1);
        assert_eq!(v[spread]["start"], 2);
        assert_eq!(v[spread]["end"], 7);
        capture(&timer, true, false).forward(source(VisualNovel), 0..1);
        let vn = rows().len();
        assert!(vn > v.len());
        capture(&timer, true, false).forward(source(ContinuousScroll), 0..1);
        let scroll = rows();
        assert_eq!(scroll.len(), vn + 1);
        assert_eq!(scroll[vn]["paragraph"], 2);
        let c = capture(&timer, true, false);
        c.completed(1, 0, "A river flows.", 0.);
        c.completed(1, 0, "A river flows.", 1.25);
        let spans = rows();
        assert_eq!(spans.len(), scroll.len() + 1);
        assert_eq!(spans.last().unwrap()["duration"], 1250);
        assert_eq!(status()["unlinked"], spans.len());
        assert_eq!(status()["postings"], 0);
        history::request(json!({"op":"native","book":"river","lang":"en","rows":[{"day":1,"ms":60000},{"day":1,"session":timer.session_id}]})).unwrap();
        assert_eq!(status()["ms"], 60000);
        assert_eq!(status()["unlinked"], 0);
        assert!(status()["postings"].as_u64().unwrap() > 0);
        history::request(json!({"op":"erase","session":timer.session_id})).unwrap();
        assert_eq!(status()["postings"], 0);
        assert_eq!(status()["ms"], 60000);
        std::fs::write(dir.join("passed"), []).unwrap();
    }
}
