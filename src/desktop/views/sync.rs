//! The Sync window: phones over Wi-Fi, Dropbox, and what each of them syncs.

use crate::app::{SyncTab, YeduApp};
use crate::components::{
    ButtonVariant, button, card, kicker, modal_frame, pill_badge, pill_shell, progress_bar,
    segmented_item, segmented_track, tip, toggle_switch, two_step_danger_button,
};
use crate::firewall::Firewall;
use crate::icons::{Icon, icon};
use crate::sync_backend::{is_dropbox_connected, lan_ipv4_interfaces};
use crate::sync_status::{self, DROPBOX, SyncResult, count, size_text};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Bounds, Context, CursorStyle, Div, FontWeight, Pixels, SharedString, canvas, div, fill, point,
    prelude::*, px, size,
};
use hanstat::android_lan_core::peers::PairedPeer;
use hanstat_sync::lan::PeerSyncPrefs;
use hanstat_sync::lan_wire::WIRE;
use hanstat_sync::sync_choices::{CHOICES, State, missing, on_parts, set_part};
use hanstat_sync::sync_report;
use qrcodegen::{QrCode, QrCodeEcc};

/// Choices that this build or current settings hide (Rule 1: Review off means absent).
fn hidden_parts(review_on: bool) -> &'static [&'static str] {
    match (cfg!(feature = "lastingtales"), review_on) {
        (true, true) => &[],
        (true, false) => &["review_cards", "review_media"],
        (false, true) => &["lastingtales"],
        (false, false) => &["lastingtales", "review_cards", "review_media"],
    }
}

pub fn render_sync_modal(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let tab = app.sync_tab;
    let mut body = div().flex().flex_col().gap(px(16.0));
    if !app.sync_conflicts.is_empty() {
        body = body.child(conflicts(app, th, cx));
    }
    if !app.left_places.is_empty() {
        body = body.child(left_places(app, th, cx));
    }
    let body = match tab {
        SyncTab::AndroidLan => phones(app, body, th, cx),
        SyncTab::Dropbox => dropbox(app, body, th, cx),
    };
    let tabs = segmented_track(th)
        .child(
            segmented_item(
                "sync-lan",
                "Phones on Wi-Fi",
                tab == SyncTab::AndroidLan,
                th,
            )
            .flex_1()
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_sync_modal(SyncTab::AndroidLan, cx);
            })),
        )
        .child(
            segmented_item("sync-dbx", "Dropbox", tab == SyncTab::Dropbox, th)
                .flex_1()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sync_tab = SyncTab::Dropbox;
                    cx.notify();
                })),
        );
    let report = small_button("sync-report", "Copy sync report", Some(Icon::Copy), th)
        .tooltip(tip(
            "Versions, choices, counts and errors, for a bug report. No book titles.",
            th.dark,
        ))
        .on_click(cx.listener(|this, _, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(report(this)));
            this.push_toast("Copied the sync report", cx);
        }));
    modal_frame(
        760.0,
        Some(600.0),
        "Sync",
        None,
        super::extra_modals::modal_close_btn(th, cx),
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(24.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(th.hairline)
                    .bg(th.mantle)
                    .child(tabs),
            )
            .child(
                div()
                    .id("sync-body-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(24.0))
                    .child(body.child(div().flex().justify_end().child(report))),
            )
            .into_any_element(),
        None,
        th,
    )
}

fn small_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    leading: Option<Icon>,
    th: &YeduTheme,
) -> gpui::Stateful<Div> {
    button(id, label, leading, ButtonVariant::Secondary, false, th)
        .h(th.sz(26.0))
        .px(px(9.0))
        .text_size(gpui::rems(11.5 / 16.0))
}

/// As wide as its text, in a column.
fn left(el: impl IntoElement) -> Div {
    div().flex().child(el)
}

fn note(text: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div()
        .text_size(gpui::rems(12.5 / 16.0))
        .line_height(th.sz(19.0))
        .text_color(th.subtext1)
        .child(text.into())
}

