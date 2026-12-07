//! The work that talks to DuChinese or builds books, off the UI thread.
//!
//! Two threads share one [`Client`] (so requests stay spaced out between
//! them): one for what the user waits on (the catalogue, imports, updates,
//! signing in, covers), one for the fit estimates ([`Estimates`]), which
//! fetch only what is on screen or asked for, unless the user wants them all.
//! What nobody waits on uses the client's slower background side.

use super::api::{Client, Error, Session};
use super::data::{Course, Crd, Lesson, Text};
use super::epub;
use super::store::{self, Catalogue, ChapterRec, Chapters, Estimate, Record};
use crate::secret::Slot;
use eframe::egui;
use hanstat::anki::{BookCoverage, Knowledge};
use hanstat::segment::SegmenterKind;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Where the DuChinese session is kept, encrypted.
pub const SESSION: Slot = Slot {
    what: "DuChinese session",
    file: "duchinese.session",
    entropy: b"hanstat duchinese session",
    service: "hanstat: DuChinese",
    account: "duchinese-session",
    purpose: "duchinese-session",
    label: "hanstat: DuChinese session",
};

/// The catalogue is fetched again after this long: new chapters are in the
/// published one within hours.
pub const CATALOGUE_FOR: u64 = 3600;
/// A chapter list kept for the estimates (their first chapter rarely changes).
const LESSONS_FOR_ESTIMATES: u64 = 7 * 24 * 3600;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    /// The session was read (or there is none).
    pub loaded: bool,
    pub email: String,
    /// `None`: not known yet.
    pub signed_in: Option<bool>,
    /// Locked chapters come with their text: a subscription.
    pub premium: Option<bool>,
}

/// What the known words are, for the fit estimates.
#[derive(Clone)]
pub struct EstimateInputs {
    /// The known words and settings, as a digest: estimates made with
    /// another are made again.
    pub key: String,
    pub knowledge: Arc<Knowledge>,
    pub kind: SegmenterKind,
    pub user_words: Vec<String>,
    pub known_words: Vec<String>,
    pub cache: Option<hanstat::cache::Cache>,
    pub fold_chars: bool,
    pub skip_hapax: bool,
}

/// How an import or a rebuild makes the book.
#[derive(Clone, Debug, PartialEq)]
pub struct Make {
    pub traditional: bool,
    pub translations: bool,
    pub audio: bool,
    pub folder: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CatalogueRequest {
    /// The window opened: the kept catalogue, or the published one.
    Open,
    /// The published one, now.
    Refresh,
    /// Walk the site's own listings (asked for by hand, where GitHub can't
    /// be reached).
    Site,
}

pub enum Task {
    Catalogue(CatalogueRequest),
    ArticlePage(Box<ArticleScan>),
    Cover(Course),
    /// Fetch a story's chapters and build it as a new book.
    Import(Course, Make),
    /// Ask DuChinese about these imported books; `revisions`: also take
    /// edited chapters (asked for by hand), not only new ones; `auto`:
    /// nobody asked, so slowly and after anything else.
    Check {
        books: Vec<Record>,
        revisions: bool,
        auto: bool,
    },
    /// Build an imported book again from its chapters (fetched before).
    Build {
        before: Record,
        lessons: Vec<Lesson>,
    },
    /// Download native chapter audio for an already-imported book (without
    /// rebuilding its EPUB).
    DownloadAudio(Record),
    SignIn {
        email: String,
        password: String,
    },
    Paste(Session),
    SignOut,
    Verify,
}

// Events are few: their size doesn't matter.
#[allow(clippy::large_enum_variant)]
pub enum Event {
    Account(Account),
    Catalogue {
        courses: Vec<Course>,
        #[cfg(test)]
        fetched: u64,
    },
    CatalogueFinished(Result<(), String>),
    /// A series' cover, decoded and resized to a thumbnail off the UI thread.
    Cover(u64, Option<egui::ColorImage>),
    Estimate(u64, Estimate),
    /// An estimate asked for by hand that can't be made, and why.
    NoEstimate(u64, String),
    /// Estimates still to work out; `None` once done.
    Estimating(Option<usize>),
    /// Estimates fetch nothing more until [`Worker::resume_estimates`].
    EstimatesPaused(String),
    /// Chapters fetched of a story being imported or updated.
    Progress {
        course: u64,
        done: usize,
        total: usize,
    },
    /// An imported book with something new: rebuild it (now, or once the
    /// reader closes it).
    Fetched {
        before: Record,
        lessons: Vec<Lesson>,
        added: u32,
    },
    /// Nothing new; the series as now seen (chapters announced).
    Unchanged {
        course: Course,
        checked: u64,
    },
    /// A book written: its record, its file's id, and its record before
    /// (`None`: a new import).
    Built {
        record: Record,
        id: String,
        before: Option<Record>,
    },
    /// Native audio downloaded for an imported book's chapters: `(lesson_id, audio_hash)`.
    AudioDownloaded {
        course: u64,
        chapters: Vec<(String, String)>,
    },
    /// A check of every book asked for is over.
    Checked,
    Failed {
        course: Option<u64>,
        error: String,
    },
    SignIn(Result<(), String>),
}

#[derive(Clone)]
struct Shared {
    client: Client,
    root: PathBuf,
    tx: Sender<Event>,
    ctx: egui::Context,
    account: Arc<Mutex<Account>>,
}

impl Shared {
    /// The same, for what nobody waits on.
    fn background(&self) -> Shared {
        Shared {
            client: self.client.background(),
            ..self.clone()
        }
    }

    fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        self.ctx.request_repaint();
    }

    fn set_account(&self, f: impl FnOnce(&mut Account)) {
        let a = {
            let mut a = self.account.lock().unwrap();
            let before = a.clone();
            f(&mut a);
            if *a == before {
                return;
            }
            a.clone()
        };
        self.send(Event::Account(a));
    }

    /// What lessons fetched while signed in say about the subscription.
    fn learn_premium(&self, lessons: &[Lesson]) {
        let signed_in = self.account.lock().unwrap().signed_in == Some(true);
        if !signed_in {
            return;
        }
        if lessons.iter().any(|l| !l.free && l.readable()) {
            self.set_account(|a| a.premium = Some(true));
        } else if lessons.iter().any(|l| !l.free && !l.readable()) {
            self.set_account(|a| a.premium = Some(false));
        }
    }

    /// The session turned out to be over.
    fn note_signed_out(&self, e: &Error) {
        if matches!(e, Error::SignedOut) {
            self.set_account(|a| {
                a.signed_in = Some(false);
                a.premium = None;
            });
        }
    }

    fn failed(&self, course: Option<u64>, e: Error) {
        self.note_signed_out(&e);
        self.send(Event::Failed {
            course,
            error: e.to_string(),
        });
    }

    /// A chapter's text: from the cache, or fetched and kept.
    fn crd(&self, l: &Lesson) -> Result<Crd, Error> {
        self.client.check_running()?;
        let url = l
            .crd_url
            .as_deref()
            .ok_or_else(|| Error::Other(format!("Chapter {} is locked", l.id)))?;
        let path = store::crd_path(&self.root, &l.id, l.crd_hash());
        if let Some(b) = store::read_cached(&path)
            && let Ok(c) = Crd::parse(&b)
        {
            return Ok(c);
        }
        let b = self.client.file(url)?;
        let c = Crd::parse(&b).map_err(Error::Other)?;
        let _ = store::write_cached(&path, &b);
        Ok(c)
    }

    fn cached_crd(&self, l: &Lesson) -> Option<Crd> {
        let b = store::read_cached(&store::crd_path(&self.root, &l.id, l.crd_hash()))?;
        Crd::parse(&b).ok()
    }

