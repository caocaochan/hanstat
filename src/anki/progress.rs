//! A scan is read-only and cancellable between pages. Resume only against the
//! very same private database, WAL and selection, including segmentation rules.
use super::*;
use hanstat_progress::history::{Result, digest, reviews::*};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[derive(Default)]
pub struct Scan {
    pub cancel: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}
use hanstat_progress::history::Store;

fn snapshot_hash(db: &Connection, s: &Settings, seg: &SegConfig, hour: i64) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    // Another language's decks don't make a paused scan start again.
    let own = seg.language().tag();
    let mut s = s.clone();
    if let Some(sources) = &mut s.sources {
        sources.retain(|lang, _| lang == own);
        s.shared = Source::default();
    }
    h.update(serde_json::to_vec(&s)?);
    h.update(format!(
        "{:?}/{:?}/{:?}/{hour}",
        seg.lang, seg.kind, seg.user_words
    ));
    let path = db.path().ok_or("Missing copy")?;
    for p in [path.to_string(), format!("{path}-wal")] {
        if Path::new(&p).is_file() {
            let mut f = std::fs::File::open(p)?;
            let mut buf = vec![0; 1024 * 1024];
            loop {
                let n = std::io::Read::read(&mut f, &mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
        }
    }
    Ok(digest(h.finalize()))
}

pub fn scan(seg: &SegConfig, job: &Scan) -> Result<Batch> {
    let (mut s, error) = Settings::load();
    if let Some(e) = error {
        return Err(e.into());
    }
    let path = s
        .collection
        .clone()
        .filter(|_| s.enabled)
        .ok_or("Enable Anki and select a collection in Settings.")?;
    let col = Collection::open(&path)?;
    col.sort_sources(&mut s);
    let lang = seg.lang.ok_or("Choose a language")?;
    let source = match &s.sources {
        Some(_) => s.source(lang).ok_or_else(|| {
            format!(
                "No Anki decks count for {}. Choose them in Settings.",
                lang.name()
            )
        })?,
        None => &s.shared,
    };
    col.conn.pragma_update(None, "query_only", true)?;
    let tx = col.conn.unchecked_transaction()?;
    let (ids, ords) = col.selection(&s, lang)?;
    if ids.is_empty() || ords.is_empty() || ords.len() < source.note_types.len() {
        return Err("Check Anki deck and field selection.".into());
    }
    let decks = all_deck_ids(&tx)?
        .into_iter()
        .filter(|(id, _)| ids.contains(id))
        .collect();
    let clock = crate::progress_history::stamp();
    let hour = clock["hour"].as_i64().unwrap_or(0);
    let hash = snapshot_hash(&tx, &s, seg, hour)?;
    let created: i64 = tx.query_row("SELECT crt FROM col", [], |r| r.get(0))?;
    let identity = digest(format!("{}:{created}", path.display()));
    let lang = lang.tag().to_string();
    let mut store = Store::open(&crate::progress_history::path())?;
    let mut cursor = store.resume_reviews(&lang, hash)?;
    read(
        &tx,
        &s,
        seg,
        &decks,
        &ords,
        job,
        &mut cursor,
        hour,
        Some(&mut store),
    )?;
    let limits = limits(&tx, &decks);
    let mut batch = Batch {
        limits,
        version: 1,
        lang,
        identity,
        scanned: 0,
        fingerprint: String::new(),
        threshold: s.stability_threshold().map(f64::from),
        suspended: s.include_suspended,
        cards: cursor.cards,
        reviews: cursor.reviews,
        source_name: None,
    };
    batch.fingerprint = digest(serde_json::to_vec(&batch)?);
    batch.scanned = clock["at"].as_i64().unwrap();
    Ok(batch)
}

/// One protobuf message as (field, number, bytes). Damaged input is `None`.
fn message(mut b: &[u8]) -> Option<Vec<(u64, u64, &[u8])>> {
    fn varint(b: &mut &[u8]) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let (&x, rest) = b.split_first()?;
            *b = rest;
            n |= u64::from(x & 127) << shift;
            if x < 128 {
                return Some(n);
            }
        }
        None
    }
    let mut out = vec![];
    while !b.is_empty() {
        let tag = varint(&mut b)?;
        let (mut n, mut raw) = (0, &b[..0]);
        let size = match tag & 7 {
            0 => {
                n = varint(&mut b)?;
                0
            }
            1 => 8,
            2 => varint(&mut b)? as usize,
            5 => 4,
            _ => return None,
        };
        if size > 0 {
            raw = b.get(..size)?;
            b = &b[size..];
        }
        out.push((tag >> 3, n, raw));
    }
    Some(out)
}
/// Standing limits: a deck's own ("This deck"), else its preset's. A limit
/// set for one day only is left out. Field numbers are from Anki's
/// `decks.proto` and `deck_config.proto`; a zero preset limit is stored as an
/// absent field, so only an unreadable preset is unknown.
fn limits(db: &Connection, decks: &HashMap<i64, String>) -> Vec<Limit> {
    let blob =
        |sql: &str, id: i64| -> Option<Vec<u8>> { db.query_row(sql, [id], |r| r.get(0)).ok() };
    let last =
        |m: &[(u64, u64, &[u8])], key| m.iter().rev().find(|x| x.0 == key).map(|x| x.1 as u32);
    let mut out = decks
        .iter()
        .filter_map(|(&id, name)| {
            let raw = blob("SELECT kind FROM decks WHERE id=?", id);
            let normal = raw.as_deref().and_then(message).and_then(|kind| {
                // A filtered deck has no limits and no cards of its own.
                let part = kind.iter().find(|x| x.0 == 1)?.2;
                message(part)
            });
            if normal.is_none()
                && raw
                    .as_deref()
                    .and_then(message)
                    .is_some_and(|k| k.iter().any(|x| x.0 == 2))
            {
                return None;
            }
            let preset = normal.as_ref().and_then(|n| {
                let config = n.iter().rev().find(|x| x.0 == 1)?.1 as i64;
                blob("SELECT config FROM deck_config WHERE id=?", config)
            });
            let preset = preset.as_deref().and_then(message);
            let limit = |own, shared| {
                normal
                    .as_ref()
                    .and_then(|n| last(n, own))
                    .or_else(|| preset.as_ref().map(|p| last(p, shared).unwrap_or(0)))
            };
            Some(Limit {
                deck: name.clone(),
                new: limit(7, 9),
                reviews: limit(6, 10),
            })
        })
        .collect::<Vec<_>>();
    out.sort_by(|a, b| a.deck.cmp(&b.deck));
    out
}

