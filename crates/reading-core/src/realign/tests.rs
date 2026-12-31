use super::*;

/// Chapters of a made-up book: sentences that occur once each.
fn chapter(n: usize, sentences: usize) -> Vec<char> {
    let han = |i: usize| char::from_u32(0x4E00 + (i * 7919 % 12_000) as u32).unwrap();
    let mut out: Vec<char> = format!("第{n}章\0").chars().collect();
    for s in 0..sentences {
        for i in 0..14 {
            out.push(han(n * 100_003 + s * 211 + i * i * 17 + i))
        }
        out.extend(['。', '\0'])
    }
    out
}
fn counting(chars: Vec<char>) -> (Vec<char>, Vec<bool>) {
    let counted = chars.iter().map(|c| crate::chars::is_han(*c)).collect();
    (chars, counted)
}
fn text(chapters: &[Vec<char>]) -> Text {
    Text::new(
        chapters
            .iter()
            .map(|c| (counting(c.clone()), String::new())),
    )
}
fn between(old: &[Vec<char>], new: &[Vec<char>]) -> Realign {
    Realign::between(text(old), text(new), false)
}
fn book(n: usize) -> Vec<Vec<char>> {
    (1..=n).map(|n| chapter(n, 40)).collect()
}
/// Every tenth place of the old book that leads to the same character.
fn same_character(r: &Realign, old: &[Vec<char>], new: &[Vec<char>]) -> f64 {
    let (mut all, mut good) = (0, 0);
    for (spine, chars) in old.iter().enumerate() {
        for (at, c) in chars.iter().enumerate().step_by(10) {
            if letter(*c).is_none() {
                continue;
            }
            let m = r.place(spine as u32, at as u32);
            all += 1;
            good += usize::from(new[m.spine as usize].get(m.source as usize) == Some(c))
        }
    }
    good as f64 / all as f64
}

#[test]
fn the_same_text_stays_where_it_is() {
    let old = book(5);
    let r = between(&old, &old);
    assert_eq!(r.shared, 1.);
    assert_eq!(same_character(&r, &old, &old), 1.);
    let m = r.place(3, 0);
    assert_eq!((m.spine, m.source, m.found), (3, 0, Found::Same));
    // The end of a chapter stays in it, the end of the book stays the end.
    let len = old[2].len() as u32;
    assert_eq!(r.place(2, len).spine, 2);
    assert!(r.place(4, len).progress > 0.999);
    assert_eq!(r.place(99, 7).spine, 4);
    assert_eq!(r.same_chapter(4), Some(4));
    // In counted characters, as the desktop saves it.
    let m = r.counted_place(3, 200);
    let before = old[3][..m.source as usize].iter();
    let before = before.filter(|c| crate::chars::is_han(**c)).count();
    assert_eq!((m.spine, m.offset, before), (3, 200, 200));
    assert_eq!(r.counted_place(1, 0).source, 0);
}

#[test]
fn front_matter_merged_split_and_more_chapters() {
    let old = book(8);
    let mut new = vec!["版权信息\0".chars().collect::<Vec<_>>(), vec![]];
    new.push([old[0].clone(), old[1].clone()].concat());
    let (a, b) = old[2].split_at(300);
    new.extend([a.to_vec(), b.to_vec()]);
    new.extend(old[3..].iter().cloned());
    new.extend([chapter(20, 40), chapter(21, 40)]);
    let r = between(&old, &new);
    assert_eq!(r.shared, 1.);
    assert_eq!(same_character(&r, &old, &new), 1.);
    let m = r.place(1, 0);
    assert_eq!((m.spine, m.source as usize), (2, old[0].len()));
    assert_eq!(r.place(3, 0).spine, 5);
    assert_eq!((r.same_chapter(4), r.same_chapter(1)), (Some(6), None));
    // Read to the end, but there is more now.
    assert!(r.place(7, old[7].len() as u32).progress < 0.85);
    // An afterword is not much, two more chapters of a novel are.
    let long = |n| chapter(n, 200);
    let more = [old.clone(), vec![long(20), long(21)]].concat();
    assert!(between(&old, &old).same_end() && r.same_end());
    assert!(!between(&old, &more).same_end());
}

