use super::*;
use crate::reader::tts::{Source, TtsSettings, VoiceSlot, clip_path, opus};

#[test]
fn round_trip_restores_clips_profiles_and_optional_text_across_instances() -> Result<()> {
    let work = tempfile::tempdir()?;
    let src = work.path().join("小说.txt");
    fs::write(&src, "你好。再见。")?;
    let id = history::file_id(&src)?;
    let source_root = work.path().join("source-audio");
    let dir = source_root.join(book_folder("小说", &id));
    fs::create_dir_all(&dir)?;
    let mut speech = TtsSettings::default().speech(Source::Local, VoiceSlot::Simplified);
    speech.local.as_mut().unwrap().seed = 1337;
    speech.record(&dir)?;
    let key = speech.key("你好。");
    let audio = opus::encode(&vec![200; 2400])?;
    fs::write(clip_path(&dir, key, OPUS), &audio)?;
    let azure = TtsSettings::default().speech(Source::Azure, VoiceSlot::Simplified);
    let legacy = legacy_path_in(&source_root, azure.key("再见。"));
    fs::create_dir_all(legacy.parent().unwrap())?;
    fs::write(&legacy, b"legacy recording")?;
    fs::write(
        legacy.with_file_name("0000000000000000.mp3"),
        b"another book",
    )?;
    fs::write(dir.join("unfinished.part"), b"partial")?;

    for include in [true, false] {
        let dest = work.path().join(format!("{include}.hbook"));
        assert_eq!(
            export_from(
                &source_root,
                &src,
                Some(id.clone()),
                false,
                include,
                &dest,
                false
            )?,
            2
        );
        let archive = ZipArchive::new(File::open(&dest)?)?;
        assert_eq!(archive.len(), if include { 4 } else { 3 });
        assert_eq!(archive.index_for_name("book").is_some(), include);
        drop(archive);
        let app = work.path().join(format!("instance-{include}"));
        let books = app.join("books");
        let cache = app.join("audio");
        let renamed = work.path().join("renamed.txt");
        let mut library = HashMap::new();
        if !include {
            assert!(matches!(
                import_into(&dest, &books, &cache, &library, None)?,
                Imported::NeedBook(_)
            ));
            fs::write(&renamed, "different")?;
            assert!(import_into(&dest, &books, &cache, &library, Some(&renamed)).is_err());
            assert!(!cache.exists());
            fs::copy(&src, &renamed)?;
        }
        let Imported::Ready {
            path,
            count: 2,
            in_library: false,
        } = import_into(
            &dest,
            &books,
            &cache,
            &library,
            (!include).then_some(&renamed),
        )?
        else {
            panic!("missing book")
        };
        assert_eq!(fs::read(&path)?, fs::read(&src)?);
        let restored = cache.join(book_folder(&Epub::open(&path)?.title, &id));
        let local_file = clip_path(&restored, key, OPUS);
        assert_eq!(fs::read(&local_file)?, audio);
        assert_eq!(opus::decode(fs::read(&local_file)?)?.0.len(), 2400);
        assert_eq!(
            fs::read(clip_path(&restored, azure.key("再见。"), MP3))?,
            b"legacy recording"
        );
        for voice in [&speech, &azure] {
            assert!(
                restored
                    .join(format!("profiles/{:016x}.json", voice.key("")))
                    .is_file()
            );
        }
        assert!(imported_voice(&restored).is_some());
        library.insert(id.clone(), path);
        fs::write(&local_file, b"locally regenerated")?;
        fs::remove_file(clip_path(&restored, azure.key("再见。"), MP3))?;
        assert!(matches!(
            import_into(&dest, &books, &cache, &library, None)?,
            Imported::Ready {
                in_library: true,
                ..
            }
        ));
        assert_eq!(fs::read(&local_file)?, b"locally regenerated");
        assert!(clip_path(&restored, azure.key("再见。"), MP3).is_file());
    }
    Ok(())
}

