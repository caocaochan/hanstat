//! The dictionary popup.

use super::*;

/// One flattened virtualized row inside a dictionary popup (`gpui::list`).
#[derive(Clone)]
pub(super) enum PopupRow {
    GroupHeader {
        gi: usize,
    },
    UnlistedBox {
        gi: usize,
    },
    KoreanGrammar {
        gi: usize,
    },
    DictHeader {
        gi: usize,
        ei: usize,
        is_collapsed: bool,
    },
    GlossLine {
        gi: usize,
        ei: usize,
        li: usize,
        is_summary: bool,
        open_now: bool,
        fold_key: Option<String>,
    },
    ShowMoreLines {
        gi: usize,
        ei: usize,
        expand_key: String,
        hidden_remaining: usize,
    },
    ShowMoreGroups {
        more: usize,
    },
}

impl PopupRow {
    /// Which row this is, whatever is open or closed. Rises from row to row.
    fn place(&self) -> (usize, usize, usize) {
        match *self {
            Self::GroupHeader { gi } => (gi, 0, 0),
            Self::UnlistedBox { gi } => (gi, 0, 1),
            Self::KoreanGrammar { gi } => (gi, 0, 2),
            Self::DictHeader { gi, ei, .. } => (gi, ei + 1, 0),
            Self::GlossLine { gi, ei, li, .. } => (gi, ei + 1, li + 1),
            Self::ShowMoreLines { gi, ei, .. } => (gi, ei + 1, usize::MAX),
            Self::ShowMoreGroups { .. } => (usize::MAX, 0, 0),
        }
    }
}

/// Tells `list` that `old` rows became `new` ones. Rows in both keep their height, and the row at
/// the top of the view stays there (the next one if it is gone).
fn splice_popup_rows(list: &gpui::ListState, old: &[PopupRow], new: &[PopupRow]) {
    // From the end, so that the places of the rows before stay right.
    let (mut o, mut n) = (old.len(), new.len());
    while o > 0 || n > 0 {
        let (o_end, n_end) = (o, n);
        while o > 0 || n > 0 {
            let was = o.checked_sub(1).map(|i| old[i].place());
            let is = n.checked_sub(1).map(|i| new[i].place());
            if was == is {
                break;
            }
            if was > is {
                o -= 1;
            } else {
                n -= 1;
            }
        }
        if o < o_end || n < n_end {
            list.splice(o..o_end, n_end - n);
        }
        o = o.saturating_sub(1);
        n = n.saturating_sub(1);
    }
}

pub(super) struct PopupListCache {
    pub(super) lookup_rev: u64,
    pub(super) layout_rev: u64,
    pub(super) rows: Arc<Vec<PopupRow>>,
    pub(super) list_state: gpui::ListState,
    /// Scrolls the rows when they are too few for the list.
    pub(super) scroll: gpui::ScrollHandle,
}

impl PopupListCache {
    /// Shows `new` rows of the same lookup, after something opened or closed, without scrolling.
    fn set_rows(&mut self, new: Arc<Vec<PopupRow>>) {
        let was_list = self.rows.len() >= POPUP_LIST_ROWS;
        let is_list = new.len() >= POPUP_LIST_ROWS;
        if !was_list && is_list {
            let ix = self.scroll.top_item();
            let top = self.scroll.bounds().top() - self.scroll.offset().y;
            self.list_state.scroll_to(gpui::ListOffset {
                item_ix: ix,
                offset_in_item: self
                    .scroll
                    .bounds_for_item(ix)
                    .map_or(px(0.0), |b| (top - b.top()).max(px(0.0))),
            });
        }
        splice_popup_rows(&self.list_state, &self.rows, &new);
        if was_list && !is_list {
            self.scroll
                .set_offset(self.list_state.scroll_px_offset_for_scrollbar());
        }
        self.rows = new;
    }
}

/// Rows from which on the popup is a virtual list.
pub(super) const POPUP_LIST_ROWS: usize = 15;

/// Zero-overhead `StyledText` wrapper that registers its exact painted `Bounds<Pixels>`
/// into `ReaderModifierLookupTargets` during `prepaint` — eliminating per-line
/// `gpui::canvas` elements, per-line hitboxes, and per-line mouse closures.
pub(super) struct GlossTextElement {
    pub(super) styled: StyledText,
    pub(super) targets: ReaderModifierLookupTargets,
    pub(super) level: usize,
    pub(super) text: String,
    pub(super) track_hover: bool,
    /// Yomitan `?query=` cross-references: byte range in the line → the
    /// word a click looks up in a child popup (as on Android).
    pub(super) links: Vec<(Range<usize>, String)>,
    pub(super) dict_idx: Option<usize>,
    pub(super) is_example: bool,
    pub(super) app_ent: gpui::Entity<YeduApp>,
    /// What it is in the popup, for selecting.
    pub(super) row: usize,
    pub(super) part: usize,
    pub(super) shown: SharedString,
    pub(super) action: bool,
    pub(super) joined: Option<(usize, usize)>,
    pub(super) selected: Option<Range<usize>>,
    pub(super) selected_color: Hsla,
}

impl GlossTextElement {
    pub(super) fn highlights(mut self, ranges: Vec<(Range<usize>, HighlightStyle)>) -> Self {
        self.styled = StyledText::new(self.shown.clone()).with_highlights(ranges);
        self
    }

    /// Words in it can be looked up, and `links` are.
    pub(super) fn lookup(
        mut self,
        dict_idx: usize,
        links: Vec<(Range<usize>, String)>,
        is_example: bool,
        hover: bool,
    ) -> Self {
        self.track_hover = hover;
        if hover {
            self.text = self.shown.to_string();
        }
        self.dict_idx = Some(dict_idx);
        self.links = links;
        self.is_example = is_example;
        self
    }

    /// It is a piece of the text in the parts `first` to `last`.
    pub(super) fn joined(mut self, first: usize, last: usize) -> Self {
        self.joined = Some((first, last));
        self
    }

    /// A click on it does something.
    pub(super) fn action(mut self) -> Self {
        self.action = true;
        self
    }

    /// The lines of the selected range.
    pub(super) fn selected_bounds(&self, bounds: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
        let layout = self.styled.layout();
        let Some((a, b)) = self.selected.as_ref().and_then(|r| {
            Some((
                layout.position_for_index(r.start)?,
                layout.position_for_index(r.end)?,
            ))
        }) else {
            return Vec::new();
        };
        let lh = layout.line_height();
        let line = |x0: Pixels, x1: Pixels, y: Pixels| {
            Bounds::from_corners(point(x0, y), point(x1, y + lh))
        };
        if a.y == b.y {
            return vec![line(a.x, b.x, a.y)];
        }
        let mut out = vec![line(a.x, bounds.right(), a.y)];
        let mut y = a.y + lh;
        while y + lh / 2.0 < b.y {
            out.push(line(bounds.left(), bounds.right(), y));
            y += lh;
        }
        out.push(line(bounds.left(), b.x, b.y));
        out
    }
}

