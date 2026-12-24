use gtk4::{gio, glib};
use mom::ui::components::icons::action_resource_path;

#[test]
fn all_action_icons_are_bundled() {
    let bundle = include_bytes!(concat!(env!("OUT_DIR"), "/mom-icons.gresource"));
    let resource = gio::Resource::from_data(&glib::Bytes::from_static(bundle))
        .expect("read compiled icon resource bundle");

    let expected_icons = [
        "grip-vertical",
        "mic",
        "volume-2",
        "circle-dot",
        "pause",
        "play",
        "square",
        "settings",
        "x",
        "minus",
        "rotate-cw",
        "history",
        "folder",
        "save",
        "trash-2",
        "check",
        "alert-triangle",
        "monitor",
        "sun",
        "moon",
        "download",
        "upload",
    ];

    for name in expected_icons {
        let path = action_resource_path(name);
        resource
            .lookup_data(&path, gio::ResourceLookupFlags::NONE)
            .unwrap_or_else(|e| panic!("missing bundled icon at {path}: {e}"));
    }
}
