use super::*;
use crate::library::{comic_of, comics_in, cover, describe, read_text, text_beside};
use crate::picture::tests::png;
use crate::store::Mode;
use std::io::Cursor;

const INFO: &str =
    "<ComicInfo><Series>Night</Series><Number>2</Number><LanguageISO>zh</LanguageISO></ComicInfo>";

/// Pages 1, 2 and 10 with what tools leave beside them, not in order.
fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Night 2/10.png", png(30, 40)),
        ("Night 2/2.png", png(20, 40)),
        ("__MACOSX/Night 2/._2.png", b"junk".to_vec()),
        ("Night 2/ComicInfo.xml", INFO.into()),
        ("Night 2/1.png", png(10, 40)),
        ("Night 2/Thumbs.db", b"junk".to_vec()),
    ]
}

pub(crate) fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn tar(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (name, bytes) in files {
        let mut header = tar::Header::new_ustar();
        header.set_size(bytes.len() as u64);
        tar.append_data(&mut header, name, &bytes[..]).unwrap();
    }
    tar.into_inner().unwrap()
}

fn seven(files: &[(&str, Vec<u8>)], solid: bool) -> Vec<u8> {
    let mut out = sevenz_rust2::ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    let entry = |name: &str| sevenz_rust2::ArchiveEntry::new_file(name);
    if solid {
        let entries = files.iter().map(|(n, _)| entry(n)).collect();
        let readers = files
            .iter()
            .map(|(_, b)| sevenz_rust2::SourceReader::new(Cursor::new(b.clone())))
            .collect();
        out.push_archive_entries(entries, readers).unwrap();
    } else {
        for (name, bytes) in files {
            out.push_archive_entry(entry(name), Some(Cursor::new(bytes.clone())))
                .unwrap();
        }
    }
    out.finish().unwrap().into_inner()
}

fn open(bytes: Vec<u8>, cache: &Path) -> Result<Book, String> {
    Book::open(
        Input::File(Box::new(Cursor::new(bytes))),
        cache,
        &mut |_, _| true,
    )
}

fn check(mut book: Book, kind: Kind) {
    assert_eq!(book.kind(), kind);
    assert_eq!(
        book.page_names(),
        ["Night 2/1.png", "Night 2/2.png", "Night 2/10.png"],
        "{kind:?}"
    );
    for (page, width) in [(2, 30), (0, 10), (1, 20)] {
        assert_eq!(
            book.page(page).unwrap(),
            png(width, 40),
            "{kind:?} page {page}"
        );
    }
    assert!(book.page(3).is_err());
    assert_eq!(book.info().series.as_deref(), Some("Night"), "{kind:?}");
}

#[test]
fn every_archive_opens() {
    let cache = tempfile::tempdir().unwrap();
    let open = |b| open(b, cache.path());
    check(open(zip(&files())).unwrap(), Kind::Zip);
    check(open(tar(&files())).unwrap(), Kind::Tar);
    check(open(seven(&files(), false)).unwrap(), Kind::SevenZip);
    assert_eq!(
        fs::read_dir(cache.path()).unwrap().count(),
        0,
        "nothing unpacked"
    );
    check(open(seven(&files(), true)).unwrap(), Kind::SevenZip);
    assert_eq!(fs::read_dir(cache.path()).unwrap().count(), 1);
    // The second time it is there already.
    let bytes = seven(&files(), true);
    let mut asked = false;
    let input = Input::File(Box::new(Cursor::new(bytes)));
    let book = Book::open(input, cache.path(), &mut |_, _| {
        asked = true;
        true
    });
    check(book.unwrap(), Kind::SevenZip);
    assert!(!asked);
}

