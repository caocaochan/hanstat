//! The OCR helper process of the real program. The ignored test downloads the
//! engines into `HANSTAT_MODEL_DIR` (else the app's own folder) and reads the
//! pictures in `YEDU_OCR_PAGES`, named `<language>-<name>.jpg`.

use hanstat::models;
use hanstat::ocr::{Host, OcrError};
use hanstat_ocr::worker::Setup;
use hanstat_ocr::{Page, pp};
use hanstat_reading_core::lang::Lang;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn host(setup: Setup, idle: Duration) -> Host {
    Host::new(env!("CARGO_BIN_EXE_hanstat").into(), setup, idle)
}

fn blank() -> Arc<Page> {
    Arc::new(Page::new(64, 64, vec![255; 64 * 64 * 3]).unwrap())
}

#[test]
fn a_missing_engine_is_an_error_and_not_a_hang() {
    let nowhere = std::env::temp_dir().join("yedu-no-such-engine");
    for setup in [
        Setup::ScreenAi {
            folder: nowhere.clone(),
        },
        Setup::PpOcr {
            files: pp::Files {
                runtime: nowhere.join("onnxruntime.dll"),
                models: nowhere.clone(),
                korean: nowhere.clone(),
                japanese: nowhere.clone(),
            },
            cpu_only: true,
        },
    ] {
        let host = host(setup, Duration::from_secs(5));
        let answer = host
            .ask(blank(), Lang::Zh)
            .recv_timeout(Duration::from_secs(30))
            .unwrap();
        assert!(
            matches!(answer, Err(OcrError::Unavailable(_))),
            "{answer:?}"
        );
        host.stop();
    }
}

fn installed() -> [Setup; 2] {
    let library = if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else {
        "libonnxruntime.so"
    };
    [
        Setup::PpOcr {
            files: pp::Files {
                runtime: models::ONNX_RUNTIME.dir().join(library),
                models: models::PP_OCR.dir(),
                korean: models::PP_OCR_KOREAN.dir(),
                japanese: models::PP_OCR_MANGA.dir(),
            },
            cpu_only: false,
        },
        Setup::ScreenAi {
            folder: models::SCREEN_AI.dir(),
        },
    ]
}

fn pages() -> Vec<(Lang, Arc<Page>)> {
    let dir = std::env::var("YEDU_OCR_PAGES").expect("YEDU_OCR_PAGES");
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jpg"))
        .collect();
    names.sort();
    names
        .iter()
        .filter_map(|p| {
            let name = p.file_stem()?.to_str()?;
            let lang = Lang::from_code(name.split('-').next()?)?;
            let i = image::open(p).ok()?.to_rgb8();
            Some((
                lang,
                Arc::new(Page::new(i.width(), i.height(), i.into_raw()).ok()?),
            ))
        })
        .collect()
}

fn kill(pid: u32) {
    let done = if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output()
    } else {
        std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output()
    };
    assert!(done.unwrap().status.success());
}

#[test]
#[ignore = "downloads 168 MB and needs pictures"]
fn both_engines_read_and_survive_being_killed() {
    let pages = pages();
    assert!(!pages.is_empty());
    for m in [
        &models::ONNX_RUNTIME,
        &models::PP_OCR,
        &models::PP_OCR_KOREAN,
        &models::PP_OCR_MANGA,
        &models::SCREEN_AI,
    ] {
        m.ensure(&|_, _| {}).unwrap();
        assert!(m.is_cached(), "{}", m.id);
    }
    for setup in installed() {
        let engine = setup.engine();
        let host = host(setup, Duration::from_secs(3));
        let started = Instant::now();
        let mut whole = Vec::new();
        for (lang, page) in &pages {
            let asked = Instant::now();
            let lines = host.ask(Arc::clone(page), *lang).recv().unwrap().unwrap();
            assert!(!lines.is_empty(), "{engine:?} {lang:?}");
            println!(
                "{engine:?} {lang:?} {} lines in {} ms",
                lines.len(),
                asked.elapsed().as_millis()
            );
            whole.push(lines);
        }
        println!("{engine:?} all in {} ms", started.elapsed().as_millis());

        // Killed between pages, and in the middle of one.
        for wait in [None, Some(Duration::from_millis(15))] {
            let before = host.pid().unwrap();
            let answer = if let Some(wait) = wait {
                let answer = host.ask(Arc::clone(&pages[0].1), pages[0].0);
                std::thread::sleep(wait);
                kill(before);
                answer
            } else {
                kill(before);
                host.ask(Arc::clone(&pages[0].1), pages[0].0)
            };
            let lines = answer.recv().unwrap().unwrap();
            assert!(lines.len().abs_diff(whole[0].len()) <= 1, "{engine:?}");
            assert_ne!(host.pid(), Some(before), "{engine:?}");
        }

        std::thread::sleep(Duration::from_secs(4));
        assert_eq!(host.pid(), None, "{engine:?} still runs when idle");
        assert!(host.ask(blank(), Lang::Zh).recv().unwrap().is_ok());

        // Closing the app does not wait for a page, nor start it again.
        let answer = host.ask(Arc::clone(&pages[0].1), pages[0].0);
        std::thread::sleep(Duration::from_millis(15));
        let stopped = Instant::now();
        host.stop();
        assert!(stopped.elapsed() < Duration::from_millis(500), "{engine:?}");
        assert!(!matches!(answer.recv(), Ok(Ok(_))), "{engine:?}");
    }
}
