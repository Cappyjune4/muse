//! muSE: the Podcasts pages. Podcasts shows Continue listening, the latest episodes and the shows
//! you follow, and finds new ones; a show's page lists its episodes. Built from the pieces the
//! Radio page uses, so they look like the rest of the app.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::future::Future;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, glib};
use localization::tr;
use rufin_core::podcasts::{EpisodeView, FoundShow, PodcastOwner, ShowView};
use rufin_core::route::Route;

use crate::library::CatalogUi;
use crate::library::collections::library_route_inset;
use crate::library::route_layout::ROUTE_TOP_MARGIN;
use crate::shell::shell::Shell;
use crate::widgets::artwork::ArtworkTile;
use crate::widgets::library_fields::opaque_artwork;
use crate::widgets::mounted_route::{MountedRoute, MountedRouteSearchTarget};

const SHOW_COVER_SIZE: i32 = 148;
const EPISODE_COVER_SIZE: i32 = 56;
const HEADER_COVER_SIZE: i32 = 184;
const CONTINUE_LIMIT: usize = 6;
const LATEST_LIMIT: u32 = 12;
/// Episodes a show's page lists before "Show more".
const EPISODE_PAGE: usize = 60;

const PLAY_ICON: &str = "rufin-media-playback-start-symbolic";
const PLAYED_ICON: &str = "rufin-object-select-symbolic";

/// Runs podcast work away from GTK and hands `done` its answer; an error shows as a toast.
fn run<T: Send + 'static>(
    shell: &Rc<Shell>,
    work: impl Future<Output = Result<T, String>> + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let task = shell.products.runtime.spawn(work);
    let shell = Rc::downgrade(shell);
    glib::spawn_future_local(async move {
        let result = task.await.unwrap_or_else(|error| Err(error.to_string()));
        match result {
            Ok(value) => done(value),
            Err(error) => {
                if let Some(shell) = shell.upgrade() {
                    shell.control_feedback.show_feedback_toast(error);
                }
            }
        }
    });
}

fn podcasts(shell: &Shell) -> Arc<PodcastOwner> {
    Arc::clone(&shell.products.podcasts)
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(tooltip));
    button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    button.add_css_class("library-toolbar-icon-button");
    button
}

