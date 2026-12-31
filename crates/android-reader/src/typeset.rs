//! Paragraph composition for the Android reader: the shared East Asian
//! composer ([`hanstat_reading_core::typeset`], also the desktop's). Kotlin
//! measures the cells (Paint widths, punctuation ink probes) and draws.
//!
//! These are plain JNI entry points (`NativeTypeset` in Kotlin), called once
//! per paragraph: primitive arrays in, one array out. Through UniFFI each call
//! cost several JNA structures and buffer round trips, which made a chapter's
//! layout 3–4× slower than the Kotlin composer this replaced.

use hanstat_reading_core::typeset::{
    self as ts, Align, Cell, KoBreaks, KoIndent, PunctRoom, ScriptLang, VerticalRun,
};
use hanstat_reading_core::uax50;

fn script_lang_from_i32(v: i32) -> ScriptLang {
    match v {
        0 => ScriptLang::ZhHans,
        1 => ScriptLang::ZhHant,
        2 => ScriptLang::Ja,
        4 => ScriptLang::Latin,
        _ => ScriptLang::Ko,
    }
}

/// Reads a Java array into a Vec (`get` is the matching `Get*ArrayRegion`).
unsafe fn read_array<T: Default + Clone>(
    env: *mut jni_sys::JNIEnv,
    array: jni_sys::jarray,
    get: unsafe extern "system" fn(
        *mut jni_sys::JNIEnv,
        jni_sys::jarray,
        jni_sys::jsize,
        jni_sys::jsize,
        *mut T,
    ),
) -> Vec<T> {
    if array.is_null() {
        return Vec::new();
    }
    // SAFETY: `env` is the calling thread's JNIEnv and `array` a live local
    // reference of the matching element type, from the JVM.
    unsafe {
        let len = ((**env).v1_1.GetArrayLength)(env, array).max(0);
        let mut out = vec![T::default(); len as usize];
        get(env, array, 0, len, out.as_mut_ptr());
        out
    }
}

/// JNI: `NativeTypeset.compose`. `cps`, `widths`, `ems`, `punctL`, `punctR` (one per
/// cell: left/top and right/bottom squeezable blank room); `keep` cell `start, end` pairs;
/// `korean` -1 none, 0 Auto, 1 Syllables, 2 Words; `flags` bit 0 squeeze, 1
/// Latin gap, 2 justify, 3 Japanese; `align` 0 start, 1 centre, 2 end. Returns
/// `[lineCount, (start, end, next, x0, width) per line, (x, sqL, sqR, space,
/// gap) per cell]` (indices as floats, exact below 2^24).
///
/// # Safety
/// Called by the JVM with a valid `JNIEnv` and arrays of the declared types.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn Java_io_github_caocaochan_hanstat_NativeTypeset_compose(
    env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    cps: jni_sys::jintArray,
    widths: jni_sys::jfloatArray,
    ems: jni_sys::jfloatArray,
    punct_l: jni_sys::jfloatArray,
    punct_r: jni_sys::jfloatArray,
    keep: jni_sys::jintArray,
    width: jni_sys::jfloat,
    indent: jni_sys::jfloat,
    em: jni_sys::jfloat,
    korean: jni_sys::jint,
    flags: jni_sys::jint,
    align: jni_sys::jint,
) -> jni_sys::jfloatArray {
    // SAFETY: see the function's contract.
    unsafe {
        let get_i = (**env).v1_1.GetIntArrayRegion;
        let get_f = (**env).v1_1.GetFloatArrayRegion;
        let cps: Vec<i32> = read_array(env, cps, get_i);
        let widths: Vec<f32> = read_array(env, widths, get_f);
        let ems: Vec<f32> = read_array(env, ems, get_f);
        let punct_l: Vec<f32> = read_array(env, punct_l, get_f);
        let punct_r: Vec<f32> = read_array(env, punct_r, get_f);
        let keep: Vec<i32> = read_array(env, keep, get_i);
        let out = compose_flat(
            &cps, &widths, &ems, &punct_l, &punct_r, &keep, width, indent, em, korean, flags, align,
        );
        let array = ((**env).v1_1.NewFloatArray)(env, out.len() as jni_sys::jsize);
        if !array.is_null() {
            ((**env).v1_1.SetFloatArrayRegion)(
                env,
                array,
                0,
                out.len() as jni_sys::jsize,
                out.as_ptr(),
            );
        }
        array
    }
}