    /// A chapter's native MP3 audio: kept in the cache if present, or fetched.
    /// Returns its hash (`None` if the lesson has no audio URL).
    fn audio(&self, l: &Lesson) -> Result<Option<String>, Error> {
        self.client.check_running()?;
        let Some(url) = l.audio_url.as_deref().filter(|u| !u.is_empty()) else {
            return Ok(None);
        };
        let hash = l.audio_hash();
        if hash.is_empty() {
            return Ok(None);
        }
        let path = store::audio_path(&self.root, &l.id, hash);
        if path.is_file() {
            return Ok(Some(hash.to_owned()));
        }
        let bytes = self.client.file(url)?;
        store::write_cached(&path, &bytes).map_err(Error::Other)?;
        Ok(Some(hash.to_owned()))
    }

    fn cover(&self, c: &Course) -> Option<Vec<u8>> {
        let path = store::cover_path(&self.root, c.id);
        if let Some(b) = store::read_cached(&path) {
            return Some(b);
        }
        let url = c
            .medium_image_url
            .as_deref()
            .or(c.large_image_url.as_deref())?;
        if self.client.background().held().is_some() {
            return None;
        }
        let b = self.client.file(url).ok()?;
        let _ = store::write_cached(&path, &b);
        Some(b)
    }

    /// The chapter list, fetched now (and kept for the estimates).
    fn lessons(&self, c: &Course) -> Result<Vec<Lesson>, Error> {
        let lessons = self.client.lessons(c)?;
        self.learn_premium(&lessons);
        let _ = Chapters {
            fetched: hanstat::history::now(),
            lessons: lessons.clone(),
        }
        .save(&self.root, c.id);
        Ok(lessons)
    }
}

/// Decode a cover image and scale it down to thumbnail dimensions (`72×100`)
/// off the UI thread so texture uploads stay tiny and fast.
fn decode_cover(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > 72 || img.height() > 100 {
        img.thumbnail(72, 100)
    } else {
        img
    };
    let rgba = img.into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

/// How an estimate may get its chapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum How {
    /// Fetch it: the user asked for this one.
    Asked,
    /// Fetch it, slowly: its row is on screen.
    Shown,
    /// Fetch it, slowly: the user wants every story's (the setting).
    All,
    /// Only what is already on the disk.
    Kept,
}

/// The estimates still to work out, and the known words they're for.
#[derive(Default)]
struct Estimates {
    inputs: Option<EstimateInputs>,
    /// Bumped with the inputs, so that what was tried is tried again.
    round: u64,
    asked: VecDeque<Course>,
    shown: VecDeque<Course>,
    /// The whole catalogue: from the disk, or also fetched (`all`).
    rest: VecDeque<Course>,
    all: bool,
    /// The site refused, or can't be reached: fetch only what is asked for.
    paused: bool,
}

impl Estimates {
    fn next(&mut self) -> Option<(Course, How)> {
        self.inputs.as_ref()?;
        if let Some(c) = self.asked.pop_front() {
            return Some((c, How::Asked));
        }
        if let Some(c) = self.shown.pop_front() {
            return Some((c, if self.paused { How::Kept } else { How::Shown }));
        }
        let c = self.rest.pop_front()?;
        let fetch = self.all && !self.paused;
        Some((c, if fetch { How::All } else { How::Kept }))
    }

    /// How many are left that may fetch something.
    fn left(&self) -> usize {
        let rest = if self.all { self.rest.len() } else { 0 };
        self.asked.len() + self.shown.len() + rest
    }

    /// Fetch nothing more on its own.
    fn pause(&mut self) {
        self.paused = true;
    }
}

type EstimateQueue = Arc<(Mutex<Estimates>, Condvar)>;

/// Whether the text of `c` may be fetched for an estimate. A premium
/// article's estimate takes the whole article: never only for being on
/// screen, and only with a subscription otherwise.
fn may_fetch(c: &Course, how: How, account: &Account) -> bool {
    let premium_article = c.article.as_ref().is_some_and(|a| !a.free);
    match how {
        How::Kept => false,
        How::Asked => true,
        How::Shown => !premium_article,
        How::All => {
            !premium_article || (account.signed_in == Some(true) && account.premium != Some(false))
        }
    }
}

pub struct Worker {
    tasks: Arc<(Mutex<VecDeque<Task>>, Condvar)>,
    covers: Arc<(Mutex<VecDeque<Course>>, Condvar)>,
    estimates: EstimateQueue,
    client: Client,
    pub rx: Receiver<Event>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Worker {
    pub fn stop(&self) {
        self.client.stop();
        // Take each queue's lock so its waiter can't miss the shutdown signal.
        self.tasks.0.lock().unwrap().clear();
        self.tasks.1.notify_all();
        self.covers.0.lock().unwrap().clear();
        self.covers.1.notify_all();
        *self.estimates.0.lock().unwrap() = Estimates::default();
        self.estimates.1.notify_all();
    }

    pub fn is_stopping(&self) -> bool {
        self.client.is_stopped()
    }

    pub fn start(ctx: &egui::Context) -> Worker {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            client: Client::new(Session::default()),
            root: store::cache_root(),
            tx,
            ctx: ctx.clone(),
            account: Arc::default(),
        });
        let client = shared.client.clone();
        let tasks: Arc<(Mutex<VecDeque<Task>>, Condvar)> = Arc::default();
        let covers: Arc<(Mutex<VecDeque<Course>>, Condvar)> = Arc::default();
        let estimates: EstimateQueue = Arc::default();
        {
            let (shared, tasks) = (shared.clone(), tasks.clone());
            std::thread::Builder::new()
                .name("hanstat-duchinese".into())
                .spawn(move || {
                    if shared.client.is_stopped() {
                        return;
                    }
                    load_session(&shared);
                    let background = shared.background();
                    loop {
                        let task = {
                            let mut q = tasks.0.lock().unwrap();
                            loop {
                                if shared.client.is_stopped() {
                                    return;
                                }
                                // Interleave what nobody waits on behind user actions.
                                let next = q
                                    .iter()
                                    .position(|t| !matches!(t, Task::Cover(_)) && !t.background())
                                    .unwrap_or(0);
                                if let Some(t) = q.remove(next) {
                                    break t;
                                }
                                q = tasks.1.wait(q).unwrap();
                            }
                        };
                        let s = if task.background() {
                            &background
                        } else {
                            &*shared
                        };
                        if let Some(rest) = run(s, task) {
                            tasks.0.lock().unwrap().push_back(rest);
                        }
                    }
                })
                .expect("cannot start the DuChinese thread");
        }
        {
            let (shared, covers, tasks) = (shared.clone(), covers.clone(), tasks.clone());
            std::thread::Builder::new()
                .name("hanstat-duchinese-covers".into())
                .spawn(move || {
                    loop {
                        let c = {
                            let mut q = covers.0.lock().unwrap();
                            loop {
                                if shared.client.is_stopped() {
                                    return;
                                }
                                if let Some(c) = q.pop_front() {
                                    break c;
                                }
                                q = covers.1.wait(q).unwrap();
                            }
                        };
                        let path = store::cover_path(&shared.root, c.id);
                        if let Some(bytes) = store::read_cached(&path) {
                            shared.send(Event::Cover(c.id, decode_cover(&bytes)));
                        } else {
                            tasks.0.lock().unwrap().push_back(Task::Cover(c));
                            tasks.1.notify_all();
                        }
                    }
                })
                .expect("cannot start the DuChinese cover thread");
        }
        {
            let estimates = estimates.clone();
            std::thread::Builder::new()
                .name("hanstat-duchinese-fit".into())
                .spawn(move || estimate_loop(&shared, &estimates))
                .expect("cannot start the DuChinese thread");
        }
        Worker {
            tasks,
            covers,
            estimates,
            client,
            rx,
        }
    }

    pub fn push(&self, t: Task) {
        self.tasks.0.lock().unwrap().push_back(t);
        self.tasks.1.notify_all();
    }

    /// Load a series' cover off the UI thread (cached files decode immediately
    /// without waiting behind network tasks; missing ones are fetched).
    pub fn cover(&self, c: Course) {
        self.covers.0.lock().unwrap().push_back(c);
        self.covers.1.notify_all();
    }

    /// Work out how much of each of `courses` is known with `inputs`, in
    /// that order, from the texts kept; `all`: fetching those that aren't.
    /// Replaces what was still to do.
    pub fn estimate(&self, courses: Vec<Course>, inputs: EstimateInputs, all: bool) {
        let mut q = self.estimates.0.lock().unwrap();
        q.inputs = Some(inputs);
        q.round += 1;
        q.shown.clear();
        q.rest = courses.into();
        q.all = all;
        drop(q);
        self.estimates.1.notify_all();
    }

    /// The rows on screen without an estimate: theirs come first, and their
    /// chapters are fetched. Replaces the ones shown before.
    pub fn estimate_shown(&self, courses: Vec<Course>) {
        self.estimates.0.lock().unwrap().shown = courses.into();
        self.estimates.1.notify_all();
    }

    /// The user asked for this one.
    pub fn estimate_asked(&self, course: Course) {
        self.estimates.0.lock().unwrap().asked.push_back(course);
        self.estimates.1.notify_all();
    }

    /// Estimates may fetch again ([`Event::EstimatesPaused`]).
    pub fn resume_estimates(&self) {
        self.client.release();
        self.estimates.0.lock().unwrap().paused = false;
    }
}

