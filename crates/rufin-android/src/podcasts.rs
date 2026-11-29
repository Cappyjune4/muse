//! muSE: Podcasts for the Android app: core's podcasts, run on the app's runtime.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::future::Future;
use std::sync::Arc;

use rufin_core::podcasts::{EpisodeView, FoundShow, Imported, PodcastOwner, ShowView};
use rufin_core::podcast_downloads::{DownloadSettings, DownloadUsage};
use rufin_core::podcast_sync::{Handoff, SyncStatus};
use rufin_core::runtime::ProductHandles;

use crate::host::{AndroidError, error};

#[derive(uniffi::Object)]
pub struct AndroidPodcasts {
    owner: Arc<PodcastOwner>,
    runtime: tokio::runtime::Handle,
}

impl AndroidPodcasts {
    pub(crate) fn new(products: &ProductHandles) -> Self {
        Self {
            owner: Arc::clone(&products.podcasts),
            runtime: products.runtime.clone(),
        }
    }

    /// Runs on the app's runtime: requests and timers need one, and Kotlin's coroutines poll
    /// outside it.
    async fn run<T: Send + 'static>(
        &self,
        operation: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<T, AndroidError> {
        self.runtime
            .spawn(operation)
            .await
            .map_err(error)?
            .map_err(error)
    }
}

#[uniffi::export]
impl AndroidPodcasts {
    pub fn shows(&self) -> Vec<ShowView> {
        self.owner.shows()
    }

    pub fn show(&self, feed_url: String) -> Option<ShowView> {
        self.owner.show(&feed_url)
    }

    pub fn episodes(&self, feed_url: String) -> Vec<EpisodeView> {
        self.owner.episodes(&feed_url)
    }

    pub fn in_progress(&self) -> Vec<EpisodeView> {
        self.owner.in_progress()
    }

    pub fn latest(&self, limit: u32) -> Vec<EpisodeView> {
        self.owner.latest(limit)
    }

    pub async fn search(&self, query: String) -> Result<Vec<FoundShow>, AndroidError> {
        let owner = Arc::clone(&self.owner);
        self.run(async move { owner.search(query).await }).await
    }

    pub async fn preview(&self, feed_url: String) -> Result<ShowView, AndroidError> {
        let owner = Arc::clone(&self.owner);
        self.run(async move { owner.preview(feed_url).await }).await
    }

    pub async fn follow(&self, feed_url: String) -> Result<ShowView, AndroidError> {
        let owner = Arc::clone(&self.owner);
        self.run(async move { owner.follow(feed_url).await }).await
    }

    pub fn unfollow(&self, feed_url: String) -> Result<(), AndroidError> {
        self.owner.unfollow(&feed_url).map_err(error)
    }

    /// Reads every followed show again; how many could not be read.
    pub async fn refresh_all(&self) -> Result<u32, AndroidError> {
        let owner = Arc::clone(&self.owner);
        self.run(async move { Ok(owner.refresh_all().await) }).await
    }

    pub async fn import_opml(&self, xml: String) -> Result<Imported, AndroidError> {
        let owner = Arc::clone(&self.owner);
        self.run(async move { owner.import_opml(xml).await }).await
    }

    pub fn export_opml(&self) -> String {
        self.owner.export_opml()
    }

    pub fn play(&self, key: String) -> Result<(), AndroidError> {
        self.owner.play(&key).map_err(error)
    }

    pub fn set_played(&self, key: String, played: bool) -> Result<(), AndroidError> {
        self.owner.set_played(&key, played).map_err(error)
    }

    pub fn show_link(&self, feed_url: String) -> String {
        rufin_core::muse_links::show_link(&feed_url)
    }

    pub fn episode_link(&self, key: String) -> Option<String> {
        rufin_core::muse_links::episode_link(&key)
    }

    /// Waits until podcasts change after `seen`, the count a page last read; the new count.
    pub async fn changed_after(&self, seen: u64) -> u64 {
        let mut changes = self.owner.changes();
        let _ = changes.wait_for(|count| *count != seen).await;
        *changes.borrow()
    }

    /// The count of changes now, for a page reading for the first time.
    pub fn change_count(&self) -> u64 {
        *self.owner.changes().borrow()
    }

    // --- downloads -----------------------------------------------------------------------------

    /// Downloads an episode to keep; it plays from the file once there.
    pub fn download(&self, key: String) -> Result<(), AndroidError> {
        let _guard = self.runtime.enter();
        self.owner.download(&key).map_err(error)
    }

    pub fn remove_download(&self, key: String) {
        self.owner.remove_download(&key);
    }

    pub fn remove_all_downloads(&self) {
        self.owner.remove_all_downloads();
    }

    pub fn download_settings(&self) -> DownloadSettings {
        self.owner.download_settings()
    }

    /// Saves Settings' choices; `folder` is a path of the app's own storage on the phone or the
    /// SD card, which Kotlin offers.
    pub fn set_download_settings(&self, settings: DownloadSettings) {
        self.owner.set_download_settings(settings);
    }

    pub fn download_usage(&self) -> DownloadUsage {
        self.owner.download_usage()
    }

    // --- muSE Sync ---------------------------------------------------------------------------

    pub fn sync_status(&self) -> SyncStatus {
        self.owner.sync_status()
    }

    pub fn set_sync_enabled(&self, enabled: bool) {
        self.owner.set_sync_enabled(enabled);
    }

    /// The name other devices see this phone's listens by: its model.
    pub fn set_sync_device_name(&self, name: String) {
        self.owner.set_sync_device_name(name);
    }

    /// A Podcasts page is on screen (`true`) or left it: muSE Sync reads every 2 minutes only
    /// while one is, to spare the battery.
    pub fn watch_sync(&self, watching: bool) {
        let _guard = self.runtime.enter();
        self.owner.watch_sync(watching);
    }

    pub async fn sync_now(&self) -> Result<(), AndroidError> {
        let owner = Arc::clone(&self.owner);
        self.run(async move {
            owner.sync_now().await;
            Ok(())
        })
        .await
    }

    /// "Continue here?": another device's newer listen, while it is on offer.
    pub fn handoff(&self) -> Option<Handoff> {
        self.owner.handoff()
    }

    pub fn dismiss_handoff(&self) {
        self.owner.dismiss_handoff();
    }

    pub async fn take_handoff(&self) -> Result<(), AndroidError> {
        let owner = Arc::clone(&self.owner);
        self.run(async move { owner.take_handoff().await }).await
    }
}
