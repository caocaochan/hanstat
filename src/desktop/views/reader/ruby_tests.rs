use super::{RubyRun, RubySpan, place_ruby, ruby_in_slice, ruby_size, split_ruby};

#[test]
fn ruby_follows_a_paragraph_split_across_pages() {
    let spans = vec![
        RubySpan {
            bytes: 3..9,
            text: "ab".into(),
            generated: false,
        },
        RubySpan {
            bytes: 12..15,
            text: "c".into(),
            generated: false,
        },
    ];
    // The page shows bytes 6..20: the first base is cut, the second kept.
    let got = ruby_in_slice(&spans, 6, 14);
    assert_eq!(got[0].bytes, 0..3);
    assert_eq!(got[1].bytes, 6..9);
    assert!(ruby_in_slice(&spans, 15, 5).is_empty());
}

#[test]
fn mono_ruby_sits_by_its_own_base_and_never_collides() {
    let run = |b0: f32, n: usize| RubyRun::kana(b0, b0 + 20.0, vec![10.0; n]);
    // 小柳奈 (20 px each) with こ / やなぎ / な: こ and な centred, やなぎ
    // centred on 柳 and just touching its neighbours.
    let got = place_ruby(&[run(0.0, 1), run(20.0, 3), run(40.0, 1)], 0.0, 200.0);
    assert_eq!(got, vec![vec![5.0], vec![15.0, 25.0, 35.0], vec![45.0]]);
    // A long reading next to another pushes it along instead of overlapping.
    let got = place_ruby(&[run(0.0, 3), run(20.0, 3)], 0.0, 200.0);
    assert_eq!(got, vec![vec![0.0, 10.0, 20.0], vec![30.0, 40.0, 50.0]]);
    // At the end of the room it is pushed back instead.
    let got = place_ruby(&[run(0.0, 1), run(20.0, 4)], 0.0, 40.0);
    assert_eq!(got[1], vec![0.0, 10.0, 20.0, 30.0]);
    // A short reading over a long base is spread 1:2:1.
    let wide = RubyRun::kana(0.0, 60.0, vec![10.0; 2]);
    assert_eq!(place_ruby(&[wide], 0.0, 100.0), vec![vec![10.0, 40.0]]);
}

#[test]
fn ruby_breaks_with_its_base_and_never_outgrows_the_gap() {
    assert_eq!(split_ruby("がらすど", &[30.0, 10.0]), ["がらす", "ど"]);
    assert_eq!(split_ruby("あ", &[10.0, 10.0]).concat(), "あ");
    assert_eq!(ruby_size(20.0, 16.0), Some(10.0));
    assert_eq!(ruby_size(20.0, 10.0), Some(8.0));
    assert_eq!(ruby_size(20.0, 6.0), None);
}

/// Japanese vertical columns follow the book: own indent, 字下げ on every
/// column, 地付き flush to the foot, headings, page breaks.
#[test]
fn japanese_vertical_columns_follow_the_book() {
    use super::{VERT_HEADING, WordHighlightMode, cached_vertical_columns};
    use crate::store::{ChapterBlock, ChapterView, ParaAlign, ParaLayout};
    use hanstat_reading_core::lang::Lang;
    let para = |i: usize| ChapterBlock::Paragraph {
        para_idx: i,
        uncounted: false,
        spoiler: false,
    };
    let ch = ChapterView {
        spine_idx: 0,
        spine_href: None,
        label: "一".into(),
        page_header: None,
        paragraphs: vec![
            "その日は雨。".into(),
            "引用の文がずっと続いていきます。".into(),
            "山田".into(),
        ],
        layout: vec![
            ParaLayout {
                indent_em: 1.0,
                own_indent: true,
                ..Default::default()
            },
            ParaLayout {
                start_em: 2.0,
                ..Default::default()
            },
            ParaLayout {
                align: ParaAlign::End,
                ..Default::default()
            },
        ],
        page_breaks: vec![3],
        has_indents: true,
        blocks: vec![
            ChapterBlock::Heading {
                text: "一".into(),
                uncounted: false,
                start_em: 0.0,
                align: ParaAlign::Start,
                pictures: Vec::new(),
            },
            para(0),
            para(1),
            para(2),
        ],
        char_count: 0,
        loaded: true,
        counted_to_source: Vec::new(),
        source_len: 0,
        original: None,
        ..Default::default()
    };
    let names = std::collections::HashSet::new();
    let cols = cached_vertical_columns(
        "test-vertical-layout",
        0,
        &ch,
        12,
        8,
        None,
        &names,
        WordHighlightMode::Off,
        Lang::Ja,
        true,
        super::VerticalTypo::default(),
    );
    let text = |c: &[super::VCellBase]| c.iter().map(|c| c.ch).collect::<String>();
    // Heading three cells down, then a blank column.
    assert_eq!(text(&cols[0]), "\u{3000}\u{3000}\u{3000}一");
    assert!(cols[0].iter().all(|c| c.para_idx == VERT_HEADING));
    assert!(cols[1].is_empty());
    assert_eq!(text(&cols[2]), "\u{3000}その日は雨。");
    // 字下げ: two cells down on every column (10 letters fit in 12 - 2),
    // the first justified to the foot.
    assert_eq!(text(&cols[3]), "引用の文がずっと続い");
    assert_eq!(cols[3][0].pos, 2.0);
    assert_eq!(text(&cols[4]), "ていきます。");
    assert_eq!(cols[4][0].pos, 2.0);
    // The page break: 地付き starts the next page (8 columns a page), flush to the foot.
    assert!(cols[5..8].iter().all(Vec::is_empty));
    assert_eq!(cols.len(), 9);
    // 地付き: flush to the foot of a 12-cell column.
    assert_eq!(text(&cols[8]), "山田");
    assert_eq!(cols[8][0].pos, 10.0);
}

