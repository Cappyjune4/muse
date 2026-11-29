//! muSE podcasts in the app: following shows, playing their episodes through the player, and
//! keeping your place in each.
//!
//! An episode plays as its audio address with its key in the fragment
//! ([`library::podcast_media_uri`]), so the player streams and seeks it like any remote file,
//! listening history and scrobbles leave it out, and this owner knows which episode is playing
//! (after a restart too, from the restored queue).
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use library::{QueueContextTitle, QueueProvenance, TrackReference};
use podcasts::store::Store;
use podcasts::{Episode, Podcast};

pub use podcasts::feed_of;
use tracing::warn;

use crate::playback::{PlayRequest, PlaybackOwner, QueuePlacement};
use crate::source::SourceOwner;

/// Shows read at once when refreshing them all.
const REFRESH_AT_ONCE: usize = 4;
/// How far playback moves before its place is saved again while it plays.
const SAVE_EVERY_MILLIS: u64 = 10_000;
/// Starting further back than this from where you left off; a few seconds of overlap help.
const RESUME_LEAD_MILLIS: i64 = 3_000;

/// A show as its tile shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
pub struct ShowView {
    pub feed_url: String,
    pub title: String,
    pub author: String,
    pub description: String,
    pub artwork_binding: Option<Vec<u8>>,
    pub followed: bool,
    /// Episodes neither finished nor started.
    pub unplayed: u32,
}

/// An episode as its row shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
pub struct EpisodeView {
    pub key: String,
    pub feed_url: String,
    pub title: String,
    pub show_title: String,
    /// Milliseconds since 1970; 0 when unknown.
    pub published: i64,
    pub duration_millis: i64,
    pub notes: String,
    pub artwork_binding: Option<Vec<u8>>,
    pub position_millis: i64,
    pub played: bool,
    pub playing: bool,
    /// muSE: kept on this device, to play offline.
    pub downloaded: bool,
    /// How far its download is, in percent, while it downloads.
    pub download_percent: Option<u8>,
}

/// A show found in a directory.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
pub struct FoundShow {
    pub feed_url: String,
    pub title: String,
    pub author: String,
    pub artwork_binding: Option<Vec<u8>>,
    pub directory: String,
    pub followed: bool,
}

/// What importing an OPML file did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
pub struct Imported {
    pub added: u32,
    pub failed: u32,
}

/// The episode playing and where it was last saved.
#[derive(Default)]
struct Following {
    key: Option<String>,
    position: u64,
    duration: u64,
    saved_at: u64,
    playing: bool,
    /// Where to seek once the episode just started can seek.
    resume: Option<(String, u64)>,
}

pub struct PodcastOwner {
    pub(crate) store: Store,
    pub(crate) client: reqwest::Client,
    playback: Arc<PlaybackOwner>,
    pub(crate) runtime: tokio::runtime::Handle,
    /// Shows read but not followed (a search result, a shared link), by feed.
    previews: Mutex<HashMap<String, (Podcast, Vec<Episode>)>>,
    following: Mutex<Following>,
    changes: tokio::sync::watch::Sender<u64>,
    /// muSE Sync: places and follows shared with your other muSEs.
    pub(crate) sync: crate::podcast_sync::PodcastSync,
    /// Episodes kept on this device.
    pub(crate) downloads: crate::podcast_downloads::PodcastDownloads,
}

