//! Reading a podcast feed: RSS 2.0 with the iTunes, Podcasting 2.0 and Podlove additions most
//! shows use. Read as muSE's other apps read it, so episodes get the same guids there and here.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use roxmltree::{Document, Node, ParsingOptions};

use crate::text::plain;
use crate::{Chapter, Episode, Error, Podcast, Result};

const ITUNES: &str = "http://www.itunes.com/dtds/podcast-1.0.dtd";
const PODCAST: &str = "https://podcastindex.org/namespace/1.0";
const PODLOVE: &str = "http://podlove.org/simple-chapters";
const CONTENT: &str = "http://purl.org/rss/1.0/modules/content/";

/// Show notes beyond this are cut; a description beyond the second.
const NOTES_LIMIT: usize = 1500;
const DESCRIPTION_LIMIT: usize = 1000;

/// Downloads `feed_url` and reads it.
pub async fn fetch(client: &reqwest::Client, feed_url: &str) -> Result<(Podcast, Vec<Episode>)> {
    let response = client.get(feed_url).send().await?;
    if !response.status().is_success() {
        return Err(Error::Http(format!("Feed returned {}", response.status().as_u16())));
    }
    let body = response.text().await?;
    parse(feed_url, &body, crate::now_millis())
}

/// Reads a feed's text. The show keeps `feed_url` as its address whatever the feed calls itself,
/// so follows and episode keys stay as they were subscribed.
pub fn parse(feed_url: &str, xml: &str, now: i64) -> Result<(Podcast, Vec<Episode>)> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(xml, options)
        .map_err(|error| Error::Feed(format!("This isn't a podcast feed: {error}")))?;
    let channel = document
        .descendants()
        .find(|node| node.has_tag_name("channel"))
        .ok_or_else(|| Error::Feed("This isn't a podcast feed".into()))?;

    let image_url = child(channel, "image")
        .and_then(|image| text_of(image, "url"))
        .unwrap_or_default();
    let art = child_ns(channel, ITUNES, "image")
        .and_then(|image| image.attribute("href"))
        .map(str::to_owned)
        .filter(|art| !art.is_empty())
        .unwrap_or(image_url);
    let description = text_of(channel, "description")
        .or_else(|| text_ns(channel, ITUNES, "summary"))
        .unwrap_or_default();
    let title = text_of(channel, "title").unwrap_or_default();
    let podcast = Podcast {
        feed_url: feed_url.to_owned(),
        title: if title.is_empty() { feed_url.to_owned() } else { title },
        author: text_ns(channel, ITUNES, "author").unwrap_or_default(),
        art,
        description: cut(&plain(&description), DESCRIPTION_LIMIT),
        last_refresh: now,
    };

    let mut episodes: Vec<Episode> = channel
        .children()
        .filter(|node| node.has_tag_name("item"))
        .filter_map(|item| episode(feed_url, item))
        .collect();
    // Newest first; a stable sort keeps the feed's order for episodes of the same date.
    episodes.sort_by(|a, b| b.published.cmp(&a.published));
    Ok((podcast, episodes))
}

fn episode(feed_url: &str, item: Node<'_, '_>) -> Option<Episode> {
    let enclosure = child(item, "enclosure")?;
    let audio_url = enclosure.attribute("url").unwrap_or_default().trim().to_owned();
    if !audio_url.starts_with("http") {
        return None;
    }
    let guid = text_of(item, "guid")
        .filter(|guid| !guid.is_empty())
        .unwrap_or_else(|| audio_url.clone());
    // The longest of the notes a feed gives: summaries are often a line, content the lot.
    let notes = [
        text_of(item, "description"),
        text_ns(item, ITUNES, "summary"),
        text_ns(item, CONTENT, "encoded"),
    ]
    .into_iter()
    .flatten()
    .max_by_key(String::len)
    .unwrap_or_default();
    let title = text_of(item, "title").unwrap_or_default();
    let chapters = child_ns(item, PODLOVE, "chapters")
        .map(|chapters| {
            chapters
                .children()
                .filter(|node| node.tag_name().name() == "chapter")
                .filter_map(|chapter| {
                    let start_ms = clock_ms(chapter.attribute("start")?)?;
                    Some((start_ms, chapter.attribute("title").unwrap_or_default().trim()))
                })
                .enumerate()
                .map(|(index, (start_ms, title))| Chapter {
                    start_ms,
                    title: if title.is_empty() {
                        format!("Chapter {}", index + 1)
                    } else {
                        title.to_owned()
                    },
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Episode {
        feed_url: feed_url.to_owned(),
        guid,
        title: if title.is_empty() { "Untitled episode".into() } else { title },
        audio_url,
        published: text_of(item, "pubDate").map_or(0, |date| date_ms(&date)),
        duration_ms: text_ns(item, ITUNES, "duration").and_then(|d| clock_ms(&d)).unwrap_or(0),
        size_bytes: enclosure
            .attribute("length")
            .and_then(|length| length.trim().parse().ok())
            .unwrap_or(0),
        art: child_ns(item, ITUNES, "image")
            .and_then(|image| image.attribute("href"))
            .unwrap_or_default()
            .to_owned(),
        notes: cut(&plain(&notes), NOTES_LIMIT),
        chapters_url: child_ns(item, PODCAST, "chapters")
            .and_then(|chapters| chapters.attribute("url"))
            .unwrap_or_default()
            .to_owned(),
        chapters,
    })
}

/// A child without a namespace (plain RSS).
fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name && child.tag_name().namespace().is_none())
}

fn child_ns<'a, 'i>(node: Node<'a, 'i>, namespace: &str, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|child| {
        child.is_element()
            && child.tag_name().name() == name
            // Some feeds write the namespaces with a trailing slash or in another case.
            && child.tag_name().namespace().is_some_and(|ns| {
                ns.trim_end_matches('/').eq_ignore_ascii_case(namespace.trim_end_matches('/'))
            })
    })
}

