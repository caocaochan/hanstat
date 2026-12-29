//! Frequency bands: how much of the commonest words you know.
//!
//! A band is a range of ranks in one fixed source. Ties share the best rank, so a
//! band can hold a few more words than its name says, and its real size is always
//! shown. Spellings of one word are one entry. **Entries known** divides words by
//! words. **Running text** is weighted by how often your Library uses each word.
//!
//! Sources are bundled lists, a file or installed dictionary you choose, and a
//! frozen count of your Library. Nothing is downloaded.
use super::{
    known::{BASES, Basis, Known},
    levels::{PARTS, standing},
    shelf::Shelf,
    ui::*,
    *,
};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::vocab::{self, Curriculum};
use hanstat_stats::stats::format_int_commas as count;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(super) struct Entry {
    pub keys: Vec<String>,
    pub rank: u32,
}
#[derive(Debug)]
struct Source {
    id: String,
    name: String,
    note: String,
    words: Arc<Vec<Entry>>,
}
fn pack(raw: &[u8]) -> Result<Vec<u8>> {
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    z.write_all(raw)?;
    Ok(z.finish()?)
}
fn unpack(raw: &[u8]) -> Result<Vec<u8>> {
    let mut out = vec![];
    flate2::read::ZlibDecoder::new(raw)
        .take(LIMIT as u64 * 4)
        .read_to_end(&mut out)?;
    Ok(out)
}
/// Bytes of a list file.
const LIMIT: usize = 64 << 20;
const NUMBERS: [&str; 3] = ["Detect", "Ranks", "Counts"];

