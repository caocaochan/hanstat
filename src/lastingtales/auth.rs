//! LastingTales OAuth 2.1 PKCE sign-in, loopback listener, and single-flight
//! rotating refresh token management.
//!
//! Refresh tokens are kept only in the OS credential store (Windows Credential
//! Manager `Yedu/LastingTales`, macOS Keychain, Linux Secret Service). Access
//! tokens live in memory only. Tokens, codes, and PKCE verifiers are never
//! logged or written to disk.

use super::{
    AUTHORIZE_URL, CLIENT_ID, DESKTOP_REDIRECT_PATH, DESKTOP_REDIRECT_PORT, DESKTOP_REDIRECT_URI,
    TOKEN_URL,
};
use crate::secret::Slot;
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

/// Refresh access tokens when within this window of expiring.
const REFRESH_MARGIN: Duration = Duration::from_secs(60);

/// How long to wait for the browser OAuth callback before timing out.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// RFC 3986 query-component encoding set (everything except unreserved chars).
const QUERY_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'!')
    .add(b'"')
    .add(b'#')
    .add(b'$')
    .add(b'%')
    .add(b'&')
    .add(b'\'')
    .add(b'(')
    .add(b')')
    .add(b'*')
    .add(b'+')
    .add(b',')
    .add(b'/')
    .add(b':')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

/// OS credential store slot for the LastingTales refresh token.
/// `file` is empty so Windows never writes any token file to disk.
pub const REFRESH_TOKEN_SLOT: Slot = Slot {
    what: "LastingTales refresh token",
    target: "Yedu/LastingTales",
    file: "",
    entropy: b"",
    service: "hanstat: LastingTales",
    account: "lastingtales-refresh",
    purpose: "lastingtales-refresh",
    label: "Yedu: LastingTales refresh token",
};

/// RFC 4648 URL-safe base64 without padding.
pub fn base64url_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
    }
    out
}

pub fn encode_query_component(value: &str) -> String {
    utf8_percent_encode(value, QUERY_ENCODE_SET).to_string()
}

/// Ephemeral PKCE verifier/challenge and CSRF state for one sign-in attempt.
pub struct PkcePair {
    pub code_verifier: String,
    pub code_challenge: String,
    pub state: String,
}

impl fmt::Debug for PkcePair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PkcePair")
            .field("code_verifier", &"<redacted>")
            .field("code_challenge", &"<redacted>")
            .field("state", &"<redacted>")
            .finish()
    }
}

impl PkcePair {
    pub fn generate() -> Result<Self, String> {
        let mut verifier_raw = [0u8; 32];
        let mut state_raw = [0u8; 24];
        getrandom::fill(&mut verifier_raw)
            .map_err(|e| format!("Could not generate PKCE verifier: {e}"))?;
        getrandom::fill(&mut state_raw)
            .map_err(|e| format!("Could not generate OAuth state: {e}"))?;
        let code_verifier = base64url_no_pad(&verifier_raw);
        let code_challenge = Self::challenge_for(&code_verifier);
        let state = base64url_no_pad(&state_raw);
        Ok(Self {
            code_verifier,
            code_challenge,
            state,
        })
    }

    pub fn challenge_for(verifier: &str) -> String {
        base64url_no_pad(&Sha256::digest(verifier.as_bytes()))
    }

