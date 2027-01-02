//! Text recognition for comics: which engine reads a page, what has to be
//! downloaded for it, and the helper process it runs in
//! (`docs/comics-plan.md` §5).
//!
//! Each engine has one thread here that owns its process: it starts it for
//! the first page, restarts it once when it dies over a page, and ends it
//! after [`IDLE`] without work, which gives back up to 850 MB.

use crate::korean;
use crate::models::{self, Model};
use hanstat_ocr::pp;
use hanstat_ocr::worker::{self, Answer, Setup};
pub use hanstat_ocr::{Engine, Line, Page};
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, BufWriter};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const WORKER_ARG: &str = worker::ARG;

/// The helper process's `main`. `args` are those after [`WORKER_ARG`].
pub fn run_worker(args: impl Iterator<Item = OsString>) -> ExitCode {
    worker::run(args)
}

/// Settings > Comics > Text recognition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Choice {
    #[default]
    Automatic,
    PpOcr,
    ScreenAi,
}

/// The engine that reads `lang`. Automatic: Screen AI for Korean, where
/// PP-OCR loses spaces and misreads hand lettering, and PP-OCR for the rest,
/// as accurate there and several times faster on a graphics card. Whatever
/// is chosen, the other one steps in when only it is installed.
pub fn engine_for(choice: Choice, lang: Lang) -> Engine {
    pick(choice, lang, |e| missing(e, lang).is_empty())
}

fn pick(choice: Choice, lang: Lang, installed: impl Fn(Engine) -> bool) -> Engine {
    let (first, second) = match choice {
        Choice::ScreenAi => (Engine::ScreenAi, Engine::PpOcr),
        Choice::Automatic if lang.is_ko() => (Engine::ScreenAi, Engine::PpOcr),
        Choice::Automatic | Choice::PpOcr => (Engine::PpOcr, Engine::ScreenAi),
    };
    if installed(first) {
        first
    } else if installed(second) {
        second
    } else if choice == Choice::Automatic {
        // What the download banner offers: the open engine.
        Engine::PpOcr
    } else {
        first
    }
}

/// Whether `engine` exists for this platform at all.
pub fn supported(engine: Engine) -> bool {
    match engine {
        Engine::PpOcr => !models::ONNX_RUNTIME.files.is_empty(),
        Engine::ScreenAi => !models::SCREEN_AI.files.is_empty(),
    }
}

/// Everything `engine` needs to read `lang`.
pub fn needs(engine: Engine, lang: Lang) -> Vec<&'static Model> {
    match engine {
        Engine::PpOcr if lang.is_ko() => vec![
            &models::ONNX_RUNTIME,
            &models::PP_OCR,
            &models::PP_OCR_KOREAN,
        ],
        Engine::PpOcr if lang.is_ja() => vec![&models::ONNX_RUNTIME, &models::PP_OCR_MANGA],
        Engine::PpOcr => vec![&models::ONNX_RUNTIME, &models::PP_OCR],
        Engine::ScreenAi => vec![&models::SCREEN_AI],
    }
}

/// What still has to be downloaded for `engine` to read `lang`.
pub fn missing(engine: Engine, lang: Lang) -> Vec<&'static Model> {
    let mut models = needs(engine, lang);
    models.retain(|m| m.files.is_empty() || !m.is_cached());
    models
}

/// What still has to be downloaded for `engine` to read every language.
pub fn missing_for_all(engine: Engine) -> Vec<&'static Model> {
    // Korean needs what the languages without a model of their own do.
    let mut models = missing(engine, Lang::Ko);
    for m in missing(engine, Lang::Ja) {
        if !models.iter().any(|have| have.id == m.id) {
            models.push(m);
        }
    }
    models
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OcrError {
    /// Something of [`missing`] is not downloaded.
    NotInstalled,
    /// The engine cannot run here.
    Unavailable(String),
    /// This page could not be read; others may be.
    Failed(String),
}

impl std::fmt::Display for OcrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled => write!(f, "Text recognition is not downloaded yet"),
            Self::Unavailable(why) => write!(f, "Text recognition cannot start: {why}"),
            Self::Failed(why) => write!(f, "The text on this page could not be read: {why}"),
        }
    }
}

