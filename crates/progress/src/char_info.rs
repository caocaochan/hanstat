//! Bundled compact character reference tables for Chinese (CC-CEDICT + Make Me a
//! Hanzi) and Japanese (KANJIDIC2).
//!
//! Stored as sorted block-compressed zstd packs (`YCHR` v1) so binary size stays
//! small (~200–350 KB per language), startup cost is zero, permanent RAM usage is
//! zero, and single-character lookup decompresses only one small block (~50 µs).

use std::io::Write;

const MAGIC: &[u8; 4] = b"YCHR";
const VERSION: u8 = 1;
const KIND_ZH: u8 = 1;
const KIND_JA: u8 = 2;
/// Entries per compressed block. 1024 gives near-whole-file zstd compression
/// while bounding per-lookup decompression to ~60–90 KB (<0.15 ms).
pub const BLOCK_SIZE: usize = 1024;

static BUNDLED_ZH: &[u8] = include_bytes!("../data/chars-zh.zst");
static BUNDLED_JA: &[u8] = include_bytes!("../data/chars-ja.zst");

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZhReading {
    pub pinyin: String,
    pub gloss: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZhChar {
    pub strokes: u8,
    pub radical: String,
    pub components: String,
    pub etymology: String,
    pub counterparts: String,
    pub readings: Vec<ZhReading>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JaChar {
    pub strokes: u8,
    pub grade: u8,
    pub jlpt: u8,
    pub radical: u8,
    pub freq: u16,
    pub onyomi: Vec<String>,
    pub kunyomi: Vec<String>,
    pub meanings: Vec<String>,
}

/// Looks up bundled Chinese character info (CC-CEDICT + Make Me a Hanzi).
pub fn lookup_zh(c: char) -> Option<ZhChar> {
    let rec = find_record(BUNDLED_ZH, KIND_ZH, c as u32)?;
    decode_zh(&rec)
}

/// Looks up bundled Japanese kanji info (KANJIDIC2).
pub fn lookup_ja(c: char) -> Option<JaChar> {
    let rec = find_record(BUNDLED_JA, KIND_JA, c as u32)?;
    decode_ja(&rec)
}

/// Number of characters stored in the bundled Chinese pack.
pub fn count_zh() -> u32 {
    header_count(BUNDLED_ZH, KIND_ZH)
}

/// Number of characters stored in the bundled Japanese pack.
pub fn count_ja() -> u32 {
    header_count(BUNDLED_JA, KIND_JA)
}

fn header_count(pack: &[u8], expected_kind: u8) -> u32 {
    if pack.len() < 12 || &pack[0..4] != MAGIC || pack[4] != VERSION || pack[5] != expected_kind {
        return 0;
    }
    u32::from_le_bytes(pack[8..12].try_into().unwrap())
}

fn write_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(b: &[u8], pos: &mut usize) -> Option<u32> {
    let mut val = 0u32;
    let mut shift = 0u32;
    loop {
        let byte = *b.get(*pos)?;
        *pos += 1;
        val |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
        if shift >= 35 {
            return None;
        }
    }
}

fn read_u16(b: &[u8], pos: &mut usize) -> Option<u16> {
    let s = b.get(*pos..*pos + 2)?;
    *pos += 2;
    Some(u16::from_le_bytes(s.try_into().unwrap()))
}

fn read_str_u8(b: &[u8], pos: &mut usize) -> Option<String> {
    let len = *b.get(*pos)? as usize;
    *pos += 1;
    let s = b.get(*pos..*pos + len)?;
    *pos += len;
    std::str::from_utf8(s).ok().map(str::to_owned)
}

fn read_str_u16(b: &[u8], pos: &mut usize) -> Option<String> {
    let len = read_u16(b, pos)? as usize;
    let s = b.get(*pos..*pos + len)?;
    *pos += len;
    std::str::from_utf8(s).ok().map(str::to_owned)
}

fn write_str_u8(out: &mut Vec<u8>, s: &str) {
    let bytes = truncate_utf8(s, u8::MAX as usize);
    out.push(bytes.len() as u8);
    out.extend_from_slice(bytes);
}

fn write_str_u16(out: &mut Vec<u8>, s: &str) {
    let bytes = truncate_utf8(s, u16::MAX as usize);
    out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &[u8] {
    if s.len() <= max_bytes {
        return s.as_bytes();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s.as_bytes()[..end]
}

fn find_record(pack: &[u8], expected_kind: u8, target: u32) -> Option<Vec<u8>> {
    if pack.len() < 16 || &pack[0..4] != MAGIC || pack[4] != VERSION || pack[5] != expected_kind {
        return None;
    }
    let block_count = u16::from_le_bytes(pack[6..8].try_into().unwrap()) as usize;
    if block_count == 0 {
        return None;
    }
    let dir_start = 12usize;
    let dir_end = dir_start + block_count * 8 + 4;
    if pack.len() < dir_end {
        return None;
    }

    // Binary search for the last block with first_cp <= target.
    let block_first = |i: usize| -> u32 {
        let p = dir_start + i * 8;
        u32::from_le_bytes(pack[p..p + 4].try_into().unwrap())
    };
    if target < block_first(0) {
        return None;
    }
    let mut lo = 0usize;
    let mut hi = block_count;
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        if block_first(mid) <= target {
            lo = mid;
        } else {
            hi = mid;
        }
    }

    let block_offset = |i: usize| -> usize {
        if i == block_count {
            let p = dir_start + block_count * 8;
            u32::from_le_bytes(pack[p..p + 4].try_into().unwrap()) as usize
        } else {
            let p = dir_start + i * 8 + 4;
            u32::from_le_bytes(pack[p..p + 4].try_into().unwrap()) as usize
        }
    };
    let blocks = &pack[dir_end..];
    let start = block_offset(lo);
    let end = block_offset(lo + 1);
    let compressed = blocks.get(start..end)?;
    let raw = zstd::decode_all(compressed).ok()?;

    if raw.len() < 6 {
        return None;
    }
    let n = u16::from_le_bytes(raw[0..2].try_into().unwrap()) as usize;
    if n == 0 {
        return None;
    }
    let first_cp = u32::from_le_bytes(raw[2..6].try_into().unwrap());
    let mut pos = 6usize;

    // Scan delta-coded codepoints (stops early if target is absent).
    let mut cur = first_cp;
    let mut found = None;
    if cur == target {
        found = Some(0usize);
    }
    for i in 1..n {
        let delta = read_varint(&raw, &mut pos)?;
        cur = cur.checked_add(delta)?;
        if found.is_none() && cur == target {
            found = Some(i);
        }
    }
    let idx = found?;

    // Sum record lengths to locate the matching record slice.
    let mut rec_off = 0usize;
    let mut rec_len = 0usize;
    for i in 0..n {
        let len = read_varint(&raw, &mut pos)? as usize;
        if i < idx {
            rec_off += len;
        } else if i == idx {
            rec_len = len;
        }
    }
    let payload = raw.get(pos..)?;
    payload.get(rec_off..rec_off + rec_len).map(|s| s.to_vec())
}

fn encode_zh(c: &ZhChar) -> Vec<u8> {
    let mut out = Vec::with_capacity(96);
    out.push(c.strokes);
    write_str_u8(&mut out, &c.radical);
    write_str_u8(&mut out, &c.components);
    write_str_u16(&mut out, &c.etymology);
    write_str_u8(&mut out, &c.counterparts);
    let n = c.readings.len().min(u8::MAX as usize);
    out.push(n as u8);
    for r in c.readings.iter().take(n) {
        write_str_u8(&mut out, &r.pinyin);
        write_str_u16(&mut out, &r.gloss);
    }
    out
}

fn decode_zh(b: &[u8]) -> Option<ZhChar> {
    let mut pos = 0usize;
    let strokes = *b.get(pos)?;
    pos += 1;
    let radical = read_str_u8(b, &mut pos)?;
    let components = read_str_u8(b, &mut pos)?;
    let etymology = read_str_u16(b, &mut pos)?;
    let counterparts = read_str_u8(b, &mut pos)?;
    let count = *b.get(pos)? as usize;
    pos += 1;
    let mut readings = Vec::with_capacity(count);
    for _ in 0..count {
        let pinyin = read_str_u8(b, &mut pos)?;
        let gloss = read_str_u16(b, &mut pos)?;
        readings.push(ZhReading { pinyin, gloss });
    }
    Some(ZhChar {
        strokes,
        radical,
        components,
        etymology,
        counterparts,
        readings,
    })
}

fn encode_ja(c: &JaChar) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.push(c.strokes);
    out.push(c.grade);
    out.push(c.jlpt);
    out.push(c.radical);
    out.extend_from_slice(&c.freq.to_le_bytes());
    let on_n = c.onyomi.len().min(u8::MAX as usize);
    out.push(on_n as u8);
    for s in c.onyomi.iter().take(on_n) {
        write_str_u8(&mut out, s);
    }
    let kun_n = c.kunyomi.len().min(u8::MAX as usize);
    out.push(kun_n as u8);
    for s in c.kunyomi.iter().take(kun_n) {
        write_str_u8(&mut out, s);
    }
    let m_n = c.meanings.len().min(u8::MAX as usize);
    out.push(m_n as u8);
    for s in c.meanings.iter().take(m_n) {
        write_str_u8(&mut out, s);
    }
    out
}

fn decode_ja(b: &[u8]) -> Option<JaChar> {
    let mut pos = 0usize;
    let strokes = *b.get(pos)?;
    let grade = *b.get(pos + 1)?;
    let jlpt = *b.get(pos + 2)?;
    let radical = *b.get(pos + 3)?;
    pos += 4;
    let freq = read_u16(b, &mut pos)?;
    let on_n = *b.get(pos)? as usize;
    pos += 1;
    let mut onyomi = Vec::with_capacity(on_n);
    for _ in 0..on_n {
        onyomi.push(read_str_u8(b, &mut pos)?);
    }
    let kun_n = *b.get(pos)? as usize;
    pos += 1;
    let mut kunyomi = Vec::with_capacity(kun_n);
    for _ in 0..kun_n {
        kunyomi.push(read_str_u8(b, &mut pos)?);
    }
    let m_n = *b.get(pos)? as usize;
    pos += 1;
    let mut meanings = Vec::with_capacity(m_n);
    for _ in 0..m_n {
        meanings.push(read_str_u8(b, &mut pos)?);
    }
    Some(JaChar {
        strokes,
        grade,
        jlpt,
        radical,
        freq,
        onyomi,
        kunyomi,
        meanings,
    })
}

/// Encodes sorted `(char, ZhChar)` entries into a block-compressed `YCHR` pack.
pub fn build_zh_pack(entries: &[(char, ZhChar)]) -> std::io::Result<Vec<u8>> {
    let encoded: Vec<(u32, Vec<u8>)> = entries
        .iter()
        .map(|(ch, entry)| (*ch as u32, encode_zh(entry)))
        .collect();
    build_pack(KIND_ZH, &encoded)
}

/// Encodes sorted `(char, JaChar)` entries into a block-compressed `YCHR` pack.
pub fn build_ja_pack(entries: &[(char, JaChar)]) -> std::io::Result<Vec<u8>> {
    let encoded: Vec<(u32, Vec<u8>)> = entries
        .iter()
        .map(|(ch, entry)| (*ch as u32, encode_ja(entry)))
        .collect();
    build_pack(KIND_JA, &encoded)
}

fn build_pack(kind: u8, sorted: &[(u32, Vec<u8>)]) -> std::io::Result<Vec<u8>> {
    let mut dir: Vec<(u32, u32)> = Vec::new();
    let mut blocks_buf: Vec<u8> = Vec::new();

    for chunk in sorted.chunks(BLOCK_SIZE) {
        let first_cp = chunk[0].0;
        let offset = blocks_buf.len() as u32;
        dir.push((first_cp, offset));

        let mut raw = Vec::new();
        raw.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        raw.extend_from_slice(&first_cp.to_le_bytes());
        let mut prev_cp = first_cp;
        for &(cp, _) in &chunk[1..] {
            write_varint(&mut raw, cp - prev_cp);
            prev_cp = cp;
        }
        for (_, rec) in chunk {
            write_varint(&mut raw, rec.len() as u32);
        }
        for (_, rec) in chunk {
            raw.extend_from_slice(rec);
        }

        let mut enc = zstd::stream::write::Encoder::new(Vec::new(), 19)?;
        enc.write_all(&raw)?;
        let compressed = enc.finish()?;
        blocks_buf.extend_from_slice(&compressed);
    }

    let mut out = Vec::with_capacity(16 + dir.len() * 8 + blocks_buf.len());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(kind);
    out.extend_from_slice(&(dir.len() as u16).to_le_bytes());
    out.extend_from_slice(&(sorted.len() as u32).to_le_bytes());
    for (first_cp, offset) in dir {
        out.extend_from_slice(&first_cp.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
    }
    out.extend_from_slice(&(blocks_buf.len() as u32).to_le_bytes());
    out.extend_from_slice(&blocks_buf);
    Ok(out)
}

/// Classical Kangxi radical (1..=214) as `(glyph, short English meaning)`.
pub fn kangxi_radical(n: u8) -> Option<(&'static str, &'static str)> {
    let idx = n.checked_sub(1)? as usize;
    KANGXI_RADICALS.get(idx).copied()
}

/// Short English gloss for a Kangxi radical or common Chinese radical variant.
pub fn radical_meaning(rad: &str) -> Option<&'static str> {
    if let Some((_, m)) = KANGXI_RADICALS.iter().find(|(g, _)| *g == rad) {
        return Some(m);
    }
    RADICAL_VARIANTS
        .iter()
        .find(|(g, _)| *g == rad)
        .map(|(_, m)| *m)
}

const RADICAL_VARIANTS: &[(&str, &str)] = &[
    ("亻", "person"),
    ("刂", "knife"),
    ("氵", "water"),
    ("忄", "heart"),
    ("扌", "hand"),
    ("犭", "dog"),
    ("艹", "grass"),
    ("辶", "walk"),
    ("阝", "mound/city"),
    ("灬", "fire"),
    ("牜", "cow"),
    ("王", "jade"),
    ("礻", "spirit"),
    ("衤", "clothes"),
    ("⺮", "bamboo"),
    ("⺼", "flesh"),
    ("讠", "speech"),
    ("钅", "metal"),
    ("饣", "food"),
    ("纟", "silk"),
    ("贝", "shell"),
    ("车", "cart"),
    ("见", "see"),
    ("门", "gate"),
    ("马", "horse"),
    ("鱼", "fish"),
    ("鸟", "bird"),
    ("页", "leaf/head"),
    ("风", "wind"),
    ("飞", "fly"),
    ("韦", "leather"),
    ("麦", "wheat"),
    ("齿", "tooth"),
    ("龙", "dragon"),
    ("齐", "even"),
    ("龟", "turtle"),
    ("攵", "tap"),
    ("攴", "tap"),
    ("彡", "bristle"),
    ("彳", "step"),
    ("疒", "sickness"),
    ("癶", "footsteps"),
    ("罒", "net"),
    ("耂", "old"),
    ("月", "moon/flesh"),
    ("刀", "knife"),
    ("匕", "spoon"),
    ("卩", "seal"),
    ("廴", "long stride"),
    ("彐", "snout"),
    ("巛", "river"),
    ("⺍", "small"),
    ("⺈", "knife"),
];

const KANGXI_RADICALS: [(&str, &str); 214] = [
    ("一", "one"),
    ("丨", "line"),
    ("丶", "dot"),
    ("丿", "slash"),
    ("乙", "second"),
    ("亅", "hook"),
    ("二", "two"),
    ("亠", "lid"),
    ("人", "person"),
    ("儿", "legs"),
    ("入", "enter"),
    ("八", "eight"),
    ("冂", "down box"),
    ("冖", "cover"),
    ("冫", "ice"),
    ("几", "table"),
    ("凵", "open box"),
    ("刀", "knife"),
    ("力", "power"),
    ("勹", "wrap"),
    ("匕", "spoon"),
    ("匚", "right open box"),
    ("匸", "hiding"),
    ("十", "ten"),
    ("卜", "divination"),
    ("卩", "seal"),
    ("厂", "cliff"),
    ("厶", "private"),
    ("又", "again"),
    ("口", "mouth"),
    ("囗", "enclosure"),
    ("土", "earth"),
    ("士", "scholar"),
    ("夂", "go"),
    ("夊", "go slowly"),
    ("夕", "evening"),
    ("大", "big"),
    ("女", "woman"),
    ("子", "child"),
    ("宀", "roof"),
    ("寸", "inch"),
    ("小", "small"),
    ("尢", "lame"),
    ("尸", "corpse"),
    ("屮", "sprout"),
    ("山", "mountain"),
    ("巛", "river"),
    ("工", "work"),
    ("己", "oneself"),
    ("巾", "cloth"),
    ("干", "dry"),
    ("幺", "short thread"),
    ("广", "dotted cliff"),
    ("廴", "long stride"),
    ("廾", "two hands"),
    ("弋", "shoot"),
    ("弓", "bow"),
    ("彐", "snout"),
    ("彡", "bristle"),
    ("彳", "step"),
    ("心", "heart"),
    ("戈", "halberd"),
    ("戶", "door"),
    ("手", "hand"),
    ("支", "branch"),
    ("攴", "tap"),
    ("文", "script"),
    ("斗", "dipper"),
    ("斤", "axe"),
    ("方", "square"),
    ("无", "not"),
    ("日", "sun"),
    ("曰", "say"),
    ("月", "moon"),
    ("木", "tree"),
    ("欠", "lack"),
    ("止", "stop"),
    ("歹", "death"),
    ("殳", "weapon"),
    ("毋", "do not"),
    ("比", "compare"),
    ("毛", "fur"),
    ("氏", "clan"),
    ("气", "steam"),
    ("水", "water"),
    ("火", "fire"),
    ("爪", "claw"),
    ("父", "father"),
    ("爻", "trigrams"),
    ("爿", "split wood"),
    ("片", "slice"),
    ("牙", "fang"),
    ("牛", "cow"),
    ("犬", "dog"),
    ("玄", "profound"),
    ("玉", "jade"),
    ("瓜", "melon"),
    ("瓦", "tile"),
    ("甘", "sweet"),
    ("生", "life"),
    ("用", "use"),
    ("田", "field"),
    ("疋", "bolt of cloth"),
    ("疒", "sickness"),
    ("癶", "footsteps"),
    ("白", "white"),
    ("皮", "skin"),
    ("皿", "dish"),
    ("目", "eye"),
    ("矛", "spear"),
    ("矢", "arrow"),
    ("石", "stone"),
    ("示", "spirit"),
    ("禸", "track"),
    ("禾", "grain"),
    ("穴", "cave"),
    ("立", "stand"),
    ("竹", "bamboo"),
    ("米", "rice"),
    ("糸", "silk"),
    ("缶", "jar"),
    ("网", "net"),
    ("羊", "sheep"),
    ("羽", "feather"),
    ("老", "old"),
    ("而", "and"),
    ("耒", "plow"),
    ("耳", "ear"),
    ("聿", "brush"),
    ("肉", "meat"),
    ("臣", "minister"),
    ("自", "self"),
    ("至", "arrive"),
    ("臼", "mortar"),
    ("舌", "tongue"),
    ("舛", "oppose"),
    ("舟", "boat"),
    ("艮", "stopping"),
    ("色", "color"),
    ("艸", "grass"),
    ("虍", "tiger"),
    ("虫", "insect"),
    ("血", "blood"),
    ("行", "walk"),
    ("衣", "clothes"),
    ("襾", "west"),
    ("見", "see"),
    ("角", "horn"),
    ("言", "speech"),
    ("谷", "valley"),
    ("豆", "bean"),
    ("豕", "pig"),
    ("豸", "badger"),
    ("貝", "shell"),
    ("赤", "red"),
    ("走", "run"),
    ("足", "foot"),
    ("身", "body"),
    ("車", "cart"),
    ("辛", "bitter"),
    ("辰", "morning"),
    ("辵", "walk"),
    ("邑", "city"),
    ("酉", "wine"),
    ("釆", "distinguish"),
    ("里", "village"),
    ("金", "gold"),
    ("長", "long"),
    ("門", "gate"),
    ("阜", "mound"),
    ("隶", "slave"),
    ("隹", "short-tailed bird"),
    ("雨", "rain"),
    ("靑", "blue"),
    ("非", "wrong"),
    ("面", "face"),
    ("革", "leather"),
    ("韋", "tanned leather"),
    ("韭", "leek"),
    ("音", "sound"),
    ("頁", "leaf"),
    ("風", "wind"),
    ("飛", "fly"),
    ("食", "eat"),
    ("首", "head"),
    ("香", "fragrant"),
    ("馬", "horse"),
    ("骨", "bone"),
    ("高", "tall"),
    ("髟", "hair"),
    ("鬥", "fight"),
    ("鬯", "sacrificial wine"),
    ("鬲", "cauldron"),
    ("鬼", "ghost"),
    ("魚", "fish"),
    ("鳥", "bird"),
    ("鹵", "salt"),
    ("鹿", "deer"),
    ("麥", "wheat"),
    ("麻", "hemp"),
    ("黃", "yellow"),
    ("黍", "millet"),
    ("黑", "black"),
    ("黹", "embroidery"),
    ("黽", "frog"),
    ("鼎", "tripod"),
    ("鼓", "drum"),
    ("鼠", "rat"),
    ("鼻", "nose"),
    ("齊", "even"),
    ("齒", "tooth"),
    ("龍", "dragon"),
    ("龜", "turtle"),
    ("龠", "flute"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_zh_lookup_works_and_is_rich() {
        assert!(
            count_zh() > 14_000,
            "expected >14k zh chars, got {}",
            count_zh()
        );

        let cheng = lookup_zh('丞').expect("丞 should exist");
        assert_eq!(cheng.strokes, 6);
        assert_eq!(cheng.radical, "一");
        assert!(!cheng.components.is_empty());
        assert!(!cheng.etymology.is_empty());
        assert_eq!(cheng.readings[0].pinyin, "chéng");
        assert!(cheng.readings[0].gloss.contains("deputy"));
        assert!(cheng.readings[0].gloss.contains("assist"));

        let xing = lookup_zh('行').expect("行 should exist");
        let pinyins: Vec<&str> = xing.readings.iter().map(|r| r.pinyin.as_str()).collect();
        assert_eq!(pinyins[0], "xíng");
        assert!(pinyins.contains(&"háng"));

        let hui = lookup_zh('会').expect("会 should exist");
        assert_eq!(hui.readings[0].pinyin, "huì");
        assert!(hui.readings[0].gloss.contains("can"));
        assert!(hui.counterparts.contains('會'));

        let ming = lookup_zh('明').expect("明 should exist");
        assert_eq!(ming.readings[0].pinyin, "míng");
        assert!(ming.etymology.contains("sun"));

        assert!(lookup_zh('A').is_none());
    }

    #[test]
    fn bundled_ja_lookup_works_and_is_rich() {
        assert!(
            count_ja() > 12_000,
            "expected >12k ja kanji, got {}",
            count_ja()
        );

        let gaku = lookup_ja('学').expect("学 should exist");
        assert_eq!(gaku.strokes, 8);
        assert_eq!(gaku.grade, 1);
        assert_eq!(gaku.jlpt, 4);
        assert_eq!(gaku.freq, 63);
        assert!(gaku.onyomi.contains(&"ガク".to_owned()));
        assert!(gaku.kunyomi.contains(&"まな.ぶ".to_owned()));
        assert!(gaku.meanings.iter().any(|m| m.contains("study")));
        assert_eq!(kangxi_radical(gaku.radical), Some(("子", "child")));

        let cheng = lookup_ja('丞').expect("丞 should exist in KANJIDIC2");
        assert_eq!(cheng.strokes, 6);
        assert_eq!(cheng.grade, 9);
        assert!(cheng.meanings.iter().any(|m| m.contains("help")));

        assert!(lookup_ja('A').is_none());
    }
}
