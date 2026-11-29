//! muSE podcasts: the shows you follow, their episodes, and how far you got in each.
//!
//! The model matches muSE for Android and desktop (`Podcasts.kt`) where it has to, so muSE Sync
//! and share links work between them and this app: an episode is known as `feedUrl|guid`, its
//! guid falls back to its audio address, and it counts as played within its last minute or 97%.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

pub mod feed;
pub mod opml;
pub mod search;
pub mod store;
pub mod sync;
mod text;

use serde::{Deserialize, Serialize};

/// A show, by its feed address.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Podcast {
    pub feed_url: String,
    pub title: String,
    pub author: String,
    pub art: String,
    pub description: String,
    /// When the feed was last read, in milliseconds since 1970.
    pub last_refresh: i64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Episode {
    pub feed_url: String,
    pub guid: String,
    pub title: String,
    pub audio_url: String,
    /// Milliseconds since 1970; 0 when the feed gives no date it can read.
    pub published: i64,
    pub duration_ms: i64,
    pub size_bytes: i64,
    pub art: String,
    /// Show notes as plain text.
    pub notes: String,
    /// A Podcasting 2.0 chapters file (`podcast:chapters`).
    pub chapters_url: String,
    /// Podlove Simple Chapters written into the feed.
    pub chapters: Vec<Chapter>,
}

impl Episode {
    /// The name muSE Sync and share links know the episode by.
    pub fn key(&self) -> String {
        key(&self.feed_url, &self.guid)
    }
}

/// An episode's key: `feedUrl|guid`.
pub fn key(feed_url: &str, guid: &str) -> String {
    format!("{feed_url}|{guid}")
}

/// The feed address an episode key holds.
pub fn feed_of(key: &str) -> &str {
    key.split_once('|').map_or(key, |(feed, _)| feed)
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Chapter {
    pub start_ms: i64,
    pub title: String,
}

/// How far into an episode you got.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Progress {
    pub position_ms: i64,
    pub duration_ms: i64,
    pub played: bool,
    /// When it changed, in milliseconds since 1970: the newest change wins between devices.
    pub updated: i64,
}

/// Whether a position counts as having finished: within the last minute or 97%, as most
/// podcast apps do.
pub fn finished(position_ms: i64, duration_ms: i64) -> bool {
    duration_ms > 0
        && (position_ms >= duration_ms - 60_000 || position_ms as f64 >= duration_ms as f64 * 0.97)
}

/// Now, in milliseconds since 1970.
pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

#[derive(Debug)]
pub enum Error {
    Http(String),
    Feed(String),
    Io(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(message) | Self::Feed(message) => f.write_str(message),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_within_the_last_minute_or_97_percent() {
        // An hour: 97% (3,492 s) comes before the last minute (3,540 s).
        assert!(!finished(3_491_000, 3_600_000));
        assert!(finished(3_492_000, 3_600_000));
        // Ten minutes: the last minute (540 s) comes before 97% (582 s).
        assert!(finished(540_000, 600_000));
        // Three hours: 97% (10,476 s) comes before the last minute (10,740 s).
        assert!(finished(10_476_000, 10_800_000));
        assert!(!finished(10_475_000, 10_800_000));
        // No duration: never finished by position.
        assert!(!finished(1_000_000, 0));
    }

    #[test]
    fn keys_are_feed_and_guid() {
        let episode = Episode {
            feed_url: "https://example.org/feed.xml".into(),
            guid: "abc|def".into(),
            ..Episode::default()
        };
        assert_eq!(episode.key(), "https://example.org/feed.xml|abc|def");
        assert_eq!(feed_of(&episode.key()), "https://example.org/feed.xml");
    }
}
