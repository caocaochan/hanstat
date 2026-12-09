//! Reading stats in the reader: the tracker's hooks, the line in the bottom
//! margin and the Stats panel. The figures are kept in
//! [`crate::reading_stats`]; the tracker is `tracker.rs`.

use super::layout::ChapterLayout;
use super::theme::Theme;
use super::tracker::{Frame, Pause, Place, State};
use super::{Geometry, Reader, goal_sound, tts};
use crate::fmt_int;
use crate::icons::{self, GEAR};
use crate::reading_stats::{self as rs, BookStats, Day, Goal, Summary};
use eframe::egui::{self, FontId, Rect, RichText, pos2};
use std::sync::Arc;

/// What the line and the panel show, made again when the stats change.
#[derive(Default)]
pub(super) struct Cache {
    rev: u64,
    today: i32,
    pub(super) settings: rs::TrackerSettings,
    /// Every book's reading today, as saved (the running stretch not in it).
    today_day: Day,
    goal: Option<Goal>,
    book_speed: Option<f64>,
    speed: Option<f64>,
    /// For the panel, made while it is open.
    summary: Option<(u64, Summary, Option<BookStats>)>,
    /// The book's Chinese characters, once every chapter is built, and
    /// those before the open chapter.
    book_han: Option<u64>,
    before: Option<(usize, u64)>,
    /// `(spine, n)`: the chapter's Chinese characters through the end of
    /// the page(s) or slide shown where reading is.
    through: Option<(usize, u32)>,
    /// `(chapters_built, spine)` at the last `stats_place` scan of `self.chapters`.
    han_checked: Option<(usize, usize)>,
    saved_at: f64,
    unsaved: bool,
    last_state: Option<State>,
    confirm_discard: bool,
    goal_edit: Option<(u32, u64)>,
    /// In-progress settings edit while dragging a DragValue or debouncing text.
    settings_edit: Option<rs::TrackerSettings>,
    /// When `goal_sound_text` was last edited (for debouncing SQLite saves).
    text_edited_at: Option<f64>,
    /// Cached formatted status line under the pages.
    line_cache: Option<(LineKey, Arc<Line>)>,
    /// Whether today's goal was met at the last look, and for which day,
    /// goal and counting of listening: the glow starts only when the same
    /// one turns met.
    goal_seen: Option<(GoalKey, bool)>,
    /// When the goal-met glow started ([`rs::now`]).
    pub(super) glow_since: Option<f64>,
    /// The goal met, for the mascot to say.
    pub(super) cheer: Option<super::GoalCheer>,
    /// The goal-met sound being made, and the voices for it.
    pub(super) sound: goal_sound::State,
}

#[derive(PartialEq, Eq)]
struct LineKey {
    state: State,
    listening: bool,
    count_listening: bool,
    read_mins: u64,
    time_mins: u64,
    read_started: bool,
    time_started: bool,
    read_chars: u64,
    shown_chars: u64,
    speed_rounded: Option<u64>,
    idle_mins: u32,
    base: Option<(usize, u32, u32)>,
    right_speed: u64,
    right_source: u8,
    book_han: Option<u64>,
    before: Option<(usize, u64)>,
    through: Option<(usize, u32)>,
    goal: Option<(u32, u64, bool, u64, u64, bool, u32)>,
    bottom_bar: super::BottomBarSettings,
}

/// What a goal's "met" is about: the day, the goal, whether listening counts.
type GoalKey = (i32, Option<Goal>, bool);

/// How long the goal-met glow lasts, in seconds.
pub(super) const GLOW_SECS: f64 = 5.0;

/// The line under the pages.
pub(super) struct Line {
    pub(super) left: String,
    left_short: String,
    left_hover: String,
    /// Chapter and book (time left, characters, percentages): the texts to
    /// try, longest first, and the hover text.
    pub(super) right: Option<(Vec<String>, String)>,
    footer: [FooterGroup; 3],
    /// Today's goal: how far (0..=1) and the bar's hover text.
    goal: Option<(f32, String)>,
}

#[derive(Default)]
struct FooterGroup {
    exact: String,
    summary: String,
    details: String,
}

fn progress_group(
    label: &str,
    short_label: &str,
    counts: Option<(u64, u64)>,
    percent: Option<String>,
    seconds_left: Option<f64>,
) -> (Vec<String>, FooterGroup) {
    let mut full = Vec::new();
    let mut compact = Vec::new();
    let mut summary = Vec::new();
    if let Some((through, total)) = counts {
        let (through, total) = (fmt_int(through), fmt_int(total));
        full.push(format!("{through} / {total}"));
        compact.push(format!("{through}/{total}"));
    }
    if let Some(percent) = percent {
        full.push(percent.clone());
        compact.push(percent.clone());
        summary.push(percent);
    }
    if let Some(secs) = seconds_left {
        full.push(mins(secs));
        let time = duration(secs, true);
        compact.push(time.clone());
        summary.push(time);
    }
    if full.is_empty() {
        return (full, FooterGroup::default());
    }
    if summary.is_empty() {
        summary.clone_from(&compact);
    }
    let details = if seconds_left.is_some() {
        format!("{label} {} left", full.join(" · "))
    } else {
        format!("{label} {}", full.join(" · "))
    };
    let group = FooterGroup {
        exact: format!("{short_label} {}", compact.join(" · ")),
        summary: format!("{short_label} {}", summary.join(" · ")),
        details,
    };
    (full, group)
}

/// The goal bar's hover text: what it measures and where today stands.
/// `d` is today as the goal measures it; `listening`: listening counts.
fn goal_hover(g: &Goal, d: &Day, listening: bool) -> String {
    let mut need = Vec::new();
    if g.minutes > 0 {
        need.push(format!(
            "{} of {} min",
            (d.read_secs / 60.0).floor(),
            g.minutes
        ));
    }
    if g.chars > 0 {
        need.push(format!(
            "{} of {}",
            fmt_int(d.read_chars),
            crate::plural(g.chars, "character")
        ));
    }
    let mut s = format!(
        "Today's reading goal: {}{}.",
        need.join(", "),
        if g.met(d) { " — met" } else { "" }
    );
    if need.len() == 2 {
        s.push_str(" The bar follows whichever is further behind.");
    }
    s.push_str(if listening {
        " Reading and read aloud in every book count. Set the goal in Statistics."
    } else {
        " Reading in every book counts. Listening is excluded. Set the goal in Statistics."
    });
    s
}

/// The goal-met glow `t` seconds in: a rainbow round the edge of `rect`,
/// its hues turning, fading in, then out by [`GLOW_SECS`].
pub(super) fn paint_glow(painter: &egui::Painter, rect: Rect, t: f64) {
    let up = (t / 0.4).clamp(0.0, 1.0);
    let down = ((GLOW_SECS - t) / 1.5).clamp(0.0, 1.0);
    let a = up.min(down) as f32;
    let a = a * a * (3.0 - 2.0 * a);
    if a <= 0.0 {
        return;
    }
    let spin = (t * 0.3) as f32;
    let breathe = 1.0 + 0.12 * (t as f32 * std::f32::consts::TAU * 0.7).sin();
    // The glow, fading inward, then a bright rim.
    glow_band(painter, rect, 30.0 * breathe, 0.6 * a, 0.0, spin);
    glow_band(painter, rect, 4.0, 0.95 * a, 0.7 * a, spin);
}

