//! The font files that can show Chinese, Korean, or Japanese, for the
//! reader's font choice on Android: the system's, downloaded ones and the
//! user's own.
//!
//! Uses the shared OpenType table reader in [`hanstat_reading_core::fonts`].

use hanstat_media::models::Unpack;
use hanstat_reading_core::fonts as core_fonts;
use std::collections::BTreeMap;
use std::path::Path;

/// One face of a family: a file, and its index in a collection.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontFaceInfo {
    pub path: String,
    pub index: u32,
    pub weight: u16,
    pub italic: bool,
    /// The weight axis' range of a variable face; both 0 without one.
    pub axis_min: u16,
    pub axis_max: u16,
    /// Upright named weight instances from OpenType `fvar` (sorted, distinct).
    pub named_weights: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontFamilyInfo {
    /// The English (or first) family name: what settings store.
    pub name: String,
    /// The Chinese name, if the font has one that differs.
    pub local: Option<String>,
    /// It draws Chinese (a face has 我的国 or 我的國).
    pub chinese: bool,
    /// It draws Hangul (a face has 가한글).
    pub hangul: bool,
    /// It is a Japanese face (kana present + Japanese region/code page 932).
    pub japanese: bool,
    /// It draws Latin book text (English, German, French accented letters & quotes).
    pub latin: bool,
    pub faces: Vec<FontFaceInfo>,
}

/// The families of the font `paths` that draw Chinese, Hangul, or Japanese,
/// by name (case folded), sorted by name. Unreadable files are skipped.
#[uniffi::export]
pub fn scan_font_files(paths: Vec<String>) -> Vec<FontFamilyInfo> {
    let mut by_name: BTreeMap<String, FontFamilyInfo> = BTreeMap::new();
    for path in paths {
        for parsed in core_fonts::read_faces(Path::new(&path)).unwrap_or_default() {
            let (axis_min, axis_max, named_weights) = match parsed.fvar {
                Some(fw) => (fw.min, fw.max, fw.named_weights),
                None => (0, 0, Vec::new()),
            };
            let face = FontFaceInfo {
                path: path.clone(),
                index: parsed.index,
                weight: parsed.weight,
                italic: parsed.italic,
                axis_min,
                axis_max,
                named_weights,
            };
            let e = by_name
                .entry(parsed.names.primary.to_lowercase())
                .or_insert_with(|| FontFamilyInfo {
                    name: parsed.names.primary.clone(),
                    local: None,
                    chinese: false,
                    hangul: false,
                    japanese: false,
                    latin: false,
                    faces: Vec::new(),
                });
            if e.local.is_none() {
                e.local = parsed.names.local.filter(|l| *l != e.name);
            }
            e.chinese |= parsed.chinese;
            e.hangul |= parsed.hangul;
            e.japanese |= parsed.japanese;
            e.latin |= parsed.latin;
            if !e
                .faces
                .iter()
                .any(|f| f.path == face.path && f.index == face.index)
            {
                e.faces.push(face);
            }
        }
    }
    by_name.into_values().collect()
}

/// One file of a downloadable font, pinned by size and SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontDownloadFile {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// The files to take out when this one is a zip; empty: it is the font itself.
    pub members: Vec<FontArchiveMember>,
}

/// One file inside a downloaded zip.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontArchiveMember {
    pub path: String,
    pub name: String,
    pub size: u64,
}

/// A font the reader offers to download, from its author's own release.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FontDownload {
    /// Stable id: the download folder's name and the preview's
    /// (`font_preview_<id with _ for ->.png`).
    pub id: String,
    /// The family name the files carry (what the scan finds).
    pub family: String,
    /// The name shown, with its Chinese, Japanese, or Korean name.
    pub label: String,
    /// Language code: `"zh"`, `"ko"`, `"ja"`, `"en"`, `"de"`, or `"fr"`.
    pub lang: String,
    pub serif: bool,
    /// One line on what it is.
    pub note: String,
    /// Sample text for the preview, in the font's script.
    pub sample: String,
    pub licence: String,
    pub homepage: String,
    pub files: Vec<FontDownloadFile>,
}

