# muSE: a modified version of Rufin

muSE is a fork of [Rufin](https://github.com/rufin-app/rufin) by screwy and its contributors,
which is free software under the GNU General Public License, version 3 or (at your option) any
later version. muSE is distributed under the same licence: see [LICENSE](LICENSE). Rufin's
copyright notices are kept as they are.

muSE is not Rufin and is not made or endorsed by Rufin's authors. Report muSE problems at
https://github.com/Cappyjune4/muse/issues, not to Rufin.

Rufin's icon is by [Commenter25](https://commenter.cc), licensed CC-BY-SA-3.0. It is still used
until muSE's own artwork replaces it.

## Changes from Rufin

Made by Cappy June. Files muSE adds or changes say so at the top.

- **2026-11-29**
  - Own identity: app ID `com.cappyjune.muse.next`, the name muSE, its own settings and data
    folders and keychain items, so it installs beside Rufin without touching Rufin's
    (`crates/app-identity`).
  - Update checks, About links and the metadata lookup's user agent point at muSE's repository.
  - muSE share links (`https://apps.cappy-june.com/s/album/...`, as earlier muSE apps make
    them): Share on a Jellyfin item makes one, and opening one, from the command line, "Open
    with", Ctrl+Shift+V on the desktop or a tapped link on Android, shows its album, artist or
    playlist (`crates/muse-links`, `crates/rufin-core/src/muse_links.rs`).
  - Podcasts (`crates/podcasts`, `crates/rufin-core/src/podcasts.rs`, the Podcasts pages on the
    desktop and Android): follow shows by search (Apple Podcasts, fyyd), feed address or OPML
    import; play episodes through the player from where you left off; continue listening and
    latest episodes; OPML export; episodes stay out of listening history and scrobbles. The
    model matches earlier muSE apps (episode keys `feedUrl|guid`, played within the last
    minute or 97%) for muSE Sync. Podcast share links open the show's page.
  - The Android app's look: a Podcasts tab and tab icons in muSE's colours; muSE's fonts (Google
    Sans Flex, XMind NeverMind and Lexend, each under the SIL Open Font License 1.1, texts in
    `android/app/src/main/assets/licenses`), chosen in Settings > Theme with Pure black; episode
    skip buttons in the player.
