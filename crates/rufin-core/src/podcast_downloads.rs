//! muSE: episodes kept on this device, to play offline, as muSE's other apps keep them: a download
//! by hand, new episodes of the shows you follow when that is on, and played ones deleted once
//! playback has moved on when that is on. Where they go is muSE's own setting (on Android, the
//! phone or the SD card), apart from Rufin's music download folder.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::warn;

use crate::podcasts::PodcastOwner;

const SETTINGS: &str = "download-settings.json";
const RECORDS: &str = "downloads.json";
/// How many of a show's newest episodes "Download new episodes" takes at once, so following a
/// show or a long gap does not download its whole back catalogue.
const NEW_AT_ONCE: usize = 3;

/// Downloads for Settings.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
#[serde(default)]
pub struct DownloadSettings {
    /// Where episodes are kept; empty is muSE's own folder.
    pub folder: String,
    pub download_new: bool,
    pub delete_played: bool,
}

/// What is kept, for Settings.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
pub struct DownloadUsage {
    pub episodes: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct Record {
    file: PathBuf,
    bytes: u64,
}

pub struct PodcastDownloads {
    folder: PathBuf,
    settings: Mutex<DownloadSettings>,
    records: Mutex<HashMap<String, Record>>,
    /// Downloads under way, by episode key, with how far they are in percent.
    active: Mutex<HashMap<String, u8>>,
}

impl PodcastDownloads {
    pub(crate) fn new(folder: &Path) -> Self {
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).ok();
        Self {
            folder: folder.to_path_buf(),
            settings: Mutex::new(read(SETTINGS).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()),
            records: Mutex::new(read(RECORDS).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()),
            active: Mutex::default(),
        }
    }

    fn save_records(&self, records: &HashMap<String, Record>) {
        write(&self.folder.join(RECORDS), records);
    }

    /// The folder episodes go to now.
    fn target(&self) -> PathBuf {
        let folder = lock(&self.settings).folder.clone();
        if folder.trim().is_empty() {
            self.folder.join("downloads")
        } else {
            PathBuf::from(folder)
        }
    }

    /// The file an episode is kept in, while it is there.
    pub(crate) fn file(&self, key: &str) -> Option<PathBuf> {
        lock(&self.records).get(key).map(|record| record.file.clone()).filter(|file| file.is_file())
    }

    pub(crate) fn progress(&self, key: &str) -> Option<u8> {
        lock(&self.active).get(key).copied()
    }
}

impl PodcastOwner {
    pub fn download_settings(&self) -> DownloadSettings {
        lock(&self.downloads.settings).clone()
    }

    /// Saves Settings' choices. A new folder takes the next downloads; ones already kept stay
    /// where they are.
    pub fn set_download_settings(&self, settings: DownloadSettings) {
        write(&self.downloads.folder.join(SETTINGS), &settings);
        *lock(&self.downloads.settings) = settings;
        self.changed();
    }

    pub fn download_usage(&self) -> DownloadUsage {
        let records = lock(&self.downloads.records);
        DownloadUsage {
            episodes: u32::try_from(records.values().filter(|record| record.file.is_file()).count()).unwrap_or(u32::MAX),
            bytes: records.values().map(|record| record.bytes).sum(),
        }
    }

    /// Downloads an episode to keep, then plays it from the file.
    pub fn download(self: &Arc<Self>, key: &str) -> Result<(), String> {
        let (_, episode) = self.find(key).ok_or("The episode is gone")?;
        if self.downloads.file(key).is_some() || self.downloads.progress(key).is_some() {
            return Ok(());
        }
        lock(&self.downloads.active).insert(key.to_owned(), 0);
        self.changed();
        let (owner, key) = (Arc::clone(self), key.to_owned());
        self.runtime.spawn(async move {
            let result = owner.fetch(&key, &episode.audio_url).await;
            lock(&owner.downloads.active).remove(&key);
            if let Err(error) = result {
                warn!(%error, "could not download the episode");
            }
            owner.changed();
        });
        Ok(())
    }

