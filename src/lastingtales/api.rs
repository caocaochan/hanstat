//! Typed HTTP client for the LastingTales API endpoints.
//!
//! All requests target `https://lastingtales.vercel.app/api/v1` with
//! `Authorization: Bearer <access_token>`. Programmatic branching uses
//! `error.code`; `error.message` is surfaced to the user.

use super::API_BASE;
use super::auth::{AuthFailure, TokenManager, encode_query_component};
use super::cover::PreparedCover;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

pub const MAX_PROGRESS: u32 = 100_000;
pub const MAX_COMMENT_CHARS: usize = 5_000;
pub const MAX_REVIEW_CHARS: usize = 10_000;
pub const MAX_FINISH_BODY_BYTES: usize = 64 * 1024;
pub const MAX_TITLE_CHARS: usize = 300;
pub const MAX_AUTHOR_CHARS: usize = 200;
pub const MAX_COUNT_VALUE: u32 = i32::MAX as u32;
pub const MAX_MULTIPART_BYTES: usize = 300_000;

/// Supported written language codes for `POST /api/v1/suggestions`.
pub const SUGGESTION_LANGUAGES: &[(&str, &str)] = &[
    ("zh-Hans", "Simplified Chinese (zh-Hans)"),
    ("zh-Hant", "Traditional Chinese (zh-Hant)"),
    ("ko", "Korean (ko)"),
    ("en", "English (en)"),
];