/// A question or something to do, with its buttons.
fn ask(text: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div()
        .px(px(11.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .bg(with_alpha(th.yellow, if th.dark { 0.14 } else { 0.12 }))
        .border_1()
        .border_color(with_alpha(th.yellow, if th.dark { 0.45 } else { 0.55 }))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(note(text, th).text_color(th.text))
}

/// A running sync: what it does, how far it is, and Cancel.
fn running(text: String, part: Option<f32>, cancel: gpui::Stateful<Div>, th: &YeduTheme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(note(text, th).text_color(th.mauve_ink))
                .when_some(part, |d, part| {
                    d.child(progress_bar(part, 5.0, th.mauve, th.mauve, th))
                }),
        )
        .child(cancel)
}

/// How the last sync went, and what was left out.
fn last_result(
    app: &YeduApp,
    key: &str,
    result: &SyncResult,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let color = if result.ok { th.subtext1 } else { th.red_ink };
    let open_key = format!("problems:{key}");
    let open = app.sync_open.contains(&open_key);
    let n = result.problems.len();
    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(note(format!("{} · {}", ago(result.at), result.text), th).text_color(color));
    if !result.ok && result.last_good > 0 {
        out = out.child(note(
            format!("The last one that worked was {}.", ago(result.last_good)),
            th,
        ));
    }
    if n > 0 {
        let mut list = ask(
            count(
                n,
                "thing was left out or failed:",
                "things were left out or failed:",
            ),
            th,
        );
        for p in result.problems.iter().take(if open { n } else { 4 }) {
            list = list.child(note(format!("• {p}"), th).text_color(th.text));
        }
        if n > 4 && !open {
            list = list.child(left(
                small_button(
                    SharedString::from(open_key.clone()),
                    format!("Show all {n}"),
                    None,
                    th,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.sync_open.insert(open_key.clone());
                    cx.notify();
                })),
            ));
        }
        out = out.child(list);
    }
    out
}

fn ago(at_ms: u64) -> String {
    let now = hanstat::android_lan_core::transport::now_ms();
    match now.saturating_sub(at_ms) / 1000 {
        0..=59 => "Just now".to_owned(),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s @ 3600..=86_399 => format!("{} h ago", s / 3600),
        s => count((s / 86_400) as usize, "day ago", "days ago"),
    }
}

/// A button that shows or hides `k` of [`YeduApp::sync_open`].
fn fold(button: gpui::Stateful<Div>, k: String, cx: &mut Context<YeduApp>) -> gpui::Stateful<Div> {
    button.on_click(cx.listener(move |this, _, _, cx| {
        if !this.sync_open.remove(&k) {
            this.sync_open.insert(k.clone());
        }
        cx.notify();
    }))
}

