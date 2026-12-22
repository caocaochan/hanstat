//! A dictionary zip written by the test, imported, and looked up.

use super::format::{Entry, Manifest};
use super::import::{Progress, import};
use super::lookup::Engine;
use super::manage;
use hanstat_dict::testing::{make_zip, temp_dir};
use hanstat_reading_core::lang::Lang;
use std::sync::atomic::AtomicBool;

fn term(expr: &str, reading: &str, gloss: &str) -> String {
    format!(
        r#"["{expr}","{reading}","n","",{},{gloss},1,""]"#,
        expr.chars().count()
    )
}

/// Two term banks (the second repeats a glossary of the first), a frequency
/// bank in two value shapes, tags, styles and an image.
fn sample(dir: &std::path::Path) -> std::path::PathBuf {
    let shared = r#"[{"type":"structured-content","content":{"tag":"span","data":{"x":"y"},"content":"to speak"}}]"#;
    let bank1 = format!(
        "[{},{},{},{},{}]",
        term("说话", "shuō huà", shared),
        term("說話", "shuō huà", shared),
        // A capitalised twin (a surname's reading): one group, shown lowercase.
        term("说", "Shuō", r#"["to say"]"#),
        term("说", "shuō", r#"["to say"]"#),
        term("话", "huà", r#"["word"]"#),
    );
    let bank2 = format!(
        "[{},{},{}]",
        term("说", "shuì", r#"["to persuade"]"#),
        term("说话间", "shuō huà jiān", r#"["meanwhile"]"#),
        term("长", "cháng", shared),
    );
    let meta = r#"[["说话","freq",{"value":194,"displayValue":"194"}],["说","freq",15],["话","freq",{"reading":"huà","frequency":120}],["话","freq",{"reading":"x","frequency":1}],["说","pitch",{}]]"#;
    let z = dir.join("sample.zip");
    make_zip(
        &z,
        &[
            (
                "index.json",
                br#"{"title":"Sample [1]","revision":"2026.1.2","format":3,"isUpdatable":true,
                    "indexUrl":"https://example.org/index.json","downloadUrl":"https://example.org/s.zip"}"#,
            ),
            ("styles.css", b"[data-sc-x=\"y\"] { color: red }"),
            ("term_bank_1.json", bank1.as_bytes()),
            ("term_bank_2.json", bank2.as_bytes()),
            ("term_meta_bank_1.json", meta.as_bytes()),
            ("tag_bank_1.json", br#"[["n","partOfSpeech",0,"noun",0]]"#),
            ("img/a.png", b"\x89PNG fake"),
        ],
    );
    z
}

/// The real dictionaries of `HANSTAT_DICTS` (the 17 zips of `dicts/`),
/// imported into `HANSTAT_DICT_OUT` (deleted after), checked against the
/// counts and lookups measured on 2026-11-18 (the same as hoshidicts'):
///
/// ```text
/// HANSTAT_DICTS=dicts HANSTAT_DICT_OUT=<scratch> cargo test --release --lib dict::tests::real -- --ignored
/// ```
#[test]
#[ignore]
fn real_dictionaries() {
    let (Some(src), Some(out)) = (
        std::env::var_os("HANSTAT_DICTS"),
        std::env::var_os("HANSTAT_DICT_OUT"),
    ) else {
        panic!("set HANSTAT_DICTS and HANSTAT_DICT_OUT");
    };
    let root = std::path::PathBuf::from(out).join("real");
    let _ = std::fs::remove_dir_all(&root);
    // (zip, terms, distinct glossaries, frequencies)
    let want: &[(&str, u64, u64, u64)] = &[
        ("bilibili_slang", 43_926, 26_488, 0),
        ("Danmei", 0, 0, 264_348),
        ("genshin_zh", 37_488, 20_953, 0),
        ("CC-CEDICT", 203_458, 125_422, 0),
        ("guifan-pinyin", 121_485, 75_579, 0),
        ("xhcycd-yomitan", 49_675, 26_558, 0),
        ("liangancidian-pinyin", 165_429, 104_220, 0),
        ("moegirl-yomitan", 159_738, 146_082, 0),
        ("xhdcd-yomitan-text", 183_476, 111_965, 0),
        ("Bilibili", 0, 0, 1_958_154),
        ("hanyu7-pinyin", 114_442, 71_536, 0),
        ("moe-concised-pinyin", 72_847, 46_146, 0),
        ("hycyyl-yomitan", 101_939, 12_270, 0),
        ("moe-revised-pinyin", 269_298, 168_310, 0),
        ("hydcd-qiding-yomitan-light", 936_906, 430_075, 0),
        ("naer_terms", 2_451_838, 1_286_172, 0),
        ("wikipedia_zh", 3_952_585, 2_112_712, 0),
    ];
    let mut titles = std::collections::HashMap::new();
    let mut m = Manifest::default();
    for &(name, terms, glossaries, freqs) in want {
        let zip = std::path::Path::new(&src).join(format!("{name}.zip"));
        let id = super::format::new_id();
        let meta = import(
            &zip,
            &manage::tmp_dir(&root, &id),
            &Progress::default(),
            &AtomicBool::new(false),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        manage::swap(&root, &id).unwrap();
        assert_eq!(
            (meta.terms, meta.glossaries, meta.freqs),
            (terms, glossaries, freqs),
            "{name}"
        );
        titles.insert(meta.title.clone(), name);
        m.dicts.push(Entry {
            id,
            enabled: true,
            check: None,
            collapsed: false,
            lang: None,
        });
    }
    m.save(&root).unwrap();
    let (mut e, errors) = Engine::load(&root, None);
    assert!(errors.is_empty(), "{errors:?}");
    // Which dictionaries have the word as a headword, and how many glossaries.
    let mut has = |word: &str| -> std::collections::BTreeMap<&str, usize> {
        let r = e.lookup(word);
        let mut out = std::collections::BTreeMap::new();
        for g in r.groups.iter().filter(|g| g.headword == word) {
            for p in &g.parts {
                *out.entry(titles[&e.dicts[p.dict].title]).or_default() += p.glossaries.len();
            }
        }
        out
    };
    let ten = [
        "CC-CEDICT",
        "guifan-pinyin",
        "hanyu7-pinyin",
        "hydcd-qiding-yomitan-light",
        "liangancidian-pinyin",
        "moe-concised-pinyin",
        "moe-revised-pinyin",
        "naer_terms",
        "wikipedia_zh",
        "xhdcd-yomitan-text",
    ];
    for w in ["说话", "說話"] {
        let got: Vec<&str> = has(w).into_keys().collect();
        let mut want = ten.to_vec();
        want.sort();
        assert_eq!(got, want, "{w}");
    }
    // Glossary counts that agree with hoshidicts' (its results grouped by reading).
    assert_eq!(has("不")["hydcd-qiding-yomitan-light"], 10);
    assert_eq!(has("樂")["hydcd-qiding-yomitan-light"], 10);
    assert_eq!(has("了")["CC-CEDICT"], 4);
    assert_eq!(has("是")["hanyu7-pinyin"], 3);
    assert_eq!(has("行")["xhdcd-yomitan-text"], 9);
    // Frequencies (also hoshidicts' values).
    let r = e.lookup("说话");
    let ranks: Vec<(String, i32)> = r.groups[0]
        .freqs
        .iter()
        .map(|b| (e.dicts[b.dict].title.clone(), b.values[0].value))
        .collect();
    assert!(
        ranks.contains(&("Danmei".into(), 194)) && ranks.contains(&("Bilibili".into(), 563)),
        "{ranks:?}"
    );
    // 應該: Danmei has only the Simplified form.
    let r = e.lookup("應該");
    let danmei = r.groups[0]
        .freqs
        .iter()
        .find(|b| e.dicts[b.dict].title == "Danmei")
        .unwrap();
    assert!(danmei.folded);
    // 時: Danmei and Bilibili have the rare Traditional spelling; 时's rank is shown.
    let r = e.lookup("時");
    for b in &r.groups[0].freqs {
        assert!(b.folded, "{}", e.dicts[b.dict].title);
        assert!(
            b.values[0].value < 5000,
            "{} {}",
            e.dicts[b.dict].title,
            b.values[0].value
        );
    }
    // One group for readings that differ only in spacing.
    let r = e.lookup("画蛇添足");
    let readings: Vec<&String> = r
        .groups
        .iter()
        .filter(|g| g.headword == "画蛇添足")
        .map(|g| &g.reading)
        .collect();
    assert_eq!(readings.len(), 1, "{readings:?}");
    drop(e);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn import_and_look_up() {
    let root = temp_dir("roundtrip");
    let z = sample(&root);
    let id = "0000000000000001";
    let m = import(
        &z,
        &manage::tmp_dir(&root, id),
        &Progress::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    manage::swap(&root, id).unwrap();
    assert_eq!(m.title, "Sample [1]");
    assert_eq!((m.terms, m.freqs, m.media), (8, 4, 1));
    assert_eq!(m.glossaries, 5, "the shared glossary (3 terms) once");
    assert_eq!(m.max_len, 3);
    assert!(m.update.is_some() && m.styles.contains("data-sc-x"));
    assert!(root.join(id).join(super::format::FREQ_BLOOM).is_file());
    assert_eq!(
        super::store::read_media(&root.join(id), "img/a.png").as_deref(),
        Some(&b"\x89PNG fake"[..])
    );
    Manifest {
        dicts: vec![Entry {
            id: id.into(),
            enabled: true,
            check: None,
            collapsed: false,
            lang: None,
        }],
        last_auto_check: 0,
        default_installed: false,
        ko_default_installed: false,
        ja_default_installed: false,
        extra_defaults_installed: Default::default(),
    }
    .save(&root)
    .unwrap();

    let (mut e, errors) = Engine::load(&root, Some(id));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(e.scan_len(), 3);
    // Longest match first; then shorter ones; 说 has two readings.
    let r = e.lookup("说话间很好");
    let heads: Vec<(&str, &str, usize)> = r
        .groups
        .iter()
        .map(|g| (g.headword.as_str(), g.reading.as_str(), g.matched))
        .collect();
    assert_eq!(
        heads,
        [
            ("说话间", "shuō huà jiān", 3),
            ("说话", "shuō huà", 2),
            ("说", "shuō", 1),
            ("说", "shuì", 1)
        ]
    );
    let g = &r.groups[1];
    assert!(
        g.parts[0].glossaries[0]
            .json
            .as_ref()
            .unwrap()
            .contains("to speak")
    );
    assert_eq!(g.freqs[0].values[0].value, 194);
    // 话: the reading-limited frequency for huà only.
    let r = e.lookup("话");
    assert_eq!(r.groups[0].freqs[0].values.len(), 1);
    assert_eq!(r.groups[0].freqs[0].values[0].value, 120);
    // Traditional text: 說話 is a headword; the frequency comes from 说话.
    let r = e.lookup("說話了");
    assert_eq!(r.groups[0].headword, "說話");
    assert!(!r.groups[0].folded);
    assert!(r.groups[0].freqs[0].folded);
    // 長 is no headword: found folded to 长.
    let r = e.lookup("長");
    assert_eq!(r.groups[0].headword, "长");
    assert!(r.groups[0].folded);
    assert_eq!(r.matched(), 1);
    // Nothing there.
    assert_eq!(e.lookup("。").groups.len(), 0);
    // A word of the book no dictionary has: an entry of its own, among the
    // others longest first.
    let r = e.lookup_unlisted("说话人很好", 3).unwrap();
    let heads: Vec<(&str, usize, bool)> = r
        .groups
        .iter()
        .map(|g| (g.headword.as_str(), g.matched, g.is_unlisted()))
        .collect();
    assert_eq!(
        heads,
        [
            ("说话人", 3, true),
            ("说话", 2, false),
            ("说", 1, false),
            ("说", 1, false)
        ]
    );
    assert_eq!(r.matched(), 3);
    // None for a word a dictionary has whole, as written or folded.
    assert!(e.lookup_unlisted("说话间很好", 3).is_none());
    assert!(e.lookup_unlisted("說話了", 2).is_none());
    assert!(e.lookup_unlisted("長", 1).is_none());
    // Longer than the scan: the text runs to the word's end.
    let r = e.lookup_unlisted("说话间很好的人", 6).unwrap();
    assert_eq!((r.text.as_str(), r.matched()), ("说话间很好的", 6));
    assert_eq!(r.groups[1].headword, "说话间");
    // Nothing else there: the word alone. Too short a text: nothing.
    let r = e.lookup_unlisted("黛玉笑", 2).unwrap();
    assert_eq!(r.groups.len(), 1);
    assert_eq!(r.groups[0].headword, "黛玉");
    assert!(e.lookup_unlisted("黛", 2).is_none());
    assert!(e.lookup_unlisted("黛", 0).is_none());
    // A word written apart (说话 is listed): its entries first, covering the
    // gap; the book's word without it; two spans to highlight.
    let r = e.lookup("说了话");
    let r = e.with_split(r, "说了话", &[1, 2, 3]);
    let heads: Vec<(&str, usize, usize)> = r
        .groups
        .iter()
        .map(|g| (g.headword.as_str(), g.matched, g.gap))
        .collect();
    assert_eq!(heads, [("说话", 3, 1), ("说", 1, 0), ("说", 1, 0)]);
    assert_eq!(r.groups[0].book_word(&r.text), "说话");
    assert_eq!(r.groups[0].spans(), [0..1, 2..3]);
    assert_eq!(r.groups[1].book_word(&r.text), "说");
    let one = r.groups[1].spans();
    assert_eq!((one.len(), one[0].clone()), (1, 0..1));
    // Traditional text: found through the folded lookup.
    let r = e.lookup("說了話");
    let r = e.with_split(r, "說了話", &[1, 2, 3]);
    assert_eq!(
        (r.groups[0].matched, r.groups[0].gap),
        (3, 1),
        "{:?}",
        r.groups[0].headword
    );
    assert_eq!(r.groups[0].book_word(&r.text), "說話");
    // An A-not-A form: the word's entry first, the whole form highlighted,
    // the word itself what is marked known; no name button.
    let r = e.lookup("说不说话");
    let r = e.with_split(r, "说不说话", &[1, 2, 4]);
    let g = &r.groups[0];
    assert_eq!(
        (g.headword.as_str(), g.matched, g.picked),
        ("说话", 4, Some([2, 3]))
    );
    assert_eq!(g.book_word(&r.text), "说话");
    let s = g.spans();
    assert_eq!((s.len(), s[0].clone()), (1, 0..4));
    assert!(!g.is_whole() && r.groups[1].is_whole());
    // Cut whole by the book's segmenter, so an unlisted word of four: the
    // doubled word goes instead of it.
    let r = e.lookup_unlisted("说不说话", 4).unwrap();
    assert!(r.groups[0].is_unlisted());
    let r = e.with_split(r, "说不说话", &[4]);
    assert_eq!(r.groups[0].headword, "说话");
    assert!(r.groups.iter().all(|g| !g.is_unlisted()));
    // Not where the words were cut otherwise (了话 one word), nor with none.
    let plain = e.lookup("说了话");
    assert!(std::sync::Arc::ptr_eq(
        &e.with_split(plain.clone(), "说了话", &[1, 3]),
        &plain
    ));
    assert!(std::sync::Arc::ptr_eq(
        &e.with_split(plain.clone(), "说了话", &[]),
        &plain
    ));
    // The cache gives the same result back.
    let a = e.lookup("说话间很好");
    let b = e.lookup("说话间很好");
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    // Removing optional `freq.bloom` stays backwards-compatible with existing dicts on disk.
    drop(e);
    std::fs::remove_file(root.join(id).join(super::format::FREQ_BLOOM)).unwrap();
    let (mut e, errors) = Engine::load(&root, Some(id));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(e.lookup("说话").groups[0].freqs[0].values[0].value, 194);
    // Media index cache invalidates on edit and evicts on delete.
    let dict_dir = root.join(id);
    assert_eq!(
        super::store::read_media(&dict_dir, "img/a.png").as_deref(),
        Some(&b"\x89PNG fake"[..])
    );
    std::fs::remove_file(dict_dir.join(super::format::MEDIA_IDX)).unwrap();
    assert_eq!(super::store::read_media(&dict_dir, "img/a.png"), None);
    // Unloaded: its files can be deleted.
    e.unload(&[id.to_string()]);
    assert!(e.is_empty());
    manage::delete(&root, id).unwrap();
    assert!(!root.join(id).exists());
    assert!(Manifest::load(&root).dicts.is_empty());
    std::fs::remove_dir_all(&root).ok();
}

/// Import `zip` as dictionary `id` of `root`.
fn import_as(root: &std::path::Path, zip: &std::path::Path, id: &str) -> super::format::Meta {
    let m = import(
        zip,
        &manage::tmp_dir(root, id),
        &Progress::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    manage::swap(root, id).unwrap();
    m
}

fn save_manifest(root: &std::path::Path, ids: &[&str]) {
    Manifest {
        dicts: ids
            .iter()
            .map(|id| Entry {
                id: (*id).into(),
                enabled: true,
                check: None,
                collapsed: false,
                lang: None,
            })
            .collect(),
        last_auto_check: 0,
        default_installed: false,
        ko_default_installed: false,
        ja_default_installed: false,
        extra_defaults_installed: Default::default(),
    }
    .save(root)
    .unwrap();
}

/// A Korean dictionary (with rule identifiers), a Korean pronunciation
/// dictionary and the Chinese sample: Korean text is deinflected and looked
/// up in the Korean ones only, Chinese text in the Chinese one only.
#[test]
fn korean_lookup() {
    let root = temp_dir("korean");
    let ko_term = |expr: &str, rules: &str, gloss: &str| {
        format!(r#"["{expr}","","","{rules}",0,["{gloss}"],1,""]"#)
    };
    let bank = format!(
        "[{}]",
        [
            ko_term("먹다", "v", "to eat"),
            ko_term("먹", "n", "ink stick"),
            ko_term("나", "pn", "I"),
            ko_term("나다", "v", "to come out"),
            ko_term("가다", "v", "to go"),
            ko_term("가", "", "particle"),
            ko_term("아름답다", "adj", "beautiful"),
            ko_term("학생", "n", "student"),
            ko_term("이다", "ida", "to be"),
            ko_term("이다", "v", "to carry on one's head"),
            ko_term("이", "pn", "this"),
            ko_term("살다", "v", "to live"),
            ko_term("짓다", "v", "to build"),
            ko_term("예쁘다", "adj", "pretty"),
            ko_term("맛이 없다", "adj", "tasteless"),
            ko_term("시간", "n", "time"),
            ko_term("시가", "n", "market price"),
            ko_term("친구", "n", "friend"),
            ko_term("알다", "v", "to know"),
            ko_term("아마", "", "probably"),
            // A noun headword that looks like a verb: never deinflected to.
            ko_term("가는", "n", "fine (adnominal noun)"),
        ]
        .join(",")
    );
    let ko_zip = root.join("ko.zip");
    make_zip(
        &ko_zip,
        &[
            (
                "index.json",
                br#"{"title":"KO","revision":"1","format":3,"sourceLanguage":"ko"}"#,
            ),
            ("term_bank_1.json", bank.as_bytes()),
        ],
    );
    let ipa_zip = root.join("ipa.zip");
    make_zip(
        &ipa_zip,
        &[
            (
                "index.json",
                br#"{"title":"IPA","revision":"1","format":3,"sourceLanguage":"ko"}"#,
            ),
            (
                "term_meta_bank_1.json",
                r#"[["먹다","ipa",{"reading":"먹다","transcriptions":[{"ipa":"[먹따]"}]}]]"#
                    .as_bytes(),
            ),
        ],
    );
    let ko = import_as(&root, &ko_zip, "000000000000000a");
    assert!(ko.is_korean() && !ko.pron);
    let ipa = import_as(&root, &ipa_zip, "000000000000000b");
    assert!(ipa.has_pron() && !ipa.has_freq());
    import_as(&root, &sample(&root), "000000000000000c");
    save_manifest(
        &root,
        &["000000000000000a", "000000000000000b", "000000000000000c"],
    );

    let (mut e, errors) = Engine::load(&root, None);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(e.dicts[0].lang.is_ko() && e.dicts[1].lang.is_ko() && e.dicts[1].pron);
    assert!(e.dicts[2].lang.is_zh());
    // Chinese: unchanged by the Korean dictionaries.
    assert_eq!(e.scan_len(), 3);
    assert_eq!(e.ko_scan_len(), 5 + 6);
    let heads = |e: &mut Engine, t: &str| -> Vec<(String, usize, usize)> {
        e.lookup(t)
            .groups
            .iter()
            .map(|g| (g.headword.clone(), g.matched, g.trace.len()))
            .collect()
    };
    assert_eq!(heads(&mut e, "说话")[0].0, "说话");
    // 먹었어요: 먹다 (two endings), then 먹 the noun as written. Not 먹다
    // from a noun reading.
    let r = e.lookup("먹었어요. 그리고");
    assert_eq!(r.groups[0].headword, "먹다");
    assert_eq!(r.groups[0].matched, 4);
    assert_eq!(r.groups[0].trace, ["-아/어요", "-았/었-"]);
    assert_eq!(r.groups[0].pron, ["[먹따]"]);
    assert!(
        r.groups
            .iter()
            .any(|g| g.headword == "먹" && g.matched == 1)
    );
    // 난 → 나 (pronoun, 는 contracted), and 나다 (its adnominal, 화난).
    let h = heads(&mut e, "난 학생이다");
    assert_eq!(h[0].0, "나", "{h:?}");
    assert!(h.iter().any(|g| g.0 == "나다"), "{h:?}");
    // 가는: the noun as written first, then 가다.
    let h = heads(&mut e, "가는 길");
    assert_eq!(h[0], ("가는".into(), 2, 0), "{h:?}");
    assert!(h.iter().any(|g| g.0 == "가다" && g.2 > 0), "{h:?}");
    // 아름다웠던 → 아름답다 (ㅂ irregular).
    assert_eq!(heads(&mut e, "아름다웠던")[0].0, "아름답다");
    // 사는 → 살다 (ㄹ drops).
    assert_eq!(heads(&mut e, "사는")[0].0, "살다");
    assert_eq!(heads(&mut e, "지으세요")[0].0, "짓다");
    let future = heads(&mut e, "먹었을 거야");
    assert_eq!((&*future[0].0, future[0].1), ("먹다", 6));
    assert_eq!(heads(&mut e, "맛이 없으니까")[0].0, "맛이 없다");
    assert!(
        heads(&mut e, "예쁜다")
            .iter()
            .all(|(word, matched, _)| word != "예쁘다" || *matched < 3)
    );
    let topic = e.lookup("이는");
    let homograph = topic.groups.iter().find(|g| g.headword == "이다").unwrap();
    assert_eq!(homograph.matched, 2);
    let glosses = &homograph.parts[0].glossaries;
    assert_eq!(glosses.len(), 1);
    assert!(glosses[0].json.as_deref().unwrap().contains("to carry"));
    let time = heads(&mut e, "시간이");
    assert_eq!(time[0].0, "시간");
    assert!(time.iter().all(|(word, _, _)| word != "시가"));
    assert_eq!(heads(&mut e, "친군")[0].0, "친구");
    assert!(
        heads(&mut e, "아마")
            .iter()
            .all(|(word, matched, _)| word != "알다" || *matched < 2)
    );
    let ink = heads(&mut e, "먹");
    assert_eq!(ink[0].0, "먹");
    assert!(ink.iter().any(|(word, _, _)| word == "먹다"));
    // A Korean headword's frequencies are not Chinese lists'.
    assert!(e.freqs("먹다", "").is_empty());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn korean_lemma_unlisted_and_inner_syllables() {
    use super::service::{BookWord, Reply, Service};
    use std::sync::Arc;

    let root = temp_dir("ko-lemma-unlisted");
    let terms = serde_json::json!([
        ["애", "", "", "n", 0, ["child"], 1, ""],
        ["박", "", "", "n", 0, ["gourd"], 2, ""],
        ["서", "", "", "n", 0, ["west"], 3, ""],
        ["먹다", "", "", "v", 0, ["to eat"], 4, ""],
        ["박이", "", "", "n", 0, ["studded thing"], 5, ""],
        ["서쪽", "", "", "n", 0, ["the west"], 6, ""],
    ]);
    let ko_zip = root.join("ko.zip");
    let terms_json = terms.to_string();
    make_zip(
        &ko_zip,
        &[
            (
                "index.json",
                br#"{"title":"KO","revision":"1","format":3,"sourceLanguage":"ko"}"#,
            ),
            ("term_bank_1.json", terms_json.as_bytes()),
        ],
    );
    import_as(&root, &ko_zip, "000000000000000a");
    save_manifest(&root, &["000000000000000a"]);

    let (mut e, errors) = Engine::load(&root, None);
    assert!(errors.is_empty(), "{errors:?}");

    // Unlisted Korean lemma with a shorter dictionary prefix (애 in 애들):
    // unlisted entry goes first spanning the full word, keeping 애 below.
    let (r, matched) = e.lookup_korean_lemma("애들 중에", "애들", 2, true, usize::MAX, false);
    assert!(matched);
    assert_eq!(r.groups.len(), 2);
    assert_eq!(r.groups[0].headword, "애들");
    assert_eq!(r.groups[0].matched, 2);
    assert!(r.groups[0].is_unlisted());
    assert_eq!(r.groups[1].headword, "애");
    assert_eq!(r.groups[1].matched, 1);

    // Unlisted Korean lemma with no dictionary match at all still opens.
    let (r, matched) = e.lookup_korean_lemma("초딩이", "초딩", 2, true, usize::MAX, false);
    assert!(matched);
    assert_eq!(r.groups.len(), 1);
    assert_eq!(r.groups[0].headword, "초딩");
    assert_eq!(r.groups[0].matched, 2);
    assert!(r.groups[0].is_unlisted());

    // Inside an unlisted Korean word (allow_unlisted = false): don't claim match.
    let (_, matched) = e.lookup_korean_lemma("박서은", "박서은", 3, false, usize::MAX, false);
    assert!(!matched);

    // Listed Korean lemma via surface deinflection preserves trace & matched span.
    let (r, matched) = e.lookup_korean_lemma("먹었어요", "먹다", 1, false, usize::MAX, false);
    assert!(matched);
    assert_eq!(r.groups[0].headword, "먹다");
    assert_eq!(r.groups[0].matched, 4);
    assert!(!r.groups[0].is_unlisted());

    // What is marked known: the word, or the form where each counts apart.
    let marked = |g: &super::lookup::Group, text: &str| {
        let m = g.marked_as(text, hanstat_reading_core::lang::Lang::Ko, None, |_| None);
        (m.word, m.form, m.written)
    };
    assert_eq!(
        marked(&r.groups[0], "먹었어요"),
        ("먹다".into(), "먹었어요".into(), "먹었어요".into())
    );

    // 박이 (its own entry) only adds a particle to the word 박; 서쪽 is more
    // than 서.
    let (r, _) = e.lookup_korean_lemma("박이 익었다", "박", 1, true, usize::MAX, false);
    assert_eq!(r.groups[0].headword, "박");
    assert_eq!(r.groups[1].headword, "박이");
    let (r, _) = e.lookup_korean_lemma("서쪽 하늘", "서", 1, true, usize::MAX, false);
    assert_eq!(r.groups[0].headword, "서쪽");
    assert_eq!(r.groups[1].headword, "서");

    // Service integration: back == 0 on unlisted word shows whole unlisted word;
    // back > 0 on unlisted word looks up from the hovered syllable; back > 0 on
    // a listed word snaps to the word start.
    let mut svc = Service::start(root.clone(), None, Arc::new(|| {}));
    let recv_lookup = |svc: &Service, want: u64| -> (Arc<super::lookup::Lookup>, bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(Reply::Lookup {
                id,
                result,
                at_word_start,
                ..
            }) = svc.try_recv()
                && id == want
            {
                return (result, at_word_start);
            }
            assert!(std::time::Instant::now() < deadline, "lookup timed out");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };

    let id = svc.lookup_word(
        "박서은 모르는".into(),
        Some(BookWord {
            text: "박서은 모르는".into(),
            len: 3,
            back: 0,
            lemma: Some("박서은".into()),
        }),
        None,
    );
    let (res, at_start) = recv_lookup(&svc, id);
    assert!(at_start);
    assert_eq!(res.groups[0].headword, "박서은");
    assert_eq!(res.groups[0].matched, 3);
    assert!(res.groups[0].is_unlisted());
    assert_eq!(res.groups[1].headword, "박");

    let id = svc.lookup_word(
        "서은 모르는".into(),
        Some(BookWord {
            text: "박서은 모르는".into(),
            len: 3,
            back: 1,
            lemma: Some("박서은".into()),
        }),
        None,
    );
    let (res, at_start) = recv_lookup(&svc, id);
    assert!(!at_start);
    assert_eq!(res.groups[0].headword, "서");
    assert_eq!(res.groups[0].matched, 1);

    let id = svc.lookup_word(
        "었어요".into(),
        Some(BookWord {
            text: "먹었어요".into(),
            len: 1,
            back: 1,
            lemma: Some("먹다".into()),
        }),
        None,
    );
    let (res, at_start) = recv_lookup(&svc, id);
    assert!(at_start);
    assert_eq!(res.groups[0].headword, "먹다");
    assert_eq!(res.groups[0].matched, 4);

    drop(svc);
    std::fs::remove_dir_all(&root).ok();
}

/// The real KRDICT KO-EN zip from `HANSTAT_KO_DICTS` (skipped without it):
/// common inflected forms find their headword first.
#[test]
fn real_krdict_lookups() {
    let Some(dir) = std::env::var_os("HANSTAT_KO_DICTS").map(std::path::PathBuf::from) else {
        return;
    };
    let zip = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("KO-EN"))
        })
        .expect("KO-EN zip");
    let root = temp_dir("krdict-lookups");
    import_as(&root, &zip, "000000000000000d");
    save_manifest(&root, &["000000000000000d"]);
    let (mut e, errors) = Engine::load(&root, None);
    assert!(errors.is_empty(), "{errors:?}");
    let cases = [
        ("먹었어요", "먹다"),
        ("갔습니다", "가다"),
        ("봐요", "보다"),
        ("들었어요", "듣다"),
        ("추워서", "춥다"),
        ("몰라요", "모르다"),
        ("파래요", "파랗다"),
        ("사는", "살다"),
        ("사려고", "사다"),
        ("했어요", "하다"),
        ("공부하셨겠습니다", "공부하다"),
        ("아름다웠던", "아름답다"),
        ("난", "나"),
        ("학생이에요", "학생"),
        ("그걸", "그거"),
    ];
    // The word as a whole may have other readings, as long or longer (들었어요
    // is also 들다, 사는 also 사다, 난 a noun of its own): the wanted one
    // must be among the longest matches.
    let mut bad = Vec::new();
    let t = std::time::Instant::now();
    for (w, want) in cases {
        let r = e.lookup(w);
        let top = r.matched();
        let heads: Vec<_> = r
            .groups
            .iter()
            .filter(|g| g.matched == top)
            .map(|g| g.headword.clone())
            .collect();
        if !heads.iter().any(|h| h == want) {
            bad.push(format!("{w}: {heads:?} (want {want})"));
        }
    }
    eprintln!("{} lookups in {:?}", cases.len(), t.elapsed());
    assert!(bad.is_empty(), "{bad:#?}");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn merged_readings_prefer_explicit_separators_and_match_freqs() {
    let tmp = tempfile::tempdir().unwrap();
    let z = tmp.path().join("sep.zip");
    let bank = format!(
        "[{},{},{},{}]",
        term("疑难杂症", "yínánzázhèng", r#"["dict 1"]"#),
        term("疑难杂症", "yí nán zá zhèng", r#"["dict 2"]"#),
        term("方案", "fāngàn", r#"["dict 1"]"#),
        term("方案", "fāng'àn", r#"["dict 2"]"#),
    );
    let meta = r#"[["疑难杂症","freq",{"reading":"yínánzázhèng","frequency":42}]]"#;
    make_zip(
        &z,
        &[
            (
                "index.json",
                br#"{"title":"Sep","revision":"1","format":3}"#,
            ),
            ("term_bank_1.json", bank.as_bytes()),
            ("term_meta_bank_1.json", meta.as_bytes()),
        ],
    );
    let root = tmp.path().join("dicts");
    let id = super::format::new_id();
    import(
        &z,
        &manage::tmp_dir(&root, &id),
        &Progress::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    manage::swap(&root, &id).unwrap();
    Manifest {
        dicts: vec![Entry {
            id,
            enabled: true,
            check: None,
            collapsed: false,
            lang: None,
        }],
        ..Manifest::default()
    }
    .save(&root)
    .unwrap();

    let (mut e, errors) = Engine::load(&root, None);
    assert!(errors.is_empty(), "{errors:?}");

    let r = e.lookup("疑难杂症");
    assert_eq!(r.groups.len(), 1);
    assert_eq!(r.groups[0].reading, "yí nán zá zhèng");
    assert_eq!(r.groups[0].freqs.len(), 1);
    assert_eq!(r.groups[0].freqs[0].values[0].value, 42);

    let r2 = e.lookup("方案");
    assert_eq!(r2.groups.len(), 1);
    assert_eq!(r2.groups[0].reading, "fāng'àn");
}

/// A Japanese term dictionary and a pitch-accent dictionary (Yomitan's
/// `pitch` mode, number and H/L pattern positions): the pitch list is not a
/// frequency list, and each group gets the pitch of its own reading.
#[test]
fn japanese_pitch_accent_dictionary() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("dicts");
    let terms = tmp.path().join("ja.zip");
    let bank = format!(
        "[{},{},{}]",
        term("箸", "はし", r#"["chopsticks"]"#),
        term("橋", "はし", r#"["bridge"]"#),
        term("学校", "がっこう", r#"["school"]"#),
    );
    make_zip(
        &terms,
        &[
            (
                "index.json",
                br#"{"title":"JA","revision":"1","format":3,"sourceLanguage":"ja"}"#,
            ),
            ("term_bank_1.json", bank.as_bytes()),
        ],
    );
    let pitch = tmp.path().join("pitch.zip");
    let meta = r#"[
        ["箸","pitch",{"reading":"はし","pitches":[{"position":1}]}],
        ["橋","pitch",{"reading":"はし","pitches":[{"position":"LHL"},{"position":0}]}],
        ["学校","pitch",{"reading":"ガッコウ","pitches":[{"position":0}]}],
        ["学校","pitch",{"reading":"まなびや","pitches":[{"position":3}]}]
    ]"#;
    make_zip(
        &pitch,
        &[
            (
                "index.json",
                br#"{"title":"Pitch","revision":"1","format":3}"#,
            ),
            ("term_meta_bank_1.json", meta.as_bytes()),
        ],
    );
    let m = import_as(&root, &terms, "ja");
    assert!(m.has_terms());
    let m = import_as(&root, &pitch, "pitch");
    assert!(m.has_pitch() && !m.has_freq() && !m.has_pron(), "{m:?}");
    save_manifest(&root, &["ja", "pitch"]);

    let (mut e, errors) = Engine::load(&root, None);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(e.dicts.iter().any(|d| d.pitch && d.lang == Lang::Ja));
    e.set_book_lang(Lang::Ja);

    let r = e.lookup("箸");
    assert_eq!(r.groups[0].pitch, [1]);
    assert!(r.groups[0].freqs.is_empty());
    let r = e.lookup("橋");
    assert_eq!(r.groups[0].pitch, [2, 0]);
    // Katakana in the pitch list, hiragana in the dictionary; the other
    // reading's accent is not taken.
    let r = e.lookup("学校");
    assert_eq!(r.groups[0].pitch, [0]);
    assert_eq!(e.pitch("学校", "まなびや"), [3]);
}

/// A kanji dictionary (`kanji_bank`, format 3 rows and a format 1 row):
/// imported on its own, read for Japanese, each character found.
#[test]
fn kanji_dictionary() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("dicts");
    let z = tmp.path().join("kanji.zip");
    let bank = r#"[
        ["先","セン","さき ま.ず","jouyou",["before","ahead","previous"],{"strokes":"6","grade":"1","jlpt":"4","freq":"74"}],
        ["生","セイ ショウ","い.きる う.まれる なま","jouyou",["life","genuine","birth"],{"strokes":"5","grade":"1"}],
        ["生","X","Y","",["repeat"],{}]
    ]"#;
    let old = r#"[["彁","カ","","","ghost character"]]"#;
    make_zip(
        &z,
        &[
            (
                "index.json",
                br#"{"title":"KANJIDIC test","revision":"1","format":3}"#,
            ),
            ("kanji_bank_1.json", bank.as_bytes()),
            ("kanji_bank_2.json", old.as_bytes()),
        ],
    );
    let m = import_as(&root, &z, "kanji");
    assert_eq!(m.kanji, 3);
    save_manifest(&root, &["kanji"]);
    let (e, errors) = Engine::load(&root, None);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(e.dicts[0].kanji && e.dicts[0].lang == Lang::Ja);

    let k = e.kanji('先');
    assert_eq!(k.len(), 1);
    let (_, sen) = &k[0];
    assert_eq!(sen.onyomi, ["セン"]);
    assert_eq!(sen.kunyomi, ["さき", "ま.ず"]);
    assert_eq!(sen.meanings, ["before", "ahead", "previous"]);
    assert!(sen.stats.contains(&("strokes".into(), "6".into())));
    assert_eq!(e.kanji('生')[0].1.meanings, ["life", "genuine", "birth"]);
    assert_eq!(e.kanji('彁')[0].1.meanings, ["ghost character"]);
    assert!(e.kanji('死').is_empty());
}

/// Each language's default dictionaries come once ever, and only when the
/// language has no dictionary of words (a pitch list doesn't count; one
/// naming no language counts as Chinese).
#[test]
fn default_dictionaries_once_per_language() {
    use super::jobs::{defaults, has_words_for};
    let root = temp_dir("defaults");
    let mut m = Manifest::default();
    assert!(m.take_default(Lang::Ja));
    assert!(!m.take_default(Lang::Ja));
    assert!(m.take_default(Lang::Zh) && m.take_default(Lang::Ko));
    assert!(defaults(Lang::Ja)[0].1.contains("jitendex"));
    assert_eq!(defaults(Lang::Ko).len(), 2);

    let pitch = root.join("pitch.zip");
    make_zip(
        &pitch,
        &[
            (
                "index.json",
                br#"{"title":"P","revision":"1","format":3,"sourceLanguage":"ja"}"#,
            ),
            (
                "term_meta_bank_1.json",
                r#"[["箸","pitch",{"reading":"はし","pitches":[{"position":1}]}]]"#.as_bytes(),
            ),
        ],
    );
    import_as(&root, &pitch, "pitch");
    let words = root.join("words.zip");
    make_zip(
        &words,
        &[
            ("index.json", br#"{"title":"W","revision":"1","format":3}"#),
            (
                "term_bank_1.json",
                r#"[["书","shu1","","",0,["book"],1,""]]"#.as_bytes(),
            ),
        ],
    );
    import_as(&root, &words, "words");
    save_manifest(&root, &["pitch", "words"]);
    assert!(!has_words_for(&root, Lang::Ja));
    assert!(has_words_for(&root, Lang::Zh));
    assert!(!has_words_for(&root, Lang::Ko));
}