    pub fn authorize_url(&self) -> String {
        format!(
            "{AUTHORIZE_URL}?response_type=code&client_id={}&redirect_uri={}&state={}&code_challenge={}&code_challenge_method=S256",
            encode_query_component(CLIENT_ID),
            encode_query_component(DESKTOP_REDIRECT_URI),
            encode_query_component(&self.state),
            encode_query_component(&self.code_challenge),
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CallbackOutcome {
    Code(String),
    Denied,
    StateMismatch,
    Error(String),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CallbackHttp {
    Ignore,
    Handled {
        outcome: CallbackOutcome,
        status: &'static str,
        html: &'static str,
    },
}

const HTML_CONNECTED: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Yedu</title></head><body style=\"font-family:sans-serif;padding:2rem\"><h2>Yedu is connected to LastingTales.</h2><p>You can close this tab.</p></body></html>";
const HTML_DENIED: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Yedu</title></head><body style=\"font-family:sans-serif;padding:2rem\"><h2>LastingTales wasn't connected.</h2><p>You can close this tab.</p></body></html>";
const HTML_STATE_MISMATCH: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Yedu</title></head><body style=\"font-family:sans-serif;padding:2rem\"><h2>Sign-in verification failed.</h2><p>The state parameter did not match. Return to Yedu and try again.</p></body></html>";
const HTML_ERROR: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Yedu</title></head><body style=\"font-family:sans-serif;padding:2rem\"><h2>Sign-in could not be completed.</h2><p>Return to Yedu and try again.</p></body></html>";

fn parse_query(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let decode = |s: &str| {
            let plus = s.replace('+', " ");
            percent_decode_str(&plus).decode_utf8_lossy().into_owned()
        };
        map.insert(decode(k), decode(v));
    }
    map
}

fn states_equal(expected: &str, actual: &str) -> bool {
    expected.len() == actual.len() && bool::from(expected.as_bytes().ct_eq(actual.as_bytes()))
}

pub(crate) fn parse_callback_request(request_line: &str, expected_state: &str) -> CallbackHttp {
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" {
        return CallbackHttp::Ignore;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != DESKTOP_REDIRECT_PATH {
        return CallbackHttp::Ignore;
    }
    let params = parse_query(query);
    if let Some(got_state) = params.get("state")
        && !states_equal(expected_state, got_state)
    {
        return CallbackHttp::Handled {
            outcome: CallbackOutcome::StateMismatch,
            status: "400 Bad Request",
            html: HTML_STATE_MISMATCH,
        };
    }
    if let Some(err) = params.get("error") {
        if err == "access_denied" {
            return CallbackHttp::Handled {
                outcome: CallbackOutcome::Denied,
                status: "200 OK",
                html: HTML_DENIED,
            };
        }
        let desc = params
            .get("error_description")
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Sign-in failed ({err})."));
        return CallbackHttp::Handled {
            outcome: CallbackOutcome::Error(desc),
            status: "400 Bad Request",
            html: HTML_ERROR,
        };
    }
    let Some(got_state) = params.get("state") else {
        return CallbackHttp::Handled {
            outcome: CallbackOutcome::StateMismatch,
            status: "400 Bad Request",
            html: HTML_STATE_MISMATCH,
        };
    };
    if !states_equal(expected_state, got_state) {
        return CallbackHttp::Handled {
            outcome: CallbackOutcome::StateMismatch,
            status: "400 Bad Request",
            html: HTML_STATE_MISMATCH,
        };
    }
    match params
        .get("code")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        Some(code) => CallbackHttp::Handled {
            outcome: CallbackOutcome::Code(code.to_owned()),
            status: "200 OK",
            html: HTML_CONNECTED,
        },
        None => CallbackHttp::Handled {
            outcome: CallbackOutcome::Error("Missing authorization code in callback.".to_owned()),
            status: "400 Bad Request",
            html: HTML_ERROR,
        },
    }
}

/// Bind the single registered loopback return address (`127.0.0.1:53682`).
/// Never picks another port: Supabase rejects any unregistered port.
pub fn bind_loopback() -> Result<TcpListener, String> {
    bind_loopback_port(DESKTOP_REDIRECT_PORT)
}

pub(crate) fn bind_loopback_port(port: u16) -> Result<TcpListener, String> {
    let addr = SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 1), port);
    TcpListener::bind(addr).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            format!("Another program is using port {port}. Close it and try again.")
        } else {
            format!("Could not listen on 127.0.0.1:{port}: {e}")
        }
    })
}

