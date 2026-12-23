//! Chrome Screen AI, Google's closed text recognition library.
//!
//! 夜读 never ships it: the user downloads it from Google's server. The
//! interface is undocumented, so only the pinned version is ever loaded, and
//! only in the helper process. The calls follow Chromium's
//! `services/screen_ai/screen_ai_library_wrapper_impl.cc` (BSD-3-Clause) and
//! the messages its `chrome_screen_ai.proto`.

use crate::{CharBox, Line, Page, Reader, Rect, tiles};
use hanstat_reading_core::lang::Lang;
use libloading::{Library, Symbol};
use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The version whose interface this file was written for.
pub const VERSION: (u32, u32) = (153, 7);

#[cfg(windows)]
pub const LIBRARY: &str = "chrome_screen_ai.dll";
#[cfg(not(windows))]
pub const LIBRARY: &str = "libchromescreenai.so";

type FileSize = extern "C" fn(*const c_char) -> u32;
type FileContent = extern "C" fn(*const c_char, u32, *mut u8);

/// The models' folder: the library asks for its files through callbacks
/// that carry no context.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

fn model_path(name: *const c_char) -> Option<PathBuf> {
    if name.is_null() {
        return None;
    }
    let name = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
    let relative = Path::new(name);
    relative
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
        .then(|| FOLDER.get().map(|f| f.join(relative)))?
}

extern "C" fn file_size(name: *const c_char) -> u32 {
    model_path(name)
        .and_then(|p| std::fs::metadata(p).ok())
        .map_or(0, |m| u32::try_from(m.len()).unwrap_or(0))
}

extern "C" fn file_content(name: *const c_char, size: u32, buffer: *mut u8) {
    let Some(bytes) = model_path(name).and_then(|p| std::fs::read(p).ok()) else {
        return;
    };
    if !buffer.is_null() {
        let n = bytes.len().min(size as usize);
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, n) };
    }
}

/// Skia's `SkBitmap` as the library reads it: an `SkPixmap` behind a pointer
/// it does not follow. The spare words keep later fields inside our memory.
#[repr(C)]
struct Bitmap {
    pixel_ref: *mut c_void,
    pixels: *const u8,
    row_bytes: usize,
    color_space: *mut c_void,
    color_type: i32,
    alpha_type: i32,
    width: i32,
    height: i32,
    spare: [usize; 4],
}

/// `kRGBA_8888_SkColorType`, `kOpaque_SkAlphaType`.
const RGBA_8888: i32 = 4;
const OPAQUE: i32 = 1;

pub struct ScreenAi {
    library: Library,
    max_side: u32,
}

impl ScreenAi {
    pub fn new(folder: &Path) -> Result<Self, String> {
        FOLDER
            .set(folder.to_owned())
            .map_err(|_| "Screen AI is already loaded")?;
        let path = folder.join(LIBRARY);
        unsafe {
            let library = Library::new(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let version: Symbol<unsafe extern "C" fn(*mut u32, *mut u32)> =
                symbol(&library, "GetLibraryVersion")?;
            let (mut major, mut minor) = (0, 0);
            version(&mut major, &mut minor);
            if (major, minor) != VERSION {
                return Err(format!(
                    "Screen AI is version {major}.{minor}, not {}.{}",
                    VERSION.0, VERSION.1
                ));
            }
            let files: Symbol<unsafe extern "C" fn(FileSize, FileContent)> =
                symbol(&library, "SetFileContentFunctions")?;
            files(file_size, file_content);
            let init: Symbol<unsafe extern "C" fn() -> bool> =
                symbol(&library, "InitOCRUsingCallback")?;
            if !init() {
                return Err("Screen AI could not load its models".to_owned());
            }
            let side: Symbol<unsafe extern "C" fn() -> u32> =
                symbol(&library, "GetMaxImageDimension")?;
            let max_side = side();
            // Checked now, so that a page never fails on a missing function.
            symbol::<Perform>(&library, "PerformOCR")?;
            symbol::<Free>(&library, "FreeLibraryAllocatedCharArray")?;
            Ok(Self { library, max_side })
        }
    }

    pub fn max_side(&self) -> u32 {
        self.max_side
    }

    pub fn read(&mut self, page: &Page, lang: Lang) -> Result<Vec<Line>, String> {
        tiles::read(self, page, lang)
    }
}

type Perform = unsafe extern "C" fn(*const Bitmap, *mut u32) -> *mut u8;
type Free = unsafe extern "C" fn(*mut u8);

unsafe fn symbol<'a, T>(library: &'a Library, name: &str) -> Result<Symbol<'a, T>, String> {
    unsafe { library.get(name.as_bytes()) }.map_err(|e| format!("{name}: {e}"))
}