fn cover(shell: &Shell, binding: Option<&[u8]>, size: i32) -> ArtworkTile {
    let tile = ArtworkTile::new(size);
    tile.area.add_css_class("podcast-cover");
    shell.artwork.bind_artwork_tile(&tile, opaque_artwork(binding), size);
    tile
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn section_heading(text: &str) -> gtk::Label {
    let heading = label(text, &["section-heading"]);
    heading.set_wrap(false);
    heading
}

/// The page around `content`: Rufin's route margins, scrolling down.
fn scrolled(content: &gtk::Box) -> gtk::Widget {
    content.add_css_class("route-content");
    content.set_margin_top(ROUTE_TOP_MARGIN);
    content.set_margin_bottom(14);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .hexpand(true)
        .child(&library_route_inset(content.clone().upcast()))
        .build();
    scroller.upcast()
}

/// Copies `link` and says so.
fn copy_link(shell: &Shell, link: &str) {
    if let Some(display) = gdk::Display::default() {
        display.clipboard().set_text(link);
        shell.control_feedback.show_feedback_toast(tr("Link copied"));
    }
}

/// "3 Nov 2026 · 1 h 5 min" or "… · 12 min left".
fn episode_facts(episode: &EpisodeView) -> String {
    let mut facts = Vec::new();
    if episode.published > 0
        && let Ok(date) = glib::DateTime::from_unix_local(episode.published / 1000)
        && let Ok(text) = date.format("%e %b %Y")
    {
        facts.push(text.trim().to_owned());
    }
    let left = if episode.position_millis > 0 && !episode.played {
        Some(episode.duration_millis - episode.position_millis)
    } else {
        None
    };
    match (left, episode.duration_millis) {
        (Some(left), _) if left > 0 => facts.push(format!("{} {}", minutes(left), tr("left"))),
        (_, total) if total > 0 => facts.push(minutes(total)),
        _ => {}
    }
    if episode.played {
        facts.push(tr("Played"));
    }
    if let Some(percent) = episode.download_percent {
        facts.push(format!("{} {percent}%", tr("Downloading")));
    } else if episode.downloaded {
        facts.push(tr("Downloaded"));
    }
    facts.join(" · ")
}

fn minutes(millis: i64) -> String {
    let minutes = (millis / 60_000).max(1);
    if minutes >= 60 {
        format!("{} h {} min", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

/// An episode's row: its picture, title, facts and progress, with Play and Played.
fn episode_row(shell: &Rc<Shell>, episode: &EpisodeView, with_show: bool) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("card");
    row.add_css_class("podcast-episode");
    row.set_margin_bottom(6);
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    inner.set_margin_top(8);
    inner.set_margin_bottom(8);
    inner.set_margin_start(8);
    inner.set_margin_end(8);
    inner.set_hexpand(true);
    row.append(&inner);

    let picture = cover(shell, episode.artwork_binding.as_deref(), EPISODE_COVER_SIZE);
    inner.append(&picture.widget());

    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let title = label(&episode.title, &["heading"]);
    title.set_lines(2);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if episode.playing {
        title.add_css_class("accent");
    }
    text.append(&title);
    let facts = if with_show {
        format!("{} · {}", episode.show_title, episode_facts(episode))
    } else {
        episode_facts(episode)
    };
    let facts = label(&facts, &["dim-label", "caption"]);
    facts.set_wrap(false);
    facts.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.append(&facts);
    if episode.position_millis > 0 && !episode.played && episode.duration_millis > 0 {
        let progress = gtk::ProgressBar::new();
        progress.set_fraction((episode.position_millis as f64 / episode.duration_millis as f64).clamp(0.0, 1.0));
        progress.set_margin_top(4);
        text.append(&progress);
    }
    inner.append(&text);

    let played = icon_button(
        PLAYED_ICON,
        &if episode.played { tr("Mark as unplayed") } else { tr("Mark as played") },
    );
    if episode.played {
        played.add_css_class("accent");
    }
    let (key, was_played, weak) = (episode.key.clone(), episode.played, Rc::downgrade(shell));
    played.connect_clicked(move |_| {
        if let Some(shell) = weak.upgrade() {
            let owner = podcasts(&shell);
            let key = key.clone();
            // The page redraws when podcasts change.
            run(&shell, async move { owner.set_played(&key, !was_played) }, |()| {});
        }
    });
    inner.append(&played);

    // muSE: Download to keep it, Remove download once kept.
    let (icon, tip) = if episode.downloaded {
        ("rufin-user-trash-symbolic", tr("Remove download"))
    } else {
        ("rufin-download-symbolic", tr("Download"))
    };
    let download = icon_button(icon, &tip);
    download.set_sensitive(episode.download_percent.is_none());
    let (key, kept, weak) = (episode.key.clone(), episode.downloaded, Rc::downgrade(shell));
    download.connect_clicked(move |_| {
        let Some(shell) = weak.upgrade() else { return };
        let owner = podcasts(&shell);
        if kept {
            owner.remove_download(&key);
        } else if let Err(error) = owner.download(&key) {
            shell.control_feedback.show_feedback_toast(error);
        }
    });
    inner.append(&download);

    let share = icon_button("rufin-share-symbolic", &tr("Copy link"));
    let (key, weak) = (episode.key.clone(), Rc::downgrade(shell));
    share.connect_clicked(move |_| {
        if let (Some(shell), Some(link)) = (weak.upgrade(), rufin_core::muse_links::episode_link(&key)) {
            copy_link(&shell, &link);
        }
    });
    inner.append(&share);

    let play = gtk::Button::from_icon_name(PLAY_ICON);
    play.set_valign(gtk::Align::Center);
    play.set_tooltip_text(Some(&tr("Play")));
    play.add_css_class("circular");
    play.add_css_class("suggested-action");
    let (key, weak) = (episode.key.clone(), Rc::downgrade(shell));
    play.connect_clicked(move |_| {
        if let Some(shell) = weak.upgrade()
            && let Err(error) = podcasts(&shell).play(&key)
        {
            shell.control_feedback.show_feedback_toast(error);
        }
    });
    inner.append(&play);
    row.upcast()
}

/// A show's tile: its picture with its title under it; it opens the show's page.
fn show_tile(shell: &Rc<Shell>, title: &str, detail: &str, binding: Option<&[u8]>, feed_url: &str, preview: bool) -> gtk::Widget {
    let tile = gtk::Box::new(gtk::Orientation::Vertical, 6);
    tile.set_width_request(SHOW_COVER_SIZE);
    tile.add_css_class("podcast-show-tile");
    let picture = cover(shell, binding, SHOW_COVER_SIZE);
    tile.append(&picture.widget());
    let name = label(title, &["heading"]);
    name.set_lines(2);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_max_width_chars(16);
    tile.append(&name);
    if !detail.is_empty() {
        let detail = label(detail, &["dim-label", "caption"]);
        detail.set_wrap(false);
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        detail.set_max_width_chars(18);
        tile.append(&detail);
    }
    let button = gtk::Button::builder().child(&tile).css_classes(["flat", "podcast-show-button"]).build();
    let (feed, weak) = (feed_url.to_owned(), Rc::downgrade(shell));
    button.connect_clicked(move |_| {
        let Some(shell) = weak.upgrade() else { return };
        if preview {
            let owner = podcasts(&shell);
            let feed = feed.clone();
            let opened = Rc::downgrade(&shell);
            run(&shell, async move { owner.preview(feed).await }, move |show| {
                if let Some(shell) = opened.upgrade() {
                    shell.navigate(Route::PodcastShow(show.feed_url));
                }
            });
        } else {
            shell.navigate(Route::PodcastShow(feed.clone()));
        }
    });
    button.upcast()
}

fn show_grid() -> gtk::FlowBox {
    let grid = gtk::FlowBox::new();
    grid.set_selection_mode(gtk::SelectionMode::None);
    grid.set_homogeneous(true);
    grid.set_column_spacing(10);
    grid.set_row_spacing(14);
    grid.set_valign(gtk::Align::Start);
    grid.set_max_children_per_line(12);
    grid
}

/// Reads the page again whenever podcasts change, while the page is shown.
fn follow_changes(shell: &Shell, page: Weak<dyn PodcastPage>) {
    let mut changes = podcasts(shell).changes();
    glib::spawn_future_local(async move {
        while changes.changed().await.is_ok() {
            let Some(page) = page.upgrade() else { break };
            page.render();
        }
    });
}

trait PodcastPage {
    fn render(&self);
}

// --- Podcasts -------------------------------------------------------------------------------

struct PodcastsPage {
    shell: Weak<Shell>,
    search: gtk::SearchEntry,
    found: gtk::Box,
    sections: gtk::Box,
}

impl PodcastPage for PodcastsPage {
    fn render(&self) {
        let Some(shell) = self.shell.upgrade() else { return };
        let owner = podcasts(&shell);
        clear(&self.sections);
        if let Some(offer) = owner.handoff() {
            self.sections.append(&handoff_card(&shell, &offer));
        }
        let shows = owner.shows();
        if shows.is_empty() {
            let empty = adw::StatusPage::builder()
                .icon_name("rufin-podcast-symbolic")
                .title(tr("No podcasts yet"))
                .description(tr("Search for a show above, paste a feed address, or import an OPML file from another podcast app."))
                .build();
            self.sections.append(&empty);
            self.sections.append(&downloads_section(&shell));
            self.sections.append(&sync_row(&shell));
            return;
        }
        let continuing = owner.in_progress();
        if !continuing.is_empty() {
            self.sections.append(&section_heading(&tr("Continue listening")));
            for episode in continuing.iter().take(CONTINUE_LIMIT) {
                self.sections.append(&episode_row(&shell, episode, true));
            }
        }
        let latest = owner.latest(LATEST_LIMIT);
        if !latest.is_empty() {
            self.sections.append(&section_heading(&tr("Latest episodes")));
            for episode in &latest {
                self.sections.append(&episode_row(&shell, episode, true));
            }
        }
        self.sections.append(&section_heading(&tr("Your shows")));
        let grid = show_grid();
        for show in &shows {
            let detail = match show.unplayed {
                0 => show.author.clone(),
                count => format!("{count} {}", tr("new")),
            };
            grid.append(&show_tile(&shell, &show.title, &detail, show.artwork_binding.as_deref(), &show.feed_url, false));
        }
        self.sections.append(&grid);
        self.sections.append(&sync_row(&shell));
        self.sections.append(&downloads_section(&shell));
    }
}

impl Drop for PodcastsPage {
    /// The page closed: muSE Sync stops reading every 2 minutes, unless another page shows.
    fn drop(&mut self) {
        if let Some(shell) = self.shell.upgrade() {
            podcasts(&shell).watch_sync(false);
        }
    }
}

/// "Continue here?": another device's newer listen, to play here or put away.
fn handoff_card(shell: &Rc<Shell>, offer: &rufin_core::podcast_sync::Handoff) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    card.add_css_class("card");
    card.add_css_class("podcast-handoff");
    card.set_margin_bottom(8);
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    for margin in [&inner] {
        margin.set_margin_top(10);
        margin.set_margin_bottom(10);
        margin.set_margin_start(10);
        margin.set_margin_end(10);
    }
    inner.set_hexpand(true);
    card.append(&inner);
    inner.append(&cover(shell, offer.artwork_binding.as_deref(), EPISODE_COVER_SIZE).widget());
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    text.append(&label(&tr("Continue here?"), &["caption-heading", "accent"]));
    let title = label(&offer.title, &["heading"]);
    title.set_lines(2);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.append(&title);
    let place = format!(
        "{} · {} {} {}",
        offer.show_title,
        minutes(offer.position_millis),
        tr("in, on"),
        offer.device
    );
    let place = label(&place, &["dim-label", "caption"]);
    place.set_wrap(false);
    place.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.append(&place);
    inner.append(&text);
    let later = gtk::Button::with_label(&tr("Not now"));
    later.set_valign(gtk::Align::Center);
    later.add_css_class("flat");
    let weak = Rc::downgrade(shell);
    later.connect_clicked(move |_| {
        if let Some(shell) = weak.upgrade() {
            podcasts(&shell).dismiss_handoff();
        }
    });
    inner.append(&later);
    let play = gtk::Button::with_label(&tr("Play"));
    play.set_valign(gtk::Align::Center);
    play.add_css_class("suggested-action");
    play.add_css_class("pill");
    let weak = Rc::downgrade(shell);
    play.connect_clicked(move |_| {
        if let Some(shell) = weak.upgrade() {
            let owner = podcasts(&shell);
            run(&shell, async move { owner.take_handoff().await }, |()| {});
        }
    });
    inner.append(&play);
    card.upcast()
}

/// muSE Sync's row: on or off, when it last synced, and Sync now.
fn sync_row(shell: &Rc<Shell>) -> gtk::Widget {
    let owner = podcasts(shell);
    let status = owner.sync_status();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_margin_top(18);
    row.add_css_class("podcast-sync");
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&label(&tr("muSE Sync"), &["heading"]));
    let detail = if !status.enabled {
        tr("Off: your places and shows stay on this computer.")
    } else if status.message.is_empty() {
        tr("Shares your places and shows with your other muSEs, signed in with Jellyfin.")
    } else {
        status.message.clone()
    };
    text.append(&label(&detail, &["dim-label", "caption"]));
    row.append(&text);
    if status.enabled {
        let now = icon_button("rufin-view-refresh-symbolic", &tr("Sync now"));
        let weak = Rc::downgrade(shell);
        now.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                let owner = podcasts(&shell);
                shell.products.runtime.spawn(async move { owner.sync_now().await });
            }
        });
        row.append(&now);
    }
    let switch = gtk::Switch::new();
    switch.set_valign(gtk::Align::Center);
    switch.set_active(status.enabled);
    switch.update_property(&[gtk::accessible::Property::Label(&tr("muSE Sync"))]);
    let weak = Rc::downgrade(shell);
    switch.connect_active_notify(move |switch| {
        if let Some(shell) = weak.upgrade() {
            podcasts(&shell).set_sync_enabled(switch.is_active());
        }
    });
    row.append(&switch);
    row.upcast()
}