/// A page of vertical text has no column of a paragraph alone, and a small picture
/// stands among the characters.
#[test]
fn vertical_pages_leave_no_column_alone_and_hold_pictures() {
    use super::{WordHighlightMode, cached_vertical_columns};
    use crate::store::{ChapterBlock, ChapterView, LinePicture, ParaLayout};
    use hanstat_reading_core::lang::Lang;
    let chapter = |texts: &[&str], layout: Vec<ParaLayout>| ChapterView {
        paragraphs: texts.iter().map(|t| (*t).to_owned()).collect(),
        layout,
        blocks: (0..texts.len())
            .map(|para_idx| ChapterBlock::Paragraph {
                para_idx,
                uncounted: false,
                spoiler: false,
            })
            .collect(),
        loaded: true,
        ..Default::default()
    };
    let names = std::collections::HashSet::new();
    let set = |name: &str, ch: &ChapterView, per_page: usize| {
        cached_vertical_columns(
            name,
            0,
            ch,
            10,
            per_page,
            None,
            &names,
            WordHighlightMode::Off,
            Lang::Zh,
            true,
            super::VerticalTypo::default(),
        )
    };
    let used = |cols: &[Vec<super::VCellBase>]| -> Vec<usize> {
        cols.chunks(5)
            .map(|page| page.iter().filter(|c| !c.is_empty()).count())
            .collect()
    };
    let long = |n: usize| "春江潮水连海平海上明月共潮生".repeat(n);
    // Four columns and then three, of which one would fit.
    let ch = chapter(&[&long(3)[..38 * 3], &long(3)[..25 * 3]], Vec::new());
    assert_eq!(used(&set("alone-first", &ch, 5)), [4, 3]);
    // Six columns: not five and one.
    let ch = chapter(&[&long(5)[..56 * 3]], Vec::new());
    assert_eq!(used(&set("alone-last", &ch, 5)), [4, 2]);

    let picture = LinePicture {
        at: 6,
        size: (1.0, 1.0),
        image: Box::default(),
    };
    let layout = vec![ParaLayout {
        pictures: vec![picture],
        ..Default::default()
    }];
    let cols = set("picture", &chapter(&["春江潮水"], layout), 5);
    let shown: Vec<bool> = cols[0].iter().map(|c| c.picture.is_some()).collect();
    let at = shown.iter().position(|p| *p).unwrap();
    assert_eq!((cols[0][at - 1].ch, cols[0][at + 1].ch), ('江', '潮'));
    assert!(cols[0][at + 1].pos >= cols[0][at].pos + 0.9);
}

