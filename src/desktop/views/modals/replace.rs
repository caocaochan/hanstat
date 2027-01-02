//! "Replace the file of a book": what stays, and where the place goes.

use super::*;
use crate::app::replace_ui::Compared;
use crate::components::toggle_switch;
use hanstat_reading_core::realign::Found;

/// What the dialog says about the two files, one fact a line.
fn facts(c: &Compared, name: &str) -> Vec<String> {
    let (was, is) = &c.format;
    let mut file = format!("New file: {name}");
    if let Some((before, now)) = c.chapters() {
        file += &format!(", {now} chapters (was {before})");
    }
    if was != is {
        file += &format!(", {is} instead of {was}");
    }
    let mut out = vec![file];
    out.push(match c.shared() {
        Some(s) => {
            // 100% only when nothing is missing.
            let percent = (s * 100.).floor() as u32;
            format!("{percent}% of the old text is in the new file")
        }
        None => "The old file can’t be read, so the texts can’t be compared".into(),
    });
    if let Some((a, b)) = c.lang {
        out.push(format!("Language: {} instead of {}", b.name(), a.name()));
    }
    if let Some((chapter, how)) = &c.place {
        out.push(match how {
            None => format!("Your place: {chapter}, where you last read the other book"),
            Some(Found::Same) => format!("Your place: {chapter}, at the same text"),
            Some(Found::Near) => format!("Your place: {chapter}, at nearly the same spot"),
            Some(Found::Rough) => format!("Your place: about {chapter}"),
        });
    }
    match c.notes {
        (_, 0) => {}
        (1, 1) => out.push("Notes and bookmarks: 1 found".to_owned()),
        (found, all) if found == all => out.push(format!("Notes and bookmarks: all {all} found")),
        (found, all) => out.push(format!(
            "Notes and bookmarks: {found} of {all} found, the others go to the nearest spot"
        )),
    }
    out
}

pub(super) fn render(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let Some(r) = &app.replace_file else {
        return div();
    };
    let line = |text: String| {
        div()
            .text_size(th.sz(13.0))
            .line_height(th.sz(20.0))
            .child(text)
    };
    let mut body = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .text_color(th.subtext1)
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.text)
                .child(r.title.clone()),
        );
    let mut ready = None;
    match &r.found {
        None => body = body.child(line(format!("Comparing it with {}…", r.name))),
        Some(Err(e)) => body = body.child(line(e.clone()).text_color(th.red_ink)),
        Some(Ok(c)) => {
            ready = Some(c);
            if c.other_book() {
                let warning = "This looks like a different book.";
                body = body.child(line(warning.into()).text_color(th.red_ink));
            }
            for fact in facts(c, &r.name) {
                body = body.child(line(fact));
            }
            if let Some(title) = &c.in_library {
                body = body.child(line(format!(
                    "This file is already in your Library as “{title}”. The two books become one, with the history of both."
                )));
            }
            body = body.child(line(
                "Reading time, dates, read mark, series, your title and cover, and custom fields stay. The Library’s copy of the old file is deleted."
                    .into(),
            ));
            if r.has_words {
                let on = r.update_words;
                body = body.child(
                    div()
                        .id("replace-words")
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(r) = app.replace_file.as_mut() {
                                r.update_words = !r.update_words;
                                cx.notify();
                            }
                        }))
                        .child(toggle_switch("replace-words-switch", on, th))
                        .child(line("Update the known words from the new file".into())),
                );
            }
        }
    }
    let cancel = button(
        "replace-cancel",
        if matches!(r.found, Some(Err(_))) {
            "Close"
        } else {
            "Cancel"
        },
        None,
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)));
    let footer = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(8.0))
        .child(cancel)
        .when_some(ready, |d, c| {
            let label = if c.in_library.is_some() {
                "Combine"
            } else {
                "Replace"
            };
            let look = if c.other_book() {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Primary
            };
            let go = button("replace-go", label, Some(Icon::Refresh), look, false, th);
            d.child(go.on_click(cx.listener(|app, _, _, cx| app.confirm_replacement(cx))))
        });
    let close = icon_button("replace-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)));
    modal_frame(
        500.0,
        None,
        "Replace file",
        None,
        close.into_any_element(),
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}