/// The choices, from the list both apps share. `key` names whose they are.
fn choices(
    app: &YeduApp,
    key: &str,
    prefs: PeerSyncPrefs,
    syncing: bool,
    set: impl Fn(&mut YeduApp, PeerSyncPrefs, &mut Context<YeduApp>) + Clone + 'static,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let hidden = hidden_parts(app.store.settings.review);
    let on = on_parts(prefs);
    let id = |what: &str| SharedString::from(format!("{key}/{what}"));
    let open = app.sync_open.contains(&format!("choices:{key}"));
    let shown_choices: Vec<_> = CHOICES
        .iter()
        .filter(|c| c.parts.iter().any(|p| !p.extra && !hidden.contains(&p.key)))
        .collect();
    let names: Vec<_> = shown_choices
        .iter()
        .filter(|c| c.state(&on, hidden) != State::Off)
        .map(|c| c.name)
        .collect();
    let mut out = div()
        .pt(px(10.0))
        .border_t_1()
        .border_color(th.hairline)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(kicker("WHAT TO SYNC", th.muted))
                .child(fold(
                    small_button(id("open"), if open { "Done" } else { "Change…" }, None, th),
                    format!("choices:{key}"),
                    cx,
                )),
        );
    if !open {
        return out.child(note(names.join(" · "), th));
    }
    if syncing {
        out = out.child(ask(
            "Changes apply to the next sync. Cancel the running sync to apply them now.",
            th,
        ));
    }
    let mut group = "";
    let mut row = div();
    for &c in &shown_choices {
        if c.group != group {
            if !group.is_empty() {
                out = out.child(row);
            }
            group = c.group;
            out = out.child(kicker(group, th.text));
            row = div().flex().flex_wrap().gap_x(px(18.0)).gap_y(px(10.0));
        }
        let state = c.state(&on, hidden);
        let name = match c.id {
            "dictionaries" => match app.sync_dictionaries {
                Some((n, bytes)) if n > 0 => format!("{} ({n}, {})", c.name, size_text(bytes)),
                _ => c.name.to_owned(),
            },
            "review_media" => match app.sync_review_media {
                Some((n, bytes)) if n > 0 => format!("{} ({n}, {})", c.name, size_text(bytes)),
                _ => c.name.to_owned(),
            },
            _ => c.name.to_owned(),
        };
        let set = set.clone();
        row = row.child(
            div()
                .w(gpui::relative(0.47))
                .flex()
                .gap(px(10.0))
                .child(toggle_switch(id(c.id), state == State::On, th).on_click(
                    cx.listener(move |this, _, _, cx| set(this, c.toggle(prefs, hidden), cx)),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .child(match state {
                                    State::Some => format!("{name}: some"),
                                    _ => name,
                                }),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.5 / 16.0))
                                .text_color(th.muted)
                                .child(c.about),
                        ),
                ),
        );
    }
    out = out.child(row);
    let more = app.sync_open.contains(&format!("more:{key}"));
    out = out.child(left(fold(
        small_button(
            id("more"),
            if more {
                "Fewer choices"
            } else {
                "More choices"
            },
            None,
            th,
        ),
        format!("more:{key}"),
        cx,
    )));
    if more {
        for &c in shown_choices.iter().filter(|c| c.parts.len() > 1) {
            let mut chips = div().flex().flex_wrap().gap(px(5.0));
            for p in c.parts.iter().filter(|p| !hidden.contains(&p.key)) {
                let is_on = on.contains(&p.key);
                let set = set.clone();
                chips = chips.child(chip(id(p.key), p.name, is_on, th).on_click(cx.listener(
                    move |this, _, _, cx| set(this, set_part(prefs, p.key, !is_on), cx),
                )));
            }
            out = out.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(kicker(c.name, th.muted))
                    .child(chips),
            );
        }
    }
    out
}

fn chip(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    th: &YeduTheme,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(6.0))
        .bg(if on {
            with_alpha(th.mauve, if th.dark { 0.22 } else { 0.14 })
        } else {
            th.base
        })
        .border_1()
        .border_color(if on { th.mauve } else { th.hairline })
        .cursor(CursorStyle::PointingHand)
        .text_size(gpui::rems(11.0 / 16.0))
        .text_color(if on { th.mauve_ink } else { th.muted })
        .child(label.into())
}

fn phones(app: &YeduApp, body: Div, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let Some(srv) = &app.lan_server else {
        let error = app.lan_error.clone().unwrap_or_default();
        return body.child(ask(format!("Wi-Fi sync could not start: {error}"), th));
    };
    let peers = srv.paired_peers();
    let mut devices = div().flex().flex_col().gap(px(12.0));
    for (i, peer) in peers.iter().enumerate() {
        devices = devices.child(phone(app, i, peer, th, cx));
    }
    let pair = pair_card(app, srv, peers.is_empty(), th, cx);
    let body = body.children(firewall(app, th, cx));
    if peers.is_empty() {
        body.child(pair)
    } else {
        body.child(devices).child(pair)
    }
}

/// What keeps phones out, and how to let them in.
fn firewall(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Option<Div> {
    let out = match &app.firewall {
        Firewall::Open => return None,
        Firewall::Blocked => ask(
            "Windows Firewall is blocking 夜读, so your phone can’t reach this computer.",
            th,
        )
        .child(left(
            button(
                "lan-allow-firewall",
                if app.firewall_asking {
                    "Waiting for Windows…"
                } else {
                    "Allow 夜读"
                },
                None,
                ButtonVariant::Primary,
                app.firewall_asking,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| this.allow_in_firewall(cx))),
        ))
        .child(note(
            "Windows asks for permission; choose Yes. This only lets in devices on the same network.",
            th,
        )),
        Firewall::BlocksAll => ask(
            "Windows Firewall is set to block all incoming connections, so your phone can’t reach this computer. In the firewall settings, open the network marked as active and untick “Blocks all incoming connections”.",
            th,
        )
        .child(left(
            small_button("lan-firewall-settings", "Firewall settings", None, th)
                .on_click(|_, _, cx| cx.open_url("windowsdefender://network")),
        )),
        Firewall::Other(name) => {
            return Some(note(
                format!("This computer uses {name} as its firewall. If the phone says that the computer did not answer, allow 夜读 (hanstat.exe) there."),
                th,
            ));
        }
    };
    Some(out.when_some(app.firewall_error.clone(), |d, e| {
        d.child(note(e, th).text_color(th.red_ink))
    }))
}

