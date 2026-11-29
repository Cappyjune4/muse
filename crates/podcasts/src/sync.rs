//! muSE Sync: your podcast listening and the shows you follow, shared with your other muSEs
//! through the small service on your home server, signed in with your Jellyfin account so each
//! person's are their own. The newest change wins, episode by episode and show by show.
//!
//! The wire format is the one muSE for Android and desktop speak (`Sync.kt`):
//! `GET api/state`, `POST api/progress` and `POST api/subs`, each answering the whole state.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{Error, Progress, Result};

/// The service on the home server.
pub const DEFAULT_SERVER: &str = "https://apps.cappy-june.com/sync";

/// An episode's place, as the service keeps it.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct RemoteProgress {
    pub key: String,
    pub pos: i64,
    pub dur: i64,
    pub played: bool,
    pub updated: i64,
    /// Which device listened, by name.
    pub device: String,
    pub title: String,
    pub show: String,
    pub art: String,
}

/// A show followed or dropped, and when.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RemoteFollow {
    pub feed_url: String,
    pub title: String,
    pub art: String,
    pub subscribed: bool,
    pub updated: i64,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(default)]
pub struct State {
    pub progress: Vec<RemoteProgress>,
    pub subs: Vec<RemoteFollow>,
    pub now: i64,
}

/// Talks to the service with a Jellyfin `Authorization` header.
pub struct Client<'a> {
    pub http: &'a reqwest::Client,
    /// The service, as `https://host/sync` (no trailing slash needed).
    pub server: &'a str,
    pub authorization: &'a str,
}

impl Client<'_> {
    fn url(&self, path: &str) -> String {
        format!("{}/api/{path}", self.server.trim_end_matches('/'))
    }

    async fn answer(response: reqwest::Response) -> Result<State> {
        match response.status().as_u16() {
            401 => Err(Error::Http("Sign in to Jellyfin again".into())),
            code if !(200..300).contains(&code) => Err(Error::Http(format!("muSE Sync said {code}"))),
            _ => Ok(response.json().await?),
        }
    }

    pub async fn state(&self) -> Result<State> {
        let response = self
            .http
            .get(self.url("state"))
            .header("Authorization", self.authorization)
            .send()
            .await?;
        Self::answer(response).await
    }

    pub async fn push_progress(&self, items: &[RemoteProgress]) -> Result<State> {
        let response = self
            .http
            .post(self.url("progress"))
            .header("Authorization", self.authorization)
            .json(items)
            .send()
            .await?;
        Self::answer(response).await
    }

    pub async fn push_follows(&self, items: &[RemoteFollow]) -> Result<State> {
        let response = self
            .http
            .post(self.url("subs"))
            .header("Authorization", self.authorization)
            .json(items)
            .send()
            .await?;
        Self::answer(response).await
    }
}

/// The places the service has that are newer than here.
pub fn newer_progress(local: &HashMap<String, Progress>, remote: &[RemoteProgress]) -> HashMap<String, Progress> {
    remote
        .iter()
        .filter(|theirs| local.get(&theirs.key).is_none_or(|ours| ours.updated < theirs.updated))
        .map(|theirs| {
            (
                theirs.key.clone(),
                Progress {
                    position_ms: theirs.pos,
                    duration_ms: theirs.dur,
                    played: theirs.played,
                    updated: theirs.updated,
                },
            )
        })
        .collect()
}

/// How recent another device's listen must be to offer it here.
const OFFER_WITHIN_MILLIS: i64 = 12 * 3_600_000;
/// How far into an episode another device must have got to offer it.
const OFFER_AFTER_MILLIS: i64 = 30_000;

/// "Continue here?": the latest episode another device played, if it is recent, unfinished,
/// newer than here (`newer`) and not dismissed already.
pub fn handoff<'a>(
    remote: &'a [RemoteProgress],
    newer: &HashMap<String, Progress>,
    this_device: &str,
    dismissed: &HashSet<String>,
    now: i64,
) -> Option<&'a RemoteProgress> {
    let latest = remote
        .iter()
        .filter(|p| p.device != this_device && !p.played && p.pos > OFFER_AFTER_MILLIS)
        .filter(|p| now - p.updated < OFFER_WITHIN_MILLIS)
        .max_by_key(|p| p.updated)?;
    (newer.contains_key(&latest.key) && !dismissed.contains(&offer_id(latest))).then_some(latest)
}

/// What dismissing an offer remembers: the episode and that listen of it.
pub fn offer_id(progress: &RemoteProgress) -> String {
    format!("{}|{}", progress.key, progress.updated)
}

/// What to do here about a show the service changed more recently than this device did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FollowChange {
    Follow(RemoteFollow),
    Unfollow(String),
    /// Newer, but already as it should be here: only remember it.
    Note(RemoteFollow),
}