const IDLE: Duration = Duration::from_secs(120);
/// Loading takes about 1 to 2 seconds; a first start of a graphics driver more.
const START_LIMIT: Duration = Duration::from_secs(60);
/// A page takes up to a second, a very long strip several.
const PAGE_LIMIT: Duration = Duration::from_secs(60);

static HOST: Mutex<Option<(Engine, Host)>> = Mutex::new(None);

/// The lines of a page. Blocks: call it on a background thread.
pub fn read(engine: Engine, page: Arc<Page>, lang: Lang) -> Result<Vec<Line>, OcrError> {
    if !missing(engine, lang).is_empty() {
        return Err(OcrError::NotInstalled);
    }
    let answer = {
        let mut slot = HOST.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(active, _)| *active != engine) {
            // Stop the previous engine's worker (~500–850 MB) before starting
            // the replacement so both worker processes do not coexist.
            if let Some((_, old)) = slot.take() {
                old.stop();
            }
        }
        if slot.is_none() {
            let exe = std::env::current_exe().map_err(|e| OcrError::Unavailable(e.to_string()))?;
            *slot = Some((engine, Host::new(exe, setup(engine), IDLE)));
        }
        match slot.as_ref() {
            Some((_, host)) => host.ask(page, lang),
            None => return Err(OcrError::Unavailable("no worker".to_owned())),
        }
    };
    answer
        .recv()
        .unwrap_or_else(|_| Err(OcrError::Failed("the reader stopped".to_owned())))
}

/// End the helper process at once, before its files are deleted and on
/// exit. A page being read then fails.
pub fn shutdown() {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((_, host)) = host {
        host.stop();
    }
}

fn setup(engine: Engine) -> Setup {
    match engine {
        Engine::PpOcr => {
            let runtime = models::ONNX_RUNTIME.dir();
            Setup::PpOcr {
                files: pp::Files {
                    runtime: runtime.join(if cfg!(windows) {
                        "onnxruntime.dll"
                    } else if cfg!(target_os = "macos") {
                        "libonnxruntime.dylib"
                    } else {
                        "libonnxruntime.so"
                    }),
                    models: models::PP_OCR.dir(),
                    korean: models::PP_OCR_KOREAN.dir(),
                    japanese: models::PP_OCR_MANGA.dir(),
                },
                cpu_only: false,
            }
        }
        Engine::ScreenAi => Setup::ScreenAi {
            folder: models::SCREEN_AI.dir(),
        },
    }
}

type Reply = Result<Vec<Line>, OcrError>;

enum Job {
    Read {
        page: Arc<Page>,
        lang: Lang,
        reply: Sender<Reply>,
    },
    Stop,
}

/// One engine's process and the thread that owns it.
pub struct Host {
    jobs: Sender<Job>,
    thread: std::thread::JoinHandle<()>,
    running: Arc<Running>,
}

/// The process of a [`Host`], where [`Host::stop`] can reach it while its
/// thread waits for a page.
#[derive(Default)]
struct Running {
    child: Mutex<Option<Child>>,
    stopping: AtomicBool,
}