/// The downloadable fonts: 5 Chinese + 6 Japanese + 8 Korean, read directly from
/// the single canonical catalog in [`hanstat_media::models::FONT_DOWNLOADS`].
#[uniffi::export]
pub fn font_downloads() -> Vec<FontDownload> {
    hanstat_media::models::FONT_DOWNLOADS
        .iter()
        .map(|spec| FontDownload {
            id: spec.model.id.into(),
            family: spec.family.into(),
            label: spec.label.into(),
            lang: spec.lang.spec().tag.into(),
            serif: spec.serif,
            note: spec.note.into(),
            sample: spec.sample.into(),
            licence: spec.model.licence.into(),
            homepage: spec.model.homepage.into(),
            files: spec
                .model
                .files
                .iter()
                .filter(|f| !f.name.ends_with(".txt") && !f.name.contains("ExtraBold"))
                .map(|f| FontDownloadFile {
                    name: f.name.into(),
                    url: f.url.into(),
                    size: f.size,
                    sha256: f.sha256.into(),
                    members: match f.unpack {
                        Unpack::Zip(members) => members
                            .iter()
                            .map(|m| FontArchiveMember {
                                path: m.path.into(),
                                name: m.name.into(),
                                size: m.size,
                            })
                            .collect(),
                        Unpack::Keep => Vec::new(),
                        Unpack::TarGz(_) | Unpack::ZipFolder { .. } => {
                            unreachable!("{}: the phone unpacks plain zips only", f.name)
                        }
                    },
                })
                .collect(),
        })
        .collect()
}

#[uniffi::export]
pub fn font_weight_display_name(weight: u16) -> String {
    core_fonts::weight_display_name(weight)
}

#[uniffi::export]
pub fn font_snap_weight(available: Vec<u16>, target: u16) -> u16 {
    core_fonts::snap_weight(&available, target)
}