fn text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(Node::is_text)
        .filter_map(|text| text.text())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn text_of(node: Node<'_, '_>, name: &str) -> Option<String> {
    child(node, name).map(text)
}

fn text_ns(node: Node<'_, '_>, namespace: &str, name: &str) -> Option<String> {
    child_ns(node, namespace, name).map(text)
}

fn cut(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// `itunes:duration` and chapter starts: seconds, `mm:ss` or `hh:mm:ss`, with fractions.
pub(crate) fn clock_ms(text: &str) -> Option<i64> {
    let mut total = 0.0_f64;
    for part in text.trim().split(':') {
        total = total * 60.0 + part.trim().parse::<f64>().ok()?;
    }
    (total.is_finite() && total >= 0.0).then(|| (total * 1000.0) as i64)
}

/// RSS dates (RFC 822/2822), with the variations feeds really use; 0 when none fits.
pub(crate) fn date_ms(text: &str) -> i64 {
    use time::format_description::well_known::{Rfc2822, Rfc3339};
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let parsed = time::OffsetDateTime::parse(&text, &Rfc2822)
        .or_else(|_| time::OffsetDateTime::parse(&text, &Rfc3339))
        .ok()
        .or_else(|| loose_date(&text));
    parsed.map_or(0, |date| {
        i64::try_from(date.unix_timestamp_nanos() / 1_000_000).unwrap_or(0)
    })
}

/// `[Day, ]d Mon yyyy hh:mm[:ss] zone`, where zone is a name (GMT, EST...) or ±hhmm; the
/// strict parser refuses most named zones and missing seconds.
fn loose_date(text: &str) -> Option<time::OffsetDateTime> {
    let mut words: Vec<&str> = text.split(' ').collect();
    if words.first().is_some_and(|day| day.ends_with(',')) {
        words.remove(0);
    }
    let [day, month, year, clock, zone] = words[..] else {
        return None;
    };
    let month = match month.get(..3)?.to_ascii_lowercase().as_str() {
        "jan" => time::Month::January,
        "feb" => time::Month::February,
        "mar" => time::Month::March,
        "apr" => time::Month::April,
        "may" => time::Month::May,
        "jun" => time::Month::June,
        "jul" => time::Month::July,
        "aug" => time::Month::August,
        "sep" => time::Month::September,
        "oct" => time::Month::October,
        "nov" => time::Month::November,
        "dec" => time::Month::December,
        _ => return None,
    };
    let mut year: i32 = year.parse().ok()?;
    if year < 100 {
        year += 2000;
    }
    let mut clock = clock.split(':').map(|part| part.parse::<u8>().ok());
    let (hour, minute) = (clock.next()??, clock.next()??);
    let second = clock.next().flatten().unwrap_or(0);
    let offset_minutes: i32 = match zone.to_ascii_uppercase().as_str() {
        "GMT" | "UT" | "UTC" | "Z" => 0,
        "EST" => -300,
        "EDT" => -240,
        "CST" => -360,
        "CDT" => -300,
        "MST" => -420,
        "MDT" => -360,
        "PST" => -480,
        "PDT" => -420,
        "BST" => 60,
        "CET" => 60,
        "CEST" => 120,
        "AEST" => 600,
        "AEDT" => 660,
        signed => {
            let (sign, digits) = if let Some(digits) = signed.strip_prefix('+') {
                (1, digits)
            } else {
                (-1, signed.strip_prefix('-')?)
            };
            let digits = digits.replace(':', "");
            let hours: i32 = digits.get(..2)?.parse().ok()?;
            let minutes: i32 = digits.get(2..4).unwrap_or("0").parse().ok()?;
            sign * (hours * 60 + minutes)
        }
    };
    let date = time::Date::from_calendar_date(year, month, day.parse().ok()?).ok()?;
    let time = time::Time::from_hms(hour, minute, second).ok()?;
    let offset = time::UtcOffset::from_whole_seconds(offset_minutes * 60).ok()?;
    Some(time::PrimitiveDateTime::new(date, time).assume_offset(offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"
     xmlns:podcast="https://podcastindex.org/namespace/1.0"
     xmlns:psc="http://podlove.org/simple-chapters"
     xmlns:content="http://purl.org/rss/1.0/modules/content/">
  <channel>
    <title>Example Show</title>
    <image><url>https://example.org/rss-image.jpg</url><title>Not the show title</title></image>
    <itunes:author>Example People</itunes:author>
    <itunes:image href="https://example.org/cover.jpg"/>
    <description><![CDATA[<p>A show <b>about</b> things.</p>]]></description>
    <item>
      <title>Older</title>
      <guid isPermaLink="false">ep-1</guid>
      <pubDate>Mon, 02 Nov 2026 08:00:00 GMT</pubDate>
      <itunes:duration>45:30</itunes:duration>
      <enclosure url="https://cdn.example.org/1.mp3" length="1234" type="audio/mpeg"/>
      <description>Short.</description>
      <content:encoded><![CDATA[<p>Long &amp; full notes.</p>]]></content:encoded>
      <psc:chapters version="1.2">
        <psc:chapter start="00:00:00" title="Intro"/>
        <psc:chapter start="00:05:30.5" title=""/>
      </psc:chapters>
    </item>
    <item>
      <title>Newer</title>
      <pubDate>Tue, 3 Nov 2026 10:15 EST</pubDate>
      <itunes:duration>3725</itunes:duration>
      <itunes:image href="https://example.org/ep2.jpg"/>
      <enclosure url="https://cdn.example.org/2.mp3" type="audio/mpeg"/>
      <podcast:chapters url="https://example.org/2.json" type="application/json+chapters"/>
    </item>
    <item>
      <title>Video only, no enclosure</title>
      <guid>ep-3</guid>
    </item>
  </channel>
</rss>"#;

    #[test]
    fn reads_the_show_and_its_episodes_newest_first() {
        let (show, episodes) = parse("https://example.org/feed.xml", FEED, 42).unwrap();
        assert_eq!(show.title, "Example Show");
        assert_eq!(show.author, "Example People");
        assert_eq!(show.art, "https://example.org/cover.jpg");
        assert_eq!(show.description, "A show about things.");
        assert_eq!(show.last_refresh, 42);

        assert_eq!(episodes.len(), 2, "the item without audio is left out");
        let (newer, older) = (&episodes[0], &episodes[1]);
        assert_eq!(newer.title, "Newer");
        // No guid: the audio address stands in, as in muSE's other apps.
        assert_eq!(newer.guid, "https://cdn.example.org/2.mp3");
        assert_eq!(newer.duration_ms, 3_725_000);
        assert_eq!(newer.art, "https://example.org/ep2.jpg");
        assert_eq!(newer.chapters_url, "https://example.org/2.json");
        // 10:15 EST is 15:15 UTC.
        assert_eq!(newer.published, 1_793_718_900_000);

        assert_eq!(older.key(), "https://example.org/feed.xml|ep-1");
        assert_eq!(older.duration_ms, 2_730_000);
        assert_eq!(older.size_bytes, 1234);
        assert_eq!(older.notes, "Long & full notes.");
        assert_eq!(older.published, 1_793_606_400_000);
        assert_eq!(
            older.chapters,
            vec![
                Chapter { start_ms: 0, title: "Intro".into() },
                Chapter { start_ms: 330_500, title: "Chapter 2".into() },
            ]
        );
    }

    #[test]
    fn a_show_without_a_title_is_named_by_its_feed() {
        let xml = "<rss><channel><item><enclosure url='https://x.org/a.mp3'/></item></channel></rss>";
        let (show, episodes) = parse("https://x.org/feed", xml, 0).unwrap();
        assert_eq!(show.title, "https://x.org/feed");
        assert_eq!(episodes[0].title, "Untitled episode");
    }

    #[test]
    fn refuses_what_is_not_a_feed() {
        assert!(parse("https://x.org", "<html><body>Hi</body></html>", 0).is_err());
        assert!(parse("https://x.org", "not xml", 0).is_err());
    }

    #[test]
    fn reads_durations_and_dates_as_feeds_write_them() {
        assert_eq!(clock_ms("90"), Some(90_000));
        assert_eq!(clock_ms("1:02:03"), Some(3_723_000));
        assert_eq!(clock_ms(" 05:00 "), Some(300_000));
        assert_eq!(clock_ms("soon"), None);

        assert_eq!(date_ms("Mon, 02 Nov 2026 08:00:00 +0000"), 1_793_606_400_000);
        assert_eq!(date_ms("2 Nov 2026 09:00:00 +0100"), 1_793_606_400_000);
        assert_eq!(date_ms("Mon,  02 Nov 2026 00:00:00 PST"), 1_793_606_400_000);
        assert_eq!(date_ms("2026-11-02T08:00:00Z"), 1_793_606_400_000);
        assert_eq!(date_ms("sometime"), 0);
    }
}