/// `YEDU_RARS`: the fixtures of the `rars` crate, which RAR 2.02 to 7.21
/// made. The text files in them stand for pages.
#[test]
#[ignore = "needs the fixtures of the rars crate"]
fn real_rar_archives() {
    let root = PathBuf::from(std::env::var("YEDU_RARS").unwrap());
    let mut folders = vec![root];
    let (mut opened, mut read, mut refused) = (0, 0, 0);
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rar") {
                continue;
            }
            match open_rar(Box::new(File::open(&path).unwrap())) {
                Ok((_, mut backend, entries)) => {
                    opened += 1;
                    let Backend::Rar(archive) = &mut backend else {
                        unreachable!()
                    };
                    for e in entries {
                        match archive
                            .read_member_at_with_options(e.at as usize, rar_options(MAX_FILE))
                        {
                            Ok(Some(bytes)) if bytes.len() as u64 == e.bytes => read += 1,
                            other => println!(
                                "{} {}: {:?}",
                                path.file_name().unwrap().display(),
                                e.name,
                                other.map(|b| b.map(|b| b.len()))
                            ),
                        }
                    }
                }
                Err(e) => {
                    refused += 1;
                    println!("{}: {e}", path.file_name().unwrap().display());
                }
            }
        }
    }
    println!("{opened} archives opened, {read} files read, {refused} archives refused");
    assert!(opened > 20 && read > opened);
}

/// One comic of every format, for the test on a phone (`ComicFilesTest.kt`).
#[test]
#[ignore = "writes to YEDU_SAMPLES, with the pictures of YEDU_PICTURES"]
fn write_samples() {
    let out = PathBuf::from(std::env::var("YEDU_SAMPLES").unwrap());
    let mut files = files();
    let mut pictures: Vec<_> = fs::read_dir(std::env::var("YEDU_PICTURES").unwrap())
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e != "bmp"))
        .collect();
    pictures.sort();
    for path in &pictures {
        let name = format!("Night 2/z{}", path.file_name().unwrap().to_str().unwrap());
        files.push((name.leak(), fs::read(path).unwrap()));
    }
    let save = |name: &str, bytes| fs::write(out.join(name), bytes).unwrap();
    save("zip.cbz", zip(&files));
    save("tar.cbt", tar(&files));
    save("seven.cb7", seven(&files, true));
    save("rar.cbr", rar_of(&files, true));
}

#[test]
fn rar_archives_open_solid_or_not() {
    let cache = tempfile::tempdir().unwrap();
    for solid in [false, true] {
        let bytes = rar_of(&files(), solid);
        check(open(bytes, cache.path()).unwrap(), Kind::Rar);
        let unpacked = fs::read_dir(cache.path()).unwrap().count();
        assert_eq!(unpacked, usize::from(solid));
    }
}

fn rar_of(files: &[(&str, Vec<u8>)], solid: bool) -> Vec<u8> {
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50).solid(solid);
    for (name, bytes) in files {
        builder
            .add_bytes(name.as_bytes().to_vec(), bytes.clone(), None, None)
            .unwrap();
    }
    let mut out = Cursor::new(Vec::new());
    builder
        .write_to(&mut out, &rars::WriterResources::default(), None)
        .unwrap();
    out.into_inner()
}

#[test]
fn folders_and_what_belongs_to_them() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let root = dir.path().join("in");
    for (name, bytes) in files() {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let mut book = Book::open(Input::at(&root).unwrap(), &cache, &mut |_, _| true).unwrap();
    let id = book.id().to_owned();
    // Packed again, the pages are the same.
    let cbz = dir.path().join("vol. 2.cbz");
    write_file(&cbz, |out| book.write_cbz(out)).unwrap();
    let mut packed = Book::open(Input::at(&cbz).unwrap(), &cache, &mut |_, _| true).unwrap();
    assert_eq!(packed.page_names(), book.page_names());
    assert_eq!(packed.page(1), book.page(1));
    check(book, Kind::Folder);

    // Renamed folders are the same comic.
    fs::rename(root.join("Night 2"), root.join("n2")).unwrap();
    let again = Book::open(Input::at(&root.join("n2")).unwrap(), &cache, &mut |_, _| {
        true
    })
    .unwrap();
    assert_eq!(again.id(), id);

    // Mokuro's file beside the archive, found from both sides.
    assert_eq!(comics_in(&root), std::slice::from_ref(&root));
    let mokuro = dir.path().join("vol. 2.mokuro");
    fs::write(&mokuro, crate::mokuro::tests::FILE).unwrap();
    assert_eq!(text_beside(&cbz), Some(mokuro.clone()));
    assert_eq!(comic_of(&mokuro), Some(cbz.clone()));
    assert_eq!(comics_in(dir.path()), [cbz]);
    let text = read_text(&mokuro).unwrap();
    let comic = describe(&mut packed, "vol. 2.cbz", Some(&text));
    assert_eq!(
        (comic.title.as_str(), comic.lang.as_deref()),
        ("本 第2巻", Some("ja"))
    );
    assert_eq!(
        (comic.volume.as_slice(), comic.right_to_left),
        (&[20][..], true)
    );
    assert_eq!(comic.volume_uuid.as_deref(), Some("v-2"));
}