/// JLREQ vertical setting: 。」 and 」「 take a cell and a half, columns
/// are filled by width and justified to the foot, short half-width
/// numbers and !? are set across in one cell.
#[test]
fn japanese_columns_compress_justify_and_combine() {
    use super::{ParaAlign, VCellBase, VerticalTypo, compose_columns, tcy_runs};
    let cells = |s: &str| -> Vec<VCellBase> {
        s.char_indices()
            .map(|(b, c)| VCellBase::new(0, Some(b), c, None))
            .collect()
    };
    let set = |s: &str, cap: f32, keep: &[std::ops::Range<usize>]| {
        compose_columns(
            &cells(s),
            cap,
            0.0,
            0.0,
            ParaAlign::Start,
            hanstat_reading_core::lang::Lang::Ja,
            VerticalTypo::default(),
            keep,
        )
    };
    let lens = |cols: &[Vec<VCellBase>]| cols.iter().map(Vec::len).collect::<Vec<_>>();
    let c = set("言った。」「本当", 20.0, &[]);
    let adv: Vec<f32> = c[0].iter().map(|c| c.adv).collect();
    assert_eq!(adv, [1.0, 1.0, 1.0, 0.5, 0.5, 1.0, 1.0, 1.0]);
    let c = set("「『本』」", 20.0, &[]);
    assert_eq!((c[0][1].adv, c[0][1].shift), (0.5, 0.5));
    assert_eq!(c[0][3].adv, 0.5);

    // 6.5 cells of room: the half 。 lets seven characters in.
    assert_eq!(lens(&set("あいう。」えお", 6.5, &[])), [7]);
    // Kinsoku: 。 never starts a column.
    assert_eq!(lens(&set("あいうえお。か", 5.0, &[])), [4, 3]);
    // A ruby base (かきく) moves to the next column whole.
    assert_eq!(
        lens(&set("あいうえかきくけ", 6.0, std::slice::from_ref(&(4..7)))),
        [4, 4]
    );
    // An opening bracket heading a turned column drops its blank half.
    let c = set("あいうえお「かきく」", 5.0, &[]);
    assert_eq!((c[1][0].ch, c[1][0].shift), ('「', 0.5));

    let t = "午後5時と12時、2024年に!?と!";
    let runs: Vec<&str> = tcy_runs(t, &[]).iter().map(|r| &t[r.clone()]).collect();
    assert_eq!(runs, ["12", "!?"]);
    let own = t.find('5').unwrap();
    let runs: Vec<&str> = tcy_runs(t, std::slice::from_ref(&(own..own + 1)))
        .iter()
        .map(|r| &t[r.clone()])
        .collect();
    assert_eq!(runs, ["5", "12", "!?"]);
}

/// Latin runs are set sideways at their own advances with a quarter cell
/// off the ideographs around them; one letter alone and short numbers
/// stay upright.
#[test]
fn latin_runs_set_sideways() {
    use super::{ParaAlign, VCellBase, VerticalTypo, compose_columns, upright_and_sideways};
    let para = "用Python写，A级12号";
    let raw: Vec<VCellBase> = para
        .char_indices()
        .map(|(b, c)| VCellBase::new(0, Some(b), c, None))
        .collect();
    let body = upright_and_sideways(raw, para, &[]);
    let side: String = body.iter().filter(|c| c.sideways).map(|c| c.ch).collect();
    assert_eq!(side, "Python");
    assert!(body.iter().any(|c| c.tcy.as_deref() == Some("12")));
    let cols = compose_columns(
        &body,
        40.0,
        0.0,
        0.0,
        ParaAlign::Start,
        hanstat_reading_core::lang::Lang::Zh,
        VerticalTypo::default(),
        &[],
    );
    let col = &cols[0];
    let p = col.iter().position(|c| c.ch == 'P').unwrap();
    // 用 takes a cell, then a quarter cell, then half-cell letters.
    assert!((col[p].pos - 1.25).abs() < 1e-4, "{}", col[p].pos);
    assert!((col[p].adv - 0.5).abs() < 1e-4);
    let n = col.iter().position(|c| c.ch == 'n').unwrap();
    assert!((col[n + 1].pos - (col[n].pos + 0.5 + 0.25)).abs() < 1e-4);
}

#[test]
fn japanese_columns_reach_the_foot() {
    use super::{WordHighlightMode, cached_vertical_columns};
    use crate::store::{ChapterBlock, ChapterView};
    use hanstat_reading_core::lang::Lang;
    let ch = ChapterView {
        spine_idx: 0,
        spine_href: None,
        label: "一".into(),
        page_header: None,
        // Kinsoku pulls the first column back to 9 cells of 10.
        paragraphs: vec!["あいうえおかきくけこ。さしすせそ".into()],
        layout: Vec::new(),
        page_breaks: Vec::new(),
        has_indents: true,
        blocks: vec![ChapterBlock::Paragraph {
            para_idx: 0,
            uncounted: false,
            spoiler: false,
        }],
        char_count: 0,
        loaded: true,
        counted_to_source: Vec::new(),
        source_len: 0,
        original: None,
        ..Default::default()
    };
    let names = std::collections::HashSet::new();
    let cols = cached_vertical_columns(
        "test-vertical-justify",
        0,
        &ch,
        10,
        8,
        None,
        &names,
        WordHighlightMode::Off,
        Lang::Ja,
        true,
        super::VerticalTypo::default(),
    );
    let first = &cols[0];
    let end = first.last().map(|c| c.pos + c.adv).unwrap();
    assert!((end - 10.0).abs() < 1e-3, "justified to the foot: {end}");
    // The last column is not justified.
    let last = cols.last().unwrap();
    assert_eq!(last.last().map(|c| c.pos + c.adv), Some(last.len() as f32));
}

