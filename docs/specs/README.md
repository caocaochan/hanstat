# Text layout specifications

Local copies of the standards the reader's typesetting follows
(`crates/reading-core/src/typeset.rs`, desktop `src/desktop/typography.rs` and
vertical pages in `src/desktop/views/reader.rs`, Android
`EastAsianTypography.kt`). Downloaded 2026-12-15; HTML only, so figures are
missing; the text is complete.

| File | Document | Edition | Source |
|---|---|---|---|
| `jlreq.html` | Requirements for Japanese Text Layout (JLREQ), English and Japanese | W3C Group Note, 11 August 2020 | https://www.w3.org/TR/jlreq/ |
| `clreq.html` | Requirements for Chinese Text Layout (CLREQ), Chinese and English | W3C Group Note Draft, 4 November 2026 (still changing) | https://www.w3.org/TR/clreq/ |
| `klreq.html` | Requirements for Hangul Text Layout and Typography (KLREQ) | W3C Group Note Draft, 21 March 2026 | https://www.w3.org/TR/klreq/ |
| `uax50.html` | UAX #50, Unicode Vertical Text Layout (which characters stand upright or turn sideways) | latest at download | https://www.unicode.org/reports/tr50/ |

Sections the code cites most:

- Line shrinking order: JLREQ §3.8.3, CLREQ §6.2.2.3. Word spaces first, then
  brackets, pause marks, the CJK–Latin gap (to ⅛ em), full stops last (never
  in Japanese mid-line). Each tier is shared out equally across the line.
- Punctuation squeeze and adjacent marks: JLREQ §3.1, CLREQ §6.3.2.
- CJK–Latin spacing: JLREQ §3.2.6 (Latin next to 、。， and brackets is set
  solid, not a quarter em), CLREQ §6.3.3.
- Vertical Latin and tate-chu-yoko: JLREQ §3.2.3, §3.2.5 (cl-30).
- Ruby and emphasis dots: JLREQ §3.3 (group-ruby §3.3.6, jukugo-ruby §3.3.7, overhang §3.3.8, emphasis dots §3.3.9).
- Korean justification and breaks: KLREQ §7.

Licences: W3C documents are under the W3C Document License
(https://www.w3.org/copyright/document-license-2023/); UAX #50 under the
Unicode terms of use (https://www.unicode.org/copyright.html). Both allow
keeping unmodified copies with their notices, which the files carry. To
update, download the same URLs again and change the editions above.
