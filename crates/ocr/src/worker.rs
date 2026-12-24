//! The engine's own process, and how the app talks to it.
//!
//! The app starts itself with [`ARG`] and sends pages on stdin: a JSON line,
//! then the pixels. Answers are JSON lines on stdout behind [`MARK`], because
//! a closed library may print there as well. Stdin closing ends the process.

use crate::{Engine, Line, Page, pp, screen_ai};
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

/// `--ocr-worker <engine> <cpu|auto> <folders…>`
pub const ARG: &str = "--ocr-worker";
const MARK: &str = "\u{1}ocr ";
/// Larger than any page the app sends; a broken header must not allocate more.
const MAX_BYTES: u64 = 1 << 30;

#[derive(Serialize, Deserialize)]
struct Header {
    width: u32,
    height: u32,
    lang: Lang,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// The engine is loaded.
    Ready {
        ms: u64,
    },
    Lines {
        lines: Vec<Line>,
        ms: u64,
    },
    /// This page failed; the process goes on.
    Failed(String),
    /// The engine cannot start; the process ends.
    Broken(String),
}

/// What an engine needs to start, as process arguments.
#[derive(Clone, Debug)]
pub enum Setup {
    PpOcr { files: pp::Files, cpu_only: bool },
    ScreenAi { folder: PathBuf },
}

impl Setup {
    pub fn engine(&self) -> Engine {
        match self {
            Self::PpOcr { .. } => Engine::PpOcr,
            Self::ScreenAi { .. } => Engine::ScreenAi,
        }
    }

    pub fn args(&self) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![ARG.into(), self.engine().arg().into()];
        match self {
            Self::PpOcr { files, cpu_only } => {
                args.push(if *cpu_only { "cpu" } else { "auto" }.into());
                args.extend(
                    [
                        &files.runtime,
                        &files.models,
                        &files.korean,
                        &files.japanese,
                    ]
                    .map(OsString::from),
                );
            }
            Self::ScreenAi { folder } => args.extend(["cpu".into(), folder.into()]),
        }
        args
    }

    fn from_args(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        let engine = Engine::from_arg(args.next()?.to_str()?)?;
        let cpu_only = args.next()?.to_str()? == "cpu";
        let mut path = || args.next().map(PathBuf::from);
        Some(match engine {
            Engine::PpOcr => Self::PpOcr {
                files: pp::Files {
                    runtime: path()?,
                    models: path()?,
                    korean: path()?,
                    japanese: path()?,
                },
                cpu_only,
            },
            Engine::ScreenAi => Self::ScreenAi { folder: path()? },
        })
    }
}

/// Send a page. The app's side.
pub fn send(to: &mut impl Write, page: &Page, lang: Lang) -> io::Result<()> {
    let header = Header {
        width: page.width,
        height: page.height,
        lang,
    };
    writeln!(to, "{}", serde_json::to_string(&header)?)?;
    to.write_all(&page.rgb)?;
    to.flush()
}

/// The answer in a line the helper printed, or `None` for other output.
pub fn answer(line: &str) -> Option<Answer> {
    serde_json::from_str(line.trim_end().strip_prefix(MARK)?).ok()
}

enum Loaded {
    Pp(Box<pp::PpOcr>),
    ScreenAi(screen_ai::ScreenAi),
}

