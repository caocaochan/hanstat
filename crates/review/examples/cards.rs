//! Looks at the cards of a folder that `anki_files import` filled.
//!
//! `cards check <folder>`: draws every card and says what is wrong with
//! which note type, and how long it took.
//! `cards show <folder> <note type> [n]`: a card as text.
//! `cards formulas <list> <out.png> [font]`: every line of the list drawn,
//! numbered from the top left, 8 in a row.

use hanstat_review::Store;
use hanstat_review::card::{self, Block, Drawn, Line, Place};
use hanstat_review::store::{Card, Kind, Note};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

type Fine = Result<(), Box<dyn std::error::Error>>;

fn line(l: &Line) -> String {
    let mut out = format!("{}{}", "  ".repeat(l.depth as usize), l.marker);
    if !l.marker.is_empty() {
        out.push(' ');
    }
    for s in &l.spans {
        let text = match &s.ruby {
            Some(r) => format!("{}({r})", s.text),
            None => s.text.clone(),
        };
        out += &match (&s.formula, &s.picture, s.sound) {
            (Some(f), ..) => format!("⟦{}⟧", f.tex),
            (_, Some(p), _) => format!("⟦picture {}⟧", p.name),
            (.., Some(n)) => format!("♪{n}"),
            _ if s.accent => format!("*{text}*"),
            _ => text,
        };
    }
    out
}

fn put(out: &mut String, pad: &str, s: &str) {
    *out += &format!("{pad}{s}\n");
}

fn blocks(of: &[Block], d: &Drawn, deep: usize, out: &mut String) {
    let pad = "    ".repeat(deep);
    for b in of {
        match b {
            Block::Word {
                lines,
                reading,
                pitch,
                sounds,
            } => {
                let reading: Vec<_> = reading
                    .iter()
                    .map(|t| format!("{}{}", t.text, if t.tone > 0 { "'" } else { "" }))
                    .collect();
                let falls: Vec<_> = pitch.iter().map(|p| p.falls).collect();
                let word: Vec<_> = lines.iter().map(line).collect();
                put(
                    out,
                    &pad,
                    &format!(
                        "WORD {} · {} · {falls:?} · ♪{sounds:?}",
                        word.join(" / "),
                        reading.join("|")
                    ),
                );
            }
            Block::Text { style, lines } => {
                for l in lines {
                    put(out, &pad, &format!("{style:?}: {}", line(l)));
                }
            }
            Block::Pictures { pictures } | Block::Split { pictures, .. } => {
                for p in pictures {
                    put(
                        out,
                        &pad,
                        &format!(
                            "PICTURE {} {}×{} {} masks {}{}",
                            p.name,
                            p.width,
                            p.height,
                            p.ending,
                            p.masks.len(),
                            if p.file.is_none() { " MISSING" } else { "" }
                        ),
                    );
                }
                if let Block::Split { blocks: inner, .. } = b {
                    blocks(inner, d, deep, out);
                }
            }
            Block::Pages { pages } => {
                for (i, p) in pages.iter().enumerate() {
                    *out += &format!("{pad}PAGE {}\n", i + 1);
                    blocks(&p.blocks, d, deep + 1, out);
                }
            }
            Block::Folds { folds } => {
                for f in folds {
                    *out += &format!("{pad}FOLD {} {}\n", f.title, f.note);
                    blocks(&f.blocks, d, deep + 1, out);
                }
            }
            Block::Gloss { title, at } => {
                put(out, &pad, &format!("GLOSS {title}"));
                for l in &d.glosses[*at] {
                    let text: String = l.spans.iter().map(|s| s.text.as_str()).collect();
                    let pad = "  ".repeat(l.depth as usize);
                    put(out, &pad, &format!("  {pad}{} {text}", l.marker));
                }
            }
            Block::Table { rows } => {
                for r in rows {
                    let cells: Vec<String> = r
                        .iter()
                        .map(|c| c.lines.iter().map(line).collect::<Vec<_>>().join(" / "))
                        .collect();
                    put(out, &pad, &format!("| {}", cells.join(" | ")));
                }
            }
            Block::Type => put(out, &pad, "TYPE"),
            Block::Rule => put(out, &pad, "--------"),
        }
    }
}

fn text(d: &Drawn) -> String {
    let mut out = String::from("QUESTION\n");
    blocks(&d.question, d, 1, &mut out);
    out += "ANSWER\n";
    blocks(&d.answer, d, 1, &mut out);
    out
}

