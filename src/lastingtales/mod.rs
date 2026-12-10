//! Toolkit-agnostic LastingTales reading-log integration core.
//!
//! Compiled only when the off-by-default Cargo feature `lastingtales` is enabled.
//!
//! - [`auth`]: OAuth 2.1 PKCE sign-in, loopback callback listener, and
//!   single-flight rotating refresh token management.
//! - [`api`]: Typed HTTP client for the six `/api/v1` endpoints.
//! - [`cover`]: Cover extraction and JPEG compression (`<= 250 KB`, `1..=4000 px`).
//! - [`store`]: Non-secret per-book links, chapter-pattern detection, and cached journeys.
//! - [`worker`]: Off-UI-thread network, listener, and credential operations.

pub const INTEGRATION_URL: &str = "https://lastingtales.vercel.app/integration";
pub const API_BASE: &str = "https://lastingtales.vercel.app/api/v1";
pub const AUTHORIZE_URL: &str = "https://jzcxypvivkjmlzkjswwl.supabase.co/auth/v1/oauth/authorize";
pub const TOKEN_URL: &str = "https://jzcxypvivkjmlzkjswwl.supabase.co/auth/v1/oauth/token";
pub const CLIENT_ID: &str = "97ce5a47-7777-481b-9aae-cb5844759eaf";
pub const DESKTOP_REDIRECT_PORT: u16 = 53682;
pub const DESKTOP_REDIRECT_PATH: &str = "/callback";
pub const DESKTOP_REDIRECT_URI: &str = "http://127.0.0.1:53682/callback";

pub mod api;
pub mod auth;
pub mod cover;
pub mod store;
pub mod worker;