impl IntoElement for GlossTextElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for GlossTextElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.styled.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        req: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled
            .prepaint(id, inspector_id, bounds, req, window, cx);
        if self.track_hover {
            self.targets.register_popup_gloss(
                bounds,
                self.level,
                self.text.clone(),
                self.styled.layout().clone(),
                self.links.clone(),
                self.dict_idx,
                self.is_example,
            );
        }
        self.targets.popup_text.borrow_mut().push(PopupTextTarget {
            bounds,
            level: self.level,
            row: self.row,
            part: self.part,
            text: self.shown.clone(),
            layout: self.styled.layout().clone(),
            action: self.action,
            joined: self.joined,
        });
        (!self.links.is_empty()).then(|| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        req: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for line in self.selected_bounds(bounds) {
            window.paint_quad(gpui::fill(line, self.selected_color));
        }
        self.styled
            .paint(id, inspector_id, bounds, req, &mut (), window, cx);
        let Some(hitbox) = prepaint.take() else {
            return;
        };
        let layout = self.styled.layout().clone();
        let link_at = {
            let links = self.links.clone();
            move |layout: &gpui::TextLayout, pos: gpui::Point<Pixels>| {
                let ix = layout.index_for_position(pos).ok()?;
                links
                    .iter()
                    .find(|(r, _)| r.contains(&ix))
                    .map(|(_, q)| q.clone())
            }
        };
        if hitbox.is_hovered(window) && link_at(&layout, window.mouse_position()).is_some() {
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
        }
        let app_ent = self.app_ent.clone();
        let level = self.level;
        let dict_idx = self.dict_idx;
        // On release: a drag from a link selects text.
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() || ev.button != gpui::MouseButton::Left || !hitbox.is_hovered(window)
            {
                return;
            }
            if let Some(query) = link_at(&layout, ev.position) {
                app_ent.update(cx, |app, cx| {
                    let pressed = app
                        .popup_pressed(level)
                        .and_then(|pos| link_at(&layout, pos));
                    if pressed.as_ref() != Some(&query) || app.popup_has_selection() {
                        return;
                    }
                    if query.starts_with("https://") || query.starts_with("http://") {
                        cx.open_url(&query);
                    } else {
                        app.open_child_popup(
                            level,
                            &query,
                            0,
                            dict_idx,
                            true,
                            false,
                            ev.position,
                            cx,
                        );
                    }
                });
            }
        });
    }
}

/// Clears `popup_gloss` targets for `level` right before `child` (`gpui::list` or scroll div)
/// prepaints its visible rows, keeping Shift-hover hit-testing exact even on pure scroll frames.
pub(super) struct PopupBodyTargetReset {
    pub(super) targets: ReaderModifierLookupTargets,
    pub(super) level: usize,
    pub(super) fill_height: bool,
    pub(super) child: AnyElement,
}

