//! The GDI+ fallback needs a short-lived file for the shared current cover.
use crate::artwork::Cache;
use std::{
    io::Write,
    sync::{Arc, Weak, mpsc},
};
use tempfile::{NamedTempFile, TempPath};
use tokio::task::JoinHandle;

async fn download(raw: &str, cache: Arc<Cache>) -> Option<TempPath> {
    let (mime, bytes) = cache.get(raw).await?;
    if !matches!(mime, "image/jpeg" | "image/png") {
        return None;
    }
    let mut file = NamedTempFile::new().ok()?;
    file.write_all(&bytes).ok()?;
    Some(file.into_temp_path())
}

#[derive(Default)]
pub(super) struct Request {
    url: String,
    cache: Weak<Cache>,
    task: Option<JoinHandle<()>>,
    result: Option<mpsc::Receiver<TempPath>>,
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Request {
    pub fn update(&mut self, raw: &str, cache: &Arc<Cache>) -> bool {
        if self.url == raw && self.cache.as_ptr() == Arc::as_ptr(cache) {
            return false;
        }
        *self = Self {
            url: raw.to_owned(),
            cache: Arc::downgrade(cache),
            task: None,
            result: None,
        };
        if !raw.is_empty() {
            let (tx, rx) = mpsc::channel();
            self.result = Some(rx);
            let raw = self.url.clone();
            let cache = cache.clone();
            self.task = Some(tokio::spawn(async move {
                if let Some(file) = download(&raw, cache).await {
                    let _ = tx.send(file);
                }
            }));
        }
        true
    }

    pub fn take(&mut self) -> Option<TempPath> {
        match self.result.as_ref()?.try_recv() {
            Ok(file) => {
                self.result = None;
                Some(file)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.result = None;
                None
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}
