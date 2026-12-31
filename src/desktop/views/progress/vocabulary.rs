use super::*;
use crate::app::{Route, VocabPage};
use crate::dict_popup::WordLookup;
use crate::stats_engine::ShelfInput;
use hanstat::{
    anki::{SegConfig, progress::Scan},
    progress_history as db,
    segment::SegmenterKind,
};
use hanstat_progress::history::Result;
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Panel {
    pub(super) query: Value,
    back: Vec<(Value, gpui::ScrollHandle)>,
    scroll: gpui::ScrollHandle,
    /// Where the page being loaded is scrolled to. The page on screen keeps
    /// its own place until then: a short one would cut the offset down.
    coming: Option<gpui::ScrollHandle>,
    pub(super) focus: Option<(usize, usize)>,
    pub data: Value,
    job: Option<Arc<Scan>>,
    /// The job only reads. Going elsewhere may leave it behind.
    reading: bool,
    message: String,
    /// How long the page being loaded has taken, in steps of [`WAITS`].
    waited: usize,
    /// The place `data` belongs to. Another one shows its own title at once
    /// and is filled in when its answer arrives.
    shown: Value,
    /// The board as it was answered, before a pinned goal took its place.
    plain: Value,
    /// Where the open menu is among the stops of the keyboard.
    pub(super) opened: std::cell::Cell<Option<usize>>,
    page: u64,
    pub(super) inputs: std::collections::BTreeMap<String, Entity<TextInput>>,
    pub(super) hover: std::rc::Rc<std::cell::Cell<Option<(usize, usize)>>>,
    /// The character matrix: where it is scrolled to, and its width.
    pub(super) matrix: gpui::UniformListScrollHandle,
    pub(super) wide: std::rc::Rc<std::cell::Cell<f32>>,
    /// The day beside the page scrolls on its own.
    side: gpui::ScrollHandle,
    /// The control of a board the keyboard is on.
    pub(super) stop: Option<usize>,
    /// The open list of choices, and the one the keyboard is on.
    pub(super) menu: String,
    pub(super) choice: usize,
    /// The list of the board stands in its own column.
    pub(super) long: std::cell::Cell<bool>,
    /// What the page was made from. Newer records load it again.
    pub(super) made: Option<super::Revision>,
    /// The field that takes the keyboard once its page is there.
    pub(super) type_in: Option<&'static str>,
    /// Bring the figures below the page (or a named section anchor) into view once they are there.
    reveal: std::cell::RefCell<Option<String>>,
    /// Query of the currently running read-only load, so repeat clicks do not cancel and restart it.
    in_flight: Option<Value>,
    /// Asked while a page was loading.
    again: bool,
    /// The picture a recap describes, as it will be saved.
    pub(super) picture: Option<Picture>,
}
/// Milliseconds until a page still loading shows its outline, and until it
/// says that it is working.
const WAITS: [u64; 2] = [120, 400];
pub(super) struct Picture {
    pub view: Arc<gpui::RenderImage>,
    pixels: Arc<image::RgbaImage>,
}
impl Panel {
    pub fn at(query: Value) -> Self {
        Self {
            query,
            ..Default::default()
        }
    }
    /// Where the opened day begins among the rows.
    fn split(&self) -> Option<usize> {
        self.data["panel"].as_u64().map(|n| n as usize)
    }
    /// Keep this page and its place for Back. The next one starts at its top.
    fn leave(&mut self) {
        let scroll = self
            .coming
            .replace(Default::default())
            .unwrap_or_else(|| self.scroll.clone());
        self.back.push((self.query.clone(), scroll))
    }
}
pub(super) fn items<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map(Vec::as_slice).unwrap_or_default()
}
/// The Library's analysis, kept until the vocabulary or the Library changes.
pub type ShelfKey = (Lang, usize, u64, u64, u64);
/// The analysis made last, while anything still uses it. Pages that ask for it
/// at the same time wait for one another here instead of each building it.
static LAST_SHELF: std::sync::Mutex<
    Option<(
        ShelfKey,
        std::sync::Weak<hanstat_progress::history::shelf::Shelf>,
    )>,