/// JLREQ audit over the Japanese test books (plan §6.7), in Vert at three
/// column lengths: no column starts with a closing mark or ends with an
/// opening one, no ruby base splits, and the widest justification gap.
/// `cargo test --bin hanstat japanese_books_audit -- --ignored --nocapture`
#[test]
#[ignore]
fn japanese_books_audit() {
    use super::{VERT_HEADING, WordHighlightMode, cached_vertical_columns};
    use crate::typography::{NO_END, NO_START};
    let dir = std::path::Path::new(r"C:\Users\CaoCao\Downloads\Temp\JapaneseBooks");
    let names = std::collections::HashSet::new();
    let mut books = 0;
    for path in std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
    {
        let Some((mut open, ..)) = crate::store::load_open_book_blocking(
            &path,
            Some(&format!("audit-{books}")),
            None,
            false,
        )
        .ok() else {
            continue;
        };
        if !open.lang.is_ja() {
            continue;
        }
        books += 1;
        for col_chars in [14usize, 24, 40] {
            let (mut cols_n, mut bad_start, mut bad_end, mut split_ruby) = (0, 0, 0, 0);
            let mut widest = 0.0f32;
            for ci in 0..open.chapters.len() {
                open.ensure_chapter_loaded(ci);
                let ch = &open.chapters[ci];
                let cols = cached_vertical_columns(
                    &format!("audit-{books}-{col_chars}"),
                    ci,
                    ch,
                    col_chars,
                    10,
                    None,
                    &names,
                    WordHighlightMode::Off,
                    open.lang,
                    true,
                    super::VerticalTypo::default(),
                );
                let text_cols: Vec<_> = cols
                    .iter()
                    .filter(|c| c.iter().any(|x| x.byte_off.is_some()))
                    .collect();
                cols_n += text_cols.len();
                for w in text_cols.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let (Some(last), Some(first)) = (
                        a.iter().rev().find(|x| x.byte_off.is_some()),
                        b.iter().find(|x| x.byte_off.is_some()),
                    ) else {
                        continue;
                    };
                    // Only turned lines of one paragraph, and not inside a
                    // leader run longer than a column.
                    if last.para_idx != first.para_idx
                        || last.para_idx == VERT_HEADING
                        || (last.ch == first.ch && matches!(last.ch, '…' | '‥' | '―' | '—'))
                    {
                        continue;
                    }
                    if first.tcy.is_none() && NO_START.contains(first.ch) {
                        bad_start += 1;
                        let t =
                            |c: &Vec<super::VCellBase>| c.iter().map(|x| x.ch).collect::<String>();
                        eprintln!("  bad start: {} | {}", t(a), t(b));
                    }
                    if last.tcy.is_none() && NO_END.contains(last.ch) {
                        let t =
                            |c: &Vec<super::VCellBase>| c.iter().map(|x| x.ch).collect::<String>();
                        eprintln!("  bad end: {} | {}", t(a), t(b));
                    }
                    if last.tcy.is_none() && NO_END.contains(last.ch) {
                        bad_end += 1;
                    }
                    let cut = first.byte_off.unwrap();
                    let lay = ch.layout_of(first.para_idx);
                    let cap = col_chars as f32 - lay.start_em.round() - lay.end_em.round();
                    let para = &ch.paragraphs[first.para_idx];
                    // Bases longer than half a column may split.
                    if lay.ruby.iter().any(|r| {
                        r.bytes.start < cut
                            && cut < r.bytes.end
                            && para[r.bytes.start..r.bytes.end].chars().count() as f32 <= cap / 2.0
                    }) {
                        split_ruby += 1;
                    }
                }
                for c in cols.iter() {
                    for w in c.windows(2) {
                        if w[0].para_idx == w[1].para_idx {
                            widest = widest.max(w[1].pos - w[0].pos - w[0].adv);
                        }
                    }
                }
            }
            eprintln!(
                "{} @{col_chars}: {cols_n} columns, bad starts {bad_start}, bad ends {bad_end}, split ruby {split_ruby}, widest gap {widest:.3} em",
                path.file_name().unwrap().to_string_lossy()
            );
            assert_eq!((bad_start, bad_end, split_ruby), (0, 0, 0));
        }
    }
    assert!(books > 0);
}