/// Wait on `listener` for `GET /callback?...`, ignoring unrelated requests
/// such as `/favicon.ico`, until `timeout` expires or `cancel` becomes true.
pub fn wait_for_callback(
    listener: TcpListener,
    expected_state: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<CallbackOutcome, String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Could not configure loopback listener: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Sign-in cancelled.".to_owned());
        }
        if Instant::now() >= deadline {
            return Err("Sign-in timed out. Try again.".to_owned());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                let mut reader = BufReader::new(&stream);
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() {
                    continue;
                }
                match parse_callback_request(&request_line, expected_state) {
                    CallbackHttp::Ignore => {
                        let _ = stream.write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        let _ = stream.flush();
                    }
                    CallbackHttp::Handled {
                        outcome,
                        status,
                        html,
                    } => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                            html.len()
                        );
                        let _ = stream.flush();
                        return Ok(outcome);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                return Err(format!("Loopback listener failed: {e}"));
            }
        }
    }
}

/// Token response from Supabase OAuth 2.1 token endpoint.
#[derive(Clone)]
pub struct TokenResponse {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: u64,
}

impl fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenResponse")
            .field("access_token", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// `invalid_grant` or `400`/`401` from the token endpoint: session ended.
    InvalidGrant,
    /// Temporary network or server error; do not discard the stored token.
    Transient(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthFailure {
    NotConnected,
    SessionEnded,
    Transient(String),
}

impl AuthFailure {
    pub fn user_message(&self) -> String {
        match self {
            Self::NotConnected => "Connect your LastingTales account first.".to_owned(),
            Self::SessionEnded => {
                "Your LastingTales connection has ended. Connect again.".to_owned()
            }
            Self::Transient(msg) => msg.clone(),
        }
    }
}

/// Persists the long-lived refresh token securely.
pub trait TokenStore: Send + Sync {
    fn load(&self) -> Result<Option<String>, String>;
    fn store(&self, refresh_token: &str) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

pub struct CredentialTokenStore;

impl TokenStore for CredentialTokenStore {
    fn load(&self) -> Result<Option<String>, String> {
        REFRESH_TOKEN_SLOT.load()
    }

    fn store(&self, refresh_token: &str) -> Result<(), String> {
        REFRESH_TOKEN_SLOT.store(refresh_token)
    }

    fn clear(&self) -> Result<(), String> {
        REFRESH_TOKEN_SLOT.store("")
    }
}

/// Calls Supabase's OAuth 2.1 token endpoint.
pub trait TokenEndpoint: Send + Sync {
    fn exchange_code(&self, code: &str, code_verifier: &str) -> Result<TokenResponse, TokenError>;
    fn refresh(&self, refresh_token: &str) -> Result<TokenResponse, TokenError>;
}

#[derive(Deserialize)]
struct RawTokenResponse {
    access_token: String,
    refresh_token: String,
    #[serde(default = "default_expires_in")]
    expires_in: u64,
}

fn default_expires_in() -> u64 {
    3600
}

#[derive(Deserialize)]
struct RawOAuthError {
    error: Option<String>,
    error_description: Option<String>,
}

pub struct LiveTokenEndpoint {
    agent: ureq::Agent,
}

impl LiveTokenEndpoint {
    pub fn new() -> Self {
        let cfg = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(cfg),
        }
    }

    fn post_form(&self, body: &str) -> Result<TokenResponse, TokenError> {
        let mut resp = self
            .agent
            .post(TOKEN_URL)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .send(body)
            .map_err(|e| {
                TokenError::Transient(format!("Could not reach LastingTales auth: {e}"))
            })?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        if (200..300).contains(&status) {
            let parsed: RawTokenResponse = serde_json::from_str(&text).map_err(|_| {
                TokenError::Transient("Unexpected response from LastingTales auth.".to_owned())
            })?;
            let access_token = parsed.access_token.trim().to_owned();
            let refresh_token = parsed.refresh_token.trim().to_owned();
            if access_token.is_empty() || refresh_token.is_empty() {
                return Err(TokenError::Transient(
                    "Incomplete token response from LastingTales auth.".to_owned(),
                ));
            }
            return Ok(TokenResponse {
                access_token,
                refresh_token,
                expires_in: parsed.expires_in,
            });
        }
        let oauth_err = serde_json::from_str::<RawOAuthError>(&text).ok();
        let is_invalid_grant = status == 400
            || status == 401
            || oauth_err
                .as_ref()
                .and_then(|e| e.error.as_deref())
                .is_some_and(|c| c == "invalid_grant");
        if is_invalid_grant {
            return Err(TokenError::InvalidGrant);
        }
        let detail = oauth_err
            .and_then(|e| e.error_description.or(e.error))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("LastingTales auth returned HTTP {status}."));
        Err(TokenError::Transient(detail))
    }
}

impl Default for LiveTokenEndpoint {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenEndpoint for LiveTokenEndpoint {
    fn exchange_code(&self, code: &str, code_verifier: &str) -> Result<TokenResponse, TokenError> {
        let body = format!(
            "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
            encode_query_component(code),
            encode_query_component(DESKTOP_REDIRECT_URI),
            encode_query_component(CLIENT_ID),
            encode_query_component(code_verifier),
        );
        self.post_form(&body)
    }

    fn refresh(&self, refresh_token: &str) -> Result<TokenResponse, TokenError> {
        let body = format!(
            "grant_type=refresh_token&refresh_token={}&client_id={}",
            encode_query_component(refresh_token),
            encode_query_component(CLIENT_ID),
        );
        self.post_form(&body)
    }
}

struct MemoryState {
    access_token: Option<String>,
    expires_at: Option<Instant>,
    refreshing: bool,
    generation: u64,
    connected: bool,
}

/// Manages in-memory access tokens and single-flight rotating refreshes.
pub struct TokenManager {
    state: Mutex<MemoryState>,
    cond: Condvar,
    endpoint: Arc<dyn TokenEndpoint>,
    store: Arc<dyn TokenStore>,
}

impl TokenManager {
    pub fn live() -> Self {
        Self::new(
            Arc::new(LiveTokenEndpoint::new()),
            Arc::new(CredentialTokenStore),
        )
    }

    pub fn new(endpoint: Arc<dyn TokenEndpoint>, store: Arc<dyn TokenStore>) -> Self {
        Self {
            state: Mutex::new(MemoryState {
                access_token: None,
                expires_at: None,
                refreshing: false,
                generation: 0,
                connected: false,
            }),
            cond: Condvar::new(),
            endpoint,
            store,
        }
    }

    /// Check the credential store once (off the UI thread) to learn whether a
    /// refresh token is saved from a prior session.
    pub fn probe_stored_session(&self) -> Result<bool, String> {
        let has = self.store.load()?.is_some();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.connected = has;
        Ok(has)
    }

    #[cfg(test)]
    pub fn is_connected(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .connected
    }

    /// Exchange an authorization code + PKCE verifier and persist the refresh token.
    pub fn complete_sign_in(&self, code: &str, code_verifier: &str) -> Result<(), String> {
        let tokens = self
            .endpoint
            .exchange_code(code, code_verifier)
            .map_err(|e| match e {
                TokenError::InvalidGrant => {
                    "Sign-in code was rejected or expired. Try connecting again.".to_owned()
                }
                TokenError::Transient(msg) => msg,
            })?;
        self.store.store(&tokens.refresh_token)?;
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.access_token = Some(tokens.access_token);
        s.expires_at = Some(Instant::now() + Duration::from_secs(tokens.expires_in));
        s.generation = s.generation.saturating_add(1);
        s.connected = true;
        Ok(())
    }

    /// Clear stored and in-memory tokens.
    pub fn disconnect(&self) -> Result<(), String> {
        let res = self.store.clear();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.access_token = None;
        s.expires_at = None;
        s.connected = false;
        s.generation = s.generation.saturating_add(1);
        res
    }

    /// Return a valid `(access_token, generation)`, refreshing proactively if
    /// missing or within 60 seconds of expiry.
    pub fn get_valid_token(&self) -> Result<(String, u64), AuthFailure> {
        self.ensure_token(None)
    }

    /// Force a single-flight refresh after receiving `401` on `failed_generation`.
    pub fn refresh_after_401(&self, failed_generation: u64) -> Result<(String, u64), AuthFailure> {
        self.ensure_token(Some(failed_generation))
    }

    fn ensure_token(&self, min_generation: Option<u64>) -> Result<(String, u64), AuthFailure> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let now = Instant::now();
            let gen_ok = min_generation.is_none_or(|failed| s.generation > failed);
            if gen_ok
                && let (Some(tok), Some(exp)) = (&s.access_token, s.expires_at)
                && exp > now + REFRESH_MARGIN
            {
                return Ok((tok.clone(), s.generation));
            }
            if !s.connected {
                return Err(AuthFailure::NotConnected);
            }
            if s.refreshing {
                s = self.cond.wait(s).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            s.refreshing = true;
            break;
        }
        drop(s);

        // Ensure `refreshing` is always cleared and waiters notified even on early error.
        struct RefreshGuard<'a>(&'a TokenManager);
        impl Drop for RefreshGuard<'_> {
            fn drop(&mut self) {
                let mut s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
                s.refreshing = false;
                self.0.cond.notify_all();
            }
        }
        let _guard = RefreshGuard(self);

        let stored = match self.store.load() {
            Ok(Some(tok)) if !tok.trim().is_empty() => tok,
            Ok(_) => {
                let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
                s.access_token = None;
                s.expires_at = None;
                s.connected = false;
                return Err(AuthFailure::NotConnected);
            }
            Err(e) => return Err(AuthFailure::Transient(e)),
        };

        match self.endpoint.refresh(&stored) {
            Ok(tokens) => {
                // Save the rotated refresh token immediately before using the new access token.
                if let Err(e) = self.store.store(&tokens.refresh_token) {
                    return Err(AuthFailure::Transient(e));
                }
                let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
                s.access_token = Some(tokens.access_token.clone());
                s.expires_at = Some(Instant::now() + Duration::from_secs(tokens.expires_in));
                s.generation = s.generation.saturating_add(1);
                s.connected = true;
                Ok((tokens.access_token, s.generation))
            }
            Err(TokenError::InvalidGrant) => {
                let _ = self.store.clear();
                let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
                s.access_token = None;
                s.expires_at = None;
                s.connected = false;
                s.generation = s.generation.saturating_add(1);
                Err(AuthFailure::SessionEnded)
            }
            Err(TokenError::Transient(msg)) => Err(AuthFailure::Transient(msg)),
        }
    }

    #[cfg(test)]
    pub(crate) fn force_expiry_for_test(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.expires_at = Some(Instant::now() - Duration::from_secs(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn pkce_rfc7636_vector_and_format() {
        // RFC 7636 Appendix B test vector.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(PkcePair::challenge_for(verifier), expected);

        let pair = PkcePair::generate().unwrap();
        assert_eq!(pair.code_verifier.len(), 43);
        assert!(
            pair.code_verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'))
        );
        assert!(!pair.code_verifier.contains('='));
        assert!(!pair.code_challenge.contains('='));
        assert!(pair.state.len() >= 22);
        let url = pair.authorize_url();
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A53682%2Fcallback"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains(CLIENT_ID));
        assert!(!format!("{pair:?}").contains(&pair.code_verifier));
    }

    #[test]
    fn callback_parsing_handles_code_deny_wrong_state_and_favicon() {
        let st = "expected-state-123";
        assert_eq!(
            parse_callback_request("GET /favicon.ico HTTP/1.1", st),
            CallbackHttp::Ignore
        );
        match parse_callback_request(
            "GET /callback?code=abc123&state=expected-state-123 HTTP/1.1",
            st,
        ) {
            CallbackHttp::Handled {
                outcome: CallbackOutcome::Code(c),
                ..
            } => assert_eq!(c, "abc123"),
            other => panic!("unexpected: {other:?}"),
        }
        match parse_callback_request("GET /callback?code=abc123&state=wrong-state HTTP/1.1", st) {
            CallbackHttp::Handled {
                outcome: CallbackOutcome::StateMismatch,
                ..
            } => {}
            other => panic!("unexpected: {other:?}"),
        }
        match parse_callback_request(
            "GET /callback?error=access_denied&state=expected-state-123 HTTP/1.1",
            st,
        ) {
            CallbackHttp::Handled {
                outcome: CallbackOutcome::Denied,
                ..
            } => {}
            other => panic!("unexpected: {other:?}"),
        }
        match parse_callback_request("GET /callback?error=access_denied HTTP/1.1", st) {
            CallbackHttp::Handled {
                outcome: CallbackOutcome::Denied,
                ..
            } => {}
            other => panic!("unexpected: {other:?}"),
        }
    }

    struct MemStore(Mutex<Option<String>>);
    impl TokenStore for MemStore {
        fn load(&self) -> Result<Option<String>, String> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn store(&self, refresh_token: &str) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(refresh_token.to_owned());
            Ok(())
        }
        fn clear(&self) -> Result<(), String> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    struct CountingEndpoint {
        refreshes: AtomicUsize,
        fail_invalid: AtomicBool,
    }
    impl TokenEndpoint for CountingEndpoint {
        fn exchange_code(&self, _code: &str, _verifier: &str) -> Result<TokenResponse, TokenError> {
            Ok(TokenResponse {
                access_token: "acc-0".to_owned(),
                refresh_token: "ref-0".to_owned(),
                expires_in: 3600,
            })
        }
        fn refresh(&self, refresh_token: &str) -> Result<TokenResponse, TokenError> {
            std::thread::sleep(Duration::from_millis(60));
            let n = self.refreshes.fetch_add(1, Ordering::SeqCst) + 1;
            if self.fail_invalid.load(Ordering::SeqCst) {
                return Err(TokenError::InvalidGrant);
            }
            Ok(TokenResponse {
                access_token: format!("acc-{n}"),
                refresh_token: format!("{refresh_token}->ref-{n}"),
                expires_in: 3600,
            })
        }
    }

    #[test]
    fn parallel_refresh_runs_exactly_once_and_rotates() {
        let ep = Arc::new(CountingEndpoint {
            refreshes: AtomicUsize::new(0),
            fail_invalid: AtomicBool::new(false),
        });
        let store = Arc::new(MemStore(Mutex::new(None)));
        let mgr = Arc::new(TokenManager::new(ep.clone(), store.clone()));
        mgr.complete_sign_in("code", "verifier").unwrap();
        mgr.force_expiry_for_test();

        let mut handles = Vec::new();
        for _ in 0..8 {
            let m = mgr.clone();
            handles.push(std::thread::spawn(move || m.get_valid_token().unwrap()));
        }
        let tokens: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(ep.refreshes.load(Ordering::SeqCst), 1);
        for (tok, _) in tokens {
            assert_eq!(tok, "acc-1");
        }
        assert_eq!(store.load().unwrap().as_deref(), Some("ref-0->ref-1"));
    }

    #[test]
    fn invalid_grant_clears_stored_tokens() {
        let ep = Arc::new(CountingEndpoint {
            refreshes: AtomicUsize::new(0),
            fail_invalid: AtomicBool::new(true),
        });
        let store = Arc::new(MemStore(Mutex::new(Some("old-ref".to_owned()))));
        let mgr = TokenManager::new(ep, store.clone());
        assert!(mgr.probe_stored_session().unwrap());

        assert_eq!(mgr.get_valid_token(), Err(AuthFailure::SessionEnded));
        assert!(!mgr.is_connected());
        assert_eq!(store.load().unwrap(), None);
    }

    #[test]
    fn port_busy_returns_clear_error() {
        let occupied =
            TcpListener::bind(SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 1), 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        let err = bind_loopback_port(port).unwrap_err();
        assert_eq!(
            err,
            format!("Another program is using port {port}. Close it and try again.")
        );
    }
}