#[derive(Default, Debug)]
pub(super) struct Parsed {
    pub words: Vec<Entry>,
    pub lines: usize,
    /// Lines without a word or, in a list with numbers, without a number.
    pub skipped: usize,
    /// Spellings or repeated lines of a word already listed.
    pub merged: usize,
    /// Entries that share a rank with another.
    pub tied: usize,
    pub numbers: &'static str,
}
/// Rank, smaller is commoner, from values already in order.
fn rank(mut all: Vec<(f64, Vec<String>)>) -> (Vec<Entry>, usize) {
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Entry> = Vec::with_capacity(all.len());
    let mut tied = 0;
    let mut last = f64::NAN;
    for (i, (v, keys)) in all.into_iter().enumerate() {
        let same = v == last;
        tied += usize::from(same);
        let rank = if same { out[i - 1].rank } else { i as u32 + 1 };
        last = v;
        out.push(Entry { keys, rank })
    }
    (out, tied)
}
pub(super) fn parse(l: Lang, text: &str, numbers: &str) -> Result<Parsed> {
    let mut norm = hanstat_reading_core::chars::NormStats::default();
    let mut out = Parsed::default();
    let mut rows = vec![];
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for raw in text.lines() {
        let raw = raw.trim();
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        out.lines += 1;
        if out.lines > 1_000_000 {
            return Err("This list is too long. Keep the first million lines.".into());
        }
        let parts: Vec<&str> = if raw.contains('\t') {
            raw.split('\t').collect()
        } else if raw.contains([',', ';']) {
            raw.split([',', ';']).collect()
        } else if l.is_latin() {
            // "of course" is one entry, "the 22038615" is a word and a count.
            match raw.rsplit_once(char::is_whitespace) {
                Some((a, b)) if b.parse::<f64>().is_ok() => vec![a, b],
                _ => match raw.split_once(char::is_whitespace) {
                    Some((a, b)) if a.parse::<f64>().is_ok() => vec![a, b],
                    _ => vec![raw],
                },
            }
        } else {
            raw.split_whitespace().collect()
        };
        let mut word = None;
        let mut value = None;
        for p in parts {
            let p = p.trim().trim_matches('"').trim();
            match p.parse::<f64>() {
                Ok(n) if n.is_finite() => value = value.or(Some(n)),
                _ if word.is_none() && !p.is_empty() => {
                    let clean = hanstat_reading_core::knowledge::clean_field(p, &mut norm);
                    let key = known::key(l, clean.trim());
                    if !key.is_empty() && key.len() <= 256 && key.chars().any(char::is_alphabetic) {
                        word = Some(key)
                    }
                }
                _ => {}
            }
        }
        match word {
            Some(w) => rows.push((w, value)),
            None => out.skipped += 1,
        }
    }
    let with = rows.iter().filter(|r| r.1.is_some()).count();
    let numbered = with * 2 > rows.len();
    if numbered {
        out.skipped += rows.len() - with;
        rows.retain(|r| r.1.is_some());
    }
    let up = rows.windows(2).filter(|p| p[0].1 < p[1].1).count();
    let down = rows.windows(2).filter(|p| p[0].1 > p[1].1).count();
    let distinct = rows
        .iter()
        .filter_map(|r| r.1.map(f64::to_bits))
        .collect::<std::collections::HashSet<_>>()
        .len();
    let least = rows.iter().filter_map(|r| r.1).fold(f64::MAX, f64::min);
    out.numbers = if !numbered {
        "Line order"
    } else if numbers == "Ranks" || numbers == "Counts" {
        NUMBERS[1 + usize::from(numbers == "Counts")]
    } else if up > down * 9 {
        "Ranks"
    } else if down > up * 9 {
        "Counts"
    } else if (0. ..=1.).contains(&least) && distinct * 10 > rows.len() * 9 {
        // Every value once, from the first place on, in another order.
        "Ranks"
    } else {
        "Counts"
    };
    // A word can be listed in both scripts, or once per reading.
    let mut best = std::collections::HashMap::<String, f64>::new();
    for (i, (w, v)) in rows.into_iter().enumerate() {
        let v = v.unwrap_or(i as f64);
        match best.entry(w) {
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(v);
            }
            std::collections::hash_map::Entry::Occupied(mut e) => {
                out.merged += 1;
                let now = *e.get();
                e.insert(if out.numbers == "Counts" {
                    now + v
                } else {
                    now.min(v)
                });
            }
        }
    }
    let sign = if out.numbers == "Counts" { -1. } else { 1. };
    let mut all = best
        .into_iter()
        .map(|(w, v)| (v * sign, vec![w]))
        .collect::<Vec<_>>();
    // Equal values keep one order everywhere.
    all.sort_by(|a, b| a.1.cmp(&b.1));
    (out.words, out.tied) = rank(all);
    if out.words.is_empty() {
        return Err(
            "No words found. Use one word per line, with an optional rank or count.".into(),
        );
    }
    Ok(out)
}
static BUNDLED_KEPT: Mutex<Vec<(Lang, Arc<Vec<Entry>>)>> = Mutex::new(vec![]);
static OPEN_KEPT: Mutex<Option<(String, Arc<Vec<Entry>>)>> = Mutex::new(None);
pub(super) fn trim_memory() {
    BUNDLED_KEPT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    *OPEN_KEPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
/// Lists that come with the app.
fn bundled(l: Lang) -> Option<Source> {
    let (name, note) = match l {
        Lang::Ja => ("Jiten, novels", "Jiten novel ranks, bundled"),
        Lang::En | Lang::De | Lang::Es | Lang::Id => (
            "wordfreq",
            "The 18,000 commonest words by wordfreq, bundled",
        ),
        Lang::Fr => (
            "Lexique, books",
            "The 18,000 commonest words in books by Lexique 3.83, bundled",
        ),
        _ => return None,
    };
    let mut kept = BUNDLED_KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let words = match kept.iter().find(|x| x.0 == l) {
        Some((_, w)) => w.clone(),
        None => {
            let mut by = vec![];
            if l == Lang::Ja {
                // Rare words share ranks by the thousand, so a shared rank does
                // not say that two keys are one word.
                by.extend(
                    hanstat_reading_core::jiten::all()
                        .map(|(n, k)| (f64::from(n), vec![known::key(l, k)])),
                )
            } else {
                let list = Curriculum::for_european(l).ok_or("Unknown language").ok()?;
                let mut seen = std::collections::HashSet::new();
                for (i, (_, w)) in vocab::entries(list).iter().enumerate() {
                    let k = known::key(l, w);
                    if seen.insert(k.clone()) {
                        by.push((i as f64, vec![k]));
                    }
                }
            }
            let words = Arc::new(rank(by).0);
            kept.push((l, words.clone()));
            words
        }
    };
    Some(Source {
        id: "bundled".into(),
        name: name.into(),
        note: note.into(),
        words,
    })
}
/// Saved sources: id, name, note. Without the words.
fn saved(x: &Ctx) -> Result<Vec<(String, String, String)>> {
    Ok(x.c
        .prepare("SELECT id,name,note FROM ranks WHERE lang=? AND id NOT LIKE 'staged/%' ORDER BY day,id")?
        .query_map([x.lang], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
fn open_(x: &Ctx, id: &str) -> Result<Option<Source>> {
    if id == "bundled" {
        return Ok(bundled(x.l));
    }
    let row: Option<(String, String, String)> =
        x.c.query_row(
            "SELECT name,note,version FROM ranks WHERE id=? AND lang=?",
            [id, x.lang],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((name, note, version)) = row else {
        return Ok(None);
    };
    let mut kept = OPEN_KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let words = match kept.as_ref().filter(|k| k.0 == version) {
        Some((_, w)) => w.clone(),
        None => {
            let raw: Vec<u8> =
                x.c.query_row("SELECT body FROM ranks WHERE id=?", [id], |r| r.get(0))?;
            let words = Arc::new(serde_json::from_slice::<Vec<Entry>>(&unpack(&raw)?)?);
            *kept = Some((version, words.clone()));
            words
        }
    };
    Ok(Some(Source {
        id: id.into(),
        name,
        note,
        words,
    }))
}
fn save(x: &Ctx, name: &str, kind: &str, note: &str, words: &[Entry]) -> Result<String> {
    let raw = serde_json::to_vec(words)?;
    // The same words in the same order are the same source.
    let version = digest([raw.as_slice(), x.lang.as_bytes()].concat())[..16].to_owned();
    let id = format!("{}/{version}", x.lang);
    x.c.execute(
        "INSERT OR REPLACE INTO ranks VALUES(?,?,?,?,?,?,?,?,?)",
        params![
            id,
            x.lang,
            name,
            kind,
            version,
            x.today,
            words.len() as i64,
            note,
            pack(&raw)?
        ],
    )?;
    Ok(id)
}
fn staged(x: &Ctx) -> Result<Option<(String, String)>> {
    let row: Option<(String, Vec<u8>)> =
        x.c.query_row(
            "SELECT name,body FROM ranks WHERE id=?",
            [format!("staged/{}", x.lang)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(n, b)| Ok((n, String::from_utf8(unpack(&b)?)?)))
        .transpose()
}
pub(super) fn command(x: &Ctx, s: Option<&Shelf>, cmd: &Value) -> Result<Option<Value>> {
    let stage = format!("staged/{}", x.lang);
    Ok(Some(match field(cmd, "do", "") {
        "ranks" => {
            let read;
            let text = match cmd["path"].as_str() {
                Some(path) => {
                    if std::fs::metadata(path)?.len() > LIMIT as u64 {
                        return Err("This file is larger than 64 MB.".into());
                    }
                    let bytes = std::fs::read(path)?;
                    read = hanstat_reading_core::extract::txt::decode(
                        &bytes,
                        hanstat_reading_core::extract::EncodingChoice::Auto,
                    )
                    .0;
                    read.as_str()
                }
                None => cmd["text"].as_str().ok_or("Missing file")?,
            };
            if text.len() > LIMIT {
                return Err("This file is larger than 64 MB.".into());
            }
            let numbers = field(cmd, "numbers", NUMBERS[0]);
            parse(x.l, text, numbers)?;
            let name = field(cmd, "name", "Word list")
                .chars()
                .take(80)
                .collect::<String>();
            x.c.execute(
                "INSERT OR REPLACE INTO ranks VALUES(?,?,?,'staged',?,?,0,'',?)",
                params![
                    stage,
                    x.lang,
                    name,
                    digest(text),
                    x.today,
                    pack(text.as_bytes())?
                ],
            )?;
            json!({"numbers":numbers,"open":""})
        }
        "ranks_keep" => {
            let (name, text) = staged(x)?.ok_or("Choose the file again.")?;
            let p = parse(x.l, &text, x.text("numbers", NUMBERS[0]))?;
            let note = format!(
                "{} · added {} · {}",
                name,
                date(x.today),
                match p.numbers {
                    "Counts" => "ranked by its counts",
                    "Ranks" => "its own ranks",
                    _ => "ranked by line",
                }
            );
            let id = save(
                x,
                name.rsplit_once('.').map_or(&*name, |n| n.0),
                "file",
                &note,
                &p.words,
            )?;
            x.c.execute("DELETE FROM ranks WHERE id=?", [stage])?;
            json!({"ranks":id,"numbers":null})
        }
        "ranks_discard" => {
            x.c.execute("DELETE FROM ranks WHERE id=?", [stage])?;
            json!({"numbers":null})
        }
        "ranks_library" => {
            let u = s.ok_or("Library analysis is still loading")?.used();
            let mut all = u
                .words
                .iter()
                .filter(|(_, e)| !e.name && e.count > 0)
                .map(|(k, e)| (-(e.count as f64), vec![k.to_string()]))
                .collect::<Vec<_>>();
            if all.is_empty() {
                return Err("No analysed books to count.".into());
            }
            all.sort_by(|a, b| a.1.cmp(&b.1));
            let note = format!(
                "{} running words in {}, counted {}. New books do not change it",
                count(u.tokens),
                plural(u.books, "book"),
                date(x.today)
            );
            let id = save(
                x,
                &format!("Library, {}", date(x.today)),
                "library",
                &note,
                &rank(all).0,
            )?;
            json!({"ranks":id})
        }
        "ranks_drop" => {
            x.c.execute(
                "DELETE FROM ranks WHERE id=? AND lang=?",
                [required(cmd, "id")?, x.lang],
            )?;
            json!({"ranks":"","confirm":""})
        }
        _ => return Ok(None),
    }))
}
const TOPS: [u32; 4] = [1000, 5000, 10_000, 20_000];
/// `2000-6000`, or `3000` for the first 3,000.
fn range(s: &str) -> Option<(u32, u32)> {
    let s = s.replace([',', ' '], "").replace('–', "-");
    let (a, b) = match s.split_once('-') {
        Some((a, b)) => (a.parse().ok()?, b.parse().ok()?),
        None => (1, s.parse().ok()?),
    };
    (a >= 1 && a <= b && b <= 1_000_000).then_some((a, b))
}
#[derive(Default)]
struct Band {
    n: [usize; 3],
    tokens: u64,
    known: u64,
    then: usize,
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    if let Some((name, text)) = staged(x)? {
        return preview(x, &name, &text, rows);
    }
    let own = saved(x)?;
    let mut ids = vec![];
    ids.extend(bundled(x.l).map(|b| (b.id, b.name)));
    ids.extend(own.iter().map(|o| (o.0.clone(), o.1.clone())));
    let chosen = x.text("ranks", "");
    let id = ids
        .iter()
        .find(|i| i.0 == chosen)
        .or(ids.first())
        .map(|i| i.0.clone());
    let mut add = vec![
        action("Import a file", "ranks_file"),
        send("Count my Library now", json!({"do":"ranks_library"})),
    ];
    add.extend(x.v["rank_dicts"].as_array().into_iter().flatten().filter_map(|d| {
        Some(json!({"label":format!("Use {}",d["title"].as_str()?),"send":{"do":"ranks_dict","dict":d["id"]}}))
    }));
    let Some(src) = id.as_deref().map(|id| open_(x, id)).transpose()?.flatten() else {
        rows.push(head("Choose a frequency list"));
        rows.push(line("This language has no bundled list. Import a file with one word per line and an optional rank or count, or count the books in your Library."));
        rows.push(buttons(add.clone()));
        return Ok(words::no_ranks(&add));
    };
    let by = BASES
        .iter()
        .find(|b| b.0 == x.text("ranks_by", "all"))
        .unwrap_or(&BASES[1]);
    let k = Known::by(
        x.c,
        x.lang,
        x.today,
        Basis::parse(by.0).unwrap_or(Basis::All),
    )?;
    let u = s.used();
    let since =
        hanstat_stats::stats::parse_ymd(x.text("since", "").trim()).filter(|d| *d < x.today);
    let custom = range(x.text("range", ""));
    let steps = x.text("bands", "Top") != "Separate";
    let mut bands = vec![];
    let mut from = 1;
    let last = src.words.last().map_or(0, |w| w.rank);
    for t in TOPS {
        if from > last {
            break;
        }
        bands.push((if steps { 1 } else { from }, t));
        from = t + 1;
    }
    bands.extend(custom);
    let picked = x.text("open", "").strip_prefix("band:").and_then(range);
    if let Some(b) = picked {
        bands = vec![b]
    }
    let mut sums = bands.iter().map(|_| Band::default()).collect::<Vec<_>>();
    let mut inside = vec![];
    let mut ranked = Set::new();
    for e in src.words.iter() {
        let st = standing(&k, &e.keys);
        let mut tokens = 0;
        for key in &e.keys {
            if let Some((key, w)) = u.words.get_key_value(key.as_str()).filter(|w| !w.1.name)
                && ranked.insert(&**key)
            {
                tokens += w.count
            }
        }
        let then = since.is_some_and(|d| e.keys.iter().any(|w| k.on(w, d)));
        for (b, sum) in bands.iter().zip(&mut sums) {
            if (b.0..=b.1).contains(&e.rank) {
                sum.n[st] += 1;
                sum.tokens += tokens;
                sum.known += if st == 0 { tokens } else { 0 };
                sum.then += usize::from(then);
            }
        }
        if picked.is_some_and(|b| (b.0..=b.1).contains(&e.rank)) {
            inside.push((e, st, tokens))
        }
    }
    let name = |b: &(u32, u32)| {
        if b.0 == 1 {
            format!("Top {}", count(b.1.into()))
        } else {
            format!("{} to {}", count(b.0.into()), count(b.1.into()))
        }
    };
    let share = |n: u64| 100. * n as f64 / u.tokens.max(1) as f64;
    let facts = |b: &Band| {
        let all = b.n.iter().sum::<usize>().max(1);
        let mut t = format!(
            "{} of {} known, {:.1}%",
            count(b.n[0] as u64),
            plural(b.n.iter().sum(), "word"),
            100. * b.n[0] as f64 / all as f64
        );
        if u.tokens > 0 {
            t += &format!(
                " · {:.1}% of your Library's running text, {:.1}% known",
                share(b.tokens),
                share(b.known)
            )
        }
        if let Some(d) = since {
            t += &format!(
                "\n{} on {} ({:.1}%), now {:+}",
                count(b.then as u64),
                date(d),
                100. * b.then as f64 / all as f64,
                b.n[0] as i64 - b.then as i64
            )
        }
        t
    };
    if let Some(b) = picked {
        rows.push(head(name(&b)));
        rows.push(line(facts(&sums[0])));
        let part = x.text("band_part", PARTS[2]);
        rows.push(buttons(
            (0..3)
                .map(|i| {
                    button(
                        format!("{} {}", PARTS[i], count(sums[0].n[i] as u64)),
                        json!({"band_part":PARTS[i],"page":0}),
                        part == PARTS[i],
                    )
                })
                .collect(),
        ));
        rows.push(choices(
            x.v,
            "band_sort",
            &["Most used in your Library", "By rank"],
        ));
        inside.retain(|e| PARTS[e.1] == part);
        if x.text("band_sort", "Most used in your Library") != "By rank" {
            inside.sort_by_key(|e| (std::cmp::Reverse(e.2), e.0.rank))
        }
        let shown = |e: &Entry| {
            e.keys
                .iter()
                .find_map(|w| u.words.get(w.as_str()))
                .map_or(e.keys[0].clone(), |w| w.shown.to_string())
        };
        if !inside.is_empty() {
            rows.push(buttons(vec![
                json!({"label":"Export this list","action":"export","name":format!("{} {} {}.txt",src.name,name(&b),part.to_lowercase()),
                    "text":inside.iter().map(|e|format!("{}\t{}\t{}",shown(e.0),e.0.rank,e.2)).collect::<Vec<_>>().join("\n")}),
            ]));
        }
        let items = inside
            .iter()
            .map(|(e, _, n)| {
                let w = e
                    .keys
                    .iter()
                    .find(|w| k.now(w).is_some())
                    .unwrap_or(&e.keys[0]);
                item(
                    format!(
                        "{} · No. {} · {}{}",
                        shown(e),
                        count(e.rank.into()),
                        k.label(w),
                        if *n > 0 {
                            format!(" · {} in your Library", plural(*n as usize, "time"))
                        } else {
                            " · not in your Library".into()
                        }
                    ),
                    w,
                )
            })
            .collect();
        paginate(rows, x.v, items);
        let n = sums[0].n;
        return Ok(words::part(
            "Common words",
            format!(
                "{} of {}",
                count(n[0] as u64),
                plural(n.iter().sum(), "word")
            ),
            format!("Ranks {} · {}", words::ranks_of(b), src.name),
            Some(format!(
                "{:.1}%",
                100. * n[0] as f64 / n.iter().sum::<usize>().max(1) as f64
            )),
            vec![],
            false,
        ));
    }
    let board = common(
        x,
        s,
        &src,
        &k,
        &ids,
        by.0 != "all" || steps || custom.is_some() || since.is_some(),
        since.or(k
            .first
            .map(|f| f.0.max(x.today - 30))
            .filter(|d| *d < x.today)),
        custom,
        steps,
    );
    if ids.len() > 1 {
        rows.push(buttons(
            ids.iter()
                .map(|i| button(&i.1, json!({"ranks":i.0}), i.0 == src.id))
                .collect(),
        ))
    }
    rows.push(buttons(
        BASES
            .map(|b| button(b.1, json!({"ranks_by":b.0}), b == *by))
            .to_vec(),
    ));
    rows.push(json!({"buttons":[
        button("From the start",json!({"bands":"Top"}),steps),
        button("Separate bands",json!({"bands":"Separate"}),!steps)]}));
    rows.push(line(format!(
        "{} · {} ranked. Words with the same rank stay together.",
        src.note,
        plural(src.words.len(), "word")
    )));
    for (b, sum) in bands.iter().zip(&sums) {
        let pick =
            |i: usize| json!({"open":format!("band:{}-{}",b.0,b.1),"band_part":PARTS[i],"page":0});
        rows.push(json!({"bar":[sum.n[0],sum.n[1]],"max":sum.n.iter().sum::<usize>().max(1),
            "picks":[pick(0),pick(1),pick(2)],"label":format!("{} · {}",name(b),facts(sum)),
            "buttons":(0..3).filter(|i|sum.n[*i]>0).map(|i|json!({"label":format!("{} {}",count(sum.n[i] as u64),PARTS[i].to_lowercase()),"patch":pick(i)})).collect::<Vec<_>>()}))
    }
    let mut rest = [0u64; 2];
    let mut kinds = 0;
    for (w, e) in u
        .words
        .iter()
        .filter(|(w, e)| !e.name && !ranked.contains(&***w))
    {
        kinds += 1;
        rest[0] += e.count;
        if k.now(w).is_some() {
            rest[1] += e.count
        }
    }
    if u.tokens > 0 {
        rows.push(line(format!(
            "Not ranked · {} of your Library, {:.1}% of its running text, {:.1}% known",
            plural(kinds, "word"),
            share(rest[0]),
            share(rest[1])
        )))
    }
    rows.push(input(
        "range",
        "Another range, for example 2000-6000",
        x.text("range", ""),
        "text",
    ));
    rows.push(input(
        "since",
        "Compare with an earlier day",
        x.text("since", ""),
        "date",
    ));
    if let (Some(d), Some((first, _))) = (since, k.first)
        && d < first
    {
        rows.push(line(format!(
            "Vocabulary history starts on {}. Nothing is known about earlier days.",
            date(first)
        )))
    }
    rows.push(buttons(add));
    if let Some(o) = own.iter().find(|o| o.0 == src.id) {
        let sure = x.text("confirm", "") == src.id;
        rows.push(if sure {
            json!({"label":format!("Remove {} from this device? The words you know stay as they are.",o.1),"buttons":[
                send("Remove",json!({"do":"ranks_drop","id":src.id})),button("Keep",json!({"confirm":""}),false)]})
        } else {
            buttons(vec![button("Remove this list…", json!({"confirm":src.id}), false)])
        })
    }
    Ok(board)
}
/// The bands of the page. They never overlap, unlike the sums from the start.
const STEPS: [(u32, u32); 6] = [
    (1, 1000),
    (1001, 2000),
    (2001, 3000),
    (3001, 5000),
    (5001, 10_000),
    (10_001, 20_000),
];
#[allow(clippy::too_many_arguments)]
fn common(
    x: &Ctx,
    s: &Shelf,
    src: &Source,
    k: &Known,
    ids: &[(String, String)],
    custom: bool,
    since: Option<i32>,
    extra: Option<(u32, u32)>,
    cumulative: bool,
) -> Value {
    let u = s.used();
    let last = src.words.last().map_or(0, |w| w.rank);
    let since = since.filter(|d| k.first.is_some_and(|f| *d >= f.0));
    let mut parts = STEPS
        .iter()
        .copied()
        .filter(|b| b.0 <= last)
        .map(|b| if cumulative { (1, b.1) } else { b })
        .chain(extra)
        .map(|range| words::Part {
            range,
            n: [0; 3],
            tokens: 0,
            known: 0,
            then: since.map(|_| 0),
        })
        .collect::<Vec<_>>();
    let asked_pair =
        x.v.get("rk")
            .and_then(|v| v.as_str())
            .and_then(|s| s.split_once('-'))
            .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)));
    let asked_num = x.num("rk", 0);
    let at = asked_pair
        .and_then(|r| parts.iter().position(|p| p.range == r))
        .or_else(|| {
            (asked_num > 0)
                .then(|| parts.iter().position(|p| p.range.0 as i32 == asked_num))
                .flatten()
        })
        .unwrap_or(0);
    let mut missing = vec![];
    let mut ranked = Set::new();
    for e in src.words.iter() {
        let st = standing(k, &e.keys);
        let mut tokens = 0;
        for key in &e.keys {
            if let Some((key, w)) = u.words.get_key_value(key.as_str()).filter(|w| !w.1.name)
                && ranked.insert(&**key)
            {
                tokens += w.count
            }
        }
        for (i, p) in parts.iter_mut().enumerate() {
            if !(p.range.0..=p.range.1).contains(&e.rank) {
                continue;
            }
            p.n[st] += 1;
            p.tokens += tokens;
            p.known += if st == 0 { tokens } else { 0 };
            if let (Some(n), Some(d)) = (&mut p.then, since) {
                *n += usize::from(e.keys.iter().any(|w| k.on(w, d)))
            }
            if i == at && st == 2 {
                missing.push((e, tokens))
            }
        }
    }
    let by_rank = x.text("band_sort", "Most used in your Library") == "By rank";
    if !by_rank {
        missing.sort_by_key(|(e, n)| (std::cmp::Reverse(*n), e.rank))
    }
    words::common(
        x,
        words::Common {
            source: &src.name,
            menu: ids
                .iter()
                .map(|i| button(&i.1, json!({"ranks":i.0,"rk":null}), i.0 == src.id))
                .collect(),
            custom,
            parts,
            at,
            since,
            missing: missing
                .into_iter()
                .take(board::LONG)
                .map(|(e, n)| {
                    let (shown, _, books) = words::use_of(u, &e.keys);
                    (
                        shown.unwrap_or_else(|| e.keys[0].clone()),
                        e.keys[0].clone(),
                        e.rank,
                        n,
                        books,
                    )
                })
                .collect(),
            ranked: by_rank,
        },
    )
}
fn preview(x: &Ctx, name: &str, text: &str, rows: &mut Vec<Value>) -> Result<Value> {
    let numbers = x.text("numbers", NUMBERS[0]);
    let p = parse(x.l, text, numbers)?;
    rows.push(head(format!("Preview · {name}")));
    rows.push(line(format!(
        "{} read · {} · {} merged into another spelling or line · {} skipped · {} share a rank",
        plural(p.lines, "line"),
        plural(p.words.len(), "word"),
        count(p.merged as u64),
        count(p.skipped as u64),
        count(p.tied as u64)
    )));
    if p.numbers == "Line order" {
        rows.push(line(
            "The file has no numbers, so the order of its lines is the ranking.",
        ))
    } else {
        rows.push(
            json!({"label":format!("The numbers are read as {}",p.numbers.to_lowercase()),
            "buttons":NUMBERS.map(|n|button(n,json!({"numbers":n}),n==numbers))}),
        )
    }
    rows.push(line(format!(
        "Commonest words · {}",
        p.words
            .iter()
            .take(20)
            .map(|w| w.keys[0].as_str())
            .collect::<Vec<_>>()
            .join(", ")
    )));
    rows.push(buttons(vec![
        send("Use this list", json!({"do":"ranks_keep"})),
        send("Discard", json!({"do":"ranks_discard"})),
    ]));
    let mut b = words::part(
        "Common words",
        plural(p.words.len(), "word"),
        format!("Before you use {name}"),
        None,
        vec![],
        false,
    );
    b["back"] = send("Discard", json!({"do":"ranks_discard"}));
    Ok(b)
}
