//! muSE: Interface size, as muSE desktop had it. Text, and everything sized to text (libadwaita's
//! `sp` lengths, which Rufin's layouts use), scale together through GTK's text resolution; GTK
//! on Windows cannot zoom the rest by a fraction. Auto is 112% on a large screen at Windows'
//! 100%, where GTK's text otherwise comes out small, and 100% everywhere else.
//!
//! The size belongs to this computer's screen, so it is kept beside the settings rather than in
//! them: Rufin Connect does not carry it to other devices.
//
// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.

use std::path::PathBuf;
use std::sync::OnceLock;

use gtk::gdk;
use gtk::prelude::*;

/// The sizes offered, in percent; 0 is Auto.
pub(crate) const SIZES: [u32; 6] = [0, 90, 100, 112, 125, 150];
const FILE: &str = "muse-display.json";
/// The height from which a screen at 100% counts as large.
const LARGE_SCREEN_HEIGHT: i32 = 1300;
const LARGE_SCREEN_SIZE: f64 = 1.12;

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
struct Kept {
    /// Percent; 0 is Auto.
    interface_size: u32,
}

fn file() -> PathBuf {
    rufin_core::paths::roots().config_dir().join(FILE)
}

/// The size chosen, in percent; 0 is Auto.
pub(crate) fn chosen() -> u32 {
    std::fs::read_to_string(file())
        .ok()
        .and_then(|text| serde_json::from_str::<Kept>(&text).ok())
        .map(|kept| kept.interface_size)
        .filter(|size| SIZES.contains(size))
        .unwrap_or(0)
}

/// Keeps `size` and applies it now.
pub(crate) fn choose(size: u32) {
    let path = file();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec(&Kept { interface_size: size }) {
        let _ = std::fs::write(&path, json);
    }
    if let Some(settings) = gtk::Settings::default() {
        apply(&settings);
    }
}

/// What Auto means on this screen.
fn auto() -> f64 {
    if !cfg!(windows) {
        return 1.0;
    }
    let Some(display) = gdk::Display::default() else {
        return 1.0;
    };
    let monitors = display.monitors();
    let large = (0..monitors.n_items())
        .filter_map(|index| monitors.item(index).and_downcast::<gdk::Monitor>())
        .any(|monitor| monitor.scale_factor() <= 1 && monitor.geometry().height() >= LARGE_SCREEN_HEIGHT);
    if large { LARGE_SCREEN_SIZE } else { 1.0 }
}

/// The scale the chosen size stands for here.
pub(crate) fn scale() -> f64 {
    match chosen() {
        0 => auto(),
        percent => f64::from(percent) / 100.0,
    }
}

/// Sets GTK's text resolution for the chosen size, from the resolution GTK started with.
pub(crate) fn apply(settings: &gtk::Settings) {
    static BASE: OnceLock<i32> = OnceLock::new();
    let base = *BASE.get_or_init(|| match settings.gtk_xft_dpi() {
        dpi if dpi > 0 => dpi,
        _ => 96 * 1024,
    });
    let dpi = (f64::from(base) * scale()).round() as i32;
    if settings.gtk_xft_dpi() != dpi {
        settings.set_gtk_xft_dpi(dpi);
    }
}

/// The label a size has in Preferences.
pub(crate) fn label(size: u32) -> String {
    match size {
        0 => {
            let auto = (auto() * 100.0).round();
            format!("{} ({auto}%)", localization::tr("Auto"))
        }
        percent => format!("{percent}%"),
    }
}