#[test]
fn damaged_chapters() {
    let good = book(6);
    let mut bad = good.clone();
    // Private characters for some, wrong ones for others, clauses left out.
    for n in [3, 4] {
        for (i, c) in bad[n].iter_mut().enumerate() {
            match i % 37 {
                3 | 20 => *c = '\u{E123}',
                11 => *c = '囧',
                _ => (),
            }
        }
        bad[n].drain(200..260);
    }
    let r = between(&bad, &good);
    assert!(r.shared > 0.85, "{}", r.shared);
    assert!(same_character(&r, &bad, &good) > 0.9);
    for (at, _) in bad[4].iter().enumerate() {
        let m = r.place(4, at as u32);
        let true_at = if at < 200 { at } else { at + 60 };
        assert!(
            m.spine == 4 && (m.source as usize).abs_diff(true_at) <= 62,
            "{at} {m:?}"
        );
    }
    // And a chapter with nothing left.
    bad[3] = "口".repeat(600).chars().collect();
    let r = between(&bad, &good);
    let m = r.place(3, 300);
    assert_eq!((m.spine, m.found), (3, Found::Rough));
}

#[test]
fn passages_keep_their_text() {
    let old = book(6);
    let mut new = book(6);
    new.insert(0, "序\0".chars().collect());
    // A supplementary character in front of it takes two units.
    new[4].insert(10, '𠀀');
    new[4].splice(50..50, "又加了一句话，".chars());
    let r = between(&old, &new);
    let passage: String = old[3][100..125].iter().collect();
    let m = r.passage(3, 100, 125, Some(&passage));
    let now: Vec<u16> = new[4].iter().collect::<String>().encode_utf16().collect();
    let now = String::from_utf16(&now[m.start as usize..m.end as usize]).unwrap();
    assert!(m.found && m.spine == 4);
    let only = |s: &str| s.chars().filter_map(letter).collect::<String>();
    assert_eq!(only(&now), only(&passage));
    // Saved without a range.
    let early = r.passage(3, 0, 0, Some(&passage));
    assert_eq!((early.spine, early.start, early.end), (4, m.start, m.end));
    // Gone: the nearest spot, still a range, and said so.
    new[4].drain(90..150);
    let r = between(&old, &new);
    let m = r.passage(3, 100, 125, Some(&passage));
    assert!(!m.found && m.spine == 4 && m.start.abs_diff(98) < 40 && m.end >= m.start);
    // Two notes on text that is gone, and none is lost.
    let same = r.passages([
        (3, 100, 100, None),
        (3, 101, 101, None),
        (3, 102, 102, None),
    ]);
    let spots: HashSet<_> = same.iter().map(|m| (m.spine, m.start)).collect();
    assert_eq!(spots.len(), 3);
    // A bookmark.
    let m = r.passage(2, 40, 40, None);
    assert!(m.found && m.spine == 3 && m.start == m.end && m.start == 40);
}

#[test]
fn scripts_and_punctuation_do_not_matter() {
    let old = vec![
        "我們說話，國家發展得很快。這個問題沒有人回答過！"
            .chars()
            .collect(),
    ];
    let new = vec![
        "　　我们说话,国家发展得很快……这个问题没有人回答过"
            .chars()
            .collect(),
    ];
    let r = between(&old, &new);
    assert_eq!(r.shared, 1.);
}

#[test]
fn another_book_and_books_without_text() {
    let old = book(4);
    let other: Vec<_> = (50..56).map(|n| chapter(n, 40)).collect();
    let r = between(&old, &other);
    assert!(r.shared < 0.05, "{}", r.shared);
    let m = r.place(2, 0);
    assert!(m.found == Found::Rough && (m.progress - 0.5).abs() < 0.05);
    for (a, b) in [
        (vec![], book(1)),
        (book(1), vec![]),
        (vec![vec![]; 3], vec![vec![]; 2]),
    ] {
        let r = between(&a, &b);
        r.place(1, 5);
        assert!(!r.passage(0, 3, 9, Some("没有")).found);
        assert_eq!(r.same_chapter(0), None);
    }
}

#[test]
fn a_title_leads_where_the_text_does_not() {
    let titled = |n: usize, name: &str| (counting(chapter(n, 40)), name.to_owned());
    let old = Text::new([titled(1, "一"), titled(2, "二"), titled(3, "三")]);
    let new = Text::new([
        titled(90, "序"),
        titled(91, "一"),
        titled(92, "二"),
        titled(93, "三"),
    ]);
    let r = Realign::between(old, new, false);
    assert_eq!(r.place(1, 0).spine, 2);
}