/// Supported region codes for `POST /api/v1/suggestions`.
pub const SUGGESTION_REGIONS: &[(&str, &str)] = &[
    ("", "Not specified"),
    ("CN", "China (CN)"),
    ("TW", "Taiwan (TW)"),
    ("HK", "Hong Kong (HK)"),
    ("KR", "South Korea (KR)"),
    ("US", "United States (US)"),
    ("GB", "United Kingdom (GB)"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaType {
    Book,
    WebNovel,
}

impl MediaType {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Book => "book",
            Self::WebNovel => "web_novel",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Book => "Book",
            Self::WebNovel => "Web novel",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JourneyStatus {
    InProgress,
    Paused,
}

impl JourneyStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::InProgress => "In progress",
            Self::Paused => "Paused",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub media_id: String,
    pub title: String,
    pub media_type: MediaType,
    pub author: Option<String>,
    pub character_count: Option<u32>,
    pub main_chapter_count: Option<u32>,
    pub extra_chapter_count: Option<u32>,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub page: u32,
    pub total_results: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journey {
    pub journey_id: String,
    pub media_id: String,
    pub title: String,
    pub media_type: MediaType,
    pub status: JourneyStatus,
    pub started_on: String,
    pub progress: Option<u32>,
    pub total: Option<u32>,
    #[serde(default)]
    pub character_count: Option<u32>,
    #[serde(default)]
    pub main_chapter_count: Option<u32>,
    #[serde(default)]
    pub extra_chapter_count: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchJourneyRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character_count: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_chapter_count: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_chapter_count: Option<Option<u32>>,
}

impl PatchJourneyRequest {
    pub fn is_empty(&self) -> bool {
        self.character_count.is_none()
            && self.main_chapter_count.is_none()
            && self.extra_chapter_count.is_none()
    }
}

#[derive(Clone, Debug)]
pub struct SuggestionRequest {
    pub media_type: MediaType,
    pub name: String,
    pub language: String,
    pub author: Option<String>,
    pub region: Option<String>,
    pub character_count: Option<u32>,
    pub main_chapter_count: Option<u32>,
    pub extra_chapter_count: Option<u32>,
    pub cover: Option<PreparedCover>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionResponse {
    pub id: String,
    pub status: String,
    #[serde(default)]
    pub image_added: Option<bool>,
    #[serde(default)]
    pub image_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinishJourneyRequest {
    /// Whole number `0..=100_000`. Leave `None` to omit from JSON so the
    /// server records `max(latest_progress, main_chapter_count)`.
    pub progress: Option<u32>,
    /// Optional note on the Finished event (at most 5,000 characters).
    pub comment: Option<String>,
    /// Optional rating in half-star increments (`1..=10` -> `0.5..=5.0`).
    pub rating_half_stars: Option<u8>,
    /// Optional review saved on the journey (at most 10,000 characters).
    pub review: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressResponse {
    pub event_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiErrorCode {
    Unauthorized,
    JourneyNotFound,
    MediaNotFound,
    JourneyNotOpen,
    ProgressAboveTotal { total: Option<u32> },
    CountBelowProgress { progress: Option<u32> },
    JourneyAlreadyOpen { journey_id: String },
    PendingLimitReached,
    InvalidRequest,
    MonthlyLimitReached,
    ServerError,
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    Auth(AuthFailure),
    Remote {
        status: u16,
        code: ApiErrorCode,
        message: String,
    },
    Network(String),
    Validation(String),
}

impl ApiError {
    pub fn user_message(&self) -> String {
        match self {
            Self::Auth(a) => a.user_message(),
            Self::Remote { message, .. } => message.clone(),
            Self::Network(msg) | Self::Validation(msg) => msg.clone(),
        }
    }
}

/// Raw HTTP exchange used by [`Client`], mocked in unit tests.
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub auth_header: String,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub trait HttpTransport: Send + Sync {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, String>;
}

pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    pub fn new() -> Self {
        let cfg = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(cfg),
        }
    }
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpTransport for UreqTransport {
    fn send(&self, req: HttpRequest) -> Result<HttpResponse, String> {
        let mut resp = match req.method {
            "GET" => self
                .agent
                .get(&req.url)
                .header("Authorization", &req.auth_header)
                .header("Accept", "application/json")
                .call(),
            "POST" => {
                let mut builder = self
                    .agent
                    .post(&req.url)
                    .header("Authorization", &req.auth_header)
                    .header("Accept", "application/json");
                if let Some(ct) = &req.content_type {
                    builder = builder.header("Content-Type", ct);
                }
                builder.send(req.body.as_slice())
            }
            "PATCH" => {
                let mut builder = self
                    .agent
                    .patch(&req.url)
                    .header("Authorization", &req.auth_header)
                    .header("Accept", "application/json");
                if let Some(ct) = &req.content_type {
                    builder = builder.header("Content-Type", ct);
                }
                builder.send(req.body.as_slice())
            }
            other => return Err(format!("Unsupported HTTP method {other}")),
        }
        .map_err(|e| format!("Could not reach LastingTales: {e}"))?;

        let status = resp.status().as_u16();
        let body = resp.body_mut().read_to_string().unwrap_or_default();
        Ok(HttpResponse { status, body })
    }
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorBody {
    code: String,
    message: String,
    #[serde(default)]
    journey_id: Option<String>,
    #[serde(default)]
    progress: Option<u32>,
    #[serde(default)]
    total: Option<u32>,
}

#[derive(Deserialize)]
struct JourneysEnvelope {
    journeys: Vec<Journey>,
}

#[derive(Deserialize)]
struct JourneyEnvelope {
    journey: Journey,
}

pub struct Client {
    tokens: Arc<TokenManager>,
    transport: Arc<dyn HttpTransport>,
    base_url: String,
}

impl Client {
    pub fn live(tokens: Arc<TokenManager>) -> Self {
        Self::new(tokens, Arc::new(UreqTransport::new()), API_BASE.to_owned())
    }

    pub fn new(
        tokens: Arc<TokenManager>,
        transport: Arc<dyn HttpTransport>,
        base_url: String,
    ) -> Self {
        Self {
            tokens,
            transport,
            base_url,
        }
    }

    fn bearer(access_token: &str) -> String {
        // Exactly one space and the bare trimmed token, nothing else.
        format!("Bearer {}", access_token.trim())
    }

    fn execute_once(
        &self,
        method: &'static str,
        path: &str,
        content_type: Option<&str>,
        body: &[u8],
        access_token: &str,
    ) -> Result<HttpResponse, ApiError> {
        let req = HttpRequest {
            method,
            url: format!("{}{path}", self.base_url),
            auth_header: Self::bearer(access_token),
            content_type: content_type.map(str::to_owned),
            body: body.to_vec(),
        };
        self.transport.send(req).map_err(ApiError::Network)
    }

    fn parse_error(status: u16, body: &str) -> ApiError {
        if let Ok(env) = serde_json::from_str::<ErrorEnvelope>(body) {
            let e = env.error;
            let code = match e.code.as_str() {
                "unauthorized" => ApiErrorCode::Unauthorized,
                "journey_not_found" => ApiErrorCode::JourneyNotFound,
                "media_not_found" => ApiErrorCode::MediaNotFound,
                "journey_not_open" => ApiErrorCode::JourneyNotOpen,
                "progress_above_total" => ApiErrorCode::ProgressAboveTotal { total: e.total },
                "count_below_progress" => ApiErrorCode::CountBelowProgress {
                    progress: e.progress,
                },
                "journey_already_open" => ApiErrorCode::JourneyAlreadyOpen {
                    journey_id: e.journey_id.unwrap_or_default(),
                },
                "pending_limit_reached" => ApiErrorCode::PendingLimitReached,
                "invalid_request" => ApiErrorCode::InvalidRequest,
                "monthly_limit_reached" => ApiErrorCode::MonthlyLimitReached,
                "server_error" => ApiErrorCode::ServerError,
                other => ApiErrorCode::Unknown(other.to_owned()),
            };
            return ApiError::Remote {
                status,
                code,
                message: e.message,
            };
        }
        let code = match status {
            401 => ApiErrorCode::Unauthorized,
            429 => ApiErrorCode::MonthlyLimitReached,
            500..=599 => ApiErrorCode::ServerError,
            _ => ApiErrorCode::Unknown(format!("http_{status}")),
        };
        let message = match status {
            401 => "Unauthorized. Please reconnect LastingTales.".to_owned(),
            429 => "You've used this month's 1000 app requests.".to_owned(),
            500..=599 => "LastingTales had a server error. Try again later.".to_owned(),
            _ => format!("LastingTales returned HTTP {status}."),
        };
        ApiError::Remote {
            status,
            code,
            message,
        }
    }

    /// Call an endpoint, refreshing once and retrying once on `401`.
    fn call_with_auth(
        &self,
        method: &'static str,
        path: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Result<HttpResponse, ApiError> {
        let (tok, generation) = self.tokens.get_valid_token().map_err(ApiError::Auth)?;
        let resp = self.execute_once(method, path, content_type, body, &tok)?;
        if resp.status != 401 {
            return if (200..300).contains(&resp.status) {
                Ok(resp)
            } else {
                Err(Self::parse_error(resp.status, &resp.body))
            };
        }
        // On 401, refresh once and retry once.
        let (new_tok, _) = self
            .tokens
            .refresh_after_401(generation)
            .map_err(ApiError::Auth)?;
        let retry = self.execute_once(method, path, content_type, body, &new_tok)?;
        if (200..300).contains(&retry.status) {
            Ok(retry)
        } else if retry.status == 401 {
            let _ = self.tokens.disconnect();
            Err(ApiError::Auth(AuthFailure::SessionEnded))
        } else {
            Err(Self::parse_error(retry.status, &retry.body))
        }
    }

    /// `GET /api/v1/search?title=&author=&page=`
    pub fn search(&self, title: &str, author: &str, page: u32) -> Result<SearchResponse, ApiError> {
        let title = collapse_term(title, 100);
        let author = collapse_term(author, 100);
        if title.is_empty() && author.is_empty() {
            return Err(ApiError::Validation("Enter a search term.".to_owned()));
        }
        let mut qs = Vec::new();
        if !title.is_empty() {
            qs.push(format!("title={}", encode_query_component(&title)));
        }
        if !author.is_empty() {
            qs.push(format!("author={}", encode_query_component(&author)));
        }
        qs.push(format!("page={}", page.max(1)));
        let path = format!("/search?{}", qs.join("&"));
        let resp = self.call_with_auth("GET", &path, None, &[])?;
        serde_json::from_str(&resp.body).map_err(|_| {
            ApiError::Network("Unexpected search response from LastingTales.".to_owned())
        })
    }

    /// `GET /api/v1/journeys`
    pub fn list_journeys(&self) -> Result<Vec<Journey>, ApiError> {
        let resp = self.call_with_auth("GET", "/journeys", None, &[])?;
        let env: JourneysEnvelope = serde_json::from_str(&resp.body).map_err(|_| {
            ApiError::Network("Unexpected journeys response from LastingTales.".to_owned())
        })?;
        Ok(env.journeys)
    }

    /// `POST /api/v1/journeys`
    pub fn start_journey(&self, media_id: &str) -> Result<Journey, ApiError> {
        let media_id = media_id.trim();
        if media_id.is_empty() {
            return Err(ApiError::Validation("Missing media ID.".to_owned()));
        }
        let body = serde_json::to_vec(&serde_json::json!({ "mediaId": media_id }))
            .map_err(|e| ApiError::Validation(e.to_string()))?;
        let resp = self.call_with_auth("POST", "/journeys", Some("application/json"), &body)?;
        let env: JourneyEnvelope = serde_json::from_str(&resp.body).map_err(|_| {
            ApiError::Network("Unexpected start-journey response from LastingTales.".to_owned())
        })?;
        Ok(env.journey)
    }

    /// `PATCH /api/v1/journeys/{id}`
    pub fn patch_journey(
        &self,
        journey_id: &str,
        patch: &PatchJourneyRequest,
    ) -> Result<Journey, ApiError> {
        if patch.is_empty() {
            return Err(ApiError::Validation(
                "Change at least one field before saving.".to_owned(),
            ));
        }
        for c in [
            patch.character_count.flatten(),
            patch.main_chapter_count.flatten(),
            patch.extra_chapter_count.flatten(),
        ]
        .into_iter()
        .flatten()
        {
            if c > MAX_COUNT_VALUE {
                return Err(ApiError::Validation(
                    "Count exceeds the maximum allowed value.".to_owned(),
                ));
            }
        }
        let body = serde_json::to_vec(patch).map_err(|e| ApiError::Validation(e.to_string()))?;
        let path = format!("/journeys/{}", encode_query_component(journey_id.trim()));
        let resp = self.call_with_auth("PATCH", &path, Some("application/json"), &body)?;
        let env: JourneyEnvelope = serde_json::from_str(&resp.body).map_err(|_| {
            ApiError::Network("Unexpected update-journey response from LastingTales.".to_owned())
        })?;
        Ok(env.journey)
    }

    /// `POST /api/v1/journeys/{id}/progress`
    pub fn post_progress(
        &self,
        journey_id: &str,
        progress: u32,
        comment: Option<&str>,
    ) -> Result<ProgressResponse, ApiError> {
        if progress > MAX_PROGRESS {
            return Err(ApiError::Validation(format!(
                "Progress must be between 0 and {MAX_PROGRESS}."
            )));
        }
        let clean_comment = comment.map(str::trim).filter(|s| !s.is_empty());
        if let Some(c) = clean_comment
            && c.chars().count() > MAX_COMMENT_CHARS
        {
            return Err(ApiError::Validation(format!(
                "Comment must be at most {MAX_COMMENT_CHARS} characters."
            )));
        }
        let payload = match clean_comment {
            Some(c) => serde_json::json!({ "progress": progress, "comment": c }),
            None => serde_json::json!({ "progress": progress }),
        };
        let body = serde_json::to_vec(&payload).map_err(|e| ApiError::Validation(e.to_string()))?;
        let path = format!(
            "/journeys/{}/progress",
            encode_query_component(journey_id.trim())
        );
        let resp = self.call_with_auth("POST", &path, Some("application/json"), &body)?;
        serde_json::from_str(&resp.body).map_err(|_| {
            ApiError::Network("Unexpected progress response from LastingTales.".to_owned())
        })
    }

    /// `POST /api/v1/journeys/{id}/finish`
    pub fn finish_journey(
        &self,
        journey_id: &str,
        req: &FinishJourneyRequest,
    ) -> Result<ProgressResponse, ApiError> {
        let journey_id = journey_id.trim();
        if journey_id.is_empty() {
            return Err(ApiError::Validation("Missing journey ID.".to_owned()));
        }
        if let Some(p) = req.progress
            && p > MAX_PROGRESS
        {
            return Err(ApiError::Validation(format!(
                "Progress must be between 0 and {MAX_PROGRESS}."
            )));
        }
        let clean_comment = req
            .comment
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(c) = clean_comment
            && c.chars().count() > MAX_COMMENT_CHARS
        {
            return Err(ApiError::Validation(format!(
                "Comment must be at most {MAX_COMMENT_CHARS} characters."
            )));
        }
        if let Some(half_stars) = req.rating_half_stars
            && !(1..=10).contains(&half_stars)
        {
            return Err(ApiError::Validation(
                "Rating must be between 0.5 and 5 in half-star steps.".to_owned(),
            ));
        }
        let clean_review = req
            .review
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(r) = clean_review
            && r.chars().count() > MAX_REVIEW_CHARS
        {
            return Err(ApiError::Validation(format!(
                "Review must be at most {MAX_REVIEW_CHARS} characters."
            )));
        }

        let mut obj = serde_json::Map::new();
        if let Some(p) = req.progress {
            obj.insert("progress".to_owned(), serde_json::Value::from(p));
        }
        if let Some(c) = clean_comment {
            obj.insert(
                "comment".to_owned(),
                serde_json::Value::String(c.to_owned()),
            );
        }
        if let Some(half_stars) = req.rating_half_stars {
            let rating_val = if half_stars.is_multiple_of(2) {
                serde_json::Value::from(half_stars / 2)
            } else {
                serde_json::Value::from(f64::from(half_stars) * 0.5)
            };
            obj.insert("rating".to_owned(), rating_val);
        }
        if let Some(r) = clean_review {
            obj.insert("review".to_owned(), serde_json::Value::String(r.to_owned()));
        }

        let body = serde_json::to_vec(&serde_json::Value::Object(obj))
            .map_err(|e| ApiError::Validation(e.to_string()))?;
        if body.len() > MAX_FINISH_BODY_BYTES {
            return Err(ApiError::Validation(
                "Finish note and review together exceed the 64 KB limit.".to_owned(),
            ));
        }
        let path = format!("/journeys/{}/finish", encode_query_component(journey_id));
        let resp = self.call_with_auth("POST", &path, Some("application/json"), &body)?;
        serde_json::from_str(&resp.body).map_err(|_| {
            ApiError::Network("Unexpected finish-journey response from LastingTales.".to_owned())
        })
    }

    /// `POST /api/v1/suggestions` (JSON without cover, `multipart/form-data` with cover).
    pub fn suggest_title(&self, req: &SuggestionRequest) -> Result<SuggestionResponse, ApiError> {
        let name = req.name.trim();
        if name.is_empty() {
            return Err(ApiError::Validation("Enter a title.".to_owned()));
        }
        if name.chars().count() > MAX_TITLE_CHARS {
            return Err(ApiError::Validation(format!(
                "Title must be at most {MAX_TITLE_CHARS} characters."
            )));
        }
        let language = req.language.trim();
        if !SUGGESTION_LANGUAGES
            .iter()
            .any(|(code, _)| *code == language)
        {
            return Err(ApiError::Validation(
                "Choose a supported written language.".to_owned(),
            ));
        }
        let author = req
            .author
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(a) = author
            && a.chars().count() > MAX_AUTHOR_CHARS
        {
            return Err(ApiError::Validation(format!(
                "Author must be at most {MAX_AUTHOR_CHARS} characters."
            )));
        }
        let region = req
            .region
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(r) = region
            && !SUGGESTION_REGIONS
                .iter()
                .any(|(code, _)| !code.is_empty() && *code == r)
        {
            return Err(ApiError::Validation(
                "Choose a supported region.".to_owned(),
            ));
        }
        for c in [
            req.character_count,
            req.main_chapter_count,
            req.extra_chapter_count,
        ]
        .into_iter()
        .flatten()
        {
            if c > MAX_COUNT_VALUE {
                return Err(ApiError::Validation(
                    "Count exceeds the maximum allowed value.".to_owned(),
                ));
            }
        }

        let (content_type, body) = if let Some(cover) = &req.cover {
            let (ct, bytes) =
                build_suggestion_multipart(req, name, language, author, region, cover)?;
            (ct, bytes)
        } else {
            let mut obj = serde_json::Map::new();
            obj.insert(
                "type".to_owned(),
                serde_json::Value::String(req.media_type.as_api_str().to_owned()),
            );
            obj.insert(
                "name".to_owned(),
                serde_json::Value::String(name.to_owned()),
            );
            obj.insert(
                "language".to_owned(),
                serde_json::Value::String(language.to_owned()),
            );
            if let Some(a) = author {
                obj.insert("author".to_owned(), serde_json::Value::String(a.to_owned()));
            }
            if let Some(r) = region {
                obj.insert("region".to_owned(), serde_json::Value::String(r.to_owned()));
            }
            if let Some(n) = req.character_count {
                obj.insert("characterCount".to_owned(), serde_json::Value::from(n));
            }
            if let Some(n) = req.main_chapter_count {
                obj.insert("mainChapterCount".to_owned(), serde_json::Value::from(n));
            }
            if let Some(n) = req.extra_chapter_count {
                obj.insert("extraChapterCount".to_owned(), serde_json::Value::from(n));
            }
            let bytes = serde_json::to_vec(&serde_json::Value::Object(obj))
                .map_err(|e| ApiError::Validation(e.to_string()))?;
            ("application/json".to_owned(), bytes)
        };

        let resp = self.call_with_auth("POST", "/suggestions", Some(&content_type), &body)?;
        serde_json::from_str(&resp.body).map_err(|_| {
            ApiError::Network("Unexpected suggestion response from LastingTales.".to_owned())
        })
    }
}

pub(crate) fn build_suggestion_multipart(
    req: &SuggestionRequest,
    name: &str,
    language: &str,
    author: Option<&str>,
    region: Option<&str>,
    cover: &PreparedCover,
) -> Result<(String, Vec<u8>), ApiError> {
    let mut rnd = [0u8; 12];
    let _ = getrandom::fill(&mut rnd);
    let mut boundary = String::from("----YeduLastingTales");
    for b in rnd {
        use std::fmt::Write as _;
        let _ = write!(boundary, "{b:02x}");
    }

    let mut body = Vec::with_capacity(cover.bytes.len() + 1024);
    let mut push_field = |field: &str, value: &str| {
        body.extend_from_slice(b"--");
        body.extend_from_slice(boundary.as_bytes());
        body.extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
        body.extend_from_slice(field.as_bytes());
        body.extend_from_slice(b"\"\r\n\r\n");
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    };

    push_field("type", req.media_type.as_api_str());
    push_field("name", name);
    push_field("language", language);
    if let Some(a) = author {
        push_field("author", a);
    }
    if let Some(r) = region {
        push_field("region", r);
    }
    if let Some(n) = req.character_count {
        push_field("characterCount", &n.to_string());
    }
    if let Some(n) = req.main_chapter_count {
        push_field("mainChapterCount", &n.to_string());
    }
    if let Some(n) = req.extra_chapter_count {
        push_field("extraChapterCount", &n.to_string());
    }

    body.extend_from_slice(b"--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"image\"; filename=\"");
    body.extend_from_slice(cover.filename.as_bytes());
    body.extend_from_slice(b"\"\r\nContent-Type: ");
    body.extend_from_slice(cover.content_type.as_bytes());
    body.extend_from_slice(b"\r\n\r\n");
    body.extend_from_slice(&cover.bytes);
    body.extend_from_slice(b"\r\n--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(b"--\r\n");

    if body.len() > MAX_MULTIPART_BYTES {
        return Err(ApiError::Validation(
            "The suggestion with its cover image is too large (over 300 KB).".to_owned(),
        ));
    }

    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

fn collapse_term(input: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for word in input.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lastingtales::auth::{TokenEndpoint, TokenError, TokenResponse, TokenStore};
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MemStore(Mutex<Option<String>>);
    impl TokenStore for MemStore {
        fn load(&self) -> Result<Option<String>, String> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn store(&self, t: &str) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(t.to_owned());
            Ok(())
        }
        fn clear(&self) -> Result<(), String> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    struct StubEndpoint {
        refreshes: AtomicUsize,
        fail: bool,
    }
    impl TokenEndpoint for StubEndpoint {
        fn exchange_code(&self, _: &str, _: &str) -> Result<TokenResponse, TokenError> {
            Ok(TokenResponse {
                access_token: "acc-initial".to_owned(),
                refresh_token: "ref-initial".to_owned(),
                expires_in: 3600,
            })
        }
        fn refresh(&self, _: &str) -> Result<TokenResponse, TokenError> {
            let n = self.refreshes.fetch_add(1, Ordering::SeqCst) + 1;
            if self.fail {
                return Err(TokenError::InvalidGrant);
            }
            Ok(TokenResponse {
                access_token: format!("acc-refreshed-{n}"),
                refresh_token: format!("ref-rotated-{n}"),
                expires_in: 3600,
            })
        }
    }

    struct MockTransport {
        responses: Mutex<VecDeque<HttpResponse>>,
        seen_auth: Mutex<Vec<String>>,
        seen_bodies: Mutex<Vec<(Option<String>, Vec<u8>)>>,
    }
    impl HttpTransport for MockTransport {
        fn send(&self, req: HttpRequest) -> Result<HttpResponse, String> {
            self.seen_auth.lock().unwrap().push(req.auth_header);
            self.seen_bodies
                .lock()
                .unwrap()
                .push((req.content_type, req.body));
            Ok(self.responses.lock().unwrap().pop_front().unwrap())
        }
    }

    fn make_client(
        responses: Vec<HttpResponse>,
        fail_refresh: bool,
    ) -> (Client, Arc<StubEndpoint>, Arc<MemStore>, Arc<MockTransport>) {
        let ep = Arc::new(StubEndpoint {
            refreshes: AtomicUsize::new(0),
            fail: fail_refresh,
        });
        let store = Arc::new(MemStore(Mutex::new(None)));
        let mgr = Arc::new(TokenManager::new(ep.clone(), store.clone()));
        mgr.complete_sign_in("code", "verifier").unwrap();
        let tr = Arc::new(MockTransport {
            responses: Mutex::new(VecDeque::from(responses)),
            seen_auth: Mutex::new(Vec::new()),
            seen_bodies: Mutex::new(Vec::new()),
        });
        let client = Client::new(mgr, tr.clone(), "https://example.test/api/v1".to_owned());
        (client, ep, store, tr)
    }

    #[test]
    fn retries_once_after_401_with_refreshed_token() {
        let (client, ep, store, tr) = make_client(
            vec![
                HttpResponse {
                    status: 401,
                    body: r#"{"error":{"code":"unauthorized","message":"Expired"}}"#.to_owned(),
                },
                HttpResponse {
                    status: 200,
                    body: r#"{"journeys":[]}"#.to_owned(),
                },
            ],
            false,
        );
        let journeys = client.list_journeys().unwrap();
        assert!(journeys.is_empty());
        assert_eq!(ep.refreshes.load(Ordering::SeqCst), 1);
        assert_eq!(store.load().unwrap().as_deref(), Some("ref-rotated-1"));
        assert_eq!(
            *tr.seen_auth.lock().unwrap(),
            vec!["Bearer acc-initial", "Bearer acc-refreshed-1"]
        );
    }

    #[test]
    fn signs_out_when_401_refresh_fails_invalid_grant() {
        let (client, _, store, _) = make_client(
            vec![HttpResponse {
                status: 401,
                body: r#"{"error":{"code":"unauthorized","message":"Revoked"}}"#.to_owned(),
            }],
            true,
        );
        let err = client.list_journeys().unwrap_err();
        assert_eq!(err, ApiError::Auth(AuthFailure::SessionEnded));
        assert_eq!(store.load().unwrap(), None);
    }

    #[test]
    fn parses_all_documented_error_codes() {
        let cases = [
            (
                404,
                r#"{"error":{"code":"journey_not_found","message":"Journey not found."}}"#,
                ApiErrorCode::JourneyNotFound,
            ),
            (
                404,
                r#"{"error":{"code":"media_not_found","message":"Title not found."}}"#,
                ApiErrorCode::MediaNotFound,
            ),
            (
                409,
                r#"{"error":{"code":"journey_not_open","message":"Closed"}}"#,
                ApiErrorCode::JourneyNotOpen,
            ),
            (
                409,
                r#"{"error":{"code":"progress_above_total","message":"Too high","total":1440}}"#,
                ApiErrorCode::ProgressAboveTotal { total: Some(1440) },
            ),
            (
                409,
                r#"{"error":{"code":"journey_already_open","message":"Open","journeyId":"jid-99"}}"#,
                ApiErrorCode::JourneyAlreadyOpen {
                    journey_id: "jid-99".to_owned(),
                },
            ),
            (
                409,
                r#"{"error":{"code":"count_below_progress","message":"Low","progress":110}}"#,
                ApiErrorCode::CountBelowProgress {
                    progress: Some(110),
                },
            ),
            (
                409,
                r#"{"error":{"code":"pending_limit_reached","message":"10 pending"}}"#,
                ApiErrorCode::PendingLimitReached,
            ),
            (
                422,
                r#"{"error":{"code":"invalid_request","message":"Bad"}}"#,
                ApiErrorCode::InvalidRequest,
            ),
            (
                429,
                r#"{"error":{"code":"monthly_limit_reached","message":"1000 limit"}}"#,
                ApiErrorCode::MonthlyLimitReached,
            ),
            (
                500,
                r#"{"error":{"code":"server_error","message":"Oops"}}"#,
                ApiErrorCode::ServerError,
            ),
        ];
        for (status, body, expected) in cases {
            match Client::parse_error(status, body) {
                ApiError::Remote { code, .. } => assert_eq!(code, expected),
                other => panic!("unexpected: {other:?}"),
            }
        }
    }

    #[test]
    fn journey_not_open_keeps_lastingtales_message_for_all_refused_calls() {
        const MSG: &str = "This journey is finished or dropped. Manage finished and dropped journeys on Lasting Tales.";
        let refusal = || HttpResponse {
            status: 409,
            body: format!(r#"{{"error":{{"code":"journey_not_open","message":"{MSG}"}}}}"#),
        };
        let (client, _, _, _) = make_client(vec![refusal(), refusal(), refusal()], false);
        let errors = [
            client
                .patch_journey(
                    "j-1",
                    &PatchJourneyRequest {
                        main_chapter_count: Some(Some(10)),
                        ..Default::default()
                    },
                )
                .unwrap_err(),
            client.post_progress("j-1", 3, None).unwrap_err(),
            client
                .finish_journey("j-1", &FinishJourneyRequest::default())
                .unwrap_err(),
        ];
        for err in errors {
            assert_eq!(
                err,
                ApiError::Remote {
                    status: 409,
                    code: ApiErrorCode::JourneyNotOpen,
                    message: MSG.to_owned(),
                }
            );
            assert_eq!(err.user_message(), MSG);
        }
    }

    #[test]
    fn patch_serializes_explicit_null_and_omits_unchanged() {
        let patch = PatchJourneyRequest {
            character_count: Some(None),
            main_chapter_count: Some(Some(1400)),
            extra_chapter_count: None,
        };
        let v: serde_json::Value = serde_json::to_value(&patch).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "characterCount": null,
                "mainChapterCount": 1400
            })
        );
    }

    #[test]
    fn journey_endpoints_parse_unified_counts_without_include_extras() {
        let journey_json = r#"{
            "journeyId": "0b1f6d3e-8f3a-4c1e-9d0a-2f6b1c7e5a40",
            "mediaId": "6c0e7a52-1b8d-4f5e-8a37-9f1d2c4b3e10",
            "title": "Lord of the Mysteries",
            "mediaType": "web_novel",
            "status": "in_progress",
            "startedOn": "2026-11-21",
            "progress": 87,
            "total": 1394,
            "characterCount": 4460000,
            "mainChapterCount": 1394,
            "extraChapterCount": 38
        }"#;
        let (client, _, _, _) = make_client(
            vec![
                HttpResponse {
                    status: 200,
                    body: format!(r#"{{"journeys":[{journey_json}]}}"#),
                },
                HttpResponse {
                    status: 201,
                    body: format!(r#"{{"journey":{journey_json}}}"#),
                },
                HttpResponse {
                    status: 200,
                    body: format!(r#"{{"journey":{journey_json}}}"#),
                },
            ],
            false,
        );

        let listed = client.list_journeys().unwrap();
        assert_eq!(listed.len(), 1);
        let started = client
            .start_journey("6c0e7a52-1b8d-4f5e-8a37-9f1d2c4b3e10")
            .unwrap();
        let patched = client
            .patch_journey(
                "0b1f6d3e-8f3a-4c1e-9d0a-2f6b1c7e5a40",
                &PatchJourneyRequest {
                    character_count: Some(None),
                    main_chapter_count: Some(Some(1394)),
                    extra_chapter_count: Some(Some(38)),
                },
            )
            .unwrap();

        for j in [&listed[0], &started, &patched] {
            assert_eq!(j.character_count, Some(4_460_000));
            assert_eq!(j.main_chapter_count, Some(1394));
            assert_eq!(j.extra_chapter_count, Some(38));
            assert_eq!(j.total, Some(1394));
        }
    }

    #[test]
    fn multipart_suggestion_encodes_fields_and_image_under_300kb() {
        let (client, _, _, tr) = make_client(
            vec![HttpResponse {
                status: 201,
                body: r#"{"id":"m-1","status":"pending","imageAdded":true}"#.to_owned(),
            }],
            false,
        );
        let req = SuggestionRequest {
            media_type: MediaType::WebNovel,
            name: "诡秘之主".to_owned(),
            language: "zh-Hans".to_owned(),
            author: Some("爱潜水的乌贼".to_owned()),
            region: Some("CN".to_owned()),
            character_count: Some(4_460_000),
            main_chapter_count: Some(1394),
            extra_chapter_count: Some(38),
            cover: Some(PreparedCover {
                bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
                filename: "cover.jpg",
                content_type: "image/jpeg",
                width: 100,
                height: 150,
            }),
        };
        let resp = client.suggest_title(&req).unwrap();
        assert_eq!(resp.id, "m-1");
        assert_eq!(resp.image_added, Some(true));
        let bodies = tr.seen_bodies.lock().unwrap();
        let (ct, raw) = &bodies[0];
        assert!(
            ct.as_deref()
                .unwrap()
                .starts_with("multipart/form-data; boundary=")
        );
        assert!(raw.len() < MAX_MULTIPART_BYTES);
        let text = String::from_utf8_lossy(raw);
        assert!(text.contains("name=\"type\"\r\n\r\nweb_novel"));
        assert!(text.contains("name=\"language\"\r\n\r\nzh-Hans"));
        assert!(text.contains("name=\"image\"; filename=\"cover.jpg\""));
    }

    #[test]
    fn finish_journey_sends_empty_object_when_fields_omitted() {
        let (client, _, _, tr) = make_client(
            vec![HttpResponse {
                status: 201,
                body: r#"{"eventId":"ev-empty"}"#.to_owned(),
            }],
            false,
        );
        let resp = client
            .finish_journey(
                "jid-1",
                &FinishJourneyRequest {
                    progress: None,
                    comment: Some("   ".to_owned()),
                    rating_half_stars: None,
                    review: Some("\n\t".to_owned()),
                },
            )
            .unwrap();
        assert_eq!(resp.event_id, "ev-empty");
        let bodies = tr.seen_bodies.lock().unwrap();
        let (ct, raw) = &bodies[0];
        assert_eq!(ct.as_deref(), Some("application/json"));
        let sent: serde_json::Value = serde_json::from_slice(raw).unwrap();
        assert_eq!(sent, serde_json::json!({}));
    }

    #[test]
    fn finish_journey_serializes_all_fields_and_half_star_rating() {
        let (client, _, _, tr) = make_client(
            vec![
                HttpResponse {
                    status: 201,
                    body: r#"{"eventId":"ev-1"}"#.to_owned(),
                },
                HttpResponse {
                    status: 201,
                    body: r#"{"eventId":"ev-2"}"#.to_owned(),
                },
            ],
            false,
        );
        let resp = client
            .finish_journey(
                "jid-1",
                &FinishJourneyRequest {
                    progress: Some(1440),
                    comment: Some("What an ending".to_owned()),
                    rating_half_stars: Some(9),
                    review: Some("Loved it.".to_owned()),
                },
            )
            .unwrap();
        assert_eq!(resp.event_id, "ev-1");

        let _ = client
            .finish_journey(
                "jid-1",
                &FinishJourneyRequest {
                    rating_half_stars: Some(10),
                    ..Default::default()
                },
            )
            .unwrap();

        let bodies = tr.seen_bodies.lock().unwrap();
        let sent1: serde_json::Value = serde_json::from_slice(&bodies[0].1).unwrap();
        assert_eq!(
            sent1,
            serde_json::json!({
                "progress": 1440,
                "comment": "What an ending",
                "rating": 4.5,
                "review": "Loved it."
            })
        );
        let sent2: serde_json::Value = serde_json::from_slice(&bodies[1].1).unwrap();
        assert_eq!(sent2, serde_json::json!({ "rating": 5 }));
    }

    #[test]
    fn finish_journey_validates_rating_and_review_length() {
        let (client, _, _, _) = make_client(vec![], false);
        assert!(matches!(
            client.finish_journey(
                "jid-1",
                &FinishJourneyRequest {
                    rating_half_stars: Some(0),
                    ..Default::default()
                }
            ),
            Err(ApiError::Validation(_))
        ));
        assert!(matches!(
            client.finish_journey(
                "jid-1",
                &FinishJourneyRequest {
                    rating_half_stars: Some(11),
                    ..Default::default()
                }
            ),
            Err(ApiError::Validation(_))
        ));
        assert!(matches!(
            client.finish_journey(
                "jid-1",
                &FinishJourneyRequest {
                    review: Some("a".repeat(MAX_REVIEW_CHARS + 1)),
                    ..Default::default()
                }
            ),
            Err(ApiError::Validation(_))
        ));
    }
}
