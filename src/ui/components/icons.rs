use std::sync::Once;

use gtk4::gdk::Display;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Align, Button, Image, Svg};

pub const RESOURCE_PREFIX: &str = "/io/github/mom/WhisperBar/icons";
pub const COLOR_LIGHT_FG: &str = "#111827";
pub const COLOR_DARK_FG: &str = "#f3f4f6";
pub const COLOR_ON_ACCENT: &str = "#ffffff";
pub const COLOR_RECORD_DOT: &str = "#ef4444";
pub const COLOR_SAVED: &str = "#4ade80";
pub const COLOR_WARNING: &str = "#fbbf24";

static REGISTER_ONCE: Once = Once::new();

/// Registers the compiled GResource icon bundle once at startup.
pub fn register_resources(_display: &Display) {
    REGISTER_ONCE.call_once(|| {
        gio::resources_register_include!("mom-icons.gresource")
            .expect("Failed to register application icon resources");
    });
}

pub fn action_resource_path(name: &str) -> String {
    format!("{RESOURCE_PREFIX}/scalable/actions/{name}-symbolic.svg")
}

pub fn theme_fg_color(is_dark: bool) -> &'static str {
    if is_dark {
        COLOR_DARK_FG
    } else {
        COLOR_LIGHT_FG
    }
}

fn load_colored_svg(name: &str, color: &str) -> Svg {
    let path = action_resource_path(name);
    let bytes = gio::resources_lookup_data(&path, gio::ResourceLookupFlags::NONE)
        .unwrap_or_else(|e| panic!("missing icon resource {path}: {e}"));
    let svg_text = String::from_utf8_lossy(&bytes).replace("currentColor", color);
    Svg::from_bytes(&glib::Bytes::from_owned(svg_text.into_bytes()))
}

pub fn action_sized(name: &str, pixel_size: i32, color: &str) -> Image {
    let svg = load_colored_svg(name, color);
    let img = Image::from_paintable(Some(&svg));
    img.set_pixel_size(pixel_size);
    img
}

pub fn action(name: &str, is_dark: bool) -> Image {
    action_sized(name, 16, theme_fg_color(is_dark))
}

pub fn set_action_icon(image: &Image, name: &str, color: &str) {
    let svg = load_colored_svg(name, color);
    image.set_paintable(Some(&svg));
}

pub fn icon_button(name: &str, tooltip: &str, is_dark: bool) -> Button {
    let btn = Button::new();
    btn.add_css_class("mom-icon-btn");
    btn.set_halign(Align::Center);
    btn.set_valign(Align::Center);
    btn.set_size_request(28, 28);
    btn.set_child(Some(&action(name, is_dark)));
    btn.set_tooltip_text(Some(tooltip));
    btn.update_property(&[gtk4::accessible::Property::Label(tooltip)]);
    btn
}
