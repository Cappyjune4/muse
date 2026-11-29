//! muSE Sync in the app: your podcast places and the shows you follow, shared with your other
//! muSEs (phones and desktops) through the service on your home server, signed in with this
//! app's Jellyfin account. As muSE's other apps do it (`Sync.kt`): a change is sent within 20
//! seconds, at once when an episode pauses or finishes; everything is read when the app
//! starts, every 2 minutes while a Podcasts page is open, and briefly before an episode plays.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use library::SourceKind;
use podcasts::sync::{self, FollowChange, RemoteFollow, RemoteProgress};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::podcasts::PodcastOwner;
use crate::source::SourceOwner;

const PUSH_AFTER: Duration = Duration::from_secs(20);
const PULL_EVERY: Duration = Duration::from_secs(120);
/// Playing never waits longer than this for the newest place from elsewhere.
const BEFORE_PLAY: Duration = Duration::from_secs(3);
const FILE: &str = "sync.json";

/// What muSE Sync keeps between runs.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Kept {
    enabled: Option<bool>,
    server: Option<String>,
    /// Places changed here and not sent yet (offline, say), by episode key.
    pending: HashSet<String>,
    /// This device's own record of each follow and when: what it tells the service.
    follows: HashMap<String, RemoteFollow>,
    /// Whether what was listened to here before sync was on has been sent once.
    seeded: bool,
}

/// Another device's listen, offered here.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
pub struct Handoff {
    pub key: String,
    pub title: String,
    pub show_title: String,
    pub device: String,
    pub position_millis: i64,
    pub artwork_binding: Option<Vec<u8>>,
}

/// muSE Sync for Settings.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
pub struct SyncStatus {
    pub enabled: bool,
    pub server: String,
    /// When it last synced, or what went wrong; empty before it first tries.
    pub message: String,
}

pub struct PodcastSync {
    folder: PathBuf,
    source: Arc<SourceOwner>,
    http: reqwest::Client,
    kept: Mutex<Kept>,
    device: Mutex<String>,
    message: Mutex<String>,
    offer: Mutex<Option<(RemoteProgress, Handoff)>>,
    dismissed: Mutex<HashSet<String>>,
    /// Pages showing podcasts now; the 2-minute reads happen only while there is one.
    watching: AtomicUsize,
    push_waiting: AtomicBool,
    pulling: tokio::sync::Mutex<()>,
    pushing: tokio::sync::Mutex<()>,
}