impl Running {
    fn kill(&self) {
        let child = self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Host {
    /// `exe` is started with [`WORKER_ARG`] when the first page comes.
    pub fn new(exe: PathBuf, setup: Setup, idle: Duration) -> Self {
        let (jobs, inbox) = channel();
        let running = Arc::<Running>::default();
        let mut owner = Owner {
            exe,
            setup,
            worker: None,
            running: Arc::clone(&running),
        };
        // The process ends with the thread that started it on Linux
        // (`child_guard`), so this thread lives as long as the host.
        let thread = std::thread::spawn(move || owner.serve(&inbox, idle));
        Self {
            jobs,
            thread,
            running,
        }
    }

    pub fn ask(&self, page: Arc<Page>, lang: Lang) -> Receiver<Reply> {
        let (reply, answer) = channel();
        // A failed send drops `reply`, which the caller sees as an end.
        let _ = self.jobs.send(Job::Read { page, lang, reply });
        answer
    }

    /// The process now running, for tests and diagnostics.
    pub fn pid(&self) -> Option<u32> {
        let child = self.running.child.lock().unwrap_or_else(|e| e.into_inner());
        child.as_ref().map(Child::id)
    }

    pub fn stop(self) {
        self.running.stopping.store(true, Ordering::SeqCst);
        let _ = self.jobs.send(Job::Stop);
        self.running.kill();
        let _ = self.thread.join();
    }
}

struct Owner {
    exe: PathBuf,
    setup: Setup,
    worker: Option<Worker>,
    running: Arc<Running>,
}

impl Owner {
    fn serve(&mut self, inbox: &Receiver<Job>, idle: Duration) {
        loop {
            let job = if self.worker.is_some() {
                match inbox.recv_timeout(idle) {
                    Ok(job) => job,
                    Err(RecvTimeoutError::Timeout) => {
                        self.end();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match inbox.recv() {
                    Ok(job) => job,
                    Err(_) => break,
                }
            };
            match job {
                Job::Read { page, lang, reply } => {
                    let _ = reply.send(self.read(&page, lang));
                }
                Job::Stop => break,
            }
        }
        self.end();
    }

    fn end(&mut self) {
        self.worker = None;
        self.running.kill();
    }

    fn read(&mut self, page: &Page, lang: Lang) -> Reply {
        let mut died = String::new();
        for _ in 0..2 {
            if self.worker.is_none() {
                match Worker::start(&self.exe, &self.setup, &self.running) {
                    Ok(worker) => self.worker = Some(worker),
                    Err(e) => {
                        self.end();
                        return Err(e);
                    }
                }
            }
            let Some(worker) = self.worker.as_mut() else {
                break;
            };
            match worker.read(page, lang) {
                Ok(reply) => return reply,
                Err(why) => {
                    died = why;
                    self.end();
                    if self.running.stopping.load(Ordering::SeqCst) {
                        break;
                    }
                    // A graphics driver is the likeliest cause; the
                    // processor is slower but always works.
                    if let Setup::PpOcr { cpu_only, .. } = &mut self.setup {
                        *cpu_only = true;
                    }
                }
            }
        }
        Err(OcrError::Failed(died))
    }
}

struct Worker {
    stdin: BufWriter<ChildStdin>,
    answers: Receiver<Answer>,
}

impl Worker {
    fn start(exe: &PathBuf, setup: &Setup, running: &Running) -> Result<Self, OcrError> {
        let unavailable = |e: String| OcrError::Unavailable(e);
        let mut cmd = Command::new(exe);
        cmd.args(setup.args())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
            cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
        }
        let mut child = crate::child_guard::spawn(&mut cmd, |w| eprintln!("{w}"))
            .map_err(|e| unavailable(e.to_string()))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(unavailable("no pipes".to_owned()));
        };
        *running.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
        if running.stopping.load(Ordering::SeqCst) {
            return Err(unavailable("it was stopped".to_owned()));
        }
        let (tell, answers) = channel();
        std::thread::spawn(move || {
            let mut out = BufReader::new(stdout);
            let mut line = Vec::new();
            // Bytes, not `lines()`: a library may print anything.
            while matches!(out.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                if let Some(answer) = worker::answer(&String::from_utf8_lossy(&line))
                    && tell.send(answer).is_err()
                {
                    break;
                }
                line.clear();
            }
        });
        let worker = Self {
            stdin: BufWriter::new(stdin),
            answers,
        };
        match worker.answers.recv_timeout(START_LIMIT) {
            Ok(Answer::Ready { .. }) => Ok(worker),
            Ok(Answer::Broken(why)) => Err(unavailable(why)),
            Ok(_) => Err(unavailable("an unexpected answer".to_owned())),
            Err(RecvTimeoutError::Timeout) => Err(unavailable("it did not start".to_owned())),
            Err(RecvTimeoutError::Disconnected) => {
                Err(unavailable("it stopped while starting".to_owned()))
            }
        }
    }

    /// `Err`: the process is gone or stuck.
    fn read(&mut self, page: &Page, lang: Lang) -> Result<Reply, String> {
        worker::send(&mut self.stdin, page, lang).map_err(|e| e.to_string())?;
        match self.answers.recv_timeout(PAGE_LIMIT) {
            Ok(Answer::Lines { lines, .. }) => Ok(Ok(lines)),
            Ok(Answer::Failed(why)) => Ok(Err(OcrError::Failed(why))),
            Ok(_) => Err("an unexpected answer".to_owned()),
            Err(RecvTimeoutError::Timeout) => Err("it took too long".to_owned()),
            Err(RecvTimeoutError::Disconnected) => Err("the reader stopped".to_owned()),
        }
    }
}

/// Whether a space belongs between two lines of a Korean bubble, for
/// `hanstat_comics::bubbles`: `before` and `after` are the words at the end
/// of one and the start of the next.
pub fn korean_space(kiwi: &korean::Analyzer, before: &str, after: &str) -> bool {
    kiwi.analyze(&format!("{before} {after}"))
        .ok()
        .is_none_or(|found| {
            let morphemes = found.iter().map(|m| (m.bytes.clone(), m.tag.as_str()));
            hanstat_comics::bubbles::korean_space(before.len() + 1, morphemes)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installed_engine_is_used_and_the_open_one_is_offered() {
        use Choice::*;
        let only = |have: &'static [Engine]| move |e: Engine| have.contains(&e);
        let both = only(&[Engine::PpOcr, Engine::ScreenAi]);
        assert_eq!(pick(Automatic, Lang::Ko, both), Engine::ScreenAi);
        assert_eq!(pick(Automatic, Lang::Ja, both), Engine::PpOcr);
        assert_eq!(pick(ScreenAi, Lang::Zh, both), Engine::ScreenAi);
        assert_eq!(pick(PpOcr, Lang::Ko, both), Engine::PpOcr);
        let screen_ai = only(&[Engine::ScreenAi]);
        assert_eq!(pick(Automatic, Lang::Zh, screen_ai), Engine::ScreenAi);
        assert_eq!(pick(Automatic, Lang::Ko, only(&[])), Engine::PpOcr);
        assert_eq!(pick(ScreenAi, Lang::Ko, only(&[])), Engine::ScreenAi);
    }

    #[test]
    fn downloads_are_pinned() {
        for m in [
            models::PP_OCR,
            models::PP_OCR_KOREAN,
            models::PP_OCR_MANGA,
            models::ONNX_RUNTIME,
            models::SCREEN_AI,
        ] {
            for f in m.files {
                assert_eq!(f.sha256.len(), 64, "{}", f.name);
                assert!(f.url.starts_with("https://") && f.size > 0, "{}", f.name);
            }
        }
    }

    /// Every place a line of the bundled Korean texts could end: at its
    /// spaces, and inside its words, where a letterer rarely breaks.
    #[test]
    #[ignore = "needs the Kiwi model and YEDU_KO_TEXT, a text file"]
    fn korean_line_ends_join_as_written() {
        let text = std::fs::read_to_string(std::env::var("YEDU_KO_TEXT").unwrap()).unwrap();
        let kiwi = korean::Analyzer::shared(&[]).unwrap();
        let hangul = |c: char| ('가'..='힣').contains(&c);
        let (mut spaces, mut kept, mut inside, mut joined) = (0, 0, 0, 0);
        let mut wrong = std::collections::BTreeMap::<String, usize>::new();
        for line in text.lines() {
            let words: Vec<&str> = line.split_whitespace().collect();
            for w in words.windows(2) {
                if !w[0].ends_with(hangul) || !w[1].starts_with(hangul) {
                    continue;
                }
                spaces += 1;
                if korean_space(&kiwi, w[0], w[1]) {
                    kept += 1;
                } else {
                    *wrong.entry(format!("{} {}", w[0], w[1])).or_default() += 1;
                }
            }
            for word in words {
                let chars: Vec<char> = word.chars().filter(|&c| hangul(c)).collect();
                for at in 1..chars.len() {
                    let (a, b): (String, String) =
                        (chars[..at].iter().collect(), chars[at..].iter().collect());
                    inside += 1;
                    joined += usize::from(!korean_space(&kiwi, &a, &b));
                }
            }
        }
        println!("spaces kept {kept}/{spaces}, words rejoined {joined}/{inside}");
        println!("{wrong:?}");
        assert!(kept * 100 >= spaces * 98);
    }
}