> = std::sync::Mutex::new(None);
/// Run the work of a page on a thread of its own. The shared background threads
/// of Windows cannot unwind, so a failure there would close the whole app, and
/// their stacks are small. Here it becomes a message on the page.
pub(super) fn apart<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("progress-page".into())
            .stack_size(16 << 20)
            .spawn_scoped(s, work)?
            .join()
            .unwrap_or_else(|_| {
                Err(
                    "This page could not be worked out. The details are in Settings › System."
                        .into(),
                )
            })
    })
}
pub type SharedShelf = Arc<hanstat_progress::history::shelf::Shelf>;
pub(super) fn tab(p: &ProgressState) -> &str {
    p.vocab.query["tab"].as_str().unwrap_or("Vocabulary")
}
/// The fields of a board, by key.
fn fields(b: &Value) -> Vec<&Value> {
    items(b, "main")
        .iter()
        .chain(items(b, "form"))
        .flat_map(|v| match v["t"].as_str() {
            Some("find") => vec![v],
            Some("fields") => items(v, "fields")
                .iter()
                .filter(|f| f["key"].is_string() && f["menu"].is_null())
                .collect(),
            _ => vec![],
        })
        .collect()
}
/// A field of a board answers while it is typed in.
fn live(f: &Value, cx: &mut Context<YeduApp>) -> Entity<TextInput> {
    let find = f["t"] == "find";
    let key = f["key"].as_str().unwrap_or_default().to_owned();
    let with = f["with"].clone();
    let parent = cx.weak_entity();
    let (done, left) = (parent.clone(), parent.clone());
    let hint = if find {
        f["label"].as_str().unwrap_or_default().to_owned()
    } else if f["kind"] == "date" {
        "YYYY-MM-DD".into()
    } else {
        String::new()
    };
    let icon = if find {
        Some(crate::icons::Icon::Find)
    } else {
        None
    };
    let trailing = match (find, f["kind"] == "date") {
        (true, _) => None,
        (_, true) => Some(crate::icons::Icon::Calendar),
        _ => Some(crate::icons::Icon::Edit),
    };
    let unit = f["unit"].as_str().unwrap_or_default().to_owned();
    let value = f["value"].as_str().unwrap_or_default().to_owned();
    cx.new(|cx| {
        let mut input = TextInput::new(hint, icon, cx)
            .on_change(move |text, w, cx| {
                let (parent, key, with, text) =
                    (parent.clone(), key.clone(), with.clone(), text.to_owned());
                w.defer(cx, move |_, cx| {
                    let _ = parent.update(cx, |app, cx| {
                        let h = &mut app.progress.vocab;
                        h.query[&key] = json!(text);
                        for (k, v) in with.as_object().into_iter().flatten() {
                            h.query[k] = v.clone()
                        }
                        load(app, "", cx)
                    });
                })
            })
            .on_submit(move |_, w, cx| {
                let done = done.clone();
                w.defer(cx, move |w, cx| {
                    let _ = done.update(cx, |app, cx| {
                        app.focus_handle.focus(w);
                        // Enter in the search opens the best match.
                        let first = items(&app.progress.vocab.data["board"], "main")
                            .iter()
                            .find(|v| find && v["t"] == "rows")
                            .and_then(|v| items(v, "rows").first())
                            .map(|r| r["button"].clone());
                        if let Some(b) = first {
                            activate(app, &b, cx)
                        }
                        cx.notify()
                    });
                })
            })
            .on_cancel(move |w, cx| {
                let left = left.clone();
                w.defer(cx, move |w, cx| {
                    let _ = left.update(cx, |app, cx| {
                        app.focus_handle.focus(w);
                        cx.notify()
                    });
                })
            });
        input.tall = true;
        input.trailing = trailing;
        input.unit = unit.into();
        input.set_value(value);
        input
    })
}
/// The analysis at hand, or what it takes to make it.
pub(super) enum Source {
    Ready(SharedShelf),
    Make(ShelfKey, Box<ShelfInput>),
}
pub(super) fn shelf_source(app: &mut YeduApp, lang: Lang) -> (ShelfKey, Source) {
    let knowledge = app.reader_knowledge[lang].clone();
    let key = (
        lang,
        knowledge.as_ref().map_or(0, |k| Arc::as_ptr(k) as usize),
        app.store.books_rev,
        app.store.columns_rev,
        app.known_rev,
    );
    // An outdated one goes before its successor is made: they are large.
    app.progress.shelf.take_if(|(k, _)| *k != key);
    if let Some((_, s)) = &app.progress.shelf {
        return (key, Source::Ready(s.clone()));
    }
    let known = &app.store.known;
    let input = ShelfInput {
        lang,
        entries: app.store.history.rows(lang).to_vec(),
        settings: app.store.settings.clone(),
        known: knowledge.is_none().then(|| known.clone()),
        read: known
            .read
            .iter()
            .map(|m| (m.id.clone(), (m.finished, m.read)))
            .collect(),
        columns: app.store.columns.clone(),
        knowledge,
    };
    (key, Source::Make(key, Box::new(input)))
}
/// The analysis for this key: the one another page just made, or a new one.
fn make_shelf(key: ShelfKey, input: ShelfInput) -> SharedShelf {
    let mut last = LAST_SHELF
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(s) = last
        .as_ref()
        .filter(|(k, _)| *k == key)
        .and_then(|(_, s)| s.upgrade())
    {
        return s;
    }
    let made = Arc::new(crate::stats_engine::progress_shelf(input));
    *last = Some((key, Arc::downgrade(&made)));
    made
}
/// Ask with the analysis at hand, and again with a fresh one if it was needed.
pub(super) fn request_with(
    query: Value,
    source: Source,
    shelf: &mut Option<SharedShelf>,
) -> Result<Value> {
    let (key, input) = match source {
        Source::Ready(s) => return db::view(query, Some(&*shelf.insert(s))),
        Source::Make(key, input) => (key, input),
    };
    let first = db::view(query.clone(), None)?;
    if first["need"] != "shelf" {
        return Ok(first);
    }
    let made = make_shelf(key, *input);
    *shelf = Some(made.clone());
    // What the first pass decided is part of the question now, and its
    // command has been carried out.
    let mut again = query;
    if again["op"] == "goals" && again["page"].is_object() {
        again["page"]["command"] = Value::Null;
        for (k, v) in first["patch"].as_object().into_iter().flatten() {
            again["page"][k] = v.clone();
        }
    } else {
        again["command"] = Value::Null;
        if again["op"] == "goals" {
            again["action"] = json!("list");
        }
        for (k, v) in first["patch"].as_object().into_iter().flatten() {
            again[k] = v.clone();
        }
    }
    let mut out = db::view(again, Some(&made))?;
    if first["patch"].is_object() {
        out["patch"] = first["patch"].clone()
    }
    if first["changed"] == true {
        out["changed"] = json!(true)
    }
    if !first["created"].is_null() {
        out["created"] = first["created"].clone()
    }
    Ok(out)
}
/// How the vocabulary grew, or the history of one word.
pub fn open(app: &mut YeduApp, lang: Lang, word: Option<String>, cx: &mut Context<YeduApp>) {
    let query = if word.is_some() {
        json!({"tab":"Vocabulary","word":word})
    } else {
        json!({"tab":"Vocabulary"})
    };
    show(app, lang, query, cx)
}
/// Prepare for one book, or see what it taught.
pub fn book(app: &mut YeduApp, lang: Lang, tab: &str, id: &str, cx: &mut Context<YeduApp>) {
    show(app, lang, json!({"tab":tab,"book":id}), cx)
}
/// Everything recorded on one day.
pub fn day(app: &mut YeduApp, lang: Lang, day: i32, cx: &mut Context<YeduApp>) {
    show(
        app,
        lang,
        json!({"tab":"Calendar","shown":day,"day":day}),
        cx,
    )
}
/// The Library's ticked books: one to prepare for, or several to compare.
pub fn selection(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    let picked = app
        .store
        .books
        .iter()
        .filter(|b| app.lib_selected_ids.contains(&b.id))
        .map(|b| (b.id.clone(), b.lang))
        .collect::<Vec<_>>();
    let Some((id, lang)) = picked.first().cloned() else {
        return;
    };
    if picked.len() == 1 {
        return book(app, lang, "Prepare", &id, cx);
    }
    let ids = picked
        .iter()
        .filter(|b| b.1 == lang)
        .map(|b| &b.0)
        .collect::<Vec<_>>();
    show(
        app,
        lang,
        json!({"tab":"Coverage","set":"picked","picked":ids}),
        cx,
    )
}
/// Coming back to an open section: books or words may have changed since.
pub fn entered(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    load(app, "", cx)
}
/// A Progress section at a given place, for example one book.
pub fn show(app: &mut YeduApp, lang: Lang, query: Value, cx: &mut Context<YeduApp>) {
    if app.library_lang != lang {
        app.library_lang = lang;
        app.library_all_langs = false;
        app.lib_selected_ids.clear();
        app.store.settings.set_library_lang(lang);
        let _ = app.store.settings.save();
        app.trigger_library_recompute(cx);
    }
    let already = app.route == Route::Progress;
    app.progress.lang = lang;
    app.progress.vocab = Panel::at(query);
    app.navigate(Route::Progress, cx);
    if already {
        load(app, "", cx)
    }
}
/// Save text the core prepared, such as a study list.
fn export(b: Value, cx: &mut Context<YeduApp>) {
    cx.spawn(async move |this, cx| {
        let done = cx
            .background_executor()
            .spawn(async move {
                let name = b["name"].as_str().unwrap_or("progress.txt");
                let name = name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
                let path =
                    super::ask_file(|| rfd::FileDialog::new().set_file_name(name).save_file())??;
                Some(std::fs::write(path, b["text"].as_str().unwrap_or_default()))
            })
            .await;
        let _ = this.update(cx, |app, cx| match done {
            Some(Ok(())) => app.push_toast("Saved", cx),
            Some(Err(e)) => app.push_toast(e.to_string(), cx),
            None => {}
        });
    })
    .detach()
}
fn execute(
    lang: Lang,
    query: Value,
    action: &str,
    job: &Scan,
    config: Option<SegConfig>,
    source: Source,
    shelf: &mut Option<SharedShelf>,
) -> Result<(Value, String)> {
    db::flush();
    let tag = lang.tag();
    let mut query = query;
    if let Some(word) = query["word"].as_str().map(str::to_owned) {
        query["aggregate"] = json!(hanstat::reading_stats::lookup_of(&word, lang).map(|l| l.count));
        query["is_saved"] = json!(crate::saved_words::has_for_lang(&word, tag).ok());
    }
    if query["tab"] == "Forecast"
        && let Ok(all) = crate::saved_words::list()
    {
        query["saved"] = all
            .into_iter()
            .filter(|e| e.fields.get("language").is_none_or(|l| l == tag))
            .map(|e| json!(e.word))
            .collect()
    }
    if query["tab"] == "Frequency" {
        let root = hanstat::dict::root();
        query["rank_dicts"] = hanstat_dict::manage::rank_lists(&root, lang)
            .into_iter()
            .map(|(id, title)| json!({"id":id,"title":title}))
            .collect();
        if query["command"]["do"] == "ranks_dict" {
            let id = query["command"]["dict"].as_str().unwrap_or_default();
            let (name, numbers, text) = hanstat_dict::manage::rank_list(&root, id)?;
            query["command"] =
                json!({"do":"ranks","name":name,"numbers":numbers,"text":text,"clock":db::stamp()})
        }
        if action == "ranks_file" {
            let picked = super::ask_file(|| {
                rfd::FileDialog::new()
                    .add_filter("Word list", &["txt", "tsv", "csv"])
                    .add_filter("All files", &["*"])
                    .pick_file()
            });
            let Some(path) = picked.flatten() else {
                return Ok((request_with(query, source, shelf)?, String::new()));
            };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            query["command"] = json!({"do":"ranks","name":name,"path":path,"clock":db::stamp()})
        }
    }
    let mut cmd = json!({"op":"reviews","lang":tag,"action":action,"identity":query["source"],"clock":db::stamp(),"batch":query["batch"],"token":query["token"]});
    let mut msg = String::new();
    let mut staged = false;
    match action {
        "scan" | "read" => {
            let file = if let Some(seg) = config {
                match hanstat::anki::progress::scan(&seg, job) {
                    Ok(batch) => serde_json::to_string(&batch)?,
                    Err(error) if job.cancel.load(Ordering::Relaxed) => {
                        return Ok((request_with(query, source, shelf)?, error.to_string()));
                    }
                    Err(error) => return Err(error),
                }
            } else if let Some(path) = super::ask_file(|| {
                rfd::FileDialog::new()
                    .add_filter("Progress", &["json"])
                    .pick_file()
            })
            .flatten()
            {
                std::fs::read_to_string(path)?
            } else {
                return Ok((request_with(query, source, shelf)?, msg));
            };
            cmd["action"] = json!("stage");
            cmd["scan"] = json!(action == "scan");
            cmd["file"] = json!(file);
            db::request(cmd)?;
            staged = true;
            if query["tab"] != "Import" {
                query["tab"] = json!("Import");
            }
        }
        "export" => {
            let name = format!("hanstat-progress-{tag}.json");
            if let Some(path) =
                super::ask_file(|| rfd::FileDialog::new().set_file_name(name).save_file()).flatten()
            {
                let data = db::request(cmd)?;
                std::fs::write(path, data["file"].as_str().ok_or("Missing export")?)?;
                msg = "Review data saved".into()
            }
        }
        "undo" | "link" | "commit" | "discard" | "drop_cursor" => {
            if action == "link" {
                cmd["action"] = json!("commit");
                cmd["link"] = query["source"].clone()
            }
            let result = db::request(cmd)?;
            msg = if result["duplicate"] == true {
                "Already imported"
            } else if action == "drop_cursor" {
                "Paused scan discarded"
            } else if action == "discard" {
                "Preview discarded"
            } else {
                "Review history updated"
            }
            .into();
            db::GOAL_VERSION.fetch_add(1, Ordering::Relaxed);
        }
        _ => {}
    }
    let mut res = request_with(query, source, shelf)?;
    if staged {
        if !res["patch"].is_object() {
            res["patch"] = json!({});
        }
        res["patch"]["tab"] = json!("Import");
    }
    Ok((res, msg))
}
/// The Reading Path as it is now, for the page that suggests another order.
fn path(app: &YeduApp, lang: Lang) -> Value {
    let Some(plan) = app
        .computed_plan
        .as_ref()
        .filter(|p| p.lang == lang && !app.lib_stats_loading)
    else {
        return json!({"wait":true});
    };
    let used = app.plan_settings.reinforced(lang).unwrap_or_default();
    json!({
        "order":plan.steps.iter().map(|s|&s.book_id).collect::<Vec<_>>(),
        "started":plan.steps.iter().take_while(|s|s.from.is_some()).count(),
        "keep":app.plan_settings.keep_series,
        "days":used.days,
        "floor":used.floor,
    })
}
/// The Library finished working out the path or stats.
pub fn path_ready(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    let h = &app.progress.vocab;
    if matches!(h.query["tab"].as_str(), Some("Reinforce" | "Collection")) {
        load(app, "", cx)
    }
}
/// Lightweight book catalogue so journal/Explore/awards avoid a full Shelf build.
fn catalog(app: &YeduApp, lang: Lang) -> Value {
    use hanstat::reading_stats as rs;
    let mut finished = rs::with(|s| {
        let mut out = std::collections::BTreeMap::new();
        for (id, b) in &s.books {
            if b.lang == lang
                && let Some(t) = b.finished
            {
                out.insert(id.clone(), rs::day_of(t, &s.settings));
            }
        }
        for m in app.store.known.read.iter().filter(|m| m.lang() == lang) {
            if let Some(day) = m
                .finished
                .or_else(|| (m.read > 0).then(|| rs::day_of(m.read, &s.settings)))
            {
                out.entry(m.id.clone())
                    .and_modify(|d| *d = (*d).min(day))
                    .or_insert(day);
            }
        }
        out
    });
    let mut rows: Vec<Value> = app
        .store
        .books
        .iter()
        .filter(|b| b.lang == lang)
        .map(|b| {
            let series = app
                .store
                .settings
                .book_series
                .get(&b.id)
                .and_then(|s| s.series.clone())
                .unwrap_or_default();
            json!({"id":b.id,"title":b.title,"series":series,"read":b.progress,"finished":finished.remove(&b.id)})
        })
        .collect();
    rows.extend(
        finished
            .into_iter()
            .map(|(id, day)| json!({"id":id,"finished":day})),
    );
    json!(rows)
}
/// The books with the figures the Library shows for them.
fn library(app: &YeduApp, lang: Lang) -> Value {
    let vocab = app.lib_vocab_stats.as_ref().filter(|s| s.lang == lang);
    let style_on = app.store.settings.writing_style;
    app.store.books.iter().filter(|b| b.lang == lang).map(|b| {
        let known = vocab.and_then(|s| s.book_known_now.get(&b.id).copied()).or(b.known_pct);
        let style = vocab.filter(|_| style_on).and_then(|s| s.style_offsets.get(&b.id).copied()).unwrap_or(0.);
        json!({"id":b.id,"title":b.title,"units":b.han_total,"ms":(b.extra.est_minutes_total * 60_000.) as i64,
            "state":if b.is_completed() {"finished"} else if b.progress > 0. {"reading"} else {"new"},
            "band":known.map(|p| hanstat_reading_core::vocab::Difficulty::from_percent(p - style).index())})
    }).collect()
}
/// The daily goal over time, whether listening counts for it, and the week start day.
fn tracker(app: &YeduApp) -> Value {
    let s = &app.store.summary;
    let week_start = hanstat::reading_stats::with(|st| st.settings.week_start_day.min(6));
    json!({
        "goals":s.goals.iter().map(|g|json!([g.from_day,g.minutes,g.chars])).collect::<Vec<_>>(),
        "listening":s.goal_listening,
        "week_start":week_start,
    })
}
/// The achievements a session reached, told in one line. A daily goal that is
/// being celebrated goes first and keeps its cheer.
pub fn check_achievements(app: &mut YeduApp, lang: Lang, cx: &mut Context<YeduApp>) {
    let (key, source) = shelf_source(app, lang);
    let query = json!({"op":"awards","lang":lang.tag(),"today":app.progress.today(),"tracker":tracker(app),"catalog":catalog(app, lang),"clock":db::stamp(),"announce":true});
    cx.spawn(async move |this, cx| {
        let (result, shelf) = cx
            .background_executor()
            .spawn(async move {
                let mut shelf = None;
                let result = apart(|| {
                    db::flush();
                    request_with(query, source, &mut shelf)
                });
                (result, shelf)
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            if let Some(s) = shelf {
                app.progress.shelf = Some((key, s))
            }
            match result {
                Ok(v) => {
                    if let Some(say) = v["say"].as_str() {
                        app.tell_achievement(say.to_owned(), cx)
                    }
                }
                Err(e) => eprintln!("Achievements: {e}"),
            }
        });
    })
    .detach()
}
fn load(app: &mut YeduApp, action: &str, cx: &mut Context<YeduApp>) {
    let lang = app.progress.lang;
    let today = app.progress.today();
    let made = super::revision(app);
    let h = &mut app.progress.vocab;
    if h.job.is_some() {
        h.again |= action.is_empty();
        return;
    }
    h.made = Some(made);
    h.reading = action.is_empty() && !h.query["command"].is_object();
    h.in_flight = h.reading.then(|| h.query.clone());
    h.focus = None;
    h.hover.set(None);
    let mut q = h.query.clone();
    // A command runs once. Refreshing later must not repeat it.
    if let Some(q) = h.query.as_object_mut() {
        q.remove("command");
        q.remove("restore");
        q.remove("told");
    }
    if matches!(q["tab"].as_str(), Some("Privacy" | "Remove history")) {
        q["manage"] = app.progress.history.told();
        q["sync"] = super::history::shared()
    }
    if q["tab"] == "Overview" {
        q["sync"] = super::history::shared();
        q["shelf_size"] = json!(app.store.books.iter().filter(|b| b.lang == lang).count())
    }
    if q["tab"] == "Reinforce" {
        q["plan"] = path(app, lang)
    }
    if q["tab"] == "Collection" {
        q["library"] = library(app, lang)
    }
    if q["day"].is_number()
        || matches!(q["tab"].as_str(), Some("Explore" | "Calendar" | "Timeline"))
    {
        q["catalog"] = catalog(app, lang)
    }
    q["tracker"] = tracker(app);
    if q["tab"] == "Achievements" {
        q["clock"] = db::stamp()
    }
    let goals = super::goals::PAGES.contains(&q["tab"].as_str().unwrap_or_default());
    // A goal page answers from the catalogue and the marks beside its query.
    let frame = goals.then(|| super::goals::frame(app));
    let h = &mut app.progress.vocab;
    if !goals {
        q["op"] = json!("lexicon");
        q["lang"] = json!(lang.tag());
        q["today"] = json!(today);
        q["token"] = h.data["token"].clone();
        q["batch"] = h.data["batch"].clone();
    }
    let job = Arc::new(Scan::default());
    h.job = Some(job.clone());
    h.message.clear();
    // Another page takes the place of this one before its figures are there.
    let place = json!([h.query["tab"], h.query["word"]]);
    if h.shown != place {
        h.shown = place;
        h.data = Value::Null;
        h.plain = Value::Null;
        h.picture = None;
        h.page += 1;
        h.menu.clear()
    }
    // One that takes its time says that it was heard.
    h.waited = 0;
    let id = job.clone();
    cx.spawn(async move |this, cx| {
        let mut past = 0;
        for ms in WAITS {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(ms - past))
                .await;
            past = ms;
            let on = this.update(cx, |app, cx| {
                let h = &mut app.progress.vocab;
                let on = h.job.as_ref().is_some_and(|j| Arc::ptr_eq(j, &id));
                if on {
                    h.waited += 1;
                    cx.notify()
                }
                on
            });
            if !on.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
    let config = (action == "scan").then(|| {
        let kind = if lang.is_latin() {
            SegmenterKind::European
        } else if lang.is_ko() {
            SegmenterKind::Kiwi
        } else if lang.is_ja() {
            SegmenterKind::Sudachi
        } else {
            SegmenterKind::Ltp
        };
        SegConfig::for_lang(
            kind,
            lang,
            &crate::stats_engine::user_words_for(lang, &app.store.known),
        )
    });
    if config.is_some() {
        let id = job.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
                if !this
                    .update(cx, |app, cx| {
                        cx.notify();
                        app.progress
                            .vocab
                            .job
                            .as_ref()
                            .is_some_and(|j| Arc::ptr_eq(j, &id))
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
    let action = action.to_owned();
    let (key, source) = shelf_source(app, lang);
    let words = app.dict_engine.words();
    if q["command"].is_object() {
        q["command"]["clock"] = db::stamp()
    }
    cx.spawn(async move |this, cx| {
        let worker = job.clone();
        let result = cx
            .background_executor()
            .spawn(async move {
                let mut shelf = None;
                let result = apart(|| {
                    let (mut data, msg) = match frame {
                        Some(f) => (f.ask(q, source, &mut shelf)?, String::new()),
                        None => execute(lang, q, &action, &worker, config, source, &mut shelf)?,
                    };
                    local_times(&mut data);
                    whole_day(&mut data);
                    if data["board"].is_object() {
                        glosses(&words, lang, &mut data["board"])
                    }
                    Ok((data, msg))
                });
                (result, shelf)
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            let (result, shelf) = result;
            if let Some(s) = shelf {
                app.progress.shelf = Some((key, s))
            }
            let h = &mut app.progress.vocab;
            if !h.job.as_ref().is_some_and(|j| Arc::ptr_eq(j, &job)) {
                return;
            }
            h.job = None;
            h.in_flight = None;
            if let Some(scroll) = h.coming.take() {
                h.scroll = scroll
            }
            match result {
                Ok((mut data, msg)) => {
                    let from = h.query["tab"].clone();
                    for (k, v) in data["patch"].as_object().into_iter().flatten() {
                        h.query[k] = v.clone()
                    }
                    // An action that leads to another page starts it at its top.
                    if h.query["tab"] != from {
                        h.stop = None;
                        h.scroll = Default::default();
                        h.back.pop_if(|b| b.0["tab"] == h.query["tab"]);
                    }
                    let mut old = std::mem::take(&mut h.inputs);
                    h.inputs = items(&data, "rows")
                        .iter()
                        .filter_map(|r| Some((r["input"].as_str()?.to_owned(), field(r, cx))))
                        .collect();
                    for f in fields(&data["board"]) {
                        let key = f["key"].as_str().unwrap_or_default();
                        // One being typed in keeps its cursor.
                        let input = match old.remove(key) {
                            Some(i) => {
                                let new = f["value"].as_str().unwrap_or_default();
                                let unit = f["unit"].as_str().unwrap_or_default().to_owned();
                                let find = f["t"] == "find";
                                let hint = if find {
                                    f["label"].as_str().unwrap_or_default().to_owned()
                                } else if f["kind"] == "date" {
                                    "YYYY-MM-DD".into()
                                } else {
                                    String::new()
                                };
                                let trailing = match (find, f["kind"] == "date") {
                                    (true, _) => None,
                                    (_, true) => Some(crate::icons::Icon::Calendar),
                                    _ => Some(crate::icons::Icon::Edit),
                                };
                                let set_val = i.read(cx).value.trim() != new.trim() && !h.again;
                                i.update(cx, |i, _| {
                                    i.unit = unit.into();
                                    i.placeholder = hint.into();
                                    i.trailing = trailing;
                                    if set_val {
                                        i.set_value(new)
                                    }
                                });
                                i
                            }
                            None => live(f, cx),
                        };
                        h.inputs.insert(key.to_owned(), input);
                    }
                    let goals = data["goals"].take();
                    let changed = data["changed"] == true;
                    h.data = data;
                    h.plain = h.data["board"].clone();
                    h.shown = json!([h.query["tab"], h.query["word"]]);
                    if !msg.is_empty() {
                        app.push_toast(msg, cx)
                    }
                    if goals.is_object() {
                        let key = super::goals::key_for(app);
                        super::goals::took(&mut app.progress.goals, goals, changed, key)
                    }
                    let h = &mut app.progress.vocab;
                    if h.query["made"] == "yes" {
                        db::GOAL_VERSION.fetch_add(1, Ordering::Relaxed);
                        h.query["made"] = Value::Null;
                    }
                }
                Err(e) => h.message = e.to_string(),
            }
            lead(app);
            excerpts(app, cx);
            picture(app, cx);
            if std::mem::take(&mut app.progress.vocab.again) {
                load(app, "", cx)
            }
            cx.notify()
        });
    })
    .detach();
    cx.notify()
}
/// A slider moved. The page follows as fast as it is answered.
pub(super) fn adjust(app: &mut YeduApp, key: &str, to: String, cx: &mut Context<YeduApp>) {
    let h = &mut app.progress.vocab;
    if h.query[key] != to {
        h.query[key] = json!(to);
        load(app, "", cx)
    }
}
/// Load the page again once what it was made from has changed.
pub(super) fn keep_fresh(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    let now = super::revision(app);
    let lang = app.library_lang;
    let p = &mut app.progress;
    if p.lang != lang {
        p.lang = lang;
        p.history = Default::default();
        let keep = directory::resolve(tab(p), lang).tab;
        p.vocab = Panel::at(json!({"tab":keep,"restore":true}));
        return load(app, "", cx);
    }
    let h = &p.vocab;
    let editing = matches!(
        tab(p),
        "Filters" | "Goal" | "Schedules" | "Milestones" | "Combined goals" | "Try schedule"
    );
    if h.job.is_none() && (h.made.is_none() || !editing && h.made.as_ref() != Some(&now)) {
        load(app, "", cx)
    }
}
/// Only the client knows the clock of a session's day.
/// Moments inside the page, `{t:1797584400000}`, in the time zone of this device.
fn clocks(v: &mut Value) {
    match v {
        Value::String(s) => {
            while let Some(a) = s.find("{t:") {
                let Some(z) = s[a..].find('}').map(|n| a + n) else {
                    break;
                };
                let ms = s[a + 3..z].parse().unwrap_or(0);
                let time = hanstat::reading_stats::local(ms)
                    .strftime("%H:%M")
                    .to_string();
                s.replace_range(a..=z, &time)
            }
        }
        Value::Array(a) => a.iter_mut().for_each(clocks),
        Value::Object(o) => o.values_mut().for_each(clocks),
        _ => {}
    }
}
/// An opened day takes the place of its page. Its figures are the rows below it.
fn whole_day(data: &mut Value) {
    if data["board"]["day"] == true
        && let Some(at) = data["panel"].as_u64()
        && let Some(rows) = data["rows"].as_array_mut()
    {
        rows.drain(..(at as usize).min(rows.len()));
        data["panel"] = Value::Null
    }
}
fn local_times(data: &mut Value) {
    if let Some(b) = data.get_mut("board") {
        clocks(b)
    }
    let clock = |ms: i64| {
        hanstat::reading_stats::local(ms)
            .strftime("%H:%M")
            .to_string()
    };
    for r in data["rows"].as_array_mut().into_iter().flatten() {
        if let (Some(a), Some(b)) = (r["times"][0].as_i64(), r["times"][1].as_i64()) {
            let label = r["label"].as_str().unwrap_or_default();
            r["label"] = json!(format!("{}–{} · {label}", clock(a), clock(b)))
        }
    }
}
/// Paint the picture a page describes. What is saved later is these pixels.
fn picture(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    let h = &mut app.progress.vocab;
    let Some(row) = h.data["rows"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .find(|r| r["image"].is_object())
    else {
        h.picture = None;
        return;
    };
    row["buttons"] = json!([
        {"label":"Save PNG…","action":"picture_save","name":row["name"]},
        {"label":"Copy","action":"picture_copy"}
    ]);
    let (card, page) = (row["image"].clone(), h.page);
    // Drop the previous image immediately so Save/Copy cannot export a stale recap while re-rendering.
    h.picture = None;
    cx.spawn(async move |this, cx| {
        let made = cx
            .background_executor()
            .spawn(async move {
                let img = crate::book_report_export::render_card(&card);
                Picture {
                    view: crate::quote_export::rgba_to_render_image(img.clone()),
                    pixels: Arc::new(img),
                }
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            let h = &mut app.progress.vocab;
            if h.page == page {
                h.picture = Some(made);
                cx.notify()
            }
        });
    })
    .detach()
}
fn picture_out(app: &mut YeduApp, b: &Value, cx: &mut Context<YeduApp>) {
    let Some(pixels) = app
        .progress
        .vocab
        .picture
        .as_ref()
        .map(|p| p.pixels.clone())
    else {
        return app.push_toast("The picture is not ready yet", cx);
    };
    let save = b["action"] == "picture_save";
    let name = b["name"].as_str().unwrap_or("recap.png").to_owned();
    cx.spawn(async move |this, cx| {
        let done = cx
            .background_executor()
            .spawn(async move {
                let mut out = std::io::Cursor::new(Vec::new());
                pixels
                    .write_to(&mut out, image::ImageFormat::Png)
                    .map_err(|e| e.to_string())?;
                let out = out.into_inner();
                if !save {
                    return Ok(Some(out));
                }
                let Some(path) = super::ask_file(|| {
                    rfd::FileDialog::new()
                        .set_file_name(name)
                        .add_filter("PNG image", &["png"])
                        .save_file()
                })
                .flatten() else {
                    return Ok(None);
                };
                std::fs::write(path, &out)
                    .map(|()| Some(out))
                    .map_err(|e| e.to_string())
            })
            .await;
        let _ = this.update(cx, |app, cx| match done {
            Ok(Some(_)) if save => app.push_toast("Picture saved", cx),
            Ok(Some(png)) => {
                let img = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
                cx.write_to_clipboard(gpui::ClipboardItem::new_image(&img));
                app.push_toast("Picture copied", cx)
            }
            Ok(None) => {}
            Err(e) => app.push_toast(format!("The picture was not saved: {e}. Try again."), cx),
        });
    })
    .detach()
}
/// Enter applies the whole page, so several values can be changed at once.
fn field(r: &Value, cx: &mut Context<YeduApp>) -> Entity<TextInput> {
    let value = r["value"].as_str().unwrap_or_default().to_owned();
    let parent = cx.weak_entity();
    let other = parent.clone();
    cx.new(|cx| {
        let mut input = TextInput::new(
            if r["kind"] == "date" {
                "YYYY-MM-DD"
            } else {
                ""
            },
            None,
            cx,
        )
        .on_submit(move |_, w, cx| {
            let parent = parent.clone();
            w.defer(cx, move |w, cx| {
                let _ = parent.update(cx, |app, cx| {
                    app.focus_handle.focus(w);
                    activate(app, &json!({"patch":{"page":0}}), cx)
                });
            })
        })
        .on_cancel(move |w, cx| {
            let parent = other.clone();
            w.defer(cx, move |w, cx| {
                let _ = parent.update(cx, |app, cx| {
                    app.focus_handle.focus(w);
                    cx.notify()
                });
            })
        });
        input.set_value(value);
        input
    })
}
/// The sentence at a recorded place, read from the book's own text.
struct Passages {
    paths: Vec<(String, std::path::PathBuf, String)>,
    open: Option<crate::store::OpenBook>,
}
impl Passages {
    fn new<'a>(app: &YeduApp, places: impl Iterator<Item = &'a Value>) -> Self {
        let mut paths: Vec<(String, std::path::PathBuf, String)> = Vec::new();
        for id in places.filter_map(|p| p["book"].as_str()) {
            if !paths.iter().any(|p| p.0 == id)
                && let Ok((path, _, title)) = app.store.resolve_book_open_target(id)
            {
                paths.push((id.to_owned(), path, title))
            }
        }
        Self { paths, open: None }
    }
    fn at(&mut self, p: &Value) -> Option<crate::saved_words::Example> {
        let n = |k: &str| p[k].as_u64().map(|n| n as usize);
        let (chapter, paragraph, offset) = (n("chapter")?, n("paragraph")?, n("offset")?);
        let (id, path, title) = self.paths.iter().find(|b| p["book"] == b.0)?;
        if self.open.as_ref().is_none_or(|b| b.id != *id) {
            self.open = crate::store::load_open_book_blocking(path, Some(id), Some(title), false)
                .ok()
                .map(|b| b.0)
        }
        let b = self.open.as_mut()?;
        b.ensure_chapter_loaded(chapter);
        let c = b.chapters.get(chapter)?;
        let sentence =
            crate::saved_words::sentence_at(c.original_paragraph(paragraph)?, offset, b.lang);
        (!sentence.is_empty()).then(|| crate::saved_words::Example {
            book: id.clone(),
            title: title.clone(),
            lang: b.lang,
            chapter,
            label: c.original.as_ref().map_or(&c.label, |o| &o.label).clone(),
            paragraph,
            sentence,
        })
    }
}
/// Rows name places; their sentences follow once the books are read.
fn excerpts(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    let h = &mut app.progress.vocab;
    h.page += 1;
    let page = h.page;
    let places = items(&h.data, "rows")
        .iter()
        .enumerate()
        .filter(|r| r.1["excerpt"].is_object())
        .map(|(i, r)| (i, r["excerpt"].clone()))
        .collect::<Vec<_>>();
    if places.is_empty() {
        return;
    }
    let mut from = Passages::new(app, places.iter().map(|p| &p.1));
    cx.spawn(async move |this, cx| {
        let found = cx
            .background_executor()
            .spawn(async move {
                let mut order = places;
                order.sort_by(|a, b| a.1["book"].as_str().cmp(&b.1["book"].as_str()));
                order
                    .into_iter()
                    .filter_map(|(i, p)| Some((i, from.at(&p)?.sentence)))
                    .collect::<Vec<_>>()
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            let h = &mut app.progress.vocab;
            if h.page != page {
                return;
            }
            for (i, text) in found {
                let r = &mut h.data["rows"][i];
                r["label"] = json!(format!(
                    "{}\n{text}",
                    r["label"].as_str().unwrap_or_default()
                ))
            }
            cx.notify()
        });
    })
    .detach()
}
/// The first meaning of a word in the installed dictionaries, and its reading.
fn meaning(words: &WordLookup, word: &str, lang: Lang) -> (String, String) {
    let groups = words.lookup(word, Some(lang));
    let Some(g) = groups
        .iter()
        .find(|g| g.headword == word)
        .or(groups.first())
    else {
        return Default::default();
    };
    let reading = g
        .reading_tones
        .iter()
        .map(|t| t.0.as_str())
        .collect::<String>();
    let said: Vec<String> = g
        .entries
        .iter()
        .filter(|e| !e.kanji)
        .flat_map(|e| e.plain_definitions(&g.headword))
        .collect();
    (reading, crate::gloss::first_sense(&said))
}
/// Words of a board get their meaning from this device's dictionaries.
fn glosses(words: &WordLookup, lang: Lang, board: &mut Value) {
    let told = |a: String, b: String| {
        [a, b]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    for v in board["main"].as_array_mut().into_iter().flatten() {
        if let Some(w) = v["gloss"].as_str().map(str::to_owned) {
            let (reading, sense) = meaning(words, &w, lang);
            v["note"] = json!(told(reading, sense))
        }
    }
    for v in board["list"]["items"].as_array_mut().into_iter().flatten() {
        if let Some(w) = v["gloss"].as_str().map(str::to_owned) {
            let (reading, sense) = meaning(words, &w, lang);
            if lang.is_latin() || w.chars().count() > 4 {
                v["mark"] = Value::Null;
                v["sub"] = json!(told(sense, v["sub"].as_str().unwrap_or_default().into()))
            } else if !sense.is_empty() || !reading.is_empty() {
                let s = if sense.is_empty() { reading } else { sense };
                let mut c = s.chars();
                v["title"] = json!(
                    c.next()
                        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                )
            }
        }
    }
}
fn example(app: &mut YeduApp, b: Value, cx: &mut Context<YeduApp>) {
    let lang = app.progress.lang;
    let word = b["word"].as_str().unwrap_or_default().to_owned();
    let group = app
        .dict_engine
        .lookup_word_standalone(&word, Some(lang))
        .into_iter()
        .next();
    let mut from = Passages::new(app, std::iter::once(&b));
    cx.spawn(async move |this, cx| {
        let w = word.clone();
        let done = cx
            .background_executor()
            .spawn(async move {
                let x = from.at(&b).ok_or("The text is not in the Library")?;
                crate::saved_words::use_example(&w, x, group)
            })
            .await;
        let _ = this.update(cx, |app, cx| match done {
            Ok(new) => {
                app.saved_words.insert(word.clone());
                app.push_toast(
                    if new {
                        format!("Saved “{word}” with this sentence")
                    } else {
                        format!("“{word}” now uses this sentence")
                    },
                    cx,
                );
                load(app, "", cx);
            }
            Err(e) => app.push_toast(e, cx),
        });
    })
    .detach()
}
/// Open the book with the words marked that were unknown at an earlier moment.
fn overlay(app: &mut YeduApp, b: &Value, cx: &mut Context<YeduApp>) {
    let lang = app.progress.lang;
    let today = app.progress.today();
    let fold = lang.is_zh() && app.fold_trad_simp;
    let b = b.clone();
    cx.spawn(async move |this, cx| {
        let (ask, at) = (lang.tag(), b["at"].clone());
        let known = cx
            .background_executor()
            .spawn(async move {
                db::flush();
                let v = db::request(json!({"op":"known_at","lang":ask,"at":at,"today":today}))
                    .map_err(|e| e.to_string())?;
                let mut k = hanstat::anki::Knowledge::empty(fold);
                k.add_listed(
                    items(&v, "words").iter().filter_map(Value::as_str),
                    "Known then".to_owned(),
                );
                Ok::<_, String>(k)
            })
            .await;
        let _ = this.update(cx, |app, cx| match known {
            Ok(k) => {
                let book = b["book"].as_str().unwrap_or_default().to_owned();
                app.open_book_in_reader(&book, cx);
                app.reader_then = Some(crate::reader_state::ReaderThen {
                    book,
                    day: b["day"].as_str().unwrap_or_default().to_owned(),
                    knowledge: Arc::new(k),
                });
                crate::reader_state::invalidate_word_mark_cache()
            }
            Err(e) => app.push_toast(e, cx),
        });
    })
    .detach()
}
fn jump(app: &mut YeduApp, b: &Value, cx: &mut Context<YeduApp>) {
    let book = b["book"].as_str().unwrap_or_default().to_string();
    let n = |k: &str| b[k].as_u64().unwrap_or_default() as usize;
    let (ch, para, byte) = (n("chapter"), n("paragraph"), n("offset"));
    app.open_book_in_reader(&book, cx);
    let generation = app.book_open_gen;
    cx.spawn(async move |this, cx| {
        for _ in 0..200 {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
            if this
                .update(cx, |app, cx| {
                    if generation != app.book_open_gen {
                        return true;
                    }
                    if app.route != Route::Reader {
                        return false;
                    }
                    let Some(b) = app.store.open_book.as_mut().filter(|b| b.id == book) else {
                        return false;
                    };
                    if ch >= b.chapters.len() {
                        app.push_toast("Passage unavailable", cx);
                        return true;
                    }
                    b.ensure_chapter_loaded(ch);
                    let pos = b.chapters[ch].utf16_for_para_byte(para, byte);
                    app.jump_to_saved_item(ch, pos, false, cx);
                    true
                })
                .unwrap_or(true)
            {
                break;
            }
        }
    })
    .detach()
}
pub(super) fn activate(app: &mut YeduApp, b: &Value, cx: &mut Context<YeduApp>) {
    if let Some(menu) = b["open"].as_str() {
        app.progress.vocab.menu = menu.to_owned();
        return cx.notify();
    }
    if let Some(lang) = b["lang"].as_str().and_then(Lang::from_code) {
        return super::set_language(app, lang, cx);
    }
    let lang = app.progress.lang;
    let h = &mut app.progress.vocab;
    let action = b["action"].as_str().unwrap_or_default();
    let word_hit = b["word"].as_str().is_some_and(|w| !w.is_empty());
    let patch_only =
        action.is_empty() && !b["send"].is_object() && !word_hit && b["patch"].is_object();
    let mut typed_changed = false;
    if b["patch"].is_object() || b["send"].is_object() {
        let leaving = b["patch"]["tab"].is_string();
        for r in items(&h.data, "rows").iter().filter(|_| !leaving) {
            if let Some(k) = r["input"].as_str()
                && let Some(f) = h.inputs.get(k)
            {
                let now = f.read(cx).value.trim().to_owned();
                if r["value"] != now {
                    typed_changed = true;
                }
            }
        }
    }
    if patch_only
        && !typed_changed
        && let Some(patch) = b["patch"].as_object()
    {
        let mut next = h.query.clone();
        if patch.contains_key("tab") {
            next["word"] = Value::Null;
            next["evidence"] = Value::Null;
            next["more"] = Value::Null;
        }
        for (k, val) in patch {
            next[k] = val.clone();
        }
        // If an identical read-only load is already running, let it finish instead of cancelling and restarting.
        if h.job.is_some() && h.reading && h.in_flight.as_ref() == Some(&next) {
            if patch.get("more").is_some_and(|m| *m == true) {
                *h.reveal.borrow_mut() = Some(b["anchor"].as_str().unwrap_or_default().to_owned());
            }
            return;
        }
        // Desktop already carries all legacy rows in `h.data`; toggling `more` alone needs no reload.
        let same_other = |k: &str, v: &Value| {
            k == "more"
                || h.query[k] == *v
                || (k == "page"
                    && *v == json!(0)
                    && (h.query[k].is_null() || h.query[k] == json!(0)))
        };
        if h.job.is_none()
            && patch.contains_key("more")
            && patch.iter().all(|(k, v)| same_other(k, v))
            && h.data["board"].is_object()
            && h.data["board"]["own"] != true
        {
            for (k, val) in patch {
                h.query[k] = val.clone();
            }
            *h.reveal.borrow_mut() = patch
                .get("more")
                .is_some_and(|m| *m == true)
                .then(|| b["anchor"].as_str().unwrap_or_default().to_owned());
            h.focus = None;
            cx.notify();
            return;
        }
    }
    if h.job.is_some() {
        if !h.reading {
            return;
        }
        h.job = None;
        h.in_flight = None;
        h.again = false
    }
    let book = b["book"].as_str().unwrap_or_default().to_owned();
    let present = app.store.books.iter().any(|x| x.id == book);
    match b["action"].as_str().unwrap_or_default() {
        "open" | "book" | "overlay" if !present => {
            return app.push_toast("This book is not in the Library", cx);
        }
        "open" => return app.open_book_in_analysis(&book, cx),
        "book" => return app.open_book_in_reader(&book, cx),
        "overlay" => return overlay(app, b, cx),
        "picture_save" | "picture_copy" => return picture_out(app, b, cx),
        "example" => return example(app, b.clone(), cx),
        "goals" => return activate(app, &json!({"patch":{"tab":"Goals"}}), cx),
        "copy" => {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                b["text"].as_str().unwrap_or_default().to_owned(),
            ));
            return app.push_toast("Copied", cx);
        }
        "path" => {
            app.library_tab = crate::app::LibraryTab::Path;
            return app.navigate(Route::Library, cx);
        }
        "export" if b["text"].is_string() => return export(b.clone(), cx),
        "remove_session" => {
            let sid = b["session"].as_str().unwrap_or_default().to_owned();
            if sid.is_empty() {
                return;
            }
            let book_title = b["title"].as_str().unwrap_or("Removed book").to_owned();
            let start_secs = b["start_ms"].as_u64().unwrap_or(0) / 1000;
            let end_secs = b["end_ms"].as_u64().unwrap_or(0) / 1000;
            let day = b["day"].as_i64().map(|d| d as i32);
            let date_label = crate::views::session_summary::format_session_date_for_confirm(
                start_secs, end_secs, day,
            );
            let duration_secs = b["ms"].as_f64().unwrap_or(0.0).max(0.0) / 1000.0;
            let chars = b["units"].as_u64().unwrap_or(0);
            app.request_remove_sessions(
                crate::app::RemoveSessionConfirm {
                    session_ids: vec![sid],
                    book_title,
                    lang,
                    date_label,
                    duration_secs,
                    chars,
                    segment_count: 1,
                    from_summary: false,
                },
                cx,
            );
            return;
        }
        _ => {}
    }
    if b["patch"].is_object() || b["send"].is_object() {
        // A new section starts from its own values, not from the fields of the last.
        let leaving = b["patch"]["tab"].is_string();
        for r in items(&h.data, "rows").iter().filter(|_| !leaving) {
            if let Some(k) = r["input"].as_str()
                && let Some(f) = h.inputs.get(k)
            {
                let now = f.read(cx).value.trim().to_owned();
                if r["value"] != now {
                    h.query[k] = json!(now)
                }
            }
        }
    }
    if b["send"].is_object() {
        h.query["command"] = b["send"].clone();
        return load(app, "", cx);
    }
    let word = h.query["word"].as_str().unwrap_or_default().to_owned();
    h.focus = None;
    let action = b["action"].as_str().unwrap_or_default();
    match action {
        "mark" => {
            let word = b["word"].as_str().unwrap_or_default();
            match b["to"].as_str() {
                Some("known") => app.mark_word_known_for(word, lang, cx),
                Some("unknown") => app.mark_word_unknown(word, lang, cx),
                _ => app.clear_word_mark(word, lang, cx),
            }
            for (k, v) in b["patch"].as_object().into_iter().flatten() {
                app.progress.vocab.query[k] = v.clone()
            }
            return load(app, "", cx);
        }
        // A day opened from its page goes back to where the page was left.
        "back"
            if h.query["day"].is_number()
                && !h
                    .back
                    .last()
                    .is_some_and(|b| b.0["day"].is_null() && b.0["tab"] == h.query["tab"]) =>
        {
            h.query["day"] = Value::Null;
            h.stop = None;
            h.coming = Some(Default::default())
        }
        "back" => {
            if let Some((q, scroll)) = h.back.pop() {
                h.coming = Some(scroll);
                h.stop = None;
                h.query = q
            } else if h.query["tab"] != "Overview" {
                h.query = json!({"tab":"Overview","restore":true});
                h.stop = None;
                h.coming = Some(Default::default())
            } else {
                return;
            }
        }
        "saved" => {
            let word = b["word"].as_str().map_or(word, str::to_owned);
            app.vocab_lang = lang;
            app.saved_manager.page = 0;
            app.saved_manager.detail = None;
            app.open_vocab(VocabPage::Saved, cx);
            app.saved_manager.inputs[0].update(cx, |i, _| i.set_value(word));
            for i in &app.saved_manager.inputs[1..4] {
                i.update(cx, |inp, _| inp.set_value(String::new()));
            }
            return;
        }
        "note" => {
            if let Some(note) = b["note"].as_i64() {
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            crate::dict_popup::gui_browse_query_blocking(&format!("nid:{note}"))
                        })
                        .await;
                    if let Err(e) = result {
                        let _ = this.update(cx, |app, cx| app.push_toast(e, cx));
                    }
                })
                .detach();
            }
            return;
        }
        "path_order" => {
            let lang = app.progress.lang;
            let ids = items(b, "order")
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            app.plan_settings.set_reinforced(
                lang,
                ids,
                b["days"].as_u64().unwrap_or(0) as u32,
                b["floor"].as_u64().unwrap_or(0) as u8,
            );
            if let Err(e) = app.plan_settings.save() {
                return app.push_toast(e, cx);
            }
            app.trigger_library_recompute(cx);
            app.push_toast("The Reading Path uses this order now", cx);
            return activate(app, &json!({"action":"path"}), cx);
        }
        "library" => {
            app.library_tab = crate::app::LibraryTab::Books;
            return app.navigate(Route::Library, cx);
        }
        "anki_settings" => {
            app.settings_anki_tab = crate::app::AnkiSettingsTab::Decks;
            return app.open_settings(crate::app::SettingsPage::Anki, cx);
        }
        "history" => return super::history::start(app, b["op"].as_str().unwrap_or_default(), cx),
        "sync_settings" => return app.open_sync_modal(crate::app::SyncTab::Dropbox, cx),
        "storage_settings" => return app.open_settings(crate::app::SettingsPage::Storage, cx),
        "add_book" => return app.pick_and_open_book(cx),
        "emblem_settings" => {
            // Their card is the last one of the page.
            app.open_settings(crate::app::SettingsPage::Appearance, cx);
            return app.settings_scroll.scroll_to_bottom();
        }
        "sound_settings" => return app.open_settings(crate::app::SettingsPage::Reading, cx),
        "collection_picture" => return app.export_collection_png(cx),
        "library_stats" => {
            app.open_library_stats(cx);
            app.library_stats_sub = if b["page"] == "Vocabulary" {
                crate::app::LibraryStatsSub::Vocabulary
            } else {
                crate::app::LibraryStatsSub::Collection
            };
            cx.notify();
            return;
        }
        "stats" => {
            app.open_library_stats(cx);
            cx.notify();
            return;
        }
        "passage" => {
            jump(app, b, cx);
            return;
        }
        _ => {
            if let Some(w) = b["word"].as_str().filter(|w| !w.is_empty()) {
                h.leave();
                h.query["word"] = json!(w);
                h.query["tab"] = json!("Vocabulary");
                h.query["page"] = json!(0);
                h.query["more"] = Value::Null;
                h.stop = None;
                // The word takes the place of an opened day. Back returns to it.
                h.query["day"] = Value::Null
            } else if let Some(patch) = b["patch"].as_object() {
                if (patch.contains_key("tab")
                    || patch.get("day").is_some_and(Value::is_number) && h.query["day"].is_null()
                    || patch.get("open").is_some_and(|v| !v.is_null() && *v != ""))
                    && b["nav"] != true
                {
                    h.leave()
                }
                if patch.contains_key("tab") {
                    app.progress.history.forget();
                    if b["nav"] == true {
                        h.back.pop_if(|b| b.0["tab"] == patch["tab"]);
                    }
                    h.query["word"] = Value::Null;
                    h.query["evidence"] = Value::Null;
                    h.query["more"] = Value::Null;
                    h.stop = None;
                    h.coming = Some(Default::default())
                } else if patch.get("open").is_some_and(|v| v.is_null() || *v == "") {
                    h.back
                        .pop_if(|b| b.0["tab"] == h.query["tab"] && b.0["open"] != h.query["open"]);
                    h.stop = None;
                }
                *h.reveal.borrow_mut() = patch
                    .get("more")
                    .is_some_and(|m| *m == true)
                    .then(|| b["anchor"].as_str().unwrap_or_default().to_owned());
                if patch.contains_key("day") {
                    h.side = Default::default();
                    if h.query["day"].is_null() != patch["day"].is_null() {
                        h.stop = None;
                        h.coming = Some(Default::default())
                    }
                }
                // Its page buttons are below the groups.
                if patch.contains_key("page") && h.query["tab"] == "Timeline" {
                    h.coming = Some(Default::default())
                }
                for (k, val) in patch {
                    h.query[k] = val.clone();
                }
            }
        }
    }
    load(app, action, cx)
}
/// A pinned number of words leads the Overview as soon as it is worked out.
pub(super) fn lead(app: &mut YeduApp) {
    let p = &mut app.progress;
    if tab(p) != "Overview" || !p.vocab.plain.is_object() {
        return;
    }
    let mut b = p.vocab.plain.clone();
    p.goals.lead(&mut b);
    let h = &mut p.vocab;
    if h.data["board"]["reading"] != b["reading"] {
        h.stop = None
    }
    h.data["board"] = b
}
/// The page again, once what it is answering now is there.
pub(super) fn refresh(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    load(app, "", cx)
}

