//! Settings and lists in the form that is synced.

use super::*;

pub(super) fn export_dictionary_config() -> Option<DictionaryConfig> {
    let root = hanstat::dict::root();
    let rows = hanstat::dict::manage::list(&root);
    let mut ordered_titles = Vec::new();
    let mut enabled_titles = Vec::new();
    for (entry, meta) in rows {
        let Some(title) = meta
            .map(|m| m.title.trim().to_owned())
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        if !ordered_titles.contains(&title) {
            ordered_titles.push(title.clone());
            if entry.enabled {
                enabled_titles.push(title);
            }
        }
    }
    (!ordered_titles.is_empty()).then(|| {
        let mut cfg = DictionaryConfig {
            ordered_titles,
            enabled_titles,
        };
        Relay::load().give_dictionaries(&mut cfg);
        cfg
    })
}

pub(super) fn apply_dictionary_config(
    cfg: &DictionaryConfig,
    apply_order: bool,
    apply_enabled: bool,
) -> Result<(), String> {
    Relay::update(|relay| relay.take_dictionaries(cfg, apply_order, apply_enabled))?;
    let root = hanstat::dict::root();
    hanstat::dict::manage::apply_synced_config(
        &root,
        &cfg.ordered_titles,
        apply_enabled.then_some(cfg.enabled_titles.as_slice()),
        apply_order,
        apply_enabled,
    )
    .map(|_| ())
}

fn column_value_wire(val: &ColValue) -> String {
    match val {
        ColValue::Text(t) => t.clone(),
        ColValue::Number(n) => format!("{n}"),
        ColValue::Yes(b) => b.to_string(),
        ColValue::Stars(n) => n.to_string(),
        ColValue::Date(days) => {
            let (y, m, d) = reading_stats::civil(i64::from(*days));
            format!("{y:04}-{m:02}-{d:02}")
        }
    }
}

pub(super) fn export_custom_columns_sync(cols: &Columns) -> Option<CustomColumnsSync> {
    if cols.fields.is_empty() && cols.deleted_fields.is_empty() && cols.value_updated.is_empty() {
        return None;
    }
    let valid_fids: HashSet<u32> = cols
        .fields
        .iter()
        .take(lan::MAX_CUSTOM_COLUMNS)
        .map(|f| f.id)
        .collect();
    let columns: Vec<CustomColumnDefSync> = cols
        .fields
        .iter()
        .take(lan::MAX_CUSTOM_COLUMNS)
        .map(|f| CustomColumnDefSync {
            id: f.id.to_string(),
            name: f.name.clone(),
            kind: f.ty.wire_kind().to_owned(),
            created_at: f.created_at,
            uid: f.uid.clone(),
            renamed_at: f.renamed_at,
        })
        .collect();
    let mut values = BTreeMap::new();
    let mut updated: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for (book_id, map) in &cols.values {
        if !lan::is_book_id(book_id) || values.len() >= lan::MAX_CUSTOM_COLUMN_BOOKS {
            continue;
        }
        let mut book_vals = BTreeMap::new();
        for (&fid, val) in map {
            if !valid_fids.contains(&fid) {
                continue;
            }
            let s = column_value_wire(val);
            if !s.is_empty() {
                book_vals.insert(fid.to_string(), s);
            }
        }
        if !book_vals.is_empty() {
            values.insert(book_id.clone(), book_vals);
        }
    }
    for (book_id, ts_map) in &cols.value_updated {
        if !lan::is_book_id(book_id) || updated.len() >= lan::MAX_CUSTOM_COLUMN_BOOKS {
            continue;
        }
        let mut book_updated = BTreeMap::new();
        for (&fid, &ts) in ts_map {
            if ts > 0 && valid_fids.contains(&fid) {
                book_updated.insert(fid.to_string(), ts);
            }
        }
        if !book_updated.is_empty() {
            updated.insert(book_id.clone(), book_updated);
        }
    }
    let deleted_columns: BTreeMap<String, u64> = cols
        .deleted_fields
        .iter()
        .take(lan::MAX_CUSTOM_COLUMNS * 4)
        .filter(|(k, v)| !k.trim().is_empty() && **v > 0)
        .map(|(k, &v)| (k.clone(), v))
        .collect();
    let sync = CustomColumnsSync {
        columns,
        values,
        updated,
        deleted_columns,
    };
    sync.any().then_some(sync)
}

pub(super) fn parse_iso_date_days(s: &str) -> Option<i32> {
    let mut parts = s.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let date = jiff::civil::date(y as i16, m as i8, d as i8);
    let epoch = jiff::civil::date(1970, 1, 1);
    Some(epoch.until(date).ok()?.get_days())
}

pub fn merge_custom_columns_sync(cols: &mut Columns, incoming: &CustomColumnsSync) -> bool {
    let mut changed = false;

    let field_is_deleted = |f: &Field, del: &BTreeMap<String, u64>| -> bool {
        let eff_ts = f.created_at.max(f.renamed_at);
        if !f.uid.is_empty()
            && del
                .get(&f.uid)
                .copied()
                .is_some_and(|del_ts| del_ts > f.created_at)
        {
            return true;
        }
        del.get(&f.canonical_key())
            .copied()
            .is_some_and(|del_ts| del_ts > eff_ts)
    };

    // 1. Merge deleted-column tombstones (LWW max timestamp).
    for (key, &del_ts) in &incoming.deleted_columns {
        if key.trim().is_empty() || del_ts == 0 {
            continue;
        }
        let entry = cols.deleted_fields.entry(key.clone()).or_insert(0);
        if del_ts > *entry {
            *entry = del_ts;
            changed = true;
        }
    }

    // 2. Map, rename (by UID), or create incoming columns BEFORE pruning by old name,
    //    using canonical Unicode trim+lowercase matching for legacy peers.
    let mut id_map: HashMap<String, (u32, FieldType)> = HashMap::new();
    for def in &incoming.columns {
        let ty = match def.kind.as_str() {
            "text" => FieldType::Text,
            "number" => FieldType::Number,
            "bool" | "yesno" => FieldType::YesNo,
            "rating" => FieldType::Rating,
            "date" => FieldType::Date,
            _ => continue,
        };
        let clean_name = def.name.trim();
        if clean_name.is_empty() {
            continue;
        }
        let key = lan::canonical_column_key(ty.wire_kind(), clean_name);
        let eff_ts = def.created_at.max(def.renamed_at);
        if (!def.uid.is_empty()
            && cols
                .deleted_fields
                .get(&def.uid)
                .copied()
                .is_some_and(|del_ts| del_ts > def.created_at))
            || cols
                .deleted_fields
                .get(&key)
                .copied()
                .is_some_and(|del_ts| del_ts > eff_ts)
        {
            continue;
        }
        let matched = if !def.uid.is_empty() {
            cols.fields
                .iter_mut()
                .find(|f| !f.uid.is_empty() && f.uid == def.uid && f.ty == ty)
        } else {
            None
        };
        let matched = match matched {
            Some(f) => Some(f),
            None => cols
                .fields
                .iter_mut()
                .find(|f| f.ty == ty && f.canonical_key() == key),
        };
        if let Some(existing) = matched {
            if def.created_at > existing.created_at {
                existing.created_at = def.created_at;
                changed = true;
            }
            let adopt_uid = !def.uid.is_empty()
                && (existing.uid.is_empty()
                    || (def.uid < existing.uid && existing.canonical_key() == key));
            if adopt_uid {
                existing.uid = def.uid.clone();
                changed = true;
            }
            if (def.renamed_at, clean_name) > (existing.renamed_at, existing.name.as_str()) {
                if existing.name != clean_name {
                    existing.name = clean_name.to_owned();
                }
                existing.renamed_at = def.renamed_at;
                changed = true;
            }
            id_map.insert(def.id.clone(), (existing.id, ty));
        } else {
            let new_id = cols.next_id;
            cols.next_id += 1;
            cols.fields.push(Field {
                id: new_id,
                name: clean_name.to_owned(),
                ty,
                created_at: def.created_at,
                uid: def.uid.clone(),
                renamed_at: def.renamed_at,
            });
            cols.order.push((HistCol::Field(new_id), true));
            id_map.insert(def.id.clone(), (new_id, ty));
            changed = true;
        }
    }

    // 2b. Prune local columns superseded by tombstones (after UID renames applied).
    let to_remove: Vec<u32> = cols
        .fields
        .iter()
        .filter(|f| field_is_deleted(f, &cols.deleted_fields))
        .map(|f| f.id)
        .collect();
    for fid in to_remove {
        cols.fields.retain(|f| f.id != fid);
        cols.order.retain(|(c, _)| *c != HistCol::Field(fid));
        for vals in cols.values.values_mut() {
            vals.remove(&fid);
        }
        for ts_map in cols.value_updated.values_mut() {
            ts_map.remove(&fid);
        }
        cols.values.retain(|_, v| !v.is_empty());
        cols.value_updated.retain(|_, v| !v.is_empty());
        cols.filters.retain(|(c, _)| *c != HistCol::Field(fid));
        cols.widths.remove(&HistCol::Field(fid));
        id_map.retain(|_, (mapped_fid, _)| *mapped_fid != fid);
        changed = true;
    }

    // 3. Merge cell values AND cell-clear timestamps (an `updated` entry with no `values` entry).
    let mut all_books: BTreeSet<&str> = BTreeSet::new();
    for bid in incoming.values.keys() {
        all_books.insert(bid.as_str());
    }
    for bid in incoming.updated.keys() {
        all_books.insert(bid.as_str());
    }
    for book_id in all_books {
        if !lan::is_book_id(book_id) {
            continue;
        }
        let inc_val_map = incoming.values.get(book_id);
        let inc_ts_map = incoming.updated.get(book_id);
        let mut raw_col_ids: BTreeSet<&str> = BTreeSet::new();
        if let Some(m) = inc_val_map {
            for k in m.keys() {
                raw_col_ids.insert(k.as_str());
            }
        }
        if let Some(m) = inc_ts_map {
            for k in m.keys() {
                raw_col_ids.insert(k.as_str());
            }
        }
        for raw_col_id in raw_col_ids {
            let Some(&(fid, ty)) = id_map.get(raw_col_id) else {
                continue;
            };
            let inc_ts = inc_ts_map
                .and_then(|m| m.get(raw_col_id))
                .copied()
                .unwrap_or(0);
            let local_ts = cols.value_updated_at(book_id, fid);
            let inc_val = inc_val_map
                .and_then(|m| m.get(raw_col_id))
                .and_then(|raw| match ty {
                    FieldType::Text => {
                        let t = raw.trim();
                        (!t.is_empty()).then(|| ColValue::Text(raw.clone()))
                    }
                    FieldType::Number => raw.trim().parse::<f64>().ok().map(ColValue::Number),
                    FieldType::YesNo => match raw.trim().to_ascii_lowercase().as_str() {
                        "true" | "1" | "yes" => Some(ColValue::Yes(true)),
                        "false" | "0" | "no" => Some(ColValue::Yes(false)),
                        _ => None,
                    },
                    FieldType::Rating => raw
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|&n| (1..=5).contains(&n))
                        .map(ColValue::Stars),
                    FieldType::Date => parse_iso_date_days(raw.trim()).map(ColValue::Date),
                });
            let local_val = cols.value(book_id, fid);
            match lan::lww_custom_cell(
                local_val.map(column_value_wire).as_deref(),
                local_ts,
                inc_val.as_ref().map(column_value_wire).as_deref(),
                inc_ts,
            ) {
                lan::CustomCellAction::Keep => {}
                lan::CustomCellAction::Set => {
                    cols.set_value_at(book_id, fid, inc_val, inc_ts);
                    changed = true;
                }
                lan::CustomCellAction::Clear => {
                    cols.set_value_at(book_id, fid, None, inc_ts);
                    changed = true;
                }
            }
        }
    }
    changed
}

pub(super) fn export_vocabulary_config(
    known: &hanstat::known::Settings,
) -> Option<lan::VocabularyConfig> {
    export_vocabulary_config_with(
        known,
        hanstat::load_user_dict().0,
        reading_stats::all_lookups(),
    )
}

