//! OPML, the list of shows podcast apps export (AntennaPod, Pocket Casts and most others).
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use crate::{Error, Podcast, Result};

/// The feed addresses an OPML export lists, in order, each once.
pub fn feeds(xml: &str) -> Result<Vec<String>> {
    let document = roxmltree::Document::parse(xml)
        .map_err(|error| Error::Feed(format!("This isn't an OPML file: {error}")))?;
    let mut seen = std::collections::HashSet::new();
    Ok(document
        .descendants()
        .filter(|node| node.tag_name().name().eq_ignore_ascii_case("outline"))
        .filter_map(|outline| {
            outline
                .attributes()
                .find(|attribute| attribute.name().eq_ignore_ascii_case("xmlUrl"))
                .map(|attribute| attribute.value().trim().to_owned())
        })
        .filter(|url| url.starts_with("http"))
        .filter(|url| seen.insert(url.clone()))
        .collect())
}

/// The shows as an OPML export other apps can import.
pub fn export(shows: &[Podcast]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head><title>muSE podcasts</title></head>\n  <body>\n",
    );
    for show in shows {
        out.push_str(&format!(
            "    <outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\"/>\n",
            escape(&show.title),
            escape(&show.feed_url)
        ));
    }
    out.push_str("  </body>\n</opml>\n");
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_feeds_from_nested_outlines() {
        let xml = r#"<opml version="1.0"><body>
            <outline text="feeds">
              <outline type="rss" text="A" xmlUrl="https://a.example/feed"/>
              <outline type="rss" text="B" xmlurl=" https://b.example/rss "/>
              <outline type="rss" text="A again" xmlUrl="https://a.example/feed"/>
              <outline type="link" text="Not a feed" url="https://c.example"/>
            </outline></body></opml>"#;
        assert_eq!(feeds(xml).unwrap(), vec!["https://a.example/feed", "https://b.example/rss"]);
    }

    #[test]
    fn export_reads_back() {
        let shows = vec![Podcast {
            feed_url: "https://a.example/feed?x=1&y=2".into(),
            title: "Tom & Jerry's \"Show\"".into(),
            ..Podcast::default()
        }];
        let xml = export(&shows);
        assert_eq!(feeds(&xml).unwrap(), vec!["https://a.example/feed?x=1&y=2"]);
        assert!(xml.contains("Tom &amp; Jerry's &quot;Show&quot;"));
    }
}