#[test]
fn vertical_highlight_rects_merge_whole_word_per_column() {
    use super::{VCellBase, VerticalPageElement};
    use gpui::{Bounds, point, px, size};

    let make_col = |chars: &[(usize, char)]| -> Vec<VCellBase> {
        chars
            .iter()
            .enumerate()
            .map(|(i, &(byte_off, ch))| {
                let mut c = VCellBase::new(0, Some(byte_off), ch, None);
                c.pos = i as f32;
                c.adv = 1.0;
                c
            })
            .collect()
    };

    // 「昨日」 across column 0 ("「昨日"), plus wrapped word across col 0 -> col 1.
    let cols = vec![
        make_col(&[(0, '「'), (3, '昨'), (6, '日'), (9, '彼')]),
        make_col(&[(12, 'が'), (15, '来')]),
    ];
    let bounds = Bounds::new(point(px(100.0), px(60.0)), size(px(800.0), px(600.0)));
    let fs = 24.0;
    let lh = 1.7;
    let ms = 1.0;
    let (_cell_w, cell_h, row_step, _col_gap) = VerticalPageElement::cell_metrics(fs, lh);

    // Whole word "昨日" (bytes 3..9) in one column merges into ONE rect bridging the row gap.
    let rects = VerticalPageElement::highlight_rects(
        &cols,
        &(0..2),
        bounds,
        fs,
        lh,
        ms,
        0,
        std::slice::from_ref(&(3..9)),
    );
    assert_eq!(rects.len(), 1);
    let expected_h = row_step + cell_h;
    assert!((f32::from(rects[0].size.height) - expected_h).abs() < 0.01);

    // Word wrapping across col 0 ("彼", 9..12) and col 1 ("が", 12..15) yields 2 rects
    // in reading order (col 0 right of col 1).
    let wrapped = VerticalPageElement::highlight_rects(
        &cols,
        &(0..2),
        bounds,
        fs,
        lh,
        ms,
        0,
        std::slice::from_ref(&(9..15)),
    );
    assert_eq!(wrapped.len(), 2);
    assert!(wrapped[0].origin.x > wrapped[1].origin.x);

    // Disjoint separable-verb ranges stay distinct rectangles.
    let split =
        VerticalPageElement::highlight_rects(&cols, &(0..2), bounds, fs, lh, ms, 0, &[3..6, 9..12]);
    assert_eq!(split.len(), 2);
    assert!(split[0].bottom() < split[1].origin.y);
}

#[test]
fn popup_placement_never_overlaps_word_in_vertical_or_horizontal() {
    use super::place_lookup_popup;
    use gpui::{Bounds, point, px, size};

    let gap = 8.0;
    let margin = 12.0;
    let top_clear = 50.0;
    let vp = size(px(1200.0), px(800.0));

    // Vertical: word on left half -> opens to the right, clearing word_right + gap.
    let v_left = Bounds::new(point(px(260.0), px(120.0)), size(px(38.0), px(64.0)));
    let p = place_lookup_popup(
        v_left,
        v_left.origin,
        true,
        vp,
        400.0,
        340.0,
        top_clear,
        margin,
        gap,
    );
    assert!(p.left >= f32::from(v_left.right()) + gap - 0.01);
    assert!(p.left + p.width <= f32::from(vp.width) - margin + 0.01);

    // Vertical: word near right edge (start of vertical-rl page) -> opens to the left,
    // clearing word_left - gap.
    let v_right = Bounds::new(point(px(1080.0), px(120.0)), size(px(38.0), px(64.0)));
    let p = place_lookup_popup(
        v_right,
        v_right.origin,
        true,
        vp,
        400.0,
        340.0,
        top_clear,
        margin,
        gap,
    );
    assert!(p.left + p.width <= f32::from(v_right.origin.x) - gap + 0.01);
    assert!(p.left >= margin - 0.01);

    // Vertical: narrow window where neither side fits 400px -> shrinks width, still zero overlap.
    let narrow_vp = size(px(620.0), px(700.0));
    let v_mid = Bounds::new(point(px(290.0), px(120.0)), size(px(38.0), px(64.0)));
    let p = place_lookup_popup(
        v_mid,
        v_mid.origin,
        true,
        narrow_vp,
        400.0,
        340.0,
        top_clear,
        margin,
        gap,
    );
    if p.left < f32::from(v_mid.origin.x) {
        assert!(p.left + p.width <= f32::from(v_mid.origin.x) - gap + 0.01);
    } else {
        assert!(p.left >= f32::from(v_mid.right()) + gap - 0.01);
    }

    // Horizontal: word near top -> opens below, clearing word_bottom + gap.
    let h_top = Bounds::new(point(px(300.0), px(140.0)), size(px(72.0), px(28.0)));
    let p = place_lookup_popup(
        h_top,
        h_top.origin,
        false,
        vp,
        400.0,
        340.0,
        top_clear,
        margin,
        gap,
    );
    assert!(!p.placed_above);
    assert!(p.top >= f32::from(h_top.bottom()) + gap - 0.01);
    assert!(p.top + p.max_height <= f32::from(vp.height) - margin + 0.01);

    // Horizontal: word near bottom -> opens above, clearing word_top - gap.
    let h_bot = Bounds::new(point(px(300.0), px(680.0)), size(px(72.0), px(28.0)));
    let p = place_lookup_popup(
        h_bot,
        h_bot.origin,
        false,
        vp,
        400.0,
        340.0,
        top_clear,
        margin,
        gap,
    );
    assert!(p.placed_above);
    assert!(p.top + p.max_height <= f32::from(h_bot.origin.y) - gap + 0.01);
    assert!(p.top >= top_clear - 0.01);

    // Horizontal: short window, word in middle -> shrinks height, never covers word.
    let short_vp = size(px(900.0), px(420.0));
    let h_mid = Bounds::new(point(px(200.0), px(220.0)), size(px(72.0), px(28.0)));
    let p = place_lookup_popup(
        h_mid,
        h_mid.origin,
        false,
        short_vp,
        400.0,
        340.0,
        top_clear,
        margin,
        gap,
    );
    if p.placed_above {
        assert!(p.top + p.max_height <= f32::from(h_mid.origin.y) - gap + 0.01);
    } else {
        assert!(p.top >= f32::from(h_mid.bottom()) + gap - 0.01);
    }
}