fn phone(
    app: &YeduApp,
    i: usize,
    peer: &PairedPeer,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let srv = app.lan_server.as_ref();
    let active = srv.and_then(|s| s.activity_of(&peer.id));
    let armed = app.forget_peer_armed.as_deref() == Some(peer.id.as_str());
    let forget_id = peer.id.clone();
    let mut out = card(th).p(px(16.0)).flex().flex_col().gap(px(10.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(gpui::rems(14.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child(peer.name.clone()),
            )
            .child(
                two_step_danger_button(
                    ("lan-forget", i),
                    "Unpair",
                    "Really unpair?",
                    Some(Icon::SignOut),
                    armed,
                    th,
                )
                .h(th.sz(26.0))
                .px(px(9.0))
                .text_size(gpui::rems(11.5 / 16.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.forget_peer_armed.as_deref() != Some(forget_id.as_str()) {
                        this.forget_peer_armed = Some(forget_id.clone());
                        cx.notify();
                        return;
                    }
                    this.forget_peer_armed = None;
                    this.forget_lan_peer(forget_id.clone(), cx);
                })),
            ),
    );
    if let Some(a) = active {
        let id = peer.id.clone();
        let cancel = small_button("lan-cancel", "Cancel", None, th).on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(srv) = &mut this.lan_server {
                    srv.cancel_sync(&id);
                }
                cx.notify();
            },
        ));
        out = out.child(running(a.text(), a.live.part(), cancel, th));
    } else if let Some(last) = sync_status::last(&peer.id) {
        out = out.child(last_result(app, &peer.id, &last, th, cx));
    } else {
        out = out.child(note(
            if peer.last_sync > 0 {
                format!("Synced {}.", ago(peer.last_sync * 1000).to_lowercase())
            } else {
                "Not synced yet.".to_owned()
            },
            th,
        ));
    }
    out = out.child(note(
        "Syncs by itself while 夜读 is open on both. To start one now, tap Sync now on the phone.",
        th,
    ));
    if let Some(other) = peer.differed {
        let names = missing(peer.prefs, other);
        let mut turn_on = peer.prefs.or(other);
        turn_on.progress = peer.prefs.progress | other.progress;
        let (id_on, id_off) = (peer.id.clone(), peer.id.clone());
        let keep = peer.prefs;
        out = out.child(
            ask(
                format!(
                    "Only one of the two devices had this on, so it didn’t sync: {}. Turn it on for both?",
                    names.join(", ")
                ),
                th,
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        small_button(("lan-differed-on", i), "Turn on", None, th).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.update_lan_peer_prefs(id_on.clone(), turn_on, cx);
                            }),
                        ),
                    )
                    .child(
                        small_button(("lan-differed-off", i), "Leave off", None, th).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.update_lan_peer_prefs(id_off.clone(), keep, cx);
                            }),
                        ),
                    ),
            ),
        );
    }
    if peer.wire < WIRE {
        let what = if peer.prefs.dict_bundles {
            "Also turn on Dictionaries on it, or they won’t sync."
        } else {
            "What you change here has to be changed on it too."
        };
        out = out.child(note(
            format!("{} has an older 夜读. Update it. {what}", peer.name),
            th,
        ));
    }
    let id = peer.id.clone();
    out.child(choices(
        app,
        &peer.id,
        peer.prefs,
        active.is_some(),
        move |this, prefs, cx| this.update_lan_peer_prefs(id.clone(), prefs, cx),
        th,
        cx,
    ))
}