impl Reader for ScreenAi {
    fn read_tile(&mut self, page: &Page, _: Lang) -> Result<Vec<Line>, String> {
        let mut rgba = Vec::with_capacity(page.rgb.len() / 3 * 4);
        for px in page.rgb.as_chunks::<3>().0 {
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        let bitmap = Bitmap {
            pixel_ref: std::ptr::null_mut(),
            pixels: rgba.as_ptr(),
            row_bytes: page.width as usize * 4,
            color_space: std::ptr::null_mut(),
            color_type: RGBA_8888,
            alpha_type: OPAQUE,
            width: page.width as i32,
            height: page.height as i32,
            spare: [0; 4],
        };
        let message = unsafe {
            let perform: Symbol<Perform> = symbol(&self.library, "PerformOCR")?;
            let free: Symbol<Free> = symbol(&self.library, "FreeLibraryAllocatedCharArray")?;
            let mut length = 0u32;
            let data = perform(&bitmap, &mut length);
            if data.is_null() {
                return Err("Screen AI could not read the page".to_owned());
            }
            let bytes = std::slice::from_raw_parts(data, length as usize).to_vec();
            free(data);
            bytes
        };
        lines(&message).ok_or_else(|| "Screen AI's answer could not be read".to_owned())
    }
}

// ------------------------------------------------------------ the answer

/// One field of a protobuf message.
enum Value<'a> {
    Number(u64),
    Fixed32(u32),
    Bytes(&'a [u8]),
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            value |= u64::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    /// The next field, or `Some(None)` at the end. `None`: malformed.
    fn next(&mut self) -> Option<Option<(u64, Value<'a>)>> {
        if self.0.is_empty() {
            return Some(None);
        }
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Value::Number(self.varint()?),
            1 => {
                self.take(8)?;
                Value::Number(0)
            }
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.take(n)?)
            }
            5 => Value::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().ok()?)),
            _ => return None,
        };
        Some(Some((key >> 3, value)))
    }
}

#[derive(Default)]
struct Symbolised {
    text: String,
    rect: Rect,
}

fn lines(message: &[u8]) -> Option<Vec<Line>> {
    let mut out = Vec::new();
    let mut fields = Fields(message);
    while let Some((number, value)) = fields.next()? {
        if let (2, Value::Bytes(b)) = (number, value)
            && let Some(line) = line(b)?
        {
            out.push(line);
        }
    }
    Some(out)
}

fn line(message: &[u8]) -> Option<Option<Line>> {
    let mut symbols: Vec<Symbolised> = Vec::new();
    let mut rect = Rect::default();
    let mut text = String::new();
    let mut vertical = false;
    let mut score = 0.0;
    let mut fields = Fields(message);
    while let Some((number, value)) = fields.next()? {
        match (number, value) {
            (1, Value::Bytes(b)) => word(b, &mut symbols)?,
            (2, Value::Bytes(b)) => rect = bounds(b)?,
            (3, Value::Bytes(b)) => text = String::from_utf8_lossy(b).into_owned(),
            (7, Value::Number(n)) => vertical = n == 3,
            (10, Value::Fixed32(v)) => score = f32::from_bits(v),
            _ => {}
        }
    }
    let text = text.trim_end().to_owned();
    if text.is_empty() {
        return Some(None);
    }
    // The line's own text has the spaces, the symbols have the places.
    let mut chars = Vec::with_capacity(symbols.len());
    let mut at = 0;
    for s in symbols.iter().filter(|s| !s.text.trim().is_empty()) {
        let Some(found) = text[at..].find(&s.text) else {
            continue;
        };
        // Further on is another occurrence: this symbol is not in the text.
        if text[at..at + found]
            .chars()
            .filter(|c| !c.is_whitespace())
            .count()
            > 2
        {
            continue;
        }
        let start = at + found;
        at = start + s.text.len();
        chars.push(CharBox {
            start: start as u32,
            end: at as u32,
            rect: s.rect,
        });
    }
    if let Some(all) = chars.iter().map(|c| c.rect).reduce(|a, b| a.union(&b)) {
        rect = all;
    }
    Some(Some(Line {
        text,
        rect,
        vertical,
        score,
        chars,
    }))
}

