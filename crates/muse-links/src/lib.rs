//! muSE share links: plain https on muSE's own domain, so chat apps make them tappable, and
//! short, as `https://apps.cappy-june.com/s/album/rlThiFRLRuNR084VY7-XCA`.
//!
//! Jellyfin links carry only the item id (32 hex digits packed into 22 characters), never the
//! server or a token: both ends are signed in to the same server already. Podcast links carry
//! their feed address. The page at `/s/` is the fallback when a link opens in a browser.
//!
//! The format is the one muSE for Android and muSE for desktop make (`Share.kt`), so links go
//! both ways between them and this app.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// The host links are made on and opened from.
pub const HOST: &str = "apps.cappy-june.com";
const BASE: &str = "https://apps.cappy-june.com/s/";

/// The largest station a link may unpack to; a damaged link must not unpack into something huge.
const STATION_LIMIT: u64 = 16 * 1024;

/// Something one muSE hands another.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Link {
    /// A Jellyfin track, by its 32-hex-digit id.
    Song(String),
    Album(String),
    Playlist(String),
    Artist(String),
    Station(Station),
    /// A podcast, by its feed address.
    Show(String),
    /// An episode: its show's feed and [`tag`] of its guid.
    Episode { feed: String, tag: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Station {
    /// One of ABC's stations, by its slug.
    Abc(String),
    /// A radio-browser.info station, by its uuid.
    RadioBrowser(String),
    /// A station typed in by hand: its stream address and name go along.
    Custom {
        stream: String,
        title: String,
        art: String,
    },
}

impl Link {
    /// The Jellyfin item this links to, as `(kind, id)` with Rufin's kind names: `track`,
    /// `album`, `playlist` or `artist`.
    pub fn jellyfin_item(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Song(id) => Some(("track", id)),
            Self::Album(id) => Some(("album", id)),
            Self::Playlist(id) => Some(("playlist", id)),
            Self::Artist(id) => Some(("artist", id)),
            _ => None,
        }
    }

    /// The link to a Jellyfin item of Rufin's `kind` (`track`, `album`, `playlist`, `artist`).
    pub fn of_jellyfin(kind: &str, id: &str) -> Option<Self> {
        let id = normalize_id(id)?;
        Some(match kind {
            "track" => Self::Song(id),
            "album" => Self::Album(id),
            "playlist" => Self::Playlist(id),
            "artist" => Self::Artist(id),
            _ => return None,
        })
    }

    /// The link's address.
    pub fn url(&self) -> String {
        let rest = match self {
            Self::Song(id) => format!("song/{}", pack(id)),
            Self::Album(id) => format!("album/{}", pack(id)),
            Self::Playlist(id) => format!("playlist/{}", pack(id)),
            Self::Artist(id) => format!("artist/{}", pack(id)),
            Self::Station(Station::Abc(slug)) => format!("station/abc/{slug}"),
            Self::Station(Station::RadioBrowser(uuid)) => format!("station/{}", pack(uuid)),
            Self::Station(Station::Custom { stream, title, art }) => {
                let mut entry = serde_json::Map::new();
                entry.insert("kind".into(), "RADIO".into());
                entry.insert("id".into(), stream.clone().into());
                entry.insert("title".into(), title.clone().into());
                if art.starts_with("http") {
                    entry.insert("art".into(), art.clone().into());
                }
                entry.insert("tuneUrl".into(), stream.clone().into());
                let json = serde_json::Value::Object(entry).to_string();
                format!("station/x/{}", URL_SAFE_NO_PAD.encode(deflate(json.as_bytes())))
            }
            Self::Show(feed) => format!("show/{}", bare(feed)),
            Self::Episode { feed, tag } => format!("episode/{tag}/{}", bare(feed)),
        };
        format!("{BASE}{rest}")
    }

    /// Reads a link; None when it is not a muSE link, or not one this version understands.
    pub fn parse(url: &str) -> Option<Self> {
        let url = url.trim();
        let rest = strip_prefix_ignore_case(url, BASE)?;
        let rest = rest.split('#').next().unwrap_or_default();
        if rest.is_empty() {
            return None;
        }
        let (kind, arg) = rest.split_once('/').unwrap_or((rest, ""));
        // Ids never hold / or ?, so a trailing slash or an appended ?utm=... is ignored.
        let first = |s: &str| {
            s.split('/')
                .next()
                .unwrap_or_default()
                .split('?')
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        let jellyfin = || unpack(&first(arg)).filter(|id| id.len() == 32);
        Some(match kind {
            "song" => Self::Song(jellyfin()?),
            "album" => Self::Album(jellyfin()?),
            "playlist" => Self::Playlist(jellyfin()?),
            "artist" => Self::Artist(jellyfin()?),
            "station" => Self::Station(if let Some(slug) = arg.strip_prefix("abc/") {
                Station::Abc(first(slug)).filter_empty()?
            } else if let Some(packed) = arg.strip_prefix("x/") {
                custom_station(&first(packed))?
            } else {
                // 32 hex digits back into a uuid's 8-4-4-4-12 groups.
                let mut uuid = String::with_capacity(36);
                for (index, digit) in jellyfin()?.chars().enumerate() {
                    if matches!(index, 8 | 12 | 16 | 20) {
                        uuid.push('-');
                    }
                    uuid.push(digit);
                }
                Station::RadioBrowser(uuid)
            }),
            "show" => Self::Show(feed(arg)?),
            "episode" => {
                let (tag, feed_part) = arg.split_once('/')?;
                if tag.len() != 8 {
                    return None;
                }
                Self::Episode {
                    feed: feed(feed_part)?,
                    tag: tag.to_owned(),
                }
            }
            _ => return None,
        })
    }
}

trait FilterEmpty: Sized {
    fn filter_empty(self) -> Option<Self>;
}

impl FilterEmpty for Station {
    fn filter_empty(self) -> Option<Self> {
        match &self {
            Self::Abc(slug) if slug.is_empty() => None,
            _ => Some(self),
        }
    }
}

/// A short, stable tag for an episode guid: the first 8 characters of its SHA-256, base64url.
pub fn tag(guid: &str) -> String {
    let digest = Sha256::digest(guid.as_bytes());
    URL_SAFE_NO_PAD.encode(digest).chars().take(8).collect()
}

/// Whether `url` is on muSE's link address at all, understood or not.
pub fn is_muse_link(url: &str) -> bool {
    strip_prefix_ignore_case(url.trim(), BASE).is_some()
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    let rest = text.get(prefix.len()..)?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

/// A Jellyfin id or a uuid as 32 lowercase hex digits; None for anything else.
fn normalize_id(id: &str) -> Option<String> {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    (hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

/// 32 hex digits (a Jellyfin id, or a uuid without its dashes) as 22 characters.
fn pack(id: &str) -> String {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .filter_map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect();
    URL_SAFE_NO_PAD.encode(bytes)
}

fn unpack(packed: &str) -> Option<String> {
    let bytes = URL_SAFE_NO_PAD.decode(packed).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Feeds are almost always https, so the link leaves that off; an http feed keeps its scheme.
fn bare(feed: &str) -> &str {
    feed.strip_prefix("https://").unwrap_or(feed)
}

fn feed(part: &str) -> Option<String> {
    if !part.contains('.') {
        return None;
    }
    Some(if part.starts_with("http://") {
        part.to_owned()
    } else {
        format!("https://{part}")
    })
}

fn custom_station(packed: &str) -> Option<Station> {
    let compressed = URL_SAFE_NO_PAD.decode(packed).ok()?;
    let mut json = String::new();
    flate2::read::DeflateDecoder::new(compressed.as_slice())
        .take(STATION_LIMIT)
        .read_to_string(&mut json)
        .ok()?;
    let entry: serde_json::Value = serde_json::from_str(&json).ok()?;
    let text = |key: &str| entry.get(key).and_then(|v| v.as_str()).unwrap_or_default();
    if text("kind") != "RADIO" || !text("id").starts_with("http") {
        return None;
    }
    let stream = Some(text("tuneUrl"))
        .filter(|tune| !tune.is_empty())
        .unwrap_or(text("id"));
    Some(Station::Custom {
        stream: stream.to_owned(),
        title: text("title").to_owned(),
        art: text("art").to_owned(),
    })
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    // Writing to a Vec cannot fail.
    let _ = encoder.write_all(data);
    encoder.finish().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ae54e188544b46e351d3ce1563bf9708";

    #[test]
    fn jellyfin_links_round_trip_in_22_characters() {
        for link in [
            Link::Song(ID.into()),
            Link::Album(ID.into()),
            Link::Playlist(ID.into()),
            Link::Artist(ID.into()),
        ] {
            let url = link.url();
            let packed = url.rsplit('/').next().unwrap();
            assert_eq!(packed.len(), 22, "{url}");
            assert_eq!(Link::parse(&url), Some(link));
        }
    }

    #[test]
    fn reads_the_album_link_muse_for_android_makes() {
        // Share.kt's own example.
        let url = "https://apps.cappy-june.com/s/album/rlThiFRLRuNR084VY7-XCA";
        assert_eq!(Link::parse(url), Some(Link::Album(ID.into())));
        assert_eq!(Link::Album(ID.into()).url(), url);
    }

    #[test]
    fn ignores_case_of_the_address_a_trailing_slash_and_tracking() {
        let url = "HTTPS://Apps.Cappy-June.com/s/album/rlThiFRLRuNR084VY7-XCA/?utm_source=x#top";
        assert_eq!(Link::parse(url), Some(Link::Album(ID.into())));
    }

    #[test]
    fn makes_links_from_rufin_jellyfin_items() {
        let dashed = "AE54E188-544B-46E3-51D3-CE1563BF9708";
        assert_eq!(
            Link::of_jellyfin("album", dashed),
            Some(Link::Album(ID.into()))
        );
        assert_eq!(Link::of_jellyfin("genre", ID), None);
        assert_eq!(Link::of_jellyfin("album", "not-an-id"), None);
        assert_eq!(Link::Song(ID.into()).jellyfin_item(), Some(("track", ID)));
    }

    #[test]
    fn podcasts_carry_their_feed_without_https() {
        let show = Link::Show("https://feeds.example.org/show.xml".into());
        assert_eq!(show.url(), "https://apps.cappy-june.com/s/show/feeds.example.org/show.xml");
        assert_eq!(Link::parse(&show.url()), Some(show));
        let http = Link::Show("http://old.example.org/rss".into());
        assert_eq!(Link::parse(&http.url()), Some(http));

        let episode = Link::Episode {
            feed: "https://feeds.example.org/show.xml".into(),
            tag: tag("guid-123"),
        };
        assert_eq!(Link::parse(&episode.url()), Some(episode));
    }

    #[test]
    fn episode_tag_is_eight_characters_of_the_guid_hash() {
        // base64url(sha256("guid-123"))[..8], as Share.tag makes it.
        let t = tag("guid-123");
        assert_eq!(t, "fknK3zrJ");
        assert_ne!(t, tag("guid-124"));
    }

    #[test]
    fn stations_round_trip() {
        for station in [
            Station::Abc("triplej".into()),
            Station::RadioBrowser("960e57c5-0601-11e8-ae97-52543be04c81".into()),
            Station::Custom {
                stream: "https://stream.example.org/live.mp3".into(),
                title: "Example FM".into(),
                art: "https://example.org/logo.png".into(),
            },
        ] {
            let link = Link::Station(station);
            assert_eq!(Link::parse(&link.url()), Some(link));
        }
    }

    #[test]
    fn rejects_what_is_not_a_muse_link() {
        for url in [
            "https://rufin.app/room#abc",
            "https://apps.cappy-june.com/s/",
            "https://apps.cappy-june.com/s/album/",
            "https://apps.cappy-june.com/s/album/short",
            "https://apps.cappy-june.com/s/nothing/rlThiFRLRuNR084VY7-XCA",
            "https://apps.cappy-june.com/s/episode/abc/feeds.example.org/x",
            "https://apps.cappy-june.com/s/show/nodots",
            "https://apps.cappy-june.com/s/station/x/!!!",
        ] {
            assert_eq!(Link::parse(url), None, "{url}");
        }
        assert!(is_muse_link("https://apps.cappy-june.com/s/whatever"));
        assert!(!is_muse_link("https://example.org/s/album/x"));
    }
}
