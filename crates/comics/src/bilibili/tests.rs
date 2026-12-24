//! The samples are what [`script`] sent from the real pages on 2026-12-23,
//! cut to a few comics.

use super::*;

fn sample(json: &str) -> Page {
    match message(json) {
        Some(Said::Page(page)) => *page,
        other => panic!("{other:?}"),
    }
}

fn listed(json: &str) -> List {
    match sample(json).shows {
        Shows::List(list) => list,
        other => panic!("{other:?}"),
    }
}

#[test]
fn home_and_ranking_come_from_their_data() {
    let page = sample(include_str!("samples/home.json"));
    assert_eq!(page.signed_in, Some(false));
    let Shows::Home {
        featured,
        popular,
        more,
    } = page.shows
    else {
        panic!("not the home page");
    };
    assert!(featured[0].wide.as_deref().unwrap().starts_with("https://"));
    assert!(!featured[0].summary.is_empty());
    let names: Vec<_> = popular.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Japan", "China", "Korea"]);
    let first = &popular[0].cards[0];
    assert_eq!(
        (first.id.as_str(), first.title.as_str()),
        ("26444", "名侦探柯南")
    );
    assert_eq!(first.note, "Ch. 1172");
    assert!(first.author.starts_with("青山刚昌"));
    assert_eq!(first.tags[0], "悬疑灵异");
    assert_eq!(more.len(), 5);
    assert!(more[4].cards[0].note.starts_with("Completed · "));

    let list = listed(include_str!("samples/ranking.json"));
    let lists = &list.choices[0];
    assert_eq!(lists.options.len(), 9);
    assert_eq!(lists.options[lists.chosen], ("0".into(), "Japan".into()));
    assert_eq!(list.cards.len(), 3);
}

#[test]
fn lists_are_read_by_what_a_card_must_have() {
    let list = listed(include_str!("samples/categories.json"));
    let names: Vec<_> = list.choices.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Genre", "From", "Status", "Price", "Order"]);
    let from = &list.choices[1];
    assert_eq!(from.options[from.chosen], ("日本".into(), "Japan".into()));
    let card = &list.cards[0];
    assert_eq!(
        (card.id.as_str(), card.title.as_str()),
        ("25717", "鬼灭之刃")
    );
    assert_eq!(card.note, "Completed · 208 chapters");
    assert!(card.cover.starts_with("https://i0.hdslb.com/") && !card.cover.contains('@'));

    let list = listed(include_str!("samples/search.json"));
    assert!(list.cards.len() >= 3 && list.choices.is_empty());
    let card = &list.cards[0];
    assert_eq!(card.title, "鲨猫");
    assert_eq!(card.author, "yogin幺了个菁");
    assert_eq!(card.note, "Ongoing");
    assert!(!card.cover.is_empty());

    let list = listed(include_str!("samples/updates.json"));
    let days = &list.choices[0];
    assert_eq!(days.options.len(), 7);
    assert_eq!(days.options[days.chosen].1, "Yesterday");
    assert!(!list.cards.is_empty());
    assert!(
        list.cards
            .iter()
            .all(|c| !c.note.is_empty() && !c.cover.is_empty())
    );

    // The real page's parts with made-up comics.
    let list = listed(include_str!("samples/shelf.json"));
    let order = &list.choices[0];
    assert_eq!(order.options[order.chosen].1, "Last updated");
    let notes: Vec<_> = list.cards.iter().map(|c| c.note.as_str()).collect();
    assert_eq!(
        notes,
        [
            "Not started · Ch. 471",
            "Ch. 2 of 85",
            "第1根 · latest 第68根",
            "Not started · 281 chapters",
            "Ch. 1 of 138"
        ]
    );

    let nothing = listed(include_str!("samples/search-nothing.json"));
    assert!(nothing.cards.is_empty());
}

