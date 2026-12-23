use super::*;

const DAY: i32 = 20_805;
fn store() -> Result<Store> {
    let mut s = Store::open(std::path::Path::new(":memory:"))?;
    for (i, day) in [DAY - 200, DAY - 100, DAY - 5, DAY].into_iter().enumerate() {
        s.apply(json!({"op":"event","kind":"lookup","lang":"zh","word":format!("字{i}"),"book":"","session":"",
            "clock":{"at":i64::from(day)*86_400_000+36_000_000,"offset":0,"hour":0},"extra":{}}))?;
    }
    Ok(s)
}
fn ask(s: &mut Store, mut q: Value) -> Result<Value> {
    q["op"] = json!("lexicon");
    q["lang"] = json!("zh");
    q["today"] = json!(DAY);
    s.apply(q)
}
fn go(v: &Value) -> Value {
    let main = v["board"]["main"].as_array().unwrap();
    main.iter().find(|b| b["t"] == "ends").unwrap()["go"].clone()
}
fn left(s: &mut Store) -> Result<i64> {
    Ok(s.apply(json!({"op":"status","lang":"zh"}))?["events"]
        .as_i64()
        .unwrap())
}
#[test]
fn progress_manage_removal_deletes_only_what_was_counted() -> Result<()> {
    let mut s = store()?;
    let all = left(&mut s)?;
    let v = ask(&mut s, json!({"tab":"Remove history"}))?;
    let first = go(&v);
    assert_eq!(first["label"], "Delete 2 events", "{v}");
    // Looking at it deletes nothing, and neither does another scope.
    let every = go(&ask(&mut s, json!({"tab":"Remove history","rm_keep":0}))?);
    assert_eq!(every["label"], "Delete 4 events");
    assert_eq!(left(&mut s)?, all);
    // An old event arrives before the confirmation.
    s.apply(
        json!({"op":"event","kind":"lookup","lang":"zh","word":"迟","book":"","session":"",
        "clock":{"at":i64::from(DAY-150)*86_400_000,"offset":0,"hour":0},"extra":{}}),
    )?;
    let v = ask(
        &mut s,
        json!({"tab":"Remove history","command":first["send"]}),
    )?;
    assert!(
        v["patch"]["told"]
            .as_str()
            .unwrap()
            .contains("Nothing was deleted"),
        "{v}"
    );
    assert_eq!(go(&v)["label"], "Delete 3 events");
    assert_eq!(left(&mut s)?, all + 1);
    let v = ask(
        &mut s,
        json!({"tab":"Remove history","command":go(&v)["send"]}),
    )?;
    assert_eq!(v["patch"]["tab"], "Privacy");
    assert_eq!(v["board"]["title"], "Data & privacy");
    assert_eq!(v["patch"]["told"], "3 events deleted.");
    assert_eq!(left(&mut s)?, 2);
    // The same confirmation again finds other numbers.
    ask(
        &mut s,
        json!({"tab":"Remove history","command":first["send"]}),
    )?;
    assert_eq!(left(&mut s)?, 2);
    Ok(())
}
#[test]
fn progress_manage_a_wrong_date_removes_nothing() -> Result<()> {
    let mut s = store()?;
    for bad in ["", "2026", "2999-01-01"] {
        let v = ask(&mut s, json!({"tab":"Remove history","rm_from":bad}))?;
        assert_eq!(go(&v)["off"], true, "{bad}");
        assert!(go(&v)["send"].is_null());
    }
    let v = ask(
        &mut s,
        json!({"tab":"Remove history","rm_from":date(DAY - 5)}),
    )?;
    assert_eq!(go(&v)["label"], "Delete 2 events");
    Ok(())
}
#[test]
fn progress_manage_pauses_and_resumes() -> Result<()> {
    let mut s = store()?;
    let switch = |v: &Value, i: usize| {
        v["board"]["main"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|b| b["t"] == "switch")
            .nth(i)
            .unwrap()["button"]
            .clone()
    };
    let v = ask(&mut s, json!({"tab":"Privacy"}))?;
    assert_eq!(switch(&v, 0)["on"], true);
    assert_eq!(switch(&v, 1)["on"], false);
    let v = ask(
        &mut s,
        json!({"tab":"Privacy","command":switch(&v,1)["send"]}),
    )?;
    assert_eq!(switch(&v, 1)["on"], true);
    let v = ask(
        &mut s,
        json!({"tab":"Privacy","command":switch(&v,0)["send"]}),
    )?;
    assert_eq!(
        (switch(&v, 0)["on"].clone(), switch(&v, 1)["off"].clone()),
        (json!(false), json!(true))
    );
    let v = ask(
        &mut s,
        json!({"tab":"Privacy","command":switch(&v,0)["send"]}),
    )?;
    assert_eq!(
        s.apply(json!({"op":"status","brief":true}))?,
        json!({"paused":false,"detail":true})
    );
    // These pages are never the ones a new start opens.
    assert!(v["remember"].is_null());
    let back = ask(&mut s, json!({"restore":true}))?;
    assert!(back["patch"]["tab"].is_null(), "{}", back["patch"]);
    for open in ["sources", "storage"] {
        let v = ask(
            &mut s,
            json!({"tab":"Privacy","open":open,"sync":{"on":true,"chosen":5,"sent":1,"last":DAY-1}}),
        )?;
        assert!(v["board"]["back"].is_object());
        if open == "sources" {
            assert!(
                v.to_string()
                    .contains("Waits for Sessions, Vocabulary and Saved words")
            )
        }
    }
    Ok(())
}