pub(super) fn export_vocabulary_config_with(
    known: &hanstat::known::Settings,
    names_zh: Vec<String>,
    all_lookups: Vec<(hanstat_reading_core::lang::Lang, reading_stats::LookedUp)>,
) -> Option<lan::VocabularyConfig> {
    let mut lists = Vec::new();
    for list in &known.lists {
        lists.push(lan::VocabularyListSync {
            enabled: Some(list.enabled),
            lang: Some(hanstat_reading_core::lang::Lang::Zh),
            name: list.name.clone(),
            korean: false,
            words: list.words.clone(),
            id: list.id.clone(),
            updated_at: list.updated_at,
            word_added: list.word_added.clone(),
            word_removed: list.word_removed.clone(),
        });
    }
    for list in &known.korean.lists {
        lists.push(lan::VocabularyListSync {
            enabled: Some(list.enabled),
            lang: Some(hanstat_reading_core::lang::Lang::Ko),
            name: list.name.clone(),
            korean: true,
            words: list.words.clone(),
            id: list.id.clone(),
            updated_at: list.updated_at,
            word_added: list.word_added.clone(),
            word_removed: list.word_removed.clone(),
        });
    }
    let mut langs = std::collections::BTreeMap::new();
    for (tag, bucket) in &known.langs {
        let Some(lang) =
            hanstat_reading_core::lang::Lang::from_code(tag).filter(|l| !l.is_zh() && !l.is_ko())
        else {
            continue;
        };
        for list in &bucket.lists {
            lists.push(lan::VocabularyListSync {
                enabled: Some(list.enabled),
                lang: Some(lang),
                name: list.name.clone(),
                korean: false,
                words: list.words.clone(),
                id: list.id.clone(),
                updated_at: list.updated_at,
                word_added: list.word_added.clone(),
                word_removed: list.word_removed.clone(),
            });
        }
        let sync_bucket = lan::VocabLangSync {
            levels: bucket.levels.clone(),
            marked: bucket.marked.clone(),
            unknown: bucket.unknown.clone(),
            names: bucket.names.clone(),
            taken_back: bucket.taken_back.clone(),
        };
        if !sync_bucket.is_empty() {
            langs.insert(lang.tag().to_owned(), sync_bucket);
        }
    }
    lists.truncate(lan::MAX_VOCAB_LISTS);
    let cfg = lan::VocabularyConfig {
        hsk2025: known.levels.clone(),
        hsk2021: known.hsk2021.clone(),
        hsk2: known.hsk2.clone(),
        tocfl: known.tocfl.clone(),
        korean_levels: known.korean.levels.clone(),
        marked_zh: known.marked.clone(),
        unknown_zh: known.unknown.clone(),
        names_zh,
        marked_ko: known.korean.marked.clone(),
        unknown_ko: known.korean.unknown.clone(),
        names_ko: known.korean.names.clone(),
        langs,
        lists,
        across: hanstat_reading_core::lang::Lang::ALL
            .into_iter()
            .filter_map(|lang| {
                let snapshot = known.across_snapshot(lang);
                (!snapshot.words.is_empty() || snapshot.meta.profiles >= 2)
                    .then(|| (lang.tag().to_owned(), snapshot))
            })
            .collect(),
        read_books: known
            .read
            .iter()
            .map(|b| lan::ReadBookSync {
                lang: Some(b.lang()),
                id: b.id.clone(),
                korean: b.korean,
                title: b.title.clone(),
                read: b.read,
                percent: b.percent,
                min_count: b.min_count,
                words: b.words.clone(),
                no_words: b.no_words,
                started: b.started,
                finished: b.finished,
                han: b.han,
            })
            .collect(),
        taken_back_zh: known.taken_back.clone(),
        taken_back_ko: known.korean.taken_back.clone(),
        lookups: all_lookups
            .into_iter()
            .take(lan::MAX_LOOKUPS)
            .map(|(lang, l)| lan::LookupSync {
                word: l.word,
                korean: lang.is_ko(),
                lang: Some(lang),
                count: l.count,
                first: l.first,
                last: l.last,
                book: l.book,
            })
            .collect(),
        level_states: known.sync_meta.level_states.clone(),
        word_states: known.sync_meta.word_states.clone(),
        name_states: known.sync_meta.name_states.clone(),
        taken_back_states: known.sync_meta.taken_back_states.clone(),
        deleted_lists: known.sync_meta.deleted_lists.clone(),
        lookup_removed: reading_stats::lookup_removed_snapshot(),
    };
    cfg.any().then_some(cfg)
}

pub fn merge_vocabulary_config(
    known: &mut hanstat::known::Settings,
    incoming: &lan::VocabularyConfig,
    tombstones: &hanstat::android_lan_core::tombstones::LocalSyncTombstones,
) {
    tombstones.prune_unmarked_read(known);
    let mut filtered;
    let incoming = if incoming
        .read_books
        .iter()
        .any(|b| tombstones.synced.is_read_unmarked(&b.id, b.read))
    {
        filtered = incoming.clone();
        filtered.read_books.retain(|b| {
            let drop = tombstones.synced.is_read_unmarked(&b.id, b.read);
            if drop && !b.no_words {
                filtered.across.remove(b.lang().tag());
            }
            !drop
        });
        &filtered
    } else {
        incoming
    };
    let (mut names_zh, _) = hanstat::load_user_dict();
    let names_zh_before = names_zh.clone();
    if merge_vocabulary_config_with(known, &mut names_zh, incoming) && names_zh != names_zh_before {
        let _ = hanstat::save_user_dict(&names_zh);
        crate::views::vocab_modal::invalidate_user_dict_cache();
    }
}

pub(super) fn merge_vocabulary_config_with(
    known: &mut hanstat::known::Settings,
    names_zh: &mut Vec<String>,
    incoming: &lan::VocabularyConfig,
) -> bool {
    let mut current =
        export_vocabulary_config_with(known, names_zh.clone(), Vec::new()).unwrap_or_default();
    current.names_zh = names_zh.clone();
    if !current.merge(incoming) {
        return false;
    }
    known.levels = current.hsk2025;
    known.hsk2021 = current.hsk2021;
    known.hsk2 = current.hsk2;
    known.tocfl = current.tocfl;
    known.korean.levels = current.korean_levels;
    known.unknown = current.unknown_zh;
    known.marked = current.marked_zh;
    known.korean.unknown = current.unknown_ko;
    known.korean.marked = current.marked_ko;
    known.korean.names = current.names_ko;
    known.taken_back = current.taken_back_zh;
    known.korean.taken_back = current.taken_back_ko;
    known.sync_meta.level_states = current.level_states;
    known.sync_meta.word_states = current.word_states;
    known.sync_meta.name_states = current.name_states;
    known.sync_meta.taken_back_states = current.taken_back_states;
    known.sync_meta.deleted_lists = current.deleted_lists.clone();

    if !incoming.lookup_removed.is_empty()
        && reading_stats::merge_lookup_removed(&incoming.lookup_removed)
    {
        let _ = reading_stats::save();
    }

    for (tag, bucket) in current.langs {
        let Some(lang) =
            hanstat_reading_core::lang::Lang::from_code(&tag).filter(|l| !l.is_zh() && !l.is_ko())
        else {
            continue;
        };
        if let Some(dst) = known.lang_words_mut(lang) {
            dst.levels = bucket.levels;
            dst.unknown = bucket.unknown;
            dst.marked = bucket.marked;
            dst.names = bucket.names;
            dst.taken_back = bucket.taken_back;
        }
    }

    *names_zh = current.names_zh;
    for lang in hanstat_reading_core::lang::Lang::ALL {
        known.set_across_snapshot(lang, current.across.remove(lang.tag()).unwrap_or_default());
    }

    let added: HashMap<String, usize> =
        known.read.iter().map(|b| (b.id.clone(), b.added)).collect();
    known.read = current
        .read_books
        .into_iter()
        .map(|b| {
            let lang = b.lang();
            let mut rb = hanstat::known::ReadBook {
                added: added.get(&b.id).copied().unwrap_or(0),
                id: b.id,
                title: b.title,
                read: b.read,
                percent: b.percent,
                min_count: b.min_count,
                words: b.words,
                no_words: b.no_words,
                started: b.started,
                finished: b.finished,
                han: b.han,
                ..Default::default()
            };
            rb.set_lang(lang);
            rb
        })
        .collect();

    // Remove locally deleted lists superseded by `deleted_lists` tombstones.
    let retain_list = |lang_tag: &str, l: &hanstat::known::WordList| -> bool {
        let del = &known.sync_meta.deleted_lists;
        let by_id = !l.id.is_empty()
            && del
                .get(&l.id)
                .copied()
                .is_some_and(|ts| ts > 0 && ts >= l.updated_at);
        let legacy_key = format!("{lang_tag}|{}", l.name.trim());
        let android_key = format!("{lang_tag}:{}", l.name.trim());
        let by_name = [legacy_key, android_key]
            .iter()
            .any(|key| del.get(key).is_some_and(|&ts| ts > 0 && ts >= l.updated_at));
        !(by_id || by_name)
    };
    known.lists.retain(|l| retain_list("zh", l));
    known.korean.lists.retain(|l| retain_list("ko", l));
    for (tag, bucket) in &mut known.langs {
        let t = tag.clone();
        bucket.lists.retain(|l| retain_list(&t, l));
    }

    for list in current.lists {
        let list_lang = list.lang();
        let target = match list_lang {
            hanstat_reading_core::lang::Lang::Zh => &mut known.lists,
            hanstat_reading_core::lang::Lang::Ko => &mut known.korean.lists,
            other => match known.lang_words_mut(other) {
                Some(w) => &mut w.lists,
                None => continue,
            },
        };
        let existing = if !list.id.is_empty() {
            target
                .iter_mut()
                .find(|l| !l.id.is_empty() && l.id == list.id)
        } else {
            None
        };
        let existing = match existing {
            Some(e) => Some(e),
            None => target.iter_mut().find(|l| l.name == list.name),
        };
        if let Some(existing) = existing {
            if !list.id.is_empty() && existing.id.is_empty() {
                existing.id = list.id;
            }
            existing.enabled = list.enabled.unwrap_or(existing.enabled);
            if (list.updated_at, &list.name) > (existing.updated_at, &existing.name) {
                existing.name = list.name;
                existing.updated_at = list.updated_at;
            }
            existing.words = list.words;
            existing.word_added = list.word_added;
            existing.word_removed = list.word_removed;
        } else {
            target.push(hanstat::known::WordList {
                name: list.name,
                path: PathBuf::new(),
                words: list.words,
                enabled: list.enabled.unwrap_or(true),
                id: list.id,
                updated_at: list.updated_at,
                word_added: list.word_added,
                word_removed: list.word_removed,
            });
        }
    }
    true
}

#[cfg(feature = "lastingtales")]
pub(super) fn export_lastingtales_sync(
    settings: &hanstat::settings::Settings,
    settings_updated_at: u64,
) -> Option<LastingTalesSync> {
    let lt_store = hanstat::lastingtales::store::Store::load();
    let mode_str = match settings.lastingtales.post_mode {
        hanstat::settings::LastingTalesPostMode::Manual => "manual",
        hanstat::settings::LastingTalesPostMode::OnBookClose => "on_book_close",
        hanstat::settings::LastingTalesPostMode::OnChapterFinish => "on_chapter_finish",
    };
    let sync = lt_store.export_sync(
        Some(mode_str.to_owned()),
        Some(settings.lastingtales.fetch_journeys_on_start),
        settings_updated_at,
    );
    sync.any().then_some(sync)
}

#[cfg(not(feature = "lastingtales"))]
pub(super) fn export_lastingtales_sync(
    _settings: &hanstat::settings::Settings,
    _settings_updated_at: u64,
) -> Option<LastingTalesSync> {
    None
}

#[cfg(feature = "lastingtales")]
pub(super) fn apply_lastingtales_sync(
    settings: &mut hanstat::settings::Settings,
    incoming: &LastingTalesSync,
    ts: &mut SettingsSyncTimestamps,
) -> Result<bool, String> {
    let mut lt_store = hanstat::lastingtales::store::Store::load();
    let mut changed = lt_store.merge_sync(incoming);
    if changed {
        lt_store.save()?;
    }
    if ts.should_apply("lastingtales", incoming.settings_updated_at) {
        let mut settings_dirty = false;
        if let Some(ref mode_str) = incoming.post_mode {
            let mode = match mode_str.as_str() {
                "on_book_close" => hanstat::settings::LastingTalesPostMode::OnBookClose,
                "on_chapter_finish" => hanstat::settings::LastingTalesPostMode::OnChapterFinish,
                _ => hanstat::settings::LastingTalesPostMode::Manual,
            };
            if settings.lastingtales.post_mode != mode {
                settings.lastingtales.post_mode = mode;
                settings_dirty = true;
            }
        }
        if let Some(fetch) = incoming.fetch_journeys_on_start
            && settings.lastingtales.fetch_journeys_on_start != fetch
        {
            settings.lastingtales.fetch_journeys_on_start = fetch;
            settings_dirty = true;
        }
        if settings_dirty {
            settings.save()?;
            changed = true;
        }
        ts.adopt("lastingtales", incoming.settings_updated_at);
    }
    Ok(changed)
}

#[cfg(not(feature = "lastingtales"))]
pub(super) fn apply_lastingtales_sync(
    _settings: &mut hanstat::settings::Settings,
    _incoming: &LastingTalesSync,
    _ts: &mut SettingsSyncTimestamps,
) -> Result<bool, String> {
    Ok(false)
}