fn load_session(s: &Shared) {
    let session = match SESSION.load() {
        Ok(Some(text)) => serde_json::from_str::<Session>(&text).ok(),
        Ok(None) => None,
        Err(e) => {
            s.send(Event::Failed {
                course: None,
                error: e,
            });
            None
        }
    };
    let has = session.as_ref().is_some_and(|x| !x.cookies.is_empty());
    let email = session
        .as_ref()
        .map(|x| x.email.clone())
        .unwrap_or_default();
    if let Some(x) = session {
        s.client.set_session(x);
    }
    s.set_account(|a| {
        a.loaded = true;
        a.email = email;
        a.signed_in = if has { None } else { Some(false) };
    });
}

fn save_session(s: &Shared) -> Result<(), String> {
    s.client.check_running().map_err(|e| e.to_string())?;
    let x = s.client.session();
    if x.cookies.is_empty() {
        SESSION.store("")
    } else {
        SESSION.store(&serde_json::to_string(&x).unwrap())
    }
}

impl Task {
    /// Nobody waits on it.
    fn background(&self) -> bool {
        matches!(self, Task::ArticlePage(_) | Task::Check { auto: true, .. })
    }
}

/// Do `task`; returns what is left of it, to do after anything else.
fn run(s: &Shared, task: Task) -> Option<Task> {
    if s.client.is_stopped() {
        return None;
    }
    match task {
        Task::Catalogue(request) => return catalogue(s, request).map(Task::ArticlePage),
        Task::ArticlePage(mut scan) => match scan.next_page(s) {
            Ok(true) => return Some(Task::ArticlePage(scan)),
            Ok(false) => s.send(Event::CatalogueFinished(Ok(()))),
            Err(e) => s.send(Event::CatalogueFinished(Err(e.to_string()))),
        },
        Task::Cover(c) => {
            let img = s.cover(&c).and_then(|b| decode_cover(&b));
            s.send(Event::Cover(c.id, img));
        }
        Task::Import(c, make) => {
            let id = c.id;
            if let Err(e) = import(s, c, make) {
                s.failed(Some(id), e);
            }
        }
        Task::Check {
            books,
            revisions,
            auto,
        } => {
            let mut books = VecDeque::from(books);
            while let Some(r) = books.pop_front() {
                let id = r.course.id;
                if let Err(e) = check(s, r, revisions) {
                    let stop = stops(&e);
                    s.failed(Some(id), e);
                    if stop {
                        break;
                    }
                }
                if auto && !books.is_empty() {
                    return Some(Task::Check {
                        books: books.into(),
                        revisions,
                        auto,
                    });
                }
            }
            s.send(Event::Checked);
        }
        Task::Build { before, lessons } => {
            let id = before.course.id;
            let make = Make {
                traditional: before.traditional,
                translations: before.translations,
                audio: before.audio,
                folder: before.path.parent().map(PathBuf::from).unwrap_or_default(),
            };
            match build(s, &before.course, &lessons, &make, Some(&before)) {
                Ok((record, file_id)) => s.send(Event::Built {
                    record,
                    id: file_id,
                    before: Some(before),
                }),
                Err(e) => s.failed(Some(id), e),
            }
        }
        Task::DownloadAudio(record) => {
            let id = record.course.id;
            if let Err(e) = download_audio(s, record) {
                s.failed(Some(id), e);
            }
        }
        Task::SignIn { email, password } => {
            s.client.set_session(Session::default());
            let r = s.client.sign_in(&email, &password);
            drop(password);
            match r {
                Ok(()) => {
                    let saved = save_session(s);
                    s.set_account(|a| {
                        a.email = email.trim().to_owned();
                        a.signed_in = Some(true);
                        a.premium = None;
                    });
                    s.send(Event::SignIn(saved.map_err(|e| {
                        format!("Signed in, but the session can't be kept for next time: {e}")
                    })));
                }
                Err(e) => {
                    s.client.set_session(Session::default());
                    s.send(Event::SignIn(Err(e.to_string())));
                }
            }
        }
        Task::Paste(session) => {
            s.client.set_session(session);
            match s.client.signed_in() {
                Ok(true) => {
                    let saved = save_session(s);
                    s.set_account(|a| {
                        a.email = String::new();
                        a.signed_in = Some(true);
                        a.premium = None;
                    });
                    s.send(Event::SignIn(saved));
                }
                Ok(false) => {
                    s.client.set_session(Session::default());
                    s.send(Event::SignIn(Err(
                        "DuChinese doesn't know that session: copy it again from a browser signed in to duchinese.net"
                            .to_owned(),
                    )));
                }
                Err(e) => {
                    s.client.set_session(Session::default());
                    s.send(Event::SignIn(Err(e.to_string())));
                }
            }
        }
        Task::SignOut => {
            s.client.set_session(Session::default());
            let saved = save_session(s);
            s.set_account(|a| {
                a.email = String::new();
                a.signed_in = Some(false);
                a.premium = None;
            });
            if let Err(e) = saved {
                s.send(Event::Failed {
                    course: None,
                    error: e,
                });
            }
        }
        Task::Verify => match s.client.signed_in() {
            Ok(yes) => s.set_account(|a| {
                a.signed_in = Some(yes);
                if !yes {
                    a.premium = None;
                }
            }),
            Err(e) => s.failed(None, e),
        },
    }
    None
}

/// Whether going on to the next request would meet the same answer.
fn stops(e: &Error) -> bool {
    matches!(
        e,
        Error::Stopped | Error::Offline(_) | Error::SignedOut | Error::Blocked { .. }
    )
}

/// Keep a refresh in progress between requests so imports, audio and covers
/// are usable while the worker walks the archive.
#[derive(Serialize, Deserialize)]
pub struct ArticleScan {
    cat: Catalogue,
    next: String,
    pages: HashSet<String>,
    #[serde(skip)]
    seen: HashSet<u64>,
    #[serde(skip)]
    first_load: bool,
}