fn pair_card(
    app: &YeduApp,
    srv: &crate::sync_backend::LanSyncServer,
    first: bool,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let new_code = left(
        small_button("lan-new-code", "New code", Some(Icon::Refresh), th)
            .on_click(cx.listener(|this, _, _, cx| this.refresh_lan_qr(cx))),
    );
    let title = |text: &'static str| {
        div()
            .text_size(gpui::rems(1.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.text)
            .child(text)
    };
    let heading = if first {
        "Pair your phone"
    } else {
        "Pair another phone"
    };
    let Some(pairing) = &srv.pairing else {
        return card(th)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(title(heading))
            .child(note(srv.status.clone(), th))
            .when_some(app.lan_error.clone(), |d, e| {
                d.child(note(e, th).text_color(th.red_ink))
            })
            .child(new_code);
    };
    let used = pairing.connected.load(std::sync::atomic::Ordering::Relaxed);
    let state = if used {
        srv.status_text()
    } else {
        let left = pairing
            .expires
            .saturating_duration_since(std::time::Instant::now())
            .as_secs();
        format!("The code works for another {}:{:02}.", left / 60, left % 60)
    };
    let words = hanstat_sync::lan::display_danmei_code(&srv.word_code);
    let copy = srv.word_code.replace('-', " ");
    let address = if srv.pairing_port == hanstat_sync::lan::DEFAULT_PAIRING_PORT {
        srv.ip.to_string()
    } else {
        format!("{}:{}", srv.ip, srv.pairing_port)
    };
    let mut text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(title(heading))
        .child(note(
            "On the phone, open 夜读 → Settings → Sync with a computer, and scan this code. Both need to be on the same Wi-Fi.",
            th,
        ))
        .child(
            div()
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(9.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .child(kicker("NO CAMERA? TYPE THESE WORDS", th.muted))
                        .child(
                            div()
                                .text_size(gpui::rems(15.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(words),
                        )
                        .child(note(format!("Address, if asked for: {address}"), th)),
                )
                .child(small_button("lan-copy-words", "Copy", Some(Icon::Copy), th).on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone()));
                        this.push_toast("Copied the three words", cx);
                    }),
                )),
        )
        .child(note(state, th))
        .when(!used, |d| d.child(new_code));
    if used {
        text = text.child(left(
            small_button("lan-pair-cancel", "Cancel", None, th).on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(srv) = &mut this.lan_server {
                        srv.cancel_pairing();
                    }
                    cx.notify();
                },
            )),
        ));
    }
    let networks = lan_ipv4_interfaces();
    if networks.len() > 1 && !used {
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.0))
            .child(note("Network:", th));
        for (i, (name, ip)) in networks.into_iter().enumerate() {
            row = row.child(
                chip(("lan-iface", i), format!("{name} · {ip}"), srv.ip == ip, th)
                    .on_click(cx.listener(move |this, _, _, cx| this.select_lan_ip(ip, cx))),
            );
        }
        text = text.child(row);
    }
    card(th)
        .p(px(20.0))
        .flex()
        .items_center()
        .gap(px(24.0))
        .child(render_qr_canvas(&srv.pairing_uri, 224.0, th))
        .child(text)
}