pub(super) fn export_desktop_custom_themes() -> lan::CustomThemesSync {
    let themes = crate::theme::load_custom_themes();
    let meta = crate::theme::load_custom_themes_meta();
    let items = themes
        .into_iter()
        .map(|t| {
            let page_u32 = crate::theme::parse_hex_u32(&t.page).unwrap_or(0x1e1e2e);
            let r = ((page_u32 >> 16) & 0xff) as f32;
            let g = ((page_u32 >> 8) & 0xff) as f32;
            let b = (page_u32 & 0xff) as f32;
            let dark = (0.299 * r + 0.587 * g + 0.114 * b) < 128.0;
            let updated_at = meta.updated_at.get(&t.id).copied().unwrap_or(1).max(1);
            lan::CustomThemeSync {
                id: t.id,
                name: t.name,
                dark,
                page: t.page,
                desk: t.desk,
                bar: t.bar,
                ink: t.ink,
                text: t.text,
                subtle: t.subtle,
                muted: t.muted,
                accent: t.accent,
                yellow: t.yellow,
                cyan: t.cyan,
                red: t.red,
                orange: t.orange,
                words: t.words.to_vec(),
                updated_at,
            }
        })
        .collect();
    lan::CustomThemesSync {
        themes: items,
        deleted: meta.deleted,
    }
}

pub(super) fn merge_desktop_custom_themes(
    incoming: &lan::CustomThemesSync,
) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let mut local = export_desktop_custom_themes();
    if !local.merge(incoming) {
        return Ok(false);
    }
    let mut next_meta = crate::theme::CustomThemesSyncMeta {
        updated_at: BTreeMap::new(),
        deleted: local.deleted.clone(),
    };
    let specs: Vec<crate::theme::CustomThemeSpec> = local
        .themes
        .into_iter()
        .map(|t| {
            next_meta
                .updated_at
                .insert(t.id.clone(), t.updated_at.max(1));
            let mut words = crate::theme::CustomThemeSpec::default().words;
            for (i, w) in t.words.into_iter().take(5).enumerate() {
                words[i] = w;
            }
            crate::theme::CustomThemeSpec {
                id: t.id,
                name: t.name,
                page: t.page,
                desk: t.desk,
                bar: t.bar,
                ink: t.ink,
                text: t.text,
                subtle: t.subtle,
                muted: t.muted,
                accent: t.accent,
                yellow: t.yellow,
                cyan: t.cyan,
                red: t.red,
                orange: t.orange,
                words,
            }
        })
        .collect();
    crate::theme::save_custom_themes_raw(&specs)?;
    let _ = crate::theme::save_custom_themes_meta(&next_meta);
    Ok(true)
}

pub(super) fn export_desktop_reader_presets() -> lan::ReaderPresetsSync {
    crate::presets::ReaderPresetsStore::load().data
}

pub(super) fn merge_desktop_reader_presets(
    incoming: &lan::ReaderPresetsSync,
) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let mut store = crate::presets::ReaderPresetsStore::load();
    store.merge_sync(incoming)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct ReadingPlanMarksFile {
    pub(super) excluded_by_lang: BTreeMap<String, BTreeMap<String, lan::BookBoolMark>>,
    pub(super) manual_order: BTreeMap<String, lan::ManualOrderMark>,
    pub(super) reinforce: BTreeMap<String, lan::ReinforceMark>,
}

/// The name of an enum's value as its settings file writes it.
fn serde_name<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::new(),
    }
}

fn from_serde_name<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
}

pub(super) fn reading_plan_marks_path() -> PathBuf {
    hanstat::models::app_dir().join("reading-plan-marks.json")
}

pub(super) fn load_reading_plan_marks() -> ReadingPlanMarksFile {
    hanstat::saver::load_json(&reading_plan_marks_path()).unwrap_or_default()
}

pub(super) fn save_reading_plan_marks(m: &ReadingPlanMarksFile) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(m).map_err(|e| e.to_string())?;
    hanstat::saver::write(&reading_plan_marks_path(), json)
}

pub(super) fn export_desktop_reading_plan(
    book_langs: &BTreeMap<String, String>,
) -> lan::ReadingPlanSync {
    let (p, _) = hanstat::plan::Settings::load();
    let mut marks = load_reading_plan_marks();
    let mode = match p.mode {
        hanstat::plan::Mode::Read => "read",
        hanstat::plan::Mode::Study => "study",
    };
    let objective = match p.objective {
        hanstat::plan::Objective::Peak => "peak",
        hanstat::plan::Objective::Total => "total",
    };
    let now_ms = now_unix_ms().max(1);
    let left_out_set: HashSet<&str> = p.left_out.iter().map(String::as_str).collect();
    let mut marks_dirty = false;
    // Detect books newly un-excluded locally and record `value: false` tombstones.
    for lang_map in marks.excluded_by_lang.values_mut() {
        for (bid, mark) in lang_map.iter_mut() {
            if mark.value && !left_out_set.contains(bid.as_str()) {
                mark.value = false;
                mark.at = now_ms;
                marks_dirty = true;
            }
        }
    }
    let mut excluded = BTreeMap::new();
    for bid in &p.left_out {
        if !lan::is_book_id(bid) {
            continue;
        }
        let lang_tag = book_langs
            .get(bid)
            .cloned()
            .unwrap_or_else(|| "zh".to_owned());
        let lang_map = marks.excluded_by_lang.entry(lang_tag).or_default();
        let entry = lang_map.entry(bid.clone()).or_insert_with(|| {
            marks_dirty = true;
            lan::BookBoolMark {
                value: true,
                at: now_ms,
            }
        });
        if !entry.value {
            entry.value = true;
            entry.at = now_ms;
            marks_dirty = true;
        }
        excluded.insert(bid.clone(), *entry);
    }
    // Also mirror un-exclusion tombstones into flat `excluded` for older peers.
    for lang_map in marks.excluded_by_lang.values() {
        for (bid, &mark) in lang_map {
            excluded
                .entry(bid.clone())
                .and_modify(|cur| {
                    if mark.at > cur.at {
                        *cur = mark;
                    }
                })
                .or_insert(mark);
        }
    }
    if marks_dirty {
        let _ = save_reading_plan_marks(&marks);
    }
    let mut orders = lan::ReadingPlanSync {
        manual_order: marks.manual_order,
        reinforce: marks.reinforce,
        ..Default::default()
    };
    for lang in hanstat_reading_core::lang::Lang::ALL {
        let order = p.manual_order(lang).cloned().unwrap_or_default();
        // An order from before changes were dated is older than any other.
        let first = (!order.is_empty()).then(|| lan::ReinforceMark {
            at: 1,
            ..Default::default()
        });
        if let Some(mark) = p.ordered.get(lang.tag()).copied().or(first) {
            orders.set_order(lang.tag(), &order, mark, |id| book_langs.get(id).cloned())
        }
    }
    lan::ReadingPlanSync {
        mode: mode.to_owned(),
        objective: objective.to_owned(),
        fixed_books: u32::from(p.fixed),
        target_pct_tenths: (p.target * 10.0).round().clamp(0.0, 1000.0) as u16,
        learn_words: p.learn as u32,
        incidental: p.incidental_on,
        lookahead: (p.lookahead * 10.0).round().clamp(0.0, 500.0) as u32,
        read_percent: p.read_percent,
        read_min_count: p.read_min_count,
        keep_series: p.keep_series,
        duchinese_out: p.duchinese_out != hanstat::plan::DuChineseOut::Nothing,
        duchinese_out_mode: serde_name(&p.duchinese_out),
        exact: true,
        settings_updated_at: SettingsSyncTimestamps::load().get("reading_plan"),
        excluded,
        excluded_by_lang: marks.excluded_by_lang,
        manual_order: orders.manual_order,
        reinforce: orders.reinforce,
    }
}

pub(super) fn merge_desktop_reading_plan(
    incoming: &lan::ReadingPlanSync,
    book_langs: &BTreeMap<String, String>,
) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let mut local = export_desktop_reading_plan(book_langs);
    let changed = local.merge(incoming);
    let (mut p, _) = hanstat::plan::Settings::load();
    // Also without news: books can have arrived after their places did.
    let mut moved = false;
    for lang in hanstat_reading_core::lang::Lang::ALL {
        if let Some((order, mark)) = local.order(lang.tag(), |id| book_langs.get(id).cloned())
            && (p.manual_order(lang).map_or(&[][..], Vec::as_slice) != order
                || p.ordered.get(lang.tag()) != Some(&mark))
        {
            p.set_order(lang, order, mark);
            moved = true
        }
    }
    if !changed && !moved {
        return Ok(false);
    }
    if !local.mode.is_empty() {
        p.mode = if local.mode == "study" {
            hanstat::plan::Mode::Study
        } else {
            hanstat::plan::Mode::Read
        };
    }
    if !local.objective.is_empty() {
        p.objective = if local.objective == "total" || local.objective == "average" {
            hanstat::plan::Objective::Total
        } else {
            hanstat::plan::Objective::Peak
        };
    }
    p.fixed = local.fixed_books != 0;
    if local.exact || local.target_pct_tenths > 0 {
        p.target = f64::from(local.target_pct_tenths) / 10.0;
    }
    if local.exact || local.learn_words > 0 {
        p.learn = local.learn_words as usize;
    }
    p.incidental_on = local.incidental;
    // `lookahead` is encoded in tenths (0..=50 -> 0.0..=5.0x) on v4, or legacy 0..=5 integers.
    if local.exact || local.lookahead > 0 {
        p.lookahead = if !local.exact && local.lookahead <= 5 {
            local.lookahead as f32
        } else {
            (local.lookahead as f32 / 10.0).clamp(0.0, 5.0)
        };
    }
    p.read_percent = local.read_percent.clamp(1, 100);
    p.read_min_count = local.read_min_count.max(1);
    p.keep_series = local.keep_series;
    p.duchinese_out = if let Some(mode) = from_serde_name(&local.duchinese_out_mode) {
        mode
    } else if local.duchinese_out {
        hanstat::plan::DuChineseOut::Articles
    } else {
        hanstat::plan::DuChineseOut::Nothing
    };
    let mut merged_marks: BTreeMap<String, lan::BookBoolMark> = local.excluded.clone();
    for lang_map in local.excluded_by_lang.values() {
        for (bid, &mark) in lang_map {
            merged_marks
                .entry(bid.clone())
                .and_modify(|cur| {
                    if mark.at > cur.at {
                        *cur = mark;
                    }
                })
                .or_insert(mark);
        }
    }
    for (bid, mark) in &merged_marks {
        if mark.value {
            if !p.left_out.contains(bid) {
                p.left_out.push(bid.clone());
            }
        } else {
            p.left_out.retain(|x| x != bid);
        }
    }
    // The plan first: a mark without its book left out would read as taken back here.
    p.save()?;
    save_reading_plan_marks(&ReadingPlanMarksFile {
        excluded_by_lang: local.excluded_by_lang.clone(),
        manual_order: local.manual_order.clone(),
        reinforce: local.reinforce.clone(),
    })?;
    if local.settings_updated_at > 0 {
        let mut ts = SettingsSyncTimestamps::load();
        ts.adopt("reading_plan", local.settings_updated_at);
        ts.merge_and_save();
    }
    Ok(true)
}

pub(super) fn catalogue_sync_cache_path() -> PathBuf {
    hanstat::models::app_dir().join("catalogue-sync.json")
}

pub(super) fn save_desktop_catalogue_registry(
    reg: &lan::CatalogueRegistrySync,
) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(reg).map_err(|e| e.to_string())?;
    hanstat::saver::write(&catalogue_sync_cache_path(), json)
}

pub(super) fn load_desktop_catalogue_registry(
    local_books: &BTreeMap<String, (String, PathBuf)>,
) -> lan::CatalogueRegistrySync {
    let mut reg: lan::CatalogueRegistrySync =
        hanstat::saver::load_json(&catalogue_sync_cache_path()).unwrap_or_default();
    let mut installed = lan::CatalogueRegistrySync::default();
    let dc = hanstat::duchinese_core::store::Records::load();
    for rec in &dc.books {
        let Some((book_id, _)) = local_books.iter().find(|(_, (_, p))| {
            p == &rec.path
                || (p.exists()
                    && rec.path.exists()
                    && std::fs::canonicalize(p).ok() == std::fs::canonicalize(&rec.path).ok())
        }) else {
            continue;
        };
        if !lan::is_book_id(book_id) {
            continue;
        }
        installed.entries.insert(
            format!(
                "duchinese:{}:{}",
                rec.course.id,
                if rec.traditional { "trad" } else { "simp" }
            ),
            lan::CatalogueEntrySync {
                book_id: book_id.clone(),
                chapter_count: rec.chapters.len() as u32,
                has_audio: rec.audio,
                updated_at: rec.added_at.max(rec.checked).saturating_mul(1000).max(1),
                options_json: String::new(),
            },
        );
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        let jjwxc = hanstat::jjwxc_core::store::Store::new();
        for st in jjwxc.all_states() {
            if !lan::is_book_id(&st.book_id) || !local_books.contains_key(&st.book_id) {
                continue;
            }
            installed.entries.insert(
                format!("jjwxc:{}", st.novel_id),
                lan::CatalogueEntrySync {
                    book_id: st.book_id.clone(),
                    chapter_count: st.chapters.len() as u32,
                    has_audio: false,
                    updated_at: 1,
                    options_json: String::new(),
                },
            );
        }
    }
    // The local inventory may have fewer chapters or lack audio/options
    // already learned from another device.
    reg.merge_with_rekeys(&installed);
    reg
}