#[test]
fn a_popup_edge_follows_the_pointer_and_the_others_stay() {
    use super::{PopupPlacement, drag_popup};
    use crate::app::{PopupEdges, PopupResizeDrag};
    use gpui::{Bounds, point, px, size};

    let viewport = size(px(1200.0), px(800.0));
    // A short entry above its word: 150 of the 340 it may have.
    let start = PopupPlacement {
        left: 300.0,
        top: 200.0,
        width: 400.0,
        max_height: 340.0,
        placed_above: true,
    };
    let shown = Bounds::new(point(px(300.0), px(390.0)), size(px(400.0), px(150.0)));
    let drag = |edges, x, y| {
        let drag = PopupResizeDrag {
            start_mouse: point(px(0.0), px(0.0)),
            edges,
            start_size: [400.0, 340.0],
            start,
            shown,
        };
        drag_popup(&drag, point(px(x), px(y)), viewport, 50.0)
    };
    let none = PopupEdges::default();

    let right = PopupEdges {
        right: true,
        ..none
    };
    let (p, kept) = drag(right, -60.0, 30.0);
    assert_eq!((p.left, p.width, kept), (300.0, 340.0, [340.0, 340.0]));
    assert_eq!((p.top, p.max_height), (start.top, start.max_height));
    // Not out of the window.
    assert_eq!(drag(right, 900.0, 0.0).0.width, 888.0);

    let left = PopupEdges { left: true, ..none };
    let (p, _) = drag(left, -50.0, 0.0);
    assert_eq!((p.left, p.width), (250.0, 450.0));

    // The top goes up from the height entries may have, the bottom stays.
    let top = PopupEdges { top: true, ..none };
    let (p, kept) = drag(top, 0.0, -40.0);
    assert_eq!((p.top + p.max_height, p.max_height), (540.0, 380.0));
    assert!(p.placed_above && kept == [400.0, 380.0]);

    // The bottom is dragged from where it is seen, and the top stays.
    let bottom = PopupEdges {
        bottom: true,
        ..none
    };
    let (p, kept) = drag(bottom, 0.0, 60.0);
    assert_eq!((p.top, p.max_height, p.placed_above), (390.0, 398.0, false));
    assert_eq!(kept, [400.0, 398.0]);
}

#[test]
fn vertical_tts_sentence_and_para_rects_merge_contiguous_cells() {
    use super::{VCellBase, VerticalPageElement};
    // Synthetic vertical column: 2-em indent (byte_off: None), then two sentences in para 0.
    let text = "第一句。第二句。";
    let mut col: Vec<VCellBase> = vec![
        VCellBase::new(0, None, '\u{3000}', None),
        VCellBase::new(0, None, '\u{3000}', None),
    ];
    for (boff, ch) in text.char_indices() {
        col.push(VCellBase::new(0, Some(boff), ch, None));
    }
    for (i, c) in col.iter_mut().enumerate() {
        c.pos = i as f32;
    }
    let (cell_w, cell_h, row_step, _) = VerticalPageElement::cell_metrics(20.0, 1.8);
    let second_start = "第一句。".len();
    let second_end = text.len();

    let mut sent_rects = Vec::new();
    VerticalPageElement::column_range_rects(
        &col,
        100.0,
        20.0,
        cell_w,
        cell_h,
        row_step,
        0,
        &(second_start..second_end),
        &mut sent_rects,
    );
    assert_eq!(sent_rects.len(), 1);
    // Starts at cell index 6 (2 indent + 4 chars of first sentence), spans 4 cells.
    assert!((f32::from(sent_rects[0].origin.y) - (20.0 + 6.0 * row_step)).abs() < 0.01);
    assert!(f32::from(sent_rects[0].size.height) > 3.0 * row_step);

    // Fallback whole-paragraph highlight skips the 2 synthetic indent cells and merges all 8 text cells.
    let mut para_rects = Vec::new();
    VerticalPageElement::column_para_rects(
        &col,
        100.0,
        20.0,
        cell_w,
        cell_h,
        row_step,
        0,
        &mut para_rects,
    );
    assert_eq!(para_rects.len(), 1);
    assert!((f32::from(para_rects[0].origin.y) - (20.0 + 2.0 * row_step)).abs() < 0.01);
    assert!(f32::from(para_rects[0].size.height) > 7.0 * row_step);
}