fn dropbox(app: &YeduApp, body: Div, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let connected = is_dropbox_connected();
    let cfg = &app.dropbox_config;
    let last = sync_status::last(DROPBOX);
    let sign_in = connected && last.as_ref().is_some_and(|r| !r.ok && r.needs_user);
    let mut top = card(th).p(px(20.0)).flex().flex_col().gap(px(12.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(gpui::rems(1.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child(match cfg.account_label.trim() {
                        "" => "Dropbox".to_owned(),
                        name => format!("Dropbox · {name}"),
                    }),
            )
            .child(pill_badge(
                if connected {
                    "Connected"
                } else {
                    "Not connected"
                },
                if connected { th.green } else { th.surface2 },
                if connected { th.green_ink } else { th.muted },
                th.dark,
            )),
    );
    if !connected {
        top = top.child(note(
            "Syncs all your devices, also when this computer is off. 夜读 only sees its own folder in your Dropbox.",
            th,
        ));
    }
    if let Some((text, part)) = crate::sync_backend::dropbox_activity() {
        let cancel =
            small_button("dbx-cancel", "Cancel", None, th).on_click(cx.listener(|_, _, _, cx| {
                crate::sync_backend::cancel_dropbox();
                cx.notify();
            }));
        top = top.child(running(text, part, cancel, th));
    } else if let Some(text) = &app.dropbox_status {
        top = top.child(note(text.clone(), th).text_color(th.mauve_ink));
    } else if connected {
        top = top.child(match &last {
            Some(last) => last_result(app, DROPBOX, last, th, cx),
            None => note("Not synced yet.", th),
        });
    }
    if let Some(space) = app.dropbox_ask_space {
        top = top.child(
            ask(
                format!(
                    "Your dictionaries need {} in Dropbox, and {} are free. Upload them?",
                    size_text(space.need),
                    size_text(space.free)
                ),
                th,
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        small_button("dbx-space-yes", "Upload them", Some(Icon::Upload), th)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.answer_dropbox_space(true, cx)),
                            ),
                    )
                    .child(
                        small_button("dbx-space-no", "Don’t sync dictionaries", None, th).on_click(
                            cx.listener(|this, _, _, cx| this.answer_dropbox_space(false, cx)),
                        ),
                    ),
            ),
        );
    }
    let mut buttons = div().flex().flex_wrap().items_center().gap(px(10.0));
    if !connected || sign_in {
        buttons = buttons.child(
            button(
                "dbx-connect",
                if connected {
                    "Sign in again…"
                } else {
                    "Connect Dropbox…"
                },
                Some(Icon::Cloud),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| this.connect_dropbox_pkce(cx))),
        );
    }
    if connected {
        let busy = app.dropbox_syncing;
        let auto = cfg.auto_sync;
        buttons = buttons
            .child(
                button(
                    "dbx-sync-now",
                    if busy { "Syncing…" } else { "Sync now" },
                    Some(Icon::Sync),
                    ButtonVariant::Primary,
                    busy,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.sync_dropbox_now(cx))),
            )
            .child(
                button(
                    "dbx-disconnect",
                    "Disconnect",
                    Some(Icon::SignOut),
                    ButtonVariant::Danger,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.disconnect_dropbox_ui(cx))),
            )
            .child(div().flex_1())
            .child(note("Sync by itself", th))
            .child(
                toggle_switch("dbx-auto", auto, th)
                    .tooltip(tip(
                        "When 夜读 starts, and now and then while it is open",
                        th.dark,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_dropbox_auto_sync(!auto, cx);
                    })),
            );
    }
    top = top.child(buttons);
    if !connected {
        return body.child(top);
    }
    let dropbox_busy = app.dropbox_syncing || crate::sync_backend::dropbox_activity().is_some();
    top = top.child(choices(
        app,
        DROPBOX,
        cfg.prefs,
        dropbox_busy,
        |this, prefs, cx| this.update_dropbox_prefs(prefs, cx),
        th,
        cx,
    ));
    body.child(top).child(cloud_books(app, th, cx))
}