pub(super) fn export_desktop_reading_speeds(
    settings: &hanstat::settings::Settings,
    updated_at: u64,
) -> lan::ReadingSpeedsSync {
    let mut speeds = BTreeMap::new();
    let mut cleared_speeds = Vec::new();
    if settings.cpm_by_hand {
        speeds.insert(
            "zh".to_owned(),
            settings.cpm.round().clamp(10.0, 5000.0) as u32,
        );
    } else {
        cleared_speeds.push("zh".to_owned());
    }
    if settings.ko_cpm_by_hand {
        speeds.insert(
            "ko".to_owned(),
            settings.ko_cpm.round().clamp(10.0, 5000.0) as u32,
        );
    } else {
        cleared_speeds.push("ko".to_owned());
    }
    for lang in hanstat_reading_core::lang::Lang::ALL {
        let tag = lang.tag();
        if tag == "zh" || tag == "ko" {
            continue;
        }
        if let Some(ls) = settings.speeds.get(tag)
            && ls.by_hand
        {
            speeds.insert(tag.to_owned(), ls.cpm.round().clamp(10.0, 5000.0) as u32);
        } else {
            cleared_speeds.push(tag.to_owned());
        }
    }
    let (plan_s, _) = hanstat::plan::Settings::load();
    let (anki_s, _) = hanstat::anki::Settings::load();
    lan::ReadingSpeedsSync {
        speeds,
        cleared_speeds,
        writing_style: if settings.writing_style {
            "on".to_owned()
        } else {
            "off".to_owned()
        },
        style_weight_hundredths: (settings.style_weight * 100.0).round().clamp(0.0, 1000.0) as u16,
        match_script_variants: anki_s.match_across_scripts,
        match_word_forms: Some(hanstat::known::Settings::load().0.match_word_forms),
        read_mark_percent: plan_s.read_percent.clamp(1, 100),
        read_mark_min_count: plan_s.read_min_count.clamp(1, 999),
        updated_at,
    }
}

pub(super) fn export_desktop_anki_config(updated_at: u64) -> Option<lan::AnkiSyncConfig> {
    let popup = crate::dict_popup::PopupConfig::load();
    let (anki_s, _) = hanstat::anki::Settings::load();
    let cards = &popup.anki;
    let mut profiles = BTreeMap::new();
    for lang in hanstat_reading_core::lang::Lang::ALL {
        let p = cards.profile(lang);
        if p.deck.trim().is_empty() && p.model.trim().is_empty() && p.fields.is_empty() {
            continue;
        }
        let fields: BTreeMap<String, String> = p.fields.iter().cloned().collect();
        let tags: Vec<String> = p
            .tags
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect();
        let scope_key = match p.duplicate_scope {
            hanstat::anki_connect::DuplicateScope::Deck => "deck",
            hanstat::anki_connect::DuplicateScope::Collection => "collection",
        };
        profiles.insert(
            lang.tag().to_owned(),
            lan::AnkiCardProfileSync {
                deck_name: p.deck.clone(),
                model_name: p.model.clone(),
                fields,
                tags,
                duplicate_scope: scope_key.to_owned(),
            },
        );
    }
    let source = |s: &hanstat::anki::Source| lan::AnkiSourceSync {
        decks: s.decks.iter().map(|d| d.name.clone()).collect(),
        note_types: s
            .note_types
            .iter()
            .map(|nt| lan::AnkiNoteTypeScanSync {
                note_type: nt.name.clone(),
                fields: nt.fields.clone(),
                lang: String::new(),
            })
            .collect(),
    };
    let sources = anki_s.sources.as_ref().map(|m| {
        m.iter()
            .filter(|(_, s)| !s.is_empty())
            .map(|(lang, s)| (lang.clone(), source(s)))
            .collect::<BTreeMap<_, _>>()
    });
    let lan::AnkiSourceSync {
        decks: scan_decks,
        note_types: scan_note_types,
    } = source(&anki_s.shared);
    if profiles.is_empty() && scan_decks.is_empty() && scan_note_types.is_empty() && updated_at == 0
    {
        return None;
    }
    // Strictly excludes `cards.url` and `cards.key` (local AnkiConnect credentials stay local).
    Some(lan::AnkiSyncConfig {
        sources,
        scan_decks,
        scan_note_types,
        include_suspended: anki_s.include_suspended,
        match_across_scripts: anki_s.match_across_scripts,
        mature_by_stability: anki_s.mature_by_stability,
        mature_stability_days: anki_s.mature_stability_days,
        profiles,
        updated_at,
    })
}

/// Take over the decks and note types that count, language by language.
pub(super) fn apply_anki_sources(
    anki: &mut hanstat::anki::Settings,
    incoming: &lan::AnkiSyncConfig,
) -> bool {
    use hanstat::anki::{DeckRef, NoteTypeSel, Source};
    // Ids differ between collections; a name finds its deck (`Source::rebind`).
    let known = anki.shared.clone();
    let source = |decks: &[String], types: &[lan::AnkiNoteTypeScanSync]| Source {
        decks: decks
            .iter()
            .map(|name| DeckRef {
                id: known
                    .decks
                    .iter()
                    .find(|d| d.name == *name)
                    .map_or(0, |d| d.id),
                name: name.clone(),
            })
            .collect(),
        note_types: types
            .iter()
            .map(|nt| NoteTypeSel {
                id: known
                    .note_types
                    .iter()
                    .find(|n| n.name == nt.note_type)
                    .map_or(0, |n| n.id),
                name: nt.note_type.clone(),
                fields: nt.fields.clone(),
            })
            .collect(),
    };
    if let Some(inc) = &incoming.sources {
        let next: BTreeMap<String, Source> = inc
            .iter()
            .map(|(lang, s)| (lang.clone(), source(&s.decks, &s.note_types)))
            .collect();
        let changed = anki.sources.as_ref() != Some(&next);
        anki.sources = Some(next);
        return changed;
    }
    // One choice for all languages. It says nothing about which language a deck
    // is for, so it only counts here while ours isn't divided either.
    if anki.sources.is_some() {
        return false;
    }
    let mut next = anki.shared.clone();
    let inc = source(&incoming.scan_decks, &incoming.scan_note_types);
    if !inc.decks.is_empty() {
        next.decks = inc.decks;
    }
    if !inc.note_types.is_empty() {
        next.note_types = inc.note_types;
    }
    let changed = anki.shared != next;
    anki.shared = next;
    changed
}

pub(super) fn apply_desktop_anki_config(incoming: &lan::AnkiSyncConfig) -> Result<bool, String> {
    let mut popup = crate::dict_popup::PopupConfig::load();
    let mut popup_changed = false;
    for (tag, prof) in &incoming.profiles {
        let Some(lang) = hanstat_reading_core::lang::Lang::from_code(tag) else {
            continue;
        };
        let dst = popup.anki.profile_mut(lang);
        let new_fields: Vec<(String, String)> = prof
            .fields
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let new_tags = prof.tags.join(" ");
        let new_scope = match prof.duplicate_scope.to_ascii_lowercase().as_str() {
            "collection" => hanstat::anki_connect::DuplicateScope::Collection,
            "deck" | "deck-root" | "deckroot" => hanstat::anki_connect::DuplicateScope::Deck,
            _ => dst.duplicate_scope,
        };
        if dst.deck != prof.deck_name
            || dst.model != prof.model_name
            || dst.fields != new_fields
            || dst.tags != new_tags
            || dst.duplicate_scope != new_scope
        {
            dst.deck = prof.deck_name.clone();
            dst.model = prof.model_name.clone();
            dst.fields = new_fields;
            dst.tags = new_tags;
            dst.duplicate_scope = new_scope;
            popup_changed = true;
        }
    }
    if popup_changed {
        popup.save_from_sync();
    }

    let (mut anki_s, _) = hanstat::anki::Settings::load();
    let mut anki_changed = false;
    if anki_s.include_suspended != incoming.include_suspended {
        anki_s.include_suspended = incoming.include_suspended;
        anki_changed = true;
    }
    if anki_s.match_across_scripts != incoming.match_across_scripts {
        anki_s.match_across_scripts = incoming.match_across_scripts;
        anki_changed = true;
    }
    if anki_s.mature_by_stability != incoming.mature_by_stability {
        anki_s.mature_by_stability = incoming.mature_by_stability;
        anki_changed = true;
    }
    if incoming.mature_stability_days > 0
        && anki_s.mature_stability_days != incoming.mature_stability_days
    {
        anki_s.mature_stability_days = incoming.mature_stability_days;
        anki_changed = true;
    }
    anki_changed |= apply_anki_sources(&mut anki_s, incoming);
    if anki_changed {
        anki_s.save()?;
    }
    Ok(popup_changed || anki_changed)
}

type Rgb = [u8; 3];

/// The pitch and gender colours that the settings offer besides the theme's.
pub(super) const PITCH_PASTEL: [Rgb; 4] = [
    [137, 180, 250],
    [243, 139, 168],
    [250, 179, 135],
    [166, 227, 161],
];
pub(super) const PITCH_BRIGHT: [Rgb; 4] =
    [[38, 139, 210], [220, 50, 47], [230, 140, 30], [46, 160, 67]];
pub(super) const GENDER_PASTEL: [Rgb; 3] = [[116, 168, 232], [232, 128, 148], [122, 198, 144]];
pub(super) const GENDER_BRIGHT: [Rgb; 3] = [[37, 99, 235], [220, 38, 38], [22, 163, 74]];

/// Empty for colours that are none of these.
pub(super) fn palette_name<const N: usize>(
    colors: Option<[Rgb; N]>,
    pastel: [Rgb; N],
    bright: [Rgb; N],
) -> &'static str {
    match colors {
        None => "theme",
        Some(c) if c == pastel => "pastel",
        Some(c) if c == bright => "bright",
        Some(_) => "",
    }
}

/// `None` for a name that is none of these.
pub(super) fn palette_colors<const N: usize>(
    name: &str,
    pastel: [Rgb; N],
    bright: [Rgb; N],
) -> Option<Option<[Rgb; N]>> {
    match name {
        "theme" => Some(None),
        "pastel" => Some(Some(pastel)),
        "bright" => Some(Some(bright)),
        _ => None,
    }
}

pub(super) fn export_desktop_popup_settings(updated_at: u64) -> lan::PopupSyncSettings {
    let p = crate::dict_popup::PopupConfig::load();
    let tone_rgb = p
        .custom_tone_colors
        .map(|arr| {
            arr.iter()
                .map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))
                .collect()
        })
        .unwrap_or_default();
    let dict_root = hanstat::dict::root();
    let mut collapsed_dicts = Vec::new();
    let mut here = HashSet::new();
    for (entry, meta) in hanstat::dict::manage::list(&dict_root) {
        let Some(meta) = meta else { continue };
        here.insert(lan::dict_title_key(&meta.title).to_owned());
        if entry.collapsed {
            collapsed_dicts.push(meta.title);
        }
    }
    Relay::load().give_collapsed(&mut collapsed_dicts, |t| {
        here.contains(lan::dict_title_key(t))
    });
    lan::PopupSyncSettings {
        show_counts: p.show_counts,
        show_lookups: p.show_lookups,
        show_levels: p.show_levels,
        show_dict_names: p.show_dict_names,
        show_freq: p.show_freq,
        show_pitch: p.pitch_line,
        show_kanji: p.show_kanji,
        show_unlisted: Some(p.show_unlisted),
        harmonic_freq: p.harmonic_freq,
        tone_colors: p.tone_colors,
        tone_rgb: Some(tone_rgb),
        tone_colors_word: Some(p.tone_colors_word),
        pitch_colors_word: Some(p.pitch_colors_word),
        gender_colors_word: Some(p.gender_colors_word),
        pitch_colors: p.pitch_colors,
        gender_colors: p.gender_colors,
        gender_palette: palette_name(p.custom_gender_colors, GENDER_PASTEL, GENDER_BRIGHT)
            .to_owned(),
        pitch_palette: palette_name(p.custom_pitch_colors, PITCH_PASTEL, PITCH_BRIGHT).to_owned(),
        popup_theme_id: p.popup_theme,
        freq_sort_dict: p.freq_sort.unwrap_or_default(),
        collapsed_dicts,
        updated_at,
    }
}

