use super::*;
use crate::store::Template;
use occlusion::State;
use std::collections::HashMap;

/// Files that are there, by name.
#[derive(Default)]
struct Has(HashMap<&'static str, PathBuf>);

impl Files for Has {
    fn file(&self, name: &str) -> Option<(PathBuf, String)> {
        let ending = name.rsplit_once('.').map_or("", |e| e.1);
        Some((self.0.get(name)?.clone(), ending.into()))
    }
}

fn kind(fields: &[&str], cards: &[(&str, &str)]) -> Kind {
    let fields: Vec<String> = fields.iter().map(|f| f.to_string()).collect();
    Kind {
        id: 1,
        name: "Type".into(),
        cloze: cards.iter().any(|c| c.0.contains("{{cloze:")),
        roles: kinds::guess(&fields),
        fields,
        templates: cards
            .iter()
            .enumerate()
            .map(|(i, (q, a))| Template {
                name: format!("Card {}", i + 1),
                question: q.to_string(),
                answer: a.to_string(),
            })
            .collect(),
        css: String::new(),
        look: Look::Auto,
        original: serde_json::Value::Null,
        changed: 0,
    }
}

fn card(kind: &Kind, lang: Option<Lang>, fields: &[(&str, &str)], ord: u32) -> Drawn {
    let mut all = vec![String::new(); kind.fields.len()];
    for (name, value) in fields {
        let at = kind.fields.iter().position(|f| f == name).unwrap();
        all[at] = value.to_string();
    }
    let mut note = Note::new(1, lang, all);
    note.tags = vec!["n5".into()];
    let place = Place {
        deck: vec!["Top".into(), "Sub".into()],
        flag: 0,
        ask: None,
    };
    draw_with(&Has::default(), kind, &note, ord, &place)
}

/// Blocks as short text: `*accent*`, `(ruby)`, `♪` a sound.
fn say(blocks: &[Block]) -> String {
    let line = |l: &Line| -> String {
        let spans = l.spans.iter().map(|s| {
            let ruby = s.ruby.as_ref().map(|r| format!("({r})"));
            let text = format!("{}{}", s.text, ruby.unwrap_or_default());
            match (&s.formula, s.sound) {
                (Some(f), _) => format!("${}$", f.tex),
                (_, Some(n)) => format!("♪{n}"),
                _ if s.accent => format!("*{text}*"),
                _ => text,
            }
        });
        let marker = if l.marker.is_empty() { "" } else { " " };
        format!("{}{marker}{}", l.marker, spans.collect::<String>())
    };
    let of = |b: &Block| match b {
        Block::Word {
            lines,
            reading,
            pitch,
            sounds,
        } => {
            let mut out: String = lines.iter().map(line).collect();
            if !reading.is_empty() {
                let all: Vec<_> = reading.iter().map(|r| r.text.as_str()).collect();
                out += &format!("<{}>", all.join("|"));
            }
            for p in pitch {
                out += &format!("[{}]", p.falls);
            }
            for s in sounds {
                out += &format!("♪{s}");
            }
            format!("W:{out}")
        }
        Block::Text { lines, .. } => lines.iter().map(line).collect::<Vec<_>>().join("/"),
        Block::Pictures { pictures } => format!("P:{}", pictures.len()),
        Block::Split { blocks, pictures } => format!("{{{} P:{}}}", say(blocks), pictures.len()),
        Block::Pages { pages } => {
            let all: Vec<_> = pages.iter().map(|p| say(&p.blocks)).collect();
            format!("<<{}>>", all.join(" >> "))
        }
        Block::Folds { folds } => {
            let all = folds
                .iter()
                .map(|f| format!("+{}{}: {}", f.title, f.note, say(&f.blocks)));
            all.collect::<Vec<_>>().join(" ")
        }
        Block::Gloss { title, .. } => format!("G:{title}"),
        Block::Table { rows } => format!("T:{}x{}", rows.len(), rows[0].len()),
        Block::Type => "TYPE".into(),
        Block::Rule => "---".into(),
    };
    blocks.iter().map(of).collect::<Vec<_>>().join(" ¦ ")
}

fn both(d: &Drawn) -> (String, String) {
    (say(&d.question), say(&d.answer))
}

/// A question that is one field, through Anki's own Cloze note type.
fn cloze(text: &str, ord: u32) -> (String, String) {
    let k = kind(
        &["Text", "Extra"],
        &[("{{cloze:Text}}", "{{cloze:Text}}<br>{{Extra}}")],
    );
    both(&card(&k, None, &[("Text", text)], ord))
}

fn html(text: &str) -> String {
    let k = kind(&["Front", "Back"], &[("{{Front}}", "{{Back}}")]);
    say(&card(&k, None, &[("Front", text)], 0).question)
}

#[test]
fn gaps_are_those_anki_makes() {
    let of = |t, n| {
        let (q, a) = cloze(t, n);
        [q, a]
    };
    let nested = "a {{c1::b {{c2::c::hint}} d}} e {{c1::f}}";
    assert_eq!(of(nested, 0), ["a *[…]* e *[…]*", "a *b c d* e *f*"]);
    assert_eq!(of(nested, 1), ["a b *[hint]* d e f", "a b *c* d e f"]);
    let several = "{{c1,2::x::h}} {{c2::y}}";
    assert_eq!(of(several, 0), ["*[h]* y", "*x* y"]);
    assert_eq!(of(several, 1), ["*[h]* *[…]*", "*x* *y*"]);
    // Inside a formula the gap is a part of it.
    let math = r"\(x^{ {{c1::2}} }\) and {{c1::\(y\)}}";
    let [q, a] = of(math, 0);
    assert_eq!(q, r"$x^{ \yedu{\text{[…]}} }$ and *[…]*");
    assert_eq!(a, r"$x^{ \yedu{2} }$ and $y$");
    // One that was never closed keeps its text.
    assert_eq!(of("{{c1::a}} {{c2::b", 0)[1], "*a* {{c2::b");
    assert_eq!(of("{{c1::a::<b>q</b>}}x", 0)[0], "W:*[q]*x");
}

#[test]
fn templates_fill_as_in_anki() {
    let k = kind(
        &["F", "B", "E"],
        &[(
            "<!-- {{F}} --><script>{{F}}</script>{{#E}}has{{/E}}{{^E}}no{{/E}}-{{F}}-{{kanji:B}}-{{kana:B}}-{{furigana:B}} long enough to be a text",
            "{{FrontSide}}<hr id=answer>{{text:B}} {{Tags}} {{Deck}} {{Subdeck}} {{Card}} {{Type}}{{hint:F}}{{Gone}}",
        )],
    );
    let read = "これは 漢字[かんじ]を<b>読[よ]む</b>";
    let d = card(&k, None, &[("F", "x"), ("B", read), ("E", "<br>")], 0);
    let front = "no-x-これは漢字を読む-これはかんじをよむ-これは漢字(かんじ)を読(よ)む long enough to be a text";
    assert_eq!(say(&d.question), front);
    assert_eq!(
        say(&d.answer),
        format!(
            "{front} ¦ --- ¦ これは 漢字[かんじ]を読[よ]む n5 Top::Sub Sub Card 1 Type ¦ +F: x"
        )
    );
    let d = card(&k, None, &[("F", "x"), ("E", "<div> </div>z")], 0);
    assert!(say(&d.question).starts_with("has-x"));
}

#[test]
fn typing_and_sounds() {
    let k = kind(
        &["F", "B"],
        &[(
            "{{F}} {{type:B}}",
            "{{FrontSide}}<hr id=answer>{{type:B}} [sound:x.mp3]",
        )],
    );
    let d = card(
        &k,
        None,
        &[("F", "[sound:q.mp3]q"), ("B", "ans <b>w</b>")],
        0,
    );
    assert_eq!(
        both(&d),
        ("W:♪0q ¦ TYPE".into(), "W:♪0q ¦ --- ¦ TYPE ¦ ♪1".into())
    );
    assert_eq!(d.expects.as_deref(), Some("ans w"));
    // Those of the question aren't played again.
    assert_eq!((d.play_question, d.play_answer), (vec![0], vec![1]));
    // Nothing to type: no box.
    let d = card(&k, None, &[("F", "q")], 0);
    assert_eq!(say(&d.question), "W:q");

    let k = kind(&["F"], &[("{{tts ja_JP voices=Apple:F}}", "{{F}}")]);
    let d = card(&k, None, &[("F", "<b>読む</b> x")], 0);
    assert_eq!(d.sounds[0].say.as_deref(), Some("読む x"));
    assert_eq!(d.sounds[0].lang.as_deref(), Some("ja-JP"));

    let k = kind(
        &["Text"],
        &[(
            "{{cloze:Text}} {{type:cloze:Text}}",
            "{{cloze:Text}}{{type:cloze:Text}}",
        )],
    );
    let d = card(&k, None, &[("Text", "{{c1::a}} b {{c1::c::h}}")], 0);
    assert_eq!(d.expects.as_deref(), Some("a, c"));
}

#[test]
fn html_becomes_text_and_nothing_else() {
    assert_eq!(html("a<br><br><br>b"), "a//b");
    assert_eq!(html("<div>one</div><div>two&nbsp;&amp;</div>"), "one/two &");
    assert_eq!(html("<ul><li>a<li>b<ol><li>c</ol></ul>"), "• a/• b/1. c");
    assert_eq!(html("<table><tr><th>a<td>b<tr><td>c<td>d</table>"), "T:2x2");
    assert_eq!(html("H<sub>2</sub>O and more words"), "H2O and more words");
    let bad = "<script>alert(1)</script><style>b{}</style><iframe src=x></iframe>\
               <span style='display:none'>no</span><span onclick='x()'>yes it is</span>";
    assert_eq!(html(bad), "yes it is");
    let d =
        Html("<a href='javascript:x'>a</a> <a href='https://a.b'>b</a> <a href='file:///c'>c</a>")
            .spans();
    assert_eq!(
        d.iter()
            .filter_map(|s| s.link.as_deref())
            .collect::<Vec<_>>(),
        ["https://a.b"]
    );
    // Pictures on the web are never loaded.
    let k = kind(&["Front", "Back"], &[("{{Front}}", "{{Back}}")]);
    let d = card(&k, None, &[("Front", "<img src='https://x.y/a.png'>")], 0);
    let Block::Pictures { pictures } = &d.question[0] else {
        panic!("{d:?}")
    };
    assert_eq!(pictures[0].file, None);
    // Markup without an end, and a very deep one.
    for bad in [
        "<",
        "<b",
        "[sound:",
        "\\(x",
        "<!--",
        "{{",
        "[anki:tts lang=x",
    ] {
        html(bad);
    }
}

struct Html(&'static str);
impl Html {
    fn spans(&self) -> Vec<Span> {
        let k = kind(&["Front", "Back"], &[("{{Front}}", "{{Back}}")]);
        let d = card(&k, None, &[("Front", self.0)], 0);
        super::html::lines(d.question)
            .into_iter()
            .flat_map(|l| l.spans)
            .collect()
    }
}

#[test]
fn css_can_hide_parts() {
    let mut k = kind(
        &["Front", "Back"],
        &[(
            "{{Front}}<div class='x'>tag</div><p id=y>more</p>",
            "{{Back}}",
        )],
    );
    k.css = ".card{color:red}\n.x , #y { display: none; }".into();
    assert_eq!(say(&card(&k, None, &[("Front", "q")], 0).question), "W:q");
}

const LAPIS: [&str; 24] = [
    "Expression",
    "ExpressionFurigana",
    "ExpressionReading",
    "ExpressionAudio",
    "RelatedExpression",
    "SelectionText",
    "MainDefinition",
    "DefinitionPicture",
    "Sentence",
    "SentenceFurigana",
    "SentenceTranslation",
    "SentenceAudio",
    "Picture",
    "Glossary",
    "Hint",
    "IsWordAndSentenceCard",
    "IsClickCard",
    "IsSentenceCard",
    "IsAudioCard",
    "PitchPosition",
    "PitchCategories",
    "Frequency",
    "FreqSort",
    "MiscInfo",
];

/// Its template is a script, so it is laid out by its fields.
fn lapis(more: &[(&str, &str)]) -> Drawn {
    let k = kind(
        &LAPIS,
        &[("<script>all()</script>", "<script>all()</script>")],
    );
    let mut fields = vec![
        ("Expression", "読む"),
        ("ExpressionFurigana", " 読[よ]む"),
        ("ExpressionReading", "よむ"),
        ("ExpressionAudio", "[sound:w.mp3]"),
        ("MainDefinition", "to read"),
        ("Sentence", "本を<b>読んだ</b>。"),
        ("SentenceFurigana", " 本[ほん]を<b> 読[よ]んだ</b>。"),
        ("SentenceAudio", "[sound:s.mp3]"),
        (
            "PitchPosition",
            "<ol><li><span>[</span><span>1</span><span>]</span></li></ol>",
        ),
        ("Glossary", "&nbsp;"),
        ("FreqSort", "300"),
        ("Frequency", "<ul><li>JPDB: 300</li></ul>"),
    ];
    fields.retain(|f| !more.iter().any(|m| m.0 == f.0));
    fields.extend(more);
    card(&k, Some(Lang::Ja), &fields, 0)
}

/// What was marked in the entry is the meaning, the whole entry folds.
#[test]
fn marked_meaning() {
    let c = lapis(&[("SelectionText", "to recite")]);
    let said = say(&c.answer);
    let (marked, whole) = (said.find("to recite"), said.find("to read"));
    assert!(marked.is_some() && marked < whole, "{said}");
    let folds = c.answer.iter().find_map(|b| match b {
        Block::Folds { folds } => Some(folds),
        _ => None,
    });
    let fold = &folds.expect("folds")[0];
    assert!(
        !fold.open && say(&fold.blocks).contains("to read"),
        "{said}"
    );
}

#[test]
fn the_modes_of_lapis_choose_the_question() {
    let q = |mode: &'static str| say(&lapis(&[(mode, "x")]).question);
    let s = "本を*読んだ*。";
    assert_eq!(say(&lapis(&[]).question), "W:読む");
    assert_eq!(q("IsSentenceCard"), s);
    assert_eq!(q("IsWordAndSentenceCard"), format!("W:読む ¦ {s}"));
    assert_eq!(q("IsClickCard"), format!("W:読む ¦ +Sentence: {s}"));
    assert_eq!(q("IsAudioCard"), format!("W:♪0 ¦ +Sentence: {s}"));
    assert_eq!(say(&lapis(&[("Hint", "book")]).question), "W:読む ¦ book");

    let d = lapis(&[]);
    assert!(!d.guessed);
    assert_eq!(
        say(&d.answer),
        "W:読む<よ|む>[1]♪0 ¦ --- ¦ to read ¦ 本(ほん)を*読(よ)**んだ*。♪1 ¦ +Frequency300: • JPDB: 300"
    );
    assert_eq!(d.play_answer, [0, 1]);
    // The same place without a pitch.
    let d = lapis(&[("PitchPosition", "")]);
    assert!(
        say(&d.answer).starts_with("W:読む<よむ>♪0"),
        "{}",
        say(&d.answer)
    );
}

#[test]
fn several_examples_are_pages() {
    let d = lapis(&[
        (
            "Sentence",
            "<span data-group-id='1795000000000'>一<b>読む</b></span><span data-group-id='7'>二読む</span>三読む",
        ),
        ("SentenceFurigana", ""),
        (
            "SentenceTranslation",
            "<span data-group-id='7'>two</span>three",
        ),
        (
            "SentenceAudio",
            "<span data-group-id='1795000000000'>[sound:1.mp3]</span>",
        ),
        (
            "Picture",
            "<img data-group-id='7' src='2.png'><div><img src='3.png'></div>",
        ),
    ]);
    let Some(Block::Pages { pages }) = d.answer.iter().find(|b| matches!(b, Block::Pages { .. }))
    else {
        panic!("{d:?}")
    };
    let all: Vec<_> = pages.iter().map(|p| say(&p.blocks)).collect();
    assert_eq!(
        all,
        [
            "一*読む*♪1",
            "{二*読む* ¦ two P:1}",
            "{三*読む* ¦ three P:1}"
        ]
    );
    assert_eq!(pages[0].at, Some(1_795_000_000_000));
    assert_eq!(pages[1].at, None);
}

#[test]
fn definitions_of_yomitan_are_read() {
    let d = lapis(&[(
        "MainDefinition",
        "<div class='yomitan-glossary'><style>.yomitan-glossary [data-dictionary=\"A\"] [data-sc-x=\"y\"] { display: none; }</style>\
         <ol><li data-dictionary='A'><i>(n, A)</i> <span>one<span data-sc-x='y'>no</span></span></li>\
         <li data-dictionary='B'><i>(B)</i> <span><ul><li>two<li>three</ul></span></li></ol></div>",
    )]);
    assert!(say(&d.answer).contains("G:A ¦ G:B"), "{}", say(&d.answer));
    let text = |i: usize| -> Vec<String> {
        let lines = d.glosses[i].iter();
        lines
            .map(|l| l.spans.iter().map(|s| s.text.as_str()).collect())
            .collect()
    };
    assert_eq!(text(0), ["n", "one"]);
    assert_eq!(text(1).join(" "), "two three");
}

#[test]
fn note_types_people_made_themselves() {
    // Fields that say enough, whatever the template looks like.
    let k = kind(
        &["Hanzi", "Pinyin", "English", "Audio", "Colour"],
        &[
            ("<div class=big>{{Hanzi}}</div>", "x"),
            ("{{English}}", "x"),
            ("{{Audio}}", "x"),
        ],
    );
    let fields = [
        ("Hanzi", "图书馆"),
        ("Pinyin", "túshūguǎn"),
        ("English", "library"),
        ("Audio", "[sound:a.mp3]"),
        ("Colour", "red"),
    ];
    let of = |ord| card(&k, Some(Lang::Zh), &fields, ord);
    assert_eq!(say(&of(0).question), "W:图书馆");
    assert_eq!(say(&of(1).question), "library");
    assert_eq!(say(&of(2).question), "W:♪0");
    let d = of(0);
    assert!(d.guessed);
    assert_eq!(
        say(&d.answer),
        "W:图书馆<tú|shū|guǎn>♪0 ¦ --- ¦ library ¦ +Colour: red"
    );
    let Block::Word { reading, .. } = &d.answer[0] else {
        panic!()
    };
    assert_eq!(
        reading.iter().map(|r| r.tone).collect::<Vec<_>>(),
        [2, 1, 3]
    );

    // A script builds it from nothing we can read: the first fields help.
    let k = kind(
        &["Alpha", "Beta"],
        &[("<script>x</script>", "<script>x</script>")],
    );
    let d = card(&k, None, &[("Alpha", "a"), ("Beta", "b")], 0);
    assert_eq!(both(&d), ("W:a".into(), "W:a ¦ --- ¦ b".into()));
    assert!(d.guessed);
}

#[test]
fn the_choice_of_the_user_counts() {
    let mut k = kind(
        &["Front", "Back"],
        &[("Q: {{Front}}, or not?", "{{Back}}!")],
    );
    let fields = [("Front", "a"), ("Back", "b")];
    assert_eq!(say(&card(&k, None, &fields, 0).question), "Q: a, or not?");
    k.look = Look::Fields;
    let d = card(&k, None, &fields, 0);
    assert_eq!(both(&d), ("W:a".into(), "W:a ¦ --- ¦ b".into()));
    assert!(!d.guessed);
}

const MASKS: &str = r"{{c1::image-occlusion:rect:left=.1:top=.2:width=.3:height=.1:oi=1}}<br>{{c2::image-occlusion:ellipse:left=.5:top=.5:rx=.1:ry=.05:angle=30}}<br>{{c0::image-occlusion:text:left=.2:top=.1:text=ab\:c:scale=1.5:fs=.06}}<br>{{c2::image-occlusion:polygon:points=.1,.2 .3,.4 .5,.1}}";

#[test]
fn covered_pictures_of_anki() {
    let k = kind(
        &["Occlusion", "Image", "Header", "Back Extra", "Comments"],
        &[(
            "{{#Header}}<div>{{Header}}</div>{{/Header}}\n<div style=\"display: none\">{{cloze:Occlusion}}</div>\n<div id=\"err\"></div>\n{{Image}}<canvas></canvas>",
            "<div style=\"display: none\">{{cloze:Occlusion}}</div>{{Image}}<div><button id=\"toggle\">Toggle Masks</button></div>{{#Back Extra}}<div>{{Back Extra}}</div>{{/Back Extra}}",
        )],
    );
    let fields = [
        ("Occlusion", MASKS),
        ("Image", "<img src='p.png'>"),
        ("Back Extra", "why"),
    ];
    let masks = |b: &[Block]| {
        let Some(Block::Pictures { pictures }) = b.first() else {
            panic!("{b:?}")
        };
        pictures[0].masks.clone()
    };
    let states = |m: &[Mask]| m.iter().map(|m| m.state).collect::<Vec<_>>();
    use State::*;
    let one = card(&k, None, &fields, 0);
    assert_eq!(states(&masks(&one.question)), [Label, Asked]);
    assert_eq!(states(&masks(&one.answer)), [Label, Open]);
    assert_eq!(say(&one.answer), "P:1 ¦ why");
    // The first one hides itself on the cards of the others.
    let two = masks(&card(&k, None, &fields, 1).question);
    assert_eq!(states(&two), [Covered, Label, Asked, Asked]);
    // Turned around its corner, which was at (.5, .5).
    assert_eq!(two[2].points.len(), 48);
    assert!(two[2].points.iter().any(|p| p.0 < 0.5));
    assert_eq!(two[3].points, [(0.1, 0.2), (0.3, 0.4), (0.5, 0.1)]);
    let label = two[1].label.as_ref().unwrap();
    assert_eq!(label.text, "ab:c");
    assert!((label.size - 0.09).abs() < 1e-6);
}

#[test]
fn covered_pictures_of_the_add_on() {
    let k = kind(
        &[
            "ID (hidden)",
            "Header",
            "Image",
            "Question Mask",
            "Answer Mask",
            "Extra 1",
        ],
        &[(
            "<div>{{Question Mask}}</div><div>{{Image}}</div>",
            "<div>{{Answer Mask}}</div><div>{{Image}}</div>{{Extra 1}}",
        )],
    );
    let path = PathBuf::from("q.svg");
    let has = Has(HashMap::from([("q.svg", path.clone())]));
    let fields = [
        "1",
        "",
        "<img src='p.png'>",
        "<img src='q.svg'>",
        "<img src='a.svg'>",
        "",
    ];
    let note = Note::new(1, None, fields.map(str::to_owned).to_vec());
    let d = draw_with(&has, &k, &note, 0, &Place::default());
    let Block::Pictures { pictures } = &d.question[0] else {
        panic!("{d:?}")
    };
    assert_eq!(pictures.len(), 1);
    assert_eq!(
        (pictures[0].name.as_str(), &pictures[0].over),
        ("p.png", &Some(path))
    );
}

#[test]
fn typed_answers_are_compared() {
    use typed::{Mark::*, compare};
    let same = |a, b| compare(a, b, false).same;
    assert!(same("忘掉", " 忘掉 "));
    assert!(same("Library", "library"));
    assert!(same("ＡＢＣ", "abc"));
    // Tones as numbers, spaces as one likes.
    assert!(same("wàngdiào", "wang4 diao4"));
    assert!(same("lǜsè", "lv4se4") && same("nǚ'ér", "nu:3'er2") && same("hǎo de", "hao3de5"));
    assert!(!same("wàng", "wang2") && !same("résumé", "resume"));
    assert!(compare("résumé", "resume", true).same);
    let c = compare("library", "libary!", false);
    assert_eq!(c.typed, [(Right, "libary".into()), (Wrong, "!".into())]);
    let right: Vec<_> = c.right.iter().map(|r| (r.0, r.1.as_str())).collect();
    assert_eq!(right.iter().map(|r| r.1).collect::<String>(), "library");
    assert_eq!(
        right
            .iter()
            .filter(|r| r.0 == Missing)
            .map(|r| r.1)
            .collect::<String>(),
        "r"
    );
    assert_eq!(compare("x", "", false).typed, []);
}

#[test]
fn strange_fields_are_quick() {
    let from = std::time::Instant::now();
    for bad in [
        "<div><b>",
        "</div>",
        "<a ",
        "<a \"",
        "<!--",
        "<script>",
        "\\(",
        "\\(x\\)",
        "[sound:",
        "[",
        "{{c1::",
        "}}",
        "{{",
        "[anki:tts lang=x]",
        "漢[か]",
        "<table><tr><td>",
        "<ul><li>",
        "<ruby>a<rt>",
    ] {
        let bad = bad.repeat(10_000);
        html(&bad);
        cloze(&bad, 0);
        lapis(&[
            ("Sentence", &bad),
            ("PitchPosition", &bad),
            ("MainDefinition", &bad),
        ]);
    }
    // One of them alone took 8 s before.
    assert!(from.elapsed().as_secs() < 15);
}

#[test]
fn a_field_on_one_line_of_a_list() {
    assert_eq!(short("偽者[にせもの]", true), "にせもの");
    assert_eq!(short(" 食[た]べ 物[もの]", true), "たべもの");
    assert_eq!(short(" 食[た]べ 物[もの]", false), "食べ物");
    assert_eq!(short("see note[1] and [2]", false), "see note[1] and [2]");
    assert_eq!(short(r"radius \(r\)?", false), "radius r?");
    let table = "<table><tr><th>Form</th><th>Reading</th></tr></table>";
    assert_eq!(short(table, false), "Form Reading");
}

#[test]
fn svg_size_handles_non_ascii_unquoted_attr() {
    let svg = r#"<svg width=中文 height=日本語 viewBox="0 0 100 50"></svg>"#;
    let sz = crate::card::picture::svg_size(svg);
    assert_eq!(sz, (100, 50));
}

#[test]
fn html_hidden_ignores_css_comments() {
    let raw = "<div style=\"/* display: none */ color: red\">Visible</div><div style=\"display: none\">Hidden</div>";
    let d = html(raw);
    assert!(d.contains("Visible"), "got {d:?}");
    assert!(!d.contains("Hidden"), "got {d:?}");
}
