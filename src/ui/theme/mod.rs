pub mod portal;

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::gdk::Display;
use gtk4::prelude::*;
use gtk4::{CssProvider, InterfaceColorScheme, Settings as GtkSettings, gio};

use crate::storage::settings::ThemePreference;

const APP_CSS: &str = include_str!("../../../resources/styles/app.css");

/// Pure mode resolution: `Light` -> false, `Dark` -> true, `System` -> portal or fallback.
pub fn resolve_is_dark(
    mode: ThemePreference,
    portal_is_dark: Option<bool>,
    fallback_is_dark: bool,
) -> bool {
    match mode {
        ThemePreference::Light => false,
        ThemePreference::Dark => true,
        ThemePreference::System => portal_is_dark.unwrap_or(fallback_is_dark),
    }
}

type ChangeCallback = Box<dyn Fn(bool)>;

/// Single source of truth for Mom's GTK appearance and CSS provider.
pub struct ThemeManager {
    mode: ThemePreference,
    portal_is_dark: Option<bool>,
    fallback_is_dark: bool,
    provider: CssProvider,
    subscribers: Vec<ChangeCallback>,
    _portal_conn: Option<gio::DBusConnection>,
    _portal_sub: Option<gio::SignalSubscriptionId>,
}

impl ThemeManager {
    /// Initializes the manager, registers one `CssProvider` on the default display,
    /// and connects to `org.freedesktop.portal.Settings` for live `System` mode updates.
    pub fn new_shared(initial_mode: ThemePreference) -> Rc<RefCell<Self>> {
        let provider = CssProvider::new();
        if let Some(display) = Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_USER,
            );
        }
        provider.load_from_string(APP_CSS);

        let fallback_is_dark = GtkSettings::default()
            .map(|s| s.gtk_interface_color_scheme() == InterfaceColorScheme::Dark)
            .unwrap_or(false);

        let (portal_conn, portal_is_dark) = portal::read_initial_color_scheme();

        let mgr = Rc::new(RefCell::new(Self {
            mode: initial_mode,
            portal_is_dark,
            fallback_is_dark,
            provider,
            subscribers: Vec::new(),
            _portal_conn: portal_conn.clone(),
            _portal_sub: None,
        }));

        if let Some(conn) = portal_conn {
            let mgr_weak = Rc::downgrade(&mgr);
            let sub_id = portal::subscribe_color_scheme(&conn, move |is_dark| {
                if let Some(mgr_rc) = mgr_weak.upgrade() {
                    mgr_rc.borrow_mut().on_portal_changed(is_dark);
                }
            });
            mgr.borrow_mut()._portal_sub = Some(sub_id);
        }

        mgr.borrow().apply();
        mgr
    }

    pub fn mode(&self) -> ThemePreference {
        self.mode
    }

    pub fn is_dark(&self) -> bool {
        resolve_is_dark(self.mode, self.portal_is_dark, self.fallback_is_dark)
    }

    pub fn connect_changed(&mut self, cb: impl Fn(bool) + 'static) {
        self.subscribers.push(Box::new(cb));
    }

    pub fn set_mode(&mut self, mode: ThemePreference) {
        self.mode = mode;
        self.apply();
    }

    fn on_portal_changed(&mut self, is_dark: Option<bool>) {
        self.portal_is_dark = is_dark;
        if self.mode == ThemePreference::System {
            self.apply();
        }
    }

    pub fn apply(&self) {
        let is_dark = self.is_dark();
        if let Some(gtk_settings) = GtkSettings::default() {
            gtk_settings.set_property("gtk-theme-name", "Adwaita");
            let scheme = if is_dark {
                InterfaceColorScheme::Dark
            } else {
                InterfaceColorScheme::Light
            };
            gtk_settings.set_gtk_interface_color_scheme(scheme);
        }
        for cb in &self.subscribers {
            cb(is_dark);
        }
        let _keep_provider = &self.provider;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_explicit_and_system_modes() {
        assert!(!resolve_is_dark(ThemePreference::Light, Some(true), true));
        assert!(resolve_is_dark(ThemePreference::Dark, Some(false), false));
        assert!(resolve_is_dark(ThemePreference::System, Some(true), false));
        assert!(!resolve_is_dark(ThemePreference::System, Some(false), true));
        assert!(resolve_is_dark(ThemePreference::System, None, true));
        assert!(!resolve_is_dark(ThemePreference::System, None, false));
    }
}