impl PodcastsPage {
    /// Searches the directories, or opens a feed address typed or pasted.
    fn entered(self: &Rc<Self>) {
        let Some(shell) = self.shell.upgrade() else { return };
        let text = self.search.text().trim().to_owned();
        clear(&self.found);
        if text.is_empty() {
            return;
        }
        let owner = podcasts(&shell);
        if text.starts_with("http://") || text.starts_with("https://") {
            let opened = Rc::downgrade(&shell);
            run(&shell, async move { owner.preview(text).await }, move |show| {
                if let Some(shell) = opened.upgrade() {
                    shell.navigate(Route::PodcastShow(show.feed_url));
                }
            });
            return;
        }
        self.found.append(&label(&tr("Searching…"), &["dim-label"]));
        let weak = Rc::downgrade(self);
        run(&shell, async move { owner.search(text).await }, move |found| {
            if let Some(page) = weak.upgrade() {
                page.show_found(&found);
            }
        });
    }

    fn show_found(&self, found: &[FoundShow]) {
        let Some(shell) = self.shell.upgrade() else { return };
        clear(&self.found);
        if found.is_empty() {
            self.found.append(&label(&tr("No shows found"), &["dim-label"]));
            return;
        }
        self.found.append(&section_heading(&tr("Found")));
        let grid = show_grid();
        for show in found {
            let detail = if show.followed { tr("Following") } else { show.author.clone() };
            grid.append(&show_tile(&shell, &show.title, &detail, show.artwork_binding.as_deref(), &show.feed_url, !show.followed));
        }
        self.found.append(&grid);
    }