impl PodcastSync {
    pub(crate) fn new(folder: PathBuf, source: Arc<SourceOwner>) -> Self {
        let kept = std::fs::read_to_string(folder.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            folder,
            source,
            http: reqwest::Client::builder()
                .user_agent(concat!("muSE/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
            kept: Mutex::new(kept),
            device: Mutex::new(default_device_name()),
            message: Mutex::default(),
            offer: Mutex::default(),
            dismissed: Mutex::default(),
            watching: AtomicUsize::new(0),
            push_waiting: AtomicBool::new(false),
            pulling: tokio::sync::Mutex::new(()),
            pushing: tokio::sync::Mutex::new(()),
        }
    }

    fn keep(&self, change: impl FnOnce(&mut Kept)) {
        let mut kept = lock(&self.kept);
        change(&mut kept);
        let part = self.folder.join("sync.json.part");
        if let Ok(json) = serde_json::to_vec(&*kept)
            && std::fs::write(&part, json).is_ok()
        {
            let _ = std::fs::rename(&part, self.folder.join(FILE));
        }
    }

    pub fn enabled(&self) -> bool {
        lock(&self.kept).enabled.unwrap_or(true)
    }

    fn server(&self) -> String {
        lock(&self.kept)
            .server
            .clone()
            .unwrap_or_else(|| sync::DEFAULT_SERVER.to_owned())
    }

    fn device(&self) -> String {
        lock(&self.device).clone()
    }

    fn say(&self, message: impl Into<String>) {
        *lock(&self.message) = message.into();
    }

    /// The Jellyfin account the service knows you by: the first Jellyfin source signed in here.
    async fn authorization(&self) -> Result<String, String> {
        let sources: Vec<_> = self
            .source
            .shared
            .settings
            .load()
            .sources
            .configured
            .iter()
            .filter(|configured| configured.configuration.source_kind() == Some(SourceKind::Jellyfin))
            .map(|configured| configured.configuration.source_id.clone())
            .collect();
        for source_id in sources {
            let owner = Arc::clone(&self.source);
            let client = tokio::task::spawn_blocking(move || owner.client(&source_id).ok())
                .await
                .ok()
                .flatten();
            if let Some(header) = client.and_then(|client| client.jellyfin_authorization()) {
                return Ok(header);
            }
        }
        Err("Sign in to Jellyfin to use muSE Sync".into())
    }
}

impl PodcastOwner {
    // --- what the app tells muSE Sync ----------------------------------------------------------

    /// A place changed here: sent within 20 seconds, or at once when `now` (paused, finished).
    pub(crate) fn sync_progress_changed(self: &Arc<Self>, key: &str, now: bool) {
        let sync = &self.sync;
        sync.keep(|kept| {
            kept.pending.insert(key.to_owned());
        });
        if !sync.enabled() {
            return;
        }
        let owner = Arc::clone(self);
        if now {
            self.runtime.spawn(async move { owner.sync_push().await });
        } else if !sync.push_waiting.swap(true, Ordering::SeqCst) {
            self.runtime.spawn(async move {
                tokio::time::sleep(PUSH_AFTER).await;
                owner.sync.push_waiting.store(false, Ordering::SeqCst);
                owner.sync_push().await;
            });
        }
    }

    /// A show was followed or dropped here.
    pub(crate) fn sync_follow_changed(self: &Arc<Self>, feed_url: &str, title: &str, art: &str, subscribed: bool) {
        let follow = RemoteFollow {
            feed_url: feed_url.to_owned(),
            title: title.to_owned(),
            art: art.to_owned(),
            subscribed,
            updated: podcasts::now_millis(),
        };
        self.sync.keep(|kept| {
            kept.follows.insert(feed_url.to_owned(), follow.clone());
        });
        if !self.sync.enabled() {
            return;
        }
        let owner = Arc::clone(self);
        self.runtime.spawn(async move {
            if let Err(error) = owner.sync_send_follows(vec![follow]).await {
                owner.sync.say(format!("Couldn't sync: {error}"));
            }
        });
    }

    // --- settings and pages ------------------------------------------------------------------

    pub fn sync_status(&self) -> SyncStatus {
        SyncStatus {
            enabled: self.sync.enabled(),
            server: self.sync.server(),
            message: lock(&self.sync.message).clone(),
        }
    }

    /// Turns muSE Sync on or off; on, it syncs at once.
    pub fn set_sync_enabled(self: &Arc<Self>, enabled: bool) {
        self.sync.keep(|kept| kept.enabled = Some(enabled));
        if enabled {
            let owner = Arc::clone(self);
            self.runtime.spawn(async move { owner.sync_now().await });
        } else {
            self.sync.say("");
        }
        self.changed();
    }

    /// The name other devices see listens from here by. Android gives its model.
    pub fn set_sync_device_name(&self, name: String) {
        if !name.trim().is_empty() {
            *lock(&self.sync.device) = name.trim().to_owned();
        }
    }

    /// A Podcasts page opened (`true`) or closed: muSE Sync reads every 2 minutes while one is
    /// open, and once when it opens.
    pub fn watch_sync(self: &Arc<Self>, watching: bool) {
        if watching {
            if self.sync.watching.fetch_add(1, Ordering::SeqCst) == 0 {
                let owner = Arc::clone(self);
                self.runtime.spawn(async move { owner.sync_now().await });
            }
        } else {
            let _ = self.sync.watching.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
        }
    }

    /// "Continue here?": another device's latest listen, while it is on offer.
    pub fn handoff(&self) -> Option<Handoff> {
        lock(&self.sync.offer).as_ref().map(|(_, offer)| offer.clone())
    }

    pub fn dismiss_handoff(&self) {
        if let Some((remote, _)) = lock(&self.sync.offer).take() {
            lock(&self.sync.dismissed).insert(sync::offer_id(&remote));
        }
        self.changed();
    }

    /// Plays the offered episode here, reading its show first if it isn't followed here.
    pub async fn take_handoff(self: &Arc<Self>) -> Result<(), String> {
        let Some((remote, _)) = lock(&self.sync.offer).take() else {
            return Ok(());
        };
        self.changed();
        if self.store.episode(&remote.key).is_none() {
            self.preview(podcasts::feed_of(&remote.key).to_owned()).await?;
        }
        self.play_now(&remote.key)
    }

    /// The timer reads while a page is open, and once at start.
    pub(crate) fn start_sync(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.runtime.spawn(async move {
            // The first read, once sources have had a moment to open.
            tokio::time::sleep(Duration::from_secs(5)).await;
            if let Some(owner) = weak.upgrade() {
                owner.sync_now().await;
            }
            let mut tick = tokio::time::interval(PULL_EVERY);
            tick.tick().await;
            loop {
                tick.tick().await;
                let Some(owner) = weak.upgrade() else {
                    break;
                };
                if owner.sync.watching.load(Ordering::SeqCst) > 0 {
                    owner.sync_now().await;
                }
            }
        });
    }

    /// Before playing: the newest place from anywhere, waiting a few seconds at most.
    pub(crate) async fn sync_before_play(self: &Arc<Self>) {
        if self.sync.enabled() {
            let _ = tokio::time::timeout(BEFORE_PLAY, self.sync_now()).await;
        }
    }

    // --- talking to the service --------------------------------------------------------------

    /// Sends what changed here, reads everything, and takes what is newer elsewhere.
    pub async fn sync_now(self: &Arc<Self>) {
        if !self.sync.enabled() {
            return;
        }
        let Ok(_pulling) = self.sync.pulling.try_lock() else {
            return;
        };
        // Pages redraw only when the sync brought something or its status reads differently:
        // a read every 2 minutes that finds nothing new must not redraw them.
        let said = lock(&self.sync.message).clone();
        let brought = match self.sync_pull().await {
            Ok(brought) => {
                self.sync.say("Synced just now");
                brought
            }
            Err(error) => {
                warn!(%error, "muSE Sync failed");
                self.sync.say(format!("Couldn't sync: {error}"));
                false
            }
        };
        if brought || *lock(&self.sync.message) != said {
            self.changed();
        }
    }

    async fn sync_push(self: &Arc<Self>) {
        if let Err(error) = self.sync_push_pending().await {
            self.sync.say(format!("Couldn't sync: {error}"));
        }
    }

    async fn sync_push_pending(self: &Arc<Self>) -> Result<(), String> {
        let _pushing = self.sync.pushing.lock().await;
        let keys: Vec<String> = lock(&self.sync.kept).pending.iter().cloned().collect();
        if keys.is_empty() {
            return Ok(());
        }
        let device = self.sync.device();
        let items: Vec<RemoteProgress> = keys
            .iter()
            .filter_map(|key| {
                let progress = self.store.progress(key)?;
                let episode = self.store.episode(key);
                let show = self.store.show(podcasts::feed_of(key));
                Some(RemoteProgress {
                    key: key.clone(),
                    pos: progress.position_ms,
                    dur: progress.duration_ms,
                    played: progress.played,
                    updated: if progress.updated > 0 { progress.updated } else { podcasts::now_millis() },
                    device: device.clone(),
                    title: episode.as_ref().map(|e| e.title.clone()).unwrap_or_default(),
                    show: show.as_ref().map(|s| s.title.clone()).unwrap_or_default(),
                    art: episode
                        .as_ref()
                        .map(|e| e.art.clone())
                        .filter(|art| !art.is_empty())
                        .or_else(|| show.as_ref().map(|s| s.art.clone()))
                        .unwrap_or_default(),
                })
            })
            .collect();
        let authorization = self.sync.authorization().await?;
        let server = self.sync.server();
        let client = sync::Client {
            http: &self.sync.http,
            server: &server,
            authorization: &authorization,
        };
        client.push_progress(&items).await.map_err(|error| error.to_string())?;
        let sent: HashSet<String> = keys.into_iter().collect();
        self.sync.keep(|kept| kept.pending.retain(|key| !sent.contains(key)));
        self.sync.say("Synced just now");
        Ok(())
    }

    async fn sync_send_follows(&self, follows: Vec<RemoteFollow>) -> Result<(), String> {
        let authorization = self.sync.authorization().await?;
        let server = self.sync.server();
        let client = sync::Client {
            http: &self.sync.http,
            server: &server,
            authorization: &authorization,
        };
        client.push_follows(&follows).await.map(|_| ()).map_err(|error| error.to_string())
    }

    /// Whether anything here changed for it.
    async fn sync_pull(self: &Arc<Self>) -> Result<bool, String> {
        self.sync_push_pending().await?;
        let authorization = self.sync.authorization().await?;
        let server = self.sync.server();
        let state = sync::Client {
            http: &self.sync.http,
            server: &server,
            authorization: &authorization,
        }
        .state()
        .await
        .map_err(|error| error.to_string())?;

        // Places: whatever is newer than here. These are no change of this device's to send.
        let newer = sync::newer_progress(&self.store.all_progress(), &state.progress);
        let mut brought = !newer.is_empty();
        if !newer.is_empty() {
            self.store.apply_remote(&newer).map_err(|error| error.to_string())?;
        }

        // "Continue here?"
        let device = self.sync.device();
        let dismissed = lock(&self.sync.dismissed).clone();
        let offered = sync::handoff(&state.progress, &newer, &device, &dismissed, podcasts::now_millis()).cloned();
        if let Some(remote) = offered {
            let shown = lock(&self.sync.offer).as_ref().is_some_and(|(shown, _)| shown.key == remote.key);
            if !shown {
                let art = self
                    .store
                    .show(podcasts::feed_of(&remote.key))
                    .map(|show| show.art)
                    .filter(|_| remote.art.is_empty())
                    .unwrap_or_else(|| remote.art.clone());
                let offer = Handoff {
                    key: remote.key.clone(),
                    title: remote.title.clone(),
                    show_title: remote.show.clone(),
                    device: remote.device.clone(),
                    position_millis: remote.pos,
                    artwork_binding: crate::podcasts::picture(&art),
                };
                *lock(&self.sync.offer) = Some((remote, offer));
                brought = true;
            }
        }

        // Shows: follow or drop whatever changed elsewhere more recently than here.
        let mine = lock(&self.sync.kept).follows.clone();
        let followed: HashSet<String> = self.store.shows().into_iter().map(|show| show.feed_url).collect();
        for change in sync::follow_changes(&state.subs, &mine, &followed) {
            let record = match change {
                FollowChange::Follow(follow) => {
                    if let Err(error) = self.follow_quietly(follow.feed_url.clone()).await {
                        warn!(%error, feed = %follow.feed_url, "could not follow a show from muSE Sync");
                        continue;
                    }
                    brought = true;
                    follow
                }
                FollowChange::Unfollow(feed_url) => {
                    if let Err(error) = self.store.unfollow(&feed_url) {
                        warn!(%error, "could not drop a show from muSE Sync");
                        continue;
                    }
                    brought = true;
                    state
                        .subs
                        .iter()
                        .find(|follow| follow.feed_url == feed_url)
                        .cloned()
                        .unwrap_or_default()
                }
                FollowChange::Note(follow) => follow,
            };
            self.sync.keep(|kept| {
                kept.follows.insert(record.feed_url.clone(), record);
            });
        }

        // Shows followed here before sync was on, which the service hasn't heard of.
        let known: HashSet<&str> = state.subs.iter().map(|follow| follow.feed_url.as_str()).collect();
        let mine = lock(&self.sync.kept).follows.clone();
        let unknown: Vec<RemoteFollow> = self
            .store
            .shows()
            .into_iter()
            .filter(|show| !known.contains(show.feed_url.as_str()) && !mine.contains_key(&show.feed_url))
            .map(|show| RemoteFollow {
                feed_url: show.feed_url,
                title: show.title,
                art: show.art,
                subscribed: true,
                updated: podcasts::now_millis(),
            })
            .collect();
        if !unknown.is_empty() {
            self.sync_send_follows(unknown.clone()).await?;
            self.sync.keep(|kept| {
                for follow in unknown {
                    kept.follows.insert(follow.feed_url.clone(), follow);
                }
            });
        }

        // What was listened to here before sync was on: sent once.
        if !lock(&self.sync.kept).seeded {
            let keys: Vec<String> = self.store.all_progress().into_keys().collect();
            self.sync.keep(|kept| kept.pending.extend(keys));
            self.sync_push_pending().await?;
            self.sync.keep(|kept| kept.seeded = true);
        }
        Ok(brought)
    }
}

/// This computer's name, as other devices see listens from it.
fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "muSE desktop".to_owned())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
