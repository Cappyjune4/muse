//! Finding shows: Apple's podcast directory and fyyd, neither of which needs a key.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use serde::Deserialize;

use crate::Result;

const APPLE: &str = "https://itunes.apple.com/search";
const FYYD: &str = "https://api.fyyd.de/0.2/search/podcast";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Found {
    pub title: String,
    pub author: String,
    pub art: String,
    pub feed_url: String,
    /// Which directory found it, to show beside it.
    pub directory: &'static str,
}

#[derive(Deserialize)]
struct AppleReply {
    #[serde(default)]
    results: Vec<AppleShow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppleShow {
    collection_name: Option<String>,
    artist_name: Option<String>,
    artwork_url600: Option<String>,
    feed_url: Option<String>,
}

#[derive(Deserialize)]
struct FyydReply {
    #[serde(default)]
    data: Vec<FyydShow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FyydShow {
    title: Option<String>,
    author: Option<String>,
    #[serde(rename = "imgURL")]
    img_url: Option<String>,
    #[serde(rename = "xmlURL")]
    xml_url: Option<String>,
}

/// Shows matching `query` from both directories, Apple's first, each feed once. A directory
/// that fails leaves only the other's results; both failing is an error.
pub async fn search(client: &reqwest::Client, query: &str) -> Result<Vec<Found>> {
    let (apple, fyyd) = tokio::join!(apple(client, query), fyyd(client, query));
    if let (Err(error), Err(_)) = (&apple, &fyyd) {
        return Err(crate::Error::Http(error.to_string()));
    }
    Ok(merge(apple.unwrap_or_default(), fyyd.unwrap_or_default()))
}

async fn apple(client: &reqwest::Client, query: &str) -> Result<Vec<Found>> {
    let reply: AppleReply = client
        .get(APPLE)
        .query(&[("media", "podcast"), ("limit", "30"), ("term", query)])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(reply
        .results
        .into_iter()
        .filter_map(|show| {
            Some(Found {
                feed_url: show.feed_url?,
                title: show.collection_name.unwrap_or_default(),
                author: show.artist_name.unwrap_or_default(),
                art: show.artwork_url600.unwrap_or_default(),
                directory: "Apple Podcasts",
            })
        })
        .collect())
}

async fn fyyd(client: &reqwest::Client, query: &str) -> Result<Vec<Found>> {
    let reply: FyydReply = client
        .get(FYYD)
        .query(&[("count", "20"), ("title", query)])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(reply
        .data
        .into_iter()
        .filter_map(|show| {
            Some(Found {
                feed_url: show.xml_url?,
                title: show.title.unwrap_or_default(),
                author: show.author.unwrap_or_default(),
                art: show.img_url.unwrap_or_default(),
                directory: "fyyd",
            })
        })
        .collect())
}

/// Both lists, the first's entries first, without a feed twice (ignoring case and a final /).
fn merge(first: Vec<Found>, second: Vec<Found>) -> Vec<Found> {
    let mut seen = std::collections::HashSet::new();
    first
        .into_iter()
        .chain(second)
        .filter(|found| seen.insert(found.feed_url.trim_end_matches('/').to_lowercase()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_directories_replies() {
        let apple: AppleReply = serde_json::from_str(
            r#"{"resultCount":2,"results":[
                {"collectionName":"Show","artistName":"Host","artworkUrl600":"https://a/600.jpg","feedUrl":"https://feeds.example/show"},
                {"collectionName":"No feed"}]}"#,
        )
        .unwrap();
        assert_eq!(apple.results.len(), 2);
        assert_eq!(apple.results[0].feed_url.as_deref(), Some("https://feeds.example/show"));
        let fyyd: FyydReply = serde_json::from_str(
            r#"{"status":1,"data":[{"title":"Show","author":"Host","imgURL":"https://f/i.jpg","xmlURL":"https://FEEDS.example/show/"}]}"#,
        )
        .unwrap();
        assert_eq!(fyyd.data[0].xml_url.as_deref(), Some("https://FEEDS.example/show/"));
    }

    #[test]
    fn merging_keeps_each_feed_once() {
        let found = |feed: &str, directory| Found {
            title: String::new(),
            author: String::new(),
            art: String::new(),
            feed_url: feed.into(),
            directory,
        };
        let merged = merge(
            vec![found("https://feeds.example/show", "Apple Podcasts")],
            vec![found("https://FEEDS.example/show/", "fyyd"), found("https://other.example/rss", "fyyd")],
        );
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].directory, "Apple Podcasts");
        assert_eq!(merged[1].feed_url, "https://other.example/rss");
    }
}