fn show_catalogue(s: &Shared, courses: Vec<Course>, _fetched: u64) {
    s.send(Event::Catalogue {
        courses,
        #[cfg(test)]
        fetched: _fetched,
    });
}

impl ArticleScan {
    fn save_checkpoint(&self, s: &Shared) {
        if let Err(e) = store::write_catalogue_json(&s.root, "article-scan.json", self) {
            s.send(Event::Failed {
                course: None,
                error: format!("Could not save DuChinese scan progress: {e}"),
            });
        }
    }

    fn resume(s: &Shared) -> Option<Box<Self>> {
        let bytes = store::read_cached(&s.root.join("article-scan.json"))?;
        let mut scan: Self = serde_json::from_slice(&bytes).ok()?;
        if scan.next.is_empty() || scan.pages.contains(&scan.next) {
            return None;
        }
        scan.first_load = true;
        scan.seen = scan.cat.courses.iter().map(|c| c.id).collect();
        show_catalogue(s, scan.cat.courses.clone(), scan.cat.fetched);
        Some(Box::new(scan))
    }

    fn next_page(&mut self, s: &Shared) -> Result<bool, Error> {
        let (articles, next) = s.client.article_page(&self.next)?;
        self.accept_page(s, articles, next)
    }

    fn accept_page(
        &mut self,
        s: &Shared,
        articles: Vec<Course>,
        next: Option<String>,
    ) -> Result<bool, Error> {
        self.pages.insert(self.next.clone());
        if next.as_ref().is_some_and(|url| self.pages.contains(url)) {
            return Err(Error::Other(
                "DuChinese repeated an article catalogue page".into(),
            ));
        }
        self.cat
            .courses
            .extend(articles.into_iter().filter(|a| self.seen.insert(a.id)));
        if let Some(next) = next {
            self.next = next;
            if self.first_load && (self.pages.len() == 1 || self.pages.len().is_multiple_of(10)) {
                self.save_checkpoint(s);
                show_catalogue(s, self.cat.courses.clone(), self.cat.fetched);
            }
            return Ok(true);
        }
        self.cat.includes_articles = true;
        self.cat.fetched = hanstat::history::now();
        let saved = self.cat.save(&s.root);
        show_catalogue(s, std::mem::take(&mut self.cat.courses), self.cat.fetched);
        saved.map_err(Error::Other)?;
        let _ = std::fs::remove_file(s.root.join("article-scan.json"));
        Ok(false)
    }
}

/// The published list, with what `cached` has over it: descriptions (the list
/// has none), and entries read off the site since it was published.
fn merge_published(published: (u64, Vec<Course>), cached: Catalogue, now: u64) -> Catalogue {
    let (stamp, mut courses) = published;
    let mut seen = HashSet::new();
    courses.retain(|c| c.id != 0 && seen.insert(c.id));
    let newer = cached.published == 0 && cached.fetched > stamp;
    let mut kept: BTreeMap<u64, Course> = cached.courses.into_iter().map(|c| (c.id, c)).collect();
    for c in &mut courses {
        if let Some(old) = kept.remove(&c.id)
            && c.description.is_empty()
        {
            c.description = old.description;
        }
    }
    if newer {
        courses.extend(kept.into_values());
    }
    Catalogue {
        fetched: now,
        published: stamp,
        includes_articles: true,
        courses,
    }
}

fn catalogue(s: &Shared, request: CatalogueRequest) -> Option<Box<ArticleScan>> {
    let cached = Catalogue::load(&s.root);
    let now = hanstat::history::now();
    if request == CatalogueRequest::Site {
        return site_catalogue(s, cached, now);
    }
    if !cached.courses.is_empty() {
        show_catalogue(s, cached.courses.clone(), cached.fetched);
        if request == CatalogueRequest::Open
            && cached.includes_articles
            && now.saturating_sub(cached.fetched) < CATALOGUE_FOR
        {
            s.send(Event::CatalogueFinished(Ok(())));
            return None;
        }
    }
    let result = s.client.published_catalogue().and_then(|published| {
        let cat = merge_published(published, cached, now);
        let saved = cat.save(&s.root);
        show_catalogue(s, cat.courses, now);
        saved?;
        let _ = std::fs::remove_file(s.root.join("article-scan.json"));
        Ok(())
    });
    s.send(Event::CatalogueFinished(result));
    None
}

/// Read the catalogue off the site's own listings: the series now, the
/// articles a page at a time.
fn site_catalogue(s: &Shared, cached: Catalogue, now: u64) -> Option<Box<ArticleScan>> {
    if !cached.includes_articles
        && let Some(scan) = ArticleScan::resume(s)
    {
        return Some(scan);
    }
    if !cached.courses.is_empty() {
        show_catalogue(s, cached.courses.clone(), cached.fetched);
    }
    let mut courses: Vec<Course> = Vec::new();
    for cat in super::api::CATEGORIES {
        match s.client.courses(cat) {
            Ok(c) => courses.extend(c),
            Err(e) => {
                s.send(Event::CatalogueFinished(Err(e.to_string())));
                return None;
            }
        }
    }
    // Series too new for the listings.
    if let Ok(latest) = s.client.latest() {
        for c in latest.into_iter().filter_map(|l| l.course) {
            courses.push(c);
        }
    }
    let mut seen = HashSet::new();
    courses.retain(|c| c.id != 0 && seen.insert(c.id));
    let mut visible = courses.clone();
    visible.extend(cached.courses.into_iter().filter(|c| c.article.is_some()));
    show_catalogue(s, visible, now);
    let scan = Box::new(ArticleScan {
        cat: Catalogue {
            fetched: now,
            courses,
            ..Catalogue::default()
        },
        seen,
        next: super::api::ARTICLES.to_owned(),
        pages: HashSet::new(),
        first_load: !cached.includes_articles,
    });
    if scan.first_load {
        scan.save_checkpoint(s);
    }
    Some(scan)
}

/// Fetch the texts (and, if `audio`, native audio) of `lessons` that are
/// readable, saying how far it got.
fn fetch_chapters(s: &Shared, course: u64, lessons: &[Lesson], audio: bool) -> Result<(), Error> {
    let want: Vec<&Lesson> = lessons.iter().filter(|l| l.readable()).collect();
    for (i, l) in want.iter().enumerate() {
        s.send(Event::Progress {
            course,
            done: i,
            total: want.len(),
        });
        s.crd(l)?;
        if audio {
            s.audio(l)?;
        }
    }
    Ok(())
}

fn import(s: &Shared, c: Course, make: Make) -> Result<(), Error> {
    s.send(Event::Progress {
        course: c.id,
        done: 0,
        total: 0,
    });
    let lessons = s.lessons(&c)?;
    if !lessons.iter().any(Lesson::readable) {
        return Err(Error::Other(format!(
            "No chapter of {} can be read without a subscription",
            c.title
        )));
    }
    fetch_chapters(s, c.id, &lessons, make.audio)?;
    let course = lessons
        .iter()
        .find_map(|l| l.course.clone())
        .filter(|x| x.id == c.id)
        .unwrap_or(c);
    let (record, id) = build(s, &course, &lessons, &make, None)?;
    s.send(Event::Built {
        record,
        id,
        before: None,
    });
    Ok(())
}

