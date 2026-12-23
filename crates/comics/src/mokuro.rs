//! Text that [Mokuro](https://github.com/kha-white/mokuro) recognised ahead
//! of time (docs/comics-plan.md §6.4). Written from the format; Mokuro is
//! GPL-3.0 and none of its code is here.

use crate::bubbles::{Bubble, Direction, KoreanSpace, given};
use crate::order::{natural, shared_root, stem};
use crate::text::{CharBox, Line, Rect};
use hanstat_reading_core::lang::Lang;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

pub const MAX_BYTES: u64 = 64 << 20;
const MAX_PAGES: usize = 10_000;
const MAX_BLOCKS: usize = 1_000;
const MAX_LINES: usize = 500;
const MAX_LETTERS: usize = 2_000;
/// Widths and heights may differ by this much in shape and still be the same
/// picture in another size.
const SAME_SHAPE: f32 = 0.02;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Volume {
    pub title: String,
    pub volume: String,
    /// Stays the same when someone shrinks the pictures afterwards.
    pub volume_uuid: String,
    pages: Vec<Page>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
struct Page {
    /// Missing in the older files, whose own path says it.
    #[serde(default)]
    img_path: String,
    img_width: f32,
    img_height: f32,
    #[serde(default)]
    blocks: Vec<Block>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
struct Block {
    r#box: [f32; 4],
    #[serde(default)]
    vertical: bool,
    #[serde(default)]
    lines: Vec<String>,
    #[serde(default)]
    lines_coords: Vec<Vec<[f32; 2]>>,
}

impl Page {
    /// `None` for damaged data; that page falls back to OCR.
    fn read(value: Value) -> Option<Self> {
        let mut page: Self = serde_json::from_value(value).ok()?;
        let side = 1.0..=100_000.0;
        if !side.contains(&page.img_width) || !side.contains(&page.img_height) {
            return None;
        }
        page.img_path = page.img_path.replace('\\', "/");
        page.blocks.truncate(MAX_BLOCKS);
        page.blocks.retain_mut(|b| {
            b.lines.truncate(MAX_LINES);
            b.lines.iter().all(|l| l.chars().count() <= MAX_LETTERS)
                && b.r#box.iter().all(|v| v.is_finite())
                && b.lines_coords
                    .iter()
                    .flatten()
                    .flatten()
                    .all(|v| v.is_finite())
        });
        Some(page)
    }
}

/// A `.mokuro` file.
pub fn parse(bytes: &[u8]) -> Result<Volume, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("This text file is too large.".into());
    }
    let mut file: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("This text file is damaged ({e})."))?;
    let Some(Value::Array(pages)) = file.get_mut("pages").map(Value::take) else {
        return Err("This is not a Mokuro text file.".into());
    };
    let field = |name: &str| {
        let text = file[name].as_str().unwrap_or_default().trim();
        text.chars().take(300).collect::<String>()
    };
    Ok(Volume {
        title: field("title"),
        volume: field("volume"),
        volume_uuid: field("volume_uuid"),
        pages: pages
            .into_iter()
            .take(MAX_PAGES)
            .filter_map(Page::read)
            .collect(),
    })
}

/// The older files: one for each page, in `_ocr/<volume>/` beside the volume.
pub fn read_folder(dir: &Path) -> Result<Volume, String> {
    let mut folder = crate::book::Folder::at(dir)?;
    let mut files = std::mem::take(&mut folder.files)
        .into_iter()
        .enumerate()
        .filter(|(_, (name, bytes))| name.ends_with(".json") && *bytes <= MAX_BYTES)
        .map(|(i, (name, _))| (i, name))
        .take(MAX_PAGES)
        .collect::<Vec<_>>();
    files.sort_by(|a, b| natural(&a.1, &b.1));
    let mut pages = Vec::new();
    for (i, name) in files {
        let value = (folder.open)(i)
            .ok()
            .and_then(|f| serde_json::from_reader(std::io::BufReader::new(f)).ok());
        if let Some(mut page) = value.and_then(Page::read) {
            page.img_path = name;
            pages.push(page);
        }
    }
    if pages.is_empty() {
        return Err("This folder has no Mokuro text.".into());
    }
    Ok(Volume {
        volume: dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        pages,
        ..Volume::default()
    })
}

impl Volume {
    /// Which of its pages belongs to each of the comic's, by path and else by
    /// file name. Extensions are ignored: people convert pictures afterwards.
    pub fn matched(&self, names: &[&str]) -> Vec<Option<usize>> {
        let mine: Vec<&str> = self.pages.iter().map(|p| stem(&p.img_path)).collect();
        let theirs: Vec<&str> = names.iter().map(|n| stem(n)).collect();
        let paths = index(&mine, |p| p);
        let files = index(&mine, file_name);
        let root = shared_root(theirs.iter().copied());
        // Two chapters may both have a page 1.
        let unique = index(&theirs, file_name);
        theirs
            .iter()
            .map(|name| {
                let by_path = [*name, &name[root..]]
                    .iter()
                    .find_map(|n| paths.get(n).copied().flatten());
                by_path.or_else(|| {
                    let file = file_name(name);
                    unique.get(file).copied().flatten()?;
                    files.get(file).copied().flatten()
                })
            })
            .collect()
    }