#[test]
fn details_come_from_the_file_or_its_name() {
    let cache = tempfile::tempdir().unwrap();
    let mut book = open(zip(&files()), cache.path()).unwrap();
    let comic = describe(&mut book, "x.cbz", None);
    assert_eq!(
        (comic.title.as_str(), comic.series.as_str()),
        ("Night 2", "Night")
    );
    assert_eq!(
        (comic.volume.as_slice(), comic.lang.as_deref()),
        (&[20][..], Some("zh"))
    );
    assert!(!comic.right_to_left && comic.mode == Mode::Single);
    assert_eq!(
        crate::picture::size(&cover(&mut book).unwrap()),
        Ok((10, 15))
    );

    let page = |n: u32| {
        (
            ["1.png", "2.png", "3.png", "4.png"][n as usize],
            png(30, 40 + n),
        )
    };
    let tall = |name| (name, png(10, 60));
    let mut book = open(
        zip(&[page(0), tall("5.png"), tall("6.png"), tall("7.png")]),
        cache.path(),
    )
    .unwrap();
    assert_eq!(describe(&mut book, "a.cbz", None).mode, Mode::Strip);
    let mut book = open(zip(&[page(0), page(1), page(2), page(3)]), cache.path()).unwrap();
    let comic = describe(&mut book, r"C:\漫画\夜の本_第3巻.zip", None);
    assert_eq!(
        (comic.title.as_str(), comic.lang.as_deref()),
        ("夜の本 第3巻", Some("ja"))
    );
    assert_eq!(
        (comic.volume.as_slice(), comic.mode),
        (&[30][..], Mode::Single)
    );
}

