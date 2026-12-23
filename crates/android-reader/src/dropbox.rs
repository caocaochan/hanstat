//! Dropbox for this app: the desktop's client ([`hanstat_dict::dropbox_client`])
//! with the HTTP call and the notification of the Kotlin side.

use crate::sync_files::{SyncCloudError, SyncCloudFile};
use hanstat_dict::cloud::{self, Cloud, CloudFile, Span};
use hanstat_dict::dropbox_client::{Answer, Client, End, Host, Request};
use hanstat_dict::sync_files::cloud_dir;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, uniffi::Record)]
pub struct DropboxHeader {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DropboxAnswer {
    pub status: u16,
    pub body: Vec<u8>,
    /// The header `Retry-After`.
    pub retry_after: Option<u64>,
    /// The header `Date`.
    #[uniffi(default = None)]
    pub date: Option<String>,
}

/// What the client needs from the app.
#[uniffi::export(with_foreign)]
pub trait DropboxHost: Send + Sync {
    /// Any answer is fine, also an error of Dropbox. A failure: there was none.
    fn post(
        &self,
        url: String,
        headers: Vec<DropboxHeader>,
        body: Vec<u8>,
        seconds: u32,
        max: u64,
    ) -> Result<DropboxAnswer, SyncCloudError>;
    fn cancelled(&self) -> bool;
    fn progress(&self, sends: bool, what: String, done: u64, total: u64);
}

struct Phone(Arc<dyn DropboxHost>);

impl Host for Phone {
    fn post(&self, r: &Request) -> Result<Answer, String> {
        let headers = r.headers.iter().map(|(name, value)| DropboxHeader {
            name: (*name).to_owned(),
            value: value.clone(),
        });
        let a = self
            .0
            .post(
                r.url.clone(),
                headers.collect(),
                r.body.to_vec(),
                r.seconds.min(3_600) as u32,
                r.max,
            )
            .map_err(|e| e.to_string())?;
        Ok(Answer {
            status: a.status,
            body: a.body,
            retry_after: a.retry_after,
            date: a.date,
        })
    }

    fn cancelled(&self) -> bool {
        self.0.cancelled()
    }

    fn progress(&self, sends: bool, what: &str, done: u64, total: u64) {
        self.0.progress(sends, what.to_owned(), done, total);
    }
}

/// Why a whole sync has to stop.
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum DropboxEnd {
    Cancelled,
    SignIn,
    Offline,
}

/// The place of a file in a group of files, for the progress.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DropboxSpan {
    pub what: String,
    pub before: u64,
    pub total: u64,
}

impl DropboxSpan {
    fn span(&self) -> Span<'_> {
        Span {
            what: &self.what,
            before: self.before,
            total: self.total,
        }
    }
}

/// A Dropbox account for one sync.
#[derive(uniffi::Object)]
pub struct Dropbox {
    pub(crate) client: Client,
    dir: PathBuf,
}

fn failed(detail: String) -> SyncCloudError {
    SyncCloudError::Failed { detail }
}

pub(crate) fn out(f: CloudFile) -> SyncCloudFile {
    SyncCloudFile {
        path: f.path,
        bytes: f.bytes,
        hash: f.hash,
        server_ms: f.server_ms,
        client_ms: f.client_ms,
    }
}

#[uniffi::export]
impl Dropbox {
    /// `files`: the app's files folder.
    #[uniffi::constructor]
    pub fn new(host: Arc<dyn DropboxHost>, refresh_token: String, files: String) -> Self {
        Self {
            client: Client::new(Arc::new(Phone(host)), &refresh_token),
            dir: cloud_dir(Path::new(&files)),
        }
    }

    pub fn ended(&self) -> Option<DropboxEnd> {
        self.client.ended().map(|e| match e {
            End::Cancelled => DropboxEnd::Cancelled,
            End::SignIn => DropboxEnd::SignIn,
            End::Offline => DropboxEnd::Offline,
        })
    }

    pub fn clock_warning(&self) -> Option<String> {
        self.client.clock_warning()
    }

    pub fn sign_in(&self) -> Result<(), SyncCloudError> {
        self.client.sign_in().map_err(failed)
    }

    /// Whose account it is.
    pub fn account(&self) -> Option<String> {
        self.client.account()
    }

    /// The files in a folder. One that is not there has none.
    pub fn list(
        &self,
        folder: String,
        recursive: bool,
    ) -> Result<Vec<SyncCloudFile>, SyncCloudError> {
        let files = self.client.list_all(&folder, recursive).map_err(failed)?;
        Ok(files.into_iter().map(out).collect())
    }

    pub fn get(&self, path: String, max: u64) -> Result<Vec<u8>, SyncCloudError> {
        self.client.get(&path, max).map_err(failed)
    }

    pub fn put(&self, path: String, data: Vec<u8>) -> Result<(), SyncCloudError> {
        self.client.put(&path, &data).map_err(failed)
    }

    pub fn delete(&self, path: String) -> Result<(), SyncCloudError> {
        self.client.delete(&path).map_err(failed)
    }

    /// False if there is a file at the new place already.
    pub fn rename(&self, from: String, to: String) -> Result<bool, SyncCloudError> {
        self.client.rename(&from, &to).map_err(failed)
    }

    /// Goes on where an upload of the same file broke off.
    pub fn upload(
        &self,
        path: String,
        from: String,
        span: DropboxSpan,
    ) -> Result<(), SyncCloudError> {
        let from = Path::new(&from);
        cloud::upload(&self.client, &self.dir, &path, from, 0, span.span()).map_err(failed)
    }

    /// Goes on where a download of the same file broke off, and checks it.
    /// `to` has to be in the app's files folder.
    pub fn download(
        &self,
        file: SyncCloudFile,
        to: String,
        span: DropboxSpan,
    ) -> Result<(), SyncCloudError> {
        let file = CloudFile {
            path: file.path,
            bytes: file.bytes,
            hash: file.hash,
            server_ms: file.server_ms,
            client_ms: file.client_ms,
        };
        let to = Path::new(&to);
        cloud::download(&self.client, &self.dir, &file, to, span.span()).map_err(failed)
    }
}