    async fn fetch(&self, key: &str, url: &str) -> Result<(), String> {
        let folder = self.downloads.target();
        tokio::fs::create_dir_all(&folder).await.map_err(|error| error.to_string())?;
        let mut response = self
            .client
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| error.without_url().to_string())?;
        let total = response.content_length().unwrap_or(0);
        let file = folder.join(file_name(key, url, response.headers()));
        let part = file.with_extension("part");
        let mut out = tokio::fs::File::create(&part).await.map_err(|error| error.to_string())?;
        let mut written: u64 = 0;
        let mut shown = 0u8;
        while let Some(chunk) = response.chunk().await.map_err(|error| error.without_url().to_string())? {
            tokio::io::AsyncWriteExt::write_all(&mut out, &chunk).await.map_err(|error| error.to_string())?;
            written += chunk.len() as u64;
            if total > 0 {
                let percent = u8::try_from((written * 100 / total).min(99)).unwrap_or(99);
                // Pages redraw every 5%, not every chunk.
                if percent >= shown + 5 {
                    shown = percent;
                    lock(&self.downloads.active).insert(key.to_owned(), percent);
                    self.changed();
                }
            }
        }
        tokio::io::AsyncWriteExt::flush(&mut out).await.map_err(|error| error.to_string())?;
        drop(out);
        tokio::fs::rename(&part, &file).await.map_err(|error| error.to_string())?;
        let mut records = lock(&self.downloads.records);
        records.insert(key.to_owned(), Record { file, bytes: written });
        self.downloads.save_records(&records);
        Ok(())
    }

    /// Deletes an episode's file; it plays from the show's server again.
    pub fn remove_download(&self, key: &str) {
        let removed = {
            let mut records = lock(&self.downloads.records);
            let removed = records.remove(key);
            if removed.is_some() {
                self.downloads.save_records(&records);
            }
            removed
        };
        if let Some(record) = removed {
            let _ = std::fs::remove_file(record.file);
            self.changed();
        }
    }

    /// Deletes every kept episode.
    pub fn remove_all_downloads(&self) {
        let records = std::mem::take(&mut *lock(&self.downloads.records));
        for record in records.values() {
            let _ = std::fs::remove_file(&record.file);
        }
        self.downloads.save_records(&HashMap::new());
        self.changed();
    }

    /// "Download new episodes": the newest of `fresh`, the episodes a refresh of a followed show
    /// found that it did not list before.
    pub(crate) fn download_new(self: &Arc<Self>, fresh: &[String]) {
        if !lock(&self.downloads.settings).download_new {
            return;
        }
        for key in fresh.iter().take(NEW_AT_ONCE) {
            if let Err(error) = self.download(key) {
                warn!(%error, "could not download a new episode");
            }
        }
    }

    /// "Delete played downloads": a played episode's file goes once playback has moved on from
    /// it, so pausing in its last minute and coming back still finds it.
    pub(crate) fn delete_if_played(&self, key: &str) {
        if lock(&self.downloads.settings).delete_played
            && self.store.progress(key).is_some_and(|progress| progress.played)
        {
            self.remove_download(key);
        }
    }
}

/// A file name for an episode: a short hash of its key, with the extension its address or the
/// server's type gives.
fn file_name(key: &str, url: &str, headers: &reqwest::header::HeaderMap) -> String {
    let digest = Sha256::digest(key.as_bytes());
    let name: String = digest.iter().take(10).map(|byte| format!("{byte:02x}")).collect();
    let from_url = url
        .split(['?', '#'])
        .next()
        .and_then(|path| path.rsplit('/').next())
        .and_then(|last| last.rsplit_once('.'))
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .filter(|extension| matches!(extension.as_str(), "mp3" | "m4a" | "aac" | "ogg" | "opus" | "mp4" | "flac" | "wav"));
    let from_type = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|kind| match kind.split(';').next().unwrap_or_default().trim() {
            "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
            "audio/aac" => "aac",
            "audio/ogg" => "ogg",
            "audio/opus" => "opus",
            _ => "mp3",
        });
    format!("{name}.{}", from_url.as_deref().or(from_type).unwrap_or("mp3"))
}

fn write<T: Serialize>(path: &Path, value: &T) {
    let part = path.with_extension("json.part");
    if let Ok(json) = serde_json::to_vec(value)
        && std::fs::write(&part, json).is_ok()
    {
        let _ = std::fs::rename(&part, path);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