#[test]
fn horizontal_spoiler_blobs_track_exact_word_bounds_and_ascenders() {
    use super::spoiler_horizontal_blobs;
    let line = "a play High";
    let fs = 16.0f32;
    let char_w = 8.0f32;
    let baseline = 40.0f32;
    let blobs = spoiler_horizontal_blobs(
        line,
        |idx| line[..idx].chars().count() as f32 * char_w,
        10.0,
        400.0,
        baseline,
        fs,
    );
    // Three short words ("a", "play", "High") -> three word-aligned blobs.
    assert_eq!(blobs.len(), 3);
    let pad_x = fs * 0.45;
    let pad_y = fs * 0.42;
    // "a" starts at x = 10.0 and ends at x = 18.0 (before pad_x).
    assert!((f32::from(blobs[0].rect.origin.x) - (10.0 - pad_x)).abs() < 0.01);
    assert!((f32::from(blobs[0].rect.right()) - (18.0 + pad_x)).abs() < 0.01);
    // "play" has both ascender ('l') and descender ('p','y'), so it is taller than "a".
    assert!(f32::from(blobs[1].rect.size.height) > f32::from(blobs[0].rect.size.height));
    // "High" starts at index 7 (x = 10 + 56 = 66) and ends at 11 (x = 10 + 88 = 98).
    assert!((f32::from(blobs[2].rect.origin.x) - (66.0 - pad_x)).abs() < 0.01);
    assert!((f32::from(blobs[2].rect.right()) - (98.0 + pad_x)).abs() < 0.01);
    // Top of "High" (tall) sits above top of "a" (x-height only).
    assert!(
        f32::from(blobs[2].rect.origin.y) < f32::from(blobs[0].rect.origin.y) - 0.1 * fs + 0.01
    );
    // Bottom of "a" (no descender) sits at baseline + 0.02*fs + pad_y.
    assert!((f32::from(blobs[0].rect.bottom()) - (baseline + 0.02 * fs + pad_y)).abs() < 0.01);
}