fn cloud_books(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let cloud_ids: std::collections::HashSet<&str> = app
        .dropbox_cloud_books
        .iter()
        .map(|c| c.book_id.as_str())
        .collect();
    let local_only: Vec<(String, String, String)> = app
        .store
        .books
        .iter()
        .filter(|b| !cloud_ids.contains(b.id.as_str()) && b.path.is_file())
        .take(20)
        .map(|b| (b.id.clone(), b.title.clone(), b.format.clone()))
        .collect();
    let mut ccard = card(th).p(px(18.0)).flex().flex_col().gap(px(10.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(kicker(
                format!("BOOKS IN DROPBOX ({})", app.dropbox_cloud_books.len()),
                th.muted,
            ))
            .child(
                button(
                    "dbx-cloud-refresh",
                    if app.dropbox_cloud_loading {
                        "Loading…"
                    } else {
                        "Show the list"
                    },
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    app.dropbox_cloud_loading,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.refresh_dropbox_cloud_books(cx);
                })),
            ),
    );
    if app.dropbox_cloud_books.is_empty() {
        ccard = ccard.child(
            div()
                .text_size(gpui::rems(12.0 / 16.0))
                .text_color(th.muted)
                .child("See which books are in your Dropbox, and send or fetch single ones."),
        );
    } else {
        for (ci, entry) in app.dropbox_cloud_books.iter().take(30).enumerate() {
            let busy = app.dropbox_cloud_busy_id.as_deref() == Some(entry.book_id.as_str());
            let mb = entry.size_bytes as f64 / 1_048_576.0;
            let entry_c = entry.clone();
            ccard = ccard.child(
                div()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(7.0))
                    .bg(th.mantle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.text)
                                    .child(entry.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(th.muted)
                                    .child(format!("{} · {:.1} MB", entry.format, mb)),
                            ),
                    )
                    .child(if entry.local_present {
                        pill_shell(th.green, th.green_ink, th.dark)
                            .gap(px(4.0))
                            .child(icon(Icon::Confirm, 11.5, false, th.green_ink))
                            .child("In library")
                            .into_any_element()
                    } else {
                        button(
                            gpui::SharedString::from(format!("dbx-dl-book-{ci}")),
                            if busy { "Downloading…" } else { "Download" },
                            Some(Icon::Download),
                            ButtonVariant::Primary,
                            app.dropbox_cloud_busy_id.is_some(),
                            th,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.download_dropbox_cloud_book(entry_c.clone(), cx);
                        }))
                        .into_any_element()
                    }),
            );
        }
    }
    if !app.dropbox_cloud_books.is_empty() && !local_only.is_empty() {
        ccard = ccard.child(
            div()
                .pt(px(6.0))
                .border_t_1()
                .border_color(th.hairline)
                .child(kicker(
                    format!("ONLY ON THIS COMPUTER ({})", local_only.len()),
                    th.muted,
                )),
        );
        for (ui, (bid, title, fmt)) in local_only.into_iter().enumerate() {
            let busy = app.dropbox_cloud_busy_id.as_deref() == Some(bid.as_str());
            let bid_c = bid.clone();
            ccard = ccard.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(7.0))
                    .bg(th.mantle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.subtext1)
                            .child(format!("{title} ({fmt})")),
                    )
                    .child(
                        button(
                            gpui::SharedString::from(format!("dbx-ul-book-{ui}")),
                            if busy { "Uploading…" } else { "Upload" },
                            Some(Icon::Upload),
                            ButtonVariant::Secondary,
                            app.dropbox_cloud_busy_id.is_some(),
                            th,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.upload_local_book_to_dropbox(bid_c.clone(), cx);
                        })),
                    ),
            );
        }
    }
    ccard
}

fn conflicts(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let mut ccard = card(th)
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(kicker(
            format!(
                "READ ON BOTH DEVICES ({}): WHERE DO YOU WANT TO CONTINUE?",
                app.sync_conflicts.len()
            ),
            th.peach_ink,
        ));
    for (ci, conf) in app.sync_conflicts.iter().enumerate() {
        let bid_d = conf.book_id.clone();
        let bid_r = conf.book_id.clone();
        ccard = ccard.child(
            div()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(th.mantle)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .truncate()
                                .child(conf.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(th.muted)
                                .child(format!(
                                    "This computer: chapter {} · {}: chapter {}",
                                    conf.local_chapter, conf.source_device, conf.remote_chapter
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(
                            button(
                                ("cf-desk", ci),
                                "This computer",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .on_click({
                                let dev_d = conf.source_device.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.resolve_sync_conflict(
                                        bid_d.clone(),
                                        dev_d.clone(),
                                        false,
                                        cx,
                                    );
                                })
                            }),
                        )
                        .child(
                            button(
                                ("cf-rem", ci),
                                "Other device",
                                None,
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .on_click({
                                let dev_r = conf.source_device.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.resolve_sync_conflict(
                                        bid_r.clone(),
                                        dev_r.clone(),
                                        true,
                                        cx,
                                    );
                                })
                            }),
                        ),
                ),
        );
    }
    ccard
}

fn left_places(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let mut lcard = card(th)
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(kicker(
            format!("MOVED BY ANOTHER DEVICE ({})", app.left_places.len()),
            th.peach_ink,
        ));
    for (li, left) in app.left_places.iter().enumerate() {
        let bid_go = left.book_id.clone();
        let bid_dismiss = left.book_id.clone();
        let local_ch = left.place.locator.spine + 1;
        lcard = lcard.child(
            div()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(th.mantle)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.text)
                        .child(format!(
                            "《{}》: now at chapter {}, from {}. This computer was at chapter {}.",
                            left.title, left.chapter, left.device, local_ch
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(
                            button(
                                ("lp-back", li),
                                "Go back",
                                None,
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.go_back_to_left_place_ui(bid_go.clone(), cx);
                                },
                            )),
                        )
                        .child(
                            button(
                                ("lp-dismiss", li),
                                "Dismiss",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.dismiss_left_place(bid_dismiss.clone(), cx);
                                },
                            )),
                        ),
                ),
        );
    }
    lcard
}