#[test]
fn a_comic_has_its_chapters_and_their_locks() {
    let Shows::Comic(comic) = sample(include_str!("samples/comic.json")).shows else {
        panic!("not a comic");
    };
    assert_eq!(comic.card.title, "名侦探柯南");
    assert_eq!(comic.card.author, "青山刚昌，小学馆");
    assert_eq!(comic.card.note, "Ch. 1172");
    assert_eq!(comic.card.tags, ["悬疑灵异"]);
    assert_eq!(comic.schedule, "每周三0点更新");
    assert!(comic.card.summary.contains("工藤新一") && !comic.followed);
    assert!(comic.card.cover.contains("hdslb.com"));
    let first = &comic.chapters[0];
    assert_eq!((first.number.as_str(), first.locked), ("001", false));
    assert_eq!(first.name, "平成的福尔摩斯");
    assert!(comic.chapters.last().unwrap().locked);

    let gone = sample(include_str!("samples/gone.json")).shows;
    assert!(matches!(gone, Shows::Notice(Gate::Removed(_))), "{gone:?}");
}

/// Whatever the site renames, 夜读 must see that it no longer knows the page.
#[test]
fn a_changed_page_is_noticed() {
    let comic = include_str!("samples/comic.json");
    for part in ["manga-info", "manga-title"] {
        let shows = sample(&comic.replace(part, "x1")).shows;
        assert_eq!(shows, Shows::Nothing, "{part}");
    }
    // Without chapters it is a comic still; the screen offers the site's page.
    let Shows::Comic(bare) = sample(&comic.replace("list-item", "x1")).shows else {
        panic!("not a comic");
    };
    assert!(bare.chapters.is_empty());
    for (json, part) in [
        (include_str!("samples/home.json"), "ranking"),
        (include_str!("samples/ranking.json"), "rankInfo"),
        (include_str!("samples/ranking.json"), "comic_id"),
        (include_str!("samples/search-nothing.json"), "search-list"),
    ] {
        let mut changed = json.replace(part, "x1");
        changed = changed
            .replace("keyword-hinter", "x2")
            .replace("manga.bilibili.com/x1", "manga.bilibili.com/ranking");
        assert_eq!(sample(&changed).shows, Shows::Nothing, "{part}");
    }
    // Other names around a card change nothing.
    let search = include_str!("samples/search.json");
    let renamed = search
        .replace("manga-card-horizontal", "x1")
        .replace("data-item", "x2");
    assert_eq!(listed(&renamed).cards, listed(search).cards);
}