fn download_audio(s: &Shared, record: Record) -> Result<(), Error> {
    let course = record.course.id;
    s.send(Event::Progress {
        course,
        done: 0,
        total: 0,
    });
    let lessons = s.lessons(&record.course)?;
    let by_id: BTreeMap<&str, &Lesson> = lessons
        .iter()
        .filter(|l| l.readable())
        .map(|l| (l.id.as_str(), l))
        .collect();
    let targets: Vec<&Lesson> = record
        .chapters
        .iter()
        .filter_map(|c| by_id.get(c.lesson.as_str()).copied())
        .collect();
    if targets.is_empty() {
        return Err(Error::Other(format!(
            "No chapter of {} can be downloaded right now",
            record.course.title
        )));
    }
    let mut downloaded = Vec::new();
    for (i, l) in targets.iter().enumerate() {
        s.send(Event::Progress {
            course,
            done: i,
            total: targets.len(),
        });
        // Keep the `.crd` cached too, so playback has `syllable_times`.
        s.crd(l)?;
        if let Some(hash) = s.audio(l)? {
            downloaded.push((l.id.clone(), hash));
        }
    }
    if downloaded.is_empty() {
        return Err(Error::Other(format!(
            "{} has no audio available on DuChinese",
            record.course.title
        )));
    }
    s.send(Event::AudioDownloaded {
        course,
        chapters: downloaded,
    });
    Ok(())
}

/// What changed for an imported book: chapters to add (released and
/// readable, not in the book), and chapters edited since.
pub fn changes(before: &Record, lessons: &[Lesson]) -> (u32, u32) {
    let had: BTreeMap<&str, &ChapterRec> = before
        .chapters
        .iter()
        .map(|c| (c.lesson.as_str(), c))
        .collect();
    let added = lessons
        .iter()
        .filter(|l| l.readable() && !had.contains_key(l.id.as_str()))
        .count() as u32;
    let revised = lessons
        .iter()
        .filter(|l| {
            l.readable()
                && had
                    .get(l.id.as_str())
                    .is_some_and(|c| c.crd != l.crd_hash())
        })
        .count() as u32;
    (added, revised)
}

fn check(s: &Shared, before: Record, revisions: bool) -> Result<(), Error> {
    let lessons = s.lessons(&before.course)?;
    let course = lessons
        .iter()
        .find_map(|l| l.course.clone())
        .filter(|x| x.id == before.course.id)
        .unwrap_or_else(|| before.course.clone());
    let (added, revised) = changes(&before, &lessons);
    if added == 0 && (revised == 0 || !revisions) {
        if before.audio {
            // Download any missing or re-recorded audio without rebuilding the EPUB.
            let by_id: BTreeMap<&str, &Lesson> = lessons
                .iter()
                .filter(|l| l.readable() && l.has_audio())
                .map(|l| (l.id.as_str(), l))
                .collect();
            let mut need: Vec<&Lesson> = Vec::new();
            for ch in &before.chapters {
                if let Some(&l) = by_id.get(ch.lesson.as_str()) {
                    let hash = l.audio_hash();
                    let changed = revisions && ch.audio != hash;
                    let missing = ch.audio.is_empty()
                        || !store::audio_path(&s.root, &ch.lesson, &ch.audio).is_file();
                    if changed || missing {
                        need.push(l);
                    }
                }
            }
            if !need.is_empty() {
                let mut downloaded = Vec::new();
                for (i, l) in need.iter().enumerate() {
                    s.send(Event::Progress {
                        course: before.course.id,
                        done: i,
                        total: need.len(),
                    });
                    let _ = s.crd(l);
                    if let Some(hash) = s.audio(l)? {
                        downloaded.push((l.id.clone(), hash));
                    }
                }
                if !downloaded.is_empty() {
                    s.send(Event::AudioDownloaded {
                        course: before.course.id,
                        chapters: downloaded,
                    });
                }
            }
        }
        s.send(Event::Unchanged {
            course,
            checked: hanstat::history::now(),
        });
        return Ok(());
    }
    fetch_chapters(s, before.course.id, &lessons, before.audio)?;
    let mut before = before;
    before.course = course;
    s.send(Event::Fetched {
        before,
        lessons,
        added,
    });
    Ok(())
}

/// The table of contents entry of chapter `n` (1-based).
fn label(n: usize, text: &Text, lesson: &Lesson, course: &Course) -> String {
    if course.article.is_some() {
        return text.heading.as_deref().unwrap_or(&course.title).to_owned();
    }
    if let Some(h) = &text.heading {
        format!("{n}. {h}")
    } else if !lesson.title.trim().is_empty() && lesson.title.trim() != course.title.trim() {
        format!("{n}. {}", lesson.title.trim())
    } else {
        format!("第{n}章")
    }
}

/// Write the book from `lessons` (whose texts are in the cache): a new one
/// in `make.folder`, or `before`'s file again. Its record and file id.
fn build(
    s: &Shared,
    course: &Course,
    lessons: &[Lesson],
    make: &Make,
    before: Option<&Record>,
) -> Result<(Record, String), Error> {
    let readable: Vec<&Lesson> = lessons.iter().filter(|l| l.readable()).collect();
    let locked = lessons.iter().filter(|l| !l.readable()).count() as u32;
    let mut texts = Vec::new();
    for l in &readable {
        let crd = match s.cached_crd(l) {
            Some(c) => c,
            None => s.crd(l)?,
        };
        texts.push(super::data::text(&crd, make.traditional));
    }
    // Chapters already in the book stay, even if DuChinese dropped them.
    // (lesson, text, label, crd_hash, audio_hash, release_at)
    let mut chapters: Vec<(String, Text, String, String, String, String)> = Vec::new();
    for (i, (l, t)) in readable.iter().zip(&texts).enumerate() {
        let audio = if make.audio && l.has_audio() {
            let h = l.audio_hash();
            if !h.is_empty() && store::audio_path(&s.root, &l.id, h).is_file() {
                h.to_owned()
            } else {
                String::new()
            }
        } else {
            before
                .and_then(|b| b.chapters.iter().find(|c| c.lesson == l.id))
                .map(|c| c.audio.clone())
                .unwrap_or_default()
        };
        chapters.push((
            l.id.clone(),
            t.clone(),
            label(i + 1, t, l, course),
            l.crd_hash().to_owned(),
            audio,
            l.release_at.clone().unwrap_or_default(),
        ));
    }
    if let Some(b) = before {
        for (k, old) in b.chapters.iter().enumerate() {
            if chapters.iter().any(|c| c.0 == old.lesson) {
                continue;
            }
            let path = store::crd_path(&s.root, &old.lesson, &old.crd);
            let Some(crd) = store::read_cached(&path).and_then(|b| Crd::parse(&b).ok()) else {
                continue;
            };
            let at = k.min(chapters.len());
            chapters.insert(
                at,
                (
                    old.lesson.clone(),
                    super::data::text(&crd, make.traditional),
                    old.label.clone(),
                    old.crd.clone(),
                    old.audio.clone(),
                    old.release.clone(),
                ),
            );
        }
    }
    if chapters.is_empty() {
        return Err(Error::Other(format!(
            "{} has no chapter to read",
            course.title
        )));
    }
    let cover = s.cover(course);
    let newest = chapters
        .iter()
        .map(|c| c.5.as_str())
        .max()
        .unwrap_or("")
        .to_owned();
    let bytes = epub::build(&epub::Book {
        course: course.id,
        title: course.title.trim(),
        description: &course.description,
        source: &course.page(),
        traditional: make.traditional,
        translations: make.translations,
        modified: &newest,
        cover: cover.as_deref(),
        chapters: chapters
            .iter()
            .map(|c| epub::Chapter {
                lesson: &c.0,
                label: c.2.clone(),
                text: &c.1,
            })
            .collect(),
    })
    .map_err(Error::Other)?;
    // Once the file write starts, report a successful commit even during shutdown
    // so the app can keep the Library and reading position in sync.
    s.client.check_running()?;
    let path = match before {
        Some(b) => b.path.clone(),
        None => free_path(
            &make.folder,
            &store::file_name(&course.title, make.traditional),
            course.id,
        ),
    };
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)
            .map_err(|e| Error::Other(format!("Can't make {}: {e}", d.display())))?;
    }
    let tmp = path.with_extension("epub.part");
    std::fs::write(&tmp, &bytes)
        .map_err(|e| Error::Other(format!("Can't write {}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::Other(format!(
            "Can't replace {} (is it open in another program?): {e}",
            path.display()
        ))
    })?;
    let id = hanstat::history::file_id(&path)
        .map_err(|e| Error::Other(format!("Can't read {} back: {e}", path.display())))?;
    let now = hanstat::history::now();
    let record = Record {
        course: course.clone(),
        path,
        traditional: make.traditional,
        translations: make.translations,
        audio: make.audio,
        chapters: chapters
            .into_iter()
            .map(|c| ChapterRec {
                lesson: c.0,
                label: c.2,
                crd: c.3,
                audio: c.4,
                release: c.5,
            })
            .collect(),
        locked,
        checked: now,
        added: before.map_or(0, |b| b.added),
        added_at: before.map_or(0, |b| b.added_at),
        pending: None,
    };
    Ok((record, id))
}

