//! Background worker for LastingTales: OS credential probing, OAuth 2.1
//! loopback sign-in, API calls, book metadata/cover preparation, and search
//! thumbnail downloads — all off the UI thread.

use super::api::{
    ApiError, ApiErrorCode, Client, FinishJourneyRequest, Journey, JourneyDetail,
    PatchJourneyRequest, ProgressResponse, SearchResponse, SuggestionRequest, SuggestionResponse,
};
use super::auth::{
    AuthFailure, CallbackOutcome, PkcePair, SIGN_IN_TIMEOUT, TokenManager, bind_loopback,
    wait_for_callback,
};
use super::cover::{PreparedCover, extract_book_cover, prepare_cover};
use super::store::{BookMetadata, read_book_metadata};
use crate::Repaint;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

pub enum Task {
    ProbeSession,
    StartSignIn,
    CancelSignIn,
    Disconnect,
    ListJourneys,
    Search {
        title: String,
        author: String,
        page: u32,
    },
    StartJourney {
        book_id: Option<String>,
        media_id: String,
        chapter_offset: i32,
    },
    PatchJourney {
        book_id: Option<String>,
        journey_id: String,
        patch: PatchJourneyRequest,
    },
    PostProgress {
        book_id: String,
        journey_id: String,
        progress: u32,
        comment: Option<String>,
        automatic: bool,
    },
    FinishJourney {
        book_id: Option<String>,
        journey_id: String,
        request: FinishJourneyRequest,
    },
    SuggestTitle {
        book_id: Option<String>,
        request: SuggestionRequest,
    },
    PrepareBook {
        book_id: String,
        path: PathBuf,
        entry: Option<crate::history::Entry>,
    },
    PrepareCoverFile {
        path: PathBuf,
    },
    FetchCoverThumb {
        media_id: String,
        url: String,
    },
}

#[allow(clippy::large_enum_variant)]
pub enum Event {
    SessionProbed {
        connected: bool,
        error: Option<String>,
    },
    OpenBrowser(String),
    SignInFinished(Result<(), String>),
    Disconnected(Result<(), String>),
    JourneysLoaded(Result<Vec<Journey>, ApiError>),
    SearchFinished {
        query_key: (String, String, u32),
        result: Result<SearchResponse, ApiError>,
    },
    JourneyStarted {
        book_id: Option<String>,
        media_id: String,
        chapter_offset: i32,
        result: Result<Journey, ApiError>,
    },
    JourneyPatched {
        book_id: Option<String>,
        journey_id: String,
        result: Result<JourneyDetail, ApiError>,
    },
    ProgressPosted {
        book_id: String,
        journey_id: String,
        progress: u32,
        automatic: bool,
        result: Result<ProgressResponse, ApiError>,
    },
    JourneyFinished {
        book_id: Option<String>,
        journey_id: String,
        progress: Option<u32>,
        result: Result<ProgressResponse, ApiError>,
    },
    TitleSuggested {
        book_id: Option<String>,
        result: Result<SuggestionResponse, ApiError>,
    },
    BookPrepared {
        book_id: String,
        metadata: BookMetadata,
        cover: Option<Result<PreparedCover, String>>,
    },
    CoverFilePrepared(Result<PreparedCover, String>),
    CoverThumb {
        media_id: String,
        image: Option<image::RgbaImage>,
    },
}

pub struct Worker {
    tx: Sender<Task>,
    rx: Receiver<Event>,
    sign_in_cancel: Arc<AtomicBool>,
}

impl Worker {
    pub fn spawn(repaint: Repaint) -> Self {
        let (task_tx, task_rx) = channel::<Task>();
        let (ev_tx, ev_rx) = channel::<Event>();
        let sign_in_cancel = Arc::new(AtomicBool::new(false));
        let cancel_clone = sign_in_cancel.clone();

        let _ = std::thread::Builder::new()
            .name("lastingtales-worker".into())
            .spawn(move || run_worker(task_rx, ev_tx, repaint, cancel_clone));

        Self {
            tx: task_tx,
            rx: ev_rx,
            sign_in_cancel,
        }
    }

    pub fn send(&self, task: Task) {
        let _ = self.tx.send(task);
    }

    pub fn cancel_sign_in(&self) {
        self.sign_in_cancel.store(true, Ordering::SeqCst);
        let _ = self.tx.send(Task::CancelSignIn);
    }