#[test]
fn a_chapter_says_where_it_is_or_why_not() {
    let read = |more: &str| {
        let json = format!(
            r#"{{"k":"read","url":"https://manga.bilibili.com/mc26444/306898?","comic":"名侦探柯南",
            "chapter":"第 201 话 然后又……","page":2,"pages":10,{more}}}"#
        );
        match message(&json) {
            Some(Said::Read(r)) => *r,
            other => panic!("{other:?}"),
        }
    };
    let r = read(r#""strip":true,"ready":true,"place":[3,0.25],"gate":null,"text":"""#);
    assert_eq!((r.gate(), r.at()), (None, (4, 0.25)));
    assert_eq!(r.number(), ("201".into(), "然后又……".into()));
    let gate = |gate: &str, text: &str| {
        read(&format!(r#""ready":false,"gate":"{gate}","text":"{text}""#)).gate()
    };
    assert_eq!(gate("sign_in", ""), Some(Gate::SignIn));
    assert_eq!(gate("locked", "x"), Some(Gate::Locked));
    let said = "抱歉，您所在的地区暂不支持观看";
    assert_eq!(gate("nothing", said), Some(Gate::Region(said.into())));
    assert!(matches!(
        gate("nothing", "该漫画已下架"),
        Some(Gate::Removed(_))
    ));
    let odd = gate("nothing", "加载失败").unwrap();
    assert!(odd.may_pass() && matches!(odd, Gate::Unknown(_)));
}

#[test]
fn messages_of_others_are_not_believed() {
    for json in [
        "",
        "{}",
        r#"{"k":"open","url":"https://example.org/mc1/2"}"#,
        r#"{"k":"open","url":"https://manga.bilibili.com/account-center"}"#,
        r#"{"k":"open","url":"javascript:alert(1)"}"#,
        r#"{"k":"read","url":"https://example.org/mc1/2"}"#,
        r#"{"k":"page","url":"https://manga.bilibili.com.example/"}"#,
    ] {
        assert_eq!(message(json), None, "{json}");
    }
}

#[test]
fn addresses_and_pictures() {
    let chapter = |c: &str, n: &str| {
        Some(Place::Chapter {
            comic: c.into(),
            chapter: n.into(),
        })
    };
    assert_eq!(
        place("https://manga.bilibili.com/mc1/2?from=x"),
        chapter("1", "2")
    );
    assert_eq!(
        place("https://manga.bilibili.com/m/mc1/2"),
        chapter("1", "2")
    );
    assert_eq!(place(&comic_url("77")), Some(Place::Comic("77".into())));
    assert_eq!(place(HOME), Some(Place::Other));
    assert_eq!(place("https://www.bilibili.com/mc1/2"), None);
    assert_eq!(
        search_url(" 猫 a"),
        format!("{HOME}search?keyword=%E7%8C%AB%20a")
    );
    let cover = "http://i0.hdslb.com/bfs/manga-static/a.jpg@200w.avif";
    assert_eq!(
        picture_url(cover, 300).as_deref(),
        Some("https://i0.hdslb.com/bfs/manga-static/a.jpg@320w.webp")
    );
    assert_eq!(picture_url("https://example.org/a.jpg", 300), None);
}

#[test]
fn chapters_know_what_was_read() {
    let chapter = |number: &str, name: &str| Chapter {
        number: number.into(),
        name: name.into(),
        locked: false,
    };
    let comic = Comic {
        chapters: vec![
            chapter("001", "a"),
            chapter("002", "b"),
            chapter("002", "c"),
            chapter("003", ""),
            chapter("004", ""),
        ],
        ..Comic::default()
    };
    let opened = |id: &str, number: &str, name: &str| SiteChapter {
        id: id.into(),
        number: number.into(),
        name: name.into(),
        page: 5,
        pages: 10,
        ..SiteChapter::default()
    };
    let now = BLOCKED * 3;
    let known = [
        SiteChapter {
            finished: true,
            ..opened("12", "002", "c")
        },
        SiteChapter {
            finished: true,
            ..opened("11", "001", "renamed")
        },
        SiteChapter {
            blocked: Some(now - 1),
            ..opened("13", "003", "")
        },
        SiteChapter {
            blocked: Some(now - BLOCKED - 1),
            ..opened("14", "004", "")
        },
    ];
    let rows = rows(&comic, &known, Some(4), now);
    let read: Vec<Read> = rows.iter().map(|r| r.read).collect();
    assert_eq!(
        read,
        [
            Read::Done,
            Read::Not,
            Read::Done,
            Read::Unavailable,
            Read::Partly(0.5)
        ]
    );
    assert_eq!(rows.iter().position(|r| r.new), Some(4));
    assert_eq!(go_on(&rows, Some(&known[0])), 3);
    assert_eq!(go_on(&rows, Some(&known[3])), 4);
    assert_eq!(go_on(&rows, None), 0);
}

#[test]
fn chapters_can_be_marked_before_they_are_opened() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("a.sqlite")).unwrap();
    let chapters = ["001", "002", "003", "004"].map(|number| Chapter {
        number: number.into(),
        name: "a".into(),
        locked: false,
    });
    let comic = Comic {
        chapters: chapters.to_vec(),
        ..Comic::default()
    };
    let now = || rows(&comic, &store.site_chapters(SITE, "7").unwrap(), None, 0);
    let done = || {
        now()
            .iter()
            .map(|r| r.read == Read::Done)
            .collect::<Vec<_>>()
    };
    for n in [0, 1] {
        mark(&store, "7", &now()[n], true).unwrap();
    }
    assert_eq!(done(), [true, true, false, false]);
    assert_eq!((now()[0].id.clone(), go_on(&now(), None)), (None, 2));

    // Opened later, it stays read until the mark is taken back.
    let place = SiteChapter {
        site: SITE.into(),
        comic: "7".into(),
        id: "71".into(),
        number: "001".into(),
        name: "a".into(),
        page: 2,
        pages: 9,
        opened: 5,
        ..SiteChapter::default()
    };
    store.read_site_chapter(&place).unwrap();
    assert!(done()[0] && now()[0].id.is_some());
    mark(&store, "7", &now()[0], false).unwrap();
    assert_eq!(done(), [false, true, false, false]);
    // What was marked is not offered again.
    mark(&store, "7", &now()[0], true).unwrap();
    let last = store.site_chapters(SITE, "7").unwrap();
    assert_eq!(go_on(&now(), last.first()), 2);
}

