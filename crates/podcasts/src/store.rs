//! The shows you follow, their episodes and your progress, kept as JSON files in one folder
//! (`podcasts/` in muSE's data folder). Each write goes to a temporary file first and replaces
//! the old one, so a crash mid-write leaves the previous copy.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::{Episode, Podcast, Progress, Result, feed_of, finished, now_millis};

const SHOWS: &str = "subscriptions.json";
const PROGRESS: &str = "progress.json";

#[derive(Default)]
struct State {
    shows: Vec<Podcast>,
    episodes: HashMap<String, Vec<Episode>>,
    progress: HashMap<String, Progress>,
}

pub struct Store {
    folder: PathBuf,
    state: Mutex<State>,
}

/// An episode with how far you got in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listening {
    pub episode: Episode,
    pub progress: Progress,
}

impl Store {
    /// Opens the store in `folder`, making it if needed. Files that can't be read count as empty.
    pub fn open(folder: impl Into<PathBuf>) -> Result<Self> {
        let folder = folder.into();
        std::fs::create_dir_all(&folder)?;
        let shows: Vec<Podcast> = read(&folder.join(SHOWS)).unwrap_or_default();
        let episodes = shows
            .iter()
            .map(|show| {
                let list = read(&folder.join(episodes_file(&show.feed_url))).unwrap_or_default();
                (show.feed_url.clone(), list)
            })
            .collect();
        let progress = read(&folder.join(PROGRESS)).unwrap_or_default();
        Ok(Self {
            folder,
            state: Mutex::new(State {
                shows,
                episodes,
                progress,
            }),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The shows you follow, by title.
    pub fn shows(&self) -> Vec<Podcast> {
        self.state().shows.clone()
    }

    pub fn show(&self, feed_url: &str) -> Option<Podcast> {
        self.state().shows.iter().find(|show| show.feed_url == feed_url).cloned()
    }

    pub fn follows(&self, feed_url: &str) -> bool {
        self.show(feed_url).is_some()
    }

    /// A show's episodes, newest first.
    pub fn episodes(&self, feed_url: &str) -> Vec<Episode> {
        self.state().episodes.get(feed_url).cloned().unwrap_or_default()
    }

    pub fn episode(&self, key: &str) -> Option<Episode> {
        self.state()
            .episodes
            .get(feed_of(key))?
            .iter()
            .find(|episode| episode.key() == key)
            .cloned()
    }

    /// Follows a show, or takes a refreshed read of one already followed.
    pub fn save_show(&self, show: Podcast, episodes: Vec<Episode>) -> Result<()> {
        let mut state = self.state();
        let feed = show.feed_url.clone();
        state.shows.retain(|known| known.feed_url != feed);
        state.shows.push(show);
        state.shows.sort_by_key(|show| show.title.to_lowercase());
        write(&self.folder.join(episodes_file(&feed)), &episodes)?;
        state.episodes.insert(feed, episodes);
        write(&self.folder.join(SHOWS), &state.shows)
    }

    /// Stops following a show. Its progress stays, so following it again finds your place.
    pub fn unfollow(&self, feed_url: &str) -> Result<()> {
        let mut state = self.state();
        state.shows.retain(|show| show.feed_url != feed_url);
        state.episodes.remove(feed_url);
        let _ = std::fs::remove_file(self.folder.join(episodes_file(feed_url)));
        write(&self.folder.join(SHOWS), &state.shows)
    }

    pub fn progress(&self, key: &str) -> Option<Progress> {
        self.state().progress.get(key).copied()
    }

    pub fn all_progress(&self) -> HashMap<String, Progress> {
        self.state().progress.clone()
    }

    /// Where playback is in an episode; finished once in its last minute or 97%.
    pub fn save_position(&self, key: &str, position_ms: i64, duration_ms: i64) -> Result<Progress> {
        let progress = Progress {
            position_ms: position_ms.max(0),
            duration_ms: duration_ms.max(0),
            played: finished(position_ms, duration_ms),
            updated: now_millis(),
        };
        self.put(key, progress)?;
        Ok(progress)
    }

    /// Marks an episode played (from the start again when it's next played) or not.
    pub fn set_played(&self, key: &str, played: bool) -> Result<Progress> {
        let duration_ms = self.progress(key).map_or(0, |progress| progress.duration_ms);
        let progress = Progress {
            position_ms: 0,
            duration_ms,
            played,
            updated: now_millis(),
        };
        self.put(key, progress)?;
        Ok(progress)
    }

    fn put(&self, key: &str, progress: Progress) -> Result<()> {
        let mut state = self.state();
        state.progress.insert(key.to_owned(), progress);
        write(&self.folder.join(PROGRESS), &state.progress)
    }

    /// Takes the progress another device has where it is newer than here (muSE Sync). Returns
    /// the keys that changed.
    pub fn apply_remote(&self, remote: &HashMap<String, Progress>) -> Result<Vec<String>> {
        let mut state = self.state();
        let changed: Vec<String> = remote
            .iter()
            .filter(|(key, theirs)| {
                state.progress.get(*key).is_none_or(|ours| ours.updated < theirs.updated)
            })
            .map(|(key, _)| key.clone())
            .collect();
        if changed.is_empty() {
            return Ok(changed);
        }
        for key in &changed {
            state.progress.insert(key.clone(), remote[key]);
        }
        write(&self.folder.join(PROGRESS), &state.progress)?;
        Ok(changed)
    }

    /// Continue listening: episodes started and not finished, most recent first.
    pub fn in_progress(&self) -> Vec<Listening> {
        let state = self.state();
        let mut listening: Vec<Listening> = state
            .progress
            .iter()
            .filter(|(_, progress)| !progress.played && progress.position_ms > 0)
            .filter_map(|(key, progress)| {
                let episode = state
                    .episodes
                    .get(feed_of(key))?
                    .iter()
                    .find(|episode| episode.key() == *key)?
                    .clone();
                Some(Listening {
                    episode,
                    progress: *progress,
                })
            })
            .collect();
        listening.sort_by(|a, b| b.progress.updated.cmp(&a.progress.updated));
        listening
    }

    /// The newest episodes across every show you follow, newest first.
    pub fn latest(&self, limit: usize) -> Vec<Episode> {
        let state = self.state();
        let mut all: Vec<Episode> = state
            .episodes
            .values()
            .flat_map(|list| list.iter().take(limit).cloned())
            .collect();
        all.sort_by(|a, b| b.published.cmp(&a.published));
        all.truncate(limit);
        all
    }
}

/// A show's episodes file, named by a hash of its feed address.
fn episodes_file(feed_url: &str) -> String {
    let digest = Sha256::digest(feed_url.as_bytes());
    let name: String = digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    format!("episodes-{name}.json")
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    let json = serde_json::to_vec(value).map_err(|error| crate::Error::Feed(error.to_string()))?;
    let part = path.with_extension("json.part");
    std::fs::write(&part, json)?;
    std::fs::rename(&part, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(feed: &str, title: &str) -> Podcast {
        Podcast {
            feed_url: feed.into(),
            title: title.into(),
            ..Podcast::default()
        }
    }

    fn episode(feed: &str, guid: &str, published: i64) -> Episode {
        Episode {
            feed_url: feed.into(),
            guid: guid.into(),
            title: guid.into(),
            audio_url: format!("{feed}/{guid}.mp3"),
            published,
            ..Episode::default()
        }
    }

    #[test]
    fn follows_and_progress_survive_reopening() {
        let folder = tempfile::tempdir().unwrap();
        {
            let store = Store::open(folder.path()).unwrap();
            store
                .save_show(show("https://b.example/feed", "beta"), vec![episode("https://b.example/feed", "b1", 2)])
                .unwrap();
            store
                .save_show(show("https://a.example/feed", "Alpha"), vec![episode("https://a.example/feed", "a1", 1)])
                .unwrap();
            store.save_position("https://a.example/feed|a1", 30_000, 3_600_000).unwrap();
        }
        let store = Store::open(folder.path()).unwrap();
        let titles: Vec<_> = store.shows().into_iter().map(|show| show.title).collect();
        assert_eq!(titles, ["Alpha", "beta"]);
        assert_eq!(store.episode("https://b.example/feed|b1").unwrap().title, "b1");
        let progress = store.progress("https://a.example/feed|a1").unwrap();
        assert_eq!(progress.position_ms, 30_000);
        assert!(!progress.played);
        assert_eq!(store.in_progress()[0].episode.guid, "a1");
        assert_eq!(store.latest(10)[0].guid, "b1");
    }

    #[test]
    fn the_last_minute_marks_played_and_unfollowing_keeps_progress() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let feed = "https://a.example/feed";
        store.save_show(show(feed, "A"), vec![episode(feed, "a1", 1)]).unwrap();
        assert!(store.save_position("https://a.example/feed|a1", 3_550_000, 3_600_000).unwrap().played);
        assert!(store.in_progress().is_empty());

        store.unfollow(feed).unwrap();
        assert!(!store.follows(feed));
        assert!(store.progress("https://a.example/feed|a1").unwrap().played);
    }

    #[test]
    fn remote_progress_wins_only_when_newer() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let ours = store.save_position("f|old", 10, 100_000).unwrap();
        let remote = HashMap::from([
            ("f|old".to_owned(), Progress { position_ms: 99, updated: ours.updated - 1, ..Progress::default() }),
            ("f|new".to_owned(), Progress { position_ms: 77, updated: ours.updated + 1, ..Progress::default() }),
        ]);
        assert_eq!(store.apply_remote(&remote).unwrap(), vec!["f|new".to_owned()]);
        assert_eq!(store.progress("f|old").unwrap().position_ms, 10);
        assert_eq!(store.progress("f|new").unwrap().position_ms, 77);
    }
}
