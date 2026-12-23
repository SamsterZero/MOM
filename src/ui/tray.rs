use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;
use std::rc::Rc;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

use crate::ui::components::icons;

const SNI_XML: &str = r#"
<node>
  <interface name="org.kde.StatusNotifierItem">
    <method name="Activate">
      <arg name="x" type="i" direction="in"/>
      <arg name="y" type="i" direction="in"/>
    </method>
    <method name="SecondaryActivate">
      <arg name="x" type="i" direction="in"/>
      <arg name="y" type="i" direction="in"/>
    </method>
    <method name="ContextMenu">
      <arg name="x" type="i" direction="in"/>
      <arg name="y" type="i" direction="in"/>
    </method>
    <property name="Category" type="s" access="read"/>
    <property name="Id" type="s" access="read"/>
    <property name="Title" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="IconName" type="s" access="read"/>
    <property name="IconThemePath" type="s" access="read"/>
    <property name="ItemIsMenu" type="b" access="read"/>
    <property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
  </interface>
</node>
"#;

pub struct TrayHandle {
    _owner_id: gio::OwnerId,
    _registration: Rc<RefCell<Option<gio::RegistrationId>>>,
}

fn prepare_tray_icon_dir() -> Option<PathBuf> {
    let base = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("mom-tray-icons");
    let hicolor = base.join("hicolor").join("scalable").join("apps");
    fs::create_dir_all(&hicolor).ok()?;

    let res_path = icons::action_resource_path("mic");
    if let Ok(bytes) = gio::resources_lookup_data(&res_path, gio::ResourceLookupFlags::NONE) {
        let svg = String::from_utf8_lossy(&bytes).replace("currentColor", "#e5e7eb");
        let _ = fs::write(hicolor.join("mom-tray.svg"), &svg);
        let _ = fs::write(base.join("mom-tray.svg"), &svg);
    }
    Some(base)
}

/// Registers a KDE/Freedesktop `StatusNotifierItem` on the session bus so Mom
/// stays accessible from the system tray ("Hidden Icons") when minimized.
pub fn start_tray<F>(on_toggle: F) -> TrayHandle
where
    F: Fn() + 'static,
{
    let bus_name = format!("org.kde.StatusNotifierItem-{}-1", process::id());
    let icon_theme_path = prepare_tray_icon_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let on_toggle = Rc::new(on_toggle);
    let registration: Rc<RefCell<Option<gio::RegistrationId>>> = Rc::new(RefCell::new(None));
    let reg_clone = Rc::clone(&registration);

    let owner_id = gio::bus_own_name(
        gio::BusType::Session,
        &bus_name,
        gio::BusNameOwnerFlags::NONE,
        move |conn, name| {
            let Ok(node) = gio::DBusNodeInfo::for_xml(SNI_XML) else {
                return;
            };
            let Some(iface) = node.lookup_interface("org.kde.StatusNotifierItem") else {
                return;
            };

            let toggle_cb = Rc::clone(&on_toggle);
            let theme_path = icon_theme_path.clone();

            let reg_id = conn
                .register_object("/StatusNotifierItem", &iface)
                .method_call(
                    move |_conn, _sender, _path, _iface, method, _params, inv| match method {
                        "Activate" | "SecondaryActivate" | "ContextMenu" => {
                            toggle_cb();
                            inv.return_value(None);
                        }
                        _ => inv.return_value(None),
                    },
                )
                .property(move |_conn, _sender, _path, _iface, prop| match prop {
                    "Category" => glib::Variant::from("ApplicationStatus"),
                    "Id" => glib::Variant::from("mom-whisperbar"),
                    "Title" => glib::Variant::from("Mom — WhisperBar"),
                    "Status" => glib::Variant::from("Active"),
                    "IconName" => glib::Variant::from("mom-tray"),
                    "IconThemePath" => glib::Variant::from(theme_path.as_str()),
                    "ItemIsMenu" => glib::Variant::from(false),
                    "ToolTip" => {
                        let empty_pixmap: Vec<(i32, i32, Vec<u8>)> = Vec::new();
                        (
                            "mom-tray",
                            empty_pixmap,
                            "Mom — WhisperBar",
                            "Click to show or hide toolbar",
                        )
                            .to_variant()
                    }
                    _ => "".to_variant(),
                })
                .build();

            if let Ok(id) = reg_id {
                *reg_clone.borrow_mut() = Some(id);
            }

            conn.call(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                "org.kde.StatusNotifierWatcher",
                "RegisterStatusNotifierItem",
                Some(&(name,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                None::<&gio::Cancellable>,
                |res| {
                    if let Err(err) = res {
                        eprintln!("tray registration warning: {err}");
                    }
                },
            );
        },
        |_conn, _name| {},
        |_conn, _name| {},
    );

    TrayHandle {
        _owner_id: owner_id,
        _registration: registration,
    }
}