    fn import(shell: &Rc<Shell>) {
        let shell = Rc::clone(shell);
        glib::spawn_future_local(async move {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(&tr("OPML files")));
            filter.add_pattern("*.opml");
            filter.add_pattern("*.xml");
            let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let dialog = gtk::FileDialog::builder().title(tr("Import podcasts")).filters(&filters).build();
            let Ok(file) = dialog.open_future(Some(&shell.chrome.window)).await else { return };
            let Some(path) = file.path() else { return };
            let owner = podcasts(&shell);
            shell.control_feedback.show_feedback_toast(tr("Importing podcasts…"));
            let told = Rc::downgrade(&shell);
            run(
                &shell,
                async move {
                    let xml = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
                    owner.import_opml(xml).await
                },
                move |imported| {
                    if let Some(shell) = told.upgrade() {
                        let text = if imported.failed == 0 {
                            format!("{} {}", imported.added, tr("shows added"))
                        } else {
                            format!("{} {}, {} {}", imported.added, tr("shows added"), imported.failed, tr("could not be read"))
                        };
                        shell.control_feedback.show_feedback_toast(text);
                    }
                },
            );
        });
    }

    fn export(shell: &Rc<Shell>) {
        let shell = Rc::clone(shell);
        glib::spawn_future_local(async move {
            let dialog = gtk::FileDialog::builder()
                .title(tr("Export podcasts"))
                .initial_name("muse-podcasts.opml")
                .build();
            let Ok(file) = dialog.save_future(Some(&shell.chrome.window)).await else { return };
            let Some(path) = file.path() else { return };
            let opml = podcasts(&shell).export_opml();
            match std::fs::write(&path, opml) {
                Ok(()) => shell.control_feedback.show_feedback_toast(tr("Podcasts exported")),
                Err(error) => shell.control_feedback.show_feedback_toast(error.to_string()),
            }
        });
    }
}

