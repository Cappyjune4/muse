//! muSE share links in this app: Share on a Jellyfin item makes one, and opening one shows the
//! item from whichever Jellyfin source here holds it.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use async_channel::Receiver;
use library::{ReadCancellation, SourceKind};
use localization::msgid;
use muse_links::Link;
use sources::SourceId;

use crate::route::Route;
use crate::source::SourceOwner;

pub use muse_links::is_muse_link;

/// The muSE link to a Jellyfin item, by Rufin's kind (`track`, `album`, `artist`, `playlist`)
/// and the source's object id for it (`jellyfin:album:<id>`).
pub fn link(kind: &str, object_id: &str) -> Option<String> {
    let id = object_id.strip_prefix(&format!("jellyfin:{kind}:"))?;
    Link::of_jellyfin(kind, id).map(|link| link.url())
}

/// What opening a link shows.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "bindings", derive(uniffi::Record))]
pub struct MuseLinkOpened {
    /// The page: the album, artist or playlist; a song's album.
    pub route: Route,
    /// A song link's track, by media URI, so the page can play or mark it.
    pub track: Option<String>,
}

/// Finds what a muSE link names among this app's Jellyfin sources.
pub fn open(owner: &SourceOwner, url: String) -> Receiver<Result<MuseLinkOpened, String>> {
    owner.reply(move |owner, catalog| async move {
        let link = Link::parse(&url).ok_or_else(|| msgid("This is not a muSE link").to_string())?;
        let Some((kind, id)) = link.jellyfin_item() else {
            return Err(msgid("Podcast and radio links open in a later version of muSE").to_string());
        };
        let object = format!("jellyfin:{kind}:{id}");
        let sources: Vec<SourceId> = owner
            .shared
            .settings
            .load()
            .sources
            .configured
            .iter()
            .filter(|configured| configured.configuration.source_kind() == Some(SourceKind::Jellyfin))
            .map(|configured| configured.configuration.source_id.clone())
            .collect();
        if sources.is_empty() {
            return Err(msgid("Sign in to Jellyfin to open this link").to_string());
        }
        for source in &sources {
            let found = match kind {
                "album" => {
                    let uri = library::source_entity_uri(source, "album", &object);
                    catalog.item(&uri).map(|_| MuseLinkOpened {
                        route: Route::AlbumDetail(uri),
                        track: None,
                    })
                }
                "artist" => {
                    let uri = library::source_entity_uri(source, "artist", &object);
                    catalog.item(&uri).map(|_| MuseLinkOpened {
                        route: Route::ArtistDetail(uri),
                        track: None,
                    })
                }
                "playlist" => catalog.source_playlist(source, &object).map(|key| MuseLinkOpened {
                    route: Route::PlaylistDetail(key),
                    track: None,
                }),
                "track" => {
                    let uri = library::source_entity_uri(source, "track", &object);
                    catalog
                        .track(&uri, &ReadCancellation::new())
                        .await
                        .ok()
                        .flatten()
                        .and_then(|track| track.links.album_media_uri)
                        .map(|album| MuseLinkOpened {
                            route: Route::AlbumDetail(album),
                            track: Some(uri),
                        })
                }
                _ => None,
            };
            if let Some(found) = found {
                return Ok(found);
            }
        }
        Err(msgid("This item is not in your Jellyfin library here yet").to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jellyfin_objects_share_as_muse_links() {
        assert_eq!(
            link("album", "jellyfin:album:ae54e188544b46e351d3ce1563bf9708").as_deref(),
            Some("https://apps.cappy-june.com/s/album/rlThiFRLRuNR084VY7-XCA")
        );
        assert_eq!(
            link("track", "jellyfin:track:ae54e188544b46e351d3ce1563bf9708").as_deref(),
            Some("https://apps.cappy-june.com/s/song/rlThiFRLRuNR084VY7-XCA")
        );
        assert_eq!(link("album", "emby:album:10"), None);
    }
}
