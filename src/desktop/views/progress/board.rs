//! Draws the pages the shared core describes in `lexicon/board.rs`: an answer,
//! a card beside it, a list and where to go next.
use super::vocabulary::{Panel, activate, items};
use super::*;
use crate::{
    components::{has_east_asian, literary_font, menu_row, popover_surface, toggle_switch},
    icons::{FONT_LITERARY, Icon, icon},
    theme::{mix, with_alpha},
};
use gpui::{AnyElement, Hsla, MouseButton, deferred};
use serde_json::{Value, json};

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn on(v: &Value) -> bool {
    v["on"] == true
}
/// A colour by what it means. The palette is used as published.
pub(super) fn tone(name: &str, th: &YeduTheme) -> Hsla {
    match name {
        "accent" => th.mauve,
        "blue" => th.sapphire,
        "lavender" => th.lavender,
        "yellow" => th.yellow,
        "green" => th.green,
        "red" => th.red,
        "teal" => th.teal,
        "peach" => th.peach,
        "muted" => th.muted,
        _ => th.text,
    }
}
/// The same meaning as text.
fn ink(name: &str, th: &YeduTheme) -> Hsla {
    match name {
        "accent" => th.mauve_ink,
        "blue" => th.blue_ink,
        "yellow" => th.yellow_ink,
        "green" => th.green_ink,
        "red" => th.red_ink,
        "teal" => th.teal_ink,
        "peach" => th.peach_ink,
        _ => tone(name, th),
    }
}
fn acts(v: &Value) -> bool {
    v["off"] != true
        && (v["patch"].is_object()
            || v["word"].as_str().is_some_and(|w| !w.is_empty())
            || v["open"].is_string()
            || v["action"].is_string()
            || v["send"].is_object()
            || v["menu"].is_array()
            || v["books"].is_array())
}
fn walk<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    if acts(v) {
        out.push(v);
        return;
    }
    match v {
        Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
        Value::Object(_) if v["key"].is_string() && v["value"].is_string() => out.push(v),
        Value::Object(o) => o
            .iter()
            .filter(|(k, _)| *k != "row" && *k != "go")
            .for_each(|(_, v)| walk(v, out)),
        _ => {}
    }
}
/// Items of a list on screen: all of them where it has its own column.
fn fits(l: &Value, long: bool) -> usize {
    l["short"]
        .as_u64()
        .filter(|_| !long)
        .map_or(usize::MAX, |n| n as usize)
}
/// Room for a third column, in unscaled units.
const THREE: f32 = 1420.;
/// The widest a page gets in this much room. It stands in the middle of the rest.
pub(super) fn limit(room: f32, th: &YeduTheme) -> gpui::Pixels {
    th.sz(if room >= THREE * th.ui_scale {
        1880.
    } else {
        1340.
    })
}
/// Everything the keyboard can reach, in reading order.
/// `long` when the list has its own column and shows all it has.
pub(super) fn stops(b: &Value, long: bool) -> Vec<&Value> {
    let mut out = vec![];
    for k in [
        "back",
        "period",
        "scope",
        "filters",
        "main",
        "form",
        "side",
        "milestone",
        "list",
        "links",
    ] {
        if k == "period" {
            for k in ["prev", "next"] {
                walk(&b["period"][k], &mut out)
            }
            if b["period"]["menu"].is_array() {
                out.push(&b["period"])
            }
        } else if k == "main" {
            for block in items(b, "main") {
                if long && block["narrow"] == true {
                    continue;
                }
                if matches!(text(block, "t"), "badges" | "covers") {
                    items(block, "items")
                        .iter()
                        .take(if long { 5 } else { 3 })
                        .for_each(|v| walk(v, &mut out));
                } else {
                    walk(block, &mut out);
                }
                walk(&block["go"], &mut out)
            }
        } else if k == "list" {
            let l = &b["list"];
            walk(&l["all"], &mut out);
            items(l, "items")
                .iter()
                .take(fits(l, long))
                .for_each(|v| walk(v, &mut out))
        } else {
            walk(&b[k], &mut out)
        }
    }
    out
}