pub(super) fn apply_desktop_popup_settings(incoming: &lan::PopupSyncSettings) -> bool {
    let mut p = crate::dict_popup::PopupConfig::load();
    let mut changed = false;
    macro_rules! set_if {
        ($field:expr, $val:expr) => {
            if $field != $val {
                $field = $val;
                changed = true;
            }
        };
    }
    set_if!(p.show_counts, incoming.show_counts);
    set_if!(p.show_lookups, incoming.show_lookups);
    set_if!(p.show_levels, incoming.show_levels);
    set_if!(p.show_dict_names, incoming.show_dict_names);
    set_if!(p.show_freq, incoming.show_freq);
    set_if!(p.pitch_line, incoming.show_pitch);
    set_if!(p.show_kanji, incoming.show_kanji);
    if let Some(on) = incoming.show_unlisted {
        set_if!(p.show_unlisted, on);
    }
    set_if!(p.harmonic_freq, incoming.harmonic_freq);
    set_if!(p.tone_colors, incoming.tone_colors);
    set_if!(p.pitch_colors, incoming.pitch_colors);
    if let Some(on) = incoming.tone_colors_word {
        set_if!(p.tone_colors_word, on);
    }
    if let Some(on) = incoming.pitch_colors_word {
        set_if!(p.pitch_colors_word, on);
    }
    if let Some(on) = incoming.gender_colors_word {
        set_if!(p.gender_colors_word, on);
    }
    set_if!(p.gender_colors, incoming.gender_colors);
    if let Some(colors) = palette_colors(&incoming.gender_palette, GENDER_PASTEL, GENDER_BRIGHT) {
        set_if!(p.custom_gender_colors, colors);
    }
    if let Some(colors) = palette_colors(&incoming.pitch_palette, PITCH_PASTEL, PITCH_BRIGHT) {
        set_if!(p.custom_pitch_colors, colors);
    }
    if !incoming.popup_theme_id.is_empty() && p.popup_theme != incoming.popup_theme_id {
        p.popup_theme = incoming.popup_theme_id.clone();
        changed = true;
    }
    let next_freq_sort =
        (!incoming.freq_sort_dict.is_empty()).then(|| incoming.freq_sort_dict.clone());
    if p.freq_sort != next_freq_sort {
        p.freq_sort = next_freq_sort;
        changed = true;
    }
    if let Some(colors) = &incoming.tone_rgb
        && colors.is_empty()
    {
        changed |= p.custom_tone_colors.take().is_some();
    } else if let Some(colors) = &incoming.tone_rgb
        && colors.len() == 4
    {
        let mut parsed = [[0u8; 3]; 4];
        let mut ok = true;
        for (i, hex) in colors.iter().enumerate() {
            let h = hex.trim().trim_start_matches('#');
            if h.len() == 6
                && h.is_ascii()
                && let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&h[0..2], 16),
                    u8::from_str_radix(&h[2..4], 16),
                    u8::from_str_radix(&h[4..6], 16),
                )
            {
                parsed[i] = [r, g, b];
            } else {
                ok = false;
                break;
            }
        }
        if ok && p.custom_tone_colors != Some(parsed) {
            p.custom_tone_colors = Some(parsed);
            changed = true;
        }
    }
    // Apply synced collapsed dictionary titles into `dictionaries.json`.
    let collapsed_keys: HashSet<String> = incoming
        .collapsed_dicts
        .iter()
        .map(|t| lan::dict_title_key(t).to_owned())
        .collect();
    let dict_root = hanstat::dict::root();
    let mut here = HashSet::new();
    for (entry, meta) in hanstat::dict::manage::list(&dict_root) {
        if let Some(m) = meta {
            here.insert(lan::dict_title_key(&m.title).to_owned());
            let want = collapsed_keys.contains(lan::dict_title_key(&m.title));
            if entry.collapsed != want {
                let _ = hanstat::dict::manage::set_collapsed(&dict_root, &entry.id, want);
                changed = true;
            }
        }
    }
    let _ = Relay::update(|relay| {
        relay.take_collapsed(&incoming.collapsed_dicts, |t| {
            here.contains(lan::dict_title_key(t))
        });
    });
    if changed {
        p.save_from_sync();
    }
    changed
}

pub(super) fn export_desktop_mascot_sound(
    settings: &hanstat::settings::Settings,
    updated_at: u64,
) -> lan::MascotSyncSettings {
    let goal_sound_path = hanstat::models::app_dir().join("goal-sound.opus");
    let goal_sound_name = if goal_sound_path.is_file() {
        "goal-sound.opus".to_owned()
    } else {
        String::new()
    };
    lan::MascotSyncSettings {
        enabled: settings.mascot,
        design: format!("{}", settings.mascot_design.number()),
        shuffle: settings.mascot_shuffle,
        in_reader: settings.mascot_in_reader,
        night_start_hour: (settings.mascot_night / 60).min(23) as u8,
        night_end_hour: (settings.mascot_night_end / 60).min(23) as u8,
        night_start_mins: Some(settings.mascot_night.min(1439)),
        night_end_mins: Some(settings.mascot_night_end.min(1439)),
        shuffle_every: Some(settings.mascot_shuffle_every),
        goal_sound_name,
        updated_at,
    }
}

/// The synced "every form of a known word is known"; whether it changed.
pub fn apply_desktop_word_forms(
    known: &mut hanstat::known::Settings,
    rs_sync: &lan::ReadingSpeedsSync,
) -> bool {
    let Some(on) = rs_sync
        .match_word_forms
        .filter(|on| *on != known.match_word_forms)
    else {
        return false;
    };
    known.match_word_forms = on;
    let _ = known.save();
    true
}

pub fn apply_desktop_reading_speeds(
    settings: &mut hanstat::settings::Settings,
    rs_sync: &lan::ReadingSpeedsSync,
) -> bool {
    let mut dirty = false;
    for tag in &rs_sync.cleared_speeds {
        match tag.as_str() {
            "zh" if settings.cpm_by_hand => {
                settings.cpm_by_hand = false;
                dirty = true;
            }
            "ko" if settings.ko_cpm_by_hand => {
                settings.ko_cpm_by_hand = false;
                dirty = true;
            }
            other => {
                if let Some(ls) = settings.speeds.get_mut(other)
                    && ls.by_hand
                {
                    ls.by_hand = false;
                    dirty = true;
                }
            }
        }
    }
    for (tag, &cpm) in &rs_sync.speeds {
        if cpm == 0 {
            continue;
        }
        match tag.as_str() {
            "zh" => {
                settings.cpm = cpm as f32;
                settings.cpm_by_hand = true;
                dirty = true;
            }
            "ko" => {
                settings.ko_cpm = cpm as f32;
                settings.ko_cpm_by_hand = true;
                dirty = true;
            }
            other => {
                settings.speeds.insert(
                    other.to_owned(),
                    hanstat::settings::LangSpeed {
                        cpm: cpm as f32,
                        by_hand: true,
                    },
                );
                dirty = true;
            }
        }
    }
    if !rs_sync.writing_style.is_empty() {
        let on = rs_sync.writing_style == "on";
        if settings.writing_style != on {
            settings.writing_style = on;
            dirty = true;
        }
    }
    if rs_sync.style_weight_hundredths > 0 {
        let w = f32::from(rs_sync.style_weight_hundredths) / 100.0;
        if (settings.style_weight - w).abs() > 0.001 {
            settings.style_weight = w;
            dirty = true;
        }
    }
    // Apply synced script-variant matching & read-mark thresholds.
    let (mut anki_s, _) = hanstat::anki::Settings::load();
    if anki_s.match_across_scripts != rs_sync.match_script_variants {
        anki_s.match_across_scripts = rs_sync.match_script_variants;
        let _ = anki_s.save();
        dirty = true;
    }
    let (mut plan_s, _) = hanstat::plan::Settings::load();
    let mut plan_dirty = false;
    if rs_sync.read_mark_percent > 0
        && plan_s.read_percent != rs_sync.read_mark_percent.clamp(1, 100)
    {
        plan_s.read_percent = rs_sync.read_mark_percent.clamp(1, 100);
        plan_dirty = true;
    }
    if rs_sync.read_mark_min_count > 0
        && plan_s.read_min_count != rs_sync.read_mark_min_count.clamp(1, 999)
    {
        plan_s.read_min_count = rs_sync.read_mark_min_count.clamp(1, 999);
        plan_dirty = true;
    }
    if plan_dirty {
        let _ = plan_s.save();
        dirty = true;
    }
    dirty
}

pub fn apply_desktop_mascot_sound(
    settings: &mut hanstat::settings::Settings,
    ms: &lan::MascotSyncSettings,
) -> bool {
    settings.mascot = ms.enabled;
    if let Ok(n) = ms.design.parse::<u8>()
        && let Some(d) = hanstat::settings::MascotDesign::from_number(n)
    {
        settings.mascot_design = d;
    }
    settings.mascot_shuffle = ms.shuffle;
    settings.mascot_in_reader = ms.in_reader;
    let minutes =
        |exact: Option<u16>, hour: u8| exact.map_or(u16::from(hour.min(23)) * 60, |m| m.min(1439));
    settings.mascot_night = minutes(ms.night_start_mins, ms.night_start_hour);
    settings.mascot_night_end = minutes(ms.night_end_mins, ms.night_end_hour);
    if let Some(every) = ms.shuffle_every {
        settings.mascot_shuffle_every = every;
    }
    true
}

pub fn apply_desktop_shortcuts(
    settings: &mut hanstat::settings::Settings,
    sc: &lan::ShortcutsSync,
) -> bool {
    let Some((global_map, reader_map, _)) = sc.effective_desktop() else {
        return false;
    };
    settings.shortcuts = global_map.clone();
    settings.reader_shortcuts = reader_map
        .iter()
        .filter(|(k, _)| !k.starts_with("android:"))
        .map(|(k, v)| {
            (
                k.clone(),
                v.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
            )
        })
        .collect();
    true
}

fn layout_key(cols: &Columns, col: HistCol) -> String {
    if let HistCol::Field(id) = col
        && let Some(field) = cols.fields.iter().find(|f| f.id == id)
    {
        return if field.uid.is_empty() {
            field.canonical_key()
        } else {
            format!("uid:{}", field.uid)
        };
    }
    col.key()
}

pub fn apply_desktop_column_layout(cols: &mut Columns, cl: &lan::ColumnLayoutSync) -> bool {
    // A mobile layout only knows custom columns. Leave all other slots intact.
    let mut ranked = Vec::new();
    let mut slots = Vec::new();
    for (i, &(col, _)) in cols.order.iter().enumerate() {
        let key = layout_key(cols, col);
        let matches = |s: &str| {
            s == key
                || s == col.key()
                || matches!(col, HistCol::Field(id) if cols.fields.iter().any(|f| f.id == id && (s == f.name || s == f.canonical_key())))
        };
        let rank = cl.column_order.iter().position(|k| matches(k));
        let hidden = cl.hidden_columns.iter().any(|k| matches(k));
        if rank.is_none() && !hidden {
            continue;
        }
        slots.push(i);
        ranked.push((rank.unwrap_or(i), (col, !hidden)));
    }
    ranked.sort_by_key(|r| r.0);
    let mut changed = false;
    for (slot, (_, entry)) in slots.into_iter().zip(ranked) {
        changed |= cols.order[slot] != entry;
        cols.order[slot] = entry;
    }
    changed
}

/// The synced form of the saved options of quote pictures.
fn quote_out(q: &crate::reader_state::SavedQuotePrefs) -> lan::QuoteSync {
    lan::QuoteSync {
        layout: match q.ratio.as_str() {
            "horizontal" => "landscape",
            "square" => "square",
            _ => "portrait",
        }
        .to_owned(),
        direction: q.direction.clone(),
        theme: q.theme.clone(),
        quote_font: q.quote_font.clone().unwrap_or_default(),
        title_font: q.title_font.clone().unwrap_or_default(),
        show_author: q.show_author,
        show_chapter: Some(q.show_chapter),
        show_date: Some(q.show_date),
        show_seal: Some(q.show_seal),
    }
}

fn quote_in(q: &lan::QuoteSync, own: &mut crate::reader_state::SavedQuotePrefs) {
    match q.layout.as_str() {
        "landscape" => own.ratio = "horizontal".to_owned(),
        "portrait" | "square" => own.ratio.clone_from(&q.layout),
        _ => {}
    }
    if !q.direction.is_empty() {
        own.direction.clone_from(&q.direction);
    }
    if !q.theme.is_empty() {
        own.theme.clone_from(&q.theme);
    }
    let font = |f: &String| (!f.trim().is_empty()).then(|| f.clone());
    own.quote_font = font(&q.quote_font);
    own.title_font = font(&q.title_font);
    own.show_author = q.show_author.or(own.show_author);
    own.show_chapter = q.show_chapter.unwrap_or(own.show_chapter);
    own.show_date = q.show_date.unwrap_or(own.show_date);
    own.show_seal = q.show_seal.unwrap_or(own.show_seal);
}

/// `json` over `own`, field by field: a phone may not know all of them.
/// Adds what another device keeps per book to `own`: theirs counts where both
/// have something. Phones up to 2027.01.01.01 put the encoding behind the id.
fn merge_vn_books(own: Option<&serde_json::Value>, new: serde_json::Value) -> serde_json::Value {
    let serde_json::Value::Object(new) = new else {
        return new;
    };
    let mut all = own
        .and_then(|own| own.as_object())
        .cloned()
        .unwrap_or_default();
    let plain = |key: &str| -> Option<String> {
        let (id, rest) = key.split_at_checked(64)?;
        let behind = rest.strip_prefix('/')?;
        let rest = behind.find(':').map_or("", |at| &behind[at..]);
        lan::is_book_id(id).then(|| format!("{id}{rest}"))
    };
    let (old, now): (Vec<_>, Vec<_>) = new.into_iter().partition(|(key, _)| plain(key).is_some());
    for (key, value) in old {
        all.insert(plain(&key).unwrap_or(key), value);
    }
    all.extend(now);
    serde_json::Value::Object(all)
}