impl PodcastOwner {
    /// The owner keeping its files in `folder`. A folder that cannot be opened leaves podcasts
    /// empty for this run rather than stopping the app. `source` gives muSE Sync the Jellyfin
    /// account it signs in with.
    pub fn new(
        folder: &Path,
        playback: Arc<PlaybackOwner>,
        source: Arc<SourceOwner>,
        runtime: tokio::runtime::Handle,
    ) -> Arc<Self> {
        let (store, folder) = match Store::open(folder) {
            Ok(store) => (store, folder.to_path_buf()),
            Err(error) => {
                warn!(%error, "could not open podcasts; they start empty");
                let fallback = std::env::temp_dir().join("muse-podcasts");
                (Store::open(&fallback).expect("a temporary podcasts folder"), fallback)
            }
        };
        let client = reqwest::Client::builder()
            .user_agent(concat!("muSE/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_default();
        let owner = Arc::new(Self {
            store,
            client,
            playback,
            runtime,
            previews: Mutex::default(),
            following: Mutex::default(),
            changes: tokio::sync::watch::channel(0).0,
            downloads: crate::podcast_downloads::PodcastDownloads::new(&folder),
            sync: crate::podcast_sync::PodcastSync::new(folder, source),
        });
        owner.follow_playback();
        owner.start_sync();
        owner
    }

    /// Bumps whenever shows, episodes or progress change, for pages to read again.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) fn changed(&self) {
        self.changes.send_modify(|count| *count = count.wrapping_add(1));
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    // --- what pages show -------------------------------------------------------------------

    pub fn shows(&self) -> Vec<ShowView> {
        self.store.shows().iter().map(|show| self.show_view(show, true)).collect()
    }

    /// A show, followed or previewed.
    pub fn show(&self, feed_url: &str) -> Option<ShowView> {
        if let Some(show) = self.store.show(feed_url) {
            return Some(self.show_view(&show, true));
        }
        let previews = lock(&self.previews);
        previews.get(feed_url).map(|(show, _)| self.show_view(show, false))
    }

    /// A show's episodes, newest first.
    pub fn episodes(&self, feed_url: &str) -> Vec<EpisodeView> {
        let (show, episodes) = match self.store.show(feed_url) {
            Some(show) => (show, self.store.episodes(feed_url)),
            None => match lock(&self.previews).get(feed_url) {
                Some((show, episodes)) => (show.clone(), episodes.clone()),
                None => return Vec::new(),
            },
        };
        episodes.iter().map(|episode| self.episode_view(&show, episode)).collect()
    }

    /// Continue listening, most recent first.
    pub fn in_progress(&self) -> Vec<EpisodeView> {
        self.store
            .in_progress()
            .into_iter()
            .filter_map(|listening| {
                let show = self.store.show(&listening.episode.feed_url)?;
                Some(self.episode_view(&show, &listening.episode))
            })
            .collect()
    }

    /// The newest episodes of every show you follow.
    pub fn latest(&self, limit: u32) -> Vec<EpisodeView> {
        self.store
            .latest(limit as usize)
            .into_iter()
            .filter_map(|episode| {
                let show = self.store.show(&episode.feed_url)?;
                Some(self.episode_view(&show, &episode))
            })
            .collect()
    }

    fn show_view(&self, show: &Podcast, followed: bool) -> ShowView {
        let unplayed = if followed {
            let progress = self.store.all_progress();
            self.store
                .episodes(&show.feed_url)
                .iter()
                .filter(|episode| {
                    progress
                        .get(&episode.key())
                        .is_none_or(|progress| !progress.played && progress.position_ms == 0)
                })
                .count()
        } else {
            0
        };
        ShowView {
            feed_url: show.feed_url.clone(),
            title: show.title.clone(),
            author: show.author.clone(),
            description: show.description.clone(),
            artwork_binding: picture(&show.art),
            followed,
            unplayed: u32::try_from(unplayed).unwrap_or(u32::MAX),
        }
    }

    fn episode_view(&self, show: &Podcast, episode: &Episode) -> EpisodeView {
        let key = episode.key();
        let progress = self.store.progress(&key).unwrap_or_default();
        let playing = lock(&self.following).key.as_deref() == Some(key.as_str());
        EpisodeView {
            feed_url: episode.feed_url.clone(),
            title: episode.title.clone(),
            show_title: show.title.clone(),
            published: episode.published,
            duration_millis: episode.duration_ms.max(progress.duration_ms),
            notes: episode.notes.clone(),
            artwork_binding: picture(if episode.art.is_empty() { &show.art } else { &episode.art }),
            position_millis: progress.position_ms,
            played: progress.played,
            downloaded: self.downloads.file(&key).is_some(),
            download_percent: self.downloads.progress(&key),
            playing,
            key,
        }
    }

    // --- finding and following -------------------------------------------------------------

    pub async fn search(&self, query: String) -> Result<Vec<FoundShow>, String> {
        let found = podcasts::search::search(&self.client, query.trim())
            .await
            .map_err(|error| error.to_string())?;
        Ok(found
            .into_iter()
            .map(|found| FoundShow {
                followed: self.store.follows(&found.feed_url),
                artwork_binding: picture(&found.art),
                feed_url: found.feed_url,
                title: found.title,
                author: found.author,
                directory: found.directory.to_owned(),
            })
            .collect())
    }

    /// Reads a show without following it, so its page can open (a search result, a link).
    pub async fn preview(&self, feed_url: String) -> Result<ShowView, String> {
        let feed_url = feed_url.trim().to_owned();
        if let Some(show) = self.store.show(&feed_url) {
            return Ok(self.show_view(&show, true));
        }
        let (show, episodes) = podcasts::feed::fetch(&self.client, &feed_url)
            .await
            .map_err(|error| error.to_string())?;
        let view = self.show_view(&show, false);
        lock(&self.previews).insert(feed_url, (show, episodes));
        self.changed();
        Ok(view)
    }

    /// Follows a show by its feed address, and tells your other muSEs.
    pub async fn follow(self: &Arc<Self>, feed_url: String) -> Result<ShowView, String> {
        let view = self.follow_quietly(feed_url).await?;
        let art = self.store.show(&view.feed_url).map(|show| show.art).unwrap_or_default();
        self.sync_follow_changed(&view.feed_url, &view.title, &art, true);
        Ok(view)
    }

    /// Follows a show without telling muSE Sync: one it told this device to follow.
    pub(crate) async fn follow_quietly(&self, feed_url: String) -> Result<ShowView, String> {
        let feed_url = feed_url.trim().to_owned();
        let read = lock(&self.previews).remove(&feed_url);
        let (show, episodes) = match read {
            Some(read) => read,
            None => podcasts::feed::fetch(&self.client, &feed_url)
                .await
                .map_err(|error| error.to_string())?,
        };
        self.store
            .save_show(show.clone(), episodes)
            .map_err(|error| error.to_string())?;
        self.changed();
        Ok(self.show_view(&show, true))
    }

    /// Stops following a show, and tells your other muSEs.
    pub fn unfollow(self: &Arc<Self>, feed_url: &str) -> Result<(), String> {
        let show = self.store.show(feed_url);
        self.store.unfollow(feed_url).map_err(|error| error.to_string())?;
        if let Some(show) = show {
            self.sync_follow_changed(feed_url, &show.title, &show.art, false);
        }
        self.changed();
        Ok(())
    }

    /// Reads every followed show's feed again. Returns how many could not be read.
    pub async fn refresh_all(self: &Arc<Self>) -> u32 {
        let shows = self.store.shows();
        let gate = Arc::new(tokio::sync::Semaphore::new(REFRESH_AT_ONCE));
        let mut tasks = tokio::task::JoinSet::new();
        for show in shows {
            let (owner, gate) = (Arc::clone(self), Arc::clone(&gate));
            tasks.spawn(async move {
                let _permit = gate.acquire_owned().await;
                owner.refresh(&show.feed_url).await.is_ok()
            });
        }
        let mut failed = 0;
        while let Some(done) = tasks.join_next().await {
            if !done.unwrap_or(false) {
                failed += 1;
            }
        }
        self.changed();
        failed
    }

    async fn refresh(self: &Arc<Self>, feed_url: &str) -> Result<(), String> {
        let (show, episodes) = podcasts::feed::fetch(&self.client, feed_url)
            .await
            .map_err(|error| error.to_string())?;
        // Unfollowed while it was being read: leave it unfollowed.
        if !self.store.follows(feed_url) {
            return Ok(());
        }
        // muSE: the episodes this read found that the show did not list before, newest first.
        let known: std::collections::HashSet<String> = self.store.episodes(feed_url).iter().map(Episode::key).collect();
        let fresh: Vec<String> = episodes.iter().map(Episode::key).filter(|key| !known.contains(key)).collect();
        self.store.save_show(show, episodes).map_err(|error| error.to_string())?;
        if !known.is_empty() {
            self.download_new(&fresh);
        }
        Ok(())
    }

    /// Follows every show an OPML export lists, four at a time.
    pub async fn import_opml(self: &Arc<Self>, xml: String) -> Result<Imported, String> {
        let feeds = podcasts::opml::feeds(&xml).map_err(|error| error.to_string())?;
        let gate = Arc::new(tokio::sync::Semaphore::new(REFRESH_AT_ONCE));
        let mut tasks = tokio::task::JoinSet::new();
        for feed in feeds {
            let (owner, gate) = (Arc::clone(self), Arc::clone(&gate));
            tasks.spawn(async move {
                let _permit = gate.acquire_owned().await;
                owner.follow(feed).await.is_ok()
            });
        }
        let mut imported = Imported { added: 0, failed: 0 };
        while let Some(done) = tasks.join_next().await {
            if done.unwrap_or(false) {
                imported.added += 1;
            } else {
                imported.failed += 1;
            }
        }
        Ok(imported)
    }

    pub fn export_opml(&self) -> String {
        podcasts::opml::export(&self.store.shows())
    }

    // --- playing -----------------------------------------------------------------------------

    /// Plays an episode from where you left off (from the start once it was finished), after
    /// a few seconds at most for the newest place from your other muSEs.
    pub fn play(self: &Arc<Self>, key: &str) -> Result<(), String> {
        self.find(key).ok_or("The episode is gone")?;
        let (owner, key) = (Arc::clone(self), key.to_owned());
        self.runtime.spawn(async move {
            owner.sync_before_play().await;
            if let Err(error) = owner.play_now(&key) {
                warn!(%error, "could not play the episode");
            }
        });
        Ok(())
    }

    /// Plays an episode from the place known here now.
    pub(crate) fn play_now(&self, key: &str) -> Result<(), String> {
        let (show, episode) = self.find(key).ok_or("The episode is gone")?;
        let progress = self.store.progress(key).unwrap_or_default();
        let resume = (!progress.played && progress.position_ms > RESUME_LEAD_MILLIS)
            .then(|| u64::try_from(progress.position_ms - RESUME_LEAD_MILLIS).unwrap_or(0));
        // muSE: a kept episode plays from its file.
        let audio = self
            .downloads
            .file(key)
            .and_then(|file| url::Url::from_file_path(file).ok())
            .map_or_else(|| episode.audio_url.clone(), String::from);
        let media_uri = library::podcast_media_uri(&audio, key);
        {
            let mut following = lock(&self.following);
            following.resume = resume.map(|at| (key.to_owned(), at));
        }
        let mut item = TrackReference {
            media_uri,
            artwork_binding: picture(if episode.art.is_empty() { &show.art } else { &episode.art }),
            ..TrackReference::default()
        };
        item.metadata.title = episode.title.clone();
        // The show is the "artist"; no album, or players show the show's name twice.
        item.metadata.artist = show.title.clone();
        item.metadata.duration_millis = episode.duration_ms;
        let provenance = QueueProvenance::Context {
            context_id: format!("podcast:{}", show.feed_url).into(),
            context_title: Some(Arc::new(QueueContextTitle {
                kind: None,
                title: show.title.clone().into(),
            })),
            source_rank: 0,
        };
        self.playback.play_selection(PlayRequest::from_input(
            library::QueueLoad::items(vec![(item, provenance)]),
            QueuePlacement::Replace { anchor_index: 0 },
        ));
        Ok(())
    }

    pub fn set_played(self: &Arc<Self>, key: &str, played: bool) -> Result<(), String> {
        self.store.set_played(key, played).map_err(|error| error.to_string())?;
        // muSE: marked played while not playing, its download may go now.
        if played && lock(&self.following).key.as_deref() != Some(key) {
            self.delete_if_played(key);
        }
        self.sync_progress_changed(key, true);
        self.changed();
        Ok(())
    }

    pub(crate) fn find(&self, key: &str) -> Option<(Podcast, Episode)> {
        let feed = podcasts::feed_of(key);
        if let (Some(show), Some(episode)) = (self.store.show(feed), self.store.episode(key)) {
            return Some((show, episode));
        }
        let previews = lock(&self.previews);
        let (show, episodes) = previews.get(feed)?;
        let episode = episodes.iter().find(|episode| episode.key() == key)?;
        Some((show.clone(), episode.clone()))
    }

    /// Follows the player: seeks a resumed episode to its place, and saves where playback is
    /// every few seconds, and at once when it pauses, stops or moves on.
    fn follow_playback(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let mut updates = self.playback.updates.subscribe();
        self.runtime.spawn(async move {
            loop {
                let Ok(projection) = updates.recv().await else {
                    break;
                };
                let Some(owner) = weak.upgrade() else {
                    break;
                };
                owner.observe(projection.as_ref().map(|projection| &projection.view.transport));
            }
        });
        // The player publishes its position when something changes (it starts, pauses, seeks),
        // not as it moves: a timer looks in between, so a long listen is saved as it goes.
        let weak = Arc::downgrade(self);
        self.runtime.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(SAVE_EVERY_MILLIS));
            loop {
                tick.tick().await;
                let Some(owner) = weak.upgrade() else {
                    break;
                };
                if let Some(view) = owner.playback.updates.current() {
                    owner.observe(Some(&view.transport));
                }
            }
        });
    }

    /// Where `transport` is now: its last published position, moved on by the time since it
    /// was observed while it plays.
    fn position_now(&self, transport: &playback::TransportView) -> u64 {
        let mut position = transport.position_millis;
        if transport.state == playback::TransportStatus::Playing {
            let elapsed = self
                .playback
                .monotonic_millis()
                .saturating_sub(transport.position_observed_at_millis);
            position += (elapsed as f64 * transport.playback_rate.max(0.0)) as u64;
            if transport.duration_millis > 0 {
                position = position.min(transport.duration_millis);
            }
        }
        position
    }

    fn observe(self: &Arc<Self>, transport: Option<&playback::TransportView>) {
        let current = transport.and_then(|transport| {
            let key = library::podcast_episode_key(&transport.current.as_ref()?.id.media_uri)?;
            Some((key, transport))
        });
        let mut save = Vec::new();
        let mut seek = None;
        // muSE: the episode playback just moved on from, whose download may go if it was played.
        let mut moved_on = None;
        {
            let mut following = lock(&self.following);
            let changed_episode = following.key.as_deref() != current.as_ref().map(|(key, _)| key.as_str());
            if changed_episode {
                // The previous episode stopped or another took its place: keep its place.
                if let Some(previous) = following.key.take() {
                    moved_on = Some(previous.clone());
                    if following.position > 0 {
                        save.push((previous, following.position, following.duration, true));
                    }
                }
                following.saved_at = 0;
                following.position = 0;
            }
            if let Some((key, transport)) = &current {
                following.key = Some(key.clone());
                let playing = transport.desired_playing;
                let position = self.position_now(transport);
                following.duration = transport.duration_millis;
                if let Some((resume_key, at)) = following.resume.clone()
                    && &resume_key == key
                    && transport.can_seek
                {
                    following.resume = None;
                    if position + RESUME_LEAD_MILLIS.unsigned_abs() < at {
                        seek = Some(at);
                    }
                }
                // Until the seek lands the position is the start: not a place to save.
                let resuming = following.resume.is_some() || seek.is_some();
                if !resuming && position > 0 {
                    let paused_now = following.playing && !playing;
                    if paused_now || position.abs_diff(following.saved_at) >= SAVE_EVERY_MILLIS {
                        following.saved_at = position;
                        save.push((key.clone(), position, transport.duration_millis, paused_now));
                    }
                    following.position = position;
                }
                following.playing = playing;
            }
        }
        if let Some(at) = seek {
            self.playback.seek_millis(at);
        }
        if save.is_empty() {
            return;
        }
        // muSE Sync hears at once of a pause, a stop or a finish, and within 20 s otherwise. Pages
        // redraw only for those: a routine save while playing changes nothing they show enough
        // to redraw them for, and doing so every 10 s made them flicker.
        let mut redraw = false;
        for (key, position, duration, now) in save {
            let (position, duration) = (
                i64::try_from(position).unwrap_or(i64::MAX),
                i64::try_from(duration).unwrap_or(0),
            );
            match self.store.save_position(&key, position, duration) {
                Ok(saved) => {
                    redraw |= now || saved.played;
                    self.sync_progress_changed(&key, now || saved.played);
                }
                Err(error) => warn!(%error, "could not save the podcast position"),
            }
        }
        if let Some(previous) = moved_on {
            self.delete_if_played(&previous);
        }
        if redraw {
            self.changed();
        }
    }
}

/// The picture binding of an image address; None without one.
pub(crate) fn picture(url: &str) -> Option<Vec<u8>> {
    library::station_artwork(None, None, Some(url).filter(|url| url.starts_with("http")))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