// --- A show ---------------------------------------------------------------------------------

struct ShowPage {
    shell: Weak<Shell>,
    feed_url: String,
    header: gtk::Box,
    episodes: gtk::Box,
    /// How many episodes the page lists; "Show more" adds a page.
    shown: std::cell::Cell<usize>,
    /// The page itself, for "Show more" to redraw it.
    this: Weak<ShowPage>,
}

impl PodcastPage for ShowPage {
    fn render(&self) {
        let Some(shell) = self.shell.upgrade() else { return };
        let owner = podcasts(&shell);
        clear(&self.header);
        clear(&self.episodes);
        let Some(show) = owner.show(&self.feed_url) else {
            self.header.append(&label(&tr("Reading the show…"), &["dim-label"]));
            return;
        };
        self.header.append(&self.header_for(&shell, &show));
        let episodes = owner.episodes(&self.feed_url);
        self.episodes.append(&section_heading(&format!("{} {}", episodes.len(), tr("episodes"))));
        let shown = self.shown.get().max(EPISODE_PAGE).min(episodes.len());
        for episode in episodes.iter().take(shown) {
            self.episodes.append(&episode_row(&shell, episode, false));
        }
        if shown < episodes.len() {
            let more = gtk::Button::with_label(&tr("Show more"));
            more.set_halign(gtk::Align::Center);
            more.add_css_class("pill");
            let page = self.this.clone();
            more.connect_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.shown.set(shown + EPISODE_PAGE);
                    page.render();
                }
            });
            self.episodes.append(&more);
        }
    }
}