/// `name` in `folder`, or with the series id added if a file of that name
/// is already there (another series of the same title, or the user's own).
fn free_path(folder: &std::path::Path, name: &str, course: u64) -> PathBuf {
    let p = folder.join(name);
    if !p.exists() {
        return p;
    }
    let stem = name.strip_suffix(".epub").unwrap_or(name);
    folder.join(format!("{stem} [{course}].epub"))
}

fn estimate_loop(s: &Shared, queue: &EstimateQueue) {
    let slow = s.background();
    let mut all = store::load_estimates(&s.root);
    // Not yet saved, and what can't be made this round.
    let mut unsaved = 0;
    let mut tried: HashSet<(u64, How)> = HashSet::new();
    let mut tried_round = 0;
    let mut progress: Option<Instant> = None;
    loop {
        let (course, how, inputs, left) = {
            let mut q = queue.0.lock().unwrap();
            loop {
                if s.client.is_stopped() {
                    drop(q);
                    if unsaved > 0 {
                        let _ = store::save_estimates(&s.root, &all);
                    }
                    return;
                }
                if q.round != tried_round {
                    tried_round = q.round;
                    tried.clear();
                }
                if let Some((c, how)) = q.next() {
                    let left = q.left() + 1;
                    let inputs = q.inputs.clone();
                    break (c, how, inputs.expect("checked by next"), left);
                }
                if unsaved > 0 || progress.is_some() {
                    drop(q);
                    if unsaved > 0 {
                        let _ = store::save_estimates(&s.root, &all);
                        unsaved = 0;
                    }
                    if progress.take().is_some() {
                        s.send(Event::Estimating(None));
                    }
                    q = queue.0.lock().unwrap();
                    continue;
                }
                q = queue.1.wait(q).unwrap();
            }
        };
        let id = course.id;
        let current = all.get(&id).filter(|e| {
            e.key
                .strip_prefix(&inputs.key)
                .is_some_and(|rest| rest.starts_with('|'))
        });
        if how != How::Asked && (current.is_some() || !tried.insert((id, how))) {
            continue;
        }
        let account = s.account.lock().unwrap().clone();
        let fetch = may_fetch(&course, how, &account);
        if fetch && progress.is_none_or(|t| t.elapsed() >= Duration::from_millis(50)) {
            s.send(Event::Estimating(Some(left)));
            progress = Some(Instant::now());
        }
        let with = if how == How::Asked { s } else { &slow };
        match estimate_one(with, &course, &inputs, all.get(&id), fetch) {
            Ok(Some(e)) => {
                all.insert(id, e.clone());
                unsaved += 1;
                s.send(Event::Estimate(id, e));
            }
            Ok(None) if how == How::Asked => match current.cloned() {
                Some(e) => s.send(Event::Estimate(id, e)),
                None => s.send(Event::NoEstimate(
                    id,
                    "Its text needs a DuChinese subscription".to_owned(),
                )),
            },
            Ok(None) => {}
            Err(e) => {
                s.note_signed_out(&e);
                if stops(&e) {
                    let mut q = queue.0.lock().unwrap();
                    if !q.paused {
                        q.pause();
                        drop(q);
                        s.send(Event::EstimatesPaused(e.to_string()));
                    }
                    // Not tried: it never got an answer.
                    tried.remove(&(id, how));
                }
                if how == How::Asked {
                    s.send(Event::NoEstimate(id, e.to_string()));
                }
            }
        }
        if unsaved >= 10 {
            let _ = store::save_estimates(&s.root, &all);
            unsaved = 0;
        }
    }
}

/// The estimate for `c`, unless `have` is still current or there is no text
/// to work it out from (`None`). Without `fetch`, only what is kept counts.
fn estimate_one(
    s: &Shared,
    c: &Course,
    inputs: &EstimateInputs,
    have: Option<&Estimate>,
    fetch: bool,
) -> Result<Option<Estimate>, Error> {
    let now = hanstat::history::now();
    let kept = Chapters::load(&s.root, c.id);
    // A kept text is as good as a list fetched again; a list where nothing
    // could be read may be from before a sign-in.
    let good = |ch: &Chapters| match ch.lessons.iter().find(|l| l.readable()) {
        Some(l) if store::crd_path(&s.root, &l.id, l.crd_hash()).is_file() => true,
        Some(_) => now.saturating_sub(ch.fetched) < LESSONS_FOR_ESTIMATES,
        None => {
            let a = s.account.lock().unwrap();
            now.saturating_sub(ch.fetched) < LESSONS_FOR_ESTIMATES
                && (a.signed_in != Some(true) || a.premium == Some(false))
        }
    };
    let lessons = match kept {
        Some(ch) if !fetch || good(&ch) => ch.lessons,
        None if !fetch => return Ok(None),
        _ => s.lessons(c)?,
    };
    let Some((n, first)) = lessons.iter().enumerate().find(|(_, l)| l.readable()) else {
        return Ok(None);
    };
    let key = format!("{}|{}", inputs.key, first.crd_hash());
    if have.is_some_and(|e| e.key == key) {
        return Ok(None);
    }
    let crd = if fetch {
        s.crd(first)?
    } else {
        match s.cached_crd(first) {
            Some(crd) => crd,
            None => return Ok(None),
        }
    };
    let text = super::data::text(&crd, false);
    let percent = known_share(&text, inputs).map_err(Error::Other)?;
    Ok(Some(Estimate {
        key,
        percent,
        chapter: n as u32 + 1,
    }))
}

