//! Against real feeds and directories; run with `cargo test -p podcasts -- --ignored`.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.
#![allow(clippy::print_stdout, reason = "the live tests show what they found")]

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("muSE-tests")
        .build()
        .unwrap()
}

#[tokio::test]
#[ignore = "reaches the internet"]
async fn reads_a_real_feed() {
    // NASA's Houston We Have a Podcast: a long-running public feed.
    let feed = "https://www.nasa.gov/feeds/podcasts/houston-we-have-a-podcast";
    let (show, episodes) = podcasts::feed::fetch(&client(), feed).await.unwrap();
    println!("{} by {:?}: {} episodes, art {:?}", show.title, show.author, episodes.len(), show.art);
    assert!(!show.title.is_empty());
    assert!(episodes.len() > 10);
    let newest = &episodes[0];
    println!("newest: {:?} {} ms, published {}", newest.title, newest.duration_ms, newest.published);
    assert!(newest.audio_url.starts_with("http"));
    assert!(newest.published > 0, "dates read");
    assert!(episodes.windows(2).all(|pair| pair[0].published >= pair[1].published));
}

#[tokio::test]
#[ignore = "reaches the internet"]
async fn searches_both_directories() {
    let found = podcasts::search::search(&client(), "radiolab").await.unwrap();
    for show in found.iter().take(5) {
        println!("{} — {} [{}] {}", show.title, show.author, show.directory, show.feed_url);
    }
    assert!(found.iter().any(|show| show.directory == "Apple Podcasts"));
    assert!(found.iter().any(|show| show.title.to_lowercase().contains("radiolab")));
}

#[tokio::test]
#[ignore = "reaches the internet"]
async fn follows_found_shows_and_reads_them_back() {
    let found = podcasts::search::search(&client(), "radiolab").await.unwrap();
    let first = found.first().expect("a result");
    let (show, episodes) = podcasts::feed::fetch(&client(), &first.feed_url).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let store = podcasts::store::Store::open(folder.path()).unwrap();
    store.save_show(show.clone(), episodes.clone()).unwrap();
    let key = episodes[0].key();
    store.save_position(&key, 120_000, episodes[0].duration_ms.max(600_000)).unwrap();
    let reopened = podcasts::store::Store::open(folder.path()).unwrap();
    assert_eq!(reopened.in_progress()[0].episode.key(), key);
    let opml = podcasts::opml::export(&reopened.shows());
    assert_eq!(podcasts::opml::feeds(&opml).unwrap(), vec![show.feed_url]);
    println!("followed {} with {} episodes; OPML round-trips", show.title, episodes.len());
}