pub(super) fn merge_vn(own: &mut crate::vn::VnSettings, json: &str) {
    let (Ok(serde_json::Value::Object(mut all)), Ok(serde_json::Value::Object(new))) =
        (serde_json::to_value(&*own), serde_json::from_str(json))
    else {
        return;
    };
    for (key, mut value) in new {
        if matches!(key.as_str(), "book_backgrounds" | "gate_positions") {
            value = merge_vn_books(all.get(&key), value);
        }
        let old = all.insert(key.clone(), value);
        match serde_json::from_value(serde_json::Value::Object(all.clone())) {
            Ok(vn) => *own = vn,
            Err(_) => {
                match old {
                    Some(old) => all.insert(key, old),
                    None => all.remove(&key),
                };
            }
        }
    }
}

pub fn export_desktop_reader_prefs(
    reader: &LanReaderState,
    updated_at: u64,
) -> lan::ReaderLearningSync {
    export_reader_learning_from_prefs(&reader.prefs, updated_at)
}

pub(super) fn export_reader_learning_from_prefs(
    prefs: &ReaderPrefs,
    updated_at: u64,
) -> lan::ReaderLearningSync {
    let mut lang_fonts = BTreeMap::new();
    let mut default_fonts = Vec::new();
    for (key, val) in [
        ("serif", &prefs.serif),
        ("sans", &prefs.sans),
        ("kai", &prefs.kai),
        ("zh_hant_serif", &prefs.zh_hant_serif),
        ("zh_hant_sans", &prefs.zh_hant_sans),
        ("zh_hant_kai", &prefs.zh_hant_kai),
        ("ko_serif", &prefs.ko_serif),
        ("ko_sans", &prefs.ko_sans),
        ("ja_serif", &prefs.ja_serif),
        ("ja_sans", &prefs.ja_sans),
        ("ja_kai", &prefs.ja_kai),
        ("latin_serif", &prefs.latin_serif),
        ("latin_sans", &prefs.latin_sans),
    ] {
        if let Some(f) = val.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            lang_fonts.insert(key.to_owned(), f.to_owned());
        } else {
            default_fonts.push(key.to_owned());
        }
    }
    let ja_furigana = prefs
        .extra
        .get("ja_furigana")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let word_highlights = prefs
        .extra
        .get("marks")
        .and_then(|v| v.get("mode"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let layout_ja = prefs
        .extra
        .get("layout_ja")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let bottom_bar = serde_json::to_string(&prefs.bottom_bar).unwrap_or_default();
    let vn_settings_json = serde_json::to_string(&prefs.vn).unwrap_or_default();
    let translation_target = serde_json::to_string(&prefs.translation_target)
        .unwrap_or_default()
        .trim_matches('"')
        .to_owned();
    let ko_breaks = serde_json::to_string(&prefs.ko_breaks)
        .unwrap_or_default()
        .trim_matches('"')
        .to_owned();
    lan::ReaderLearningSync {
        ja_furigana,
        word_highlights,
        bottom_bar,
        official_forms: prefs.official_forms,
        translation_target,
        layout_ja,
        vn_settings_json,
        lang_fonts,
        default_fonts,
        hyphenation: serde_name(&prefs.latin_hyphenation),
        latin_hyphenation: prefs.latin_hyphenation
            != hanstat_reading_core::typeset::HyphenationMode::Off,
        latin_optical_margins: prefs.latin_optical_margins,
        squeeze_punct: prefs.squeeze_punct,
        latin_gap: prefs.latin_gap,
        ko_breaks,
        ko_indent: prefs.ko_indent != hanstat_reading_core::typeset::KoIndent::None,
        ko_indent_mode: serde_name(&prefs.ko_indent),
        show_ruby: Some(prefs.show_ruby),
        no_paragraph_indent: Some(prefs.no_paragraph_indent),
        highlight_underline: Some(prefs.highlight_underline),
        highlight_statuses: Some(
            (0..)
                .zip(lan::HIGHLIGHT_STATUSES)
                .filter(|(bit, _)| prefs.highlight_statuses & (1 << bit) != 0)
                .map(|(_, name)| name.to_owned())
                .collect(),
        ),
        quote: prefs.quote_prefs.as_ref().map(quote_out),
        updated_at,
    }
}

fn normalized_view_mode(prefs: &ReaderPrefs) -> &'static str {
    match prefs.extra.get("view_mode").and_then(|v| v.as_str()) {
        Some("Scroll" | "scroll") => "Scroll",
        Some("VisualNovel" | "visual_novel") => "VisualNovel",
        _ => "Pages",
    }
}

fn normalized_reader_learning(prefs: &ReaderPrefs) -> lan::ReaderLearningSync {
    let mut out = export_reader_learning_from_prefs(prefs, 0);
    if out.ja_furigana.trim().is_empty() {
        out.ja_furigana = crate::reader_state::FuriganaMode::from_pref(None)
            .pref_str()
            .to_owned();
    }
    if out.word_highlights.trim().is_empty() {
        out.word_highlights = "Off".to_owned();
    }
    if out.layout_ja.trim().is_empty() {
        out.layout_ja = "Vertical".to_owned();
    }
    out
}

/// Which sync setting categories changed between `old` (loaded from disk) and `new`.
pub fn changed_reader_settings(old: &ReaderPrefs, new: &ReaderPrefs) -> Vec<&'static str> {
    let mut keys = Vec::new();
    if old.theme != new.theme {
        keys.push("theme");
    }
    let dir_changed = old.vertical != new.vertical
        || old.spread != new.spread
        || normalized_view_mode(old) != normalized_view_mode(new);
    if dir_changed {
        keys.push("direction");
    }
    let approx_opt = |a: Option<f32>, b: Option<f32>| match (a, b) {
        (Some(x), Some(y)) => (x - y).abs() <= 0.001,
        (None, None) => true,
        _ => false,
    };
    let typo_changed = old.sans_default != new.sans_default
        || (old.size - new.size).abs() > 0.01
        || (old.line_spacing - new.line_spacing).abs() > 0.001
        || !approx_opt(old.paragraph_spacing, new.paragraph_spacing)
        || (old.margins - new.margins).abs() > 0.001;
    if typo_changed {
        keys.push("typography");
    }
    if dir_changed || typo_changed {
        keys.push("layout:desktop");
    }
    if normalized_reader_learning(old) != normalized_reader_learning(new) {
        keys.push("reader_prefs");
    }
    keys
}

pub fn apply_reader_learning_to_prefs(prefs: &mut ReaderPrefs, rp: &lan::ReaderLearningSync) {
    if !rp.ja_furigana.trim().is_empty() {
        prefs.extra.insert(
            "ja_furigana".to_owned(),
            serde_json::Value::String(rp.ja_furigana.clone()),
        );
    }
    if !rp.word_highlights.trim().is_empty() {
        let marks_obj = prefs
            .extra
            .entry("marks".to_owned())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let serde_json::Value::Object(map) = marks_obj {
            map.insert(
                "mode".to_owned(),
                serde_json::Value::String(rp.word_highlights.clone()),
            );
        }
    }
    if !rp.layout_ja.trim().is_empty() {
        prefs.extra.insert(
            "layout_ja".to_owned(),
            serde_json::Value::String(rp.layout_ja.clone()),
        );
    }
    if !rp.bottom_bar.trim().is_empty()
        && let Ok(bb) = serde_json::from_str::<crate::reader_state::BottomBarConfig>(&rp.bottom_bar)
    {
        prefs.bottom_bar = bb;
    }
    merge_vn(&mut prefs.vn, &rp.vn_settings_json);
    if let Some(on) = rp.show_ruby {
        prefs.show_ruby = on;
    }
    if let Some(on) = rp.no_paragraph_indent {
        prefs.no_paragraph_indent = on;
    }
    if let Some(on) = rp.highlight_underline {
        prefs.highlight_underline = on;
    }
    if let Some(names) = &rp.highlight_statuses {
        prefs.highlight_statuses = (0..)
            .zip(lan::HIGHLIGHT_STATUSES)
            .filter(|(_, name)| names.iter().any(|n| n == name))
            .fold(0, |mask, (bit, _)| mask | 1 << bit);
    }
    if let Some(quote) = &rp.quote {
        quote_in(quote, prefs.quote_prefs.get_or_insert_default());
    }
    prefs.official_forms = rp.official_forms;
    if !rp.translation_target.trim().is_empty()
        && let Ok(tt) = serde_json::from_value::<hanstat::llm::TranslationTarget>(
            serde_json::Value::String(rp.translation_target.clone()),
        )
    {
        prefs.translation_target = tt;
    }
    let chosen = rp.lang_fonts.iter().map(|(k, v)| (k, v.trim()));
    let chosen = chosen.filter(|(_, v)| !v.is_empty());
    let chosen = chosen.map(|(k, v)| (k, Some(v.to_owned())));
    for (k, val) in rp.default_fonts.iter().map(|k| (k, None)).chain(chosen) {
        match k.as_str() {
            "zh_hant_serif" => prefs.zh_hant_serif = val,
            "zh_hant_sans" => prefs.zh_hant_sans = val,
            "zh_hant_kai" => prefs.zh_hant_kai = val,
            "serif" => prefs.serif = val,
            "sans" => prefs.sans = val,
            "kai" => prefs.kai = val,
            "ko_serif" => prefs.ko_serif = val,
            "ko_sans" => prefs.ko_sans = val,
            "ja_serif" => prefs.ja_serif = val,
            "ja_sans" => prefs.ja_sans = val,
            "ja_kai" => prefs.ja_kai = val,
            "latin_serif" => prefs.latin_serif = val,
            "latin_sans" => prefs.latin_sans = val,
            _ => {}
        }
    }
    prefs.latin_hyphenation = if let Some(mode) = from_serde_name(&rp.hyphenation) {
        mode
    } else if rp.latin_hyphenation {
        if prefs.latin_hyphenation == hanstat_reading_core::typeset::HyphenationMode::Off {
            hanstat_reading_core::typeset::HyphenationMode::Auto
        } else {
            prefs.latin_hyphenation
        }
    } else {
        hanstat_reading_core::typeset::HyphenationMode::Off
    };
    prefs.latin_optical_margins = rp.latin_optical_margins;
    prefs.squeeze_punct = rp.squeeze_punct;
    prefs.latin_gap = rp.latin_gap;
    if !rp.ko_breaks.trim().is_empty()
        && let Ok(kb) = serde_json::from_value::<hanstat_reading_core::typeset::KoBreaks>(
            serde_json::Value::String(rp.ko_breaks.clone()),
        )
    {
        prefs.ko_breaks = kb;
    }
    prefs.ko_indent = if let Some(mode) = from_serde_name(&rp.ko_indent_mode) {
        mode
    } else if rp.ko_indent {
        if prefs.ko_indent == hanstat_reading_core::typeset::KoIndent::None {
            hanstat_reading_core::typeset::KoIndent::EveryParagraph
        } else {
            prefs.ko_indent
        }
    } else {
        hanstat_reading_core::typeset::KoIndent::None
    };
}

pub(super) fn analysis_overrides_path() -> PathBuf {
    hanstat::models::app_dir().join("book-analysis-overrides.json")
}

pub(super) fn encoding_to_wire(e: hanstat::extract::EncodingChoice) -> String {
    if e == hanstat::extract::EncodingChoice::Auto {
        String::new()
    } else {
        serde_json::to_string(&e)
            .unwrap_or_default()
            .trim_matches('"')
            .to_owned()
    }
}

pub(super) fn parse_encoding_wire(s: &str) -> hanstat::extract::EncodingChoice {
    let t = s.trim();
    if t.is_empty() {
        return hanstat::extract::EncodingChoice::Auto;
    }
    serde_json::from_value(serde_json::Value::String(t.to_ascii_lowercase()))
        .ok()
        .or_else(|| hanstat::extract::EncodingChoice::from_label(t))
        .unwrap_or(hanstat::extract::EncodingChoice::Auto)
}

pub(super) fn language_to_wire(l: hanstat::extract::LanguageChoice) -> String {
    if l == hanstat::extract::LanguageChoice::Auto {
        String::new()
    } else {
        serde_json::to_string(&l)
            .unwrap_or_default()
            .trim_matches('"')
            .to_owned()
    }
}

pub(super) fn parse_language_wire(s: &str) -> hanstat::extract::LanguageChoice {
    let t = s.trim().to_ascii_lowercase();
    match t.as_str() {
        "" | "auto" => hanstat::extract::LanguageChoice::Auto,
        "zh" | "chinese" | "simplified" | "traditional" | "zh-hans" | "zh-hant" => {
            hanstat::extract::LanguageChoice::Chinese
        }
        "ko" | "korean" => hanstat::extract::LanguageChoice::Korean,
        "ja" | "japanese" => hanstat::extract::LanguageChoice::Japanese,
        "en" | "english" => hanstat::extract::LanguageChoice::English,
        "de" | "german" => hanstat::extract::LanguageChoice::German,
        "fr" | "french" => hanstat::extract::LanguageChoice::French,
        "es" | "spanish" => hanstat::extract::LanguageChoice::Spanish,
        "id" | "ind" | "in" | "indonesian" => hanstat::extract::LanguageChoice::Indonesian,
        _ => serde_json::from_value(serde_json::Value::String(t))
            .unwrap_or(hanstat::extract::LanguageChoice::Auto),
    }
}