/// [`Java_io_github_caocaochan_hanstat_NativeTypeset_compose`] without the JVM.
#[allow(clippy::too_many_arguments)]
fn compose_flat(
    cps: &[i32],
    widths: &[f32],
    ems: &[f32],
    punct_l: &[f32],
    punct_r: &[f32],
    keep: &[i32],
    width: f32,
    indent: f32,
    em: f32,
    korean: i32,
    flags: i32,
    align: i32,
) -> Vec<f32> {
    let cells: Vec<Cell> = (0..cps.len())
        .map(|i| {
            let pl = punct_l.get(i).copied().unwrap_or(0.0).max(0.0);
            let pr = punct_r.get(i).copied().unwrap_or(0.0).max(0.0);
            Cell {
                ch: char::from_u32(cps[i] as u32).unwrap_or('\u{FFFD}'),
                w: widths.get(i).copied().unwrap_or(0.0),
                em: ems.get(i).copied().unwrap_or(em),
                punct: (pl > 0.0 || pr > 0.0).then_some(PunctRoom {
                    left: pl,
                    right: pr,
                }),
            }
        })
        .collect();
    let keep: Vec<std::ops::Range<usize>> = keep
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[a, b]| a.max(0) as usize..b.max(0) as usize)
        .collect();
    let out = ts::compose(
        &cells,
        width,
        indent,
        em,
        ts::Opts {
            korean: match korean {
                0 => Some(KoBreaks::Auto),
                1 => Some(KoBreaks::Syllables),
                2 => Some(KoBreaks::Words),
                _ => None,
            },
            japanese: flags & 8 != 0,
            latin: None,
            squeeze_punct: flags & 1 != 0,
            latin_gap: flags & 2 != 0,
            justify: flags & 4 != 0,
            align: match align {
                1 => Align::Center,
                2 => Align::End,
                _ => Align::Start,
            },
        },
        &keep,
    );
    let mut flat = Vec::with_capacity(1 + out.lines.len() * 5 + out.fits.len() * 5);
    flat.push(out.lines.len() as f32);
    for l in &out.lines {
        flat.extend([l.start as f32, l.end as f32, l.next as f32, l.x0, l.width]);
    }
    for f in &out.fits {
        flat.extend([f.x, f.sq_l, f.sq_r, f.space, f.gap]);
    }
    flat
}

