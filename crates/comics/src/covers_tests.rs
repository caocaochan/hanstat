use super::*;
use crate::book::tests::zip;
use crate::picture::tests::png;
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};

fn painted(w: u32, h: u32, of: impl Fn(u32, u32) -> [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let [r, g, b] = of(x, y);
        Rgba([r, g, b, 255])
    })
}

#[test]
fn a_view_stays_inside_and_comes_back_from_its_frame() {
    for (w, h) in [(400, 600), (1000, 600), (300, 900), (1, 5000), (5000, 1)] {
        for zoom in [0.5, 1.0, 2.5, 9.0] {
            for (x, y) in [(0.0, 0.0), (0.5, 0.4), (1.0, 1.0), (-3.0, 7.0)] {
                let view = View { zoom, x, y }.within(w, h);
                let frame = view.frame(w, h);
                assert!(frame.is_valid(), "{w} {h} {frame:?}");
                let shape = f32::from(frame.w) * w as f32 / (f32::from(frame.h) * h as f32);
                if w.min(h) > 100 {
                    assert!((shape - SHAPE).abs() < 0.01, "{w} {h} {frame:?}");
                    let again = View::of(frame, w, h);
                    assert!((again.zoom - view.zoom).abs() < 0.01);
                    assert!((again.x - view.x).abs() + (again.y - view.y).abs() < 0.01);
                }
            }
        }
    }
    // The front of a jacket, the top of a strip, the middle of a square.
    let start = |w, h, rtl| View::start(w, h, rtl).frame(w, h);
    assert_eq!(
        start(1500, 1000, false).x + start(1500, 1000, false).w,
        10_000
    );
    assert_eq!(start(1500, 1000, true).x, 0);
    assert_eq!(start(800, 9000, false).y, 0);
    let square = start(900, 900, false);
    assert!((i32::from(square.x) * 2 + i32::from(square.w) - 10_000).abs() < 2);
    assert_eq!(start(400, 600, false), Frame::ALL);
    assert!(is_cover_shaped(400, 590) && !is_cover_shaped(600, 600));
}

#[test]
fn covers_are_cut_or_shown_whole() {
    let red = [200, 0, 0];
    let jacket = painted(1500, 1000, |x, _| if x < 750 { [0, 0, 200] } else { red });
    let frame = View::start(1500, 1000, false).frame(1500, 1000);
    let made = render(&jacket, frame, false, true);
    assert_eq!(made.dimensions(), MADE);
    assert_eq!(made.get_pixel(0, 300).0[..3], red);
    // Not enlarged, and in the shape of a cover.
    let made = render(&painted(90, 90, |_, _| red), Frame::ALL, true, true);
    assert_eq!(made.dimensions(), (90, 135));
    let square = painted(900, 900, |x, y| {
        let inside = (100..800).contains(&x) && (100..800).contains(&y);
        if inside { red } else { [10, 20, 30] }
    });
    let made = render(&square, Frame::ALL, true, true);
    assert_eq!(made.dimensions(), MADE);
    assert_eq!(made.get_pixel(5, 5).0, [10, 20, 30, 255]);
    assert_eq!(made.get_pixel(240, 360).0[..3], red);
    let tall = render(&painted(100, 900, |_, _| red), Frame::ALL, true, true);
    assert_eq!(tall.dimensions(), MADE);
    // Damaged and strange pictures.
    assert!(read_picture(b"nothing").is_err());
    let kept = read_picture(&png(4000, 50)).unwrap();
    assert_eq!(kept.width(), 1600);
    let strip = read_picture(&png(800, 9000)).unwrap();
    assert_eq!(strip.width(), MADE.0);
    render(
        &painted(1, 1, |_, _| red),
        Frame {
            x: 9999,
            y: 9999,
            w: 1,
            h: 1,
        },
        false,
        false,
    );
}

