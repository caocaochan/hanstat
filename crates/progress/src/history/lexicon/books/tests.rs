use super::super::shelf::Edition;
use super::*;
use hanstat_reading_core::lang::Lang;
use std::path::Path;

const DAY: i32 = 20000;
fn ms(day: i32, hour: i64) -> i64 {
    i64::from(day) * 86_400_000 + hour * 3_600_000
}
struct Sim(Store);
impl Sim {
    fn new() -> Result<Self> {
        let mut s = Self(Store::open(Path::new(":memory:"))?);
        s.0.apply(json!({"op":"settings","detail":true}))?;
        s.know(DAY, "旧")?;
        Ok(s)
    }
    fn know(&mut self, day: i32, word: &str) -> Result<()> {
        self.0
            .apply(json!({"op":"scan","source":"manual","lang":"zh","fold":true,"clock":{"at":ms(day,20)},"groups":[{"status":"Listed","words":[word]}]}))
            .map(|_| ())
    }
    /// An hour of one book that shows words so many times.
    fn read(
        &mut self,
        day: i32,
        book: &str,
        hours: i64,
        units: i64,
        words: &[(&str, usize)],
    ) -> Result<()> {
        let (id, from) = (format!("{book}{day}"), ms(day, 8));
        self.0.apply(json!({"op":"event","kind":"watch","lang":"zh","word":"","session":id,"clock":{"at":from-1},"extra":{}}))?;
        let postings = words
            .iter()
            .map(|(w, n)| ((*w).to_owned(), json!((0..*n).collect::<Vec<_>>())))
            .collect::<serde_json::Map<_, _>>();
        self.0.apply(json!({"op":"event","kind":"encounter","lang":"zh","book":book,"session":id,"clock":{"at":from+60_000},"extra":{"start":0,"end":900,"postings":postings}}))?;
        self.0.0.execute(
            "INSERT INTO native(session,book,lang,day,started,ended,ms,listening,units,heard) VALUES(?,?,'zh',?,?,?,?,0,?,0)",
            params![id, book, day, from, from + hours * 3_600_000, hours * 3_600_000, units],
        )?;
        Ok(())
    }
    fn ask(&mut self, extra: Value) -> Result<Value> {
        let mut q =
            json!({"op":"lexicon","lang":"zh","today":DAY+100,"tab":"Productive books","days":365});
        for (k, v) in extra.as_object().unwrap() {
            q[k] = v.clone()
        }
        self.0.view(q, Some(&shelf()))
    }
}
fn shelf() -> Shelf {
    let mut s = Shelf::default();
    for (id, words) in [
        ("a", vec![("茶", 6), ("山", 94)]),
        ("b", vec![("茶", 10), ("水", 190)]),
        ("c", vec![("水", 100)]),
    ] {
        s.add(
            Edition {
                id: id.into(),
                title: format!("Title {id}"),
                ..Default::default()
            },
            Lang::Zh,
            true,
            false,
            &words
                .iter()
                .map(|w| (w.0.to_owned(), w.1))
                .collect::<Vec<_>>(),
            None,
            |_| (false, false),
        )
    }
    s
}
fn table(v: &Value) -> &Value {
    &v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["table"].is_object())
        .unwrap()["table"]
}
#[test]
fn progress_books_share_each_gain_once() -> Result<()> {
    let mut s = Sim::new()?;
    s.read(DAY + 1, "a", 2, 20_000, &[("茶", 6), ("旧", 1)])?;
    s.read(DAY + 2, "b", 1, 5_000, &[("茶", 2)])?;
    s.know(DAY + 3, "茶")?;
    // Later meetings do not count towards it.
    s.read(DAY + 4, "b", 1, 5_000, &[("茶", 40)])?;
    // Never met, but looked up in b. And one without any trace.
    s.0.apply(json!({"op":"event","kind":"lookup","lang":"zh","word":"雪","book":"b","clock":{"at":ms(DAY+4,20)},"extra":{}}))?;
    s.know(DAY + 5, "雪")?;
    s.know(DAY + 6, "霜")?;
    let x = Ctx {
        c: &s.0.0,
        lang: "zh",
        l: Lang::Zh,
        v: &json!({"days":365}),
        today: DAY + 100,
        end: DAY + 100,
    };
    let all = read(&x, &shelf())?;
    let [a, b] = &all.books[..] else {
        panic!("{} books", all.books.len())
    };
    assert_eq!((a.gained(), b.gained()), (0.75, 1.25));
    assert_eq!(
        (all.loose, all.gains),
        (1, 3),
        "the whole is never given twice"
    );
    assert_eq!(a.value(3, 3_600_000), Some(0.375));
    assert_eq!(
        a.value(3, 3 * 3_600_000),
        None,
        "too little time for a rate"
    );
    // 茶 is 10 of the 300 running words of the books other than a.
    assert!((a.others - 0.75 * 100. * 10. / 300.).abs() < 1e-9);
    assert_eq!(a.pace.map(|p| p > 1.), Some(true));
    let v = s.ask(json!({}))?;
    assert_eq!(table(&v)["rows"][0]["cells"][0], "Title b");
    let v = s.ask(json!({"book_sort":"1-"}))?;
    assert_eq!(table(&v)["columns"][1]["on"], true);
    assert_eq!(table(&v)["columns"][1]["patch"]["book_sort"], "1+");
    let v = s.ask(json!({"book_least":180}))?;
    assert!(
        v["rows"]
            .to_string()
            .contains("2 books with less reading time not shown"),
        "{v:#}"
    );
    let v = s.ask(json!({"open":"made:a"}))?;
    assert!(
        v["rows"]
            .to_string()
            .contains("met 6 times here before, 75% of all its meetings"),
        "{v:#}"
    );
    let v = s.ask(json!({"compare":"a","open":"pair:b"}))?;
    assert_eq!(table(&v)["columns"][2]["label"], "Title b");
    assert_eq!(
        table(&v)["rows"][1]["cells"][1],
        "0.8 from 1 word · 0.4 an hour"
    );
    Ok(())
}
#[test]
fn progress_books_count_cards_and_studied_words() -> Result<()> {
    let mut s = Sim::new()?;
    s.0.apply(json!({"op":"scan","source":"anki:deck","lang":"zh","fold":true,"clock":{"at":ms(DAY+1,1)},"groups":[{"status":"Mature","words":["山"]},{"status":"Young","words":["水"]}]}))?;
    s.read(DAY + 2, "a", 1, 9_000, &[("山", 3), ("水", 2), ("雾", 5)])?;
    s.0.apply(json!({"op":"event","kind":"lookup","lang":"zh","word":"雾","book":"a","clock":{"at":ms(DAY+2,20)},"extra":{}}))?;
    // The card does not name the book, the lookup does. The note counts once.
    for h in [21, 22] {
        s.0.apply(json!({"op":"event","kind":"card","lang":"zh","word":"雾","clock":{"at":ms(DAY+2,h)},"extra":{"note":3}}))?;
    }
    let x = Ctx {
        c: &s.0.0,
        lang: "zh",
        l: Lang::Zh,
        v: &json!({"days":365}),
        today: DAY + 100,
        end: DAY + 100,
    };
    let all = read(&x, &shelf())?;
    let a = &all.books[0];
    assert_eq!(
        (a.cards.len(), a.met, a.studied, a.again.len()),
        (1, 10, 5, 1)
    );
    // Reinforcement: 雾 has a card, 山 and 水 came from Anki's first scan.
    let mut q = json!({"op":"lexicon","lang":"zh","today":DAY+10,"tab":"Reinforce","plan":{"order":["a","b","c"],"started":0},"again_floor":1});
    let v = s.0.view(q.clone(), Some(&shelf()))?;
    assert!(
        v["rows"]
            .to_string()
            .contains("recently learned words appear in 3 books"),
        "{v:#}"
    );
    q["plan"] = json!({"order":["a"]});
    let v = s.0.view(q, Some(&shelf()))?;
    assert!(
        v["rows"].to_string().contains("at least two unread books"),
        "{v:#}"
    );
    Ok(())
}