/// JNI: `NativeTypeset.composeLatin`: shared Knuth–Plass Latin paragraph composer
/// (English, German, French) with `hypher` hyphenation, optical margin hanging,
/// French narrow no-break punctuation spacing, and German inward guillemets.
///
/// - `lang_code`: `0` = English, `1` = German, `2` = French, `3` = Spanish, `4` = Indonesian
/// - `hyphen_mode`: `0` = Auto, `1` = Manual, `2` = Off
/// - `flags`: bit 0 = justify, bit 1 = optical margins, bit 2 = fr-CA locale
/// - `align`: `0` = Start, `1` = Center, `2` = End
/// - Returns `[lineCount, (start, end, next, x0, width, hyphenated) per line, (x, sqL, sqR, space, gap) per cell]`.
///
/// # Safety
/// Called by the JVM with a valid `JNIEnv` and arrays of the declared types.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn Java_io_github_caocaochan_hanstat_NativeTypeset_composeLatin(
    env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    cps: jni_sys::jintArray,
    widths: jni_sys::jfloatArray,
    ems: jni_sys::jfloatArray,
    width: jni_sys::jfloat,
    indent: jni_sys::jfloat,
    em: jni_sys::jfloat,
    hyphen_w: jni_sys::jfloat,
    lang_code: jni_sys::jint,
    hyphen_mode: jni_sys::jint,
    flags: jni_sys::jint,
    align: jni_sys::jint,
) -> jni_sys::jfloatArray {
    // SAFETY: valid JNIEnv and primitive arrays from JVM.
    unsafe {
        let get_i = (**env).v1_1.GetIntArrayRegion;
        let get_f = (**env).v1_1.GetFloatArrayRegion;
        let cps: Vec<i32> = read_array(env, cps, get_i);
        let widths: Vec<f32> = read_array(env, widths, get_f);
        let ems: Vec<f32> = read_array(env, ems, get_f);
        let out = compose_latin_flat(
            &cps,
            &widths,
            &ems,
            width,
            indent,
            em,
            hyphen_w,
            lang_code,
            hyphen_mode,
            flags,
            align,
        );
        let array = ((**env).v1_1.NewFloatArray)(env, out.len() as jni_sys::jsize);
        if !array.is_null() {
            ((**env).v1_1.SetFloatArrayRegion)(
                env,
                array,
                0,
                out.len() as jni_sys::jsize,
                out.as_ptr(),
            );
        }
        array
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compose_latin_flat(
    cps: &[i32],
    widths: &[f32],
    ems: &[f32],
    width: f32,
    indent: f32,
    em: f32,
    hyphen_w: f32,
    lang_code: i32,
    hyphen_mode: i32,
    flags: i32,
    align: i32,
) -> Vec<f32> {
    use hanstat_reading_core::lang::Lang;
    use hanstat_reading_core::typeset::{HyphenationMode, LatinOpts};
    let lang = match lang_code {
        1 => Lang::De,
        2 => Lang::Fr,
        3 => Lang::Es,
        4 => Lang::Id,
        _ => Lang::En,
    };
    let hyphenate = match hyphen_mode {
        1 => HyphenationMode::Manual,
        2 => HyphenationMode::Off,
        _ => HyphenationMode::Auto,
    };
    let cells: Vec<Cell> = (0..cps.len())
        .map(|i| Cell {
            ch: char::from_u32(cps[i] as u32).unwrap_or('\u{FFFD}'),
            w: widths.get(i).copied().unwrap_or(0.0),
            em: ems.get(i).copied().unwrap_or(em),
            punct: None,
        })
        .collect();
    let out = ts::compose(
        &cells,
        width,
        indent,
        em,
        ts::Opts {
            korean: None,
            japanese: false,
            latin: Some(LatinOpts {
                lang,
                hyphenate,
                optical_margins: flags & 2 != 0,
                fr_canadian: flags & 4 != 0,
                hyphen_w,
            }),
            squeeze_punct: false,
            latin_gap: false,
            justify: flags & 1 != 0,
            align: match align {
                1 => Align::Center,
                2 => Align::End,
                _ => Align::Start,
            },
        },
        &[],
    );
    let mut flat = Vec::with_capacity(1 + out.lines.len() * 6 + out.fits.len() * 5);
    flat.push(out.lines.len() as f32);
    for l in &out.lines {
        flat.extend([
            l.start as f32,
            l.end as f32,
            l.next as f32,
            l.x0,
            l.width,
            if l.hyphenated { 1.0 } else { 0.0 },
        ]);
    }
    for f in &out.fits {
        flat.extend([f.x, f.sq_l, f.sq_r, f.space, f.gap]);
    }
    flat
}

/// JNI: `NativeTypeset.verticalRuns`: [`vertical_runs_bytes`] as an `int[]` of UTF-16 triples.
///
/// # Safety
/// Called by the JVM with a valid `JNIEnv` and a `String`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_caocaochan_hanstat_NativeTypeset_verticalRuns(
    env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    text: jni_sys::jstring,
) -> jni_sys::jintArray {
    // SAFETY: see the function's contract.
    unsafe {
        let len = ((**env).v1_1.GetStringLength)(env, text).max(0);
        let mut units = vec![0u16; len as usize];
        ((**env).v1_2.GetStringRegion)(env, text, 0, len, units.as_mut_ptr());
        let flat = vertical_runs_utf16(&units);
        let array = ((**env).v1_1.NewIntArray)(env, flat.len() as jni_sys::jsize);
        if !array.is_null() {
            ((**env).v1_1.SetIntArrayRegion)(
                env,
                array,
                0,
                flat.len() as jni_sys::jsize,
                flat.as_ptr(),
            );
        }
        array
    }
}

/// `start, end, kind` triples in UTF-16 units (kind 0 across, 1 sideways).
fn vertical_runs_utf16(units: &[u16]) -> Vec<i32> {
    let mut chars = Vec::with_capacity(units.len());
    let mut at = Vec::with_capacity(units.len() + 1);
    let mut u = 0i32;
    for c in char::decode_utf16(units.iter().copied()) {
        let c = c.unwrap_or('\u{FFFD}');
        at.push(u);
        u += c.len_utf16() as i32;
        chars.push(c);
    }
    at.push(u);
    ts::vertical_runs(&chars)
        .into_iter()
        .flat_map(|(r, kind)| {
            [
                at[r.start],
                at[r.end],
                i32::from(kind == VerticalRun::Sideways),
            ]
        })
        .collect()
}

/// JNI: `NativeTypeset.verticalPunctForm(cp, scriptLang, includeStops)` -> mapped code point, or `0`.
/// `scriptLang`: 0 = ZhHans, 1 = ZhHant, 2 = Ja, 3 = Ko.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_caocaochan_hanstat_NativeTypeset_verticalPunctForm(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    cp: jni_sys::jint,
    script_lang: jni_sys::jint,
    include_stops: jni_sys::jboolean,
) -> jni_sys::jint {
    let Some(ch) = char::from_u32(cp as u32) else {
        return 0;
    };
    ts::vertical_punct_form_for(ch, script_lang_from_i32(script_lang), include_stops)
        .map_or(0, |c| c as i32)
}