fn formulas(list: &Path, out: &Path, font: Option<&String>) -> Fine {
    let list = std::fs::read_to_string(list)?;
    let fonts: Vec<_> = font.map(std::path::PathBuf::from).into_iter().collect();
    let fonts = std::sync::Arc::new(card::formula::Fonts::load(&fonts));
    let (wide, high, row) = (240, 72, 8);
    let rows = list.lines().count().div_ceil(row);
    let (w, h) = (wide * row, high * rows);
    let mut all = vec![0x22u8; w * h * 4];
    let mut times = vec![];
    for (i, tex) in list.lines().enumerate() {
        let from = Instant::now();
        let d = card::formula::draw(tex, false, 18.0, 0xffffff, 0xff8080, &fonts);
        times.push(from.elapsed());
        let Some(d) = d else {
            println!("{i} not drawn: {tex}");
            continue;
        };
        let (x0, y0) = (i % row * wide, i / row * high);
        for y in 0..(d.image.height as usize).min(high) {
            for x in 0..(d.image.width as usize).min(wide - 4) {
                let from = (y * d.image.width as usize + x) * 4;
                let to = ((y0 + y) * w + x0 + x) * 4;
                let p = &d.image.pixels[from..from + 4];
                for c in 0..3 {
                    let back = 0x22 * (255 - u32::from(p[3])) / 255;
                    all[to + c] = (u32::from(p[c]) + back) as u8;
                }
            }
        }
    }
    for p in all.chunks_mut(4) {
        p[3] = 255;
    }
    times.sort();
    println!(
        "{} formulas, median {:?}, p95 {:?}, max {:?}",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1]
    );
    let mut png = png::Encoder::new(std::fs::File::create(out)?, w as u32, h as u32);
    png.set_color(png::ColorType::Rgba);
    png.write_header()?.write_image_data(&all)?;
    Ok(())
}

fn main() -> Fine {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [what, folder, rest @ ..] = &args[..] else {
        return Err("cards check|show <folder> …".into());
    };
    let folder = Path::new(folder);
    if what == "formulas" {
        return formulas(folder, Path::new(&rest[0]), rest.get(1));
    }
    let store = Store::open(&folder.join("review.db"))?;
    let media = folder.join("media");
    let kinds: BTreeMap<i64, Kind> = Kind::all(&store)?.into_iter().map(|k| (k.id, k)).collect();
    let mut q = store.prepare("SELECT id FROM cards ORDER BY id")?;
    let ids: Vec<i64> = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let place = Place::default();
    let mut left = rest.get(1).map_or(1, |n| n.parse().unwrap_or(1));
    println!("{} cards, {} note types", ids.len(), kinds.len());
    #[derive(Default)]
    struct Seen {
        cards: u32,
        wrong: BTreeMap<&'static str, (u32, i64)>,
        times: Vec<Duration>,
    }
    let mut seen: BTreeMap<i64, Seen> = BTreeMap::new();
    let (start, mut said) = (Instant::now(), Instant::now());
    for (done, id) in ids.iter().enumerate() {
        let Some(c) = Card::read(&store, *id)? else {
            continue;
        };
        let Some(note) = Note::read(&store, c.note)? else {
            continue;
        };
        let kind = &kinds[&note.kind];
        if what == "show" && (rest.first() != Some(&kind.name) || left == 0) {
            continue;
        }
        let from = Instant::now();
        let d = card::draw(&store, &media, kind, &note, c.ord, &place)?;
        let took = from.elapsed();
        if what == "show" {
            println!("==== {id} ord {}\n{}", c.ord, text(&d));
            left -= 1;
            continue;
        }
        let s = seen.entry(kind.id).or_default();
        s.cards += 1;
        s.times.push(took);
        let all = text(&d);
        let mut wrong = |what, bad: bool| {
            if bad {
                s.wrong.entry(what).or_insert((0, *id)).0 += 1;
            }
        };
        wrong("empty question", d.question.is_empty());
        wrong("empty answer", d.answer.is_empty());
        wrong("missing picture", all.contains(" MISSING"));
        wrong(
            "missing sound",
            d.sounds.iter().any(|s| s.file.is_none() && s.say.is_none()),
        );
        wrong("guessed", d.guessed);
        for raw in [
            "{{", "}}", "[sound:", "</", "&nbsp;", "&lt;", "yd-", "\\yedu", "<div", "data-",
        ] {
            wrong(raw, all.contains(raw));
        }
        if said.elapsed() > Duration::from_secs(3) {
            said = Instant::now();
            let (n, all) = (done + 1, ids.len());
            let took = start.elapsed().as_secs_f32();
            let eta = took / n as f32 * (all - n) as f32;
            println!("{n}/{all} {}% {took:.0} s, {eta:.0} s left", n * 100 / all);
        }
    }
    for (id, mut s) in seen {
        s.times.sort();
        let at = |p: usize| s.times[(s.times.len() - 1) * p / 100].as_secs_f64() * 1e3;
        println!(
            "{}: {} cards, median {:.2} ms, p95 {:.2} ms, max {:.1} ms",
            kinds[&id].name,
            s.cards,
            at(50),
            at(95),
            at(100)
        );
        for (what, (n, first)) in s.wrong {
            println!("    {what}: {n}, such as card {first}");
        }
    }
    Ok(())
}