#[test]
fn what_the_script_is_told_is_quoted() {
    let odd = Do::Choose("a\"b".into(), "c\\".into()).script();
    assert!(odd.ends_with(r#"choose("a\"b","c\\")"#), "{odd}");
    let theme = Theme {
        desk: "red;}</style>".into(),
        text: "#12ab34".into(),
        ..Theme::default()
    };
    let script = script(Role::Hidden, Some(&theme));
    assert!(script.contains("ROLE = 'hidden'") && script.contains("#12ab34"));
    assert!(!script.contains("</style>") && !script.contains("@THEME@"));
}

fn list_page(url: &str, cards: usize) -> Page {
    Page {
        url: url.into(),
        signed_in: Some(false),
        shows: Shows::List(List {
            choices: Vec::new(),
            cards: vec![Card::default(); cards],
        }),
    }
}

#[test]
fn screens_are_kept_and_pressed_when_they_are_there() {
    let mut b = Browse::default();
    let load = |url: String| Some(Order::Load(url));
    assert_eq!(b.enter(0), load(HOME.into()));
    assert!(b.is_loading() && b.shows().is_none());
    assert_eq!(b.go(Screen::Categories, 1), load(categories_url()));
    // The home page comes too late.
    let home = sample(include_str!("samples/home.json"));
    b.said(home, 2);
    assert!(b.is_loading() && b.shows().is_none());
    let filtered = format!("{}?areas=2", categories_url());
    b.said(list_page(&filtered, 18), 3);
    assert!(!b.is_loading() && b.shows().is_some());
    let run = |o: Option<Order>| matches!(o, Some(Order::Run(_)));
    assert!(run(b.more(4)) && b.more(5).is_none(), "asked once");
    b.said(list_page(&filtered, 36), 6);
    assert!(run(b.more(7)));

    // A comic, and back: nothing is loaded again, but a filter needs its page.
    assert_eq!(b.go(Screen::Comic("7".into()), 8), load(comic_url("7")));
    assert_eq!(b.back(9), None);
    assert!(matches!(b.shows(), Some(Shows::List(l)) if l.cards.len() == 36));
    assert_eq!(b.press(Do::Filter(1, 2), 10), load(filtered.clone()));
    assert_eq!(b.press(Do::Filter(1, 2), 10), None, "it is on its way");
    let then = b.said(list_page(&filtered, 18), 11);
    assert_eq!(then, Some(Order::Run(Do::Filter(1, 2).script())));
    b.said(list_page(&filtered, 18), 12);
    assert!(b.enter(13).is_none() && b.enter(11 * 60 * 1000).is_some());
}

#[test]
fn the_last_lists_show_at_once_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let start = || Browse::new(dir.path().into());
    let comic = Screen::Comic("26444".into());
    let page = || Page {
        signed_in: Some(true),
        ..sample(include_str!("samples/comic.json"))
    };
    let mut b = start();
    b.enter(1);
    b.said(sample(include_str!("samples/home.json")), 2);
    b.go(comic.clone(), 3);
    b.said(page(), 4);
    b.go(Screen::Search("x".into()), 5);
    b.said(list_page(&search_url("x"), 3), 6);
    b.go(Screen::Shelf, 7);
    b.said(sample(include_str!("samples/shelf.json")), 8);

    // They are there before the site answers, which is asked all the same.
    let mut b = start();
    assert_eq!(b.enter(9), Some(Order::Load(HOME.into())));
    assert!(matches!(b.shows(), Some(Shows::Home { .. })) && b.is_loading());
    b.go(Screen::Search("x".into()), 9);
    assert!(b.shows().is_none(), "searches leave no trace");
    b.go(comic.clone(), 10);
    let shown = b.comic().unwrap().clone();

    // What is pressed waits, and is found again where it is now.
    assert_eq!(b.press(Do::Chapter(1), 11), None);
    let mut newer = page();
    let Shows::Comic(c) = &mut newer.shows else {
        panic!()
    };
    c.chapters.truncate(1);
    assert_eq!(b.said(newer.clone(), 12), None, "not there yet");
    let Shows::Comic(c) = &mut newer.shows else {
        panic!()
    };
    c.chapters = shown.chapters.clone();
    c.chapters.insert(0, Chapter::default());
    let run = Some(Order::Run(Do::Chapter(2).script()));
    assert_eq!(b.said(newer, 13), run, "one further down now");
    b.said(page(), 14);

    // Already followed: pressing it would ask to end that.
    let mut b = start();
    b.go(comic.clone(), 15);
    b.press(Do::Follow(true), 16);
    let mut followed = page();
    followed.signed_in = Some(true);
    if let Shows::Comic(c) = &mut followed.shows {
        c.followed = true;
    }
    assert_eq!(b.said(followed, 17), None);

    // Without an answer the older list stays, unless something was pressed.
    b.go(Screen::Shelf, 18);
    b.failed("No answer".into());
    assert!(b.is_behind() && b.problem().is_none() && b.shows().is_some());
    b.again(19);
    assert!(!b.is_behind());
    b.press(Do::Filter(0, 1), 20);
    b.failed("No answer".into());
    assert!(!b.is_behind() && b.problem().is_some());

    // Another account does not see any of it.
    b.account_changed(21);
    let mut b = start();
    b.enter(22);
    assert!(b.shows().is_none());
    b.go(comic, 23);
    assert!(b.shows().is_none());
}

#[test]
fn a_screen_says_why_it_is_empty() {
    let mut b = Browse::default();
    b.go(Screen::Shelf, 0);
    b.arrived(SIGN_IN);
    assert_eq!(
        (b.problem(), b.signed_in()),
        (Some(&Problem::SignIn), Some(false))
    );
    b.go(Screen::Updates, 0);
    assert_eq!(b.problem(), None);
    b.check(26_000);
    assert!(matches!(b.problem(), Some(Problem::NoAnswer(_))) && !b.is_loading());
    b.go(Screen::Comic("99999999".into()), 0);
    b.said(sample(include_str!("samples/gone.json")), 1);
    assert!(matches!(b.problem(), Some(Problem::Said(Gate::Removed(_)))));
    b.go(Screen::Comic("26444".into()), 0);
    let changed = include_str!("samples/comic.json").replace("manga-info", "x");
    b.said(sample(&changed), 1);
    assert_eq!(b.problem(), Some(&Problem::Changed));
    b.said(sample(include_str!("samples/comic.json")), 2);
    assert!(b.problem().is_none() && b.comic().is_some());
}

#[test]
fn a_chapter_goes_to_its_place_and_is_remembered() {
    let said = |chapter: u32, page: u32, more: &str| {
        let json = format!(
            r#"{{"k":"read","url":"https://manga.bilibili.com/mc7/{chapter}","comic":"T",
            "chapter":"第 00{chapter} 话 n","page":{page},"pages":10,{more}}}"#
        );
        match message(&json) {
            Some(Said::Read(r)) => *r,
            other => panic!("{other:?}"),
        }
    };
    let strip = |c, p| {
        said(
            c,
            p,
            &format!(r#""strip":true,"ready":true,"place":[{},0.5]"#, p - 1),
        )
    };
    let mut r = Reader::new("7", "", Some((4, 0.5)), false, 0);
    assert!(r.said(said(1, 0, r#""gate":"nothing""#), 1).run.is_empty());
    assert_eq!(r.progress(2), None);
    assert_eq!(r.said(strip(1, 1), 3).run, [Do::Go(4, 0.5).script()]);
    r.said(strip(1, 4), 4);
    let stored = r.progress(5).unwrap();
    assert_eq!(
        (stored.page, stored.part, stored.id.as_str()),
        (4, 0.5, "1")
    );
    assert_eq!(r.progress(6), None);
    r.said(
        said(
            1,
            10,
            r#""strip":true,"ready":true,"end":true,"place":[9,0.9]"#,
        ),
        7,
    );
    assert!(r.shows_end() && r.progress(8).unwrap().finished);
    // The next one begins at its beginning.
    assert!(r.said(strip(2, 1), 9).run.is_empty() && !r.shows_end());
    assert_eq!(r.progress(10).unwrap().number, "002");

    // Pages: the direction is asked for, and there is a card after the last.
    let pages = |p| said(3, p, r#""ready":true,"spread":true"#);
    let run = r.said(pages(9), 11).run;
    assert_eq!(run, [Do::AskSettings.script()]);
    assert!(r.step(1).is_some());
    r.said(pages(10), 12);
    assert!(r.at_end() && !r.shows_end());
    assert!(r.step(1).is_none() && r.shows_end());
    assert!(r.step(-1).is_some() && !r.shows_end());
}

#[test]
fn a_blank_chapter_is_loaded_once_more_before_it_says_so() {
    let said = |gate: &str, text: &str| {
        let json = format!(
            r#"{{"k":"read","url":"https://manga.bilibili.com/mc7/1","gate":"{gate}","text":"{text}"}}"#
        );
        match message(&json) {
            Some(Said::Read(r)) => *r,
            other => panic!("{other:?}"),
        }
    };
    let mut r = Reader::new("7", "", None, false, 0);
    r.said(said("nothing", ""), 0);
    assert!(!r.check(5000).reload && r.gate(5000).is_none());
    assert!(r.check(12_500).reload && r.gate(12_600).is_none());
    assert!(!r.check(25_000).reload);
    assert_eq!(r.gate(25_000), Some(Gate::Unknown(String::new())));

    // The page is empty for a moment between two chapters, however long the
    // first one was open.
    let mut r = Reader::new("7", "", None, false, 0);
    let mut open = said("", "");
    (open.ready, open.pages) = (true, 9);
    r.said(open, 1000);
    r.said(said("nothing", ""), 90_000);
    assert!(!r.check(90_100).reload && r.check(103_000).reload);

    // A lock is told as soon as it stays; a region lock needs no second try
    // and leaves its mark.
    let mut r = Reader::new("7", "", None, false, 0);
    r.said(said("locked", "请稍等"), 100);
    assert_eq!(r.gate(500), None);
    r.said(said("sign_in", ""), 600);
    assert_eq!((r.gate(700), r.gate(1600)), (None, Some(Gate::SignIn)));
    let mut r = Reader::new("7", "", None, false, 0);
    r.said(said("nothing", "您所在的地区无法观看"), 100);
    assert!(!r.check(12_500).reload);
    assert!(matches!(r.gate(12_500), Some(Gate::Region(_))));
    assert!(r.progress(12_500).unwrap().blocked.is_some());
    assert_eq!(r.progress(12_600), None);
}
