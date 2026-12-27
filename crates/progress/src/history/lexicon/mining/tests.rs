use super::*;
use std::path::Path;

const DAY: i32 = 20000;
const HOUR: i64 = 3_600_000;
fn ms(day: i32, hour: i64) -> i64 {
    i64::from(day) * 86_400_000 + hour * HOUR
}
struct Sim(Store);
impl Sim {
    fn event(
        &mut self,
        kind: &str,
        day: i32,
        hour: i64,
        word: &str,
        book: &str,
        extra: Value,
    ) -> Result<()> {
        self.0
            .apply(json!({"op":"event","kind":kind,"lang":"zh","word":word,"book":book,"clock":{"at":ms(day,hour)},"extra":extra}))
            .map(|_| ())
    }
    fn meet(&mut self, day: i32, word: &str, book: &str) -> Result<()> {
        let session = format!("s-{book}-{day}");
        self.0.apply(json!({"op":"native","book":book,"lang":"zh","rows":[{"day":day,"session":session,"started":ms(day,11),"ended":ms(day,12),"ms":300000,"units":500}]}))?;
        self.0
            .apply(json!({"op":"event","kind":"encounter","lang":"zh","word":"","book":book,"session":session,"clock":{"at":ms(day,12)},"extra":{"start":0,"end":9,"postings":{(word):[0]}}}))
            .map(|_| ())
    }
    fn anki(&mut self, day: i32, status: &str, words: &[&str]) -> Result<()> {
        self.0
            .apply(json!({"op":"scan","source":"anki:deck","lang":"zh","fold":true,"clock":{"at":ms(day,20)},"groups":[{"status":status,"words":words}]}))
            .map(|_| ())
    }
    fn ask(&mut self, extra: Value) -> Result<Value> {
        let mut q = json!({"op":"lexicon","lang":"zh","today":DAY+100,"tab":"Mining","days":365});
        for (k, v) in extra.as_object().unwrap() {
            q[k] = v.clone()
        }
        let mut s = Shelf::default();
        for id in ["a", "b"] {
            s.add(
                shelf::Edition {
                    id: id.into(),
                    title: format!("Title {id}"),
                    ..Default::default()
                },
                Lang::Zh,
                true,
                false,
                &[("茶".into(), 3)],
                None,
                |_| (false, false),
            )
        }
        self.0.view(q, Some(&s))
    }
}
fn has(v: &Value, s: &str) {
    assert!(
        v["rows"].to_string().contains(s),
        "{s} is not in {:#}",
        v["rows"]
    )
}
fn sim() -> Result<Sim> {
    let mut db = Store::open(Path::new(":memory:"))?;
    db.apply(json!({"op":"settings","detail":true}))?;
    let mut s = Sim(db);
    s.0.apply(json!({"op":"scan","source":"manual","lang":"zh","fold":true,"clock":{"at":ms(DAY,1)},"groups":[{"status":"Listed","words":["旧"]}]}))?;
    Ok(s)
}
#[test]
fn progress_mining_follows_one_word() -> Result<()> {
    let mut s = sim()?;
    s.meet(DAY + 1, "漣漪", "a")?;
    s.event("lookup", DAY + 1, 13, "漣漪", "a", json!({}))?;
    s.event("save", DAY + 1, 14, "涟漪", "a", json!({}))?;
    s.event(
        "card",
        DAY + 3,
        9,
        "涟漪",
        "",
        json!({"note":5,"dict":"词典"}),
    )?;
    s.anki(DAY + 30, "Mature", &["涟漪"])?;
    s.meet(DAY + 40, "涟漪", "b")?;
    // Known before it was looked up, and mined before anything was recorded.
    s.event("lookup", DAY + 2, 9, "旧", "a", json!({}))?;
    s.event("lookup", DAY - 5, 9, "早", "a", json!({}))?;
    let v = s.ask(json!({}))?;
    has(&v, "1 word you mined");
    for stage in [
        "Met in a book · 1",
        "Looked up · 1",
        "Saved · 1",
        "Card · 1",
        "Mature · 1",
        "Met after maturity · 1",
    ] {
        has(&v, stage)
    }
    has(
        &v,
        "Left out · 1 already known, 1 from before the vocabulary was recorded",
    );
    // Thirty days are enough for the card and maturity, not for meeting it again.
    let v = s.ask(json!({"follow":30}))?;
    has(&v, "Mature · 1");
    has(&v, "Met after maturity · 0");
    // The word itself, its book and its dictionary.
    has(
        &s.ask(json!({"open":"stage:5"}))?,
        &format!("mature {}", date(DAY + 30)),
    );
    has(&s.ask(json!({"mined_by":"Book"}))?, "Title a");
    has(&s.ask(json!({"mined_by":"Dictionary"}))?, "词典");
    has(&s.ask(json!({"mined_by":"Month"}))?, &date(DAY + 1)[..7]);
    has(&s.ask(json!({"mined_by":"Language"}))?, "Chinese");
    Ok(())
}
#[test]
fn progress_mining_separates_kinds_of_links() -> Result<()> {
    let mut s = sim()?;
    // Straight to a card, twice the same note, then another note for the word.
    for (h, note) in [(1, 7), (2, 7), (3, 8)] {
        s.event("card", DAY + 1, h, "茶", "a", json!({"note":note}))?;
    }
    // Refused cards are attempts, never cards.
    s.event("attempt", DAY + 1, 4, "酒", "a", json!({"reason":"exists"}))?;
    s.event("attempt", DAY + 1, 5, "酒", "a", json!({"reason":"failed"}))?;
    // Looked up and carded without saving. Its book is that of the lookup.
    s.event("lookup", DAY + 2, 1, "雾", "b", json!({}))?;
    s.event("card", DAY + 2, 2, "雾", "", json!({"note":9}))?;
    // Looked up only.
    s.event("lookup", DAY + 2, 3, "霜", "b", json!({}))?;
    let v = s.ask(json!({}))?;
    has(&v, "3 words you mined");
    has(
        &v,
        "3 cards for 2 words · 1 not made because the note exists · 1 refused or failed",
    );
    has(&v, "Straight to a card 1");
    has(&v, "Looked up, then a card without saving 1");
    has(&v, "No card yet 1");
    has(&v, "Card · 2 · 67%");
    has(&s.ask(json!({"open":"stage:none"}))?, "霜 · looked up");
    // A word without its full time is not a failure.
    s.event("lookup", DAY + 95, 1, "雪", "b", json!({}))?;
    let v = s.ask(json!({}))?;
    has(&v, "4 words you mined");
    has(&v, "1 is still waiting");
    has(&v, "Card · 2 · 67%");
    has(&s.ask(json!({"follow":0}))?, "Card · 2 · 50%");
    let v = s.ask(json!({"mined_by":"Book","follow":0}))?;
    let table = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["table"].is_object())
        .unwrap();
    assert_eq!(table["table"]["rows"][0]["cells"][0], "Title b");
    assert_eq!(table["table"]["rows"][0]["cells"][1], "3");
    assert_eq!(created(&s.0.0, "zh", DAY + 100)?.values().sum::<i64>(), 3);
    Ok(())
}