#[allow(clippy::too_many_arguments)]
fn read(
    db: &Connection,
    s: &Settings,
    seg: &SegConfig,
    decks: &HashMap<i64, String>,
    ords: &HashMap<i64, Vec<usize>>,
    job: &Scan,
    p: &mut Cursor,
    hour: i64,
    mut store: Option<&mut Store>,
) -> Result<()> {
    let lang = seg.lang.ok_or("Choose a language")?;
    let mut tokenizer = None;
    let mut ko_analyzer = None;
    let mut ja_analyzer = None;
    let total: i64 = db.query_row(
        "SELECT (SELECT count(*) FROM cards)+(SELECT count(*) FROM revlog)",
        [],
        |r| r.get(0),
    )?;
    job.total.store(total as usize, Ordering::Relaxed);
    let mut last_checkpoint = std::time::Instant::now();
    let mut progress = |p: &Cursor| -> Result<()> {
        job.done.store(p.done, Ordering::Relaxed);
        let pause = job.cancel.load(Ordering::Relaxed);
        if (pause || last_checkpoint.elapsed().as_secs() >= 15)
            && let Some(db) = store.as_deref_mut()
        {
            db.checkpoint_reviews(lang.tag(), p)?;
            last_checkpoint = std::time::Instant::now();
        }
        if pause {
            Err("Scan paused. Resume with the same source and settings.".into())
        } else {
            Ok(())
        }
    };
    let has_guid = db
        .prepare("PRAGMA table_info(notes)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .any(|c| c.as_deref() == Ok("guid"));
    let has_ord = db
        .prepare("PRAGMA table_info(cards)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .any(|c| c.as_deref() == Ok("ord"));
    let guid_col = if has_guid { "n.guid" } else { "''" };
    let ord_col = if has_ord { "c.ord" } else { "0" };
    let cards_sql = format!(
        "SELECT c.id,c.nid,c.did,c.odid,c.queue,c.type,c.ivl,CASE WHEN json_valid(c.data) THEN json_extract(c.data,'$.s') END,n.mid,n.flds,CASE WHEN c.odid!=0 THEN c.odue ELSE c.due END,(SELECT crt FROM col),{guid_col},{ord_col} FROM cards c JOIN notes n ON n.id=c.nid WHERE c.id>? ORDER BY c.id LIMIT 256"
    );
    let mut cards = db.prepare(&cards_sql)?;
    loop {
        progress(p)?;
        let mut rows = cards.query([p.last_card])?;
        let mut n = 0;
        while let Some(r) = rows.next()? {
            n += 1;
            p.done += 1;
            p.last_card = r.get(0)?;
            let odid: i64 = r.get(3)?;
            let did = if odid != 0 { odid } else { r.get(2)? };
            let Some(deck) = decks.get(&did) else {
                continue;
            };
            let Some(idx) = ords.get(&r.get::<_, i64>(8)?) else {
                continue;
            };
            let fields: String = r.get(9)?;
            let mut words = BTreeMap::new();
            let mut add = |w: &str| {
                if !w.is_empty() && w.len() <= 4096 {
                    words.insert(
                        fold(w, lang.is_zh() && s.match_across_scripts),
                        w.to_string(),
                    );
                }
            };
            for &i in idx {
                let text = clean_field(
                    fields
                        .split('\x1f')
                        .nth(i)
                        .ok_or("Selected field unavailable")?,
                    &mut chars::NormStats::default(),
                );
                if lang.is_latin() {
                    for k in hanstat_analysis::european::anki_field_keys(lang, &text).0 {
                        add(&k)
                    }
                } else if lang.is_ko() {
                    if ko_analyzer.is_none() {
                        ko_analyzer = Some(crate::korean::Analyzer::shared(&seg.user_words)?);
                    }
                    let an = ko_analyzer.as_ref().unwrap();
                    for k in crate::korean::field_lemmas(an, &text)? {
                        add(&k)
                    }
                } else if lang.is_ja() {
                    if ja_analyzer.is_none() {
                        ja_analyzer = Some(
                            crate::japanese::shared(&seg.user_words)
                                .ok()
                                .or_else(crate::japanese::shared_any)
                                .ok_or("Japanese dictionary unavailable")?,
                        );
                    }
                    let an = ja_analyzer.as_ref().unwrap();
                    for k in hanstat_analysis::japanese::field_keys(an, &text)? {
                        add(&k)
                    }
                } else if let Some(parts) = hanstat_reading_core::knowledge::chinese_field(&text) {
                    for k in parts.words {
                        add(k)
                    }
                    if !parts.segment.is_empty() {
                        if tokenizer.is_none() {
                            tokenizer = Some(crate::segment::new(
                                seg.kind,
                                &seg.user_words,
                                Variant::Unknown,
                            )?)
                        }
                        for k in tokenizer
                            .as_ref()
                            .unwrap()
                            .cut_many(&parts.segment)
                            .into_iter()
                            .flatten()
                        {
                            add(k)
                        }
                    }
                }
            }
            if words.is_empty() {
                continue;
            }
            let mature = is_mature(r.get(6)?, r.get(7)?, s.stability_threshold()).0;
            // Review cards count days from the collection's first day, cards in
            // learning may hold a moment instead.
            let study_day = |seconds: i64| {
                (seconds + crate::reading_stats::utc_offset(seconds) - hour * 3600)
                    .div_euclid(86400)
            };
            let due: i64 = r.get(10)?;
            let due = match r.get(5)? {
                0i64 => None,
                // Intraday learning/relearning cards inside a filtered deck have odue == 0.
                1i64 | 3i64 if odid != 0 && due == 0 => None,
                _ if due > 1_000_000_000 => Some(study_day(due)),
                // The first day starts at the rollover, whatever ours is.
                _ => Some(study_day(r.get::<_, i64>(11)? + hour * 3600) + due),
            };
            let guid: String = r.get(12)?;
            let ord: i64 = r.get(13)?;
            p.cards.push(Card {
                due: due
                    .and_then(|d| i32::try_from(d).ok())
                    .filter(|d| (-25567..=2932896).contains(d)),
                guid: (!guid.is_empty()).then(|| format!("{guid}:{ord}")),
                id: p.last_card,
                note: r.get(1)?,
                deck: deck.clone(),
                words,
                status: card_status(r.get(5)?, mature).label().into(),
                suspended: r.get::<_, i64>(4)? == -1,
                filtered: odid != 0,
            });
        }
        if n < 256 {
            break;
        }
    }
    let selected = p.cards.iter().map(|x| x.id).collect::<HashSet<_>>();
    let mut rev = db.prepare(
        "SELECT id,cid,ease,ivl,lastIvl,type,time FROM revlog WHERE id>? ORDER BY id LIMIT 1024",
    )?;
    loop {
        progress(p)?;
        let mut rows = rev.query([p.last_review])?;
        let mut n = 0;
        while let Some(r) = rows.next()? {
            n += 1;
            p.done += 1;
            p.last_review = r.get(0)?;
            let card = r.get(1)?;
            if !selected.contains(&card) {
                continue;
            }
            let seconds = p.last_review / 1000;
            let day = (seconds + crate::reading_stats::utc_offset(seconds) - hour * 3600)
                .div_euclid(86400) as i32;
            p.reviews.push(Review {
                id: p.last_review,
                card,
                rating: r.get(2)?,
                interval: r.get(3)?,
                previous: r.get(4)?,
                kind: r.get(5)?,
                duration: r.get(6)?,
                day,
                anki_day: None,
            });
        }
        if n < 1024 {
            break;
        }
    }
    progress(p)?;
    job.done.store(total as usize, Ordering::Relaxed);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    #[test]
    fn progress_read_only_card_and_review_selection() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE notes(id,mid,flds);CREATE TABLE col(crt);INSERT INTO col VALUES(1700000000);CREATE TABLE cards(id,nid,did,odid,queue,type,ivl,data,due,odue);CREATE TABLE revlog(id,cid,ease,ivl,lastIvl,type,time);
    INSERT INTO notes VALUES(1,1,'閱讀'),(2,1,'雪');
    INSERT INTO cards VALUES(1,1,2,0,2,2,2,'{\"s\":40}',12,0),(2,1,3,2,0,0,0,'',3,0),(3,2,2,0,-1,2,30,'',40,0),(4,2,3,0,2,2,30,'',1,0);
    INSERT INTO revlog VALUES(1700000000000,1,3,30,1,1,2000),(1700000000010,2,0,60,0,4,0),(1700000000020,4,3,27,1,1,0),(1700000000030,5,3,27,1,1,0);
    PRAGMA query_only=ON;")?;
        let mut p = Cursor::default();
        let job = Scan::default();
        let s = Settings {
            mature_by_stability: true,
            ..Default::default()
        };
        let run = |p: &mut Cursor| {
            read(
                &db,
                &s,
                &SegConfig::for_lang(
                    SegmenterKind::Jieba,
                    hanstat_reading_core::lang::Lang::Zh,
                    &[],
                ),
                &HashMap::from([(2, "Books".into())]),
                &HashMap::from([(1, vec![0])]),
                &job,
                p,
                0,
                None,
            )
        };
        job.cancel.store(true, Ordering::Relaxed);
        assert!(run(&mut p).is_err());
        job.cancel.store(false, Ordering::Relaxed);
        run(&mut p)?;
        run(&mut p)?;
        assert_eq!((p.cards.len(), p.reviews.len()), (3, 2));
        assert_eq!(p.cards[0].words["阅读"], "閱讀");
        assert_eq!(p.cards[0].status, "Mature");
        assert!(p.cards[1].filtered && p.cards[2].suspended);
        assert_eq!(
            p.cards.iter().map(|c| c.due).collect::<Vec<_>>(),
            [Some(19675 + 12), None, Some(19675 + 40)]
        );
        Ok(())
    }

    #[test]
    fn progress_deck_limits_keep_unknown_apart_from_zero() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE decks(id,name,kind);CREATE TABLE deck_config(id,config);")?;
        // Normal deck on preset 1 (new 20, reviews 200), one with its own new
        // limit 0, one on an all-zero preset, one on a missing preset, one
        // unreadable and one filtered.
        for (id, kind) in [
            (1, vec![10u8, 2, 8, 1]),
            (2, vec![10, 4, 8, 1, 56, 0]),
            (3, vec![10, 2, 8, 2]),
            (4, vec![10, 2, 8, 9]),
            (5, vec![10, 200]),
            (6, vec![18, 2, 8, 1]),
        ] {
            db.execute("INSERT INTO decks VALUES(?,?,?)", params![id, "", kind])?;
        }
        db.execute(
            "INSERT INTO deck_config VALUES(1,?),(2,?)",
            params![vec![72u8, 20, 80, 200, 1], vec![8u8, 0]],
        )?;
        let names = (1..7).map(|i| (i, format!("d{i}"))).collect();
        let got = limits(&db, &names)
            .into_iter()
            .map(|l| (l.deck, l.new, l.reviews))
            .collect::<Vec<_>>();
        assert_eq!(
            got,
            [
                ("d1".to_string(), Some(20), Some(200)),
                ("d2".into(), Some(0), Some(200)),
                ("d3".into(), Some(0), Some(0)),
                ("d4".into(), None, None),
                ("d5".into(), None, None),
            ]
        );
        // An older collection layout has no presets table.
        assert!(
            limits(&Connection::open_in_memory()?, &names)
                .iter()
                .all(|l| l.new.is_none())
        );
        Ok(())
    }

    #[test]
    fn progress_private_copy_reads_wal_subdeck_and_refreshes() -> Result<()> {
        use hanstat_progress::history::Store;
        use serde_json::json;
        let root = tempfile::tempdir()?;
        let source = root.path().join("collection.anki2");
        let copies = root.path().join("copies");
        let writer = Connection::open(&source)?;
        writer.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
            CREATE TABLE col(ver,crt); INSERT INTO col VALUES(18,1700000000);
            CREATE TABLE decks(id,name); INSERT INTO decks VALUES(1,'Books'),(2,'Books'||char(31)||'Fiction'),(3,'Other');
            CREATE TABLE notetypes(id,name); INSERT INTO notetypes VALUES(1,'Basic');
            CREATE TABLE fields(ntid,name,ord); INSERT INTO fields VALUES(1,'Front',0),(1,'Word',1);
            CREATE TABLE notes(id,mid,flds); INSERT INTO notes VALUES(1,1,'skip'||char(31)||'閱讀'),(2,1,'skip'||char(31)||'雪');
            CREATE TABLE cards(id,nid,did,odid,queue,type,ivl,data,due DEFAULT 1,odue DEFAULT 0);
            INSERT INTO cards(id,nid,did,odid,queue,type,ivl,data) VALUES(1,1,2,0,2,2,30,''),(2,1,3,2,0,0,0,''),(3,2,2,0,-1,2,30,''),(4,2,3,0,2,2,30,'');
            CREATE TABLE revlog(id,cid,ease,ivl,lastIvl,type,time);
            INSERT INTO revlog VALUES(1700000000000,1,3,1,0,0,1000),(1700100000000,1,4,30,1,1,1200),
                (1700200000000,1,1,-60,30,1,1300),(1700300000000,1,3,24,-60,2,1400),(1700300000001,4,4,30,1,1,1500);")?;
        assert!(wal_of(&source).is_file());
        let s = Settings {
            sources: Some(BTreeMap::from([(
                "zh".into(),
                Source {
                    decks: vec![DeckRef {
                        id: 1,
                        name: "Books".into(),
                    }],
                    note_types: vec![NoteTypeSel {
                        id: 1,
                        name: "Basic".into(),
                        fields: vec!["Word".into()],
                    }],
                },
            )])),
            ..Default::default()
        };
        let seg = SegConfig::for_lang(
            SegmenterKind::Jieba,
            hanstat_reading_core::lang::Lang::Zh,
            &[],
        );
        let snapshot = || -> Result<Cursor> {
            let col = Collection::open_in(&source, &copies)?;
            col.conn.pragma_update(None, "query_only", true)?;
            let tx = col.conn.unchecked_transaction()?;
            let (ids, ords) = col.selection(&s, seg.language())?;
            let decks = all_deck_ids(&tx)?
                .into_iter()
                .filter(|(id, _)| ids.contains(id))
                .collect();
            let mut cursor = Cursor {
                hash: snapshot_hash(&tx, &s, &seg, 0)?,
                ..Default::default()
            };
            read(
                &tx,
                &s,
                &seg,
                &decks,
                &ords,
                &Scan::default(),
                &mut cursor,
                0,
                None,
            )?;
            Ok(cursor)
        };
        let first = snapshot()?;
        assert_eq!((first.cards.len(), first.reviews.len()), (3, 4));
        assert_eq!(first.cards[0].deck, "Books::Fiction");
        let batch = Batch {
            limits: vec![],
            version: 1,
            lang: "zh".into(),
            identity: digest("fixture"),
            fingerprint: first.hash.clone(),
            scanned: 1700400000000,
            threshold: None,
            suspended: false,
            cards: first.cards,
            reviews: first.reviews,
            source_name: None,
        };
        let mut history = Store::open(Path::new(":memory:"))?;
        for i in 0..3 {
            let preview=history.apply(json!({"op":"reviews","action":"stage","lang":"zh","file":serde_json::to_string(&batch)?}))?;
            let result=history.apply(json!({"op":"reviews","action":"commit","lang":"zh","clock":{"at":1700400000000_i64},"token":preview["token"]}))?;
            assert_eq!(result["duplicate"] == true, i > 0);
        }
        let chart = history.apply(json!({"op":"lexicon","lang":"zh","today":19682,"days":30}))?;
        assert!(chart.to_string().contains("+1 first +1 recovered -1 lost"));
        writer.execute_batch("UPDATE notes SET flds='skip'||char(31)||'月' WHERE id=1; DELETE FROM cards WHERE id=2; UPDATE revlog SET ease=2 WHERE id=1700000000000;")?;
        let second = snapshot()?;
        assert_ne!(second.hash, first.hash);
        assert_eq!(second.cards.len(), 2);
        assert_eq!(second.cards[0].words["月"], "月");
        assert_eq!(second.reviews[0].rating, 2);
        Ok(())
    }
}