impl ShowPage {
    fn header_for(&self, shell: &Rc<Shell>, show: &ShowView) -> gtk::Widget {
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        header.add_css_class("podcast-show-header");
        let picture = cover(shell, show.artwork_binding.as_deref(), HEADER_COVER_SIZE);
        header.append(&picture.widget());
        let text = gtk::Box::new(gtk::Orientation::Vertical, 6);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        text.append(&label(&show.title, &["detail-title"]));
        if !show.author.is_empty() {
            text.append(&label(&show.author, &["dim-label"]));
        }
        if !show.description.is_empty() {
            let description = label(&show.description, &[]);
            description.set_lines(4);
            description.set_ellipsize(gtk::pango::EllipsizeMode::End);
            text.append(&description);
        }
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_margin_top(6);
        let follow = gtk::Button::with_label(&if show.followed { tr("Unfollow") } else { tr("Follow") });
        follow.add_css_class("detail-pill");
        if !show.followed {
            follow.add_css_class("detail-pill-primary");
        }
        let (feed, followed, weak) = (show.feed_url.clone(), show.followed, Rc::downgrade(shell));
        follow.connect_clicked(move |_| {
            let Some(shell) = weak.upgrade() else { return };
            let owner = podcasts(&shell);
            let feed = feed.clone();
            if followed {
                if let Err(error) = owner.unfollow(&feed) {
                    shell.control_feedback.show_feedback_toast(error);
                }
            } else {
                run(&shell, async move { owner.follow(feed).await.map(|_| ()) }, |()| {});
            }
        });
        actions.append(&follow);
        let share = gtk::Button::from_icon_name("rufin-share-symbolic");
        share.set_tooltip_text(Some(&tr("Copy link")));
        share.add_css_class("detail-round");
        let (feed, weak) = (show.feed_url.clone(), Rc::downgrade(shell));
        share.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                copy_link(&shell, &rufin_core::muse_links::show_link(&feed));
            }
        });
        actions.append(&share);
        text.append(&actions);
        header.append(&text);
        header.upcast()
    }
}