pub(super) fn segmenter_to_wire(seg: Option<hanstat::segment::SegmenterKind>) -> String {
    match seg {
        Some(hanstat::segment::SegmenterKind::Ltp) => "ltp".to_owned(),
        Some(hanstat::segment::SegmenterKind::Jieba) => "jieba".to_owned(),
        _ => String::new(),
    }
}

pub(super) fn parse_segmenter_wire(s: &str) -> Option<hanstat::segment::SegmenterKind> {
    match s.trim().to_ascii_lowercase().as_str() {
        "ltp" => Some(hanstat::segment::SegmenterKind::Ltp),
        "jieba" => Some(hanstat::segment::SegmenterKind::Jieba),
        _ => None,
    }
}

fn map_section_to_spine(
    sec: &hanstat::extract::Section,
    i: usize,
    total: usize,
    spine: Option<&[String]>,
) -> Option<u32> {
    if let Some(sp) = spine {
        sec.href
            .as_deref()
            .and_then(|h| sp.iter().position(|p| p.eq_ignore_ascii_case(h)))
            .or_else(|| (sec.href.is_none() && sp.len() == total).then_some(i))
            .map(|n| n as u32)
    } else {
        Some(i as u32)
    }
}

pub fn sections_to_excluded_spines(
    sections: &[hanstat::extract::Section],
    included: &[bool],
    spine: Option<&[String]>,
) -> Vec<u32> {
    let mut out: Vec<u32> = sections
        .iter()
        .enumerate()
        .filter(|(i, _)| !included.get(*i).copied().unwrap_or(true))
        .filter_map(|(i, sec)| map_section_to_spine(sec, i, sections.len(), spine))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

pub fn excluded_spines_to_sections(
    sections: &[hanstat::extract::Section],
    excluded_spines: &[u32],
    spine: Option<&[String]>,
) -> Vec<bool> {
    sections
        .iter()
        .enumerate()
        .map(|(i, sec)| {
            !map_section_to_spine(sec, i, sections.len(), spine)
                .is_some_and(|s| excluded_spines.contains(&s))
        })
        .collect()
}

/// Which `sections` of the book at `path` count when those at spine places
/// `excluded` don't.
fn included_sections(
    path: &std::path::Path,
    input: hanstat::extract::InputOptions,
    sections: &[hanstat::extract::Section],
    excluded: &[u32],
) -> Vec<bool> {
    let epub = hanstat_reading_core::epub::Epub::open(path, input.encoding, input.language).ok();
    excluded_spines_to_sections(
        sections,
        excluded,
        epub.as_ref().map(|e| e.spine.as_slice()),
    )
}

/// The sections of book `id` that count by a choice made on any device, if
/// some were left out. For a book that came after the choice or got another
/// file. `sections` are those of the file at `path`, read here if `None`.
pub fn synced_sections(
    id: &str,
    path: &std::path::Path,
    input: hanstat::extract::InputOptions,
    sections: Option<&[hanstat::extract::Section]>,
) -> Option<Vec<bool>> {
    let store: lan::AnalysisOverridesSync =
        hanstat::saver::load_json(&analysis_overrides_path()).unwrap_or_default();
    let excluded = &store.books.get(id)?.excluded_sections;
    if excluded.is_empty() {
        return None;
    }
    if let Some(sections) = sections {
        return Some(included_sections(path, input, sections, excluded));
    }
    let book = hanstat::extract::InputOptions::load(input, path, None).ok()?;
    Some(included_sections(path, input, &book.sections, excluded))
}

/// Chapters left out up to 2027.01.01.01 are only in the Library: notes them
/// for [`rekey_analysis_overrides`].
pub fn keep_own_sections(entry: &hanstat::history::Entry, settings: &hanstat::settings::Settings) {
    let Some(included) = entry.sections.as_ref().filter(|s| s.contains(&false)) else {
        return;
    };
    let store: lan::AnalysisOverridesSync =
        hanstat::saver::load_json(&analysis_overrides_path()).unwrap_or_default();
    if store.books.contains_key(&entry.id) {
        return;
    }
    let books = hanstat::books::dir_in(&hanstat::history::History::path());
    let path = hanstat::books::stored(&books, &entry.id).unwrap_or_else(|| entry.path.clone());
    let input = settings.inputs_for(&path, Some(&entry.id));
    let Ok(book) = hanstat::extract::InputOptions::load(input, &path, None) else {
        return;
    };
    let chosen = included.len() == book.sections.len()
        && (book.sections.iter().zip(included)).any(|(s, &i)| s.default_included() != i);
    if chosen {
        record_desktop_excluded_sections(&entry.id, &path, settings, &book.sections, included);
    }
}

/// Book `old` got the file `new`: its choices go along, unless `new` has its
/// own. `chapter` gives the new place of a chapter, `None` if its text is gone.
/// Returns whether chapters are left out of `new` now.
pub fn rekey_analysis_overrides(
    old: &str,
    new: &str,
    other_text: bool,
    chapter: impl Fn(u32) -> Option<u32>,
) -> bool {
    let path = analysis_overrides_path();
    let mut store: lan::AnalysisOverridesSync =
        hanstat::saver::load_json(&path).unwrap_or_default();
    let Some(mut moved) = store.books.remove(old) else {
        return false;
    };
    if other_text {
        // The encoding was that of the old file.
        moved.encoding.clear();
    }
    moved.excluded_sections = moved
        .excluded_sections
        .iter()
        .filter_map(|&n| chapter(n))
        .collect();
    moved.excluded_sections.sort_unstable();
    moved.excluded_sections.dedup();
    let now = store.books.entry(new.to_owned()).or_insert(moved);
    let left_out = !now.excluded_sections.is_empty();
    if let Ok(bytes) = serde_json::to_vec(&store) {
        let _ = hanstat::saver::write(&path, bytes);
    }
    left_out
}

pub fn record_desktop_excluded_sections(
    book_id: &str,
    path: &std::path::Path,
    settings: &hanstat::settings::Settings,
    sections: &[hanstat::extract::Section],
    included: &[bool],
) {
    if !lan::is_book_id(book_id) {
        return;
    }
    let inp = settings.inputs_for(path, Some(book_id));
    let epub = hanstat_reading_core::epub::Epub::open(path, inp.encoding, inp.language).ok();
    let excluded = sections_to_excluded_spines(
        sections,
        included,
        epub.as_ref().map(|e| e.spine.as_slice()),
    );
    let mut store: lan::AnalysisOverridesSync =
        hanstat::saver::load_json(&analysis_overrides_path()).unwrap_or_default();
    let now_ms = now_unix_ms().max(1);
    let entry = store.books.entry(book_id.to_owned()).or_default();
    entry.encoding = encoding_to_wire(inp.encoding);
    entry.language = language_to_wire(inp.language);
    entry.segmenter = segmenter_to_wire(settings.book_segmenter_override(book_id));
    entry.excluded_sections = excluded;
    entry.updated_at = now_ms.max(entry.updated_at + 1);
    if let Ok(bytes) = serde_json::to_vec(&store) {
        let _ = hanstat::saver::write(&analysis_overrides_path(), bytes);
    }
}

pub struct AnalysisOverrideMerge {
    pub changed: bool,
    pub applied_opts: BTreeMap<String, BookOptions>,
    pub applied_segmenters: BTreeMap<String, Option<hanstat::segment::SegmenterKind>>,
    pub applied_sections: BTreeMap<String, Vec<bool>>,
}

pub fn export_desktop_analysis_overrides(
    settings: &hanstat::settings::Settings,
) -> lan::AnalysisOverridesSync {
    let mut out: lan::AnalysisOverridesSync =
        hanstat::saver::load_json(&analysis_overrides_path()).unwrap_or_default();
    overlay_analysis_inputs(settings, &mut out);
    out
}

pub(super) fn overlay_analysis_inputs(
    settings: &hanstat::settings::Settings,
    out: &mut lan::AnalysisOverridesSync,
) {
    // Returning to Auto removes book_inputs / book_segmenters, but the edit time must still travel.
    let mut ids: BTreeSet<&String> = BTreeSet::new();
    ids.extend(settings.book_inputs.keys());
    ids.extend(settings.book_segmenters.keys());
    ids.extend(settings.book_inputs_updated.keys());
    for bid in ids {
        let inp = settings.book_inputs.get(bid).copied().unwrap_or_default();
        let seg = settings.book_segmenter_override(bid);
        if !lan::is_book_id(bid) {
            continue;
        }
        let ts = settings.book_inputs_updated.get(bid).copied().unwrap_or(1);
        let entry = out.books.entry(bid.clone()).or_default();
        if ts > entry.updated_at {
            entry.encoding = encoding_to_wire(inp.encoding);
            entry.language = language_to_wire(inp.language);
            entry.segmenter = segmenter_to_wire(seg);
            entry.updated_at = ts.max(entry.updated_at);
        }
    }
}

pub fn merge_desktop_analysis_overrides(
    settings: &mut hanstat::settings::Settings,
    incoming: &lan::AnalysisOverridesSync,
) -> AnalysisOverrideMerge {
    let mut local = export_desktop_analysis_overrides(settings);
    let before = local.clone();
    let changed = local.merge(incoming);
    if changed && let Ok(bytes) = serde_json::to_vec(&local) {
        let _ = hanstat::saver::write(&analysis_overrides_path(), bytes);
    }
    let mut applied_opts = BTreeMap::new();
    let mut applied_segmenters = BTreeMap::new();
    let mut applied_sections = BTreeMap::new();
    let mut hist_cache: Option<(hanstat::history::History, PathBuf)> = None;
    for (bid, ov) in &local.books {
        let local_ts = settings.book_inputs_updated.get(bid).copied().unwrap_or(0);
        let missing =
            !settings.book_inputs.contains_key(bid) && !settings.book_segmenters.contains_key(bid);
        // local.merge already resolved ties. Apply its winner even at an equal timestamp.
        if missing || local_ts <= ov.updated_at {
            let inp = hanstat::extract::InputOptions {
                encoding: parse_encoding_wire(&ov.encoding),
                language: parse_language_wire(&ov.language),
            };
            let prev = settings.book_inputs.get(bid).copied().unwrap_or_default();
            if prev != inp || ov.updated_at > local_ts {
                settings.set_inputs_for(bid, inp);
                if ov.updated_at > 0 {
                    settings
                        .book_inputs_updated
                        .insert(bid.clone(), ov.updated_at);
                }
                applied_opts.insert(
                    bid.clone(),
                    BookOptions {
                        encoding: inp.encoding,
                        language: inp.language,
                        traditional: None,
                        updated_at: ov.updated_at,
                    },
                );
            }
            let seg = parse_segmenter_wire(&ov.segmenter);
            if settings.book_segmenter_override(bid) != seg {
                settings.set_segmenter_for(bid, seg);
                applied_segmenters.insert(bid.clone(), seg);
            }
        }
        let prev_ov = before.books.get(bid);
        let sections_updated = prev_ov.map(|b| (&b.excluded_sections, b.updated_at))
            != Some((&ov.excluded_sections, ov.updated_at));
        let has_section_intent = !ov.excluded_sections.is_empty()
            || prev_ov.is_some_and(|b| !b.excluded_sections.is_empty());
        if sections_updated && has_section_intent {
            let (hist, books_dir) = hist_cache.get_or_insert_with(|| {
                let (h, _) = hanstat::history::History::load();
                let dir = hanstat::books::dir_in(&hanstat::history::History::path());
                (h, dir)
            });
            if let Some(entry) = hist.find(bid) {
                let path =
                    hanstat::books::stored(books_dir, bid).unwrap_or_else(|| entry.path.clone());
                if path.is_file() {
                    let inp = settings.inputs_for(&path, Some(bid));
                    if let Ok(book) = hanstat::extract::InputOptions::load(inp, &path, None) {
                        let included =
                            included_sections(&path, inp, &book.sections, &ov.excluded_sections);
                        if entry.sections.as_ref() != Some(&included) {
                            applied_sections.insert(bid.clone(), included);
                        }
                    }
                }
            }
        }
    }
    AnalysisOverrideMerge {
        changed,
        applied_opts,
        applied_segmenters,
        applied_sections,
    }
}

pub(super) fn export_desktop_shortcuts(
    settings: &hanstat::settings::Settings,
    updated_at: u64,
) -> lan::ShortcutsSync {
    let reader_shortcuts: BTreeMap<String, String> = settings
        .reader_shortcuts
        .iter()
        .filter(|(k, _)| !k.starts_with("android:"))
        .map(|(k, v)| (k.clone(), v.join(",")))
        .collect();
    lan::ShortcutsSync {
        shortcuts: settings.shortcuts.clone(),
        reader_shortcuts: reader_shortcuts.clone(),
        desktop_shortcuts: Some(settings.shortcuts.clone()),
        desktop_reader_shortcuts: Some(reader_shortcuts),
        android_reader_shortcuts: None,
        desktop_updated_at: updated_at,
        android_updated_at: 0,
        updated_at,
    }
}

/// Delete locally cached book audio files superseded by incoming `deleted_audio` tombstones.
pub(super) fn prune_local_audio_for_tombstones(tombstones: &lan::SyncTombstones) {
    for (bid, files) in &tombstones.deleted_audio {
        let dir = crate::tts_engine::book_audio_cache_dir(bid);
        if !dir.is_dir() {
            continue;
        }
        let wild_ts = files.get("*").copied().unwrap_or(0);
        let mut stack = vec![(dir.clone(), String::new())];
        while let Some((cur, prefix)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&cur) else {
                continue;
            };
            for ent in rd.flatten() {
                let path = ent.path();
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let rel = if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}/{name}")
                };
                if path.is_dir() {
                    stack.push((path, rel));
                } else if path.is_file() {
                    let exact_ts = files.get(&rel).copied().unwrap_or(0);
                    let del_ts = wild_ts.max(exact_ts);
                    if del_ts == 0 {
                        continue;
                    }
                    let mtime_ms = ent
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_millis() as u64);
                    if del_ts > mtime_ms {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
    }
}

/// Export portable per-language TTS prefs (Azure voice, playback speed, Azure rate,
/// `pause_for_popup`, `prefer_duchinese_audio`). Never exports API keys or engine choice.
pub fn export_desktop_tts_prefs(updated_at: u64) -> lan::TtsPrefsSync {
    let mut langs = BTreeMap::new();
    for slot in crate::tts_engine::VoiceLangSlot::ALL {
        let cfg = crate::tts_engine::TtsConfig::load_for_slot(slot);
        let tag = match slot {
            crate::tts_engine::VoiceLangSlot::Simplified => "zh-Hans",
            crate::tts_engine::VoiceLangSlot::Traditional => "zh-Hant",
            crate::tts_engine::VoiceLangSlot::Korean => "ko",
            crate::tts_engine::VoiceLangSlot::Japanese => "ja",
            crate::tts_engine::VoiceLangSlot::English => "en",
            crate::tts_engine::VoiceLangSlot::German => "de",
            crate::tts_engine::VoiceLangSlot::French => "fr",
            crate::tts_engine::VoiceLangSlot::Spanish => "es",
            crate::tts_engine::VoiceLangSlot::Indonesian => "id",
        };
        let voice = match slot {
            crate::tts_engine::VoiceLangSlot::Simplified => cfg.voice_zh,
            crate::tts_engine::VoiceLangSlot::Traditional => cfg.voice_trad,
            crate::tts_engine::VoiceLangSlot::Korean => cfg.voice_ko,
            crate::tts_engine::VoiceLangSlot::Japanese => cfg.voice_ja,
            crate::tts_engine::VoiceLangSlot::English => cfg.voice_en,
            crate::tts_engine::VoiceLangSlot::German => cfg.voice_de,
            crate::tts_engine::VoiceLangSlot::French => cfg.voice_fr,
            crate::tts_engine::VoiceLangSlot::Spanish => cfg.voice_es,
            crate::tts_engine::VoiceLangSlot::Indonesian => cfg.voice_id,
        };
        langs.insert(
            tag.to_owned(),
            lan::TtsLangPrefsSync {
                azure_voice: voice,
                playback_speed_hundredths: (cfg.playback_speed * 100.0).round().clamp(50.0, 250.0)
                    as u16,
                azure_rate: cfg.azure_rate.clamp(-50, 100) as i16,
                pause_for_popup: Some(cfg.pause_for_popup),
                prefer_duchinese_audio: Some(cfg.prefer_duchinese_audio),
            },
        );
    }
    lan::TtsPrefsSync { langs, updated_at }
}

pub(super) fn apply_desktop_tts_prefs(incoming: &lan::TtsPrefsSync) -> bool {
    let mut any_changed = false;
    for (tag, pref) in &incoming.langs {
        let slot = match tag.as_str() {
            "zh" | "zh-Hans" => crate::tts_engine::VoiceLangSlot::Simplified,
            "zh-Hant" => crate::tts_engine::VoiceLangSlot::Traditional,
            "ko" => crate::tts_engine::VoiceLangSlot::Korean,
            "ja" => crate::tts_engine::VoiceLangSlot::Japanese,
            "en" => crate::tts_engine::VoiceLangSlot::English,
            "de" => crate::tts_engine::VoiceLangSlot::German,
            "fr" => crate::tts_engine::VoiceLangSlot::French,
            "es" => crate::tts_engine::VoiceLangSlot::Spanish,
            "id" => crate::tts_engine::VoiceLangSlot::Indonesian,
            _ => continue,
        };
        let mut cfg = crate::tts_engine::TtsConfig::load_for_slot(slot);
        let mut changed = false;
        if !pref.azure_voice.is_empty() {
            let dst = match slot {
                crate::tts_engine::VoiceLangSlot::Simplified => &mut cfg.voice_zh,
                crate::tts_engine::VoiceLangSlot::Traditional => &mut cfg.voice_trad,
                crate::tts_engine::VoiceLangSlot::Korean => &mut cfg.voice_ko,
                crate::tts_engine::VoiceLangSlot::Japanese => &mut cfg.voice_ja,
                crate::tts_engine::VoiceLangSlot::English => &mut cfg.voice_en,
                crate::tts_engine::VoiceLangSlot::German => &mut cfg.voice_de,
                crate::tts_engine::VoiceLangSlot::French => &mut cfg.voice_fr,
                crate::tts_engine::VoiceLangSlot::Spanish => &mut cfg.voice_es,
                crate::tts_engine::VoiceLangSlot::Indonesian => &mut cfg.voice_id,
            };
            if *dst != pref.azure_voice {
                *dst = pref.azure_voice.clone();
                changed = true;
            }
        }
        if pref.playback_speed_hundredths >= 50 {
            let sp = (f32::from(pref.playback_speed_hundredths) / 100.0).clamp(0.5, 2.5);
            if (cfg.playback_speed - sp).abs() > 0.005 {
                cfg.playback_speed = sp;
                changed = true;
            }
        }
        let rate = i32::from(pref.azure_rate.clamp(-50, 100));
        if cfg.azure_rate != rate {
            cfg.azure_rate = rate;
            changed = true;
        }
        if let Some(p) = pref.pause_for_popup
            && cfg.pause_for_popup != p
        {
            cfg.pause_for_popup = p;
            changed = true;
        }
        if let Some(d) = pref.prefer_duchinese_audio
            && cfg.prefer_duchinese_audio != d
        {
            cfg.prefer_duchinese_audio = d;
            changed = true;
        }
        if changed {
            cfg.save_from_sync();
            any_changed = true;
        }
    }
    any_changed
}

pub(super) fn export_desktop_book_style_ratings(
    books: &[(String, hanstat_reading_core::lang::Lang)],
) -> lan::BookStyleRatingsSync {
    let (style_store, _) = hanstat::style::Store::load();
    let settings = hanstat::settings::Settings::load();
    let mut ratings = BTreeMap::new();
    for (id, lang) in books {
        if let Some(rating) = style_store.get_for(id, *lang) {
            let offset = hanstat::style::target_offset(rating.score, settings.style_weight);
            ratings.insert(
                id.clone(),
                lan::BookStyleRatingSync {
                    score_hundredths: (rating.score * 100.0).round().clamp(100.0, 900.0) as u16,
                    style_offset_hundredths: (offset * 100.0).round().clamp(-3000.0, 3000.0) as i16,
                    updated_at: rating.rated.saturating_mul(1000).max(1),
                },
            );
        }
    }
    lan::BookStyleRatingsSync { books: ratings }
}

pub(super) fn merge_desktop_book_style_ratings(
    incoming: &lan::BookStyleRatingsSync,
) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let (mut style_store, _) = hanstat::style::Store::load();
    let mut changed = false;
    for (bid, inc) in &incoming.books {
        if !lan::is_book_id(bid) || inc.score_hundredths == 0 {
            continue;
        }
        let inc_secs = (inc.updated_at / 1000).max(1);
        let should = match style_store.get(bid) {
            Some(cur) => inc_secs > cur.rated,
            None => true,
        };
        if should {
            style_store.insert(
                bid.clone(),
                hanstat::style::Rating {
                    score: f32::from(inc.score_hundredths) / 100.0,
                    samples: Vec::new(),
                    method: hanstat::style::method().to_owned(),
                    rated: inc_secs,
                },
            );
            changed = true;
        }
    }
    if changed {
        style_store.save()?;
    }
    Ok(changed)
}