#[test]
fn native_epub_round_trip_keeps_chapter_audio_and_timing_together() -> Result<()> {
    use crate::duchinese::{
        data::{Paragraph, Text},
        epub,
    };
    let work = tempfile::tempdir()?;
    let path = work.path().join("story.epub");
    let text = Text {
        heading: None,
        paragraphs: vec![Paragraph {
            text: "你好。".into(),
            translation: String::new(),
        }],
    };
    let bytes = epub::build(&epub::Book {
        course: 42,
        title: "故事",
        description: "",
        source: "",
        traditional: false,
        translations: false,
        modified: "2026-01-01",
        cover: None,
        chapters: vec![epub::Chapter {
            lesson: "portable-test",
            label: "故事".into(),
            text: &text,
        }],
    })?;
    fs::write(&path, &bytes)?;
    let id = history::file_id(&path)?;
    let epub = Epub::open(&path)?;
    let index = epub
        .spine
        .iter()
        .position(|p| p.ends_with("lportable-test.xhtml"))
        .unwrap();
    let root = work.path().join("source");
    let folder = book_folder(&epub.title, &id);
    let native = root.join(&folder).join("native");
    fs::create_dir_all(&native)?;
    fs::write(native.join(format!("{index}.json")), b"timing")?;
    fs::write(native.join(format!("{index}.mp3")), b"narration")?;
    let dest = work.path().join("native.hbook");
    assert_eq!(
        export_from(&root, &path, Some(id), false, true, &dest, false)?,
        1
    );
    let app = work.path().join("destination");
    let cache = app.join("audio");
    let Imported::Ready { path, .. } =
        import_into(&dest, &app.join("books"), &cache, &HashMap::new(), None)?
    else {
        panic!("missing EPUB")
    };
    assert_eq!(fs::read(&path)?, bytes);
    let reader = DuBook::open(&path, &epub.spine, false, &cache.join(folder));
    let (timing, audio) = reader.chapter_files(index).unwrap();
    assert_eq!(fs::read(timing)?, b"timing");
    assert_eq!(fs::read(audio)?, b"narration");
    Ok(())
}

#[test]
#[ignore = "requires an original Duru EPUB in HANSTAT_TEST_DURU_EPUB"]
fn korean_embedded_narration_round_trips_in_hbook() -> Result<()> {
    let source = PathBuf::from(std::env::var_os("HANSTAT_TEST_DURU_EPUB").unwrap());
    let work = tempfile::tempdir()?;
    let target = work.path().join("korean.hbook");
    let count = export_from(
        &work.path().join("source-audio"),
        &source,
        None,
        false,
        true,
        &target,
        false,
    )?;
    let Imported::Ready {
        path,
        count: restored,
        ..
    } = import_into(
        &target,
        &work.path().join("books"),
        &work.path().join("audio"),
        &HashMap::new(),
        None,
    )?
    else {
        panic!("EPUB with narration was not restored");
    };
    assert!(count > 0);
    assert_eq!(restored, count);
    assert_eq!(history::file_id(&path)?, history::file_id(&source)?);
    let epub = std::sync::Arc::new(Epub::open(&path)?);
    assert_eq!(DuBook::from_overlay(epub).unwrap().coverage().0, count);
    Ok(())
}

#[test]
fn rejected_package_leaves_existing_data_alone() -> Result<()> {
    let work = tempfile::tempdir()?;
    let path = work.path().join("小说.txt");
    fs::write(&path, "你好。")?;
    let app = work.path().join("instance");
    let books = app.join("books");
    let cache = app.join("cache");
    let dest = work.path().join("invalid.hbook");
    let mut manifest = Manifest {
        format: "hanstat-book-audio".into(),
        version: 1,
        book_id: history::file_id(&path)?,
        filename: "小说.txt".into(),
        includes_book: true,
        profiles: vec![],
        preferred: None,
    };
    let mut files = BTreeMap::from([
        ("book".into(), path.clone()),
        ("0123456789abcdef.opus".into(), path.clone()),
    ]);
    files.insert("unrecognized".into(), path.clone());
    write_bundle(&dest, &manifest, &files, false)?;
    assert!(import_into(&dest, &books, &cache, &HashMap::new(), None).is_err());
    assert!(!books.exists());
    assert_eq!(fs::read_dir(&cache)?.count(), 0);
    files.remove("unrecognized");
    for name in [
        "../outside.txt",
        "C:\\outside.epub",
        "CON.txt",
        "x.txt:bad.txt",
    ] {
        manifest.filename = name.into();
        write_bundle(&dest, &manifest, &files, true)?;
        assert!(import_into(&dest, &books, &cache, &HashMap::new(), None).is_err());
        assert!(!books.exists());
    }
    let old = fs::read(&dest)?;
    files.insert("missing".into(), work.path().join("not present"));
    assert!(write_bundle(&dest, &manifest, &files, true).is_err());
    assert_eq!(fs::read(&dest)?, old);
    Ok(())
}
