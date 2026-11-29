//! muSE share links on the desktop: one passed on the command line or opened with muSE, or
//! pasted with Ctrl+Shift+V, shows its album, artist or playlist.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::*;

use super::Shell;

impl Shell {
    /// Shows what the muSE link `url` names, or says why it can't.
    pub(crate) fn open_muse_link(self: &Rc<Self>, url: String) {
        let reply = rufin_core::muse_links::open(&self.products.source, url);
        let weak = Rc::downgrade(self);
        gtk::glib::spawn_future_local(async move {
            let Ok(result) = reply.recv().await else {
                return;
            };
            let Some(shell) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(opened) => shell.navigate(opened.route),
                Err(error) => shell
                    .control_feedback
                    .show_feedback_toast(localization::tr(&error)),
            }
        });
    }

    /// Opens the muSE link on the clipboard, if there is one.
    pub(crate) fn paste_muse_link(self: &Rc<Self>) {
        let clipboard = gdk::Display::default().map(|display| display.clipboard());
        let Some(clipboard) = clipboard else {
            return;
        };
        let weak = Rc::downgrade(self);
        clipboard.read_text_async(None::<&gtk::gio::Cancellable>, move |text| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            match text.ok().flatten() {
                Some(text) if rufin_core::muse_links::is_muse_link(&text) => {
                    shell.open_muse_link(text.trim().to_owned());
                }
                _ => shell
                    .control_feedback
                    .show_feedback_toast(localization::tr("No muSE link on the clipboard")),
            }
        });
    }
}
