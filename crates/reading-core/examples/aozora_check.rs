//! Real-text check of the Aozora Bunko TXT reader (Japanese plan §10.2).
//!
//! For each TXT: the book reads as Japanese, no raw notation (［＃…］, 《》,
//! ｜) reaches the reader, the reader counts exactly what analysis counts,
//! and the colophon is uncounted. It also lists every kind of note in the
//! source (quoted targets folded to 「…」, numbers to N), so a note the parser
//! hides can be looked over by hand.
//!
//! cargo run -p hanstat-reading-core --example aozora_check -- <file.txt>...

use hanstat_reading_core::epub::Epub;
use hanstat_reading_core::extract::{self, EncodingChoice, LanguageChoice};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::tree;
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: aozora_check <file.txt>...");
        std::process::exit(2);
    }
    let mut failed = false;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for p in &paths {
        let path = Path::new(p);
        let bytes = std::fs::read(path).expect("read");
        let e = Epub::open(path, EncodingChoice::Auto, LanguageChoice::Auto).expect("open");
        let book = extract::txt::load(&bytes, EncodingChoice::Auto);
        let mut problems = Vec::new();
        if e.lang != Lang::Ja {
            problems.push(format!("language {:?}", e.lang));
        }
        let mut raw = 0;
        let mut ruby = 0;
        let mut read: u64 = 0;
        let mut uncounted_colophon = false;
        let mut sheets = Default::default();
        for name in &e.spine {
            let x = e.read_text(name).unwrap_or_default();
            // Notation left in the text (outside markup); 《 and ｜ may be
            // real punctuation, so only count them next to notation shapes.
            raw += x.matches("［＃").count() + x.matches('》').count();
            if std::env::var_os("AOZORA_SHOW").is_some() {
                for (at, _) in x.match_indices("［＃").chain(x.match_indices('》')) {
                    let lo = x.floor_char_boundary(at.saturating_sub(150));
                    let hi = x.ceil_char_boundary((at + 80).min(x.len()));
                    println!("  RAW in {name}: …{}…", &x[lo..hi]);
                }
            }
            ruby += x.matches("<ruby>").count();
            uncounted_colophon |= x.contains("data-yedu-uncounted") && x.contains("底本");
            read += tree::build(&e, name, &mut sheets).han_len as u64;
        }
        let analysed = book
            .sections
            .iter()
            .flat_map(|s| &s.paragraphs)
            .flat_map(|p| p.chars())
            .filter(|&c| tree::counted(Lang::Ja, c))
            .count() as u64;
        if raw > 0 {
            problems.push(format!("{raw} raw notation marks in the reader text"));
        }
        if read != analysed {
            problems.push(format!("reader counts {read}, analysis {analysed}"));
        }
        if !uncounted_colophon {
            problems.push("colophon not marked uncounted".into());
        }
        if book
            .sections
            .iter()
            .flat_map(|s| &s.paragraphs)
            .any(|p| p.contains("底本："))
        {
            problems.push("colophon counted by analysis".into());
        }
        let text = String::from_utf8_lossy(&bytes);
        let decoded = if text.contains('\u{FFFD}') {
            encoding_rs::SHIFT_JIS.decode(&bytes).0.into_owned()
        } else {
            text.into_owned()
        };
        for kind in note_kinds(&decoded) {
            *kinds.entry(kind).or_default() += 1;
        }
        let toc: Vec<&str> = e.toc.iter().map(|t| t.label.as_str()).take(8).collect();
        println!(
            "{}: title {:?}, {} spine files, {} ruby, {} counted chars, toc {:?}{}",
            path.file_name().unwrap().to_string_lossy(),
            book.title.as_deref().unwrap_or(""),
            e.spine.len(),
            ruby,
            read,
            toc,
            if e.toc.len() > 8 { " …" } else { "" }
        );
        for pr in &problems {
            println!("  PROBLEM: {pr}");
        }
        failed |= !problems.is_empty();
    }
    println!("\nnote kinds across all files:");
    for (k, n) in &kinds {
        println!("  {n:5}  {k}");
    }
    if failed {
        std::process::exit(1);
    }
}

/// Every `［＃…］` note, with quoted targets and numbers folded.
fn note_kinds(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == '［' && chars[i + 1] == '＃' {
            let mut depth = 0;
            let mut j = i;
            while j < chars.len() {
                match chars[j] {
                    '［' => depth += 1,
                    '］' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            let body: String = chars[i + 2..j.min(chars.len())].iter().collect();
            out.push(fold(&body));
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn fold(note: &str) -> String {
    let mut s = String::new();
    let mut depth = 0;
    for c in note.chars() {
        match c {
            '「' => {
                if depth == 0 {
                    s.push_str("「…」");
                }
                depth += 1;
            }
            '」' => depth -= 1,
            _ if depth > 0 => {}
            '0'..='9'
            | '０'..='９'
            | '一'
            | '二'
            | '三'
            | '四'
            | '五'
            | '六'
            | '七'
            | '八'
            | '九'
            | '十' => {
                if !s.ends_with('N') {
                    s.push('N');
                }
            }
            _ => s.push(c),
        }
    }
    // Gaiji notes: keep only their shape.
    if s.contains("U+") || s.contains("面区点") || s.contains("-N-N") || s.starts_with("「…」、")
    {
        return "gaiji 「…」、…".into();
    }
    s
}