#[test]
fn epubs_of_pictures_are_comics() {
    let epub = |pages: usize, text: usize| {
        let mut files = vec![(
            "META-INF/container.xml".to_owned(),
            br#"<container><rootfiles><rootfile full-path="O/c.opf"/></rootfiles></container>"#
                .to_vec(),
        )];
        let (mut manifest, mut spine) = (String::new(), String::new());
        for i in 0..pages + text {
            manifest += &format!(
                r#"<item id="p{i}" href="p{i}.xhtml" media-type="application/xhtml+xml"/>"#
            );
            spine += &format!(r#"<itemref idref="p{i}"/>"#);
            let body = if i < pages {
                // Numbered backwards: the spine decides, not the names.
                format!(r#"<img src="i/{}.png"/>"#, pages - i)
            } else {
                "A page with a good many more letters than a page number has.".into()
            };
            files.push((
                format!("O/p{i}.xhtml"),
                format!("<html><body>{body}</body></html>").into(),
            ));
        }
        for i in 1..=pages {
            files.push((format!("O/i/{i}.png"), png(i as u32 + 1, 9)));
        }
        files.push(("O/c.opf".into(), format!(
            r#"<package><metadata><title>夜</title><language>zh-TW</language></metadata><manifest>{manifest}</manifest><spine page-progression-direction="rtl">{spine}</spine></package>"#
        ).into()));
        let files: Vec<(&str, Vec<u8>)> =
            files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
        zip(&files)
    };
    let cache = tempfile::tempdir().unwrap();
    let mut comic = open(epub(12, 1), cache.path()).unwrap();
    assert_eq!((comic.kind(), comic.len()), (Kind::Epub, 12));
    assert_eq!(comic.page_name(0), "O/i/12.png");
    let entry = describe(&mut comic, "a.epub", None);
    assert_eq!(
        (entry.title.as_str(), entry.lang.as_deref()),
        ("夜", Some("zh"))
    );
    assert!(entry.right_to_left);
    assert!(
        open(epub(5, 5), cache.path())
            .err()
            .unwrap()
            .contains("a book")
    );
}

#[test]
fn zips_are_told_apart() {
    let holds = |files: &[(&str, Vec<u8>)]| zip_holds(Cursor::new(zip(files))).unwrap();
    assert_eq!(holds(&files()), ZipHolds::Comic);
    let index = ("index.json", vec![b'{', b'}']);
    // Dictionaries bring pictures too.
    assert_eq!(
        holds(&[index, ("img/a.png", png(2, 2)), ("img/b.png", png(2, 2))]),
        ZipHolds::Dictionary
    );
    assert_eq!(
        holds(&[("a.txt", vec![1]), ("b.txt", vec![1]), ("c.png", png(2, 2))]),
        ZipHolds::Other
    );
    assert!(zip_holds(Cursor::new(b"PK\x03\x04".to_vec())).is_err());
}

#[test]
fn hostile_and_damaged_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let error = |bytes| open(bytes, &cache).err().expect("refused");
    assert!(error(Vec::new()).contains("not a comic"));
    assert!(error(b"<html>".repeat(200)).contains("not a comic"));
    assert!(error(zip(&[("a.txt", vec![1])])).contains("no pictures"));
    assert!(error(zip(&[("1.cbz", vec![1]), ("2.cbz", vec![1])])).contains("2 comics"));
    // Names that try to leave the folder: pages still read, nothing is
    // written outside the cache.
    let evil = [
        ("../../evil.png", png(3, 3)),
        ("/abs.png", png(4, 3)),
        ("C:\\win.png", png(5, 3)),
    ];
    for bytes in [seven(&evil, true), zip(&evil)] {
        let mut book = open(bytes, &cache).unwrap();
        for page in 0..book.len() {
            assert!(book.page(page).is_ok());
        }
    }
    let outside: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(outside, ["cache"]);
    for unpacked in fs::read_dir(&cache).unwrap() {
        for file in fs::read_dir(unpacked.unwrap().path()).unwrap() {
            let name = file.unwrap().file_name().into_string().unwrap();
            assert!(name == "complete" || name.parse::<u32>().is_ok(), "{name}");
        }
    }
    // Every format cut short or with flipped bytes ends in an error or in
    // pages, never in a crash, and one bad page leaves the others.
    let whole = [
        zip(&files()),
        tar(&files()),
        seven(&files(), false),
        seven(&files(), true),
        rar_of(&files(), false),
        rar_of(&files(), true),
    ];
    for (format, bytes) in whole.iter().enumerate() {
        for i in 0..40 {
            let at = bytes.len() * i / 40;
            let mut flipped = bytes.clone();
            for b in &mut flipped[at..(at + 3).min(bytes.len())] {
                *b ^= 0x5A;
            }
            for damaged in [bytes[..at].to_vec(), flipped] {
                let cache = dir.path().join(format!("d{format}"));
                if let Ok(mut book) = open(damaged, &cache) {
                    for page in 0..book.len() {
                        if let Ok(b) = book.page(page) {
                            let _ = crate::picture::decode(&b);
                        }
                    }
                }
                let _ = fs::remove_dir_all(cache);
            }
        }
    }
    let mut one_bad = zip(&files());
    let page = png(20, 40);
    let start = page.len() / 2;
    let name = one_bad
        .windows(13)
        .position(|w| w == b"Night 2/2.png")
        .unwrap();
    for b in &mut one_bad[name + 13 + start.min(20)..name + 13 + start.min(20) + 4] {
        *b ^= 0xFF;
    }
    let mut book = open(one_bad, &cache).unwrap();
    assert!(book.page(1).is_err() && book.page(0).is_ok() && book.page(2).is_ok());
}

#[test]
fn unpacking_can_be_cancelled_and_old_ones_go() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path();
    let input = || Input::File(Box::new(Cursor::new(seven(&files(), true))));
    let cancelled = Book::open(input(), cache, &mut |_, _| false);
    assert_eq!(cancelled.err().as_deref(), Some(CANCELLED));
    assert_eq!(fs::read_dir(cache).unwrap().count(), 0);
    let id = Book::open(input(), cache, &mut |_, _| true)
        .unwrap()
        .id()
        .to_owned();
    fs::create_dir(cache.join("not ours")).unwrap();
    trim(cache, Some(&id), 0);
    assert!(cache.join(&id).is_dir());
    trim(cache, None, u64::MAX);
    assert!(cache.join(&id).is_dir());
    trim(cache, None, 0);
    assert!(!cache.join(&id).exists() && cache.join("not ours").is_dir());
}