/// A band `width` wide inside the edge of `rect`, its hue going once round
/// the edge (turned by `spin`), `outer`/`inner` its opacity at each side.
fn glow_band(painter: &egui::Painter, rect: Rect, width: f32, outer: f32, inner: f32, spin: f32) {
    use egui::ecolor::HsvaGamma;
    let width = width.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let o = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    let r = rect.shrink(width);
    let i = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    let perimeter = 2.0 * (rect.width() + rect.height());
    let colour = |h: f32, a: f32| -> egui::Color32 {
        HsvaGamma {
            h: (h + spin).rem_euclid(1.0),
            s: 0.85,
            v: 1.0,
            a,
        }
        .into()
    };
    let mut mesh = egui::Mesh::default();
    let mut along = 0.0;
    for side in 0..4 {
        let (o0, o1) = (o[side], o[(side + 1) % 4]);
        let (i0, i1) = (i[side], i[(side + 1) % 4]);
        let len = o0.distance(o1);
        let n = (len / 12.0).ceil().max(1.0) as usize;
        for k in 0..=n {
            let f = k as f32 / n as f32;
            let h = (along + len * f) / perimeter;
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(o0.lerp(o1, f), colour(h, outer));
            mesh.colored_vertex(i0.lerp(i1, f), colour(h, inner));
            if k > 0 {
                mesh.add_triangle(base - 2, base - 1, base);
                mesh.add_triangle(base - 1, base + 1, base);
            }
        }
        along += len;
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Where the speed for "time left" comes from: set by hand, or the best
/// measured one (plus a tag for cache keys).
fn speed_source(c: &Cache, cpm: f32, by_hand: bool) -> (f64, &'static str, u8) {
    if by_hand {
        (cpm.max(1.0) as f64, "set by hand in Settings", 0)
    } else if let Some(v) = c.book_speed {
        (v, "your speed in this book", 1)
    } else if let Some(v) = c.speed {
        (v, "your speed over the last 30 days", 2)
    } else {
        (
            cpm.max(1.0) as f64,
            "the reading speed in Settings, until yours is measured",
            3,
        )
    }
}

/// Gap between the line's left and right parts when nothing is between them.
const ENDS_GAP: f32 = 24.0;
const FOOTER_GAP: f32 = 12.0;
type FooterLabel = (usize, Arc<egui::Galley>);

fn compact_footer(
    painter: &egui::Painter,
    th: &Theme,
    font: &FontId,
    groups: &[FooterGroup; 3],
    width: f32,
) -> (Vec<FooterLabel>, Option<Arc<egui::Galley>>) {
    let measure = |text: fn(&FooterGroup) -> &str| {
        groups
            .iter()
            .map(text)
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .map(|(i, s)| {
                (
                    i,
                    painter.layout_no_wrap(s.to_owned(), font.clone(), th.muted),
                )
            })
            .collect::<Vec<_>>()
    };
    let width_of =
        |galleys: &[FooterLabel]| galleys.iter().map(|(_, gal)| gal.size().x).sum::<f32>();
    let exact = measure(|g| &g.exact);
    if width_of(&exact) + FOOTER_GAP * exact.len().saturating_sub(1) as f32 <= width {
        return (exact, None);
    }

    let more = painter.layout_no_wrap("Stats".to_owned(), font.clone(), th.accent);
    let mut summaries = measure(|g| &g.summary);
    while !summaries.is_empty()
        && width_of(&summaries) + FOOTER_GAP * summaries.len() as f32 + more.size().x > width
    {
        summaries.pop();
    }
    (summaries, (more.size().x <= width).then_some(more))
}

/// The line's session part at the left of `span` and its chapter/book part
/// at the right, each the longest text that fits, at height `y`. `clear`:
/// where the folio's room starts and ends, which neither crosses; with no
/// folio the session takes up to half and the rest is the right part's.
fn draw_ends(
    p: &egui::Painter,
    th: &Theme,
    font: &FontId,
    line: &Line,
    span: (f32, f32),
    y: f32,
    clear: Option<(f32, f32)>,
) -> Vec<(Rect, String, bool)> {
    let (x0, x1) = span;
    let mut out = Vec::new();
    let fit = |texts: &[&str], room: f32| -> Option<Arc<egui::Galley>> {
        texts
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| p.layout_no_wrap(s.to_string(), font.clone(), th.muted))
            .find(|gal| gal.size().x <= room)
    };
    let left_room = match clear {
        Some((l, _)) => l - x0,
        None if line.right.is_some() => (x1 - x0 - ENDS_GAP) / 2.0,
        None => x1 - x0,
    };
    let mut left_end = x0 - ENDS_GAP;
    if let Some(gal) = fit(&[&line.left, &line.left_short], left_room) {
        let pos = pos2(x0, y - gal.size().y / 2.0);
        let r = Rect::from_min_size(pos, gal.size());
        left_end = r.right();
        p.galley(pos, gal, th.muted);
        out.push((r, line.left_hover.clone(), true));
    }
    if let Some((texts, hover)) = &line.right {
        let room = match clear {
            Some((_, r)) => x1 - r,
            None => x1 - left_end - ENDS_GAP,
        };
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        if let Some(gal) = fit(&texts, room) {
            let pos = pos2(x1 - gal.size().x, y - gal.size().y / 2.0);
            let r = Rect::from_min_size(pos, gal.size());
            p.galley(pos, gal, th.muted);
            out.push((r, hover.clone(), false));
        }
    }
    out
}

/// "<1 min", "42 min", "1 h 05 min".
pub(crate) fn mins(secs: f64) -> String {
    duration(secs, false)
}

fn duration(secs: f64, compact: bool) -> String {
    let (space, unit) = if compact { ("", "m") } else { (" ", "min") };
    let m = (secs.max(0.0) / 60.0).floor() as u64;
    if secs < 1.0 {
        format!("0{space}{unit}")
    } else if m == 0 {
        format!("<1{space}{unit}")
    } else if m < 60 {
        format!("{m}{space}{unit}")
    } else if compact {
        format!("{}h{:02}m", m / 60, m % 60)
    } else {
        format!("{} h {:02} min", m / 60, m % 60)
    }
}

/// What a book's reading stats count, in words: Chinese characters, or
/// Hangul syllables in a Korean book.
struct Letters {
    /// "Chinese characters"
    long: &'static str,
    /// "Characters"
    title: &'static str,
    /// "character"
    one: &'static str,
    /// "chars", in "chars/min"
    short: &'static str,
}

impl Letters {
    fn of(korean: bool) -> Letters {
        if korean {
            Letters {
                long: "Hangul syllables",
                title: "Syllables",
                one: "syllable",
                short: "syllables",
            }
        } else {
            Letters {
                long: "Chinese characters",
                title: "Characters",
                one: "character",
                short: "chars",
            }
        }
    }
}

fn speed_text(chars: u64, secs: f64) -> Option<String> {
    (secs >= 60.0 && chars > 0).then(|| format!("{:.0}/min", chars as f64 / (secs / 60.0)))
}

impl Reader {
    /// Once a frame, with whether a menu or panel is over the page.
    pub(super) fn stats_frame(&mut self, ctx: &egui::Context, menus: bool) {
        let now = rs::now();
        let (input, focused) = ctx.input(|i| {
            (
                i.raw.events.iter().any(|e| {
                    !matches!(
                        e,
                        egui::Event::WindowFocused(_) | egui::Event::ModifiersChanged(_)
                    )
                }),
                i.focused && i.viewport().minimized != Some(true),
            )
        });
        let listening = matches!(
            self.tts.state(),
            tts::PlayState::Playing | tts::PlayState::Loading
        );
        let f = Frame {
            now,
            input,
            focused,
            menus,
            listening,
            search: self.peek.is_some(),
        };
        rs::edit(|s| self.tracker.frame(s, f));
        let heard = self.tts.take_heard();
        if !heard.is_empty() {
            rs::edit(|s| {
                for (chars, secs) in heard {
                    self.tracker.heard(s, chars, secs, now);
                }
            });
        }
        self.stats_after(now);
        // Frames for the line's minutes and its idle pause.
        let bb = self.settings.bottom_bar;
        let line_needs_ticks =
            self.stats.settings.live_line && (bb.session_time || bb.session_speed || bb.goal_bar);
        if self.tracker.running() && (line_needs_ticks || self.stats_open) {
            let (r, l) = self.tracker.open_secs(now);
            let shown = if self.tracker.listening() {
                self.tracker.totals.listen_secs + l
            } else {
                self.tracker.totals.read_secs + r
            };
            let mut wait = 60.0 - shown.rem_euclid(60.0) + 0.05;
            if let Some(t) = self.tracker.idle_at() {
                wait = wait.min(t - now + 0.5);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(1.0)));
        }
    }

    /// Last in a frame, once the page's characters are counted: when
    /// today's goal turns met, start the glow and play the sound (each if
    /// on); wake when a minutes goal will be met; draw the glow over the
    /// whole window while it lasts.
    pub(super) fn goal_met_effects(&mut self, ctx: &egui::Context) {
        let now = rs::now();
        self.stats_refresh(now);
        let day = self.stats.settings.goal_day(&self.today_now(now));
        let goal = self.stats.goal;
        let met = goal.is_some_and(|g| g.met(&day));
        let key = (self.stats.today, goal, self.stats.settings.goal_listening);
        let (glow, sound) = (
            self.stats.settings.goal_glow,
            self.stats.settings.goal_sound,
        );
        // The first look (a book opened, a new day, the goal or what counts
        // changed) only notes where today stands. Once met, it stays met
        // for that look, so paging back under the goal and on again doesn't
        // celebrate twice.
        let was = self
            .stats
            .goal_seen
            .filter(|(k, _)| *k == key)
            .map(|(_, m)| m);
        if was == Some(false) && met {
            self.show_status(ctx, "Daily reading goal met");
            if glow {
                self.stats.glow_since = Some(now);
            }
            let mut voice = None;
            if sound {
                let cached = self.stats.sound.known_secs(&self.stats.settings);
                let (secs, said) = goal_sound::play(&self.stats.settings, cached);
                voice = Some((secs, said));
                // Not over read aloud: it pauses, and goes on after (with a
                // little for the sound device to open).
                self.tts.pause_until(now + secs + 0.4);
            }
            let (secs, voice) = voice.map_or((4.0, None), |(s, v)| (s, Some(v)));
            self.stats.cheer = Some(super::GoalCheer {
                text: goal_sound::spoken(&self.stats.settings).to_owned(),
                secs,
                voice,
            });
        }
        self.stats.goal_seen = Some((key, met || was == Some(true)));
        // A sound of the reader's own made: it plays from now on.
        if let Some(made) = self.stats.sound.poll() {
            rs::update_meta(|s| s.settings.goal_sound_made = made);
            self.stats.unsaved = true;
            if self.should_persist() {
                self.stats_save(now);
            }
        }
        if let Some(left) = self.tts.sound_pause(now, &self.tts_settings) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left + 0.01));
        }
        // A minutes goal is met by time going by, with no input to draw a
        // frame: wake for it once the characters (if any) are there.
        if let Some(g) = goal
            && !met
            && (glow || sound)
            && self.tracker.running()
            && g.minutes > 0
            && day.read_chars >= g.chars
        {
            let left = g.minutes as f64 * 60.0 - day.read_secs;
            if left > 0.0 {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left + 0.05));
            }
        }
        let Some(since) = self.stats.glow_since else {
            return;
        };
        let t = now - since;
        if !(0.0..GLOW_SECS).contains(&t) || !glow {
            self.stats.glow_since = None;
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("reader-goal-glow"),
        ));
        paint_glow(&painter, ctx.content_rect(), t);
        ctx.request_repaint();
    }

    /// Where the page settled this frame, `step` pages shown.
    pub(super) fn stats_place(&mut self, l: &Arc<ChapterLayout>, step: usize) {
        self.stats_place_at(
            Place {
                spine: self.spine,
                page: self.page,
                han: l.page_han(self.page),
                chapter_han: l.han_total,
                layout: Arc::as_ptr(l) as usize,
            },
            l.page_han(self.page + step.max(1)),
        );
    }

    /// Where the Visual Novel slide settled this frame.
    pub(super) fn stats_place_vn(&mut self, vn: &Arc<super::vn::VnChapter>, slide: usize) {
        self.stats_place_at(
            Place {
                spine: self.spine,
                page: slide,
                han: vn.slide_han(slide),
                chapter_han: vn.han_total,
                layout: Arc::as_ptr(vn) as usize,
            },
            vn.slide_han(slide + 1),
        );
    }

    /// Where continuous scroll settled this frame.
    pub(super) fn stats_place_scroll(
        &mut self,
        l: &Arc<ChapterLayout>,
        scroll_y: f32,
        view_h: f32,
    ) {
        self.stats_place_at(
            Place {
                spine: self.spine,
                page: l.flow_unit_at_y(scroll_y),
                han: l.flow_han_at_y(scroll_y),
                chapter_han: l.han_total,
                layout: Arc::as_ptr(l) as usize,
            },
            l.flow_han_through_y(scroll_y + view_h),
        );
    }

    /// `through`: the chapter's Chinese characters to the end of what is shown.
    fn stats_place_at(&mut self, p: Place, through: u32) {
        // A search result shown: reading is still where it was.
        if self.peek.is_some() {
            return;
        }
        self.stats.through = Some((p.spine, through));
        let now = rs::now();
        let chapters = self.chapters.clone();
        let between = move |r: std::ops::Range<usize>| -> u64 {
            let c = chapters.lock().unwrap();
            r.filter_map(|i| c.get(i)?.as_ref().map(|ch| ch.han_len as u64))
                .sum()
        };
        rs::edit(|s| self.tracker.place(s, p, &between, now));
        if self.stats.book_han.is_none() || self.stats.before.is_none_or(|b| b.0 != self.spine) {
            if let Some((ref prefix, total)) = self.han_totals {
                let before = prefix.get(self.spine).copied().unwrap_or(total);
                self.stats.before = Some((self.spine, before));
                if self.stats.book_han.is_none() {
                    self.stats.book_han = Some(total);
                    rs::edit(|s| self.tracker.book_han(s, total));
                }
            } else {
                let built = self
                    .chapters_built
                    .load(std::sync::atomic::Ordering::Acquire);
                if self.stats.han_checked != Some((built, self.spine)) {
                    self.stats.han_checked = Some((built, self.spine));
                    let c = self.chapters.lock().unwrap();
                    let sum = |r: std::ops::Range<usize>| -> Option<u64> {
                        c[r].iter()
                            .map(|ch| ch.as_ref().map(|ch| ch.han_len as u64))
                            .sum()
                    };
                    let total = sum(0..c.len());
                    let before = sum(0..self.spine.min(c.len())).map(|n| (self.spine, n));
                    drop(c);
                    self.stats.before = before;
                    if let (None, Some(n)) = (self.stats.book_han, total) {
                        self.stats.book_han = Some(n);
                        rs::edit(|s| self.tracker.book_han(s, n));
                    }
                }
            }
        }
        self.stats_after(now);
    }

    /// Next on the book's last page.
    pub(super) fn stats_finish(&mut self) {
        let now = rs::now();
        if rs::edit(|s| self.tracker.finish(s, now)) {
            self.finished = true;
        }
        self.stats_after(now);
        if self.stats.unsaved && self.should_persist() {
            self.stats_save(now);
        }
    }

    pub(super) fn stats_toggle(&mut self) {
        let now = rs::now();
        rs::edit(|s| self.tracker.toggle(s, now));
        self.stats_after(now);
    }

    /// Flush any deferred settings edit (e.g. a debounced text box edit).
    pub(super) fn flush_stats_settings(&mut self, now: f64) {
        self.stats.text_edited_at = None;
        if let Some(set) = self.stats.settings_edit.take()
            && set != self.stats.settings
        {
            rs::update_meta(|s| {
                s.settings = set;
                self.tracker.settings(s);
            });
            self.stats.unsaved = true;
            if self.should_persist() {
                self.stats_save(now);
            }
        }
    }

    /// The book closes (or the app): add the running stretch and save.
    pub fn end_stats(&mut self) {
        let now = rs::now();
        self.flush_stats_settings(now);
        rs::edit(|s| self.tracker.end(s, now));
        self.stats_after(now);
        if self.stats.unsaved && self.should_persist() {
            self.stats_save(now);
        }
    }

    /// Mark the stats changed and save them now and then: every
    /// [`super::tracker::FLUSH_SECS`] and when the tracker pauses or starts.
    fn stats_after(&mut self, now: f64) {
        if self.tracker.changed {
            self.tracker.changed = false;
            rs::book_changed(&self.book_id);
            self.stats.unsaved = true;
        }
        let state = self.tracker.state();
        let save_interval = if self.settings.view_mode == super::vn::ViewMode::Scroll {
            10.0
        } else {
            super::tracker::FLUSH_SECS
        };
        if self.stats.unsaved
            && self.should_persist()
            && (self.stats.last_state != Some(state) || now - self.stats.saved_at >= save_interval)
        {
            self.stats_save(now);
        }
        self.stats.last_state = Some(state);
    }

    fn stats_save(&mut self, now: f64) {
        self.stats.unsaved = false;
        self.stats.saved_at = now;
        if let Err(e) = rs::save() {
            self.error = Some(format!("Cannot save the reading stats: {e}"));
        }
    }

    /// Bring the cache up to date with the stats and the day.
    fn stats_refresh(&mut self, now: f64) {
        let rev = rs::revision();
        let today = rs::local_day(now, self.stats.settings.day_start_hour);
        if rev == self.stats.rev && today == self.stats.today {
            return;
        }
        let book = self.book_id.clone();
        // A Korean book's figures are Korean books' alone; the daily goal
        // is the Chinese reading's.
        let korean = self.epub.korean;
        let c = &mut self.stats;
        rs::with(|s| {
            c.settings = s.settings.clone();
            let today = rs::local_day(now, s.settings.day_start_hour);
            c.today = today;
            c.today_day = Day::default();
            for b in s.books.values().filter(|b| b.korean == korean) {
                if let Some(d) = b.days.get(&today) {
                    c.today_day.add(d);
                }
            }
            c.goal = if korean { None } else { s.goal_on(today) };
            c.book_speed = s
                .books
                .get(&book)
                .and_then(|b| b.speed(s.settings.speed_audio));
            c.speed = s.measured_speed_of(today, korean);
        });
        c.rev = rev;
    }

    /// Today's reading, the running stretch included.
    fn today_now(&self, now: f64) -> Day {
        let (r, l) = self.tracker.open_secs(now);
        let mut d = self.stats.today_day;
        d.read_secs += r;
        d.listen_secs += l;
        d
    }

    /// The line under the pages, unless hidden.
    pub(super) fn stats_line(&mut self, now: f64) -> Option<Arc<Line>> {
        self.stats_refresh(now);
        let bb = self.settings.bottom_bar;
        if !self.stats.settings.live_line || !bb.any_stats() {
            return None;
        }
        let t = &self.tracker;
        let (r, l) = t.open_secs(now);
        let read = t.totals.read_secs + r;
        let chars = t.totals.read_chars;
        let listening = t.listening();
        let listen_secs = t.totals.listen_secs + l;
        let (time, n) = if self.stats.settings.goal_listening {
            (read + listen_secs, chars + t.totals.listen_chars)
        } else if listening {
            (listen_secs, t.totals.listen_chars)
        } else {
            (read, chars)
        };
        let read_mins = (read.max(0.0) / 60.0).floor() as u64;
        let time_mins = (time.max(0.0) / 60.0).floor() as u64;
        // The session's speed: reading, plus the sentences read aloud to
        // their end when they count.
        let speed_audio = self.stats.settings.speed_audio;
        let (speed_chars, speed_secs) = if speed_audio {
            (chars + t.totals.audio_chars, read + t.totals.audio_secs)
        } else {
            (chars, read)
        };
        let speed_rounded = (speed_secs >= 60.0 && speed_chars > 0)
            .then(|| (speed_chars as f64 / (speed_secs / 60.0)).round() as u64);
        let (right_speed, right_source, right_source_tag) =
            speed_source(&self.stats, self.cpm, self.cpm_by_hand);
        let base_place = t.base();
        let goal_day = self
            .stats
            .goal
            .map(|g| (g, self.stats.settings.goal_day(&self.today_now(now))));
        let key = LineKey {
            state: t.state(),
            listening,
            count_listening: self.stats.settings.goal_listening,
            read_mins,
            time_mins,
            read_started: read >= 1.0,
            time_started: time >= 1.0,
            read_chars: chars,
            shown_chars: n,
            speed_rounded,
            idle_mins: self.stats.settings.idle_mins,
            base: base_place.map(|p| (p.spine, p.han, p.chapter_han)),
            right_speed: right_speed.to_bits(),
            right_source: right_source_tag,
            book_han: self.stats.book_han,
            before: self.stats.before,
            through: self.stats.through,
            goal: goal_day.map(|(g, d)| {
                (
                    g.minutes,
                    g.chars,
                    self.stats.settings.goal_listening,
                    (d.read_secs / 60.0).floor() as u64,
                    d.read_chars,
                    g.met(&d),
                    (g.progress(&d) * 2000.0).round() as u32,
                )
            }),
            bottom_bar: bb,
        };
        if let Some((cached_key, line)) = &self.stats.line_cache
            && *cached_key == key
        {
            return Some(line.clone());
        }
        let mut parts = Vec::new();
        let mut compact = Vec::new();
        let state = match t.state() {
            State::Running if listening => Some("Listening".to_owned()),
            State::Running => None,
            State::Paused(p) => Some(p.label().to_owned()),
        };
        let show_left = bb.session_time || bb.session_chars || bb.session_speed;
        if show_left {
            if let Some(s) = &state {
                parts.push(s.clone());
                compact.push(if matches!(t.state(), State::Paused(_)) {
                    "Paused".to_owned()
                } else {
                    s.clone()
                });
            }
            if bb.session_time {
                parts.push(mins(time));
                compact.push(duration(time, true));
            }
            if bb.session_chars {
                let count = crate::plural(n, "char");
                parts.push(count.clone());
                compact.push(count);
            }
            if bb.session_speed
                && (!listening || speed_audio)
                && let Some(sp) = speed_text(speed_chars, speed_secs)
            {
                compact.push(format!("{} cpm", sp.trim_end_matches("/min")));
                parts.push(sp);
            }
        }
        let left = parts.join(" · ");
        let left_short = if !show_left {
            String::new()
        } else if let Some(s) = &state {
            s.clone()
        } else if bb.session_time {
            mins(time)
        } else {
            parts.first().cloned().unwrap_or_default()
        };
        let session = FooterGroup {
            exact: compact.join(" · "),
            summary: compact.first().cloned().unwrap_or_default(),
            details: if left.is_empty() {
                String::new()
            } else {
                format!("Session {left}")
            },
        };
        let how = format!(
            "{}{}: paging back takes them off again, and jumps (contents, links) don't count.",
            Letters::of(self.epub.korean).long,
            if self.stats.settings.goal_listening {
                " paged past or listened to"
            } else {
                " paged past"
            }
        );
        let action = match t.state() {
            State::Paused(Pause::Manual) => "Click to start timing".to_owned(),
            State::Paused(Pause::Idle) => format!(
                "No input for {} min, so the time since then isn't counted. Any input starts timing again.",
                self.stats.settings.idle_mins
            ),
            State::Paused(Pause::Unfocused) => {
                "The window isn't active. Timing goes on when you come back.".to_owned()
            }
            State::Paused(Pause::Menu) => "Timing waits while a menu or panel is open.".to_owned(),
            State::Paused(Pause::Search) => {
                "A search result is shown: nothing counts until you go back or keep reading there."
                    .to_owned()
            }
            State::Running if listening && self.stats.settings.goal_listening && speed_audio => {
                "Read aloud is playing: this counts as reading, and each sentence heard to its end counts toward speed."
                    .to_owned()
            }
            State::Running if listening && self.stats.settings.goal_listening => {
                "Read aloud is playing: this counts as reading; only reading speed leaves it out."
                    .to_owned()
            }
            State::Running if listening && speed_audio => {
                "Read aloud is playing: this counts as listening, apart from reading; each sentence heard to its end counts toward speed."
                    .to_owned()
            }
            State::Running if listening => {
                "Read aloud is playing: this counts as listening, apart from reading.".to_owned()
            }
            State::Running => "Click to pause timing".to_owned(),
        };
        let left_hover = if self.stats.settings.goal_listening {
            format!(
                "This session: {} of reading and listening, {} {how}\n{action}",
                mins(time),
                crate::plural(n, "character")
            )
        } else if listening {
            format!(
                "This session: {} of listening, {}.\nClick to open Statistics.",
                mins(time),
                crate::plural(n, "character")
            )
        } else {
            format!(
                "This session: {} of reading, {} {how}\n{action}",
                mins(read),
                if read >= 60.0 && chars > 0 {
                    format!(
                        "{} ({:.0} a minute).",
                        crate::plural(chars, "character"),
                        chars as f64 / (read / 60.0)
                    )
                } else {
                    format!("{}.", crate::plural(chars, "character"))
                },
            )
        };
        // Chapter and book: characters and percentages through this page,
        // and time left (at the best speed known).
        let mut chapter_footer = FooterGroup::default();
        let mut book_footer = FooterGroup::default();
        let right = base_place.and_then(|p| {
            let book_before = match (self.stats.book_han, self.stats.before) {
                (Some(total), Some((spine, before))) if spine == p.spine => Some((total, before)),
                _ => None,
            };
            let through = self
                .stats
                .through
                .filter(|t| t.0 == p.spine)
                .map_or(p.han, |t| t.1)
                .min(p.chapter_han);
            let percent = |read: u64, total: u64| {
                crate::progress_percent(if total == 0 {
                    0.0
                } else {
                    read.min(total) as f32 / total as f32
                })
            };
            let (chapter, footer) = progress_group(
                "Chapter",
                "Ch.",
                bb.chapter_chars.then_some((through as u64, p.chapter_han as u64)),
                bb.chapter_percent
                    .then(|| percent(through as u64, p.chapter_han as u64)),
                bb.chapter_time_left
                    .then(|| p.chapter_han.saturating_sub(p.han) as f64 / right_speed * 60.0),
            );
            chapter_footer = footer;
            let mut book = Vec::new();
            if let Some((total, before)) = book_before {
                let book_through = (before + through as u64).min(total);
                (book, book_footer) = progress_group(
                    "Book",
                    "Bk.",
                    bb.book_chars.then_some((book_through, total)),
                    bb.book_percent.then(|| percent(book_through, total)),
                    bb.book_time_left
                        .then(|| total.saturating_sub(before + p.han as u64) as f64 / right_speed * 60.0),
                );
            }
            let group = |name: &str, items: &[String]| -> Option<String> {
                (!items.is_empty()).then(|| format!("{name} {}", items.join(", ")))
            };
            let ch_text = group("Chapter", &chapter);
            let bk_text = group("Book", &book);
            // Too long for the room: the book's alone, then the chapter's,
            // then the characters alone.
            let mut texts = Vec::new();
            if let (Some(c), Some(b)) = (&ch_text, &bk_text) {
                texts.push(format!("{c} · {b}"));
            }
            texts.extend(bk_text.iter().cloned());
            texts.extend(ch_text.iter().cloned());
            if book.len() > 1 {
                texts.push(format!("Book {}", book[0]));
            }
            if chapter.len() > 1 {
                texts.push(format!("Chapter {}", chapter[0]));
            }
            if texts.is_empty() {
                return None;
            }
            let has_book = book_before.is_some();
            let of = |ch: bool, bk: bool, chapter: &str, book: &str, both: &str| match (ch, bk) {
                (true, true) => Some(both.to_owned()),
                (true, false) => Some(chapter.to_owned()),
                (false, true) => Some(book.to_owned()),
                (false, false) => None,
            };
            let mut hover = Vec::new();
            if let Some(w) = of(
                bb.chapter_chars,
                bb.book_chars && has_book,
                "the chapter total",
                "the book total",
                "the chapter and book totals",
            ) {
                hover.push(format!(
                    "{} up to the end of this page, out of {w}.",
                    Letters::of(self.epub.korean).long
                ));
            }
            if let Some(w) = of(
                bb.chapter_percent,
                bb.book_percent && has_book,
                "the chapter",
                "the book",
                "the chapter and the book",
            ) {
                hover.push(format!(
                    "Progress through the end of this page as a percentage of {w}."
                ));
            }
            if let Some(w) = of(
                bb.chapter_time_left,
                bb.book_time_left && has_book,
                "the chapter",
                "the book",
                "the chapter and the book",
            ) {
                hover.push(format!(
                    "Time left to the end of {w}, at {right_speed:.0} {}s a minute ({right_source}).",
                    Letters::of(self.epub.korean).one
                ));
            }
            Some((texts, hover.join("\n")))
        });
        let goal = bb
            .goal_bar
            .then(|| {
                goal_day.map(|(g, d)| {
                    (
                        g.progress(&d),
                        goal_hover(&g, &d, self.stats.settings.goal_listening),
                    )
                })
            })
            .flatten();
        let line = Arc::new(Line {
            left,
            left_short,
            left_hover,
            right,
            footer: [session, chapter_footer, book_footer],
            goal,
        });
        self.stats.line_cache = Some((key, line.clone()));
        Some(line)
    }

    /// Draw the stats in one row and make any overflow available in a popup.
    /// Returns the hitboxes and hover text for the session, progress and goal.
    pub(super) fn draw_stats_line(
        ui: &egui::Ui,
        th: &Theme,
        g: &Geometry,
        step: usize,
        line: &Line,
        font: &FontId,
    ) -> Vec<(Rect, String, bool)> {
        let first = g.pages[0];
        let last = g.pages[step - 1];
        let y = first.bottom() - g.inset.y * 0.5;
        let left = first.left() + g.inset.x;
        let right = last.right() - g.inset.x;
        let painter = ui.painter();
        let (shown, more) = compact_footer(painter, th, font, &line.footer, right - left);
        let count = shown.len() + usize::from(more.is_some());
        let text_width = shown.iter().map(|(_, gal)| gal.size().x).sum::<f32>()
            + more.as_ref().map_or(0.0, |gal| gal.size().x);
        let gap = (right - left - text_width) / count.saturating_sub(1).max(1) as f32;
        let mut x = if count == 1 && shown.first().is_some_and(|(i, _)| *i != 0) {
            right - text_width
        } else {
            left
        };
        let mut out = Vec::new();
        for (i, gal) in shown {
            let rect = Rect::from_min_size(pos2(x, y - gal.size().y * 0.5), gal.size());
            painter.galley(rect.min, gal, th.muted);
            x = rect.right() + gap;
            if i == 0 {
                out.push((rect, line.left_hover.clone(), true));
            } else if let Some((_, hover)) = &line.right {
                out.push((rect, hover.clone(), false));
            }
        }
        if let Some(gal) = more {
            let rect = egui::Align2::RIGHT_CENTER.anchor_size(pos2(right, y), gal.size());
            let button = ui.interact(
                rect.expand(3.0),
                egui::Id::unique("reader-footer-stats"),
                egui::Sense::click(),
            );
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Stats"));
            if button.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                painter.rect_filled(button.rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            painter.galley(rect.min, gal, th.accent);
            egui::Popup::from_toggle_button_response(&button)
                .align(egui::RectAlign::TOP_END)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_max_width((ui.ctx().content_rect().width() - 24.0).clamp(64.0, 360.0));
                    for group in &line.footer {
                        if !group.details.is_empty() {
                            ui.label(&group.details);
                        }
                    }
                });
        }
        // Today's goal: a hairline along the foot of the pages, its hover
        // area the whole width and a few points taller, so it can be found.
        if let Some((f, hover)) = &line.goal {
            let x0 = first.left();
            let x1 = last.right();
            let yy = first.bottom() - 2.0;
            let r = Rect::from_min_max(pos2(x0, yy), pos2(x0 + (x1 - x0) * f, yy + 2.0));
            ui.painter()
                .rect_filled(r, 0.0, th.accent.gamma_multiply(0.75));
            let area = Rect::from_min_max(pos2(x0, yy - 4.0), pos2(x1, first.bottom() + 2.0));
            out.push((area, hover.clone(), false));
        }
        out
    }

    /// Draw the session stats line cleanly along the foot of the Visual Novel
    /// viewport (leaving center room for the slide counter when `folio`).
    pub(super) fn draw_vn_stats_line(
        ui: &egui::Ui,
        th: &Theme,
        area: Rect,
        line: &Line,
        font: &FontId,
        folio: bool,
    ) -> Vec<(Rect, String, bool)> {
        let pad_x = 24.0;
        let y = area.bottom() - 16.0;
        let clear = folio.then(|| (area.center().x - 52.0, area.center().x + 52.0));
        let mut out = draw_ends(
            ui.painter(),
            th,
            font,
            line,
            (area.left() + pad_x, area.right() - pad_x),
            y,
            clear,
        );
        if let Some((f, hover)) = &line.goal {
            let x0 = area.left();
            let x1 = area.right();
            let yy = area.bottom() - 2.0;
            let r = Rect::from_min_max(pos2(x0, yy), pos2(x0 + (x1 - x0) * f, yy + 2.0));
            ui.painter()
                .rect_filled(r, 0.0, th.accent.gamma_multiply(0.75));
            let hit = Rect::from_min_max(pos2(x0, yy - 4.0), pos2(x1, area.bottom()));
            out.push((hit, hover.clone(), false));
        }
        out
    }

    /// Add the current binding after retrieving the cached session text.
    pub(super) fn stats_hint(&self, ctx: &egui::Context, hover: String, click: bool) -> String {
        use crate::shortcuts::ReaderAction;
        if click
            && !self.tracker.listening()
            && matches!(
                self.tracker.state(),
                State::Running | State::Paused(Pause::Manual)
            )
        {
            self.shortcuts.hint(ctx, ReaderAction::PauseTiming, &hover)
        } else {
            hover
        }
    }

    /// The Stats button and panel in the top bar.
    pub(super) fn stats_menu(&mut self, ui: &mut egui::Ui) {
        let button = ui
            .selectable_label(self.stats_open, RichText::new("Statistics").size(14.0))
            .on_hover_text(self.shortcuts.hint(
                ui.ctx(),
                crate::shortcuts::ReaderAction::ToggleStats,
                "Reading time, characters and speed",
            ));
        if button.clicked() {
            self.stats_open = !self.stats_open;
            self.stats.confirm_discard = false;
            self.stats.goal_edit = None;
            self.stats.sound.forget_voices();
        }
        let mut open = self.stats_open;
        egui::Popup::menu(&button)
            .id(egui::Id::unique("reader-stats"))
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .show(|ui| {
                let max = crate::palette::dropdown_max_size(ui.ctx(), 72.0);
                crate::palette::resizable_scroll_popup(
                    ui,
                    "reader-stats-box",
                    egui::vec2(420.0, 440.0),
                    egui::vec2(260.0, 160.0),
                    max,
                    |ui| self.stats_panel(ui),
                );
            });
        self.stats_open = open;
    }

    fn stats_panel(&mut self, ui: &mut egui::Ui) {
        if ui.link("View full statistics ›").clicked() {
            self.show_activity = true;
        }
        let th = super::theme::get(ui.ctx());
        let now = rs::now();
        self.stats_refresh(now);
        let rev = rs::revision();
        if self.stats.summary.as_ref().is_none_or(|s| s.0 != rev) {
            let today = self.stats.today;
            let id = self.book_id.clone();
            let (sum, book) = rs::with(|s| (s.summary(today), s.books.get(&id).cloned()));
            self.stats.summary = Some((rev, sum, book));
        }
        let (r_open, l_open) = self.tracker.open_secs(now);
        let open = Day {
            read_secs: r_open,
            listen_secs: l_open,
            ..Day::default()
        };
        let Some((rev, sum, book)) = self.stats.summary.take() else {
            return;
        };
        self.stats_panel_body(ui, &th, now, open, &sum, book.as_ref());
        self.stats.summary.get_or_insert((rev, sum, book));
    }

    fn stats_panel_body(
        &mut self,
        ui: &mut egui::Ui,
        th: &Theme,
        now: f64,
        open: Day,
        sum: &Summary,
        book: Option<&BookStats>,
    ) {
        let muted = th.muted;
        let korean = self.epub.korean;
        let letters = Letters::of(korean);

        // State and the button.
        let mut toggle = false;
        ui.horizontal(|ui| {
            let (text, color) = match self.tracker.state() {
                State::Running if self.tracker.listening() => ("Listening (read aloud)", th.text),
                State::Running => ("Timing", th.text),
                State::Paused(Pause::Menu) => ("Timing waits while this panel is open", muted),
                State::Paused(p) => (p.label(), muted),
            };
            ui.label(RichText::new(text).color(color).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let manual = self.tracker.state() == State::Paused(Pause::Manual);
                let b = ui.button(self.shortcuts.hint(
                    ui.ctx(),
                    crate::shortcuts::ReaderAction::PauseTiming,
                    if manual { "Start" } else { "Pause" },
                ));
                toggle = b.clicked();
            });
        });
        ui.add_space(4.0);

        // The figures.
        let mut session = self.tracker.totals;
        session.add(&open);
        // A Korean book: Korean books' figures, never the Chinese ones.
        let (days, totals, speed) = if korean {
            (&sum.korean.days, sum.korean.totals, sum.korean.speed)
        } else {
            (&sum.days, sum.totals, sum.speed)
        };
        let mut today = days.get(&sum.today).copied().unwrap_or_default();
        today.add(&open);
        let mut this_book = book.map(BookStats::totals).unwrap_or_default();
        this_book.add(&open);
        let mut all = totals;
        all.add(&open);
        let listened = all.listen_secs >= 1.0;
        let speed_audio = self.stats.settings.speed_audio;
        egui::Grid::new("reader-stats-grid")
            .num_columns(if listened { 5 } else { 4 })
            .spacing([18.0, 4.0])
            .show(ui, |ui| {
                ui.label("");
                for (h, tip) in [
                    (
                        "Time",
                        if self.stats.settings.goal_listening {
                            "Time reading or listening, idle stretches left out".to_owned()
                        } else {
                            "Time reading, idle stretches and listening left out".to_owned()
                        },
                    ),
                    (
                        letters.title,
                        if self.stats.settings.goal_listening {
                            format!("{} paged past or listened to while timing", letters.long)
                        } else {
                            format!("{} paged past while timing, listening left out", letters.long)
                        },
                    ),
                    (
                        "Speed",
                        if speed_audio {
                            format!(
                                "{} a minute of reading and of sentences read aloud to their end, at the length of their audio (after a minute of it)",
                                letters.title
                            )
                        } else {
                            format!("{} a minute of reading (after a minute of it)", letters.title)
                        },
                    ),
                ] {
                    ui.label(RichText::new(h).color(muted)).on_hover_text(tip);
                }
                if listened {
                    let hover =
                        match (self.stats.settings.goal_listening, speed_audio) {
                            (true, true) => "Time and characters while read aloud played: included in reading stats; speed counts each sentence heard to its end (Settings, \u{e270})",
                            (true, false) => "Time and characters while read aloud played: included in reading stats, kept out of speed (Settings, \u{e270})",
                            (false, true) => "Time and characters while read aloud played: kept out of reading stats; speed counts each sentence heard to its end (Settings, \u{e270})",
                            (false, false) => "Time and characters while read aloud played: kept out of reading stats and speed",
                        };
                    ui.label(RichText::new("Listening").color(muted)).on_hover_text(crate::icons::rich(ui, hover));
                }
                ui.end_row();
                for (name, d) in [
                    ("This session", session),
                    ("Today", today),
                    ("This book", this_book),
                    (if korean { "Korean books" } else { "All books" }, all),
                ] {
                    let counted = self.stats.settings.goal_day(&d);
                    ui.label(name);
                    ui.label(mins(counted.read_secs));
                    ui.label(fmt_int(counted.read_chars));
                    let (n, secs) = d.speed_parts(speed_audio);
                    let sp = ui.label(speed_text(n, secs).unwrap_or_else(|| "–".into()));
                    if let Some(split) = crate::library_reading::speed_split(&d, speed_audio) {
                        sp.on_hover_text(split);
                    }
                    if listened {
                        ui.label(if d.listen_secs >= 1.0 {
                            format!("{} · {}", mins(d.listen_secs), fmt_int(d.listen_chars))
                        } else {
                            "–".into()
                        });
                    }
                    ui.end_row();
                }
            });

        // The book.
        if let Some(b) = book {
            let mut bits = Vec::new();
            if let Some(t) = b.first_read {
                bits.push(format!(
                    "Started {}",
                    rs::date(rs::day_of(t, &self.stats.settings))
                ));
            }
            let days = b
                .days
                .values()
                .filter(|d| self.stats.settings.goal_day(d).read_secs >= rs::DAY_READ_SECS)
                .count();
            if days > 0 {
                bits.push(format!(
                    "{days} day{} read",
                    if days == 1 { "" } else { "s" }
                ));
            }
            if let Some(t) = b.finished {
                bits.push(format!(
                    "finished {}",
                    rs::date(rs::day_of(t, &self.stats.settings))
                ));
            }
            if !bits.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(bits.join(" · ")).color(muted));
            }
        }
        ui.separator();

        // Goal and streaks. The goal is the Chinese reading's.
        let goal = sum.goal.filter(|_| !korean);
        if let Some(g) = goal {
            let gday = self.stats.settings.goal_day(&today);
            let mut need = Vec::new();
            if g.minutes > 0 {
                need.push(format!(
                    "{} of {} min",
                    (gday.read_secs / 60.0).floor(),
                    g.minutes
                ));
            }
            if g.chars > 0 {
                need.push(format!(
                    "{} of {}",
                    fmt_int(gday.read_chars),
                    crate::plural(g.chars, "char")
                ));
            }
            let p = g.progress(&gday);
            ui.label(format!(
                "Today's goal: {}{}",
                need.join(", "),
                if p >= 1.0 { " — met" } else { "" }
            ));
            ui.add(
                egui::ProgressBar::new(p)
                    .desired_height(6.0)
                    .fill(th.accent),
            );
        }
        let (cur, best) = sum.read_streak;
        let mut streak = if cur > 0 {
            format!(
                "Read {} in a row (longest {})",
                crate::plural(cur as u64, "day"),
                crate::plural(best as u64, "day")
            )
        } else if best > 0 {
            format!(
                "No current streak (longest {})",
                crate::plural(best as u64, "day")
            )
        } else {
            "Read a minute or more a day to start a streak".to_owned()
        };
        if goal.is_some() || sum.goal_streak.1 > 0 {
            let (gc, gb) = sum.goal_streak;
            streak.push_str(&format!(
                " · goal met {} in a row (longest {})",
                crate::plural(gc as u64, "day"),
                crate::plural(gb as u64, "day")
            ));
        }
        ui.label(RichText::new(streak).color(muted))
            .on_hover_text(if self.stats.settings.goal_listening {
                "A day counts once it has a minute of reading or listening. Today doesn't break a streak until it is over."
            } else {
                "A day counts once it has a minute of reading. Today doesn't break a streak until it is over."
            });

        // Measured speed, and what reading times use.
        ui.separator();
        match speed {
            Some(v) => {
                ui.label(format!("Your speed: {v:.0} {}/min", letters.short))
                    .on_hover_text(if speed_audio {
                        format!(
                            "{} ÷ minutes over the last 30 days: your reading, plus each sentence read aloud to its end at the length of its audio{}",
                            letters.title,
                            if korean { ", Korean books only" } else { "" }
                        )
                    } else {
                        format!(
                            "{} read ÷ minutes read over the last 30 days, listening left out{}",
                            letters.title,
                            if korean { ", Korean books only" } else { "" }
                        )
                    });
            }
            None => {
                ui.label(
                    RichText::new(if speed_audio {
                        "Your speed shows after 10 minutes of reading or read aloud."
                    } else {
                        "Your speed shows after 10 minutes of reading."
                    })
                    .color(muted),
                );
            }
        }
        let note = if self.cpm_by_hand {
            format!(
                "Reading times use {:.0} {}/min, set by hand in Settings ({GEAR}).",
                self.cpm, letters.short
            )
        } else if speed.is_some() {
            if korean {
                "Time left here uses it.".to_owned()
            } else {
                "Reading times in the Library and time left here use it.".to_owned()
            }
        } else {
            format!(
                "Until then, reading times use {:.0} {}/min from Settings ({GEAR}).",
                self.cpm, letters.short
            )
        };
        ui.label(icons::rich(ui, RichText::new(note).color(muted).small()));

        // Discard.
        let session_any = !session.is_empty();
        ui.horizontal(|ui| {
            if self.stats.confirm_discard {
                ui.label(format!(
                    "Discard {} and {}?",
                    mins(session.read_secs + session.listen_secs),
                    crate::plural(session.read_chars + session.listen_chars, letters.one)
                ));
                if ui.button("Discard").clicked() {
                    rs::edit(|s| self.tracker.discard(s, now));
                    self.stats.confirm_discard = false;
                }
                if ui.button("Keep").clicked() {
                    self.stats.confirm_discard = false;
                }
            } else if ui
                .add_enabled(session_any, egui::Button::new("Discard this session…"))
                .on_hover_text("Take this session's time and characters out of the stats")
                .clicked()
            {
                self.stats.confirm_discard = true;
            }
        });

        // Settings.
        ui.separator();
        let mut set = self
            .stats
            .settings_edit
            .clone()
            .unwrap_or_else(|| self.stats.settings.clone());
        let mut goal_edit = self
            .stats
            .goal_edit
            .unwrap_or_else(|| goal.map_or((0, 0), |g| (g.minutes, g.chars)));
        let mut text_changed = false;
        let mut text_focused = false;
        egui::CollapsingHeader::new("Settings")
            .id_salt("reader-stats-settings")
            .show(ui, |ui| {
                egui::Grid::new("reader-stats-settings-grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Start timing");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut set.auto_start, true, "When a book opens");
                            ui.radio_value(&mut set.auto_start, false, self.shortcuts.hint(ui.ctx(), crate::shortcuts::ReaderAction::PauseTiming, "Manually"));
                        });
                        ui.end_row();
                        ui.label("Pause after");
                        ui.add(
                            egui::DragValue::new(&mut set.idle_mins)
                                .range(1..=60)
                                .suffix(" min without input"),
                        );
                        ui.end_row();
                        ui.label("Days start at");
                        ui.add(
                            egui::DragValue::new(&mut set.day_start_hour)
                                .range(0..=23)
                                .suffix(":00"),
                        )
                        .on_hover_text(
                            "Reading after midnight and before this counts toward the day before",
                        );
                        ui.end_row();
                        ui.label("Speed");
                        ui.checkbox(&mut set.speed_audio, "Include read aloud")
                            .on_hover_text(
                                "Each sentence read aloud to its end adds its characters and the length of its audio, at the playback speed; pauses don't count",
                            );
                        ui.end_row();
                        ui.label("Under the pages");
                        ui.vertical(|ui| {
                            ui.checkbox(
                                &mut set.live_line,
                                "Show session, progress, time left and daily goal bar",
                            );
                            if set.live_line {
                                let before_bb = self.settings.bottom_bar;
                                let bb = &mut self.settings.bottom_bar;
                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(&mut bb.session_time, "Session time");
                                    ui.checkbox(&mut bb.session_chars, "Chars");
                                    ui.checkbox(&mut bb.session_speed, "Speed");
                                    ui.checkbox(&mut bb.chapter_time_left, "Chapter left");
                                    ui.checkbox(&mut bb.book_time_left, "Book left");
                                    ui.checkbox(&mut bb.chapter_chars, "Chapter chars");
                                    ui.checkbox(&mut bb.book_chars, "Book chars");
                                    ui.checkbox(&mut bb.chapter_percent, "Chapter read");
                                    ui.checkbox(&mut bb.book_percent, "Book read");
                                    ui.checkbox(&mut bb.goal_bar, "Goal bar");
                                    ui.checkbox(&mut bb.page_number, "Page number");
                                });
                                if self.settings.bottom_bar != before_bb {
                                    self.dirty = true;
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("Daily goal");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut goal_edit.0)
                                    .range(0..=600)
                                    .suffix(" min"),
                            );
                            ui.label("and");
                            ui.add(
                                egui::DragValue::new(&mut goal_edit.1)
                                    .range(0..=200_000)
                                    .speed(50.0)
                                    .suffix(" chars"),
                            );
                        })
                        .response
                        .on_hover_text("Set a target to 0 to disable it. If you set both targets, you need to reach both. Changes apply from today.");
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(&mut set.goal_glow, "Glow round the window when it's met")
                            .on_hover_text(
                                "A rainbow border for 5 seconds when today's goal is reached while reading",
                            );
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(&mut set.goal_sound, "Play a sound when it's met")
                            .on_hover_text(
                                "A voice cheers when today's goal is reached while reading: the built-in one, or one of yours saying your own message",
                            );
                        ui.end_row();
                        if set.goal_sound {
                            (text_changed, text_focused) = self.stats.sound.rows(
                                ui,
                                &mut set,
                                &self.tts_settings.local,
                                muted,
                                th.red,
                            );
                        }
                    });
            });
        let goal_now = goal.map_or((0, 0), |g| (g.minutes, g.chars));
        let goal_changed = goal_edit != goal_now;
        // A drag or active message edit is committed once it settles, avoiding
        // full summary rebuilds and synchronous SQLite writes on every tick.
        let dragging = ui.ctx().input(|i| i.pointer.any_down());
        self.stats.goal_edit = (goal_changed && dragging).then_some(goal_edit);
        let set_changed = set != self.stats.settings;
        if text_changed {
            self.stats.text_edited_at = Some(now);
        }
        let only_text_changed = set_changed && {
            let mut cmp = set.clone();
            cmp.goal_sound_text
                .clone_from(&self.stats.settings.goal_sound_text);
            cmp == self.stats.settings
        };
        let text_debouncing = only_text_changed
            && text_focused
            && self.stats.text_edited_at.is_some_and(|t| {
                let left = 0.6 - (now - t);
                if left > 0.0 {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_secs_f64(left + 0.02));
                    true
                } else {
                    false
                }
            });
        if set_changed && (dragging || text_debouncing) {
            self.stats.settings_edit = Some(set);
        } else {
            self.stats.settings_edit = None;
            self.stats.text_edited_at = None;
            if set_changed || (goal_changed && !dragging) {
                let today = self.stats.today;
                rs::update_meta(|s| {
                    if set_changed {
                        s.settings = set;
                    }
                    if goal_changed && !dragging {
                        s.set_goal(today, goal_edit.0, goal_edit.1);
                    }
                    self.tracker.settings(s);
                });
                self.stats.unsaved = true;
                if self.should_persist() {
                    self.stats_save(now);
                }
            }
        }
        if toggle {
            self.stats_toggle();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn minutes_read_well() {
        assert_eq!(super::mins(0.0), "0 min");
        assert_eq!(super::mins(0.9), "0 min");
        assert_eq!(super::mins(1.0), "<1 min");
        assert_eq!(super::mins(59.0), "<1 min");
        assert_eq!(super::mins(61.0), "1 min");
        assert_eq!(super::mins(3600.0 + 300.0), "1 h 05 min");
        assert_eq!(super::duration(59.0, true), "<1m");
        assert_eq!(super::duration(3600.0 + 300.0, true), "1h05m");
        assert_eq!(super::speed_text(300, 59.0), None);
        assert_eq!(super::speed_text(300, 60.0).as_deref(), Some("300/min"));
    }

    #[test]
    fn compact_footer_keeps_both_progress_groups_and_exposes_overflow() {
        use super::{FOOTER_GAP, FooterGroup, compact_footer, progress_group};
        use eframe::egui;

        let (_, chapter) = progress_group(
            "Chapter",
            "Ch.",
            Some((541, 2_380)),
            Some("22%".into()),
            Some(1_020.0),
        );
        let (_, book) = progress_group(
            "Book",
            "Bk.",
            Some((541, 56_250)),
            Some("<1%".into()),
            Some(30_900.0),
        );
        assert_eq!(chapter.details, "Chapter 541 / 2,380 · 22% · 17 min left");
        assert_eq!(book.details, "Book 541 / 56,250 · <1% · 8 h 35 min left");
        let groups = [
            FooterGroup {
                exact: "5m · 541 chars · 108 cpm".into(),
                summary: "5m".into(),
                details: "5 min · 541 chars · 108/min".into(),
            },
            chapter,
            book,
        ];
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let th = super::super::theme::get(ui.ctx());
            let p = ui.painter();
            let font = egui::FontId::proportional(14.0);
            let width = |s: &str| {
                p.layout_no_wrap(s.to_owned(), font.clone(), th.muted)
                    .size()
                    .x
            };
            let full_width = groups.iter().map(|g| width(&g.exact)).sum::<f32>() + 2.0 * FOOTER_GAP;
            let narrow_width = groups.iter().map(|g| width(&g.summary)).sum::<f32>()
                + 3.0 * FOOTER_GAP
                + width("Stats");

            let (full, more) = compact_footer(p, &th, &font, &groups, full_width);
            assert!(more.is_none());
            assert_eq!(
                full.iter().map(|(_, g)| g.text()).collect::<Vec<_>>(),
                [
                    "5m · 541 chars · 108 cpm",
                    "Ch. 541/2,380 · 22% · 17m",
                    "Bk. 541/56,250 · <1% · 8h35m"
                ]
            );

            let (summaries, more) = compact_footer(p, &th, &font, &groups, narrow_width);
            assert_eq!(more.unwrap().text(), "Stats");
            assert_eq!(
                summaries.iter().map(|(_, g)| g.text()).collect::<Vec<_>>(),
                ["5m", "Ch. 22% · 17m", "Bk. <1% · 8h35m"]
            );

            let (summaries, more) = compact_footer(p, &th, &font, &groups, width("Stats") + 1.0);
            assert!(summaries.is_empty());
            assert_eq!(more.unwrap().text(), "Stats");
        });
        out.textures_delta.clear();
    }

    /// The chapter/book part takes the room that's free: all of it with no
    /// session part and no folio (a user's bar showed only the book's part
    /// with most of the width empty), only its half with the folio, and
    /// what the session part leaves.
    #[test]
    fn line_ends_use_the_free_room() {
        use super::{ENDS_GAP, Line, draw_ends};
        use eframe::egui;
        let full = "Chapter 746 / 4,912 · Book 746 / 579,375";
        let line = |left: &str| Line {
            left: left.to_owned(),
            left_short: String::new(),
            left_hover: String::new(),
            footer: Default::default(),
            right: Some((
                vec![
                    full.to_owned(),
                    "Book 746 / 579,375".to_owned(),
                    "Chapter 746 / 4,912".to_owned(),
                ],
                String::new(),
            )),
            goal: None,
        };
        let ctx = egui::Context::default();
        let font = egui::FontId::proportional(14.0);
        let mut shown = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let th = super::super::theme::get(ui.ctx());
            let p = ui.painter();
            let w = |s: &str| {
                p.layout_no_wrap(s.to_owned(), font.clone(), th.muted)
                    .size()
                    .x
            };
            let (wf, wl) = (w(full), w("12 min · 300 chars"));
            // Wider than the full text, narrower than twice it.
            let span = (0.0, wf * 1.5);
            let mid = span.1 / 2.0;
            let width =
                |out: &[(egui::Rect, String, bool)]| out.iter().find(|o| !o.2).map(|o| o.0.width());
            let run = |left: &str, clear| {
                width(&draw_ends(p, &th, &font, &line(left), span, 10.0, clear))
            };
            shown.push((run("", None), wf));
            shown.push((
                run("", Some((mid - 36.0, mid + 36.0))),
                w("Book 746 / 579,375"),
            ));
            // A session part narrower than the rest leaves room for the full text.
            let roomy = (0.0, wl + ENDS_GAP + wf + 1.0);
            shown.push((
                width(&draw_ends(
                    p,
                    &th,
                    &font,
                    &line("12 min · 300 chars"),
                    roomy,
                    10.0,
                    None,
                )),
                wf,
            ));
        });
        out.textures_delta.clear();
        for (i, (got, want)) in shown.into_iter().enumerate() {
            let got = got.unwrap_or_else(|| panic!("case {i}: nothing drawn"));
            assert!(
                (got - want).abs() < 0.5,
                "case {i}: {got} drawn, {want} expected"
            );
        }
    }
}