#[test]
fn a_book_keeps_its_chosen_cover() {
    let dir = tempfile::tempdir().unwrap();
    let covers = Covers::new(dir.path());
    let pictures = covers.pictures();
    assert_eq!((covers.wanted("a"), covers.due()), (Wanted::Own, vec![]));
    let image = read_picture(&png(300, 300)).unwrap();
    let name = pictures.keep(&image).unwrap();
    let mark = CoverMark {
        picture: Some(name.clone()),
        whole: true,
        ..CoverMark::original(7)
    };
    let mark = covers.choose("a", mark).unwrap();
    let wanted = Wanted::Picture(mark.clone());
    assert_eq!(covers.due(), [("a".to_owned(), wanted.clone())]);
    assert!(covers.chosen("a").unwrap().is_some());
    covers.made("a", &wanted).unwrap();
    assert!(covers.due().is_empty());

    // Another device: older, then newer without its picture.
    assert_eq!(covers.merge("a", &CoverMark::title_card(6)), Ok(false));
    let other = CoverMark {
        picture: Some("ab".repeat(32)),
        ..CoverMark::original(9)
    };
    assert_eq!(covers.merge("a", &other), Ok(true));
    assert_eq!(covers.due(), [("a".to_owned(), Wanted::Own)]);
    assert!(pictures.put(&"ab".repeat(32), b"wrong").is_err());
    // A choice here counts although the clock is behind.
    let card = covers.choose("a", CoverMark::title_card(1)).unwrap();
    assert!(card.at > 9);
    assert_eq!(covers.chosen("a"), Some(None));
    covers.made("a", &Wanted::Card).unwrap();

    // A new edition takes the choice along and is made again.
    covers.rekey("a", "b").unwrap();
    assert_eq!(covers.mark("a"), None);
    assert_eq!(covers.due(), [("b".to_owned(), Wanted::Card)]);
    covers.made("b", &Wanted::Card).unwrap();
    covers.choose("b", CoverMark::original(1)).unwrap();
    assert_eq!(covers.due(), [("b".to_owned(), Wanted::Own)]);
    covers.made("b", &Wanted::Own).unwrap();
    assert!(covers.due().is_empty() && covers.mark("b").unwrap().is_original());

    // A backup replaces what was chosen since.
    covers.choose("c", CoverMark::title_card(1)).unwrap();
    covers.made("c", &Wanted::Card).unwrap();
    covers
        .replace([("b".to_owned(), mark.clone())].into())
        .unwrap();
    let due = covers.due();
    assert!(due.contains(&("c".to_owned(), Wanted::Own)) && due.len() == 2);
    covers.forget("b").unwrap();
    assert_eq!(covers.mark("b"), None);

    // New pictures stay for a day, used ones for good.
    let old = std::time::SystemTime::now() - Duration::from_secs(48 * 3600);
    pictures.clean(&HashSet::new());
    assert!(pictures.has(&name));
    let file = std::fs::File::options()
        .write(true)
        .open(pictures.path(&name))
        .unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    pictures.clean(&HashSet::from([name.clone()]));
    assert_eq!(pictures.names(), std::slice::from_ref(&name));
    pictures.clean(&HashSet::new());
    assert!(!pictures.has(&name));

    std::fs::write(covers.file(), "{").unwrap();
    assert!(covers.marks().is_empty() && dir.path().join("covers/marks.json.unreadable").is_file());
}

#[test]
fn pictures_of_a_book_are_found_in_order() {
    let page = |body: &str| {
        format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"><body>{body}</body></html>"
        )
        .into_bytes()
    };
    let package = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>T</dc:title><dc:language>ja</dc:language></metadata><manifest><item id="c" href="img/c.png" media-type="image/png" properties="cover-image"/><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest><spine page-progression-direction="rtl"><itemref idref="a"/><itemref idref="b"/></spine></package>"#;
    let container = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="O/p.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    let files = [
        ("META-INF/container.xml", container.as_bytes().to_vec()),
        ("O/p.opf", package.as_bytes().to_vec()),
        (
            "O/a.xhtml",
            page(
                r#"<img src="img/c.png"/><p>x</p><svg xmlns="http://www.w3.org/2000/svg"><image xlink:href="img/plate%201.png"/></svg>"#,
            ),
        ),
        (
            "O/b.xhtml",
            // Not XML: the end tag is missing.
            page(
                r#"<br><img src="img/small.png"><img src="img/plate 1.png"><img src="img/again.png"><img src="img/two.png"><img src="img/line.png">"#,
            ),
        ),
        ("O/img/c.png", png(300, 400)),
        ("O/img/plate 1.png", png(300, 450)),
        ("O/img/again.png", png(300, 450)),
        ("O/img/small.png", png(30, 45)),
        ("O/img/two.png", png(450, 300)),
        ("O/img/line.png", png(2000, 210)),
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.epub");
    std::fs::write(&path, zip(&files)).unwrap();
    let epub = Epub::open(&path, EncodingChoice::Auto, LanguageChoice::Auto).unwrap();
    let found = pictures(&epub, &mut || true);
    let found: Vec<_> = found.iter().map(|p| (p.name.as_str(), p.spine)).collect();
    assert_eq!(found, [("O/img/plate 1.png", 0), ("O/img/two.png", 1)]);
    assert!(is_right_to_left(&epub));
    assert!(pictures(&epub, &mut || false).is_empty());
    let text = dir.path().join("a.txt");
    std::fs::write(&text, "第一章\n你好").unwrap();
    let text = Epub::open(&text, EncodingChoice::Auto, LanguageChoice::Auto).unwrap();
    assert!(pictures(&text, &mut || true).is_empty() && !is_right_to_left(&text));
}