#[test]
fn vertical_columns_mark_blur_and_hit_test_duchinese_spoilers() {
    use super::{
        VerticalPageElement, VerticalTypo, WordHighlightMode, cached_vertical_columns,
        spoiler_vertical_blobs,
    };
    use crate::store::{ChapterBlock, ChapterView};
    use std::collections::HashSet;

    let ch = ChapterView {
        spine_idx: 0,
        spine_href: None,
        label: "Test".into(),
        page_header: None,
        paragraphs: vec![
            "几个孩子在树下玩儿。".into(),
            "Several children were playing under a tree.".into(),
        ],
        blocks: vec![
            ChapterBlock::Paragraph {
                para_idx: 0,
                uncounted: false,
                spoiler: false,
            },
            ChapterBlock::Paragraph {
                para_idx: 1,
                uncounted: true,
                spoiler: true,
            },
        ],
        page_breaks: Vec::new(),
        char_count: 10,
        loaded: true,
        counted_to_source: Vec::new(),
        source_len: 0,
        original: None,
        layout: Vec::new(),
        has_indents: false,
        ..Default::default()
    };
    let cols = cached_vertical_columns(
        "test-vertical-spoiler",
        0,
        &ch,
        18,
        8,
        None,
        &HashSet::new(),
        WordHighlightMode::Off,
        hanstat_reading_core::lang::Lang::Zh,
        true,
        VerticalTypo::default(),
    );
    let chinese_cols: Vec<_> = cols
        .iter()
        .filter(|c| c.iter().any(|cell| cell.para_idx == 0))
        .collect();
    let spoiler_cols: Vec<_> = cols
        .iter()
        .filter(|c| c.iter().any(|cell| cell.para_idx == 1))
        .collect();
    assert!(!chinese_cols.is_empty());
    assert!(!spoiler_cols.is_empty());
    assert!(
        chinese_cols
            .iter()
            .all(|c| c.iter().all(|cell| !cell.spoiler))
    );
    assert!(
        spoiler_cols
            .iter()
            .all(|c| c.iter().all(|cell| cell.spoiler))
    );

    let fs = 20.0f32;
    let lh = 1.8f32;
    let (cell_w, cell_h, row_step, col_gap) = VerticalPageElement::cell_metrics(fs, lh);
    let hidden = HashSet::new();
    let chinese_blobs = spoiler_vertical_blobs(
        chinese_cols[0],
        200.0,
        20.0,
        cell_w,
        cell_h,
        row_step,
        fs,
        &hidden,
    );
    assert!(chinese_blobs.is_empty(), "Chinese text must not be blurred");

    let spoiler_blobs = spoiler_vertical_blobs(
        spoiler_cols[0],
        160.0,
        20.0,
        cell_w,
        cell_h,
        row_step,
        fs,
        &hidden,
    );
    assert!(
        !spoiler_blobs.is_empty(),
        "Unrevealed vertical spoiler must produce Gaussian blur blobs"
    );
    for b in &spoiler_blobs {
        assert!(f32::from(b.rect.size.width) > 0.0 && f32::from(b.rect.size.height) > 0.0);
    }

    let mut revealed = HashSet::new();
    revealed.insert(1usize);
    let after_reveal = spoiler_vertical_blobs(
        spoiler_cols[0],
        160.0,
        20.0,
        cell_w,
        cell_h,
        row_step,
        fs,
        &revealed,
    );
    assert!(
        after_reveal.is_empty(),
        "Revealed vertical spoiler must not produce blur blobs"
    );

    // Hit-testing clicks on the Chinese column returns None; clicking on the spoiler column returns Some(1).
    let bounds = gpui::Bounds::new(
        gpui::point(gpui::px(0.0), gpui::px(0.0)),
        gpui::size(gpui::px(600.0), gpui::px(600.0)),
    );
    let (pad_x, pad_y) = VerticalPageElement::pads(1.0);
    let right_edge = 600.0 - pad_x;
    let top_edge = pad_y;
    let first_spoiler_ci = cols
        .iter()
        .position(|c| c.iter().any(|cell| cell.spoiler))
        .unwrap();
    let zh_x = right_edge - cell_w * 0.5;
    assert_eq!(
        VerticalPageElement::hit_test_spoiler_para(
            &cols,
            &(0..cols.len()),
            bounds,
            gpui::point(gpui::px(zh_x), gpui::px(top_edge + 3.0 * row_step)),
            fs,
            lh,
            1.0,
        ),
        None
    );
    let sp_x = right_edge - (first_spoiler_ci as f32) * (cell_w + col_gap) - cell_w * 0.5;
    assert_eq!(
        VerticalPageElement::hit_test_spoiler_para(
            &cols,
            &(0..cols.len()),
            bounds,
            gpui::point(gpui::px(sp_x), gpui::px(top_edge + row_step)),
            fs,
            lh,
            1.0,
        ),
        Some(1)
    );
}

#[test]
fn vertical_no_paragraph_indent_removes_positive_indent_only() {
    use super::{WordHighlightMode, cached_vertical_columns};
    use crate::store::{ChapterBlock, ChapterView, ParaLayout};
    use hanstat_reading_core::lang::Lang;
    let para = |i: usize| ChapterBlock::Paragraph {
        para_idx: i,
        uncounted: false,
        spoiler: false,
    };
    let ch = ChapterView {
        spine_idx: 0,
        spine_href: None,
        label: "一".into(),
        page_header: None,
        paragraphs: vec!["その日は雨。".into(), "次の段落。".into()],
        layout: vec![
            ParaLayout {
                indent_em: 1.0,
                own_indent: true,
                ..Default::default()
            },
            ParaLayout {
                start_em: 2.0,
                indent_em: -1.0,
                own_indent: true,
                ..Default::default()
            },
        ],
        has_indents: true,
        blocks: vec![para(0), para(1)],
        loaded: true,
        ..Default::default()
    };
    let names = std::collections::HashSet::new();
    let cols_default = cached_vertical_columns(
        "test-vertical-no-indent-off",
        0,
        &ch,
        12,
        8,
        None,
        &names,
        WordHighlightMode::Off,
        Lang::Ja,
        true,
        super::VerticalTypo::default(),
    );
    let cols_no_indent = cached_vertical_columns(
        "test-vertical-no-indent-on",
        0,
        &ch,
        12,
        8,
        None,
        &names,
        WordHighlightMode::Off,
        Lang::Ja,
        true,
        super::VerticalTypo {
            no_paragraph_indent: true,
            ..super::VerticalTypo::default()
        },
    );
    let text = |c: &[super::VCellBase]| c.iter().map(|c| c.ch).collect::<String>();
    // Default keeps the 1-em first-line indent.
    assert_eq!(text(&cols_default[0]), "\u{3000}その日は雨。");
    // Removing paragraph indent strips positive first-line indent.
    assert_eq!(text(&cols_no_indent[0]), "その日は雨。");
    // Negative hanging indent (outdent from start_em = 2.0 -> pos 1.0) is preserved.
    assert_eq!(cols_no_indent[1][0].pos, cols_default[1][0].pos);
}