/// The changes the service's follows mean here. `mine` is this device's own record of each
/// follow and when; `followed` the shows followed here now.
pub fn follow_changes(
    remote: &[RemoteFollow],
    mine: &HashMap<String, RemoteFollow>,
    followed: &HashSet<String>,
) -> Vec<FollowChange> {
    remote
        .iter()
        .filter(|theirs| mine.get(&theirs.feed_url).is_none_or(|ours| ours.updated < theirs.updated))
        .map(|theirs| {
            let here = followed.contains(&theirs.feed_url);
            match (theirs.subscribed, here) {
                (true, false) => FollowChange::Follow(theirs.clone()),
                (false, true) => FollowChange::Unfollow(theirs.feed_url.clone()),
                _ => FollowChange::Note(theirs.clone()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(key: &str, pos: i64, updated: i64, device: &str) -> RemoteProgress {
        RemoteProgress {
            key: key.into(),
            pos,
            dur: 3_600_000,
            updated,
            device: device.into(),
            ..RemoteProgress::default()
        }
    }

    #[test]
    fn reads_and_writes_the_wire_format_muse_speaks() {
        let state: State = serde_json::from_str(
            r#"{"progress":[{"key":"https://f/x.xml|g1","pos":120000,"dur":3600000,"played":false,
                "updated":1793606400000,"device":"Pixel 9","title":"Ep","show":"Show","art":""}],
               "subs":[{"feedUrl":"https://f/x.xml","title":"Show","art":"","subscribed":true,"updated":5}],
               "now":1793606401000}"#,
        )
        .unwrap();
        assert_eq!(state.progress[0].device, "Pixel 9");
        assert_eq!(state.subs[0].feed_url, "https://f/x.xml");
        let sent = serde_json::to_value(&state.subs[0]).unwrap();
        assert_eq!(sent["feedUrl"], "https://f/x.xml");
        assert_eq!(sent["subscribed"], true);
        let sent = serde_json::to_value(&state.progress[0]).unwrap();
        assert_eq!(sent["pos"], 120_000);
        // Fields the service leaves out read as their defaults.
        let state: State = serde_json::from_str(r#"{"progress":[{"key":"k","updated":1}]}"#).unwrap();
        assert_eq!(state.progress[0].pos, 0);
        assert!(state.subs.is_empty());
    }

    #[test]
    fn only_newer_places_are_taken() {
        let local = HashMap::from([
            ("a".to_owned(), Progress { updated: 10, ..Progress::default() }),
            ("b".to_owned(), Progress { updated: 30, ..Progress::default() }),
        ]);
        let remote = [remote("a", 5, 20, "Phone"), remote("b", 5, 20, "Phone"), remote("c", 5, 1, "Phone")];
        let newer = newer_progress(&local, &remote);
        let mut keys: Vec<_> = newer.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["a", "c"]);
        assert_eq!(newer["a"].position_ms, 5);
    }

    #[test]
    fn offers_the_latest_unfinished_listen_from_another_device() {
        let now = 100_000_000;
        let remote = [
            remote("older", 60_000, now - 2_000, "Phone"),
            remote("latest", 60_000, now - 1_000, "Phone"),
            remote("mine", 60_000, now, "This PC"),
            remote("barely", 10_000, now, "Phone"),
        ];
        let newer: HashMap<_, _> = remote.iter().map(|p| (p.key.clone(), Progress::default())).collect();
        let offer = handoff(&remote, &newer, "This PC", &HashSet::new(), now).unwrap();
        assert_eq!(offer.key, "latest");
        // Dismissed, or not newer than here, or long ago: no offer.
        let dismissed = HashSet::from([offer_id(offer)]);
        assert_eq!(handoff(&remote, &newer, "This PC", &dismissed, now).map(|p| p.key.as_str()), None);
        assert!(handoff(&remote, &HashMap::new(), "This PC", &HashSet::new(), now).is_none());
        assert!(handoff(&remote, &newer, "This PC", &HashSet::new(), now + 13 * 3_600_000).is_none());
    }

    #[test]
    fn follows_change_only_where_the_service_is_newer() {
        let follow = |feed: &str, subscribed, updated| RemoteFollow {
            feed_url: feed.into(),
            subscribed,
            updated,
            ..RemoteFollow::default()
        };
        let remote = [
            follow("new-show", true, 20),
            follow("dropped", false, 20),
            follow("stale", false, 5),
            follow("already", true, 20),
        ];
        let mine = HashMap::from([("stale".to_owned(), follow("stale", true, 10))]);
        let followed = HashSet::from(["dropped".to_owned(), "stale".to_owned(), "already".to_owned()]);
        assert_eq!(
            follow_changes(&remote, &mine, &followed),
            vec![
                FollowChange::Follow(remote[0].clone()),
                FollowChange::Unfollow("dropped".into()),
                FollowChange::Note(remote[3].clone()),
            ]
        );
    }
}