/// JNI: `NativeTypeset.verticalOrientation(cp)` -> UAX #50 `vo` (0=U, 1=R, 2=Tu, 3=Tr).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_caocaochan_hanstat_NativeTypeset_verticalOrientation(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    cp: jni_sys::jint,
) -> jni_sys::jint {
    let Some(ch) = char::from_u32(cp as u32) else {
        return 0;
    };
    i32::from(uax50::vo(ch).as_u8())
}

/// JNI: `NativeTypeset.isCornerVerticalPunct(cp)` -> true for `，、。`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_caocaochan_hanstat_NativeTypeset_isCornerVerticalPunct(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    cp: jni_sys::jint,
) -> jni_sys::jboolean {
    let ok = char::from_u32(cp as u32).is_some_and(ts::is_corner_vertical_punct);
    jni_sys::jboolean::from(ok)
}

/// JNI: `NativeTypeset.takesEmphasis(cp)` -> true when `cp` should receive CSS `text-emphasis`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_caocaochan_hanstat_NativeTypeset_takesEmphasis(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    cp: jni_sys::jint,
) -> jni_sys::jboolean {
    let ok = char::from_u32(cp as u32).is_some_and(ts::takes_emphasis);
    jni_sys::jboolean::from(ok)
}

/// JNI: `NativeTypeset.paraIndentEm` -> shared first-line indent in ems across JA/ZH/KO.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_io_github_caocaochan_hanstat_NativeTypeset_paraIndentEm(
    _env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    script_lang: jni_sys::jint,
    align: jni_sys::jint,
    own_indent: jni_sys::jboolean,
    indent_em: jni_sys::jfloat,
    has_indents: jni_sys::jboolean,
    first_cp: jni_sys::jint,
    ko_indent: jni_sys::jint,
    prev_is_body_para: jni_sys::jboolean,
) -> jni_sys::jfloat {
    let align = match align {
        1 => Align::Center,
        2 => Align::End,
        _ => Align::Start,
    };
    let ko_indent = match ko_indent {
        1 => KoIndent::AfterHeading,
        2 => KoIndent::EveryParagraph,
        _ => KoIndent::None,
    };
    let first_char = (first_cp > 0)
        .then(|| char::from_u32(first_cp as u32))
        .flatten();
    ts::para_indent_em(
        script_lang_from_i32(script_lang),
        align,
        own_indent,
        indent_em,
        has_indents,
        first_char,
        ko_indent,
        prev_is_body_para,
    )
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct RubyRunInput {
    pub b0: f32,
    pub b1: f32,
    pub advances: Vec<f32>,
    pub solid: bool,
    pub max_overhang_l: f32,
    pub max_overhang_r: f32,
}

/// JLREQ ruby font size (None when too small to read).
#[uniffi::export]
pub fn typeset_ruby_size(font_size: f32, gap: f32) -> Option<f32> {
    ts::ruby_size(font_size, gap)
}

/// Whether a ruby reading string is Latin/Pinyin (solid centered, >= 0.25 em inter-run gap).
#[uniffi::export]
pub fn typeset_is_pinyin_reading(reading: String) -> bool {
    ts::is_pinyin_reading(&reading)
}

/// CSS `text-transform` (1 upper, 2 lower, 3 capitalize, 4 full-width), as long as `text`.
#[uniffi::export]
pub fn typeset_text_transform(text: String, mode: u8) -> String {
    let out = hanstat_reading_core::chapter::apply_text_transform(&text, mode);
    if out.encode_utf16().count() == text.encode_utf16().count() {
        out
    } else {
        text
    }
}

/// The font size of a drop cap and its baseline below the top of the first line.
#[derive(Clone, Copy, Debug, uniffi::Record)]
pub struct DropCapSize {
    pub size: f32,
    pub baseline: f32,
}

#[uniffi::export]
pub fn typeset_drop_cap(
    ideographic: bool,
    lines: u32,
    line_height: f32,
    font_size: f32,
    baseline: f32,
) -> DropCapSize {
    let (size, baseline) = hanstat_reading_core::typeset::drop_cap(
        ideographic,
        lines as usize,
        line_height,
        font_size,
        baseline,
    );
    DropCapSize { size, baseline }
}

/// How many of a paragraph's remaining lines go on a page: [`ts::lines_for_page`].
#[uniffi::export]
pub fn typeset_lines_for_page(
    hyphens: Vec<bool>,
    fit: u32,
    first: bool,
    together: u32,
    page_empty: bool,
) -> u32 {
    ts::lines_for_page(&hyphens, fit as usize, first, together as usize, page_empty) as u32
}

/// Split ruby text proportionally across wrapped line widths.
#[uniffi::export]
pub fn typeset_split_ruby(text: String, widths: Vec<f32>) -> Vec<String> {
    ts::split_ruby(&text, &widths)
}

/// JLREQ 1:2:1 / CLREQ Pinyin ruby character placement with overhang & collision push.
#[uniffi::export]
pub fn typeset_place_ruby(runs: Vec<RubyRunInput>, lo: f32, hi: f32) -> Vec<Vec<f32>> {
    let core_runs: Vec<ts::RubyRun> = runs
        .into_iter()
        .map(|r| ts::RubyRun {
            b0: r.b0,
            b1: r.b1,
            advances: r.advances,
            solid: r.solid,
            max_overhang_l: if r.max_overhang_l < 0.0 {
                f32::INFINITY
            } else {
                r.max_overhang_l
            },
            max_overhang_r: if r.max_overhang_r < 0.0 {
                f32::INFINITY
            } else {
                r.max_overhang_r
            },
        })
        .collect();
    ts::place_ruby(&core_runs, lo, hi)
}

/// Shared 2D punctuation ink-bound squeeze room heuristic.
/// Returns `[left_room, right_room]` (`[0.0, 0.0]` when unsqueezable).
#[uniffi::export]
pub fn typeset_probe_punct_room_2d(
    cp: u32,
    cell: f32,
    font_px: f32,
    ink_lo: f32,
    ink_hi: f32,
) -> Vec<f32> {
    let Some(ch) = char::from_u32(cp) else {
        return vec![0.0, 0.0];
    };
    match ts::probe_punct_room_2d(ch, cell, font_px, ink_lo, ink_hi) {
        Some(r) => vec![r.left, r.right],
        None => vec![0.0, 0.0],
    }
}

/// Shared punctuation ink-bound squeeze room heuristic (1D compat wrapper).
/// Returns `> 0` for opening punct room, `< 0` for closing punct room, or `0.0` for none.
#[uniffi::export]
pub fn typeset_probe_punct_room(
    open: bool,
    cell: f32,
    font_px: f32,
    ink_lo: f32,
    ink_hi: f32,
) -> f32 {
    match ts::probe_punct_room(open, cell, font_px, ink_lo, ink_hi) {
        Some((true, room)) => room,
        Some((false, room)) => -room,
        None => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_compose_layout() {
        let cps: Vec<i32> = "他说：「好。」".chars().map(|c| c as i32).collect();
        let n = cps.len();
        let punct_l: Vec<f32> = "他说：「好。」"
            .chars()
            .map(|c| if c == '「' { 10.0 } else { 0.0 })
            .collect();
        let punct_r: Vec<f32> = "他说：「好。」"
            .chars()
            .map(|c| match c {
                '：' | '。' | '」' => 10.0,
                _ => 0.0,
            })
            .collect();
        let flat = compose_flat(
            &cps,
            &vec![20.0; n],
            &vec![20.0; n],
            &punct_l,
            &punct_r,
            &[],
            400.0,
            0.0,
            20.0,
            -1,
            7,
            0,
        );
        assert_eq!(flat[0], 1.0);
        assert_eq!(flat[1 + 4], 7.0 * 20.0 - 20.0);
        // ：「 share a blank: the colon loses its end half.
        assert_eq!(flat[1 + 5 + 2 * 5 + 2], 10.0);
        assert_eq!(flat.len(), 1 + 5 + n * 5);
    }

    #[test]
    fn vertical_runs_in_utf16() {
        // 𠀀 is two UTF-16 units.
        let units: Vec<u16> = "𠀀12時iOS".encode_utf16().collect();
        assert_eq!(vertical_runs_utf16(&units), [2, 4, 0, 5, 8, 1]);
    }
}