    pub fn try_recv(&self) -> Result<Event, std::sync::mpsc::TryRecvError> {
        self.rx.try_recv()
    }
}

fn send_ev(tx: &Sender<Event>, repaint: &Repaint, ev: Event) {
    let _ = tx.send(ev);
    repaint();
}

fn run_worker(
    rx: Receiver<Task>,
    tx: Sender<Event>,
    repaint: Repaint,
    sign_in_cancel: Arc<AtomicBool>,
) {
    let tokens = Arc::new(TokenManager::live());
    let client = Arc::new(Client::live(tokens.clone()));
    let mut consecutive_500s: u32 = 0;
    let mut backoff_until: Option<Instant> = None;

    let thumb_agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .build(),
    );

    let check_backoff = |automatic: bool, backoff: Option<Instant>| -> Option<ApiError> {
        if let Some(until) = backoff
            && Instant::now() < until
            && automatic
        {
            return Some(ApiError::Remote {
                status: 500,
                code: ApiErrorCode::ServerError,
                message: "LastingTales had a server error; waiting before retrying.".to_owned(),
            });
        }
        None
    };

    fn note_result(
        consecutive_500s: &mut u32,
        backoff_until: &mut Option<Instant>,
        res: &Result<(), &ApiError>,
    ) {
        match res {
            Ok(()) => {
                *consecutive_500s = 0;
                *backoff_until = None;
            }
            Err(ApiError::Remote {
                code: ApiErrorCode::ServerError,
                ..
            }) => {
                *consecutive_500s = consecutive_500s.saturating_add(1);
                let secs = (5u64 << (*consecutive_500s).min(6)).min(300);
                *backoff_until = Some(Instant::now() + Duration::from_secs(secs));
            }
            Err(_) => {}
        }
    }

    while let Ok(task) = rx.recv() {
        match task {
            Task::ProbeSession => {
                let (connected, error) = match tokens.probe_stored_session() {
                    Ok(v) => (v, None),
                    Err(e) => (false, Some(e)),
                };
                send_ev(&tx, &repaint, Event::SessionProbed { connected, error });
            }
            Task::StartSignIn => {
                sign_in_cancel.store(false, Ordering::SeqCst);
                let pkce = match PkcePair::generate() {
                    Ok(p) => p,
                    Err(e) => {
                        send_ev(&tx, &repaint, Event::SignInFinished(Err(e)));
                        continue;
                    }
                };
                // Bind strictly BEFORE opening the browser so a busy port never opens a browser tab.
                let listener = match bind_loopback() {
                    Ok(l) => l,
                    Err(e) => {
                        send_ev(&tx, &repaint, Event::SignInFinished(Err(e)));
                        continue;
                    }
                };
                let auth_url = pkce.authorize_url();
                send_ev(&tx, &repaint, Event::OpenBrowser(auth_url));

                let tokens_c = tokens.clone();
                let tx_c = tx.clone();
                let repaint_c = repaint.clone();
                let cancel_c = sign_in_cancel.clone();
                let _ = std::thread::Builder::new()
                    .name("lastingtales-oauth".into())
                    .spawn(move || {
                        let res = match wait_for_callback(
                            listener,
                            &pkce.state,
                            &cancel_c,
                            SIGN_IN_TIMEOUT,
                        ) {
                            Ok(CallbackOutcome::Code(code)) => {
                                tokens_c.complete_sign_in(&code, &pkce.code_verifier)
                            }
                            Ok(CallbackOutcome::Denied) => {
                                Err("LastingTales wasn't connected.".to_owned())
                            }
                            Ok(CallbackOutcome::StateMismatch) => {
                                Err("Sign-in verification failed (state mismatch). Try again."
                                    .to_owned())
                            }
                            Ok(CallbackOutcome::Error(msg)) => Err(msg),
                            Err(msg) => Err(msg),
                        };
                        send_ev(&tx_c, &repaint_c, Event::SignInFinished(res));
                    });
            }
            Task::CancelSignIn => {
                sign_in_cancel.store(true, Ordering::SeqCst);
            }
            Task::Disconnect => {
                sign_in_cancel.store(true, Ordering::SeqCst);
                let res = tokens.disconnect();
                send_ev(&tx, &repaint, Event::Disconnected(res));
            }
            Task::ListJourneys => {
                let res = client.list_journeys();
                note_result(
                    &mut consecutive_500s,
                    &mut backoff_until,
                    &res.as_ref().map(|_| ()),
                );
                send_ev(&tx, &repaint, Event::JourneysLoaded(res));
            }
            Task::Search {
                title,
                author,
                page,
            } => {
                let res = client.search(&title, &author, page);
                note_result(
                    &mut consecutive_500s,
                    &mut backoff_until,
                    &res.as_ref().map(|_| ()),
                );
                send_ev(
                    &tx,
                    &repaint,
                    Event::SearchFinished {
                        query_key: (title, author, page),
                        result: res,
                    },
                );
            }
            Task::StartJourney {
                book_id,
                media_id,
                chapter_offset,
            } => {
                let res = client.start_journey(&media_id);
                note_result(
                    &mut consecutive_500s,
                    &mut backoff_until,
                    &res.as_ref().map(|_| ()),
                );
                send_ev(
                    &tx,
                    &repaint,
                    Event::JourneyStarted {
                        book_id,
                        media_id,
                        chapter_offset,
                        result: res,
                    },
                );
            }
            Task::PatchJourney {
                book_id,
                journey_id,
                patch,
            } => {
                let res = client.patch_journey(&journey_id, &patch);
                note_result(
                    &mut consecutive_500s,
                    &mut backoff_until,
                    &res.as_ref().map(|_| ()),
                );
                send_ev(
                    &tx,
                    &repaint,
                    Event::JourneyPatched {
                        book_id,
                        journey_id,
                        result: res,
                    },
                );
            }
            Task::PostProgress {
                book_id,
                journey_id,
                progress,
                comment,
                automatic,
            } => {
                let res = if let Some(err) = check_backoff(automatic, backoff_until) {
                    Err(err)
                } else {
                    client.post_progress(&journey_id, progress, comment.as_deref())
                };
                note_result(
                    &mut consecutive_500s,
                    &mut backoff_until,
                    &res.as_ref().map(|_| ()),
                );
                send_ev(
                    &tx,
                    &repaint,
                    Event::ProgressPosted {
                        book_id,
                        journey_id,
                        progress,
                        automatic,
                        result: res,
                    },
                );
            }
            Task::FinishJourney {
                book_id,
                journey_id,
                request,
            } => {
                let progress = request.progress;
                let res = client.finish_journey(&journey_id, &request);
                note_result(
                    &mut consecutive_500s,
                    &mut backoff_until,
                    &res.as_ref().map(|_| ()),
                );
                send_ev(
                    &tx,
                    &repaint,
                    Event::JourneyFinished {
                        book_id,
                        journey_id,
                        progress,
                        result: res,
                    },
                );
            }
            Task::SuggestTitle { book_id, request } => {
                let res = client.suggest_title(&request);
                note_result(
                    &mut consecutive_500s,
                    &mut backoff_until,
                    &res.as_ref().map(|_| ()),
                );
                send_ev(
                    &tx,
                    &repaint,
                    Event::TitleSuggested {
                        book_id,
                        result: res,
                    },
                );
            }
            Task::PrepareBook {
                book_id,
                path,
                entry,
            } => {
                let metadata = read_book_metadata(&path, &book_id, entry.as_ref());
                let cover = extract_book_cover(&path, &book_id).map(|raw| prepare_cover(&raw));
                send_ev(
                    &tx,
                    &repaint,
                    Event::BookPrepared {
                        book_id,
                        metadata,
                        cover,
                    },
                );
            }
            Task::PrepareCoverFile { path } => {
                let res = std::fs::read(&path)
                    .map_err(|e| format!("Could not read {}: {e}", path.display()))
                    .and_then(|raw| prepare_cover(&raw));
                send_ev(&tx, &repaint, Event::CoverFilePrepared(res));
            }
            Task::FetchCoverThumb { media_id, url } => {
                // Public Supabase Storage URL: intentionally no Authorization header.
                let image = fetch_thumbnail(&thumb_agent, &url);
                send_ev(&tx, &repaint, Event::CoverThumb { media_id, image });
            }
        }
    }
}

fn fetch_thumbnail(agent: &ureq::Agent, url: &str) -> Option<image::RgbaImage> {
    if !url.starts_with("https://") {
        return None;
    }
    let mut resp = agent.get(url).call().ok()?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return None;
    }
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()
        .ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    Some(img.thumbnail(112, 160).to_rgba8())
}

pub fn is_session_ended(err: &ApiError) -> bool {
    matches!(err, ApiError::Auth(AuthFailure::SessionEnded))
}