pub(super) fn export_desktop_app_appearance(
    settings: &hanstat::settings::Settings,
    updated_at: u64,
) -> lan::AppAppearanceSync {
    let app_theme = match settings.theme {
        hanstat::settings::Theme::YeduSystem => "yedu_system",
        hanstat::settings::Theme::YeduDay => "yedu_day",
        hanstat::settings::Theme::YeduNight => "yedu_night",
        hanstat::settings::Theme::MatchaLinen => "matcha_linen",
        hanstat::settings::Theme::ApricotTea => "apricot_tea",
        hanstat::settings::Theme::System => "system",
        hanstat::settings::Theme::Light => "light",
        hanstat::settings::Theme::Frappe => "frappe",
        hanstat::settings::Theme::Macchiato => "macchiato",
        hanstat::settings::Theme::Dark => "dark",
    };
    let mascot_pos = mascot_pos_tenths(settings.mascot_pos);
    lan::AppAppearanceSync {
        app_theme: app_theme.to_owned(),
        seasonal_effects: Some(settings.seasonal_effects),
        mascot_pos_x_tenths: Some(mascot_pos[0]),
        mascot_pos_y_tenths: Some(mascot_pos[1]),
        mascot_scale_hundredths: Some(
            (u16::from(settings.mascot_scale.clamp(
                hanstat::settings::MASCOT_SCALE_MIN,
                hanstat::settings::MASCOT_SCALE_MAX,
            )) * 50)
                .clamp(50, 250),
        ),
        mascot_night_mins: Some(settings.mascot_night.min(1439)),
        mascot_night_end_mins: Some(settings.mascot_night_end.min(1439)),
        updated_at,
    }
}

/// Where the mascot stands, in tenths of the way from the upper left to the
/// lower right corner, which is his place by default.
fn mascot_pos_tenths(pos: Option<[f32; 2]>) -> [i32; 2] {
    pos.map_or([10, 10], |p| {
        p.map(|f| (f.clamp(0.0, 1.0) * 10.0).round() as i32)
    })
}

pub fn apply_desktop_app_appearance(
    settings: &mut hanstat::settings::Settings,
    app: &lan::AppAppearanceSync,
) -> bool {
    let mut dirty = false;
    let parsed_theme = match app.app_theme.as_str() {
        "yedu_system" => Some(hanstat::settings::Theme::YeduSystem),
        "yedu_day" => Some(hanstat::settings::Theme::YeduDay),
        "yedu_night" => Some(hanstat::settings::Theme::YeduNight),
        "matcha_linen" => Some(hanstat::settings::Theme::MatchaLinen),
        "apricot_tea" => Some(hanstat::settings::Theme::ApricotTea),
        "system" => Some(hanstat::settings::Theme::System),
        "light" => Some(hanstat::settings::Theme::Light),
        "frappe" => Some(hanstat::settings::Theme::Frappe),
        "macchiato" => Some(hanstat::settings::Theme::Macchiato),
        "dark" => Some(hanstat::settings::Theme::Dark),
        _ => None,
    };
    if let Some(th) = parsed_theme
        && settings.theme != th
    {
        settings.theme = th;
        dirty = true;
    }
    if let Some(se) = app.seasonal_effects
        && settings.seasonal_effects != se
    {
        settings.seasonal_effects = se;
        dirty = true;
    }
    if let (Some(x), Some(y)) = (app.mascot_pos_x_tenths, app.mascot_pos_y_tenths) {
        // Only tenths travel: a place that rounds to them is the same one.
        let tenths = [x.clamp(0, 10), y.clamp(0, 10)];
        if mascot_pos_tenths(settings.mascot_pos) != tenths {
            settings.mascot_pos = (tenths != [10, 10]).then(|| tenths.map(|t| t as f32 / 10.0));
            dirty = true;
        }
    }
    if let Some(s) = app.mascot_scale_hundredths {
        let scale = ((s.clamp(50, 250) + 25) / 50).clamp(
            u16::from(hanstat::settings::MASCOT_SCALE_MIN),
            u16::from(hanstat::settings::MASCOT_SCALE_MAX),
        ) as u8;
        if settings.mascot_scale != scale {
            settings.mascot_scale = scale;
            dirty = true;
        }
    }
    // The night comes with `mascot_sound`, which is dated by it.
    dirty
}

pub(super) fn export_desktop_column_layout(
    cols: &Columns,
    updated_at: u64,
) -> lan::ColumnLayoutSync {
    let column_order: Vec<String> = cols
        .order
        .iter()
        .map(|(c, _)| layout_key(cols, *c))
        .collect();
    let hidden_columns: Vec<String> = cols
        .order
        .iter()
        .filter(|(_, shown)| !*shown)
        .map(|(c, _)| layout_key(cols, *c))
        .collect();
    lan::ColumnLayoutSync {
        hidden_columns,
        column_order,
        updated_at,
    }
}
