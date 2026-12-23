use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

const PORTAL_BUS: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_IFACE: &str = "org.freedesktop.portal.Settings";
const APPEARANCE_NS: &str = "org.freedesktop.appearance";
const COLOR_SCHEME_KEY: &str = "color-scheme";

/// Maps XDG portal `color-scheme` values (`1` = dark, `2` = light, `0`/other = none).
pub fn parse_portal_color_scheme_u32(val: u32) -> Option<bool> {
    match val {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Unboxes nested `v` variants returned by `org.freedesktop.portal.Settings.Read`.
pub fn parse_portal_variant(variant: &glib::Variant) -> Option<bool> {
    let mut current = variant.clone();
    while current.is_type(glib::VariantTy::VARIANT) {
        current = current.as_variant()?;
    }
    current.get::<u32>().and_then(parse_portal_color_scheme_u32)
}

/// Reads the initial `color-scheme` from `org.freedesktop.portal.Settings` if available.
pub fn read_initial_color_scheme() -> (Option<gio::DBusConnection>, Option<bool>) {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else {
        return (None, None);
    };

    let reply = conn.call_sync(
        Some(PORTAL_BUS),
        PORTAL_PATH,
        PORTAL_IFACE,
        "Read",
        Some(&(APPEARANCE_NS, COLOR_SCHEME_KEY).to_variant()),
        Some(glib::VariantTy::new("(v)").unwrap()),
        gio::DBusCallFlags::NONE,
        500,
        None::<&gio::Cancellable>,
    );

    let initial = match reply {
        Ok(tuple) => tuple
            .child_value(0)
            .as_variant()
            .and_then(|v| parse_portal_variant(&v)),
        Err(_) => None,
    };

    (Some(conn), initial)
}

/// Subscribes to live `SettingChanged` signals on the GTK main context.
#[allow(deprecated)]
pub fn subscribe_color_scheme<F>(
    conn: &gio::DBusConnection,
    on_change: F,
) -> gio::SignalSubscriptionId
where
    F: Fn(Option<bool>) + 'static,
{
    conn.signal_subscribe(
        Some(PORTAL_BUS),
        Some(PORTAL_IFACE),
        Some("SettingChanged"),
        Some(PORTAL_PATH),
        Some(APPEARANCE_NS),
        gio::DBusSignalFlags::NONE,
        move |_conn, _sender, _path, _iface, _signal, params| {
            let ns = params.child_value(0).get::<String>();
            let key = params.child_value(1).get::<String>();
            if ns.as_deref() == Some(APPEARANCE_NS)
                && key.as_deref() == Some(COLOR_SCHEME_KEY)
                && let Some(val) = params.child_value(2).as_variant()
            {
                on_change(parse_portal_variant(&val));
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_portal_color_scheme_values() {
        assert_eq!(parse_portal_color_scheme_u32(0), None);
        assert_eq!(parse_portal_color_scheme_u32(1), Some(true));
        assert_eq!(parse_portal_color_scheme_u32(2), Some(false));
        assert_eq!(parse_portal_color_scheme_u32(99), None);
    }

    #[test]
    fn parses_nested_dbus_variant() {
        let inner = 1u32.to_variant();
        let boxed = glib::Variant::from_variant(&inner);
        assert_eq!(parse_portal_variant(&boxed), Some(true));
    }
}
