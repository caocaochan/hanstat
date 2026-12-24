//! Read pictures with an engine and save lines, bubbles and times as JSON:
//! `read_pages <pp-ocr|pp-ocr-cpu|screen-ai> <folder> <lang> <rtl|ltr> <out> <pictures…>`.
//! `folder` holds `runtime`, `models`, `korean` and `japanese` for PP-OCR, or Screen AI's files.

use hanstat_comics::bubbles::{Direction, bubbles, korean_space_always};
use hanstat_comics::panels::panels;
#[cfg(not(target_os = "android"))]
use hanstat_ocr::screen_ai;
use hanstat_ocr::{Page, pp};
use hanstat_reading_core::lang::Lang;
use std::path::{Path, PathBuf};
use std::time::Instant;

type Read = Box<dyn FnMut(&Page) -> Result<Vec<hanstat_ocr::Line>, String>>;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [engine, folder, lang, direction, out, pictures @ ..] = args.as_slice() else {
        return Err("see the comment at the top".into());
    };
    let folder = PathBuf::from(folder);
    let lang = Lang::from_code(lang).ok_or("unknown language")?;
    let direction = if direction == "rtl" {
        Direction::RightToLeft
    } else {
        Direction::LeftToRight
    };
    let threads = std::env::var("YEDU_OCR_THREADS").map_or(Ok(6), |n| n.parse())?;
    let started = Instant::now();
    let mut read: Read = if engine == "screen-ai" {
        #[cfg(target_os = "android")]
        return Err("not on Android".into());
        #[cfg(not(target_os = "android"))]
        {
            let mut e = screen_ai::ScreenAi::new(&folder)?;
            Box::new(move |p| e.read(p, lang))
        }
    } else {
        let runtime = folder.join("runtime");
        let library = [
            "onnxruntime.dll",
            "libonnxruntime.so",
            "libonnxruntime.dylib",
        ]
        .map(|n| runtime.join(n))
        .into_iter()
        .find(|p| p.is_file())
        .ok_or("no ONNX Runtime")?;
        let files = pp::Files {
            runtime: library,
            models: folder.join("models"),
            korean: folder.join("korean"),
            japanese: folder.join("japanese"),
        };
        let mut e = pp::PpOcr::new(files, engine == "pp-ocr-cpu", threads)?;
        println!("backend {}", e.prepare(lang)?);
        Box::new(move |p| e.read(p, lang))
    };
    println!(
        "loaded in {} ms, {} pictures",
        started.elapsed().as_millis(),
        pictures.len()
    );
    std::fs::create_dir_all(out)?;
    let mut times = Vec::new();
    let mut slowest_panels = 0;
    for picture in pictures {
        let image = image::open(picture)?.to_rgb8();
        let page = Page::new(image.width(), image.height(), image.into_raw())?;
        let started = Instant::now();
        let lines = read(&page)?;
        let ms = started.elapsed().as_millis() as u64;
        times.push(ms);
        let started = Instant::now();
        let panels = panels(page.width, page.height, &page.rgb, direction);
        slowest_panels = slowest_panels.max(started.elapsed().as_micros());
        let found: Vec<_> = bubbles(&lines, lang, direction, &panels, &korean_space_always)
            .into_iter()
            .map(|b| serde_json::json!({"text": b.text, "rect": b.rect, "vertical": b.vertical}))
            .collect();
        let name = Path::new(picture)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        std::fs::write(
            Path::new(out).join(format!("{name}.json")),
            serde_json::to_vec(
                &serde_json::json!({"ms": ms, "lines": lines, "bubbles": found, "panels": panels}),
            )?,
        )?;
    }
    // Memory now and at most, where the system says.
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status
            .lines()
            .filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS"))
        {
            println!("{line}");
        }
    }
    times.sort_unstable();
    println!(
        "median {} ms, slowest {} ms; panels at most {slowest_panels} us",
        times.get(times.len() / 2).copied().unwrap_or(0),
        times.last().copied().unwrap_or(0)
    );
    Ok(())
}