impl IntoElement for PopupBodyTargetReset {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for PopupBodyTargetReset {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child_id = self.child.request_layout(window, cx);
        let mut style = Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            display: gpui::Display::Flex,
            flex_direction: gpui::FlexDirection::Column,
            ..Style::default()
        };
        style.size.width = gpui::relative(1.0).into();
        if self.fill_height {
            style.size.height = gpui::relative(1.0).into();
        }
        style.min_size.width = px(0.0).into();
        style.min_size.height = px(0.0).into();
        (window.request_layout(style, [child_id], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.targets.clear_popup_gloss_level(self.level);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

pub(super) fn build_popup_rows(
    app: &YeduApp,
    level: usize,
    lookup: &ActiveLookup,
) -> Vec<PopupRow> {
    const INITIAL_LINES_PER_ENTRY: usize = 20;
    let cfg = &app.dict_engine.config;
    let visible_group_limit = if level == 0 && app.popup_show_all_groups {
        lookup.groups.len()
    } else {
        lookup.groups.len().min(3)
    };
    let mut rows = Vec::with_capacity(64);
    for (gi, g) in lookup.groups.iter().take(visible_group_limit).enumerate() {
        rows.push(PopupRow::GroupHeader { gi });
        if cfg.shows("fields") && g.unlisted {
            rows.push(PopupRow::UnlistedBox { gi });
        }
        if cfg.shows("grammar") && lookup.lang.is_ko() && !g.trace.is_empty() {
            let gkey = format!("ko-gram/{level}/{gi}");
            if app.popup_open_folds.get(&gkey).copied().unwrap_or(false)
                && app.popup_ko_grammar.contains_key(&gkey)
            {
                rows.push(PopupRow::KoreanGrammar { gi });
            }
        }
        for (ei, entry) in g.entries.iter().enumerate() {
            if entry.kanji && !app.dict_engine.config.show_kanji {
                continue;
            }
            let is_collapsed = cfg.shows("fold")
                && app
                    .popup_collapsed_overrides
                    .get(&entry.dict_title)
                    .copied()
                    .unwrap_or(entry.collapsed);
            if cfg.shows("fold") || cfg.show_dict_names {
                rows.push(PopupRow::DictHeader {
                    gi,
                    ei,
                    is_collapsed,
                });
            }
            if is_collapsed {
                continue;
            }
            let fold_prefix = format!("{level}/{gi}/{ei}");
            let summary_defaults: std::collections::HashMap<u32, bool> = entry
                .lines
                .iter()
                .filter(|l| l.summary != 0)
                .map(|l| (l.summary, l.open))
                .collect();
            let is_fold_open = |fold_id: u32| -> bool {
                let key = format!("{fold_prefix}/{fold_id}");
                if let Some(&v) = app.popup_open_folds.get(&key) {
                    return v;
                }
                summary_defaults.get(&fold_id).copied().unwrap_or(true)
            };
            let expand_key = format!("more/{level}/{gi}/{ei}");
            let show_all_lines = app
                .popup_open_folds
                .get(&expand_key)
                .copied()
                .unwrap_or(false);
            let mut visible_emitted = 0usize;
            let mut hidden_remaining = 0usize;
            let hidden_folds = cfg.hidden_gloss_folds(&entry.lines);
            for (li, line) in entry.lines.iter().enumerate() {
                if !cfg.show_gloss(line)
                    || hidden_folds.contains(&line.summary)
                    || !line.folds.iter().all(|&f| is_fold_open(f))
                {
                    continue;
                }
                if !show_all_lines && visible_emitted >= INITIAL_LINES_PER_ENTRY {
                    hidden_remaining += 1;
                    continue;
                }
                // Skip completely empty lines so virtualized list doesn't emit blank rows.
                let is_summary = line.summary != 0;
                if !is_summary && line.spans.iter().all(|s| s.text.trim().is_empty()) {
                    continue;
                }
                visible_emitted += 1;
                let open_now = if is_summary {
                    is_fold_open(line.summary)
                } else {
                    false
                };
                let fold_key = is_summary.then(|| format!("{fold_prefix}/{}", line.summary));
                rows.push(PopupRow::GlossLine {
                    gi,
                    ei,
                    li,
                    is_summary,
                    open_now,
                    fold_key,
                });
            }
            if hidden_remaining > 0 {
                rows.push(PopupRow::ShowMoreLines {
                    gi,
                    ei,
                    expand_key,
                    hidden_remaining,
                });
            }
        }
    }
    if level == 0 && lookup.groups.len() > visible_group_limit {
        rows.push(PopupRow::ShowMoreGroups {
            more: lookup.groups.len() - visible_group_limit,
        });
    }
    rows
}

/// The popup's own theme, or the pages'.
pub fn popup_theme(app: &YeduApp) -> ReaderTheme {
    crate::theme::popup_surface(
        crate::theme::own_popup_theme(&app.dict_engine.config.popup_theme, &app.custom_themes)
            .map_or_else(|| app.effective_reader_theme(), |(_, t)| t),
    )
}

/// Isolated GPUI view entity for the Reader's popup dictionary stack (root + up to 2 nested child
/// popups). Uses virtualized `gpui::list` per popup level so only visible lines are shaped/painted.
pub struct DictPopupOverlay {
    pub(super) parent: gpui::WeakEntity<YeduApp>,
    pub(super) list_caches: [Option<PopupListCache>; 3],
}

impl DictPopupOverlay {
    pub fn new(parent: gpui::WeakEntity<YeduApp>) -> Self {
        Self {
            parent,
            list_caches: [None, None, None],
        }
    }

    /// Where the rows of popup `level` are on the screen.
    pub fn body_bounds(&self, level: usize) -> Option<Bounds<Pixels>> {
        let c = self.list_caches.get(level)?.as_ref()?;
        Some(if c.rows.len() < POPUP_LIST_ROWS {
            c.scroll.bounds()
        } else {
            c.list_state.viewport_bounds()
        })
    }

    /// Scrolls popup `level` one step when `y` is past its rows, faster the further it is.
    pub fn scroll_towards(&mut self, level: usize, y: Pixels, cx: &mut Context<Self>) -> bool {
        let (Some(body), Some(Some(c))) = (self.body_bounds(level), self.list_caches.get(level))
        else {
            return false;
        };
        let past = if y < body.top() {
            y - body.top()
        } else if y > body.bottom() {
            y - body.bottom()
        } else {
            return false;
        };
        let step = past.clamp(px(-60.0), px(60.0)) * 0.4;
        if c.rows.len() < POPUP_LIST_ROWS {
            let mut offset = c.scroll.offset();
            offset.y = (offset.y - step).clamp(-c.scroll.max_offset().height, px(0.0));
            c.scroll.set_offset(offset);
        } else {
            c.list_state.scroll_by(step);
        }
        cx.notify();
        true
    }

    pub(super) fn sync_level_cache(
        &mut self,
        app: &YeduApp,
        level: usize,
        lookup: &ActiveLookup,
    ) -> (Arc<Vec<PopupRow>>, gpui::ListState, gpui::ScrollHandle) {
        let lrev = app.popup_lookup_rev[level];
        let vrev = app.popup_layout_rev[level];
        match &mut self.list_caches[level] {
            Some(c) if c.lookup_rev == lrev && c.layout_rev == vrev => {
                (Arc::clone(&c.rows), c.list_state.clone(), c.scroll.clone())
            }
            Some(c) if c.lookup_rev == lrev => {
                let new_rows = Arc::new(build_popup_rows(app, level, lookup));
                c.set_rows(Arc::clone(&new_rows));
                c.layout_rev = vrev;
                (new_rows, c.list_state.clone(), c.scroll.clone())
            }
            slot => {
                let rows = Arc::new(build_popup_rows(app, level, lookup));
                let list_state =
                    gpui::ListState::new(rows.len(), gpui::ListAlignment::Top, px(96.0));
                let scroll = gpui::ScrollHandle::new();
                *slot = Some(PopupListCache {
                    lookup_rev: lrev,
                    layout_rev: vrev,
                    rows: Arc::clone(&rows),
                    list_state: list_state.clone(),
                    scroll: scroll.clone(),
                });
                (rows, list_state, scroll)
            }
        }
    }
}

impl gpui::Render for DictPopupOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_ent) = self.parent.upgrade() else {
            return div().into_any_element();
        };
        let app = app_ent.read(cx);
        let (Some(lookup), Some(source)) = (app.active_lookup.as_ref(), app.popup_source()) else {
            app.reader_hover_targets.clear_popup_gloss();
            self.list_caches = [None, None, None];
            return div().into_any_element();
        };
        // Clear any stale levels that are no longer open.
        for (lv, slot) in self
            .list_caches
            .iter_mut()
            .enumerate()
            .skip(1 + app.popup_children.len())
        {
            app.reader_hover_targets.clear_popup_gloss_level(lv);
            *slot = None;
        }
        let rth = popup_theme(app);
        let app_th = YeduTheme::for_reader_theme(&rth, app.store.settings.text_scale());
        let vp = window.viewport_size();

        let (root_rows, root_list, root_scroll) = self.sync_level_cache(app, 0, lookup);
        let mut child_synced = Vec::with_capacity(app.popup_children.len());
        for (ci, child_lookup) in app.popup_children.iter().enumerate() {
            let lv = ci + 1;
            if lv < 3 {
                let (r, ls, sc) = self.sync_level_cache(app, lv, child_lookup);
                child_synced.push((lv, r, ls, sc));
            }
        }

        let mut layer = div()
            .absolute()
            .top_0()
            .left_0()
            .w(px(0.0))
            .h(px(0.0))
            // The popup keeps the pointer from everything behind it, and a
            // drag goes on outside of it.
            .child({
                let app = app_ent.clone();
                let top_clear = popup_top_clear(app_th.ui_scale);
                gpui::canvas(
                    |_, _, _| (),
                    move |_, _, window: &mut Window, _| {
                        let moving = app.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            let viewport = window.viewport_size();
                            if phase == gpui::DispatchPhase::Capture
                                && moving.update(cx, |this, cx| {
                                    this.drag_popup_size(ev, viewport, top_clear, cx)
                                        || this.drag_popup_selection(ev, cx)
                                })
                            {
                                cx.stop_propagation();
                            }
                        });
                        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                            if phase == gpui::DispatchPhase::Capture
                                && ev.button == MouseButton::Left
                            {
                                app.update(cx, |this, cx| {
                                    this.end_popup_drag(cx);
                                    this.end_popup_selection();
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0()
            })
            .child(render_lookup_popup(
                app,
                &app_ent,
                0,
                lookup,
                &source,
                root_rows,
                root_list,
                root_scroll,
                vp,
                &rth,
                &app_th,
            ));

        for (lv, rows, list_state, scroll) in child_synced {
            if let Some(child_lookup) = app.popup_children.get(lv - 1) {
                layer = layer.child(render_lookup_popup(
                    app,
                    &app_ent,
                    lv,
                    child_lookup,
                    &source,
                    rows,
                    list_state,
                    scroll,
                    vp,
                    &rth,
                    &app_th,
                ));
            }
        }

        if let Some((level, at)) = app.popup_select.menu {
            layer = layer.child(render_popup_menu(
                app, &app_ent, level, at, vp, &rth, &app_th,
            ));
        }
        layer.into_any_element()
    }
}

#[derive(Clone)]
pub(super) struct PopupRenderCtx {
    pub(super) app_ent: gpui::Entity<YeduApp>,
    pub(super) level: usize,
    /// The popup's width, px; 0 where nothing is drawn.
    pub(super) width: f32,
    pub(super) lang: Lang,
    pub(super) book_title: String,
    pub(super) para_excerpt: String,
    pub(super) source_chapter_idx: Option<usize>,
    pub(super) source_para_idx: Option<usize>,
    pub(super) source_byte_start: Option<usize>,
    pub(super) installed_freq_titles: Vec<String>,
    pub(super) pop_fs: f32,
    pub(super) head_fs: f32,
    pub(super) read_fs: f32,
    pub(super) body_lh: f32,
    pub(super) rth: ReaderTheme,
    pub(super) app_th: YeduTheme,
    pub(super) popup_font: SharedString,
    pub(super) hover_targets: ReaderModifierLookupTargets,
    pub(super) selected: Option<(PopupTextPos, PopupTextPos)>,
    /// Gathers the texts of the rows, for copying.
    pub(super) pieces: Option<Rc<RefCell<Vec<PopupPiece>>>>,
}

impl PopupRenderCtx {
    /// Text number `part` of row `row`. In a copy, `before` stands between it and the text before.
    pub(super) fn text(
        &self,
        row: usize,
        part: usize,
        before: &'static str,
        text: impl Into<SharedString>,
    ) -> GlossTextElement {
        self.piece(row, part, before, 0, text)
    }

    /// [`Self::text`] whose first `skip` bytes are never copied.
    pub(super) fn piece(
        &self,
        row: usize,
        part: usize,
        before: &'static str,
        skip: usize,
        text: impl Into<SharedString>,
    ) -> GlossTextElement {
        let text = text.into();
        if let Some(pieces) = &self.pieces {
            pieces.borrow_mut().push(PopupPiece {
                row,
                part,
                before,
                skip,
                text: text.clone(),
            });
        }
        GlossTextElement {
            styled: StyledText::new(text.clone()),
            targets: self.hover_targets.clone(),
            level: self.level,
            text: String::new(),
            track_hover: false,
            links: Vec::new(),
            dict_idx: None,
            is_example: false,
            app_ent: self.app_ent.clone(),
            row,
            part,
            action: false,
            joined: None,
            selected: self
                .selected
                .and_then(|(start, end)| selected_bytes(row, part, text.len(), start, end)),
            selected_color: with_alpha(self.rth.accent(), 0.30),
            shown: text,
        }
    }
}

/// The text of popup `level` from `start` to `end`.
pub fn popup_text_between(
    app: &YeduApp,
    app_ent: &gpui::Entity<YeduApp>,
    level: usize,
    start: PopupTextPos,
    end: PopupTextPos,
) -> String {
    let lookup = if level == 0 {
        app.active_lookup.as_ref()
    } else {
        app.popup_children.get(level - 1)
    };
    let (Some(lookup), Some(source)) = (lookup, app.popup_source()) else {
        return String::new();
    };
    let rth = popup_theme(app);
    let app_th = YeduTheme::for_reader_theme(&rth, app.store.settings.text_scale());
    let mut pctx = popup_render_ctx(app, app_ent, level, lookup, &source, &rth, &app_th);
    let pieces = Rc::new(RefCell::new(Vec::new()));
    pctx.pieces = Some(Rc::clone(&pieces));
    for (ix, row) in build_popup_rows(app, level, lookup).iter().enumerate() {
        if (start.row..=end.row).contains(&ix) {
            render_popup_row(app, lookup, ix, row, &pctx);
        }
    }
    copied_text(pieces.take(), start, end)
}

/// Copy and Select all, on a right click in the popup.
pub(super) fn render_popup_menu(
    app: &YeduApp,
    app_ent: &gpui::Entity<YeduApp>,
    level: usize,
    at: gpui::Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> impl IntoElement {
    let (w, h) = (150.0, 80.0);
    let row = |id: &'static str, label: &'static str, ic: Icon| {
        div()
            .id(id)
            .w_full()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(with_alpha(rth.accent(), 0.14)))
            .text_size(gpui::rems(12.5 / 16.0))
            .text_color(rth.text())
            .child(icon(ic, 14.0, false, rth.subtle()))
            .child(label)
    };
    let (copy, all) = (app_ent.clone(), app_ent.clone());
    div()
        .id("popup-text-menu")
        .occlude()
        .absolute()
        .left(at.x.min(viewport.width - px(w + 8.0)).max(px(8.0)))
        .top(at.y.min(viewport.height - px(h + 8.0)).max(px(8.0)))
        .w(px(w))
        .p(px(6.0))
        .rounded(px(10.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .when(app.popup_selected(level).is_some(), |d| {
            d.child(
                row("popup-copy", "Copy", Icon::Copy).on_click(move |_, _, cx| {
                    copy.update(cx, |this, cx| this.copy_popup_selection(cx));
                }),
            )
        })
        .child(
            row("popup-select-all", "Select all", Icon::SelectAll).on_click(move |_, _, cx| {
                all.update(cx, |this, cx| this.select_all_popup_text(Some(level), cx));
            }),
        )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupPlacement {
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) width: f32,
    pub(super) max_height: f32,
    /// A short entry is at the bottom of its place, next to the word.
    pub(super) placed_above: bool,
}

pub(super) const POPUP_MARGIN: f32 = 12.0;

pub(super) const POPUP_WIDTH: (f32, f32) = (280.0, 920.0);

pub(super) const POPUP_HEIGHT: (f32, f32) = (160.0, 760.0);

/// Room for the bar above a popup.
pub(super) fn popup_top_clear(ui_scale: f32) -> f32 {
    (50.0 * ui_scale).round()
}

/// The popup's place and the size to keep once its edges were dragged this
/// far. The other edges stay where they are.
pub fn drag_popup(
    drag: &PopupResizeDrag,
    by: gpui::Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    top_clear: f32,
) -> (PopupPlacement, [f32; 2]) {
    let (dx, dy) = (f32::from(by.x), f32::from(by.y));
    let (mut place, mut size) = (drag.start, drag.start_size);
    let edges = drag.edges;
    let limited = |v: f32, (least, most): (f32, f32), room: f32| v.min(most.min(room)).max(least);
    let (left, right) = (place.left, place.left + place.width);
    if edges.right {
        let room = f32::from(viewport.width) - POPUP_MARGIN - left;
        place.width = limited(place.width + dx, POPUP_WIDTH, room);
    } else if edges.left {
        place.width = limited(place.width - dx, POPUP_WIDTH, right - POPUP_MARGIN);
        place.left = right - place.width;
    }
    if edges.left || edges.right {
        size[0] = place.width.round();
    }
    if edges.top || edges.bottom {
        let (top, bottom) = (f32::from(drag.shown.top()), f32::from(drag.shown.bottom()));
        let grown = if edges.bottom { dy } else { -dy };
        let room = if edges.bottom {
            f32::from(viewport.height) - POPUP_MARGIN - top
        } else {
            bottom - top_clear
        };
        // All of a short entry is there already, so growing starts at the
        // height that others have.
        let from = if grown < 0.0 {
            bottom - top
        } else {
            place.max_height
        };
        let least = POPUP_HEIGHT.0.min(from);
        place.max_height = limited(from + grown, (least, POPUP_HEIGHT.1), room);
        place.placed_above = edges.top;
        place.top = if edges.top {
            bottom - place.max_height
        } else {
            top
        };
        size[1] = place.max_height.max(POPUP_HEIGHT.0).round();
    }
    (place, size)
}

/// Place the dictionary popup without overlapping `word_bounds`:
/// - Vertical text (`vertical == true`): left or right of the looked-up word/column.
/// - Horizontal text (`vertical == false`): below or above the looked-up word/line.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_lookup_popup(
    word_bounds: Bounds<Pixels>,
    anchor_origin: gpui::Point<Pixels>,
    vertical: bool,
    viewport: gpui::Size<Pixels>,
    desired_w: f32,
    desired_h: f32,
    top_clear: f32,
    margin: f32,
    gap: f32,
) -> PopupPlacement {
    let vp_w = f32::from(viewport.width).max(320.0);
    let vp_h = f32::from(viewport.height).max(260.0);
    let word_left = f32::from(word_bounds.origin.x);
    let word_right = f32::from(word_bounds.right());
    let word_top = f32::from(word_bounds.origin.y);
    let word_bottom = f32::from(word_bounds.bottom());

    if vertical {
        let max_h = desired_h.clamp(160.0, (vp_h - top_clear - margin).max(160.0));
        let pref_w = desired_w.clamp(280.0, (vp_w - margin * 2.0).max(280.0));
        let avail_left = (word_left - gap - margin).max(0.0);
        let avail_right = (vp_w - word_right - gap - margin).max(0.0);
        // In vertical-rl reading, columns to the right are already read, so prefer opening
        // on the right when it fits; otherwise pick whichever side has more room.
        let placed_left = avail_right < pref_w && avail_left > avail_right;
        let side_avail = if placed_left { avail_left } else { avail_right };
        let width = if side_avail >= 120.0 {
            pref_w.min(side_avail)
        } else {
            pref_w.min((vp_w - margin * 2.0).max(120.0))
        };
        let left = if side_avail >= 120.0 {
            if placed_left {
                (word_left - gap - width).max(margin)
            } else {
                (word_right + gap).min((vp_w - margin - width).max(margin))
            }
        } else {
            word_right.clamp(margin, (vp_w - width - margin).max(margin))
        };
        let anchor_y = f32::from(anchor_origin.y);
        let top = anchor_y.clamp(top_clear, (vp_h - margin - max_h).max(top_clear));
        PopupPlacement {
            left,
            top,
            width,
            max_height: max_h,
            placed_above: false,
        }
    } else {
        let width = desired_w.clamp(280.0, (vp_w - margin * 2.0).max(280.0));
        let want_h = desired_h.clamp(160.0, (vp_h - top_clear - margin).max(160.0));
        let avail_below = (vp_h - word_bottom - gap - margin).max(0.0);
        let avail_above = (word_top - top_clear - gap).max(0.0);
        let placed_above = avail_below < want_h && avail_above > avail_below;
        let side_avail = if placed_above {
            avail_above
        } else {
            avail_below
        };
        let max_height = if side_avail >= 100.0 {
            want_h.min(side_avail)
        } else {
            want_h.min((vp_h - top_clear - margin).max(100.0))
        };
        let top = if side_avail >= 100.0 {
            if placed_above {
                (word_top - gap - max_height).max(top_clear)
            } else {
                word_bottom + gap
            }
        } else {
            top_clear
        };
        let anchor_x = f32::from(anchor_origin.x);
        let left = anchor_x.clamp(margin, (vp_w - width - margin).max(margin));
        PopupPlacement {
            left,
            top,
            width,
            max_height,
            placed_above,
        }
    }
}

pub(super) fn popup_render_ctx(
    app: &YeduApp,
    app_ent: &gpui::Entity<YeduApp>,
    level: usize,
    lookup: &ActiveLookup,
    source: &crate::app::PopupSource,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> PopupRenderCtx {
    let pop_fs = app
        .dict_engine
        .config
        .font_size
        .unwrap_or(13.0)
        .clamp(10.0, 26.0);
    let head_fs = (pop_fs * 1.55).round();
    let read_fs = (pop_fs * 1.02).round();
    let body_lh = (pop_fs * 1.38).round();

    // The book's own text, like the looked-up word (the 简/繁 switch may show it converted).
    let root = if level == 0 {
        Some(lookup)
    } else {
        app.active_lookup.as_ref()
    };
    let para_excerpt = root
        .and_then(|root| app.popup_source_text(root.chapter_idx, root.para_idx))
        .unwrap_or_default();

    let (source_chapter_idx, source_para_idx, source_byte_start) = if level == 0 {
        (
            Some(lookup.chapter_idx),
            Some(lookup.para_idx),
            Some(lookup.byte_start),
        )
    } else if let Some(root) = app.active_lookup.as_ref() {
        (Some(root.chapter_idx), Some(root.para_idx), None)
    } else {
        (None, None, None)
    };
    let installed_freq_titles: Vec<String> = app
        .dict_engine
        .freq_dicts()
        .iter()
        .map(|(_, t)| t.clone())
        .collect();
    let popup_lang = lookup.lang;
    let popup_font = SharedString::from(crate::icons::popup_body_font(popup_lang));
    PopupRenderCtx {
        app_ent: app_ent.clone(),
        level,
        width: 0.0,
        lang: popup_lang,
        book_title: source.title.clone(),
        para_excerpt,
        source_chapter_idx,
        source_para_idx,
        source_byte_start,
        installed_freq_titles,
        pop_fs,
        head_fs,
        read_fs,
        body_lh,
        rth: *rth,
        app_th: *app_th,
        popup_font,
        hover_targets: app.reader_hover_targets.clone(),
        selected: app.popup_selected(level),
        pieces: None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_lookup_popup(
    app: &YeduApp,
    app_ent: &gpui::Entity<YeduApp>,
    level: usize,
    lookup: &ActiveLookup,
    source: &crate::app::PopupSource,
    rows: Arc<Vec<PopupRow>>,
    list_state: gpui::ListState,
    scroll: gpui::ScrollHandle,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> impl IntoElement {
    let saved_size = app.dict_engine.config.popup_size;
    let [base_w, base_h] = saved_size.unwrap_or([400.0, 340.0]);
    let raw_w = if level == 0 {
        base_w
    } else {
        (base_w * 0.90).max(300.0)
    };
    let raw_h = if level == 0 {
        base_h
    } else {
        (base_h * 0.85).max(200.0)
    };
    let word = (lookup.chapter_idx, lookup.para_idx, lookup.byte_start);
    let resized = app
        .popup_placed
        .filter(|p| level == 0 && p.word == word && p.viewport == viewport)
        .map(|p| p.place);
    let placement = resized.unwrap_or_else(|| {
        place_lookup_popup(
            lookup.word_bounds,
            lookup.anchor_origin,
            lookup.vertical,
            viewport,
            raw_w,
            raw_h,
            popup_top_clear(app_th.ui_scale),
            POPUP_MARGIN,
            8.0,
        )
    });
    let popup_w = placement.width;
    let left = placement.left;
    let top = placement.top;
    let actual_max_h = placement.max_height;
    let place_above = placement.placed_above;

    let mut pctx = popup_render_ctx(app, app_ent, level, lookup, source, rth, app_th);
    pctx.width = popup_w;
    let popup_lang = pctx.lang;
    let popup_font = pctx.popup_font.clone();
    let (source_para_idx, source_byte_start) = (pctx.source_para_idx, pctx.source_byte_start);

    // Virtualize with `gpui::list` when >14 rows so off-screen dictionary entries cost zero
    // DirectWrite shaping/layout time. Short entries (<= 14 rows) always shrink-wrap tightly
    // to their content even after the user has dragged the popup resize handle.
    let use_virtual_list = rows.len() >= POPUP_LIST_ROWS;
    let body_inner: AnyElement = if use_virtual_list {
        let rows_c = Arc::clone(&rows);
        let pctx_c = pctx.clone();
        gpui::list(list_state, move |ix, _win, cx| {
            let Some(row) = rows_c.get(ix) else {
                return div().into_any_element();
            };
            let app_r = pctx_c.app_ent.read(cx);
            let lookup_opt = if pctx_c.level == 0 {
                app_r.active_lookup.as_ref()
            } else {
                app_r.popup_children.get(pctx_c.level - 1)
            };
            let Some(lk) = lookup_opt else {
                return div().into_any_element();
            };
            render_popup_row(app_r, lk, ix, row, &pctx_c)
        })
        .flex_1()
        .w_full()
        .h_full()
        .min_w_0()
        .min_h_0()
        .into_any_element()
    } else {
        let mut col = div()
            .id(("lookup-body-scroll", level))
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col();
        for (ix, row) in rows.iter().enumerate() {
            col = col.child(render_popup_row(app, lookup, ix, row, &pctx));
        }
        col.into_any_element()
    };

    let body = PopupBodyTargetReset {
        targets: app.reader_hover_targets.clone(),
        level,
        fill_height: use_virtual_list,
        child: body_inner,
    };

    let app_dismiss = app_ent.clone();
    let app_hover = app_ent.clone();
    let app_nested_move = app_ent.clone();
    let targets_move = app.reader_hover_targets.clone();
    let targets_down = app.reader_hover_targets.clone();

    // When an auto-sized popup opens above the word, wrap it in a non-occluding bottom-aligned
    // box so short popups still hug `word_top - gap` without floating away or overlapping.
    let anchor_bottom_above = place_above && !use_virtual_list;

    let mut popup_el = div()
        .id(("reader-lookup-popup", level))
        .occlude()
        .on_hover(move |hovered, _, cx| {
            let h = *hovered;
            app_hover.update(cx, |this, cx| {
                this.set_popup_hovered(level, h, cx);
            });
        })
        .when(!anchor_bottom_above, |d| {
            d.absolute().top(px(top)).left(px(left)).w(px(popup_w))
        })
        .when(anchor_bottom_above, |d| d.relative().w_full())
        .when(use_virtual_list, |d| d.h(px(actual_max_h)))
        .when(!use_virtual_list, |d| d.max_h(px(actual_max_h)))
        .pt(px(8.0))
        .pb(px(14.0))
        .px(px(14.0))
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(if level > 0 {
            with_alpha(rth.accent(), 0.45)
        } else {
            rth.border()
        })
        .shadow(app_th.popover_shadow())
        .font_family(popup_font)
        .map(|mut el| {
            el.style().text.get_or_insert_default().font_fallbacks =
                Some(crate::icons::popup_body_fallbacks(popup_lang));
            el
        })
        .flex()
        .flex_col()
        .when(level < 2, |d| {
            d.on_mouse_move(move |ev: &MouseMoveEvent, _, cx| {
                let pos = ev.position;
                let mods = ev.modifiers;
                app_nested_move.update(cx, |this, cx| {
                    if !this.popup_level_hovered(level) {
                        this.set_popup_hovered(level, true, cx);
                    }
                    let hit = targets_move.hit_popup_gloss(Some(level), pos, false);
                    if this.popup_children.len() > level {
                        let text = hit.as_ref().map(|h| (h.text.len(), h.byte_idx));
                        this.popup_pointer_moved(level, text, cx);
                    }
                    if this.popup_resize_drag.is_some()
                        || this.popup_lookup_off()
                        || !this.dict_engine.modifier.is_held(&mods)
                    {
                        this.cancel_child_popup_scan();
                        return;
                    }
                    if let Some(hit) = hit {
                        this.schedule_or_open_child_popup(
                            hit.level,
                            &hit.text,
                            hit.byte_idx,
                            hit.dict_idx,
                            hit.is_explicit_link,
                            hit.is_example,
                            pos,
                            cx,
                        );
                    } else {
                        this.cancel_child_popup_scan();
                    }
                });
            })
        })
        .on_mouse_down(MouseButton::Right, {
            let app = app_ent.clone();
            move |ev: &MouseDownEvent, _, cx| {
                app.update(cx, |this, cx| {
                    this.cancel_child_popup_scan();
                    this.popup_select.menu = Some((level, ev.position));
                    this.notify_dict_popup(cx);
                });
                cx.stop_propagation();
            }
        })
        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
            let pos = ev.position;
            let mods = ev.modifiers;
            let clicks = ev.click_count;
            app_dismiss.update(cx, |this, cx| {
                this.cancel_child_popup_scan();
                if level < 2
                    && this.dict_engine.modifier.is_modifier_held(&mods)
                    && let Some(hit) = targets_down.hit_popup_gloss(Some(level), pos, true)
                {
                    this.open_child_popup(
                        hit.level,
                        &hit.text,
                        hit.byte_idx,
                        hit.dict_idx,
                        hit.is_explicit_link,
                        hit.is_example,
                        pos,
                        cx,
                    );
                    return;
                }
                // Clicking inside a parent popup dismisses any child popups stacked above it.
                if this.popup_children.len() > level {
                    this.popup_children.truncate(level);
                    this.sync_unlisted_inputs(cx);
                    this.notify_dict_popup(cx);
                }
                this.focus_handle.focus(window);
                this.press_popup_text(level, pos, clicks, &targets_down, cx);
            });
            cx.stop_propagation();
        })
        .on_scroll_wheel({
            let app = app_ent.clone();
            move |_, _, cx| {
                app.update(cx, |this, _| this.cancel_child_popup_scan());
                cx.stop_propagation();
            }
        })
        .child(crate::views::web::lies_above(app, 12.0))
        .child({
            let cfg = &app.dict_engine.config;
            let chrome_hover = with_alpha(rth.muted(), 0.20);
            let app_cfg = app_ent.clone();
            let app_help = app_ent.clone();
            let app_close = app_ent.clone();
            let tts_active = level == 0 && app.tts.is_active();
            let tts_playing = app.tts.is_playing();
            let app_rep = app_ent.clone();
            let app_tog = app_ent.clone();
            let app_nxt = app_ent.clone();
            let app_jmp = app_ent.clone();
            let jmp_para = source_para_idx.filter(|_| cfg.shows("jump"));
            let jmp_byte = source_byte_start;
            div()
                .flex_none()
                .w_full()
                .pb(px(2.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .when(tts_active, |row| {
                            row.when(cfg.shows("replay"), |slot| {
                                slot.child(
                                    div()
                                        .id("lookup-tts-replay")
                                        .h(px(20.0))
                                        .px(px(6.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(chrome_hover))
                                        .text_size(px(11.0))
                                        .text_color(rth.muted())
                                        .tooltip(tip("Replay current sentence", rth.dark))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(move |_, _, cx| {
                                            app_rep.update(cx, |this, _| {
                                                this.tts.restart_sentence();
                                            });
                                        })
                                        .gap(px(3.0))
                                        .child(icon(Icon::Replay, 13.0, false, rth.muted()))
                                        .child("Replay"),
                                )
                            })
                            .when(cfg.shows("play"), |slot| {
                                slot.child(
                                    div()
                                        .id("lookup-tts-toggle")
                                        .h(px(20.0))
                                        .px(px(6.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(chrome_hover))
                                        .text_size(px(11.0))
                                        .text_color(rth.accent())
                                        .tooltip(tip(
                                            if tts_playing { "Pause" } else { "Play" },
                                            rth.dark,
                                        ))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(move |_, _, cx| {
                                            app_tog.update(cx, |this, cx| {
                                                this.toggle_reader_tts(cx);
                                            });
                                        })
                                        .child(icon(
                                            if tts_playing { Icon::Pause } else { Icon::Play },
                                            13.0,
                                            false,
                                            rth.accent(),
                                        )),
                                )
                            })
                            .when(cfg.shows("next"), |slot| {
                                slot.child(
                                    div()
                                        .id("lookup-tts-next")
                                        .h(px(20.0))
                                        .px(px(6.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(chrome_hover))
                                        .text_size(px(11.0))
                                        .text_color(rth.muted())
                                        .tooltip(tip("Next sentence", rth.dark))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(move |_, _, cx| {
                                            app_nxt.update(cx, |this, _| {
                                                this.tts.step_sentence(1);
                                            });
                                        })
                                        .gap(px(3.0))
                                        .child("Next")
                                        .child(icon(Icon::Next, 13.0, false, rth.muted())),
                                )
                            })
                            .when_some(jmp_para, |r, p_idx| {
                                r.child(
                                    div()
                                        .id("lookup-tts-jump")
                                        .h(px(20.0))
                                        .px(px(6.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(3.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(chrome_hover))
                                        .text_size(px(11.0))
                                        .text_color(rth.muted())
                                        .tooltip(tip("Jump audio to this sentence", rth.dark))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(move |_, _, cx| {
                                            app_jmp.update(cx, |this, _| {
                                                this.tts.jump_to_sentence(p_idx, jmp_byte);
                                            });
                                        })
                                        .child(icon(Icon::GoToSource, 12.0, false, rth.muted()))
                                        .child("Jump here"),
                                )
                            })
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .when(cfg.shows("help"), |slot| {
                            slot.child(
                                div()
                                    .id("lookup-pop-help")
                                    .w(app_th.sz(22.0))
                                    .h(app_th.sz(20.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(chrome_hover))
                                    .tooltip(tip("Icons & buttons", rth.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, win, cx| {
                                        app_help.update(cx, |app, cx| app.open_guide(win, cx));
                                    })
                                    .child(icon(Icon::Help, 12.0, false, rth.muted())),
                            )
                        })
                        .when(level == 0 && cfg.shows("settings"), |d| {
                            d.child(
                                div()
                                    .id("lookup-pop-settings")
                                    .w(app_th.sz(22.0))
                                    .h(app_th.sz(20.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(chrome_hover))
                                    .tooltip(tip("Dictionary popup settings", rth.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        app_cfg.update(cx, |this, cx| {
                                            this.close_all_popups();
                                            this.open_settings(SettingsPage::Dictionary, cx);
                                        });
                                    })
                                    .child(icon(Icon::Settings, 12.0, false, rth.muted())),
                            )
                        })
                        .when(cfg.shows("close"), |slot| {
                            slot.child(
                                div()
                                    .id(("lookup-pop-close", level))
                                    .w(app_th.sz(22.0))
                                    .h(app_th.sz(20.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(chrome_hover))
                                    .tooltip(tip("Close popup (Esc)", rth.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        app_close.update(cx, |this, cx| {
                                            if level == 0 {
                                                this.close_all_popups();
                                            } else {
                                                this.popup_children.truncate(level - 1);
                                                this.cancel_child_popup_scan();
                                            }
                                            this.popup_dismissed_at = Instant::now();
                                            this.notify_dict_popup(cx);
                                            cx.notify();
                                        });
                                    })
                                    .child(icon(Icon::Close, 12.0, false, rth.muted())),
                            )
                        }),
                )
        })
        .child(body);

    if level == 0 && app.dict_engine.config.shows("resize") {
        // Where it is on the screen: a short entry is lower than its place.
        let shown = Rc::new(Cell::new(Bounds::default()));
        let measured = Rc::clone(&shown);
        popup_el = popup_el.child(
            gpui::canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| ())
                .absolute()
                .inset_0(),
        );
        let handle = |id: &'static str, edges: PopupEdges, cursor: CursorStyle| {
            let (app, shown) = (app_ent.clone(), Rc::clone(&shown));
            div().id(id).absolute().cursor(cursor).on_mouse_down(
                MouseButton::Left,
                move |ev: &MouseDownEvent, _, cx| {
                    app.update(cx, |this, _| {
                        this.cancel_child_popup_scan();
                        this.popup_resize_drag = Some(PopupResizeDrag {
                            start_mouse: ev.position,
                            edges,
                            start_size: [base_w, base_h],
                            start: placement,
                            shown: shown.get(),
                        });
                    });
                    cx.stop_propagation();
                },
            )
        };
        let none = PopupEdges::default();
        let (sideways, upright) = (CursorStyle::ResizeLeftRight, CursorStyle::ResizeUpDown);
        popup_el = popup_el
            .child(
                handle(
                    "lookup-resize-w",
                    PopupEdges { left: true, ..none },
                    sideways,
                )
                .top(px(8.0))
                .bottom(px(8.0))
                .left(px(0.0))
                .w(px(7.0)),
            )
            .child(
                handle(
                    "lookup-resize-e",
                    PopupEdges {
                        right: true,
                        ..none
                    },
                    sideways,
                )
                .top(px(8.0))
                .bottom(px(20.0))
                .right(px(0.0))
                .w(px(7.0)),
            )
            .child(
                handle("lookup-resize-n", PopupEdges { top: true, ..none }, upright)
                    .left(px(8.0))
                    .right(px(8.0))
                    .top(px(0.0))
                    .h(px(7.0)),
            )
            .child(
                handle(
                    "lookup-resize-s",
                    PopupEdges {
                        bottom: true,
                        ..none
                    },
                    upright,
                )
                .left(px(8.0))
                .right(px(20.0))
                .bottom(px(0.0))
                .h(px(7.0)),
            )
            // The corner has a grip that shows it.
            .child(
                handle(
                    "lookup-resize-se",
                    PopupEdges {
                        right: true,
                        bottom: true,
                        ..none
                    },
                    CursorStyle::ResizeUpLeftDownRight,
                )
                .right(px(2.0))
                .bottom(px(2.0))
                .w(px(20.0))
                .h(px(20.0))
                .flex()
                .items_end()
                .justify_end()
                .child(icon(Icon::Resize, 17.0, false, rth.muted())),
            );
    }

    if anchor_bottom_above {
        div()
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(popup_w))
            .h(px(actual_max_h))
            .flex()
            .flex_col()
            .justify_end()
            .child(popup_el)
            .into_any_element()
    } else {
        popup_el.into_any_element()
    }
}

pub(super) fn argb_to_hsla(argb: u32) -> Hsla {
    let a = ((argb >> 24) & 0xff) as f32 / 255.0;
    let c = hex(argb & 0x00ff_ffff);
    Hsla { a, ..c }
}

pub(super) fn blend_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let a_rgb = a.to_rgb();
    let b_rgb = b.to_rgb();
    let mix = |x: f32, y: f32| x + (y - x) * t;
    gpui::rgba(
        (((mix(a_rgb.r, b_rgb.r) * 255.0).round() as u32) << 24)
            | (((mix(a_rgb.g, b_rgb.g) * 255.0).round() as u32) << 16)
            | (((mix(a_rgb.b, b_rgb.b) * 255.0).round() as u32) << 8)
            | ((mix(a_rgb.a, b_rgb.a) * 255.0).round() as u32),
    )
    .into()
}

pub(crate) fn gloss_pill_colors(
    span: &GlossSpan,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> (Hsla, Hsla) {
    let dark = rth.dark;
    match span.pill {
        GlossPill::Simplified => (
            with_alpha(rth.accent(), if dark { 0.18 } else { 0.12 }),
            rth.accent(),
        ),
        GlossPill::Traditional => (
            with_alpha(app_th.red, if dark { 0.18 } else { 0.12 }),
            app_th.red_ink,
        ),
        GlossPill::Variant => (
            with_alpha(app_th.peach, if dark { 0.18 } else { 0.12 }),
            app_th.peach_ink,
        ),
        GlossPill::PartOfSpeech => (
            with_alpha(rth.text(), if dark { 0.11 } else { 0.08 }),
            rth.subtle(),
        ),
        GlossPill::Number => (
            with_alpha(app_th.peach, if dark { 0.22 } else { 0.16 }),
            app_th.peach_ink,
        ),
        GlossPill::ExampleLabel => (
            with_alpha(app_th.teal, if dark { 0.18 } else { 0.13 }),
            app_th.teal_ink,
        ),
        GlossPill::Meta => (
            with_alpha(rth.text(), if dark { 0.08 } else { 0.06 }),
            rth.text(),
        ),
        GlossPill::Own => {
            let bg = span
                .pill_color
                .map(argb_to_hsla)
                .unwrap_or_else(|| with_alpha(rth.text(), 0.10));
            let fg = span.color.map(argb_to_hsla).unwrap_or_else(|| rth.text());
            (bg, fg)
        }
        GlossPill::None => (Hsla::transparent_black(), rth.text()),
    }
}

pub(crate) fn gloss_span_highlight(
    span: &GlossSpan,
    is_summary: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> HighlightStyle {
    let mut style = HighlightStyle::default();
    if span.pill != GlossPill::None {
        let (bg, fg) = gloss_pill_colors(span, rth, app_th);
        style.background_color = Some(bg);
        style.color = Some(fg);
        if span.bold
            || matches!(
                span.pill,
                GlossPill::Number | GlossPill::Simplified | GlossPill::Traditional
            )
        {
            style.font_weight = Some(FontWeight::SEMIBOLD);
        }
        return style;
    }

    let has_link = span.link.as_deref().is_some_and(|q| !q.trim().is_empty());
    let color = if has_link {
        // A cross-reference, as on Android: accent and underlined.
        style.underline = Some(gpui::UnderlineStyle {
            thickness: px(1.0),
            color: Some(rth.accent()),
            wavy: false,
        });
        Some(rth.accent())
    } else if span.muted {
        Some(rth.subtle())
    } else {
        match span.tone {
            GlossTone::Link => Some(rth.accent()),
            GlossTone::Red => Some(app_th.red_ink),
            GlossTone::Yellow => Some(app_th.yellow_ink),
            GlossTone::Orange => Some(app_th.peach_ink),
            GlossTone::Example => Some(blend_hsla(app_th.teal_ink, rth.subtle(), 0.38)),
            GlossTone::Plain => span
                .color
                .map(argb_to_hsla)
                .or_else(|| is_summary.then(|| rth.accent())),
        }
    };
    style.color = color;
    if span.bold {
        style.font_weight = Some(FontWeight::SEMIBOLD);
    }
    if span.italic {
        style.font_style = Some(FontStyle::Italic);
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(ei: usize) -> PopupRow {
        PopupRow::DictHeader {
            gi: 0,
            ei,
            is_collapsed: false,
        }
    }

    fn line(ei: usize, li: usize) -> PopupRow {
        PopupRow::GlossLine {
            gi: 0,
            ei,
            li,
            is_summary: false,
            open_now: false,
            fold_key: None,
        }
    }

    /// Where the view starts after `old` rows, scrolled to `top`, became `new` ones.
    fn top_after(old: &[PopupRow], new: &[PopupRow], top: usize) -> (usize, Pixels) {
        let list = gpui::ListState::new(old.len(), gpui::ListAlignment::Top, px(96.0));
        list.scroll_to(gpui::ListOffset {
            item_ix: top,
            offset_in_item: px(7.0),
        });
        splice_popup_rows(&list, old, new);
        assert_eq!(list.item_count(), new.len());
        let at = list.logical_scroll_top();
        (at.item_ix, at.offset_in_item)
    }

    #[test]
    fn opening_and_closing_keeps_the_scroll_place() {
        let open = [
            PopupRow::GroupHeader { gi: 0 },
            header(0),
            line(0, 0),
            line(0, 1),
            header(1),
            line(1, 0),
            line(1, 1),
            line(1, 2),
        ];
        let first_closed = [&open[..2], &open[4..]].concat();
        let last_closed = &open[..5];
        // Below the top of the view, and on the row at the top itself.
        assert_eq!(top_after(&open, last_closed, 3), (3, px(7.0)));
        assert_eq!(top_after(last_closed, &open, 4), (4, px(7.0)));
        // Above it: the same dictionary in an earlier group.
        assert_eq!(top_after(&open, &first_closed, 5), (3, px(7.0)));
        assert_eq!(top_after(&first_closed, &open, 3), (5, px(7.0)));
        // The row at the top is gone.
        assert_eq!(top_after(&open, &first_closed, 3), (2, px(0.0)));

        // "Show more" at the top gives way to its lines.
        let mut short = open[..6].to_vec();
        short.push(PopupRow::ShowMoreLines {
            gi: 0,
            ei: 1,
            expand_key: String::new(),
            hidden_remaining: 2,
        });
        assert_eq!(top_after(&short, &open, 6), (6, px(0.0)));
    }
}