    /// A page's bubbles in reading order for a picture of `width` by
    /// `height`. `None` when that is not the picture Mokuro saw.
    pub fn bubbles(
        &self,
        page: usize,
        (width, height): (u32, u32),
        lang: Lang,
        direction: Direction,
        panels: &[Rect],
        korean_space: KoreanSpace<'_>,
    ) -> Option<Vec<Bubble>> {
        let page = self.pages.get(page)?;
        let (sx, sy) = (
            width as f32 / page.img_width,
            height as f32 / page.img_height,
        );
        if (sx / sy - 1.0).abs() > SAME_SHAPE {
            return None;
        }
        let place = |x: f32, y: f32| {
            (
                (x * sx).clamp(0.0, width as f32),
                (y * sy).clamp(0.0, height as f32),
            )
        };
        let blocks = page.blocks.iter().map(|b| b.lines(&place)).collect();
        Some(given(blocks, lang, direction, panels, korean_space))
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Positions by key; `None` for a key that several share.
fn index<'a>(
    names: &[&'a str],
    key: impl Fn(&'a str) -> &'a str,
) -> HashMap<&'a str, Option<usize>> {
    let mut found = HashMap::new();
    for (i, name) in names.iter().enumerate() {
        found
            .entry(key(name))
            .and_modify(|at| *at = None)
            .or_insert(Some(i));
    }
    found
}

impl Block {
    fn lines(&self, place: &impl Fn(f32, f32) -> (f32, f32)) -> Vec<Line> {
        // Without an outline for each line, share the block's box.
        let n = self.lines.len();
        let outlined =
            self.lines_coords.len() == n && self.lines_coords.iter().all(|c| c.len() == 4);
        let mut out = Vec::with_capacity(n);
        for (i, text) in self.lines.iter().enumerate() {
            let corners = if outlined {
                let c = &self.lines_coords[i];
                [c[0], c[1], c[2], c[3]]
            } else {
                let [x0, y0, x1, y1] = self.r#box;
                let part = |k: usize| k as f32 / n as f32;
                let (x0, y0, x1, y1) = if self.vertical {
                    let w = x1 - x0;
                    (x1 - w * part(i + 1), y0, x1 - w * part(i), y1)
                } else {
                    let h = y1 - y0;
                    (x0, y0 + h * part(i), x1, y0 + h * part(i + 1))
                };
                [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
            };
            let corners = corners.map(|[x, y]| place(x, y));
            out.extend(line(text.trim(), corners, self.vertical));
        }
        out
    }
}

fn around(points: &[(f32, f32)]) -> Rect {
    let xs = points.iter().map(|p| p.0);
    let ys = points.iter().map(|p| p.1);
    Rect::new(
        xs.clone().fold(f32::MAX, f32::min),
        ys.clone().fold(f32::MAX, f32::min),
        xs.fold(f32::MIN, f32::max),
        ys.fold(f32::MIN, f32::max),
    )
}

/// A line with its outline divided among the characters, half as much for
/// ASCII. Corners go round from the top left.
fn line(text: &str, corners: [(f32, f32); 4], vertical: bool) -> Option<Line> {
    let rect = around(&corners);
    if text.is_empty() || rect.width() < 1.0 || rect.height() < 1.0 {
        return None;
    }
    let [a, b, c, d] = corners;
    // The two long sides, each from the first character to the last.
    let mut sides = if vertical {
        [(a, d), (b, c)]
    } else {
        [(a, b), (d, c)]
    };
    let forward = |((x0, y0), (x1, y1)): ((f32, f32), (f32, f32))| {
        if vertical { y1 > y0 } else { x1 > x0 }
    };
    if !sides.into_iter().all(forward) {
        let r = rect;
        sides = if vertical {
            [((r.x0, r.y0), (r.x0, r.y1)), ((r.x1, r.y0), (r.x1, r.y1))]
        } else {
            [((r.x0, r.y0), (r.x1, r.y0)), ((r.x0, r.y1), (r.x1, r.y1))]
        };
    }
    let width = |ch: char| if ch.is_ascii() { 0.5 } else { 1.0 };
    let total: f32 = text.chars().map(width).sum();
    let at = |((x0, y0), (x1, y1)): ((f32, f32), (f32, f32)), t: f32| {
        (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)
    };
    let mut done = 0.0;
    let chars = text
        .char_indices()
        .map(|(i, ch)| {
            let (from, to) = (done / total, (done + width(ch)) / total);
            done += width(ch);
            let corners = [
                at(sides[0], from),
                at(sides[0], to),
                at(sides[1], from),
                at(sides[1], to),
            ];
            CharBox {
                start: i as u32,
                end: (i + ch.len_utf8()) as u32,
                rect: around(&corners),
            }
        })
        .collect();
    Some(Line {
        text: text.to_owned(),
        rect,
        vertical,
        score: 1.0,
        chars,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::bubbles::korean_space_always;

    pub const FILE: &str = r#"{"version":"0.2.5","title":"本","title_uuid":"t","volume":"本 第2巻","volume_uuid":"v-2",
      "pages":[
        {"version":"0.2.5","img_width":1000,"img_height":1500,"img_path":"001.jpg","blocks":[
          {"box":[700,100,800,300],"vertical":true,"font_size":40,
           "lines_coords":[[[750,100],[800,100],[800,300],[750,300]],[[700,100],[750,100],[750,250],[700,250]]],
           "lines":["昨日は雨","でした"]},
          {"box":[100,1000,500,1050],"vertical":false,"font_size":40,"lines":["次のOK日"],"lines_coords":[]}]},
        {"img_width":"broken","img_height":1,"img_path":"002.jpg","blocks":[]},
        {"img_width":1000,"img_height":1500,"img_path":"sub/003.jpg","blocks":[]}]}"#;

    fn bubbles(volume: &Volume, size: (u32, u32)) -> Option<Vec<Bubble>> {
        volume.bubbles(
            0,
            size,
            Lang::Ja,
            Direction::RightToLeft,
            &[],
            &korean_space_always,
        )
    }

    #[test]
    fn reads_lines_and_places_for_a_smaller_copy() {
        let volume = parse(FILE.as_bytes()).unwrap();
        assert_eq!(
            (volume.title.as_str(), volume.volume_uuid.as_str()),
            ("本", "v-2")
        );
        let found = bubbles(&volume, (500, 750)).unwrap();
        let texts: Vec<&str> = found.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, ["昨日は雨でした", "次のOK日"]);
        assert!(found[0].vertical && !found[1].vertical);
        // 雨 is the fourth of four in the right column, で the first of the left.
        assert_eq!(found[0].byte_at(390.0, 145.0), Some("昨日は".len()));
        assert_eq!(found[0].byte_at(360.0, 55.0), Some("昨日は雨".len()));
        // O takes half the room of 次.
        let width = |i: usize| found[1].chars[i].rect.width();
        assert!((width(2) * 2.0 - width(0)).abs() < 0.01);
        // Another shape is another picture.
        assert_eq!(bubbles(&volume, (500, 500)), None);
    }

    #[test]
    fn pages_match_by_path_then_by_name() {
        let volume = parse(FILE.as_bytes()).unwrap();
        let names = ["vol/001.webp", "vol/002.webp", "vol/sub/003.webp"];
        assert_eq!(volume.matched(&names), [Some(0), None, Some(1)]);
        // Flattened by another tool.
        assert_eq!(volume.matched(&["003.png", "004.png"]), [Some(1), None]);
        // 003 of two chapters is neither for certain.
        assert_eq!(volume.matched(&["a/003.png", "b/003.png"]), [None, None]);
    }

    #[test]
    fn damage_is_an_error_or_a_missing_page() {
        assert!(parse(&FILE.as_bytes()[..400]).is_err());
        assert!(parse(b"[1]").is_err() && parse(b"{}").is_err());
        let odd = FILE.replace("[[750,100],[800,100],[800,300],[750,300]]", "[[1e30,1]]");
        assert!(bubbles(&parse(odd.as_bytes()).unwrap(), (1000, 1500)).is_some());
    }

    #[test]
    fn older_folders() {
        let dir = tempfile::tempdir().unwrap();
        let ocr = dir.path().join("_ocr/vol 1/ch 1");
        std::fs::create_dir_all(&ocr).unwrap();
        let page: Value = serde_json::from_str(FILE).unwrap();
        let mut page = page["pages"][0].clone();
        page.as_object_mut().unwrap().remove("img_path");
        std::fs::write(ocr.join("001.json"), page.to_string()).unwrap();
        std::fs::write(ocr.join("002.json"), "{").unwrap();
        let volume = read_folder(&dir.path().join("_ocr/vol 1")).unwrap();
        assert_eq!(volume.volume, "vol 1");
        assert_eq!(
            volume.matched(&["ch 1/001.jpg", "ch 1/002.jpg"]),
            [Some(0), None]
        );
        assert_eq!(bubbles(&volume, (1000, 1500)).unwrap().len(), 2);
    }
}
