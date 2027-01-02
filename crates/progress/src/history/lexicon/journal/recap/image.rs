//! The picture of a recap. Its shapes and words are laid out here, and a client
//! only paints them, so the preview is the picture that gets saved. Whatever is
//! switched off is never put in, and nothing else describes the picture.
use super::*;

const WIDTH: i32 = 1080;
const HEIGHT: i32 = 1350;
const EDGE: i32 = 72;
pub(super) const THEMES: [(&str, &str); 8] = [
    ("Night", "yedu-night"),
    ("Day", "yedu-day"),
    ("Matcha Linen", "matcha-linen"),
    ("Apricot Tea", "apricot-tea"),
    ("Latte", "catppuccin-latte"),
    ("Frappé", "catppuccin-frappe"),
    ("Macchiato", "catppuccin-macchiato"),
    ("Mocha", "catppuccin-mocha"),
];
/// What may be shown, all off until chosen.
const PARTS: [(&str, &str); 3] = [
    ("card_covers", "Covers"),
    ("card_titles", "Book titles"),
    ("card_words", "Words"),
];

fn hex(n: u32) -> String {
    format!("#{n:06x}")
}
pub(super) fn draw(x: &Ctx, s: &Shelf, f: &Facts, r: &Report, p: Period) -> Value {
    let on = |k: &str| x.v[k] == true;
    let chosen = x.text("card_theme", "Night");
    let id = THEMES
        .iter()
        .find(|t| t.0 == chosen)
        .unwrap_or(&THEMES[0])
        .1;
    let t = hanstat_reading_core::theme::reader_theme_by_id(id);
    let mut d = vec![];
    let rect = |x: i32, y: i32, w: i32, h: i32, round: i32, fill: u32, a: f64| json!({"rect":[x,y,w,h],"round":round,"fill":hex(fill),"alpha":a});
    let text = |s: &str, x: i32, y: i32, w: i32, size: i32, bold: bool, fill: u32| json!({"text":s,"x":x,"y":y,"w":w,"size":size,"bold":bold,"fill":hex(fill)});
    let inner = WIDTH - 2 * EDGE;
    d.push(text(
        &format!("{} · reading recap", x.l.spec().name),
        EDGE,
        64,
        inner,
        30,
        false,
        t.muted,
    ));
    d.push(text(&p.name(), EDGE, 104, inner, 76, true, t.ink));
    let mut y = 206;
    let name = x
        .text("card_name", "")
        .trim()
        .chars()
        .take(40)
        .collect::<String>();
    if !name.is_empty() {
        d.push(text(&name, EDGE, y, inner, 34, false, t.accent));
        y += 54
    }
    if p.running() {
        d.push(text(
            &format!("until {}", date(p.until)),
            EDGE,
            y,
            inner,
            28,
            false,
            t.muted,
        ));
        y += 46
    }
    y += 14;
    // Up to six figures, two rows of three.
    let mut stats = vec![];
    if r.read.any() {
        stats.push((
            duration(r.read.ms + r.read.heard_ms),
            if r.read.heard_ms > 0 {
                "reading and listening"
            } else {
                "reading"
            }
            .to_owned(),
        ));
        stats.push((
            count((r.read.units + r.read.heard) as u64),
            x.l.spec().count_unit.plural().to_owned(),
        ));
        stats.push((
            r.days.to_string(),
            if r.days == 1 { "day" } else { "days" }.to_owned(),
        ));
    }
    for &(m, n, _) in &r.totals {
        if n > 0
            && matches!(
                m,
                Measure::Finished | Measure::Known | Measure::Mature | Measure::Goals
            )
        {
            let name = f.text(m, n);
            stats.push((
                count(n as u64),
                name.split_once(' ')
                    .map_or(String::new(), |v| v.1.to_owned()),
            ))
        }
    }
    let gap = 24;
    let w = (inner - 2 * gap) / 3;
    for (i, (n, name)) in stats.iter().take(6).enumerate() {
        let (left, top) = (EDGE + (i as i32 % 3) * (w + gap), y + (i as i32 / 3) * 160);
        d.push(rect(left, top, w, 136, 22, t.bar, 1.));
        d.push(text(n, left + 22, top + 24, w - 44, 44, true, t.accent));
        d.push(text(name, left + 22, top + 84, w - 44, 25, false, t.subtle))
    }
    y += (stats.len().min(6) as i32 + 2) / 3 * 160 + 16;
    // The days, as on the calendar.
    let shades = calendar::shades(f, Measure::Time);
    let ws = board::week_start(x);
    let lead = board::week_offset(p.from, ws) as i32;
    let n = p.to - p.from + 1;
    let (cell, space, columns) = if p.year { (13, 4, 53) } else { (30, 8, 0) };
    for i in 0..n {
        let k = i + lead;
        let (cx, cy) = if p.year { (k / 7, k % 7) } else { (i % 31, 0) };
        let day = p.from + i;
        let l = f
            .value(Measure::Time, day)
            .map_or(0, |v| calendar::level(shades, v)) as f64;
        let left = if columns > 0 {
            EDGE + cx * (cell + space)
        } else {
            EDGE + cx * (inner / 31)
        };
        let size = if columns > 0 {
            cell
        } else {
            inner / 31 - space
        };
        d.push(if l > 0. && day <= p.until {
            rect(
                left,
                y + cy * (cell + space),
                size,
                cell,
                5,
                t.accent,
                0.25 + 0.1875 * l,
            )
        } else {
            rect(left, y + cy * (cell + space), size, cell, 5, t.muted, 0.16)
        })
    }
    y += if p.year { 7 * (cell + space) } else { cell } + 34;
    // Covers, or as many plain books.
    let foot = HEIGHT - 96;
    let mut lines = vec![];
    // The finished books first, most read first, so the titles name the first covers.
    let done = r
        .finished
        .iter()
        .map(|i| s.books[*i].info.id.as_str())
        .collect::<Set<_>>();
    let (mut books, rest): (Vec<_>, Vec<_>) = r
        .books
        .iter()
        .map(|b| b.0.as_str())
        .partition(|id| done.contains(id));
    books.extend(rest);
    if on("card_titles") {
        // A book may be finished without recorded reading. It has no cover here, but a name.
        let unread = done.iter().filter(|id| !books.contains(id));
        lines.extend(
            books
                .iter()
                .chain(unread)
                .filter_map(|id| title(x, s, id))
                .take(4)
                .map(|t| (t, true)),
        );
    }
    if on("card_words") && !(r.met.is_empty() && r.looked.is_empty()) {
        let v = if r.met.is_empty() { &r.looked } else { &r.met };
        lines.push((
            v.iter()
                .take(8)
                .map(|w| w.0.as_str())
                .collect::<Vec<_>>()
                .join(" · "),
            false,
        ))
    }
    let below = lines.len() as i32 * 46;
    let room = foot - y - below - 20;
    let shown = books.len().min(if room > 420 { 12 } else { 6 });
    if shown > 0 && room > 120 {
        let across = 6;
        let down = (shown as i32 + across - 1) / across;
        let w = ((inner - (across - 1) * 18) / across).min((room / down - 18) * 2 / 3);
        for (i, id) in books.iter().take(shown).enumerate() {
            let (left, top) = (
                EDGE + (i as i32 % across) * (w + 18),
                y + (i as i32 / across) * (w * 3 / 2 + 18),
            );
            let tint = t.words[i % 5];
            let mut c = rect(left, top, w, w * 3 / 2, 10, tint, 0.55);
            if on("card_covers") {
                c["cover"] = json!(id)
            } else {
                d.push(c);
                c = rect(left + 12, top, 4, w * 3 / 2, 0, t.page, 0.35);
            }
            d.push(c)
        }
        y += down * (w * 3 / 2 + 18) + 14
    }
    for (label, bold) in lines {
        if y + 40 > foot {
            break;
        }
        d.push(text(
            &label,
            EDGE,
            y,
            inner,
            31,
            bold,
            if bold { t.ink } else { t.subtle },
        ));
        y += 46
    }
    d.push(text("夜读", EDGE, HEIGHT - 76, 300, 30, true, t.muted));
    if books.len() > shown && shown > 0 {
        d.push(json!({"text":plural(books.len(), "book"),"x":WIDTH/2,"y":HEIGHT-76,"w":WIDTH/2-EDGE,"size":28,"bold":false,"fill":hex(t.muted),"end":true}))
    }
    json!({"w":WIDTH,"h":HEIGHT,"back":hex(t.page),"draw":d})
}
pub(super) fn show(x: &Ctx, s: &Shelf, f: &Facts, r: &Report, p: Period, rows: &mut Vec<Value>) {
    rows.push(head("Picture to share"));
    let making = x.v["card"] == true;
    rows.push(buttons(vec![button(
        if making {
            "Hide picture"
        } else {
            "Make a picture"
        },
        json!({"card":(!making).then_some(true)}),
        making,
    )]));
    if !making {
        return;
    }
    rows.push(line("Totals only, until you add more. The picture is saved exactly as it looks here. It leaves this device only when you share it."));
    rows.push(json!({"label":"Show","buttons":PARTS.iter().map(|(k,l)|{let on=x.v[*k]==true;button(l,json!({(*k):!on}),on)}).collect::<Vec<_>>()}));
    if x.v["card_words"] == true && r.met.is_empty() && r.looked.is_empty() {
        rows.push(line(
            "No words were recorded in this period, so the picture shows none.",
        ))
    }
    rows.push(input(
        "card_name",
        "Your name, optional",
        x.text("card_name", ""),
        "text",
    ));
    rows.push(choices(x.v, "card_theme", &THEMES.map(|t| t.0)));
    let mut said = vec![p.name()];
    if r.read.any() {
        said.push(duration(r.read.ms + r.read.heard_ms))
    }
    rows.push(json!({"image":draw(x, s, f, r, p),"name":format!("夜读 {}.png",p.name()),"label":format!("Picture of the recap · {}",said.join(" · "))}))
}