#[uniffi::export]
pub fn font_fits_language_family(
    name: String,
    chinese: bool,
    hangul: bool,
    japanese: bool,
    latin: bool,
    lang: String,
) -> bool {
    let lang = hanstat_reading_core::lang::Lang::from_code(&lang)
        .unwrap_or(hanstat_reading_core::lang::Lang::Zh);
    core_fonts::fits_language_family_full(&name, chinese, hangul, japanese, latin, lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zipped_fonts_name_the_files_to_take_out() {
        let all = font_downloads();
        let amaron = all.iter().find(|d| d.family == "Amaron").unwrap();
        let names: Vec<_> = amaron.files[0].members.iter().map(|m| &m.name).collect();
        assert!(names.iter().any(|n| *n == "Amaron-BoldItalic.ttf"));
        let zipped = |f: &FontDownloadFile| f.name.ends_with(".zip");
        assert!(
            all.iter()
                .flat_map(|d| &d.files)
                .all(|f| zipped(f) != f.members.is_empty())
        );
    }

    /// Windows' own CJK fonts, when the test runs there: Microsoft YaHei
    /// draws Chinese, Malgun Gothic Hangul; Arial neither.
    #[test]
    fn scans_system_cjk_fonts_on_windows() {
        let Some(windir) = std::env::var_os("WINDIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(windir).join("Fonts");
        let paths: Vec<String> = ["msyh.ttc", "malgun.ttf", "arial.ttf"]
            .iter()
            .map(|f| dir.join(f))
            .filter(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if paths.len() < 3 {
            return;
        }
        let fams = scan_font_files(paths);
        let yahei = fams
            .iter()
            .find(|f| f.name == "Microsoft YaHei")
            .expect("YaHei");
        assert!(yahei.chinese);
        assert_eq!(yahei.local.as_deref(), Some("微软雅黑"));
        let malgun = fams
            .iter()
            .find(|f| f.name == "Malgun Gothic")
            .expect("Malgun");
        assert!(malgun.hangul);
        let arial = fams.iter().find(|f| f.name == "Arial").expect("Arial");
        assert!(arial.latin);
        assert!(!arial.chinese && !arial.hangul && !arial.japanese);
    }

    #[test]
    fn unreadable_files_are_skipped() {
        assert!(scan_font_files(vec!["/no/such/font.ttf".into()]).is_empty());
    }

    #[test]
    fn fvar_extracts_only_upright_named_weights() {
        // Minimal synthetic OpenType fvar table with 2 axes (wght 100..900, ital 0..1)
        // and 3 named instances: Light 300 upright, Regular 400 italic (skipped), Bold 700 upright.
        let mut t = Vec::new();
        // header (16 bytes): major=1, minor=0, offsetToAxes=16, reserved=2,
        // axisCount=2, axisSize=20, instanceCount=3, instanceSize=12 (4 + 2*4)
        t.extend_from_slice(&1u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&16u16.to_be_bytes());
        t.extend_from_slice(&2u16.to_be_bytes());
        t.extend_from_slice(&2u16.to_be_bytes());
        t.extend_from_slice(&20u16.to_be_bytes());
        t.extend_from_slice(&3u16.to_be_bytes());
        t.extend_from_slice(&12u16.to_be_bytes());
        // axis 0: wght [100, 400, 900]
        t.extend_from_slice(b"wght");
        t.extend_from_slice(&(100i32 << 16).to_be_bytes());
        t.extend_from_slice(&(400i32 << 16).to_be_bytes());
        t.extend_from_slice(&(900i32 << 16).to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&256u16.to_be_bytes());
        // axis 1: ital [0, 0, 1]
        t.extend_from_slice(b"ital");
        t.extend_from_slice(&0i32.to_be_bytes());
        t.extend_from_slice(&0i32.to_be_bytes());
        t.extend_from_slice(&(1i32 << 16).to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&257u16.to_be_bytes());
        // instance 0: wght=300, ital=0
        t.extend_from_slice(&258u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&(300i32 << 16).to_be_bytes());
        t.extend_from_slice(&0i32.to_be_bytes());
        // instance 1: wght=400, ital=1 (italic -> excluded)
        t.extend_from_slice(&259u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&(400i32 << 16).to_be_bytes());
        t.extend_from_slice(&(1i32 << 16).to_be_bytes());
        // instance 2: wght=700, ital=0
        t.extend_from_slice(&260u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&(700i32 << 16).to_be_bytes());
        t.extend_from_slice(&0i32.to_be_bytes());

        let fw = core_fonts::fvar_weight_info(&t).expect("fvar parsed");
        assert_eq!((fw.min, fw.max), (100, 900));
        assert_eq!(fw.named_weights, vec![300, 700]);
    }
}

/// The download list's previews: each font's label and sample drawn in the
/// font itself, as white-on-clear PNGs the app tints with the page's ink
/// (`android/app/src/main/assets/font-previews/<id>.png`, 4 px per dp).
///
/// `HANSTAT_FONT_DIR` holds `<id>/<file>` for every download (the
/// `list_font_downloads` test prints the curl lines); `HANSTAT_FONT_PREVIEW_OUT`
/// is where the PNGs go.
#[cfg(test)]
mod preview {
    use super::*;
    use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont, point};
    use std::path::PathBuf;

    /// Pixels per dp, and the sizes of the app's live rows (`ReaderFonts.kt`).
    const SCALE: f32 = 4.0;
    const LABEL_SP: f32 = 15.0;
    const SAMPLE_SP: f32 = 21.0;
    const MAX_WIDTH_DP: f32 = 330.0;
    /// Room for side bearings that reach past the advance (j, the last stop).
    const PAD: f32 = 6.0;

    #[test]
    #[ignore]
    fn list_font_downloads() {
        for d in font_downloads() {
            for f in &d.files {
                println!(
                    "mkdir -p {id} && curl -sSL -o {id}/{name} '{url}' && echo '{sha}  {id}/{name}' | sha256sum -c",
                    id = d.id,
                    name = f.name,
                    url = f.url,
                    sha = f.sha256
                );
            }
        }
    }

    #[test]
    #[ignore]
    fn render_download_previews() {
        let dir = PathBuf::from(std::env::var_os("HANSTAT_FONT_DIR").expect("HANSTAT_FONT_DIR"));
        let out = PathBuf::from(
            std::env::var_os("HANSTAT_FONT_PREVIEW_OUT").expect("HANSTAT_FONT_PREVIEW_OUT"),
        );
        std::fs::create_dir_all(&out).unwrap();
        for d in font_downloads() {
            let file = &d.files[0];
            let name = file.members.first().map_or(&file.name, |m| &m.name);
            let nested = dir.join(&d.id).join(name);
            let flat = dir.join(name);
            let path = if nested.exists() {
                nested
            } else if flat.exists() {
                flat
            } else {
                continue;
            };
            // The family the app looks for after the download is the one the file carries.
            let found = scan_font_files(vec![path.to_string_lossy().into_owned()]);
            assert!(
                found.iter().any(|f| {
                    f.name == d.family
                        && match d.lang.as_str() {
                            "ko" => f.hangul,
                            "ja" => f.japanese,
                            "en" | "de" | "fr" | "es" | "id" => f.latin,
                            _ => f.chinese,
                        }
                }),
                "{}: scan found {:?}",
                d.id,
                found
                    .iter()
                    .map(|f| (&f.name, &f.local))
                    .collect::<Vec<_>>()
            );
            let data = std::fs::read(&path).unwrap();
            let mut font = FontVec::try_from_vec(data).unwrap();
            // The weight text is read in: Source Sans 3's file opens at 200.
            font.set_variation(b"wght", 400.0);
            let png = render(
                &font,
                &[(&d.label, LABEL_SP * SCALE), (&d.sample, SAMPLE_SP * SCALE)],
            );
            std::fs::write(out.join(format!("{}.png", d.id)), png).unwrap();
        }
    }

    /// The scale for an em of `px` pixels, as Android's text size means
    /// (ab_glyph's `PxScale` is the ascent-to-descent height).
    fn em_scale(font: &FontVec, px: f32) -> PxScale {
        let upem = font.units_per_em().unwrap_or(1000.0);
        PxScale::from(px * font.height_unscaled() / upem)
    }

    /// Lines of text, one under the other, as a grey+alpha PNG.
    fn render(font: &FontVec, lines: &[(&str, f32)]) -> Vec<u8> {
        let max_w = (MAX_WIDTH_DP * SCALE) as usize;
        // A line too wide for the preview is set smaller, never cut off.
        let lines: Vec<(&str, f32)> = lines
            .iter()
            .map(|&(text, size)| {
                let sf = font.as_scaled(em_scale(font, size));
                let width: f32 = text.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum();
                (text, size * ((max_w as f32 - 2.0 * PAD) / width).min(1.0))
            })
            .collect();
        let lines = lines.as_slice();
        let mut rows: Vec<(f32, f32, f32)> = Vec::new(); // (size, top, ascent)
        let mut top = 0f32;
        let mut width = 0f32;
        for &(text, size) in lines {
            let sf = font.as_scaled(em_scale(font, size));
            let mut x = 0f32;
            let mut prev = None;
            for c in text.chars() {
                let id = sf.glyph_id(c);
                if let Some(p) = prev {
                    x += sf.kern(p, id);
                }
                x += sf.h_advance(id);
                prev = Some(id);
            }
            width = width.max(x);
            // Em-based lines, as Android sets text (a font's own ascent and
            // descent vary widely: Gowun Batang's are tall).
            rows.push((size, top, size * 0.95));
            top += size * 1.3;
        }
        let w = ((width + 2.0 * PAD).ceil() as usize).min(max_w);
        let h = top.ceil() as usize + 2;
        let mut alpha = vec![0u8; w * h];
        for (&(text, _), &(size, top, ascent)) in lines.iter().zip(&rows) {
            let scale = em_scale(font, size);
            let sf = font.as_scaled(scale);
            let mut x = PAD;
            let mut prev = None;
            for c in text.chars() {
                let id = sf.glyph_id(c);
                if let Some(p) = prev {
                    x += sf.kern(p, id);
                }
                let g = id.with_scale_and_position(scale, point(x, top + ascent));
                x += sf.h_advance(id);
                prev = Some(id);
                let Some(o) = font.outline_glyph(g) else {
                    continue;
                };
                let b = o.px_bounds();
                o.draw(|gx, gy, cov| {
                    let px = b.min.x as i64 + gx as i64;
                    let py = b.min.y as i64 + gy as i64;
                    if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                        let a = &mut alpha[py as usize * w + px as usize];
                        *a = (*a).max((cov.clamp(0.0, 1.0) * 255.0).round() as u8);
                    }
                });
            }
        }
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, w as u32, h as u32);
            enc.set_color(png::ColorType::GrayscaleAlpha);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::High);
            let mut wr = enc.write_header().unwrap();
            // HANSTAT_FONT_PREVIEW_GREY=0 draws black, to look at the PNGs.
            let grey = std::env::var("HANSTAT_FONT_PREVIEW_GREY")
                .ok()
                .and_then(|g| g.parse().ok())
                .unwrap_or(255u8);
            let data: Vec<u8> = alpha.iter().flat_map(|&a| [grey, a]).collect();
            wr.write_image_data(&data).unwrap();
        }
        buf
    }
}