/// Percent of the running words of `text` known, as the Library counts
/// them, excluding names and applying the single-occurrence setting.
pub fn known_share(text: &Text, inputs: &EstimateInputs) -> Result<f64, String> {
    use hanstat::extract::{Book, Section, SectionKind};
    use hanstat::{analyze, discover};
    let mut paragraphs: Vec<String> = text.heading.iter().cloned().collect();
    paragraphs.extend(text.paragraphs.iter().map(|p| p.text.clone()));
    let book = Book {
        title: None,
        format: "EPUB",
        korean: false,
        sections: vec![Section {
            label: "1".into(),
            href: None,
            kind: SectionKind::Body,
            paragraphs,
        }],
        notes: Vec::new(),
        cover: None,
    };
    let (tr, si) = analyze::detect_variant(&book);
    if let Some(m) =
        hanstat::segment::model_for(inputs.kind.resolve(hanstat::script::classify(tr, si)))
        && !m.is_cached()
    {
        m.ensure(&|_, _| {})?;
    }
    let prep = analyze::analyze_book_cached(
        &book,
        inputs.kind,
        &inputs.user_words,
        &inputs.known_words,
        inputs.cache.as_ref(),
        &|_, _| {},
    )?;
    let report = analyze::build_report(&book, &prep, &[true], inputs.fold_chars);
    let mut have: HashSet<String> = inputs.user_words.iter().cloned().collect();
    have.extend(report.auto_names.iter().cloned());
    let mut names: HashSet<String> = have.clone();
    names.extend(
        discover::discover(
            &book,
            &[true],
            &report.word_freq,
            &have,
            &hanstat::analyze::discover_options(&report),
        )
        .into_iter()
        .filter(|c| c.recommended)
        .map(|c| c.word),
    );
    let cov = BookCoverage::compute(
        &inputs.knowledge,
        &report.char_freq,
        &report.word_freq,
        &names,
        inputs.skip_hapax,
    );
    Ok(cov.running_words.percent())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lesson(id: &str, hash: Option<&str>) -> Lesson {
        Lesson {
            id: id.into(),
            crd_url: hash.map(|h| format!("https://static.duchinese.net/documents/{id}/{h}.crd")),
            ..Lesson::default()
        }
    }

    fn test_shared(root: PathBuf) -> (Shared, Receiver<Event>) {
        let (tx, rx) = channel();
        let s = Shared {
            client: Client::new(Session::default()),
            root,
            tx,
            ctx: egui::Context::default(),
            account: Arc::default(),
        };
        (s, rx)
    }

    #[test]
    fn interrupted_scan_resumes_the_saved_page_and_finishes_once() {
        let dir = tempfile::tempdir().unwrap();
        let (s, rx) = test_shared(dir.path().into());
        let item = |id| Course {
            id,
            ..Default::default()
        };
        let mut scan = ArticleScan {
            cat: Catalogue {
                courses: vec![item(0)],
                ..Default::default()
            },
            next: "page1".to_owned(),
            pages: HashSet::new(),
            seen: HashSet::from([0]),
            first_load: true,
        };
        for i in 1..=13 {
            assert!(
                scan.accept_page(&s, vec![item(i)], Some(format!("page{}", i + 1)))
                    .unwrap()
            );
        }
        drop(scan);
        drop(rx);
        let (s, rx) = test_shared(dir.path().into());
        let mut resumed = catalogue(&s, CatalogueRequest::Site).unwrap();
        assert_eq!(resumed.next, "page11");
        assert_eq!(resumed.pages.len(), 10);
        assert!(
            matches!(rx.try_recv(), Ok(Event::Catalogue { courses, .. }) if courses.len() == 11)
        );
        assert!(
            !resumed
                .accept_page(&s, vec![item(10), item(11)], None)
                .unwrap()
        );
        assert!(!s.root.join("article-scan.json").exists());
        let complete = Catalogue::load(&s.root);
        assert!(complete.includes_articles);
        assert_eq!(
            complete.courses.iter().map(|c| c.id).collect::<Vec<_>>(),
            (0..=11).collect::<Vec<_>>()
        );
        assert!(catalogue(&s, CatalogueRequest::Open).is_none());
    }

    #[test]
    #[ignore = "reads the live public DuChinese catalogue"]
    fn standalone_archive_live() {
        let dir = tempfile::tempdir().unwrap();
        let (s, rx) = test_shared(dir.path().join("cache"));
        let mut scan = catalogue(&s, CatalogueRequest::Site).expect("series catalogue");
        assert!(scan.next_page(&s).unwrap());
        let cursor = scan.next.clone();
        drop(scan);
        let mut scan = catalogue(&s, CatalogueRequest::Site).expect("saved article scan");
        assert_eq!(scan.next, cursor);
        while scan.next_page(&s).unwrap() {}
        let cached = Catalogue::load(&s.root);
        assert!(cached.includes_articles);
        let articles: Vec<_> = cached
            .courses
            .iter()
            .filter(|c| c.article.is_some())
            .collect();
        assert!(articles.len() > 100);
        let c = articles
            .iter()
            .copied()
            .find(|c| c.article.as_ref().unwrap().free)
            .expect("a free standalone lesson");
        let make = Make {
            traditional: true,
            translations: true,
            audio: true,
            folder: dir.path().into(),
        };
        import(&s, c.clone(), make).unwrap();
        let record = rx
            .try_iter()
            .find_map(|e| match e {
                Event::Built { record, .. } => Some(record),
                _ => None,
            })
            .unwrap();
        assert!(record.path.is_file());
        assert_eq!(record.chapters.len(), 1);
        assert_eq!(
            record.chapters[0].lesson,
            c.article.as_ref().unwrap().lesson_id
        );
        assert_eq!(record.audio_count(&s.root), 1);
        println!(
            "{} pages, {} standalone articles; imported {} with audio",
            scan.pages.len(),
            articles.len(),
            c.title
        );
    }

    fn article(id: u64, free: bool) -> Course {
        Course {
            id,
            article: Some(super::super::data::Article {
                lesson_id: id.to_string(),
                free,
            }),
            ..Course::default()
        }
    }

    #[test]
    fn what_estimates_fetch() {
        let series = Course::default();
        let (free, premium) = (article(1, true), article(2, false));
        let out = Account {
            signed_in: Some(false),
            ..Account::default()
        };
        let subscriber = Account {
            signed_in: Some(true),
            premium: Some(true),
            ..Account::default()
        };
        for a in [&out, &subscriber] {
            for c in [&series, &free, &premium] {
                assert!(!may_fetch(c, How::Kept, a));
                assert!(may_fetch(c, How::Asked, a));
            }
            assert!(may_fetch(&series, How::Shown, a) && may_fetch(&free, How::Shown, a));
            assert!(!may_fetch(&premium, How::Shown, a));
            assert!(may_fetch(&series, How::All, a));
        }
        assert!(may_fetch(&premium, How::All, &subscriber));
        assert!(!may_fetch(&premium, How::All, &out));
        assert!(
            !may_fetch(&premium, How::All, &Account::default()),
            "not known to be signed in"
        );
    }

    #[test]
    fn estimates_come_in_order_and_fetch_nothing_once_paused() {
        let c = |id| Course {
            id,
            ..Course::default()
        };
        let mut q = Estimates {
            rest: [c(3), c(4), c(5), c(6)].into(),
            shown: [c(2), c(7)].into(),
            asked: [c(1)].into(),
            ..Estimates::default()
        };
        assert!(q.next().is_none(), "no known words yet");
        q.inputs = Some(EstimateInputs {
            key: "k".into(),
            knowledge: Arc::new(
                hanstat::known::Settings {
                    levels: vec![1],
                    ..Default::default()
                }
                .apply(None, false)
                .unwrap(),
            ),
            kind: SegmenterKind::Jieba,
            user_words: vec![],
            known_words: vec![],
            cache: None,
            fold_chars: false,
            skip_hapax: false,
        });
        let mut next = || q.next().map(|(c, how)| (c.id, how));
        assert_eq!(next(), Some((1, How::Asked)));
        assert_eq!(next(), Some((2, How::Shown)));
        q.pause();
        q.asked.push_back(c(8));
        let mut next = || q.next().map(|(c, how)| (c.id, how));
        assert_eq!(next(), Some((8, How::Asked)));
        assert_eq!(next(), Some((7, How::Kept)));
        assert_eq!(next(), Some((3, How::Kept)));
        q.all = true;
        assert_eq!(q.next().map(|(c, how)| (c.id, how)), Some((4, How::Kept)));
        q.paused = false;
        assert_eq!(q.next().map(|(c, how)| (c.id, how)), Some((5, How::All)));
        q.all = false;
        assert_eq!(q.next().map(|(c, how)| (c.id, how)), Some((6, How::Kept)));
    }

    #[test]
    fn the_published_list_is_merged() {
        let c = |id, title: &str, description: &str| Course {
            id,
            title: title.into(),
            description: description.into(),
            ..Course::default()
        };
        let list = || (100, vec![c(1, "One", ""), c(2, "Two", "")]);
        let cached = |published, fetched| Catalogue {
            published,
            fetched,
            includes_articles: true,
            courses: vec![c(1, "Old", "About one"), c(9, "Nine", "Newer")],
        };
        let ids = |cat: &Catalogue| cat.courses.iter().map(|c| c.id).collect::<Vec<_>>();
        let m = merge_published(list(), cached(50, 150), 200);
        assert_eq!(ids(&m), [1, 2], "the list says what there is");
        assert_eq!(
            (m.fetched, m.published, m.includes_articles),
            (200, 100, true)
        );
        assert_eq!(m.courses[0].title, "One");
        assert_eq!(m.courses[0].description, "About one");
        let m = merge_published(list(), cached(0, 150), 200);
        assert_eq!(ids(&m), [1, 2, 9], "read off the site after the list");
        let m = merge_published(list(), cached(0, 50), 200);
        assert_eq!(ids(&m), [1, 2]);
    }

    #[test]
    fn what_stops_a_pass() {
        assert!(stops(&Error::SignedOut));
        assert!(stops(&Error::Offline(String::new())));
        assert!(stops(&Error::Blocked {
            status: 403,
            wait: Duration::ZERO
        }));
        assert!(!stops(&Error::Other(String::new())));
    }

    #[test]
    fn what_an_update_brings() {
        let before = Record {
            chapters: vec![
                ChapterRec {
                    lesson: "1".into(),
                    crd: "a".into(),
                    ..ChapterRec::default()
                },
                ChapterRec {
                    lesson: "2".into(),
                    crd: "b".into(),
                    ..ChapterRec::default()
                },
            ],
            ..Record::default()
        };
        let now = [
            lesson("1", Some("a")),
            lesson("2", Some("b2")),
            lesson("3", Some("c")),
            lesson("4", None),
        ];
        assert_eq!(changes(&before, &now), (1, 1));
        assert_eq!(changes(&before, &now[..2]), (0, 1));
    }

    /// Against duchinese.net, signed out (free chapters only). Run with
    /// `LOCALAPPDATA` pointed at a scratch folder:
    /// `cargo test --release --bin hanstat duchinese_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn duchinese_live() {
        use std::time::{Duration, Instant};
        let ctx = egui::Context::default();
        let w = Worker::start(&ctx);
        let wait = |what: &str, f: &mut dyn FnMut(Event) -> bool| {
            let until = Instant::now() + Duration::from_secs(300);
            while Instant::now() < until {
                match w.rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(Event::Failed { course, error }) => panic!("{what}: {course:?} {error}"),
                    Ok(e) => {
                        if f(e) {
                            return;
                        }
                    }
                    Err(_) => {}
                }
            }
            panic!("{what}: timed out");
        };
        wait(
            "session",
            &mut |e| matches!(e, Event::Account(a) if a.loaded),
        );

        w.push(Task::Catalogue(CatalogueRequest::Refresh));
        let mut courses = Vec::new();
        wait("catalogue", &mut |e| match e {
            Event::Catalogue {
                courses: c,
                fetched,
            } if fetched > 0 => {
                courses = c;
                true
            }
            _ => false,
        });
        println!("{} series", courses.len());
        assert!(courses.len() > 100);
        let peach = courses
            .iter()
            .find(|c| c.id == 38)
            .expect("Oath of the Peach Garden")
            .clone();
        let house = courses
            .iter()
            .find(|c| c.id == 124)
            .expect("The House at Number Thirty-Three")
            .clone();

        let dir = tempfile::tempdir().unwrap();
        let make = Make {
            traditional: false,
            translations: true,
            audio: false,
            folder: dir.path().to_path_buf(),
        };
        w.push(Task::Import(peach.clone(), make.clone()));
        let mut built = None;
        wait("import", &mut |e| match e {
            Event::Built {
                record,
                id,
                before: None,
            } => {
                built = Some((record, id));
                true
            }
            _ => false,
        });
        let (record, id) = built.unwrap();
        println!("{} → {} ({id})", record.course.title, record.path.display());
        assert_eq!(record.chapters.len(), 6);
        assert_eq!(record.locked, 0);
        let labels: Vec<&str> = record.chapters.iter().map(|c| c.label.as_str()).collect();
        println!("{labels:?}");
        let book =
            hanstat::extract::load(&record.path, hanstat::extract::EncodingChoice::Auto).unwrap();
        let han: usize = book
            .sections
            .iter()
            .flat_map(|s| &s.paragraphs)
            .map(|p| {
                p.chars()
                    .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
                    .count()
            })
            .sum();
        println!("{han} Han characters, cover: {}", book.cover.is_some());
        assert!(han > 2000);
        let epub = crate::reader::epub::Epub::open(&record.path).unwrap();
        assert_eq!(epub.spine.len(), 6);

        // As if the last chapter had just come out.
        let mut older = record.clone();
        older.chapters.pop();
        w.push(Task::Check {
            books: vec![older],
            revisions: false,
            auto: false,
        });
        let mut fetched = None;
        wait("check", &mut |e| match e {
            Event::Fetched {
                before,
                lessons,
                added,
            } => {
                assert_eq!(added, 1);
                fetched = Some((before, lessons));
                true
            }
            _ => false,
        });
        let (before, lessons) = fetched.unwrap();
        w.push(Task::Build { before, lessons });
        wait("rebuild", &mut |e| match e {
            Event::Built {
                record: r,
                id: again,
                before: Some(_),
            } => {
                assert_eq!(r.chapters.len(), 6);
                assert_eq!(again, id, "the same chapters make the same file");
                true
            }
            _ => false,
        });

        // Signed out, a premium story has one chapter to read.
        w.push(Task::Import(house, make));
        wait("partial import", &mut |e| match e {
            Event::Built { record, .. } => {
                println!("{}: {}", record.course.title, record.progress());
                assert_eq!(record.chapters.len(), 1);
                assert!(record.locked > 0);
                true
            }
            _ => false,
        });

        // How much of chapter 1 HSK 1–4 cover.
        let known = hanstat::known::Settings {
            levels: vec![1, 2, 3, 4],
            ..Default::default()
        };
        let knowledge = Arc::new(known.apply(None, false).unwrap());
        let shared_root = store::cache_root();
        let l = &record.chapters[0];
        let crd =
            Crd::parse(&std::fs::read(store::crd_path(&shared_root, &l.lesson, &l.crd)).unwrap())
                .unwrap();
        let text = super::super::data::text(&crd, false);
        let inputs = EstimateInputs {
            key: "test".into(),
            knowledge,
            kind: SegmenterKind::Jieba,
            user_words: vec![],
            known_words: known.segmenter_words(),
            cache: None,
            fold_chars: false,
            skip_hapax: false,
        };
        let pct = known_share(&text, &inputs).unwrap();
        println!("HSK 1–4 know {pct:.1}% of chapter 1");
        assert!((50.0..=100.0).contains(&pct));
    }

    #[test]
    fn free_paths() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            free_path(dir.path(), "A.epub", 3),
            dir.path().join("A.epub")
        );
        std::fs::write(dir.path().join("A.epub"), b"mine").unwrap();
        assert_eq!(
            free_path(dir.path(), "A.epub", 3),
            dir.path().join("A [3].epub")
        );
    }
}