pub(super) struct Page<'a> {
    pub p: &'a ProgressState,
    pub h: &'a Panel,
    pub app: &'a YeduApp,
    pub th: &'a YeduTheme,
    focus: Option<*const Value>,
    /// The choice of the open menu the keyboard is on.
    at: Option<usize>,
    next: std::cell::Cell<usize>,
    /// Charts grow with their column.
    grow: std::cell::Cell<f32>,
}
impl<'a> Page<'a> {
    pub fn new(app: &'a YeduApp, th: &'a YeduTheme) -> Self {
        let p = &app.progress;
        let h = &p.vocab;
        Self {
            p,
            h,
            app,
            th,
            focus: h.stop.and_then(|i| {
                stops(&h.data["board"], h.long.get())
                    .get(i)
                    .map(|v| *v as *const Value)
            }),
            at: (h.menu == KEYS).then_some(h.choice),
            next: Default::default(),
            grow: std::cell::Cell::new(1.),
        }
    }
    fn id(&self, what: &str) -> SharedString {
        self.next.set(self.next.get() + 1);
        format!("pb-{what}-{}", self.next.get()).into()
    }
    fn ring(&self, v: &Value) -> bool {
        self.focus.is_some_and(|f| std::ptr::eq(f, v))
    }
    fn stop_of(&self, v: &Value) -> Option<usize> {
        stops(&self.h.data["board"], self.h.long.get())
            .iter()
            .position(|s| std::ptr::eq(*s, v))
    }
    /// Gives an element its action, and the ring of the keyboard.
    fn press(&self, el: Stateful<Div>, b: &Value, cx: &mut Context<YeduApp>) -> Stateful<Div> {
        let th = self.th;
        let el = el.when(self.ring(b), |d| {
            d.border_1().border_color(th.lavender).rounded(px(8.))
        });
        if !acts(b) {
            return el;
        }
        let b = b.clone();
        el.cursor_pointer()
            .on_click(cx.listener(move |a, _, _, cx| {
                a.progress.vocab.menu.clear();
                activate(a, &b, cx)
            }))
    }
    /// A text link with a chevron.
    fn go(&self, b: &Value, cx: &mut Context<YeduApp>) -> AnyElement {
        if !acts(b) {
            return div().into_any_element();
        }
        let th = self.th;
        let el = div()
            .id(self.id("go"))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(4.))
            .py(px(3.))
            .rounded(px(6.))
            .whitespace_nowrap()
            .text_size(th.sz(15.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.mauve_ink)
            .hover(|s| s.bg(with_alpha(th.mauve, 0.1)))
            .child(text(b, "label").to_owned())
            .child(icon(Icon::Next, 13., false, th.mauve_ink));
        self.press(el, b, cx).into_any_element()
    }
    fn primary(&self, b: &Value, wide: bool, cx: &mut Context<YeduApp>) -> Stateful<Div> {
        let th = self.th;
        let off = !acts(b);
        let danger = b["danger"] == true;
        let fill = if danger { th.red } else { th.mauve };
        let el = div()
            .id(self.id("primary"))
            .h(th.sz(42.))
            .px(px(24.))
            .when(wide, |d| d.w_full())
            .rounded(px(9.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(th.sz(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(if off { th.surface1 } else { fill })
            .text_color(if off { th.muted } else { th.on_accent })
            .when(!off, |d| d.hover(move |s| s.bg(with_alpha(fill, 0.88))))
            .child(text(b, "label").to_owned());
        if b["menu"].is_array() {
            return div()
                .id(self.id("primary-menu"))
                .when(wide, |d| d.w_full())
                .child(self.opens(format!("primary-{}", text(b, "label")), b, el, false, cx));
        }
        self.press(el, b, cx)
    }
    fn outline(&self, b: &Value, cx: &mut Context<YeduApp>) -> Stateful<Div> {
        let th = self.th;
        let danger = b["danger"] == true;
        let c = if danger { th.red_ink } else { th.mauve_ink };
        let el = div()
            .id(self.id("outline"))
            .h(th.sz(42.))
            .px(px(30.))
            .rounded(px(9.))
            .border_1()
            .border_color(if danger { th.red } else { th.surface1 })
            .flex()
            .items_center()
            .justify_center()
            .text_size(th.sz(15.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(c)
            .hover(|s| s.bg(th.hover_fill))
            .child(text(b, "label").to_owned());
        self.press(el, b, cx)
    }
    /// One of a few choices.
    fn pill(&self, b: &Value, cx: &mut Context<YeduApp>) -> Stateful<Div> {
        let th = self.th;
        let on = on(b);
        let el = div()
            .id(self.id("pill"))
            .h(th.sz(34.))
            .px(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(if on {
                with_alpha(th.mauve, 0.0)
            } else {
                th.surface1
            })
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_size(th.sz(14.))
            .font_weight(FontWeight::MEDIUM)
            .when(on, |d| d.bg(mix(th.mauve, th.mantle, 0.2)))
            .text_color(if on { th.mauve_ink } else { th.subtext1 })
            .when(!on, |d| d.hover(|s| s.bg(th.hover_fill)))
            .child(text(b, "label").to_owned());
        self.press(el, b, cx)
    }
    /// A button that opens a list of choices. `key` names it while open.
    #[allow(clippy::too_many_arguments)]
    fn menu(
        &self,
        key: &str,
        v: &Value,
        lead: Option<Icon>,
        label: AnyElement,
        choices: Vec<Value>,
        wide: bool,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let th = self.th;
        let ring = self.ring(v);
        let open = self.h.menu == key || ring && self.h.menu == KEYS;
        if open {
            self.h.opened.set(self.stop_of(v))
        }
        let name = key.to_owned();
        let face = div()
            .id(SharedString::from(format!("pb-menu-{key}")))
            .h(th.sz(38.))
            .px(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(if ring || open {
                th.lavender
            } else {
                th.surface1
            })
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .whitespace_nowrap()
            .text_size(th.sz(15.))
            .hover(|s| s.bg(th.hover_fill))
            .when(wide, |d| d.w_full().h(th.sz(42.)).justify_between())
            .when(
                self.flat() && matches!(key, "language" | "period") && !ring && !open,
                |d| d.border_color(gpui::transparent_black()).px(px(6.)),
            )
            .when_some(lead, |d, i| d.child(icon(i, 16., false, th.subtext1)))
            .child(label)
            .child(icon(Icon::Expand, 13., false, th.subtext1))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |a, _, _, cx| {
                let m = &mut a.progress.vocab.menu;
                *m = if *m == name {
                    String::new()
                } else {
                    name.clone()
                };
                cx.notify()
            }));
        let mut holder = div().relative().when(wide, |d| d.w_full()).child(face);
        if open {
            let list = self
                .choices(key, choices, cx)
                .top(th.sz(if wide { 46. } else { 42. }))
                .when(wide, |d| d.left_0())
                .when(!wide, |d| d.right_0());
            holder = holder.child(deferred(list).with_priority(3))
        }
        holder
    }
    /// The open list of a menu.
    fn choices(&self, key: &str, choices: Vec<Value>, cx: &mut Context<YeduApp>) -> Stateful<Div> {
        let th = self.th;
        let mut list = popover_surface(th)
            .id(SharedString::from(format!("pb-list-{key}")))
            .absolute()
            .min_w(th.sz(190.))
            .max_h(th.sz(340.))
            .overflow_y_scroll()
            .occlude()
            .on_mouse_down_out(cx.listener(|a, _, _, cx| {
                a.progress.vocab.menu.clear();
                cx.notify()
            }));
        for (i, b) in choices.into_iter().enumerate() {
            let lead = on(&b).then_some(Icon::Confirm);
            // A long title does not stretch the list.
            let mut label = text(&b, "label").chars().take(56).collect::<String>();
            if label.len() < text(&b, "label").len() {
                label.push('…')
            }
            let el = menu_row(
                SharedString::from(format!("pb-{key}-{i}")),
                label,
                lead,
                None,
                th,
            )
            .when(self.at == Some(i), |d| d.bg(th.hover_fill))
            .when(b["danger"] == true, |d| d.text_color(th.red_ink));
            list = list.child(if b["off"] == true {
                el.opacity(0.75).cursor_default()
            } else {
                el.on_click(cx.listener(move |a, _, _, cx| {
                    if b["stay"] != true {
                        a.progress.vocab.menu.clear();
                    }
                    activate(a, &b, cx)
                }))
            })
        }
        list
    }
    /// An element that opens a list below or above itself.
    fn opens(
        &self,
        key: String,
        v: &Value,
        el: Stateful<Div>,
        up: bool,
        cx: &mut Context<YeduApp>,
    ) -> Div {
        let th = self.th;
        let ring = self.ring(v);
        let open = self.h.menu == key || ring && self.h.menu == KEYS;
        if open {
            self.h.opened.set(self.stop_of(v))
        }
        let name = key.clone();
        let el = el
            .cursor_pointer()
            .when(ring, |d| d.border_1().border_color(th.lavender))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |a, _, _, cx| {
                let m = &mut a.progress.vocab.menu;
                *m = if *m == name {
                    String::new()
                } else {
                    name.clone()
                };
                cx.notify()
            }));
        let holder = div().relative().child(el);
        if !open {
            return holder;
        }
        let list = self.choices(&key, items(v, "menu").to_vec(), cx).right_0();
        let list = if up {
            list.bottom_full()
        } else {
            list.top_full()
        };
        holder.child(deferred(list).with_priority(3))
    }
    fn flat(&self) -> bool {
        self.h.data["board"]["aside"] == "goal"
    }
    fn title_of(&self, id: &str) -> Option<&crate::store::BookRow> {
        self.app.store.books.iter().find(|b| b.id == id)
    }
    /// The books of a scope. A form collects several, a chip switches to one.
    pub fn books(&self, v: &Value) -> Vec<Value> {
        let key = text(v, "key");
        let many = v["many"] == true;
        let now = items(v, "books")
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        let choice = |label: &str, id: Value, on: bool| json!({"label":label,"on":on,"stay":many,"patch":{(key):id,"ov_at":null}});
        let mut v = vec![choice(
            "All books",
            if many { json!([]) } else { Value::Null },
            now.is_empty(),
        )];
        let mut books = self
            .app
            .store
            .books
            .iter()
            .filter(|b| {
                b.lang == self.p.lang && (b.last_read.is_some() || now.contains(&b.id.as_str()))
            })
            .collect::<Vec<_>>();
        books.sort_by_key(|b| std::cmp::Reverse(b.last_read));
        v.extend(books.into_iter().map(|b| {
            let on = now.contains(&b.id.as_str());
            let id = if many {
                let mut ids = now
                    .iter()
                    .copied()
                    .filter(|id| *id != b.id)
                    .collect::<Vec<_>>();
                if !on {
                    ids.push(&b.id)
                }
                json!(ids)
            } else {
                json!(b.id)
            };
            choice(&b.title, id, on)
        }));
        v
    }
    /// The title, when exactly one book is chosen.
    fn one_book(&self, v: &Value) -> Option<&str> {
        match items(v, "books") {
            [id] => Some(&self.title_of(id.as_str()?)?.title),
            _ => None,
        }
    }
    fn plain(&self, s: impl Into<SharedString>) -> AnyElement {
        div().child(s.into()).into_any_element()
    }
    fn header(&self, b: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let mut title = div().flex().items_center().gap(px(14.)).min_w_0();
        if acts(&b["back"]) {
            let el = div()
                .id(self.id("back"))
                .p(px(4.))
                .rounded(px(7.))
                .hover(|s| s.bg(th.hover_fill))
                .tooltip(tip("Back (Esc)", th.dark))
                .child(icon(Icon::Back, 20., false, th.subtext1));
            title = title.child(self.press(el, &b["back"], cx))
        }
        title = title.child(
            div()
                .text_size(th.sz(27.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text(b, "title").to_owned()),
        );
        let mut chips = div().flex().flex_wrap().items_center().gap(px(10.));
        if b["plain"].is_string() {
            chips = chips.child(
                div()
                    .text_size(th.sz(15.))
                    .text_color(th.muted)
                    .child(text(b, "plain").to_owned()),
            )
        } else {
            chips = chips.child(self.language(cx))
        }
        let period = &b["period"];
        if period.is_object() {
            let mut group = div().flex().items_center().gap(px(4.));
            for (k, i, say) in [
                ("prev", Icon::Previous, "Earlier (Page Up)"),
                ("next", Icon::Next, "Later (Page Down)"),
            ] {
                if k == "next" {
                    let label = div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(text(period, "label").to_owned())
                        .when(
                            !text(period, "sub").is_empty() && period["sub"] != period["label"],
                            |d| {
                                d.child(
                                    div()
                                        .text_color(th.muted)
                                        .child(text(period, "sub").to_owned()),
                                )
                            },
                        )
                        .into_any_element();
                    group = group.child(self.menu(
                        "period",
                        period,
                        (!self.flat() && period.get("prev").is_some()).then_some(Icon::Calendar),
                        label,
                        items(period, "menu").to_vec(),
                        false,
                        cx,
                    ))
                }
                if !period.as_object().is_some_and(|p| p.contains_key(k)) {
                    continue;
                }
                let there = acts(&period[k]);
                let el = div()
                    .id(self.id(k))
                    .p(px(6.))
                    .rounded(px(7.))
                    .when(there, |d| {
                        d.hover(|s| s.bg(th.hover_fill)).tooltip(tip(say, th.dark))
                    })
                    .child(icon(
                        i,
                        14.,
                        false,
                        if there { th.subtext1 } else { th.surface2 },
                    ));
                group = group.child(self.press(el, &period[k], cx))
            }
            chips = chips.child(group)
        }
        let scope = &b["scope"];
        if scope["key"].is_string() {
            let label = self.one_book(scope).map_or_else(
                || text(scope, "label").to_owned(),
                |t| t.chars().take(12).collect(),
            );
            chips = chips.child(self.menu(
                "scope",
                scope,
                None,
                self.plain(label),
                self.books(scope),
                false,
                cx,
            ))
        } else if scope["menu"].is_array() {
            chips = chips.child(self.menu(
                "scope",
                scope,
                None,
                self.plain(text(scope, "label").to_owned()),
                items(scope, "menu").to_vec(),
                false,
                cx,
            ))
        }
        let f = &b["filters"];
        if acts(f) {
            let el = div()
                .id(self.id("filters"))
                .h(th.sz(38.))
                .px(px(12.))
                .rounded(px(8.))
                .border_1()
                .border_color(if on(f) { th.mauve } else { th.surface1 })
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(th.sz(15.))
                .hover(|s| s.bg(th.hover_fill))
                .child(icon(Icon::Filter, 17., false, th.subtext1))
                .child(text(f, "label").to_owned());
            chips = if f["menu"].is_array() {
                chips.child(self.opens("filters".into(), f, el, false, cx))
            } else {
                chips.child(self.press(el, f, cx))
            }
        }
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(title)
            .child(chips)
    }
    pub fn language(&self, cx: &mut Context<YeduApp>) -> Div {
        let here = self.p.lang;
        let v = self
            .app
            .visible_languages(&[here])
            .into_iter()
            .map(|l| json!({"label":l.name(),"on":l==here,"lang":l.tag()}))
            .collect();
        self.menu(
            "language",
            &Value::Null,
            Some(Icon::Languages),
            self.plain(here.name()),
            v,
            false,
            cx,
        )
    }
    fn sheet(&self) -> Div {
        let th = self.th;
        div()
            .rounded(px(12.))
            .border_1()
            .border_color(th.surface0)
            .bg(th.mantle)
    }
    fn mini(&self, share: f64, color: Hsla, w: Option<f32>, h: f32) -> Div {
        let th = self.th;
        div()
            .map(|d| match w {
                Some(w) => d.w(px(w)),
                None => d.w_full(),
            })
            .h(px(h))
            .rounded_full()
            .overflow_hidden()
            .bg(th.surface1)
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(share.clamp(0., 1.) as f32))
                    .rounded_full()
                    .bg(color),
            )
    }
    fn bars(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let height = 100. * self.grow.get();
        let ticks = items(v, "ticks");
        let bars = items(v, "bars");
        let wide_ticks = ticks
            .iter()
            .map(|t| text(t, "label").chars().count())
            .max()
            .unwrap_or(0) as f32;
        let mut scale = div()
            .relative()
            .w(px((wide_ticks * 7.6 * th.ui_scale).max(28.0)))
            .h(px(height))
            .flex_none();
        let mut plot = div().relative().flex_1().min_w_0().h(px(height));
        for t in ticks {
            let y = height * (1. - t["at"].as_f64().unwrap_or(0.) as f32);
            scale = scale.child(
                div()
                    .absolute()
                    .right_0()
                    .top(px(y - 9.))
                    .whitespace_nowrap()
                    .text_size(th.sz(12.))
                    .text_color(th.muted)
                    .child(text(t, "label").to_owned()),
            );
            plot = plot.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(y))
                    .h(px(1.))
                    .bg(th.surface0),
            );
        }
        let few = bars.len() <= 12;
        let step = bars.len().div_ceil(12).max(1);
        let mut columns = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-14.))
            .bottom(px(-32.))
            .flex();
        for (i, b) in bars.iter().enumerate() {
            let chosen = on(b);
            let n = b["n"].as_f64().unwrap_or(0.) as f32;
            let state = text(b, "state");
            let color = if b["tone"].is_string() {
                tone(text(b, "tone"), th)
            } else if chosen {
                th.mauve
            } else {
                th.lavender
            };
            let tall = if state.is_empty() {
                (n * height).max(2.)
            } else {
                0.
            };
            let mut col = div()
                .id(self.id("bar"))
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .when(few, |d| d.mx(px(5.)))
                .rounded(px(8.))
                .when(chosen && few, |d| d.bg(mix(th.mauve, th.mantle, 0.16)))
                .when(!chosen && acts(b), |d| d.hover(|s| s.bg(th.hover_fill)))
                .tooltip(tip(text(b, "say").to_owned(), th.dark))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(32.))
                        .h(px(tall))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .h_full()
                                .when(few, |d| d.w(gpui::relative(0.66)).max_w(px(38.)))
                                .when(!few, |d| d.w(gpui::relative(0.7)))
                                .rounded_t(px(if few { 4. } else { 2. }))
                                .bg(color),
                        ),
                );
            if few {
                col = col.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(32. + tall + 3.))
                        .text_center()
                        .text_size(th.sz(13.))
                        .text_color(if state.is_empty() { th.text } else { th.muted })
                        .when(v["quiet"] != true || !state.is_empty() || n == 0., |d| {
                            d.child(text(b, "value").to_owned())
                        }),
                )
            }
            if i % step == (bars.len() - 1) % step {
                col = col.child(
                    div()
                        .absolute()
                        .left(px(-14.))
                        .right(px(-14.))
                        .bottom(px(3.))
                        .text_center()
                        .text_size(th.sz(13.))
                        .text_color(if chosen { th.mauve_ink } else { th.muted })
                        .child(text(b, "label").to_owned()),
                )
            }
            columns = columns.child(self.press(col, b, cx))
        }
        div()
            .flex()
            .flex_col()
            .when(v["unit"].is_string(), |d| {
                d.child(
                    div()
                        .mt(th.sz(-35.))
                        .mb(px(5.))
                        .text_right()
                        .text_size(th.sz(13.))
                        .text_color(th.muted)
                        .child(text(v, "unit").to_owned()),
                )
            })
            .child(
                div()
                    .pt(px(24.))
                    .pb(px(32.))
                    .flex()
                    .gap(px(16.))
                    .child(scale)
                    .child(plot.child(columns)),
            )
    }
    fn table(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let tall = if items(v, "rows").len() > 5 { 47. } else { 40. };
        let line = |cells: &[Value], color: Hsla| {
            let mut d = div()
                .flex()
                .items_center()
                .h(th.sz(tall))
                .px(px(6.))
                .text_size(th.sz(15.));
            for (i, c) in cells.iter().enumerate() {
                d = d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(i == 0, |d| d.flex_grow())
                        .when(i > 0, |d| d.text_right())
                        .text_color(color)
                        .child(c.as_str().unwrap_or_default().to_owned()),
                )
            }
            d
        };
        let mut body = div().mx(px(-6.)).flex().flex_col().child(
            line(items(v, "cols"), th.muted)
                .text_size(th.sz(13.5))
                .h(th.sz(40.)),
        );
        for r in items(v, "rows") {
            let on = on(r);
            let el = div()
                .id(self.id("row"))
                .border_t_1()
                .border_color(th.surface0)
                .when(on, |d| d.bg(mix(th.mauve, th.mantle, 0.2)).rounded(px(7.)))
                .when(!on && acts(r), |d| d.hover(|s| s.bg(th.hover_fill)))
                .child(
                    line(items(r, "cells"), if on { th.mauve_ink } else { th.text })
                        .when(on, |d| d.font_weight(FontWeight::MEDIUM)),
                );
            body = body.child(self.press(el, r, cx))
        }
        body
    }
    /// A list item: a cover, a badge or a tile, two lines, a value and its bar.
    fn item(&self, r: &Value, last: bool, wide: bool, cx: &mut Context<YeduApp>) -> AnyElement {
        let th = self.th;
        let raw_b = if acts(r) { r } else { &r["button"] };
        let mut b = raw_b;
        let mut title = text(r, "title").to_owned();
        let mut sub = text(r, "sub").to_owned();
        let mut literary = r["hanzi"] == true;
        // A report's list is plainer than the Overview's shelf.
        let plain = r["plain"] == true;
        let lead: Option<Div> = if let Some(id) = r["cover"].as_str() {
            let row = self.title_of(id);
            let removed = row.is_none() && !hanstat_stats::stats::is_comic(id);
            if removed && matches!(text(b, "action"), "open" | "book") {
                b = &Value::Null;
            }
            if title.is_empty() {
                let saved = text(r, "saved_title");
                title = match row {
                    Some(b) => b.title.clone(),
                    None if !saved.is_empty() => format!("{saved} (not in Library)"),
                    None => "Removed book".to_owned(),
                };
            }
            if sub.is_empty()
                && let Some(b) = row
            {
                sub = if b.finished || b.marked_read {
                    "Finished".into()
                } else if b.progress > 0. {
                    format!("{:.0}% read", b.progress * 100.)
                } else {
                    String::new()
                }
            }
            literary = !plain && has_east_asian(&title);
            let c = self.app.store.covers.get(id);
            Some(crate::components::book_cover(
                row.map_or(&title, |b| &b.title),
                c.map(|c| c.image.clone()),
                c.map_or(th.mauve, |c| c.aura),
                if plain { 40. } else { 48. },
                if plain { 60. } else { 72. },
                false,
                th,
            ))
        } else if let Some(e) = self.emblem(r, 54.) {
            Some(e.mx(px(-8.)).my(px(-6.)))
        } else if let Some(name) = r["glyph"].as_str() {
            Some(self.tile(name))
        } else if r["icon"].is_string() {
            let color = if r["tone"].is_string() {
                ink(text(r, "tone"), th)
            } else {
                th.subtext1
            };
            Some(
                div()
                    .size(px(38.))
                    .flex_none()
                    .rounded_full()
                    .bg(th.surface0)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::named(text(r, "icon")), 18., false, color)),
            )
        } else if r["mark"].is_string() {
            // Three or four characters stand in two lines.
            let many = text(r, "mark").chars().count();
            let mut face = div().flex().flex_col().items_center().line_height(px(18.));
            if many > 2 {
                let all = text(r, "mark").chars().collect::<Vec<_>>();
                for l in all.chunks(2) {
                    face = face.child(l.iter().collect::<String>())
                }
            } else {
                face = face.child(text(r, "mark").to_owned())
            }
            Some(
                div()
                    .size(px(42.))
                    .flex_none()
                    .rounded(px(8.))
                    .bg(th.surface0)
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(FONT_LITERARY)
                    .text_size(px(match many {
                        1 => 22.,
                        2 => 17.,
                        _ => 15.,
                    }))
                    .child(face),
            )
        } else {
            None
        };
        let color = ink(text(r, "tone"), th);
        let mut right = div().flex().flex_col().items_end().gap(px(8.)).flex_none();
        if r["value"].is_string() {
            right = right.child(
                div()
                    .text_size(th.sz(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if r["cover"].is_string() && !plain {
                        th.text
                    } else {
                        color
                    })
                    .child(text(r, "value").to_owned()),
            )
        }
        if let Some(n) = r["bar"].as_f64() {
            let w = match (r["cover"].is_string() && !plain, wide) {
                (true, true) => 198.,
                (true, false) => 110.,
                _ => 84.,
            };
            right = right.child(self.mini(n, tone(text(r, "tone"), th), Some(w), 6.))
        }
        let el = div()
            .id(self.id("item"))
            .flex()
            .items_center()
            .gap(px(17.))
            .py(px(13.))
            .when(!last, |d| d.border_b_1().border_color(th.surface0))
            .when(on(r), |d| {
                d.mx(px(-9.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .bg(mix(th.mauve, th.mantle, 0.1))
            })
            .when(acts(b), |d| d.hover(|s| s.bg(th.hover_fill)))
            .when_some(lead, |d, l| d.child(l))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .line_height(gpui::relative(1.35))
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .when(literary, |d| {
                                d.font_family(FONT_LITERARY).text_size(th.sz(20.))
                            })
                            .when(!literary, |d| {
                                d.text_size(th.sz(15.)).font_weight(FontWeight::MEDIUM)
                            })
                            .child(title),
                    )
                    .when(!sub.is_empty(), |d| {
                        d.child(div().text_size(th.sz(14.)).text_color(th.muted).child(sub))
                    }),
            )
            .child(right)
            .when(acts(b) || r["menu"].is_array(), |d| {
                d.child(icon(Icon::Next, 14., false, th.subtext1))
            });
        if r["menu"].is_array() {
            return self
                .opens(format!("item-{}", self.next.get()), r, el, false, cx)
                .into_any_element();
        }
        self.press(el, b, cx).into_any_element()
    }
    fn block(
        &self,
        i: usize,
        v: &Value,
        wide: bool,
        window: &mut Window,
        cx: &mut Context<YeduApp>,
    ) -> AnyElement {
        let th = self.th;
        let label = |s: &str| {
            div()
                .text_size(th.sz(14.))
                .text_color(th.muted)
                .child(s.to_owned())
        };
        match text(v, "t") {
            "head" => {
                let title = div()
                    .text_size(th.sz(if v["small"] == true { 18. } else { 21. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text(v, "title").to_owned());
                let mut left = div().flex().items_center().gap(px(10.));
                if v["icon"].is_string() {
                    left = left.child(icon(
                        Icon::named(text(v, "icon")),
                        25.,
                        false,
                        ink(text(v, "tone"), th),
                    ))
                }
                left = self.turns(v, left.child(title), cx);
                let mut d = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(left);
                if v["choice"].is_array() {
                    d = d.child(self.segments(items(v, "choice"), cx))
                }
                if v["sub"].is_string() {
                    d = div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(d)
                        .child(label(text(v, "sub")))
                }
                d.when(i > 0 && v["small"] != true, |d| d.pt(px(8.)))
                    .into_any_element()
            }
            "onward" => div()
                .flex()
                .justify_end()
                .child(self.go(&v["button"], cx))
                .into_any_element(),
            "top" => {
                let mut d = div().flex().flex_col().gap(px(5.));
                if v["title"].is_string() {
                    let mut line = div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .mb(px(4.))
                        .child(
                            div()
                                .text_size(th.sz(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(text(v, "title").to_owned()),
                        );
                    let c = items(v, "choice");
                    if !c.is_empty() {
                        line = line.child(self.segments(c, cx))
                    }
                    d = d.child(line)
                }
                let big = if v["title"].is_string() { 35. } else { 31. };
                let mut line = div().flex().items_center().gap(px(16.));
                if let Some(id) = v["cover"].as_str() {
                    let c = self.app.store.covers.get(id);
                    line = line.child(crate::components::book_cover(
                        self.title_of(id).map_or("", |b| &b.title),
                        c.map(|c| c.image.clone()),
                        c.map_or(th.mauve, |c| c.aura),
                        52.,
                        78.,
                        false,
                        th,
                    ))
                } else if let Some(e) = self.emblem(v, 80.) {
                    line = line.child(e)
                } else if v["icon"].is_string() {
                    line = line.child(
                        div()
                            .size(px(46.))
                            .rounded(px(10.))
                            .bg(th.surface0)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(
                                Icon::named(text(v, "icon")),
                                24.,
                                false,
                                ink(
                                    if v["tone"].is_string() {
                                        text(v, "tone")
                                    } else {
                                        "accent"
                                    },
                                    th,
                                ),
                            )),
                    )
                }
                let right = ink(text(v, "tone"), th);
                let beside = v["note"].is_string();
                let mut words = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .when(!beside, |d| d.justify_between())
                            .gap(px(if beside { 12. } else { 16. }))
                            .child({
                                let val = div()
                                    .text_size(th.sz(big))
                                    .line_height(th.sz(big * 1.25))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(v["hanzi"] == true, |d| {
                                        d.font_family(literary_font(text(v, "value")))
                                    })
                                    .mr(px(if beside { 24. } else { 0. }))
                                    .map(|d| match v.get("prev") {
                                        Some(_) => self.turns(
                                            v,
                                            d.flex()
                                                .items_center()
                                                .gap(px(10.))
                                                .child(text(v, "value").to_owned()),
                                            cx,
                                        ),
                                        None => d.child(text(v, "value").to_owned()),
                                    });
                                if acts(&v["tap"]) {
                                    let label = text(&v["tap"], "label");
                                    let val = val
                                        .id(self.id("top-val"))
                                        .px(px(6.))
                                        .mx(px(-6.))
                                        .rounded(px(8.))
                                        .hover(|s| s.bg(th.hover_fill))
                                        .when(!label.is_empty(), |d| {
                                            d.tooltip(tip(label.to_owned(), th.dark))
                                        });
                                    self.press(val, &v["tap"], cx).into_any_element()
                                } else {
                                    val.into_any_element()
                                }
                            })
                            .when(v["choice"].is_array() && !v["title"].is_string(), |d| {
                                d.child(self.segments(items(v, "choice"), cx))
                            })
                            .when(v["right"].is_string(), |d| {
                                d.child(
                                    div()
                                        .text_size(th.sz(15.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(right)
                                        .child(text(v, "right").to_owned()),
                                )
                            })
                            .when(beside, |d| {
                                d.child(
                                    div()
                                        .text_size(th.sz(14.))
                                        .text_color(th.muted)
                                        .child(text(v, "note").to_owned()),
                                )
                            })
                            .when(acts(&v["button"]), |d| d.child(self.word(&v["button"], cx)))
                            .when(acts(&v["badge"]), |d| {
                                let b = &v["badge"];
                                let el = div()
                                    .id(self.id("badge"))
                                    .p(px(5.))
                                    .rounded(px(7.))
                                    .hover(|s| s.bg(th.hover_fill))
                                    .tooltip(tip(text(b, "label").to_owned(), th.dark))
                                    .child(icon(
                                        Icon::named(text(b, "icon")),
                                        22.,
                                        b["on"] == true,
                                        th.mauve_ink,
                                    ));
                                d.child(div().flex_1()).child(self.press(el, b, cx))
                            }),
                    );
                if !text(v, "sub").is_empty() {
                    words = words.child(
                        div()
                            .text_size(th.sz(15.))
                            .text_color(th.muted)
                            .child(text(v, "sub").to_owned()),
                    )
                }
                d.child(line.child(words)).into_any_element()
            }
            "split" => {
                let parts = items(v, "parts");
                let mut d = div()
                    .flex()
                    .gap(px(1.))
                    .h(px(15.))
                    .w_full()
                    .rounded(px(3.))
                    .overflow_hidden()
                    .bg(th.surface0);
                for p in parts.iter().filter(|p| on(p)) {
                    let n = p["n"].as_f64().unwrap_or(0.) as f32;
                    if n > 0. {
                        let mut part = div()
                            .id(self.id("part"))
                            .h_full()
                            .min_w(px(2.))
                            .rounded(px(3.))
                            .bg(tone(text(p, "tone"), th))
                            .tooltip(tip(text(p, "say").to_owned(), th.dark));
                        part.style().flex_grow = Some(n);
                        part.style().flex_basis = Some(px(0.).into());
                        d = d.child(part)
                    }
                }
                d.into_any_element()
            }
            "keys" => {
                let mut d = div().flex().flex_col();
                for p in items(v, "parts") {
                    let shown = on(p);
                    let c = ink(text(p, "tone"), th);
                    let el = div()
                        .id(self.id("key"))
                        .h(th.sz(31.))
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .pl(px(2.))
                        .rounded(px(6.))
                        .text_size(th.sz(15.5))
                        .hover(|s| s.bg(th.hover_fill))
                        .tooltip(tip(
                            if shown {
                                "Hide from the chart. Totals stay."
                            } else {
                                "Show in the chart"
                            },
                            th.dark,
                        ))
                        .child(icon(
                            if shown { Icon::Complete } else { Icon::Pending },
                            17.,
                            false,
                            if shown { c } else { th.muted },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .when(!shown, |d| d.text_color(th.muted))
                                .child(text(p, "label").to_owned()),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if shown { c } else { th.muted })
                                .child(text(p, "value").to_owned()),
                        );
                    d = d.child(self.press(el, p, cx))
                }
                d.into_any_element()
            }
            "bars" => self.bars(v, cx).into_any_element(),
            "table" => self.table(v, cx).into_any_element(),
            "meter" => {
                let mut d = div().flex().gap(px(8.)).map(|d| {
                    if v["under"] == true {
                        d.flex_col_reverse()
                    } else {
                        d.flex_col()
                    }
                });
                if v["label"].is_string() || v["value"].is_string() {
                    d = d.child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(th.sz(15.))
                            .child(text(v, "label").to_owned())
                            .child(
                                div()
                                    .text_color(ink(text(v, "tone"), th))
                                    .child(text(v, "value").to_owned()),
                            ),
                    )
                }
                d.child(self.mini(
                    v["n"].as_f64().unwrap_or(0.),
                    tone(
                        if v["tone"].is_string() {
                            text(v, "tone")
                        } else {
                            "accent"
                        },
                        th,
                    ),
                    None,
                    9.,
                ))
                .into_any_element()
            }
            "meters" => {
                let mut d = div().flex().flex_col().gap(px(19.)).mt(px(7.));
                let mut all = items(v, "items");
                // A tall window has room for all of them.
                if let (Some(from), Some(few)) = (v["from"].as_u64(), v["few"].as_u64())
                    && self.grow.get() < 1.8
                {
                    all =
                        &all[(from as usize).min(all.len())..((from + few) as usize).min(all.len())]
                }
                for m in all {
                    let color = if m["tone"].is_string() {
                        text(m, "tone")
                    } else {
                        "accent"
                    };
                    let face = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(9.))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .gap(px(12.))
                                .text_size(th.sz(15.))
                                .line_height(gpui::relative(1.35))
                                .font_weight(FontWeight::MEDIUM)
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(10.))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .child(text(m, "label").to_owned()),
                                        )
                                        .when(m["note"].is_string(), |d| {
                                            d.child(
                                                div()
                                                    .flex_none()
                                                    .text_color(th.muted)
                                                    .font_weight(FontWeight::NORMAL)
                                                    .child(text(m, "note").to_owned()),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(ink(color, th))
                                        .child(text(m, "value").to_owned()),
                                ),
                        )
                        .child(match m["also"].as_f64() {
                            Some(also) => self.stacked(
                                m["n"].as_f64().unwrap_or(0.),
                                tone(color, th),
                                also,
                                th.yellow,
                            ),
                            None => {
                                self.mini(m["n"].as_f64().unwrap_or(0.), tone(color, th), None, 9.)
                            }
                        });
                    let el = div()
                        .id(self.id("meter"))
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .rounded(px(6.))
                        .when(acts(&m["button"]), |d| d.hover(|s| s.bg(th.hover_fill)))
                        .when(m["cover"].is_string(), |d| {
                            d.my(px(-6.)).child(self.cover(text(m, "cover"), 30.))
                        })
                        .child(face)
                        .when(m["say"].is_string(), |d| {
                            d.tooltip(tip(text(m, "say").to_owned(), th.dark))
                        });
                    d = d.child(self.press(el, &m["button"], cx))
                }
                d.into_any_element()
            }
            "lines" => self.lines(v, cx).into_any_element(),
            "legend" => self.legend(items(v, "items"), cx).into_any_element(),
            "flow" => self.flow(items(v, "items"), cx).into_any_element(),
            "cells" => self.cells(v, cx).into_any_element(),
            "heat" => self.heat(v, cx).into_any_element(),
            "month" => self.month(v, cx).into_any_element(),
            "funnel" => self.funnel(items(v, "rows"), cx).into_any_element(),
            "welcome" => {
                let star =
                    |size: f32, c: Hsla| div().absolute().child(icon(Icon::Rating, size, true, c));
                div()
                    .pt(px(44.))
                    .pb(px(50.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .relative()
                            .size(px(150.))
                            .rounded_full()
                            .bg(mix(th.mauve, th.mantle, 0.1))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .size(px(110.))
                                    .rounded_full()
                                    .bg(mix(th.mauve, th.mantle, 0.22))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(Icon::Reader, 66., false, th.mauve)),
                            )
                            .child(star(16., th.lavender).left(px(13.)).top(px(30.)))
                            .child(star(24., th.yellow).right(px(17.)).top(px(16.))),
                    )
                    .child(
                        div()
                            .mt(px(32.))
                            .text_size(th.sz(21.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text(v, "title").to_owned()),
                    )
                    .child(
                        div()
                            .mt(px(20.))
                            .max_w(th.sz(330.))
                            .text_center()
                            .text_size(th.sz(15.))
                            .text_color(th.muted)
                            .child(text(v, "text").to_owned()),
                    )
                    .child(div().mt(px(26.)).w(th.sz(236.)).child(self.primary(
                        &v["primary"],
                        true,
                        cx,
                    )))
                    .child(
                        self.press(
                            div()
                                .id(self.id("welcome-second"))
                                .mt(px(22.))
                                .px(px(12.))
                                .py(px(5.))
                                .rounded(px(7.))
                                .text_size(th.sz(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.mauve_ink)
                                .hover(|s| s.bg(th.hover_fill))
                                .child(text(&v["secondary"], "label").to_owned()),
                            &v["secondary"],
                            cx,
                        ),
                    )
                    .into_any_element()
            }
            "badges" => self.badges(items(v, "items"), cx).into_any_element(),
            "album" => self.album(v, cx).into_any_element(),
            "strip" => self.strip(v, cx).into_any_element(),
            "picture" => self.picture(v).into_any_element(),
            "stack" => {
                let mut d = div().flex().flex_col().gap(px(12.)).mt(px(14.));
                for b in items(v, "buttons") {
                    d = d.child(if b["primary"] == true {
                        self.primary(b, true, cx)
                    } else {
                        self.outline(b, cx).w_full()
                    })
                }
                d.into_any_element()
            }
            "tiles" => self.tiles(v, wide, cx).into_any_element(),
            "shelf" => self.shelf(v, cx).into_any_element(),
            "covers" => self.covers(v, wide, cx).into_any_element(),
            "shelves" => self.shelves(items(v, "items")).into_any_element(),
            "twin" => self.twin(items(v, "rows"), cx).into_any_element(),
            "dots" => {
                let mut d = div().flex().flex_col().mx(px(-6.)).mt(px(2.));
                for r in items(v, "rows") {
                    let on = on(r);
                    let mut week = div()
                        .flex()
                        .flex_1()
                        .justify_between()
                        .items_center()
                        .px(px(14.));
                    for day in items(r, "days") {
                        week = week.child(div().size(px(11.)).rounded_full().bg(if *day == true {
                            th.mauve
                        } else {
                            th.surface0
                        }))
                    }
                    let letters = !has_east_asian(text(r, "mark"));
                    let el = div()
                        .id(self.id("dots"))
                        .h(th.sz(42.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .when(on, |d| d.bg(mix(th.mauve, th.mantle, 0.2)))
                        .when(!on, |d| d.hover(|s| s.bg(th.hover_fill)))
                        .tooltip(tip(text(r, "say").to_owned(), th.dark))
                        .child(
                            div()
                                .w(th.sz(if letters { 132. } else { 64. }))
                                .flex_none()
                                .truncate()
                                .font_family(literary_font(text(r, "mark")))
                                .text_size(th.sz(if letters { 15. } else { 20. }))
                                .child(text(r, "mark").to_owned()),
                        )
                        .child(week)
                        .child(
                            div()
                                .w(th.sz(82.))
                                .flex_none()
                                .text_right()
                                .text_size(th.sz(14.))
                                .child(text(r, "value").to_owned()),
                        );
                    d = d.child(self.press(el, r, cx))
                }
                d.into_any_element()
            }
            "days" => {
                let mut d = div().flex().justify_between().gap(px(8.));
                for b in items(v, "days") {
                    let on = on(b);
                    let el = div()
                        .id(self.id("day"))
                        .h(th.sz(40.))
                        .flex_1()
                        .max_w(th.sz(62.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(th.sz(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .bg(if on { th.mauve } else { th.surface0 })
                        .text_color(if on { th.on_accent } else { th.muted })
                        .hover(move |s| {
                            s.bg(if on {
                                with_alpha(th.mauve, 0.88)
                            } else {
                                th.surface1
                            })
                        })
                        .tooltip(tip(text(b, "say").to_owned(), th.dark))
                        .child(text(b, "label").to_owned());
                    d = d.child(self.press(el, b, cx))
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when(!text(v, "label").is_empty(), |d| {
                        d.child(label(text(v, "label")))
                    })
                    .child(d)
                    .into_any_element()
            }
            "pair" => {
                let mut d = div().flex().gap(px(16.));
                for p in items(v, "items") {
                    d = d.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(label(text(p, "label")))
                            .child(
                                div()
                                    .text_size(th.sz(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink(text(p, "tone"), th))
                                    .child(text(p, "value").to_owned()),
                            ),
                    )
                }
                d.into_any_element()
            }
            "slider" => self.slider(v, cx).into_any_element(),
            "fold" => {
                let b = &v["button"];
                let el = div()
                    .id(self.id("fold"))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(6.))
                    .text_size(th.sz(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.mauve_ink)
                    .hover(|s| s.bg(th.hover_fill))
                    .child(text(v, "label").to_owned())
                    .child(icon(
                        if v["open"] == true {
                            Icon::Expand
                        } else {
                            Icon::Next
                        },
                        13.,
                        false,
                        th.mauve_ink,
                    ));
                div().flex().child(self.press(el, b, cx)).into_any_element()
            }
            "text" => {
                let mut d = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(th.sz(15.))
                    .text_color(th.muted);
                if v["title"].is_string() {
                    d = d.child(
                        div()
                            .text_color(th.text)
                            .font_weight(FontWeight::MEDIUM)
                            .child(text(v, "title").to_owned()),
                    )
                }
                for l in items(v, "lines") {
                    d = d.child(l.as_str().unwrap_or_default().to_owned())
                }
                d.into_any_element()
            }
            "rows" => {
                let rows = items(v, "rows");
                if v["chain"] == true {
                    let mut d = div().flex().flex_col();
                    if v["title"].is_string() {
                        d = d.child(
                            div()
                                .mb(px(2.))
                                .text_size(th.sz(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.subtext1)
                                .child(text(v, "title").to_owned()),
                        )
                    }
                    return d.child(self.chain(rows, wide, cx)).into_any_element();
                }
                let mut d = div().flex().flex_col();
                for (i, r) in rows.iter().enumerate() {
                    d = d.child(self.item(r, i + 1 == rows.len(), wide, cx))
                }
                d.into_any_element()
            }
            "facts" => self.facts(items(v, "facts"), cx).into_any_element(),
            "choice" => {
                let mut left = div().flex().flex_wrap().gap(px(7.));
                for b in items(v, "buttons") {
                    left = left.child(self.pill(b, cx))
                }
                let mut d = div()
                    .flex()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap(px(8.))
                    .child(left);
                if v["note"].is_string() {
                    d = d.child(label(text(v, "note")))
                }
                if v["menu"].is_object() {
                    let m = &v["menu"];
                    d = d.child(self.menu(
                        &format!("choice-{i}"),
                        m,
                        None,
                        self.plain(text(m, "label").to_owned()),
                        items(m, "menu").to_vec(),
                        false,
                        cx,
                    ))
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .when(v["label"].is_string(), |d| d.child(label(text(v, "label"))))
                    .child(d)
                    .into_any_element()
            }
            "fields" => {
                let mut d = div().flex().gap(px(14.));
                for f in items(v, "fields") {
                    let mut one = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(label(text(f, "label")));
                    if f["menu"].is_array() {
                        let face = div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(text(f, "value").to_owned())
                            .into_any_element();
                        one = one.child(self.menu(
                            &format!("field-{i}-{}", text(f, "label")),
                            f,
                            None,
                            face,
                            items(f, "menu").to_vec(),
                            true,
                            cx,
                        ))
                    }
                    if let Some(input) = self.h.inputs.get(text(f, "key")) {
                        one = one.child(
                            div()
                                .rounded(px(8.))
                                .when(self.ring(f), |d| d.border_1().border_color(th.lavender))
                                .child(input.update(cx, |f, cx| {
                                    f.render_with_theme(th, window, cx).into_any_element()
                                })),
                        )
                    }
                    d = d.child(one)
                }
                d.into_any_element()
            }
            "find" => {
                let mut d = div();
                if let Some(input) = self.h.inputs.get(text(v, "key")) {
                    d = d.child(input.update(cx, |f, cx| {
                        f.render_with_theme(th, window, cx).into_any_element()
                    }))
                }
                d.into_any_element()
            }
            "pick" => {
                let choices = if v["menu"].is_array() {
                    items(v, "menu").to_vec()
                } else {
                    self.books(v)
                };
                let shown = self
                    .one_book(v)
                    .map_or_else(|| text(v, "value").to_owned(), str::to_owned);
                let name = if v["key"].is_string() {
                    text(v, "key").to_owned()
                } else {
                    format!("pick-{i}")
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(text(v, "label")))
                    .child(
                        self.menu(
                            &name,
                            v,
                            None,
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(shown)
                                .into_any_element(),
                            choices,
                            true,
                            cx,
                        ),
                    )
                    .into_any_element()
            }
            "switch" => {
                let b = &v["button"];
                let el = toggle_switch(self.id("switch"), on(b), th);
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .py(px(8.))
                    .when(v["line"] == true, |d| {
                        d.pb(px(20.)).border_b_1().border_color(th.surface0)
                    })
                    .when(v["glyph"].is_string(), |d| {
                        d.child(self.tile(text(v, "glyph")))
                    })
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .text_size(th.sz(15.5))
                            .child(text(v, "label").to_owned())
                            .when(v["sub"].is_string(), |d| d.child(label(text(v, "sub")))),
                    )
                    .child(self.press(el, b, cx))
                    .into_any_element()
            }
            "result" if v["narrow"] == true && wide => div().into_any_element(),
            "note" | "result" => {
                let c = tone(
                    if v["tone"].is_string() {
                        text(v, "tone")
                    } else {
                        "accent"
                    },
                    th,
                );
                div()
                    .rounded(px(9.))
                    .p(px(15.))
                    .bg(mix(c, th.mantle, 0.13))
                    .flex()
                    .gap(px(12.))
                    .items_center()
                    .when(v["icon"].is_string(), |d| {
                        d.child(icon(Icon::named(text(v, "icon")), 20., false, c))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .text_size(th.sz(15.))
                            .when(v["title"].is_string(), |d| {
                                d.child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ink(
                                            if v["tone"].is_string() {
                                                text(v, "tone")
                                            } else {
                                                "accent"
                                            },
                                            th,
                                        ))
                                        .child(text(v, "title").to_owned()),
                                )
                            })
                            .child(text(v, "text").to_owned()),
                    )
                    .child(self.go(&v["button"], cx))
                    .into_any_element()
            }
            "foot" if v["narrow"] == true && wide => div().into_any_element(),
            "foot" => div()
                .when(v["bare"] != true, |d| {
                    d.pt(px(14.)).border_t_1().border_color(th.surface0)
                })
                .flex()
                .items_center()
                .gap(px(14.))
                .text_size(th.sz(15.))
                .when(v["icon"].is_string(), |d| {
                    d.child(icon(Icon::named(text(v, "icon")), 17., false, th.subtext1))
                })
                .when(!text(v, "title").is_empty(), |d| {
                    d.child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(text(v, "title").to_owned()),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(th.muted)
                        .child(text(v, "sub").to_owned()),
                )
                .when(v["choice"].is_array(), |d| {
                    d.child(self.segments(items(v, "choice"), cx))
                })
                .child(self.go(&v["button"], cx))
                .into_any_element(),
            "ends" if v["even"] == true => div()
                .flex()
                .gap(px(14.))
                .pb(px(14.))
                .child(self.outline(&v["cancel"], cx).flex_1())
                .child(self.primary(&v["go"], false, cx).flex_1())
                .into_any_element(),
            "ends" => {
                let mut d = div()
                    .pt(px(24.))
                    .mt(px(10.))
                    .border_t_1()
                    .border_color(th.surface0)
                    .flex()
                    .justify_between()
                    .gap(px(12.));
                if acts(&v["cancel"]) {
                    d = d.child(self.outline(&v["cancel"], cx))
                } else {
                    d = d.child(div())
                }
                d.child(self.primary(&v["go"], false, cx))
                    .into_any_element()
            }
            "buttons" => {
                let mut d = div().flex().flex_wrap().gap(px(10.));
                for b in items(v, "buttons") {
                    d = d.child(if b["primary"] == true {
                        self.primary(b, false, cx)
                    } else {
                        self.outline(b, cx)
                    })
                }
                d.into_any_element()
            }
            "row" => rows::draw(
                10_000 + i,
                &v["row"],
                self.p,
                &self.app.store.covers,
                th,
                window,
                cx,
            ),
            _ => div().into_any_element(),
        }
    }
    /// Earlier and later, beside the name of the period.
    fn turns(&self, v: &Value, mut d: Div, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        for (k, i, say) in [
            ("prev", Icon::Previous, "Earlier (Page Up)"),
            ("next", Icon::Next, "Later (Page Down)"),
        ] {
            if v.get(k).is_none() {
                continue;
            }
            let there = acts(&v[k]);
            let el = div()
                .id(self.id(k))
                .p(px(5.))
                .rounded(px(7.))
                .when(there, |d| {
                    d.hover(|s| s.bg(th.hover_fill)).tooltip(tip(say, th.dark))
                })
                .child(icon(
                    i,
                    14.,
                    false,
                    if there { th.subtext1 } else { th.surface2 },
                ));
            d = d.child(self.press(el, &v[k], cx))
        }
        d
    }
    fn tile(&self, name: &str) -> Div {
        div()
            .size(px(40.))
            .flex_none()
            .rounded(px(8.))
            .bg(self.th.surface0)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::named(name), 20., false, self.th.mauve_ink))
    }
    /// The drawing of an earned tier, in the chosen style.
    fn emblem(&self, v: &Value, size: f32) -> Option<Div> {
        let art = crate::emblems::emblem(
            self.app.store.settings.emblem_style,
            v["emblem"].as_str()?,
            size,
        )?;
        Some(
            div()
                .size(px(size))
                .flex_none()
                .child(gpui::img(art).size_full()),
        )
    }
    /// Earned tiers in a row.
    fn badges(&self, v: &[Value], cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let wide = self.grow.get() > 1.3;
        let mut d = div().flex().justify_around().gap(px(8.)).mt(px(6.));
        for r in v.iter().take(if wide { 5 } else { 3 }) {
            let el = div()
                .id(self.id("award"))
                .flex_1()
                .min_w_0()
                .max_w(th.sz(190.))
                .py(px(7.))
                .rounded(px(9.))
                .flex()
                .flex_col()
                .items_center()
                .hover(|s| s.bg(th.hover_fill))
                .tooltip(tip(text(r, "say").to_owned(), th.dark))
                .children(self.emblem(r, if wide { 136. } else { 108. }))
                .child(
                    div()
                        .mt(px(6.))
                        .max_w_full()
                        .truncate()
                        .text_size(th.sz(14.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(text(r, "label").to_owned()),
                )
                .child(
                    div()
                        .text_size(th.sz(13.))
                        .text_color(ink(text(r, "tone"), th))
                        .child(text(r, "sub").to_owned()),
                );
            d = d.child(self.press(el, r, cx))
        }
        d
    }
    /// Covers of a period and what it came to.
    fn album(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let grow = self.grow.get();
        let ids = items(v, "covers");
        let w = 74. * grow.min(1.5);
        let mut covers = div()
            .id(self.id("album"))
            .flex()
            .gap(px(12.))
            .rounded(px(8.));
        for id in ids.iter().take(if grow > 1.3 { 5 } else { 3 }) {
            covers = covers.child(self.cover(id.as_str().unwrap_or_default(), w))
        }
        let mut lines = div().flex().flex_col().gap(px(11.)).pt(px(4.));
        for (i, l) in items(v, "lines").iter().enumerate() {
            lines = lines.child(
                div()
                    .text_size(th.sz(if i == 0 { 16. } else { 15. }))
                    .when(i == 0, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(i > 0, |d| d.text_color(th.subtext1))
                    .child(l.as_str().unwrap_or_default().to_owned()),
            )
        }
        let mut d = div().flex().flex_wrap().gap(px(28.)).my(px(6.));
        if !ids.is_empty() {
            d = d.child(
                self.press(
                    covers
                        .hover(|s| s.opacity(0.9))
                        .tooltip(tip("Show all books", th.dark)),
                    &v["button"],
                    cx,
                ),
            )
        }
        d.child(lines)
    }
    /// The days of a month in one line.
    fn strip(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let mut line = div().flex().gap(px(3.));
        for r in items(v, "items") {
            let el = div()
                .id(self.id("day"))
                .flex_1()
                .h(px(18. * self.grow.get().min(1.8)))
                .rounded(px(3.))
                .bg(th.heatmap_cell(r["n"].as_u64().unwrap_or(0) as u8))
                .when(acts(r), |d| {
                    d.hover(|s| s.opacity(0.75))
                        .tooltip(tip(text(r, "say").to_owned(), th.dark))
                });
            line = line.child(self.press(el, r, cx))
        }
        div().flex().flex_col().gap(px(7.)).child(line).child(
            div()
                .flex()
                .justify_between()
                .text_size(th.sz(12.5))
                .text_color(th.muted)
                .child(text(v, "from").to_owned())
                .child(text(v, "to").to_owned()),
        )
    }
    /// The picture exactly as it will be saved.
    fn picture(&self, v: &Value) -> Div {
        let th = self.th;
        let tall = 525. * self.grow.get().min(1.5);
        let mut frame = div()
            .w(px(tall * 0.8))
            .h(px(tall))
            .rounded(px(9.))
            .overflow_hidden()
            .border_1()
            .border_color(th.surface1)
            .bg(th.mantle);
        if let Some(p) = &self.h.picture {
            frame = frame.child(gpui::img(p.view.clone()).size_full())
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(20.))
            .child(frame)
            .child(
                div()
                    .text_size(th.sz(14.))
                    .text_color(th.muted)
                    .child(text(v, "caption").to_owned()),
            )
    }
    /// What the colours of a chart mean.
    fn legend(&self, v: &[Value], cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let mut d = div()
            .flex()
            .flex_wrap()
            .gap_x(px(14.))
            .gap_y(px(8.))
            .text_size(th.sz(14.))
            .text_color(th.muted);
        for i in v {
            let color = if i["tone"] == "none" {
                th.surface1
            } else {
                tone(text(i, "tone"), th)
            };
            let el = div()
                .id(self.id("legend"))
                .flex_1()
                .min_w(th.sz(96.))
                .flex()
                .items_center()
                .gap(px(9.))
                .rounded(px(6.))
                .when(acts(&i["button"]), |d| d.hover(|s| s.bg(th.hover_fill)))
                .when(i["on"] == true, |d| d.text_color(th.text))
                .child(div().size(px(9.)).flex_none().rounded_full().bg(color))
                .child(text(i, "label").to_owned());
            d = d.child(self.press(el, &i["button"], cx))
        }
        d
    }
    fn cover(&self, id: &str, w: f32) -> Div {
        let c = self.app.store.covers.get(id);
        crate::components::book_cover(
            self.title_of(id).map_or("", |b| &b.title),
            c.map(|c| c.image.clone()),
            c.map_or(self.th.mauve, |c| c.aura),
            w,
            w * 1.5,
            false,
            self.th,
        )
    }
    /// The first covers of many, and how many more there are.
    fn shelf(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let ids = items(v, "covers");
        let count = v["count"].as_u64().unwrap_or(0) as usize;
        let grow = self.grow.get().min(1.6);
        let many = ids.len().min(if self.grow.get() > 1.3 { 6 } else { 3 });
        let mut d = div().flex().gap(px(12.));
        for id in &ids[..many] {
            d = d.child(self.cover(id.as_str().unwrap_or_default(), 60. * grow))
        }
        if count > many {
            let el = div()
                .id(self.id("rest"))
                .w(px(60. * grow))
                .h(px(90. * grow))
                .rounded(px(6.))
                .bg(th.surface0)
                .hover(|s| s.bg(th.surface1))
                .flex()
                .items_center()
                .justify_center()
                .text_size(th.sz(16.))
                .font_weight(FontWeight::MEDIUM)
                .child(format!("+{}", count - many));
            d = d.child(self.press(el, &v["button"], cx))
        }
        d
    }
    /// Books to choose from, each with its value.
    fn covers(&self, v: &Value, wide: bool, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let grow = self.grow.get().min(1.6);
        let mut d = div().flex().justify_around().gap(px(8.)).mt(px(4.));
        for r in items(v, "items")
            .iter()
            .take(if self.grow.get() > 1.3 && wide { 5 } else { 3 })
        {
            let el = div()
                .id(self.id("cover"))
                .flex_1()
                .min_w_0()
                .max_w(th.sz(170.))
                .py(px(8.))
                .rounded(px(9.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(5.))
                .when(on(r), |d| d.bg(mix(th.mauve, th.mantle, 0.14)))
                .hover(|s| s.bg(th.hover_fill))
                .tooltip(tip(
                    format!("{} · {}", text(r, "title"), text(r, "value")),
                    th.dark,
                ))
                .child(self.cover(text(r, "cover"), 80. * grow))
                .child(
                    div()
                        .mt(px(4.))
                        .max_w_full()
                        .px(px(6.))
                        .truncate()
                        .text_size(th.sz(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(text(r, "title").to_owned()),
                )
                .child(
                    div()
                        .text_size(th.sz(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink(text(r, "tone"), th))
                        .child(text(r, "value").to_owned()),
                );
            d = d.child(self.press(el, r, cx))
        }
        d
    }
    /// Two orders of the same books beside each other.
    fn shelves(&self, v: &[Value]) -> Div {
        let th = self.th;
        let grow = self.grow.get().min(1.4);
        let mut d = div().flex().gap(px(26.));
        for s in v {
            let mut row = div().flex().gap(px(9.));
            for id in items(s, "covers").iter().take(3) {
                row = row.child(self.cover(id.as_str().unwrap_or_default(), 60. * grow))
            }
            d = d.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .text_size(th.sz(14.5))
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        div()
                            .text_color(ink(text(s, "tone"), th))
                            .child(text(s, "label").to_owned()),
                    )
                    .child(row)
                    .child(
                        div()
                            .text_color(ink(text(s, "note_tone"), th))
                            .child(text(s, "note").to_owned()),
                    ),
            )
        }
        d
    }
    /// A share, and a second one that follows it.
    fn stacked(&self, n: f64, c: Hsla, also: f64, c2: Hsla) -> Div {
        let part = |n: f64, c: Hsla| {
            div()
                .h_full()
                .w(gpui::relative(n.clamp(0., 1.) as f32))
                .bg(c)
        };
        div()
            .w_full()
            .h(px(9.))
            .rounded_full()
            .overflow_hidden()
            .bg(self.th.surface1)
            .flex()
            .child(part(n, c))
            .child(part(also, c2))
    }
    /// What came and went around one line.
    fn flow(&self, v: &[Value], cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let room = 28. * self.grow.get().min(2.);
        let mut d = div().relative().flex().child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(room))
                .h(px(1.))
                .bg(th.surface1),
        );
        for i in v {
            let n = i["n"].as_f64().unwrap_or(0.) as f32;
            let tall = if n == 0. {
                0.
            } else {
                (n.abs() * room).max(3.)
            };
            let el = div()
                .id(self.id("flow"))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .rounded(px(7.))
                .when(acts(&i["button"]), |d| d.hover(|s| s.bg(th.hover_fill)))
                .child(
                    div().relative().h(px(room + 11.)).w(px(32.)).child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(if n > 0. { room - tall } else { room + 1. }))
                            .h(px(tall))
                            .rounded(px(3.))
                            .bg(tone(text(i, "tone"), th)),
                    ),
                )
                .child(
                    div()
                        .mt(px(7.))
                        .text_size(th.sz(13.5))
                        .text_color(th.muted)
                        .child(text(i, "label").to_owned()),
                )
                .child(
                    div()
                        .text_size(th.sz(14.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink(text(i, "tone"), th))
                        .child(text(i, "value").to_owned()),
                );
            d = d.child(self.press(el, &i["button"], cx))
        }
        d
    }
    /// A table of shares, each cell as strong as its share.
    fn cells(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let name = |s: &str| {
            div()
                .w(th.sz(118.))
                .flex_none()
                .text_center()
                .text_size(th.sz(15.))
                .child(s.to_owned())
        };
        let mut head = div().flex().gap(px(5.)).text_color(th.muted);
        for (i, c) in items(v, "cols").iter().enumerate() {
            let s = c.as_str().unwrap_or_default();
            head = head.child(if i == 0 {
                name(s).text_size(th.sz(14.))
            } else {
                div()
                    .flex_1()
                    .text_center()
                    .text_size(th.sz(14.))
                    .child(s.to_owned())
            })
        }
        let mut d = div().flex().flex_col().gap(px(5.)).child(head.mb(px(4.)));
        let tall = 37. * (1. + (self.grow.get() - 1.) * 0.25);
        for r in items(v, "rows") {
            let mut line = div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(name(text(r, "label")));
            for c in items(r, "cells") {
                let n = c["n"].as_f64();
                let on = on(c);
                let el = div()
                    .id(self.id("cell"))
                    .flex_1()
                    .h(th.sz(tall))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(if on {
                        th.lavender
                    } else {
                        gpui::transparent_black()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(th.sz(15.))
                    .bg(n.map_or(mix(th.surface0, th.mantle, 0.7), |n| {
                        mix(
                            th.mauve,
                            th.surface0,
                            (0.08 + 0.42 * n.clamp(0., 1.).powi(2)) as f32,
                        )
                    }))
                    .text_color(if n.is_some() { th.text } else { th.muted })
                    .when(acts(c), |d| d.hover(|s| s.border_color(th.surface2)))
                    .tooltip(tip(text(c, "say").to_owned(), th.dark))
                    .child(text(c, "text").to_owned());
                line = line.child(self.press(el, c, cx))
            }
            d = d.child(line)
        }
        d
    }
    /// One square a day, a column a week.
    fn heat(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let cols = items(v, "cols");
        let named = v["days"] == true;
        let grow = 1. + (self.grow.get() - 1.) * 0.5;
        let tall = px(if v["big"] == true { 9. } else { 7.5 } * grow);
        let gap = px(if v["big"] == true { 4. } else { 2. });
        let small = |s: &str| {
            div()
                .text_size(th.sz(12.))
                .text_color(th.muted)
                .whitespace_nowrap()
                .child(s.to_owned())
        };
        let mut d = div().flex().flex_col().gap(px(10.)).mt(px(4.));
        if v["title"].is_string() {
            d = d.child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(th.sz(14.))
                    .child(text(v, "title").to_owned())
                    .child(
                        div()
                            .text_color(th.muted)
                            .child(text(v, "right").to_owned()),
                    ),
            )
        }
        if let Some(months) = v["months"].as_array() {
            let mut line = div()
                .relative()
                .h(th.sz(17.))
                .ml(px(if named { 22. } else { 0. }));
            // Every other name, so they stay apart in a narrow card.
            for m in months
                .iter()
                .step_by(if self.grow.get() > 1.5 { 1 } else { 2 })
            {
                let at = m[0].as_f64().unwrap_or(0.) as f32 / cols.len().max(1) as f32;
                line = line.child(
                    small(m[1].as_str().unwrap_or_default())
                        .absolute()
                        .left(gpui::relative(at)),
                )
            }
            d = d.child(line)
        }
        let mut grid = div().flex().gap(gap);
        if named {
            let ws = v["week_start"]
                .as_u64()
                .map(|n| (n as usize).min(6))
                .unwrap_or(0);
            let initials = ["M", "T", "W", "T", "F", "S", "S"];
            let mut names = div()
                .w(px(22. - f32::from(gap)))
                .flex_none()
                .flex()
                .flex_col()
                .gap(gap);
            for row_i in 0..7 {
                let lbl = if row_i % 2 == 0 {
                    initials[(ws + row_i) % 7]
                } else {
                    ""
                };
                names = names.child(div().h(tall).flex().items_center().child(small(lbl)))
            }
            grid = grid.child(names)
        }
        for c in cols {
            let mut col = div().flex_1().min_w_0().flex().flex_col().gap(gap);
            for day in c.as_array().into_iter().flatten() {
                if day.is_null() {
                    col = col.child(div().h(tall));
                    continue;
                }
                let on = on(day);
                let el = div()
                    .id(self.id("day"))
                    .h(tall)
                    .rounded(px(2.))
                    .map(|d| match day["n"].as_u64() {
                        Some(n) => d.bg(th.heatmap_cell(n as u8)),
                        // Not recorded is not zero.
                        None => d.border_1().border_color(th.surface0),
                    })
                    .when(on, |d| d.border_1().border_color(th.text))
                    .hover(|s| s.opacity(0.75))
                    .tooltip(tip(text(day, "say").to_owned(), th.dark));
                col = col.child(self.press(el, day, cx))
            }
            grid = grid.child(col)
        }
        d = d.child(grid);
        let cell = |i: u8| div().size(px(10.)).rounded(px(2.)).bg(th.heatmap_cell(i));
        if let [a, z] = items(v, "ends") {
            let mut line = div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(small(a.as_str().unwrap_or_default()).mr(px(5.)));
            for i in 0..5 {
                line = line.child(cell(i))
            }
            d = d.child(line.child(small(z.as_str().unwrap_or_default()).ml(px(5.))))
        }
        if let Some(all) = v["scale"].as_array() {
            let mut line = div().flex().justify_between().gap(px(8.)).mt(px(2.));
            for (i, s) in all.iter().enumerate() {
                line = line.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(cell(i as u8))
                        .child(small(s.as_str().unwrap_or_default())),
                )
            }
            d = d.child(line)
        }
        d
    }
    /// A month as people hang it on a wall. A ring marks a day that met its goal.
    fn month(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let tall = th.sz(30. * (1. + (self.grow.get() - 1.) * 0.45));
        let ws = v["week_start"]
            .as_u64()
            .map(|n| (n as usize).min(6))
            .unwrap_or(0);
        let wd_names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let mut head = div().flex().gap(px(6.));
        for i in 0..7 {
            head = head.child(
                div()
                    .flex_1()
                    .text_center()
                    .text_size(th.sz(12.5))
                    .text_color(th.muted)
                    .child(wd_names[(ws + i) % 7]),
            )
        }
        let mut d = div().flex().flex_col().gap(px(5.)).child(head);
        for week in items(v, "items").chunks(7) {
            let mut line = div().flex().gap(px(6.));
            for day in week {
                if day["label"].is_null() {
                    line = line.child(div().flex_1().h(tall));
                    continue;
                }
                let n = day["n"].as_u64();
                let on = on(day);
                let el = div()
                    .id(self.id("day"))
                    .flex_1()
                    .h(tall)
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if on {
                        th.text
                    } else if n.is_none() && day["patch"].is_object() {
                        th.surface0
                    } else {
                        gpui::transparent_black()
                    })
                    .when_some(n, |d, n| d.bg(th.heatmap_cell(n as u8)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(acts(day), |d| d.hover(|s| s.opacity(0.8)))
                    .tooltip(tip(text(day, "say").to_owned(), th.dark))
                    .child(
                        div()
                            .size(th.sz(24.))
                            .rounded_full()
                            .border_1()
                            .border_color(if day["ring"] == true {
                                if n >= Some(4) { th.crust } else { th.lavender }
                            } else {
                                gpui::transparent_black()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(th.sz(13.5))
                            .text_color(if n >= Some(3) {
                                th.crust
                            } else if day["patch"].is_object() {
                                th.text
                            } else {
                                th.muted
                            })
                            .when(day["now"] == true, |d| d.font_weight(FontWeight::BOLD))
                            .child(text(day, "label").to_owned()),
                    );
                line = line.child(self.press(el, day, cx))
            }
            for _ in week.len()..7 {
                line = line.child(div().flex_1())
            }
            d = d.child(line)
        }
        if v["note"].is_string() {
            d = d.child(
                div()
                    .mt(px(3.))
                    .text_size(th.sz(12.5))
                    .text_color(th.muted)
                    .child(text(v, "note").to_owned()),
            )
        }
        d
    }
    /// Stages that fewer and fewer reach.
    fn funnel(&self, v: &[Value], cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let grow = self.grow.get().min(1.9);
        let mut d = div().flex().flex_col().gap(px(3. * grow)).mt(px(4.));
        for r in v {
            let n = r["n"].as_f64().unwrap_or(0.).clamp(0., 1.) as f32;
            let el = div()
                .id(self.id("stage"))
                .flex()
                .items_center()
                .gap(px(10.))
                .py(px(3.))
                .rounded(px(5.))
                .text_size(th.sz(14.))
                .when(acts(&r["button"]), |d| d.hover(|s| s.bg(th.hover_fill)))
                .tooltip(tip(text(r, "say").to_owned(), th.dark))
                .child(
                    div()
                        .w(th.sz(88.))
                        .flex_none()
                        .child(text(r, "label").to_owned()),
                )
                .child(
                    div().flex_1().h(px(17. * grow)).child(
                        div()
                            .h_full()
                            .w(gpui::relative(n))
                            .min_w(px(if n > 0. { 3. } else { 0. }))
                            .rounded(px(3.))
                            .bg(tone(text(r, "tone"), th)),
                    ),
                )
                .child(
                    div()
                        .w(th.sz(48.))
                        .flex_none()
                        .text_right()
                        .font_weight(FontWeight::MEDIUM)
                        .child(text(r, "value").to_owned()),
                );
            d = d.child(self.press(el, &r["button"], cx))
        }
        d
    }
    /// One tile per character, tinted by what it rests on.
    fn tiles(&self, v: &Value, wide: bool, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let across = if wide { 12 } else { 8 };
        let lines = 4 + ((self.grow.get() - 1.) * 2.) as usize;
        let all = items(v, "items");
        let mut d = div().flex().flex_col().gap(px(6.));
        for row in all[..all.len().min(across * lines)].chunks(across) {
            let mut line = div().flex().gap(px(6.));
            for t in row {
                let on = on(t);
                let el = div()
                    .id(self.id("tile"))
                    .flex_1()
                    .h(th.sz(37.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(if on {
                        th.lavender
                    } else {
                        gpui::transparent_black()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(FONT_LITERARY)
                    .text_size(th.sz(21.))
                    .bg(match text(t, "tone") {
                        "" => mix(th.surface0, th.mantle, 0.7),
                        name => mix(tone(name, th), th.surface0, 0.16),
                    })
                    .text_color(if text(t, "tone").is_empty() {
                        th.muted
                    } else {
                        th.text
                    })
                    .hover(|s| s.border_color(th.surface2))
                    .tooltip(tip(text(t, "say").to_owned(), th.dark))
                    .child(text(t, "mark").to_owned());
                line = line.child(self.press(el, t, cx))
            }
            for _ in row.len()..across {
                line = line.child(div().flex_1())
            }
            d = d.child(line)
        }
        d
    }
    /// Two shares of the same row, one above the other.
    fn twin(&self, v: &[Value], cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let mut d = div()
            .flex()
            .flex_col()
            .gap(px(6. * self.grow.get().min(2.5)))
            .mx(px(-8.));
        for r in v {
            let on = on(r);
            let mut bars = div().flex_1().flex().flex_col().gap(px(3.));
            for b in items(r, "bars") {
                let name = text(b, "tone");
                bars = bars.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(div().flex_1().child(self.mini(
                            b["n"].as_f64().unwrap_or(0.),
                            tone(name, th),
                            None,
                            7.,
                        )))
                        .child(
                            div()
                                .w(th.sz(42.))
                                .flex_none()
                                .text_right()
                                .text_size(th.sz(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink(name, th))
                                .child(text(b, "value").to_owned()),
                        ),
                )
            }
            let el = div()
                .id(self.id("twin"))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .gap(px(12.))
                .when(on, |d| d.bg(mix(th.mauve, th.mantle, 0.12)))
                .when(!on && acts(r), |d| d.hover(|s| s.bg(th.hover_fill)))
                .tooltip(tip(text(r, "say").to_owned(), th.dark))
                .child(
                    div()
                        .w(th.sz(98.))
                        .flex_none()
                        .text_size(th.sz(14.5))
                        .child(text(r, "label").to_owned()),
                )
                .child(bars);
            d = d.child(self.press(el, r, cx))
        }
        d
    }
    /// A short text button, such as "+ New goal".
    fn word(&self, b: &Value, cx: &mut Context<YeduApp>) -> Stateful<Div> {
        let th = self.th;
        let el = div()
            .id(self.id("word"))
            .text_size(th.sz(15.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.mauve_ink)
            .rounded(px(6.))
            .hover(|s| s.bg(with_alpha(th.mauve, 0.1)))
            .child(text(b, "label").to_owned());
        self.press(el, b, cx)
    }
    /// Items on one line of time.
    fn chain(&self, rows: &[Value], wide: bool, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let mut d = div().relative().flex().flex_col().child(
            div()
                .absolute()
                .left(px(18.5))
                .top(px(40.))
                .bottom(px(40.))
                .w(px(1.))
                .bg(th.surface1),
        );
        for r in rows {
            d = d.child(self.item(r, true, wide, cx))
        }
        d
    }
    /// A value chosen by hand: click, drag, or the arrow keys.
    fn slider(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let n = |k: &str| v[k].as_f64().unwrap_or(0.) as f32;
        let (lo, hi, at) = (n("min"), n("max"), n("at"));
        let share = ((at - lo) / (hi - lo).max(1.)).clamp(0., 1.);
        let area = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
        let seen = area.clone();
        let key = text(v, "key").to_owned();
        // The end of the track can mean something of its own, such as no limit.
        let end = v["last"].as_str().map(str::to_owned);
        let set = std::rc::Rc::new(
            move |x: gpui::Pixels, app: &mut YeduApp, cx: &mut Context<YeduApp>| {
                let b = area.get();
                let share =
                    (f32::from(x - b.origin.x) / f32::from(b.size.width).max(1.)).clamp(0., 1.);
                let to = (lo + share * (hi - lo)).round();
                let to = end
                    .clone()
                    .filter(|_| to >= hi)
                    .unwrap_or_else(|| to.to_string());
                super::vocabulary::adjust(app, &key, to, cx)
            },
        );
        let drag = set.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(th.sz(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(text(v, "label").to_owned())
                    .child(
                        div()
                            .text_color(th.mauve_ink)
                            .child(text(v, "value").to_owned()),
                    ),
            )
            .child(
                div()
                    .id(self.id("slider"))
                    .relative()
                    .h(px(22.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(self.ring(v), |d| d.border_1().border_color(th.lavender))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |a, e: &gpui::MouseDownEvent, _, cx| {
                            set(e.position.x, a, cx)
                        }),
                    )
                    .on_mouse_move(cx.listener(move |a, e: &gpui::MouseMoveEvent, _, cx| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            drag(e.position.x, a, cx)
                        }
                    }))
                    .child(
                        gpui::canvas(move |b, _, _| seen.set(b), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(8.))
                            .h(px(5.))
                            .rounded_full()
                            .bg(th.surface1),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .w(gpui::relative(share))
                            .top(px(8.))
                            .h(px(5.))
                            .rounded_full()
                            .bg(th.mauve),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right(px(14.))
                            .top(px(3.5))
                            .h(px(14.))
                            .child(
                                div()
                                    .absolute()
                                    .left(gpui::relative(share))
                                    .size(px(14.))
                                    .rounded_full()
                                    .bg(th.mauve),
                            ),
                    ),
            )
    }
    /// Lines over time, each ending in a ring, with the day under the pointer.
    fn lines(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let series = items(v, "series");
        if series.is_empty() {
            return div()
                .py(px(26.))
                .text_size(th.sz(15.))
                .text_color(th.muted)
                .child(text(v, "empty").to_owned());
        }
        let height = v["high"].as_f64().map_or(90., |n| n as f32) * self.grow.get();
        let wide_ticks = items(v, "ticks")
            .iter()
            .map(|t| text(t, "label").chars().count())
            .max()
            .unwrap_or(0) as f32;
        let mut scale = div()
            .relative()
            .w(px((wide_ticks * 7.6).max(26.)))
            .h(px(height))
            .flex_none();
        let mut plot = div().relative().flex_1().min_w_0().h(px(height));
        for t in items(v, "ticks") {
            let y = height * (1. - t["at"].as_f64().unwrap_or(0.) as f32);
            scale = scale.child(
                div()
                    .absolute()
                    .right_0()
                    .top(px(y - 9.))
                    .whitespace_nowrap()
                    .text_size(th.sz(13.))
                    .text_color(th.muted)
                    .child(text(t, "label").to_owned()),
            );
            plot = plot.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(y))
                    .h(px(1.))
                    .bg(th.surface0),
            );
        }
        let haze_dot = th.surface1;
        let mut names = div()
            .flex()
            .flex_wrap()
            .gap_x(px(20.))
            .gap_y(px(6.))
            .text_size(th.sz(14.))
            .text_color(th.muted);
        let mut drawn = vec![];
        type Edge = Vec<(f32, f32)>;
        let mut bands: Vec<(Edge, Edge)> = vec![];
        for s in series {
            let color = tone(text(s, "tone"), th);
            let hidden = s["button"].is_object() && !on(&s["button"]);
            let name = div()
                .id(self.id("series"))
                .min_w(gpui::relative(0.3))
                .when(hidden, |d| d.opacity(0.5))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .size(px(9.))
                        .rounded_full()
                        .bg(if s["band"].is_array() {
                            haze_dot
                        } else {
                            color
                        }),
                )
                .child(text(s, "label").to_owned());
            names = names.child(self.press(name, &s["button"], cx));
            let read = |v: &Value| {
                v.as_array()
                    .into_iter()
                    .flatten()
                    .map(|p| {
                        (
                            p[0].as_f64().unwrap_or(0.) as f32,
                            1. - p[1].as_f64().unwrap_or(0.) as f32,
                        )
                    })
                    .collect::<Vec<_>>()
            };
            let flag = |k: &str| s[k] == true;
            let edge = |i: usize| {
                items(s, "band")
                    .iter()
                    .map(|p| {
                        (
                            p[0].as_f64().unwrap_or(0.) as f32,
                            1. - p[i].as_f64().unwrap_or(0.) as f32,
                        )
                    })
                    .collect::<Vec<_>>()
            };
            bands.push((edge(2), edge(1)));
            drawn.push((
                read(&s["points"]),
                color,
                flag("dash"),
                s["dot"] == "last",
                flag("step"),
                flag("area"),
            ));
            for p in items(s, "parts") {
                drawn.push((read(p), color, flag("dash"), false, false, false))
            }
            for p in read(&s["dots"]) {
                drawn.push((vec![p], color, false, true, false, false))
            }
        }
        let base = th.mantle;
        let haze = th.surface1;
        plot = plot.child(
            gpui::canvas(
                |_, _, _| (),
                move |b, _, window, _| {
                    let (x, y) = (f32::from(b.origin.x), f32::from(b.origin.y));
                    let (w, h) = (f32::from(b.size.width) - 6., f32::from(b.size.height));
                    let at = |p: &(f32, f32)| gpui::point(px(x + p.0 * w), px(y + p.1 * h));
                    for (top, low) in bands.iter().filter(|b| b.0.len() > 1) {
                        let mut fill = gpui::PathBuilder::fill();
                        fill.move_to(at(&top[0]));
                        top[1..]
                            .iter()
                            .chain(low.iter().rev())
                            .for_each(|p| fill.line_to(at(p)));
                        fill.close();
                        if let Ok(p) = fill.build() {
                            window.paint_path(p, haze)
                        }
                    }
                    for (points, color, dash, ring, step, area) in &drawn {
                        if points.is_empty() {
                            continue;
                        }
                        let mut path = points.clone();
                        if *step {
                            path = points
                                .windows(2)
                                .flat_map(|p| [p[0], (p[1].0, p[0].1)])
                                .chain(points.last().copied())
                                .collect()
                        }
                        if *area && path.len() > 1 {
                            let mut fill = gpui::PathBuilder::fill();
                            fill.move_to(at(&(path[0].0, 1.)));
                            path.iter().for_each(|p| fill.line_to(at(p)));
                            fill.line_to(at(&(path[path.len() - 1].0, 1.)));
                            fill.close();
                            if let Ok(p) = fill.build() {
                                window.paint_path(p, with_alpha(*color, 0.12))
                            }
                        }
                        let mut line = gpui::PathBuilder::stroke(px(2.4));
                        if *dash {
                            line = line.dash_array(&[px(6.), px(4.)])
                        }
                        line.move_to(at(&path[0]));
                        path[1..].iter().for_each(|p| line.line_to(at(p)));
                        if path.len() > 1
                            && let Ok(p) = line.build()
                        {
                            window.paint_path(p, *color)
                        }
                        if *ring {
                            let c = at(&path[path.len() - 1]);
                            let r = |n: f32| {
                                gpui::Bounds::new(
                                    gpui::point(c.x - px(n), c.y - px(n)),
                                    gpui::size(px(2. * n), px(2. * n)),
                                )
                            };
                            window.paint_quad(gpui::fill(r(5.), *color).corner_radii(px(5.)));
                            window.paint_quad(gpui::fill(r(3.), base).corner_radii(px(3.)));
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        );
        // One strip per recorded point says its day and opens it.
        let stops = items(v, "stops");
        let x = |i: usize| stops[i]["x"].as_f64().unwrap_or(0.) as f32;
        for (i, s) in stops.iter().enumerate() {
            let from = if i == 0 { 0. } else { (x(i - 1) + x(i)) / 2. };
            let to = if i + 1 == stops.len() {
                (x(i) + 0.02).min(1.)
            } else {
                (x(i) + x(i + 1)) / 2.
            };
            let el = div()
                .id(self.id("stop"))
                .absolute()
                .top(px(-8.))
                .bottom(px(-8.))
                .left(gpui::relative(from))
                .w(gpui::relative((to - from).max(0.002)))
                .hover(|s| s.bg(th.hover_fill))
                .when(on(s) && !s["y"].is_number(), |d| {
                    d.bg(mix(th.mauve, th.mantle, 0.2))
                })
                .tooltip(tip(text(s, "say").to_owned(), th.dark));
            if on(s)
                && let Some(y) = s["y"].as_f64()
            {
                plot = plot.child(
                    div()
                        .absolute()
                        .left_0()
                        .right(px(6.))
                        .top_0()
                        .bottom_0()
                        .child(
                            div()
                                .absolute()
                                .left(gpui::relative(x(i)))
                                .top_0()
                                .bottom_0()
                                .w(px(1.))
                                .bg(th.overlay0)
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(-4.))
                                        .top(px(height * (1. - y as f32) - 4.5))
                                        .size(px(9.))
                                        .rounded_full()
                                        .bg(th.mauve),
                                ),
                        ),
                )
            }
            plot = plot.child(self.press(el, s, cx))
        }
        let mut below = div().relative().h(th.sz(22.)).flex_1();
        let xs = items(v, "xs");
        for (i, t) in xs.iter().enumerate() {
            let at = t["at"].as_f64().unwrap_or(0.) as f32;
            let d = div()
                .absolute()
                .top(px(3.))
                .text_size(th.sz(13.))
                .text_color(th.muted)
                .whitespace_nowrap();
            let d = if i == 0 && at < 0.02 {
                d.left_0()
            } else if i + 1 == xs.len() && at > 0.98 {
                d.right_0()
            } else {
                d.left(gpui::relative(at - 0.1))
                    .w(gpui::relative(0.2))
                    .text_center()
            };
            below = below.child(d.child(text(t, "label").to_owned()))
        }
        div()
            .flex()
            .flex_col()
            .gap(px(15.))
            .when(v["title"].is_string(), |d| {
                d.child(
                    div()
                        .text_size(th.sz(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(text(v, "title").to_owned()),
                )
            })
            .when(v["legend"] == true, |d| d.child(names))
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().flex().gap(px(11.)).child(scale).child(plot))
                    .child(
                        div()
                            .flex()
                            .gap(px(11.))
                            .child(
                                div()
                                    .w(px((wide_ticks * 7.6 * th.ui_scale).max(26. * th.ui_scale)))
                                    .flex_none(),
                            )
                            .child(below),
                    ),
            )
    }
    fn segments(&self, c: &[Value], cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let mut d = div()
            .max_w_full()
            .flex()
            .flex_wrap()
            .p(px(3.))
            .rounded(px(8.))
            .border_1()
            .border_color(th.surface0);
        for b in c {
            let on = on(b);
            let el = div()
                .id(self.id("seg"))
                .px(px(17.))
                .py(px(4.))
                .rounded(px(6.))
                .text_size(th.sz(14.))
                .when(on, |d| {
                    d.bg(th.surface0)
                        .text_color(th.mauve_ink)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!on, |d| {
                    d.text_color(th.muted).hover(|s| s.bg(th.hover_fill))
                })
                .child(text(b, "label").to_owned());
            d = d.child(self.press(el, b, cx))
        }
        d
    }
    fn facts(&self, v: &[Value], cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let mut d = div().flex().flex_col();
        for f in v {
            let el = div()
                .id(self.id("fact"))
                .min_h(th.sz(44.))
                .py(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .border_t_1()
                .border_color(th.surface0)
                .text_size(th.sz(14.5))
                .child(match f["icon"].as_str() {
                    Some(i) => div()
                        .flex()
                        .items_center()
                        .gap(px(13.))
                        .text_size(th.sz(15.))
                        .child(icon(
                            Icon::named(i),
                            19.,
                            false,
                            if f["tone"] == "green" {
                                th.green_ink
                            } else {
                                th.lavender
                            },
                        ))
                        .child(text(f, "label").to_owned()),
                    None => div()
                        .flex_none()
                        .text_color(th.muted)
                        .child(text(f, "label").to_owned()),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_right()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink(text(f, "tone"), th))
                        .child(text(f, "value").to_owned()),
                );
            d = d.child(self.press(el, f, cx))
        }
        d
    }
    fn side(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let mut d = self
            .sheet()
            .px(px(22.))
            .pt(px(20.))
            .pb(px(16.))
            .line_height(gpui::relative(1.32))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(th.sz(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon(Icon::named(text(v, "icon")), 20., false, th.mauve_ink))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(text(v, "title").to_owned()),
                    ),
            )
            .child(
                div()
                    .mt(px(20.))
                    .text_size(th.sz(25.))
                    .line_height(th.sz(31.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(v["hanzi"] == true, |d| {
                        d.font_family(literary_font(text(v, "value")))
                    })
                    .child(text(v, "value").to_owned()),
            )
            .child(
                div()
                    .mt(px(5.))
                    .mb(px(15.))
                    .text_size(th.sz(14.5))
                    .text_color(th.muted)
                    .child(text(v, "sub").to_owned()),
            );
        if let Some(n) = v["bar"].as_f64() {
            d = d.child(div().mb(px(14.)).child(self.mini(n, th.mauve, None, 9.)))
        }
        d = d.child(self.facts(items(v, "facts"), cx));
        if acts(&v["primary"]) {
            d = d.child(
                div()
                    .mt(px(20.))
                    .child(self.primary(&v["primary"], true, cx)),
            )
        }
        if acts(&v["secondary"]) || v["secondary"]["menu"].is_array() {
            let b = &v["secondary"];
            let danger = b["danger"] == true;
            let el = div()
                .id(self.id("second"))
                .mt(px(8.))
                .py(px(4.))
                .rounded(px(7.))
                .text_center()
                .text_size(th.sz(14.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if danger { th.red_ink } else { th.mauve_ink })
                .hover(|s| s.bg(th.hover_fill))
                .child(text(b, "label").to_owned());
            d = d.child(if b["menu"].is_array() {
                self.opens("second".into(), b, el, false, cx)
                    .into_any_element()
            } else {
                self.press(el, b, cx).into_any_element()
            })
        }
        d
    }
    /// The goal beside the Overview, from the goals' own evaluation.
    fn goal(&self, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let frame = |tinted: bool| {
            div()
                .rounded(px(12.))
                .border_1()
                .border_color(if tinted {
                    with_alpha(th.mauve, 0.45)
                } else {
                    th.surface0
                })
                .bg(if tinted {
                    mix(th.mauve, th.base, 0.2)
                } else {
                    th.mantle
                })
                .px(px(23.))
                .pt(px(19.))
                .pb(px(17.))
                .line_height(gpui::relative(1.32))
                .flex()
                .flex_col()
        };
        let new = json!({"label":"+ New goal","patch":{"tab":"New goal"}});
        let add = div()
            .id(self.id("goal-new"))
            .text_size(th.sz(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.mauve_ink)
            .whitespace_nowrap()
            .child("+ New goal");
        let title = |s: String| {
            div()
                .flex()
                .items_center()
                .gap(px(11.))
                .text_size(th.sz(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .min_w_0()
                .child(icon(Icon::Goal, 19., false, th.mauve_ink))
                .child(div().min_w_0().truncate().child(s))
        };
        let Some(c) = self.p.goals.card() else {
            let first = json!({"label":"Set a goal","patch":{"tab":"New goal"}});
            return frame(false)
                .gap(px(12.))
                .child(title("Reading goal".into()))
                .child(div().text_size(th.sz(15.)).text_color(th.muted).child(if self.p.goals.loading() {
                    "Loading goals…"
                } else {
                    "Choose minutes a week, a book to finish or words to learn. Your progress then shows here."
                }))
                .child(div().mt(px(6.)).child(self.primary(&first, true, cx)));
        };
        let link = c["button"].clone();
        frame(true)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(title(text(c, "title").to_owned()))
                    .child(self.press(add, &new, cx)),
            )
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .justify_between()
                    .items_center()
                    .text_size(th.sz(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text(c, "value").to_owned())
                    .child(
                        div()
                            .text_size(th.sz(18.))
                            .text_color(th.mauve_ink)
                            .child(text(c, "percent").to_owned()),
                    ),
            )
            .child(div().mt(px(11.)).child(self.mini(
                c["n"].as_f64().unwrap_or(0.),
                th.mauve,
                None,
                9.,
            )))
            .child(
                div()
                    .mt(px(18.))
                    .text_size(th.sz(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(text(c, "left").to_owned()),
            )
            .child(
                div()
                    .mt(px(3.))
                    .text_size(th.sz(14.5))
                    .text_color(th.muted)
                    .child(text(c, "advice").to_owned()),
            )
            .child(
                div()
                    .mt(px(13.))
                    .ml(px(-4.))
                    .flex()
                    .child(self.go(&link, cx)),
            )
    }
    fn milestone(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        self.sheet()
            .px(px(23.))
            .pt(px(18.))
            .pb(px(16.))
            .line_height(gpui::relative(1.32))
            .flex()
            .flex_col()
            .gap(px(11.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(th.sz(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.yellow_ink)
                    .child(icon(Icon::Record, 22., true, th.yellow))
                    .child(text(v, "title").to_owned()),
            )
            .child(
                div()
                    .text_size(th.sz(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text(v, "value").to_owned()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(th.sz(14.))
                    .text_color(th.muted)
                    .child(text(v, "sub").to_owned())
                    .child(self.go(&v["button"], cx)),
            )
    }
    fn list(&self, v: &Value, wide: bool, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let all = items(v, "items");
        let rows = &all[..all.len().min(fits(v, self.h.long.get()))];
        let sub = text(v, "sub");
        let mut d = div().flex().flex_col().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb(px(if sub.is_empty() { 10. } else { 4. }))
                .child(
                    div()
                        .text_size(th.sz(19.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text(v, "title").to_owned()),
                )
                .child(self.go(&v["all"], cx)),
        );
        if !sub.is_empty() {
            d = d.child(
                div()
                    .mb(px(10.))
                    .text_size(th.sz(14.))
                    .text_color(th.muted)
                    .child(sub.to_owned()),
            );
        }
        for (i, r) in rows.iter().enumerate() {
            d = d.child(self.item(r, i + 1 == rows.len(), wide, cx))
        }
        d
    }
    fn links(&self, v: &Value, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let rows = items(v, "items");
        let mut d = div().flex().flex_col().child(
            div()
                .mb(px(10.))
                .text_size(th.sz(19.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text(v, "title").to_owned()),
        );
        let tall = if rows.len() > 3 { 51. } else { 62. };
        for (i, r) in rows.iter().enumerate() {
            let danger = r["button"]["danger"] == true;
            let face = |id: SharedString| {
                div()
                    .id(id)
                    .h(th.sz(tall))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(15.))
                    .when(i + 1 < rows.len(), |d| {
                        d.border_b_1().border_color(th.surface0)
                    })
                    .text_size(th.sz(15.))
                    .hover(|s| s.bg(th.hover_fill))
                    .child(icon(
                        Icon::named(text(r, "icon")),
                        19.,
                        false,
                        if danger { th.red_ink } else { th.lavender },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(danger, |d| d.text_color(th.red_ink))
                            .child(text(r, "title").to_owned()),
                    )
                    .child(icon(Icon::Next, 14., false, th.subtext1))
            };
            if r["menu"].is_array() {
                d = d.child(self.opens(format!("link-{i}"), r, face(self.id("link")), true, cx))
            } else {
                d = d.child(self.press(face(self.id("link")), &r["button"], cx))
            }
        }
        d
    }
    /// The board in the width it has.
    pub fn draw(&self, room: f32, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
        let th = self.th;
        let b = &self.h.data["board"];
        let wide = room >= 800. * th.ui_scale;
        let mut main = self
            .sheet()
            .w_full()
            .px(px(25.))
            .pt(px(19.))
            .pb(px(17.))
            .flex()
            .flex_col()
            .gap(px(14.));
        let tall = b["tall"] == true;
        // A large window gives the list its own column and the charts more height.
        let listed = !items(&b["list"], "items").is_empty() || !text(&b["list"], "sub").is_empty();
        let three = room >= THREE * th.ui_scale && listed && !tall;
        self.h.long.set(three);
        let spare = ((room / th.ui_scale - 1100.) / 700.).clamp(0., 1.);
        // Half of the height a tall window has left goes to the chart.
        let high = f32::from(window.viewport_size().height) / th.ui_scale;
        let extra = if tall {
            0.
        } else {
            spare * ((high - 800.) * 0.5).clamp(40., 380.)
        };
        self.grow.set(1. + extra / 110.);
        if tall {
            main = main.min_h(th.sz(650.)).py(px(25.)).gap(px(20.))
        } else if wide && b["rows"] != true {
            main = main.min_h(th.sz(357. + extra))
        }
        // A form stands open beside what it changes.
        let form = items(b, "form");
        if !form.is_empty() {
            self.grow.set(1. + (extra / 260.).min(0.6));
            let mut left = div().flex_1().min_w_0();
            for (i, v) in items(b, "main").iter().enumerate() {
                left = left.child(self.block(i, v, wide, window, cx))
            }
            let mut right = div().flex().flex_col().gap(px(13.)).pt(px(10.));
            for (i, v) in form.iter().enumerate() {
                right = right.child(self.block(100 + i, v, wide, window, cx))
            }
            let body = if wide {
                div()
                    .flex()
                    .items_start()
                    .justify_center()
                    .gap(px(22.))
                    .child(left)
                    .child(right.w(th.sz(325.)).flex_none())
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(left)
                    .child(right)
            };
            let head = self.header(b, cx);
            return div().flex().flex_col().gap(px(29.)).child(head).child(body);
        }
        for (i, v) in items(b, "main").iter().enumerate() {
            if v["narrow"] == true && wide {
                continue;
            }
            // The buttons of a form stand at the foot of a tall sheet.
            if v["t"] == "ends" && tall {
                main = main.child(div().flex_1())
            }
            main = main.child(self.block(i, v, wide, window, cx))
        }
        let mut left = div().flex().flex_col().gap(px(28.)).min_w_0().child(main);
        let mut right = div().flex().flex_col().gap(px(18.));
        if b["aside"] == "goal" {
            right = right.child(self.goal(cx))
        }
        if b["milestone"].is_object() {
            right = right.child(self.milestone(&b["milestone"], cx))
        }
        if b["side"].is_object() {
            right = right.child(self.side(&b["side"], cx))
        }
        let side_first = !wide && b["side_first"] == true;
        let mut middle = None;
        let mut after_side = None;
        if three {
            middle = Some(self.list(&b["list"], true, cx))
        } else if listed && side_first {
            after_side = Some(self.list(&b["list"], wide, cx))
        } else if listed {
            left = left.child(self.list(&b["list"], wide, cx))
        }
        if b["links"].is_object() {
            right = right.child(div().mt(px(8.)).child(self.links(&b["links"], cx)))
        }
        let head = self.header(b, cx);
        let beside = ["side", "links", "milestone", "aside"]
            .iter()
            .any(|k| !b[*k].is_null());
        let body = if !beside {
            left
        } else if wide {
            div()
                .flex()
                .items_start()
                .gap(px(if three { 30. } else { 22. }))
                .child(div().flex_1().min_w_0().child(left.w_full()))
                .when_some(middle, |d, m| {
                    d.child(m.w(gpui::relative(0.27)).flex_none().pt(px(14.)))
                })
                .child(right.w(th.sz(325.)).flex_none())
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(left)
                .child(right)
                .when_some(after_side, |d, l| d.child(l))
        };
        div().flex().flex_col().gap(px(29.)).child(head).child(body)
    }
}
/// The menu the keyboard opened, whichever control it is on.
pub(super) const KEYS: &str = "@";
/// Moves the chosen bar, point or line of a table.
pub(super) fn step(b: &Value, by: isize) -> Option<Value> {
    items(b, "main").iter().find_map(|v| {
        let all = match text(v, "t") {
            "bars" => items(v, "bars"),
            "table" => items(v, "rows"),
            "lines" => items(v, "stops"),
            "tiles" | "cells" | "twin" | "heat" | "month" | "strip" => {
                let all = match text(v, "t") {
                    "tiles" | "month" | "strip" => items(v, "items").iter().collect::<Vec<_>>(),
                    "heat" => items(v, "cols")
                        .iter()
                        .flat_map(|c| c.as_array().into_iter().flatten())
                        .collect(),
                    "twin" => items(v, "rows").iter().collect(),
                    _ => items(v, "rows")
                        .iter()
                        .flat_map(|r| items(r, "cells"))
                        .collect(),
                };
                let open = all
                    .into_iter()
                    .filter(|b| b["patch"].is_object())
                    .collect::<Vec<_>>();
                let at = open.iter().position(|b| on(b))?;
                return at
                    .checked_add_signed(by)
                    .and_then(|i| open.get(i))
                    .map(|b| (*b).clone());
            }
            _ => return None,
        };
        let open = all
            .iter()
            .filter(|b| b["patch"].is_object())
            .collect::<Vec<_>>();
        let at = open.iter().position(|b| on(b))?;
        let to = at.checked_add_signed(by).filter(|i| *i < open.len())?;
        Some(open[to].clone())
    })
}
/// The page in words, for the text summary.
pub(super) fn say(b: &Value) -> String {
    let mut out = vec![
        text(b, "title").to_owned(),
        format!(
            "{} {}",
            text(&b["period"], "label"),
            text(&b["period"], "sub")
        ),
    ];
    for v in items(b, "main") {
        for k in ["title", "value", "right", "note", "sub", "text"] {
            if !text(v, k).is_empty() {
                out.push(text(v, k).to_owned())
            }
        }
        for k in ["bars", "parts"] {
            out.extend(items(v, k).iter().map(|b| text(b, "say").to_owned()))
        }
        for r in items(v, "rows") {
            out.push(
                items(r, "cells")
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" · "),
            );
            out.push(format!("{} {}", text(r, "title"), text(r, "value")))
        }
    }
    let s = &b["side"];
    out.push(format!(
        "{} {} {}",
        text(s, "title"),
        text(s, "value"),
        text(s, "sub")
    ));
    out.extend(
        items(s, "facts")
            .iter()
            .map(|f| format!("{}: {}", text(f, "label"), text(f, "value"))),
    );
    out.retain(|s| !s.trim().is_empty());
    out.join("\n")
}