fn word(message: &[u8], symbols: &mut Vec<Symbolised>) -> Option<()> {
    let mut fields = Fields(message);
    while let Some((number, value)) = fields.next()? {
        if let (1, Value::Bytes(b)) = (number, value) {
            let mut s = Symbolised::default();
            let mut inner = Fields(b);
            while let Some((number, value)) = inner.next()? {
                match (number, value) {
                    (1, Value::Bytes(b)) => s.rect = bounds(b)?,
                    (2, Value::Bytes(b)) => s.text = String::from_utf8_lossy(b).into_owned(),
                    _ => {}
                }
            }
            symbols.push(s);
        }
    }
    Some(())
}

/// A `Rect` message: a corner, a size, and a turn in degrees about that
/// corner. Turned text gets the upright box around it.
fn bounds(message: &[u8]) -> Option<Rect> {
    let (mut x, mut y, mut w, mut h, mut angle) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut fields = Fields(message);
    while let Some((number, value)) = fields.next()? {
        match (number, value) {
            // int32: negative numbers arrive sign-extended to 64 bits.
            (1, Value::Number(n)) => x = n as i64 as f32,
            (2, Value::Number(n)) => y = n as i64 as f32,
            (3, Value::Number(n)) => w = n as i64 as f32,
            (4, Value::Number(n)) => h = n as i64 as f32,
            (5, Value::Fixed32(v)) => angle = f32::from_bits(v),
            _ => {}
        }
    }
    if angle.abs() < 0.5 {
        return Some(Rect::new(x, y, x + w, y + h));
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)]
        .map(|(dx, dy)| (x + dx * cos - dy * sin, y + dx * sin + dy * cos));
    let mut r = Rect::new(f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (cx, cy) in corners {
        r = r.union(&Rect::new(cx, cy, cx, cy));
    }
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(number: u64, bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![(number << 3 | 2) as u8];
        let mut n = bytes.len();
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
        out.extend_from_slice(bytes);
        out
    }

    fn rect(x: u8, y: u8, w: u8, h: u8) -> Vec<u8> {
        vec![0x08, x, 0x10, y, 0x18, w, 0x20, h]
    }

    fn symbol(text: &str, x: u8) -> Vec<u8> {
        field(
            1,
            &[field(1, &rect(x, 2, 10, 12)), field(2, text.as_bytes())].concat(),
        )
    }

    #[test]
    fn a_line_keeps_its_spaces_and_each_characters_place() {
        let word1 = field(1, &[symbol("a", 0), symbol("b", 10)].concat());
        let word2 = field(1, &symbol("c", 30));
        let mut l = [
            word1,
            word2,
            field(2, &rect(0, 0, 40, 14)),
            field(3, b"ab c"),
        ]
        .concat();
        l.extend([0x38, 3, 0x55]);
        l.extend(0.75f32.to_le_bytes());
        let lines = lines(&field(2, &l)).unwrap();
        assert_eq!(lines.len(), 1);
        let l = &lines[0];
        assert_eq!((l.text.as_str(), l.vertical, l.score), ("ab c", true, 0.75));
        let places: Vec<_> = l
            .chars
            .iter()
            .map(|c| (c.start, c.end, c.rect.x0))
            .collect();
        assert_eq!(places, [(0, 1, 0.0), (1, 2, 10.0), (3, 4, 30.0)]);
    }

    #[test]
    fn broken_answers_are_refused() {
        assert!(lines(&[0x12, 0x40, 1, 2]).is_none());
        assert!(lines(&[0xFF; 12]).is_none());
        assert_eq!(lines(&[]), Some(Vec::new()));
    }

    #[test]
    fn a_turned_box_becomes_the_upright_box_around_it() {
        let mut m = rect(50, 10, 20, 10);
        m.push(0x2D);
        m.extend(90.0f32.to_le_bytes());
        let r = bounds(&m).unwrap();
        assert!(
            (r.x0 - 40.0).abs() < 0.01 && (r.x1 - 50.0).abs() < 0.01,
            "{r:?}"
        );
        assert!(
            (r.y0 - 10.0).abs() < 0.01 && (r.y1 - 30.0).abs() < 0.01,
            "{r:?}"
        );
    }
}