impl CatalogUi {
    /// muSE: the Podcasts page.
    pub fn podcasts_route(self: &Rc<Self>) -> MountedRoute {
        let shell = self.shell();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
        content.set_hexpand(true);

        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        toolbar.add_css_class("track-toolbar");
        let title = section_heading(&tr("Podcasts"));
        title.set_hexpand(true);
        toolbar.append(&title);
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some(&tr("Find a show or paste a feed address")));
        search.set_max_width_chars(36);
        search.set_valign(gtk::Align::Center);
        crate::widgets::controls::configure_search_entry(&search);
        toolbar.append(&search);
        let refresh = icon_button("rufin-view-refresh-symbolic", &tr("Check for new episodes"));
        let import = icon_button("rufin-document-open-symbolic", &tr("Import podcasts (OPML)"));
        let export = icon_button("rufin-document-save-symbolic", &tr("Export podcasts (OPML)"));
        toolbar.append(&refresh);
        toolbar.append(&import);
        toolbar.append(&export);
        content.append(&toolbar);

        let found = gtk::Box::new(gtk::Orientation::Vertical, 10);
        content.append(&found);
        let sections = gtk::Box::new(gtk::Orientation::Vertical, 10);
        content.append(&sections);

        let page = Rc::new(PodcastsPage {
            shell: Rc::downgrade(shell),
            search: search.clone(),
            found,
            sections,
        });
        page.render();
        // muSE Sync reads now, and every 2 minutes while the page is open.
        podcasts(shell).watch_sync(true);
        let weak: Weak<dyn PodcastPage> = Rc::downgrade(&(Rc::clone(&page) as Rc<dyn PodcastPage>));
        follow_changes(shell, weak);

        let entered = Rc::downgrade(&page);
        search.connect_activate(move |_| {
            if let Some(page) = entered.upgrade() {
                page.entered();
            }
        });
        let cleared = Rc::downgrade(&page);
        search.connect_search_changed(move |entry| {
            if entry.text().is_empty()
                && let Some(page) = cleared.upgrade()
            {
                clear(&page.found);
            }
        });
        let weak = Rc::downgrade(shell);
        refresh.connect_clicked(move |button| {
            let Some(shell) = weak.upgrade() else { return };
            let owner = podcasts(&shell);
            button.set_sensitive(false);
            let (button, told) = (button.downgrade(), Rc::downgrade(&shell));
            run(&shell, async move { Ok::<_, String>(owner.refresh_all().await) }, move |failed| {
                if let Some(button) = button.upgrade() {
                    button.set_sensitive(true);
                }
                if failed > 0
                    && let Some(shell) = told.upgrade()
                {
                    shell.control_feedback.show_feedback_toast(format!("{failed} {}", tr("shows could not be read")));
                }
            });
        });
        let weak = Rc::downgrade(shell);
        import.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                PodcastsPage::import(&shell);
            }
        });
        let weak = Rc::downgrade(shell);
        export.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                PodcastsPage::export(&shell);
            }
        });

        // Opening the page looks for new episodes, as muSE's other apps do.
        let owner = podcasts(shell);
        shell.products.runtime.spawn(async move {
            owner.refresh_all().await;
        });

        let kept = Rc::clone(&page);
        let focus_search = search.clone();
        MountedRoute::new(scrolled(&content), Rc::new(move || kept.render()))
            .with_search_provider(Rc::new(move || {
                let search = focus_search.clone();
                Some(MountedRouteSearchTarget {
                    search: search.clone(),
                    focus: Some(Rc::new(move || {
                        search.grab_focus();
                    })),
                })
            }))
    }

    /// muSE: a show's page, followed or not.
    pub fn podcast_show_route(self: &Rc<Self>, feed_url: String) -> MountedRoute {
        let shell = self.shell();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.set_hexpand(true);
        let header = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let episodes = gtk::Box::new(gtk::Orientation::Vertical, 0);
        episodes.set_margin_top(12);
        content.append(&header);
        content.append(&episodes);
        let page = Rc::new_cyclic(|this| ShowPage {
            shell: Rc::downgrade(shell),
            feed_url: feed_url.clone(),
            header,
            episodes,
            shown: std::cell::Cell::new(EPISODE_PAGE),
            this: this.clone(),
        });
        page.render();
        let weak: Weak<dyn PodcastPage> = Rc::downgrade(&(Rc::clone(&page) as Rc<dyn PodcastPage>));
        follow_changes(shell, weak);
        // A show not followed and not read yet (from a link): read it, and the page follows.
        let owner = podcasts(shell);
        if owner.show(&feed_url).is_none() {
            run(shell, async move { owner.preview(feed_url).await.map(|_| ()) }, |()| {});
        }
        let kept = Rc::clone(&page);
        MountedRoute::new(scrolled(&content), Rc::new(move || kept.render()))
    }
}