/// Update Progress state right after one or more reading sessions are removed.
pub(crate) fn on_sessions_removed(
    app: &mut YeduApp,
    removed_ids: &[String],
    cx: &mut Context<YeduApp>,
) {
    let h = &mut app.progress.vocab;
    h.made = None;
    let viewing_removed = h
        .query
        .get("open")
        .and_then(Value::as_str)
        .is_some_and(|open| removed_ids.iter().any(|id| id == open));
    if viewing_removed {
        if let Some((q, scroll)) = h.back.pop() {
            h.coming = Some(scroll);
            h.stop = None;
            h.query = q;
        } else {
            h.query["open"] = Value::Null;
            h.stop = None;
        }
    }
    if app.route == Route::Progress {
        load(app, "", cx);
    }
}
/// Keys of a page drawn from a board. Its rows below keep their own.
pub(super) fn board_key(
    app: &mut YeduApp,
    key: &str,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> bool {
    use super::board::{step, stops};
    if app.progress.vocab.job.is_some() || app.progress.vocab.split().is_some() {
        return false;
    }
    let b = app.progress.vocab.data["board"].clone();
    // The keys work in a list the pointer opened too.
    if !app.progress.vocab.menu.is_empty()
        && app.progress.vocab.menu != super::board::KEYS
        && matches!(key, "up" | "down" | "tab" | "enter" | "home" | "end")
    {
        let Some(at) = app.progress.vocab.opened.get() else {
            return true;
        };
        let long = app.progress.vocab.long.get();
        let list = stops(&b, long)
            .get(at)
            .map(|v| match v["menu"].as_array() {
                Some(m) => m.clone(),
                None => super::board::Page::new(app, &app.theme()).books(v),
            })
            .unwrap_or_default();
        let h = &mut app.progress.vocab;
        h.stop = Some(at);
        h.menu = super::board::KEYS.into();
        let now = list.iter().position(|b| b["on"] == true);
        h.choice = now
            .or(list.iter().position(|b| b["off"] != true))
            .unwrap_or(0);
        // The first key shows where the keyboard is, or moves on from the chosen one.
        if !matches!(key, "home" | "end") && (now.is_none() || key == "enter") {
            cx.notify();
            return true;
        }
    }
    // The keyboard walks through an open list.
    if app.progress.vocab.menu == super::board::KEYS {
        let h = &app.progress.vocab;
        let at = h.choice;
        let all = stops(&b, h.long.get());
        let to = h
            .stop
            .and_then(|i| all.get(i))
            .map(|v| (*v).clone())
            .unwrap_or_default();
        let list = match to["menu"].as_array() {
            Some(v) => v.clone(),
            None => super::board::Page::new(app, &app.theme()).books(&to),
        };
        let h = &mut app.progress.vocab;
        let free = |i: &usize| list[*i]["off"] != true;
        match key {
            "up" => h.choice = (0..at).rev().find(free).unwrap_or(at),
            "down" | "tab" => h.choice = (at + 1..list.len()).find(free).unwrap_or(at),
            "home" => h.choice = (0..list.len()).find(free).unwrap_or(at),
            "end" => h.choice = (0..list.len()).rev().find(free).unwrap_or(at),
            "enter" => {
                if let Some(b) = list.get(at).filter(|b| b["off"] != true).cloned() {
                    if b["stay"] != true {
                        h.menu.clear()
                    }
                    activate(app, &b, cx)
                }
            }
            _ => return false,
        }
        cx.notify();
        return true;
    }
    let h = &mut app.progress.vocab;
    let slider = h.stop.and_then(|i| {
        stops(&b, h.long.get())
            .get(i)
            .filter(|v| v["t"] == "slider")
            .map(|v| (*v).clone())
    });
    match key {
        "left" | "right" if slider.is_some() => {
            let v = slider.unwrap();
            let n = |k: &str| v[k].as_f64().unwrap_or(0.).round() as i64;
            let to = (n("at") + if key == "left" { -1 } else { 1 }).clamp(n("min"), n("max"));
            let to = v["last"]
                .as_str()
                .filter(|_| to == n("max"))
                .map_or(to.to_string(), str::to_owned);
            adjust(app, v["key"].as_str().unwrap_or_default(), to, cx)
        }
        "left" | "right" => {
            let Some(to) = step(&b, if key == "left" { -1 } else { 1 }) else {
                return false;
            };
            activate(app, &to, cx)
        }
        "up" | "down" | "tab" => {
            let n = stops(&b, h.long.get()).len();
            // Past the last control the figures below take over.
            if n == 0 || h.query["more"] == true && h.focus.is_some() {
                return false;
            }
            h.stop = match (h.stop, key) {
                (Some(i), "up") => i.checked_sub(1).or(Some(n - 1)),
                (Some(i), _) if i + 1 == n && h.query["more"] == true => {
                    h.stop = None;
                    return self::key(app, "down", window, cx);
                }
                (Some(i), _) => Some((i + 1) % n),
                (None, "up") => Some(n - 1),
                _ => Some(0),
            };
            cx.notify()
        }
        "enter" => {
            let all = stops(&b, h.long.get());
            let to = match h.stop.and_then(|i| all.get(i)) {
                Some(v) => (*v).clone(),
                None => items(&b, "main")
                    .iter()
                    .find(|v| v["t"] == "foot")
                    .map(|v| v["button"].clone())
                    .unwrap_or_default(),
            };
            if let Some(f) = to["key"].as_str().and_then(|k| h.inputs.get(k)) {
                f.read(cx).focus(window)
            } else if to["menu"].is_array() || to["books"].is_array() {
                let list = match to["menu"].as_array() {
                    Some(v) => v.clone(),
                    None => super::board::Page::new(app, &app.theme()).books(&to),
                };
                let h = &mut app.progress.vocab;
                h.choice = list
                    .iter()
                    .position(|b| b["on"] == true)
                    .or(list.iter().position(|b| b["off"] != true))
                    .unwrap_or(0);
                h.menu = super::board::KEYS.into()
            } else {
                activate(app, &to, cx)
            }
            cx.notify()
        }
        _ => return false,
    }
    true
}
pub(super) fn key(
    app: &mut YeduApp,
    key: &str,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> bool {
    {
        let h = &mut app.progress.vocab;
        if let Some(job) = &h.job {
            if key == "escape" {
                job.cancel.store(true, Ordering::Relaxed);
                // A page that is only being read can be left at once.
                if h.reading && (h.query["tab"] != "Overview" || !h.back.is_empty()) {
                    activate(app, &json!({"action":"back"}), cx)
                }
            }
            return true;
        }
        match key {
            "escape" | "v" => activate(app, &json!({"action":"back"}), cx),
            "+" | "=" | "-" => {
                let to = h.data["zoom"][if key == "-" { "out" } else { "in" }].clone();
                if to.is_object() {
                    activate(app, &json!({"patch":to,"nav":true}), cx)
                }
            }
            "r" => load(app, "", cx),
            "left" | "right" | "up" | "down" | "tab" | "enter" => {
                let Some(rows) = h.data["rows"].as_array() else {
                    return true;
                };
                use super::rows::{command, controls};
                // An opened day takes the keys until it is closed.
                let from = h.split().unwrap_or(0);
                let choices: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .filter(|(i, r)| *i >= from && controls(r) > 0)
                    .collect();
                if choices.is_empty() {
                    return true;
                }
                let (i, j) = h.focus.unwrap_or((choices[0].0, 0));
                if key == "enter" && h.focus.is_some() {
                    let r = &rows[i];
                    if let Some(f) = r["input"].as_str().and_then(|k| h.inputs.get(k)) {
                        f.read(cx).focus(window);
                        cx.notify();
                        return true;
                    }
                    let b = command(r, j);
                    activate(app, &b, cx);
                    return true;
                }
                let mut pos = choices.iter().position(|x| x.0 == i).unwrap_or_default();
                let mut col = j;
                if h.focus.is_some() {
                    let count = controls(choices[pos].1);
                    // Inside a matrix or a table, up and down move by a line.
                    let grid = rows[i]["matrix"].is_array();
                    let year = rows[i]["calendar"].is_array();
                    let month = rows[i]["calendar_month"] == true;
                    let step = if grid {
                        super::rows::across(h.wide.get())
                    } else if month {
                        7
                    } else {
                        1
                    };
                    let inside = (grid || year || month || rows[i]["table"].is_object())
                        && match key {
                            "up" => col >= step,
                            "down" => col + step < count,
                            _ => false,
                        };
                    match key {
                        "up" if inside => col -= step,
                        "down" if inside => col += step,
                        // A week is a column of the year.
                        "left" if year => col = col.saturating_sub(7),
                        "right" if year => col = (col + 7).min(count - 1),
                        "left" => col = (col + count - 1) % count,
                        "right" => col = (col + 1) % count,
                        "up" => {
                            pos = (pos + choices.len() - 1) % choices.len();
                            col = 0
                        }
                        _ => {
                            pos = (pos + 1) % choices.len();
                            col = 0
                        }
                    }
                }
                let (index, r) = choices[pos];
                if (r["heat"].is_array() || r["plot"].is_object()) && index != i {
                    col = controls(r) - 1
                }
                if r["calendar"].is_array() && index != i {
                    col = r["today"].as_u64().map_or(controls(r) - 1, |n| n as usize)
                }
                h.focus = Some((index, col));
                if r["matrix"].is_array() {
                    h.hover.set(None);
                    h.matrix.scroll_to_item(
                        col / super::rows::across(h.wide.get()),
                        gpui::ScrollStrategy::Center,
                    )
                }
                match h.split().filter(|s| index >= *s) {
                    Some(s) => h.side.scroll_to_item(index - s),
                    None => h.scroll.scroll_to_item(index),
                }
                cx.notify()
            }
            _ => return false,
        }
        true
    }
}
/// Where the figures of a page will stand while they are worked out.
fn outline(slow: bool, most: Pixels, th: &YeduTheme) -> Div {
    let block = |h: f32| div().h(th.sz(h)).rounded(px(12.)).bg(th.surface0);
    div()
        .flex_none()
        .w_full()
        .mx_auto()
        .max_w(most)
        .mt(px(12.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(
            div()
                .h(th.sz(20.))
                .text_size(th.sz(15.))
                .text_color(th.muted)
                .when(slow, |d| d.child("Loading…")),
        )
        .child(block(300.).opacity(0.5))
        .child(block(54.).opacity(0.4))
        .child(block(54.).opacity(0.3))
}
/// The page: its board, and below it the figures and settings it rests on. A
/// page without a board shows its rows as they are.
pub(super) fn panel(
    app: &YeduApp,
    room: f32,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let p = &app.progress;
    let covers = &app.store.covers;
    let h = &p.vocab;
    let has_board = h.data["board"].is_object();
    let mut status = row().when(has_board, |d| d.justify_end());
    let mut told = false;
    if let Some(job) = &h.job {
        let job = job.clone();
        let n = job.total.load(Ordering::Relaxed);
        if n > 0 {
            told = true;
            status = status
                .child(format!("{} / {n}", job.done.load(Ordering::Relaxed)))
                .child(
                    btn("v-cancel", "Pause", false, th)
                        .on_click(move |_, _, _| job.cancel.store(true, Ordering::Relaxed)),
                )
        } else if h.waited >= WAITS.len() && !h.data.is_null() {
            told = true;
            status = status.child(div().text_color(th.muted).child("Working…"))
        }
    }
    // Work in progress is told above the page, which keeps its place under it.
    let busy = (told && has_board).then(|| {
        std::mem::replace(&mut status, row().justify_end())
            .absolute()
            .top(px(4.))
            .right(px(30.))
            .px(px(8.))
            .rounded(px(8.))
            .bg(th.base)
    });
    if busy.is_some() {
        told = false
    }
    if !h.message.is_empty() {
        told = true;
        status = status
            .child(div().text_color(th.peach).child(h.message.clone()))
            .child(
                btn("voc-refresh", "Try again", false, th)
                    .on_click(cx.listener(|a, _, _, cx| load(a, "", cx))),
            )
    }
    let list = |id: &'static str, scroll: &gpui::ScrollHandle| {
        div()
            .id(id)
            .track_scroll(scroll)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(12.))
    };
    // The page before keeps its place for Back, so its own offset stays out of it.
    let blank = h.data.is_null();
    let all = items(&h.data, "rows");
    let at = h.split().unwrap_or(all.len()).min(all.len());
    let day = at < all.len();
    // A day stands beside its page where both fit, and in its place elsewhere.
    let beside = day && room > f32::from(th.sz(1300.));
    let mut left = if blank {
        list("vocabulary-wait", &Default::default())
    } else {
        list("vocabulary-history", &h.scroll)
    }
    .px(px(30.))
    .py(px(25.));
    let mut right = list("vocabulary-day", &h.side).px(px(30.)).py(px(25.));
    let status = told.then_some(status);
    let (above, below) = if blank {
        (None, status)
    } else {
        (status, None)
    };
    let mut child_ix = usize::from(above.is_some());
    left = left.children(above);
    // Some pages are their list: it stands below without being asked for.
    let whole = h.data["board"]["rows"] == true;
    let space = if beside {
        room - f32::from(th.sz(420.))
    } else {
        room
    };
    let most = super::board::limit(space - 60., th);
    let more = (h.query["more"] == true || whole) && h.data["board"]["own"] != true;
    let want_anchor = (h.job.is_none() && has_board && more)
        .then(|| h.reveal.borrow_mut().take())
        .flatten();
    let mut more_ix = None;
    let mut anchor_ix = None;
    if has_board {
        let page = super::board::Page::new(app, th);
        left = left.child(
            div()
                .flex_none()
                .w_full()
                .mx_auto()
                .max_w(most)
                .child(page.draw(space - 60., window, cx)),
        );
        child_ix += 1;
        if !whole
            && h.data["board"]["own"] != true
            && at > 0
            && all[..at].iter().any(|r| r["nav"] != true)
        {
            more_ix = Some(child_ix);
            child_ix += 1;
            left = left.child(
                div()
                    .flex_none()
                    .mt(px(22.))
                    .w_full()
                    .mx_auto()
                    .max_w(most)
                    .flex()
                    .child(
                        btn(
                            "pb-more",
                            if more {
                                "Hide all figures and settings"
                            } else {
                                "All figures and settings"
                            },
                            more,
                            th,
                        )
                        .on_click(cx.listener(move |a, _, _, cx| {
                            activate(a, &json!({"patch":{"more":!more}}), cx)
                        })),
                    ),
            )
        }
    } else {
        let here = hanstat_progress::directory::resolve(tab(p), p.lang);
        let page = super::board::Page::new(app, th);
        left = left.child(
            div()
                .flex_none()
                .w_full()
                .mx_auto()
                .max_w(most)
                .mb(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(th.sz(27.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(match h.query["word"].as_str() {
                            Some(w) if blank => w.to_owned(),
                            _ => here.title(p.lang).to_owned(),
                        }),
                )
                .child(page.language(cx)),
        );
        if blank && h.job.is_some() && h.waited > 0 {
            left = left.child(outline(h.waited >= WAITS.len(), most, th))
        }
        left = left.children(below)
    }
    for (i, r) in all.iter().enumerate() {
        // The rail and the page's own heading have taken the place of these.
        if r["nav"] == true || whole && r["headline"] == true && i < at {
            continue;
        }
        if i >= at {
            right = right.child(rows::draw(i, r, p, covers, th, window, cx))
        } else if (beside || !day) && (!has_board || more) {
            if let Some(want) = want_anchor.as_deref().filter(|a| !a.is_empty())
                && r["anchor"].as_str() == Some(want)
            {
                anchor_ix.get_or_insert(child_ix);
            }
            child_ix += 1;
            left = left.child(
                div()
                    .flex_none()
                    .w_full()
                    .mx_auto()
                    .max_w(most)
                    .child(rows::draw(i, r, p, covers, th, window, cx)),
            )
        }
    }
    if want_anchor.is_some()
        && let Some(target) = anchor_ix.or(more_ix)
    {
        h.scroll.scroll_to_top_of_item(target);
    }
    let frame = div().id("vocabulary-frame").relative().size_full().flex();
    let frame = if beside {
        frame
            .child(left)
            .child(div().w(px(1.)).h_full().flex_none().bg(th.hairline))
            .child(
                div()
                    .w(th.sz(420.))
                    .h_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(right),
            )
    } else if day {
        frame.child(right)
    } else {
        frame.child(left)
    };
    frame.children(busy)
}
#[cfg(test)]
mod tests {
    use super::*;
    /// A failure in the work of a page is told on the page. It must not close
    /// the app, and what was made before it is kept.
    #[test]
    fn a_failing_page_is_a_message() {
        let mut kept = None;
        let failed = apart(|| -> Result<()> {
            kept = Some(1);
            panic!("odd data")
        });
        assert!(failed.unwrap_err().to_string().contains("worked out"));
        assert_eq!((kept, apart(|| Ok(2)).unwrap()), (Some(1), 2));
    }
}