/// The text of "Copy sync report".
fn report(app: &YeduApp) -> String {
    let last = |key: &str| {
        sync_status::last(key).map(|r| sync_report::LastResult {
            at: r.at,
            ok: r.ok,
            text: r.text,
            problems: r.problems,
            failures: r.failures,
            last_good: r.last_good,
        })
    };
    let peers = app.lan_server.as_ref().map(|s| s.paired_peers());
    let mut links: Vec<_> = peers
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let active = app
                .lan_server
                .as_ref()
                .and_then(|s| s.activity_of(&p.id))
                .map(crate::sync_backend::SyncActivity::text)
                .unwrap_or_default();
            sync_report::Link {
                alias: format!("Phone {}", i + 1),
                result: last(&p.id),
                name: p.name,
                app: p.app,
                wire: p.wire,
                auto: true,
                prefs: p.prefs,
                active,
                error: String::new(),
            }
        })
        .collect();
    if is_dropbox_connected() {
        let active = crate::sync_backend::dropbox_activity()
            .map(|(text, _)| text)
            .unwrap_or_default();
        links.push(sync_report::Link {
            alias: "Dropbox".to_owned(),
            auto: app.dropbox_config.auto_sync,
            prefs: app.dropbox_config.prefs,
            result: last(DROPBOX),
            active,
            ..Default::default()
        });
    }
    let dictionaries = hanstat::dict::bundle::list(&hanstat::dict::root());
    let bytes: u64 = dictionaries.iter().map(|d| d.bytes).sum();
    let report = sync_report::Report {
        app: hanstat::android_lan_core::transport::app_version(),
        system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        counts: vec![
            ("Books".to_owned(), app.store.books.len() as u64),
            ("Dictionaries".to_owned(), dictionaries.len() as u64),
            ("Dictionaries, MB".to_owned(), bytes / 1_000_000),
        ],
        links,
        dictionaries: dictionaries.into_iter().map(|d| d.title).collect(),
    };
    sync_report::text(&report, hanstat::android_lan_core::transport::now_ms())
}

fn render_qr_canvas(payload: &str, size_px: f32, th: &YeduTheme) -> Div {
    thread_local! {
        static QR_CACHE: std::cell::RefCell<Option<(String, Option<std::sync::Arc<QrCode>>)>> =
            const { std::cell::RefCell::new(None) };
    }
    let qr: Option<std::sync::Arc<QrCode>> = QR_CACHE.with(|c| {
        if let Some((k, v)) = c.borrow().as_ref()
            && k == payload
        {
            return v.clone();
        }
        let built = QrCode::encode_text(payload, QrCodeEcc::Medium)
            .ok()
            .map(std::sync::Arc::new);
        *c.borrow_mut() = Some((payload.to_owned(), built.clone()));
        built
    });
    let dark_fg: gpui::Hsla = gpui::rgba(0x11111bff).into();
    let light_bg: gpui::Hsla = gpui::rgba(0xffffffff).into();

    div()
        .flex_none()
        .w(px(size_px))
        .h(px(size_px))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(light_bg)
        .border_1()
        .border_color(with_alpha(th.mauve, 0.40))
        .child(
            canvas(
                move |_, _, _| (),
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let Some(code) = &qr else {
                        return;
                    };
                    let n = code.size();
                    if n <= 0 {
                        return;
                    }
                    let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
                    let cell = side / (n as f32);
                    let ox =
                        f32::from(bounds.origin.x) + ((f32::from(bounds.size.width) - side) * 0.5);
                    let oy =
                        f32::from(bounds.origin.y) + ((f32::from(bounds.size.height) - side) * 0.5);
                    for y in 0..n {
                        let y0 = (oy + y as f32 * cell).floor();
                        let y1 = (oy + (y + 1) as f32 * cell).ceil();
                        for x in 0..n {
                            if code.get_module(x, y) {
                                let x0 = (ox + x as f32 * cell).floor();
                                let x1 = (ox + (x + 1) as f32 * cell).ceil();
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(px(x0), px(y0)),
                                        size(px((x1 - x0).max(1.0)), px((y1 - y0).max(1.0))),
                                    ),
                                    dark_fg,
                                ));
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
}