/// The helper process. `args` are those after [`ARG`].
pub fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    let Some(setup) = Setup::from_args(args) else {
        tell(&Answer::Broken("wrong arguments".to_owned()));
        return ExitCode::from(2);
    };
    let started = Instant::now();
    let loaded = match setup {
        Setup::PpOcr { files, cpu_only } => {
            pp::PpOcr::new(files, cpu_only, threads()).map(|e| Loaded::Pp(Box::new(e)))
        }
        Setup::ScreenAi { folder } => screen_ai::ScreenAi::new(&folder).map(Loaded::ScreenAi),
    };
    let mut engine = match loaded {
        Ok(e) => e,
        Err(why) => {
            tell(&Answer::Broken(why));
            return ExitCode::FAILURE;
        }
    };
    tell(&Answer::Ready {
        ms: started.elapsed().as_millis() as u64,
    });
    let mut stdin = io::stdin().lock();
    loop {
        match receive(&mut stdin) {
            Ok(Some((page, lang))) => {
                let started = Instant::now();
                let read = match &mut engine {
                    Loaded::Pp(e) => e.read(&page, lang),
                    Loaded::ScreenAi(e) => e.read(&page, lang),
                };
                tell(&match read {
                    Ok(lines) => Answer::Lines {
                        lines,
                        ms: started.elapsed().as_millis() as u64,
                    },
                    Err(why) => Answer::Failed(why),
                });
            }
            Ok(None) => return ExitCode::SUCCESS,
            // Out of step with the app: only a new process can recover.
            Err(_) => return ExitCode::FAILURE,
        }
    }
}

/// Half the processor at most, and no more than helps.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6))
}

fn tell(answer: &Answer) {
    if let Ok(json) = serde_json::to_string(answer) {
        let mut out = io::stdout().lock();
        // A line of its own, whatever a library printed before it.
        let _ = write!(out, "\n{MARK}{json}\n");
        let _ = out.flush();
    }
}

fn receive(from: &mut impl BufRead) -> io::Result<Option<(Page, Lang)>> {
    let mut line = String::new();
    if from.by_ref().take(4096).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let header: Header = serde_json::from_str(&line)?;
    let size = u64::from(header.width) * u64::from(header.height) * 3;
    if size > MAX_BYTES {
        return Err(io::Error::other("page too large"));
    }
    let mut rgb = vec![0; size as usize];
    from.read_exact(&mut rgb)?;
    Page::new(header.width, header.height, rgb)
        .map(|p| Some((p, header.lang)))
        .map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_travel_in_order_and_the_end_is_quiet() {
        let a = Page::new(2, 1, vec![1, 2, 3, 10, 13, 6]).unwrap();
        let b = Page::new(1, 1, vec![7, 8, 9]).unwrap();
        let mut wire = Vec::new();
        send(&mut wire, &a, Lang::Ja).unwrap();
        send(&mut wire, &b, Lang::Ko).unwrap();
        let mut from = wire.as_slice();
        assert_eq!(receive(&mut from).unwrap(), Some((a, Lang::Ja)));
        assert_eq!(receive(&mut from).unwrap(), Some((b, Lang::Ko)));
        assert_eq!(receive(&mut from).unwrap(), None);
        assert!(receive(&mut &wire[..wire.len() - 1][..]).is_ok());
        assert!(receive(&mut &b"nonsense\n"[..]).is_err());
        assert!(
            receive(&mut &b"{\"width\":65535,\"height\":65535,\"lang\":\"zh\"}\n"[..]).is_err()
        );
    }

    #[test]
    fn arguments_round_trip() {
        let setup = Setup::PpOcr {
            files: pp::Files {
                runtime: "a b/ort.dll".into(),
                models: "模型".into(),
                korean: "ko".into(),
                japanese: "日本".into(),
            },
            cpu_only: true,
        };
        let args = setup.args();
        assert_eq!(args[0], ARG);
        let back = Setup::from_args(args.into_iter().skip(1)).unwrap();
        assert_eq!(format!("{back:?}"), format!("{setup:?}"));
        assert!(Setup::from_args([OsString::from("pp-ocr")].into_iter()).is_none());
    }

    #[test]
    fn library_chatter_is_not_an_answer() {
        assert!(answer("I0000 loading").is_none());
        assert!(matches!(
            answer("\u{1}ocr {\"ready\":{\"ms\":5}}\r\n"),
            Some(Answer::Ready { ms: 5 })
        ));
    }
}