/// muSE: Downloads: where episodes are kept, Download new episodes, Delete played downloads, and
/// what is kept, with Remove all.
fn downloads_section(shell: &Rc<Shell>) -> gtk::Widget {
    let owner = podcasts(shell);
    let settings = owner.download_settings();
    let usage = owner.download_usage();
    let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
    section.set_margin_top(18);
    section.append(&label(&tr("Downloads"), &["heading"]));

    let switch_row = |title: &str, active: bool, set: fn(&mut rufin_core::podcast_downloads::DownloadSettings, bool)| {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let name = label(title, &[]);
        name.set_hexpand(true);
        row.append(&name);
        let switch = gtk::Switch::new();
        switch.set_valign(gtk::Align::Center);
        switch.set_active(active);
        switch.update_property(&[gtk::accessible::Property::Label(title)]);
        let weak = Rc::downgrade(shell);
        switch.connect_active_notify(move |switch| {
            if let Some(shell) = weak.upgrade() {
                let owner = podcasts(&shell);
                let mut settings = owner.download_settings();
                set(&mut settings, switch.is_active());
                owner.set_download_settings(settings);
            }
        });
        row.append(&switch);
        row
    };
    section.append(&switch_row(&tr("Download new episodes of the shows you follow"), settings.download_new, |s, on| s.download_new = on));
    section.append(&switch_row(&tr("Delete played downloads"), settings.delete_played, |s, on| s.delete_played = on));

    // Where they go.
    let folder_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let shown = if settings.folder.is_empty() { tr("muSE's own folder") } else { settings.folder.clone() };
    let folder = label(&format!("{}: {shown}", tr("Folder")), &["dim-label"]);
    folder.set_hexpand(true);
    folder.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    folder.set_wrap(false);
    folder_row.append(&folder);
    let change = gtk::Button::with_label(&tr("Change folder…"));
    change.set_valign(gtk::Align::Center);
    let weak = Rc::downgrade(shell);
    change.connect_clicked(move |_| {
        let Some(shell) = weak.upgrade() else { return };
        glib::spawn_future_local(async move {
            let dialog = gtk::FileDialog::builder().title(tr("Where to keep podcast episodes")).build();
            let Ok(chosen) = dialog.select_folder_future(Some(&shell.chrome.window)).await else { return };
            let Some(path) = chosen.path() else { return };
            let owner = podcasts(&shell);
            let mut settings = owner.download_settings();
            settings.folder = path.to_string_lossy().into_owned();
            owner.set_download_settings(settings);
        });
    });
    folder_row.append(&change);
    section.append(&folder_row);

    // What is kept.
    let usage_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let size = if usage.bytes >= 1_000_000_000 {
        format!("{:.1} GB", usage.bytes as f64 / 1e9)
    } else {
        format!("{} MB", usage.bytes / 1_000_000)
    };
    let kept = label(&format!("{} {} · {size}", usage.episodes, tr("episodes kept")), &["dim-label"]);
    kept.set_hexpand(true);
    usage_row.append(&kept);
    if usage.episodes > 0 {
        let remove = gtk::Button::with_label(&tr("Remove all"));
        remove.add_css_class("destructive-action");
        remove.set_valign(gtk::Align::Center);
        let weak = Rc::downgrade(shell);
        remove.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                podcasts(&shell).remove_all_downloads();
            }
        });
        usage_row.append(&remove);
    }
    section.append(&usage_row);
    section.upcast()
}
