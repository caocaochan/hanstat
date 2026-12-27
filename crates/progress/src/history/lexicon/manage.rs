//! Data & privacy: what is recorded, where it comes from, what it takes and how
//! to remove it. The numbers are those of `status` and `preview`. A client adds
//! what only it knows as `manage` (a running repair, a finished export) and
//! `sync` (what is shared with other devices), and carries out the buttons with
//! the action `history` itself, because they need files or many small steps.
use super::{
    board::{Board, between, dm, to, ymd},
    ui::{Ctx, plural},
    *,
};
use hanstat_stats::stats::format_int_commas as count;

pub(super) const TABS: [&str; 2] = ["Privacy", "Remove history"];

fn send(label: &str, cmd: Value) -> Value {
    json!({"label":label,"send":cmd})
}
/// Work of the client: `export`, `rebuild`, `stop` or `retry`.
fn own(label: &str, op: &str) -> Value {
    json!({"label":label,"action":"history","op":op})
}
fn fact(label: &str, value: impl ToString) -> Value {
    json!({"label":label,"value":value.to_string()})
}
fn size(bytes: i64) -> String {
    let mb = bytes as f64 / 1_048_576.;
    if mb < 1000. {
        format!("{mb:.1} MB")
    } else {
        format!("{:.1} GB", mb / 1024.)
    }
}
fn full(day: i32) -> String {
    format!("{} {}", dm(day), ymd(day).0)
}
/// The first day kept. None removes everything.
fn kept(x: &Ctx) -> std::result::Result<Option<i32>, ()> {
    if let Some(s) = x.v["rm_from"].as_str() {
        return match hanstat_stats::stats::parse_ymd(s.trim()) {
            Some(d) if d > 0 && d <= x.today => Ok(Some(d)),
            _ => Err(()),
        };
    }
    Ok(match num(x.v, "rm_keep", 90) {
        n if n <= 0 => None,
        n => Some(x.today - n + 1),
    })
}
pub(super) fn show(x: &Ctx) -> Result<Value> {
    let ask = |op: &str| json!({"op":op,"lang":x.lang});
    let s = sync::command(x.c, &ask("status"))?;
    let mut b = if x.text("tab", "") == "Privacy" {
        privacy(x, &s)?
    } else {
        removal(x)?
    };
    b.set("tall", json!(true));
    // What just happened stands above the rest.
    let note = |text: &str, tone: &str, button: Value| json!({"t":"note","text":text,"tone":tone,"button":button});
    let mut top = vec![];
    if x.v["manage"]["repairing"] == true {
        top.push(note(
            "Rebuilding the summaries. You can go on using 夜读.",
            "accent",
            own("Pause", "stop"),
        ))
    }
    for said in [x.v["manage"]["note"].as_str(), x.v["told"].as_str()] {
        if let Some(t) = said.filter(|t| !t.is_empty()) {
            top.push(note(t, "accent", Value::Null))
        }
    }
    if let Some(main) = b.0["main"].as_array_mut() {
        main.splice(0..0, top);
    }
    Ok(b.0)
}
fn privacy(x: &Ctx, s: &Value) -> Result<Board> {
    let n = |k: &str| s[k].as_i64().unwrap_or(0).max(0);
    let many = |k: &str, w: &str| plural(n(k) as usize, w);
    let see = |label: &str, what: &str| button(label, json!({"open":what}), false);
    let sync = action("Review sync settings", "sync_settings");
    let repair = own(
        if s["repair"] == "" {
            "Repair history"
        } else {
            "Resume repair"
        },
        "rebuild",
    );
    let mut b = Board::new("Data & privacy");
    match x.text("open", "") {
        "sources" => {
            b.set("back", action("Back", "back"));
            sources(x, &mut b, &sync)?
        }
        "storage" => {
            b.set("back", action("Back", "back"));
            b.put("head", json!({"title":"Storage and repair","sub":format!("{} history on this device",x.l.name())}));
            let count_of = |k: &str| count(n(k) as u64);
            b.put(
                "facts",
                json!({"facts":[
                fact("History size, all languages", size(n("bytes"))),
                fact("Events kept", count_of("events")),
                fact("Reading days with sessions", count_of("covered_days")),
                fact("Reading days with totals only", count_of("aggregate_days")),
                fact("Pages waiting for their session", count_of("unlinked")),
                fact("Pages without words", count_of("unsegmented")),
                fact("Scans that failed", count_of("failed"))]}),
            );
            if let Some(e) = s["sync_error"].as_str().filter(|e| !e.is_empty()) {
                b.put(
                    "note",
                    json!({"tone":"yellow","title":"Sync","text":e,"button":sync}),
                );
            }
            b.put("text", json!({"lines":["Events stay until you delete them. Repair builds the summaries again from them and changes no event. You can pause it and go on later."]}));
            let mut go = repair.clone();
            go["primary"] = json!(true);
            b.put("buttons", json!({"buttons":[go,own("Check again","retry"),action("Backups","storage_settings")]}));
        }
        "how" => {
            b.set("back", action("Back", "back"));
            let unit = x.l.spec().count_unit.plural();
            let part = |b: &mut Board, title: &str, lines: Vec<String>| {
                b.put("head", json!({"title":title}));
                b.put("text", json!({"lines":lines}));
            };
            part(
                &mut b,
                "What counts as reading",
                vec![
                    format!(
                        "Time counts while a book is open and you turn pages. The timer stops when you leave the book or stay on one page too long. Its {unit} count as you pass them."
                    ),
                    "Listening and reading along have their own times. Nothing is counted twice."
                        .into(),
                ],
            );
            part(&mut b, "What the history records", vec![
                "Changes to your known words, lookups, notebook actions and cards you make, for every language and only on this device.".into(),
                "Detailed encounters add which words were on the pages you read or heard, and where. The text itself is never saved.".into()]);
            part(&mut b, "What pausing does", vec![
                "The reading timer goes on. Word changes and lookups are not added until you resume, and nothing recorded earlier is removed.".into()]);
        }
        _ => {
            let paused = s["paused"] == true;
            let detail = s["detail"] == true;
            b.put("head", json!({"title":"On this device","sub":"Recording settings apply to all languages."}));
            b.put("switch", json!({"glyph":"list","line":true,"label":"Record history","sub":"Pausing keeps the reading timer running.",
                "button":{"label":"Record history","on":!paused,"send":{"do":"record","paused":!paused}}}));
            let mut one = json!({"label":"Detailed encounters","on":detail && !paused,"send":{"do":"record","detail":!detail}});
            if paused {
                one["off"] = json!(true)
            }
            b.put("switch", json!({"glyph":"book","label":"Detailed encounters",
                "sub":if paused {"Resume history to change this."} else {"Word positions only. No passage text."},"button":one}));
            b.put("head", json!({"title":format!("{} history",x.l.name())}));
            let row = |glyph: &str, title: &str, sub: String, button: Value| json!({"glyph":glyph,"title":title,"sub":sub,"button":button});
            b.put("rows", json!({"rows":[
                row("sync","Sources and sync","Check what is shared across devices".into(),see("Sources and sync","sources")),
                row("folder","Storage and repair",format!("{} · {}",size(n("bytes")),many("sessions","session")),see("Storage and repair","storage")),
                row("download","Export history","Save a copy of your events".into(),own("Export history","export")),
                row("trash","Remove history","Review dates and counts before deleting".into(),to("Remove history","Remove history")),
            ]}));
        }
    }
    b.side(
        ("calendar", "History summary"),
        many("sessions", "session"),
        format!("{} · All books on this device", x.l.name()),
        vec![
            fact("Lookups", count(n("lookups") as u64)),
            fact("Changes", count(n("changes") as u64)),
            fact("History size", size(n("bytes"))),
        ],
        own("Export history", "export"),
        sync,
    );
    let keep = |label: &str, days: i32| {
        button(
            label,
            json!({"tab":"Remove history","rm_keep":days,"rm_from":null,"open":null}),
            false,
        )
    };
    b.links("Maintenance", vec![
        json!({"icon":"sync","title":repair["label"],"button":repair}),
        json!({"icon":"info","title":"View diagnostics","button":see("View diagnostics","storage")}),
        json!({"icon":"list","title":"Retention options","menu":[
            {"label":"Everything is kept until you delete it","off":true},
            keep("Keep 30 days…",30),keep("Keep 90 days…",90),keep("Keep one year…",365)]}),
        json!({"icon":"book","title":"How recording works","button":see("How recording works","how")}),
    ]);
    Ok(b)
}
/// Where the known words come from, and what other devices get.
fn sources(x: &Ctx, b: &mut Board, sync: &Value) -> Result<()> {
    b.put("head", json!({"title":"Where it comes from","sub":format!("{} · when each source was last read",x.l.name())}));
    let mut seen = Map::<(u8, &str, &str), (i32, usize)>::new();
    let mut stmt = x.c.prepare(
        "SELECT s.source,s.day,(SELECT count(*) FROM membership m WHERE m.lang=s.lang AND m.source=s.source AND m.status NOT IN ('Excluded','Unknown','New','Learning'))
         FROM scans s WHERE s.lang=?",
    )?;
    let rows = stmt.query_map([x.lang], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i32>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    for r in rows {
        let (source, day, n) = r?;
        let kind = match source.split([':', '/']).next().unwrap_or_default() {
            "anki" => (0, "flashcard", "Anki"),
            "manual" => (1, "known-word", "Words you marked"),
            "books" => (2, "books", "Books you have read"),
            "levels" => (3, "layers", "Levels you chose"),
            "lists" => (4, "word-list", "Your word lists"),
            "across" => (5, "globe", "Words shared with another language"),
            _ => continue,
        };
        let e = seen.entry(kind).or_default();
        e.0 = e.0.max(day);
        e.1 += n.max(0) as usize;
    }
    // A source without words says nothing, unless it is a connected one.
    let rows = seen
        .into_iter()
        .filter(|(k, v)| k.0 == 0 || v.1 > 0)
        .map(|((source, icon, title), (day, n))| {
            let mut r = json!({"glyph":icon,"title":title,"sub":format!("Last read {}",if day>=x.today {"today".into()} else {between(day,day,x.today)}),
                "value":plural(n,"word"),"tone":"text"});
            if source == 0 {
                r["button"] = to("Review data", "Import")
            }
            r
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        b.put("text", json!({"lines":["Nothing has been read yet. Sources appear here once you mark a word, finish a book or connect Anki."]}));
    } else {
        b.put("rows", json!({"rows":rows}));
    }
    let v = &x.v["sync"];
    let on = v["on"] == true;
    let (chosen, sent) = (
        v["chosen"].as_u64().unwrap_or(0),
        v["sent"].as_u64().unwrap_or(0),
    );
    let sub = match v["last"].as_i64() {
        _ if !on => "Not connected. Nothing leaves this device.".to_owned(),
        Some(d) if d > 0 => format!(
            "Dropbox · last sync {}",
            between(d as i32, d as i32, x.today)
        ),
        _ => "Dropbox · no sync yet".into(),
    };
    b.put(
        "head",
        json!({"title":"Shared with your devices","sub":sub}),
    );
    let facts = [
        (1, "Goals and their outcomes", ""),
        (2, "Reading positions", "Sessions"),
        (
            4,
            "Lookups and word history",
            "Sessions, Vocabulary and Saved words",
        ),
        (8, "Anki status changes", "Vocabulary"),
    ]
    .map(|(bit, name, needs)| {
        let (value, tone) = match (on && chosen & bit != 0, sent & bit != 0) {
            (true, true) => ("On".to_owned(), "green"),
            (true, false) => (format!("Waits for {needs}"), "yellow"),
            _ => ("Off".into(), "muted"),
        };
        json!({"label":name,"value":value,"tone":tone})
    });
    b.put("facts", json!({"facts":facts}));
    b.put("text", json!({"lines":["Devices on your local network have their own choices in the sync settings."]}));
    b.put("buttons", json!({"buttons":[sync]}));
    Ok(())
}
fn removal(x: &Ctx) -> Result<Board> {
    let mut b = Board::new("Remove history");
    let mut leave = to("Return to privacy", "Privacy");
    leave["nav"] = json!(true);
    b.set("back", action("Back", "back"));
    b.set("plain", json!(format!("{} · All books", x.l.name())));
    let first = kept(x);
    let typed = x.v["rm_from"].is_string();
    let (day, p) = match first {
        Ok(day) => {
            let mut ask = json!({"op":"preview","lang":x.lang});
            if let Some(d) = day {
                ask["before_day"] = json!(d)
            }
            (day, queries::preview(x.c, &ask)?)
        }
        Err(()) => (None, json!({})),
    };
    let n = |k: &str| p[k].as_i64().unwrap_or(0).max(0) as usize;
    let events = plural(n("count"), "event");
    let title = match (first, n("count")) {
        (Err(()), _) => "Choose a date".to_owned(),
        (_, 0) => "Nothing to delete".into(),
        _ => format!("Delete {events}?"),
    };
    let when_sub = if first.is_err() {
        "Invalid date".into()
    } else {
        day.map_or("All dates".into(), |d| format!("Before {}", full(d)))
    };
    b.put(
        "head",
        json!({"icon":"warning","tone":"yellow","title":title,
        "sub":format!("{when_sub} · {} · All books",x.l.name())}),
    );
    if typed {
        b.put("fields", json!({"fields":[{"key":"rm_from","label":"Keep everything from this day on","value":x.text("rm_from",""),"kind":"date"}]}));
        if first.is_err() {
            b.put(
                "note",
                json!({"tone":"red","text":"Use a date like 2026-09-20, up to today."}),
            );
        }
    }
    let row = |icon: &str, label: &str, value: String, tone: &str| json!({"icon":icon,"label":label,"value":value,"tone":tone});
    b.put(
        "facts",
        json!({"facts":[
        row("vocabulary","Words and lookups",plural(n("words"),"record"),"muted"),
        row("book","Reading detail",plural(n("spans"),"page"),"muted"),
        row("check","Sessions and goals","Keep".into(),"green"),
        row("check","Saved words","Keep".into(),"green")]}),
    );
    b.put("note", json!({"tone":"yellow","title":"What changes on other devices",
        "text":"Deletions sync for enabled categories.\nOlder cloud files may still contain this data.\nThis removal cannot be undone."}));
    b.put(
        "onward",
        json!({"button":own("Export a copy first","export")}),
    );
    let mut go = send(
        &if n("count") > 0 {
            format!("Delete {events}")
        } else {
            "Delete".into()
        },
        json!({"do":"erase","before_day":day,"confirm":p["token"],"count":n("count")}),
    );
    go["danger"] = json!(true);
    if first.is_err() || n("count") == 0 {
        go = json!({"label":go["label"],"off":true})
    }
    b.put(
        "ends",
        json!({"even":true,"cancel":action("Cancel","back"),"go":go}),
    );
    let keep = num(x.v, "rm_keep", 90);
    let choice = |label: &str, days: i32| {
        button(
            label,
            json!({"rm_keep":days,"rm_from":null}),
            !typed && keep.max(0) == days,
        )
    };
    let name = match (typed, day) {
        (true, _) => "From a date".to_owned(),
        (_, None) => "Everything".into(),
        _ if keep == 365 => "Keep one year".into(),
        _ => format!("Keep {}", plural(keep as usize, "day")),
    };
    b.side(
        ("trash", "Removal scope"),
        name,
        if day.is_none() { "All recorded history is selected" } else { "Only older history is selected" },
        vec![
            fact("Language", x.l.name()),
            fact("Books", "All books"),
            fact("Kept since", day.map_or("Nothing is kept".into(), full)),
        ],
        json!({"label":"Change removal scope","menu":[choice("Keep 30 days",30),choice("Keep 90 days",90),choice("Keep one year",365),
            button("Keep from a date…",json!({"rm_from":date(day.unwrap_or(x.today))}),typed),
            choice("Remove everything",0)]}),
        leave,
    );
    b.links("Affected reports", vec![
        json!({"icon":"chart","title":"Word growth","button":to("Word growth","Vocabulary")}),
        json!({"icon":"search","title":"Dictionary use","button":to("Dictionary use","Lookups")}),
        json!({"icon":"book","title":"Words learned while reading","button":to("Words learned","Learned")}),
    ]);
    Ok(b)
}
/// Settings and the confirmed removal. A removal counted before the history
/// changed is refused, and the page shows the new count instead.
pub(super) fn command(x: &Ctx, cmd: &Value) -> Result<Option<Value>> {
    match cmd["do"].as_str() {
        Some("record") => {
            let mut set = json!({"op":"settings"});
            for k in ["paused", "detail"] {
                if cmd[k].is_boolean() {
                    set[k] = cmd[k].clone()
                }
            }
            sync::command(x.c, &set)?;
            // The page is answered before this is committed. Its numbers are new.
            count_write(x.c)?;
            Ok(Some(json!({})))
        }
        Some("erase") => {
            let mut ask = json!({"op":"preview","lang":x.lang});
            if !cmd["before_day"].is_null() {
                ask["before_day"] = cmd["before_day"].clone()
            }
            if queries::preview(x.c, &ask)?["token"] != cmd["confirm"]
                || !cmd["confirm"].is_string()
            {
                return Ok(Some(
                    json!({"told":"The history changed since it was counted. Nothing was deleted. Check the new numbers."}),
                ));
            }
            ask["op"] = json!("erase");
            ask["confirm"] = cmd["confirm"].clone();
            sync::command(x.c, &ask)?;
            count_write(x.c)?;
            let n = cmd["count"].as_u64().unwrap_or(0) as usize;
            Ok(Some(
                json!({"tab":"Privacy","rm_keep":null,"rm_from":null,"told":format!("{} deleted.",plural(n,"event"))}),
            ))
        }
        _ => Ok(None),
    }
}
#[cfg(test)]
mod tests;
