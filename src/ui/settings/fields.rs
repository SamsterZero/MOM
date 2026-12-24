use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, CheckButton, DropDown, Entry, FileDialog, Grid, Label, Orientation,
    SizeGroup, StringList, Switch, ToggleButton, Window,
};

use crate::storage::settings::{
    AppSettings, ExportFormats, InferenceBackend, RetentionPolicy, ThemePreference,
};
use crate::transcription::models::{
    ModelValidation, download_model, import_model_file, resolve_model_path, validate_ggml_model,
};
use crate::ui::components::icons;

pub const WHISPER_MODELS: &[&str] = &["tiny", "base", "small", "medium", "large-v3"];
pub const LANGUAGES: &[&str] = &["auto", "en", "hi", "mr"];

pub struct SettingsForm {
    pub mic_switch: Switch,
    pub mic_ids: Vec<Option<String>>,
    pub mic_dropdown: DropDown,
    pub sys_switch: Switch,
    pub out_entry: Entry,
    pub template_entry: Entry,
    pub chk_json: CheckButton,
    pub chk_md: CheckButton,
    pub chk_txt: CheckButton,
    pub chk_srt: CheckButton,
    pub model_tabs: Vec<ToggleButton>,
    pub model_dir_entry: Entry,
    pub whisper_cli_entry: Entry,
    pub lang_dropdown: DropDown,
    pub backend_tabs: Vec<ToggleButton>,
    pub live_switch: Switch,
    pub retention_dropdown: DropDown,
    pub theme_tabs: Vec<ToggleButton>,
    pub meters_switch: Switch,
    pub on_top_switch: Switch,
}

impl SettingsForm {
    pub fn collect(&self) -> AppSettings {
        let mic_device = self
            .mic_ids
            .get(self.mic_dropdown.selected() as usize)
            .cloned()
            .flatten();

        AppSettings {
            mic_enabled: self.mic_switch.is_active(),
            mic_device,
            system_audio_enabled: self.sys_switch.is_active(),
            output_dir: PathBuf::from(self.out_entry.text().as_str()),
            filename_template: self.template_entry.text().to_string(),
            export_formats: ExportFormats {
                json: self.chk_json.is_active(),
                markdown: self.chk_md.is_active(),
                txt: self.chk_txt.is_active(),
                srt: self.chk_srt.is_active(),
            },
            whisper_model: WHISPER_MODELS
                .get(selected_tab_index(&self.model_tabs))
                .copied()
                .unwrap_or("base")
                .to_string(),
            model_dir: PathBuf::from(self.model_dir_entry.text().as_str()),
            whisper_cli_path: {
                let raw = self.whisper_cli_entry.text();
                let trimmed = raw.trim();
                (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
            },
            language: LANGUAGES
                .get(self.lang_dropdown.selected() as usize)
                .copied()
                .unwrap_or("auto")
                .to_string(),
            inference_backend: match selected_tab_index(&self.backend_tabs) {
                1 => InferenceBackend::Cpu,
                2 => InferenceBackend::Cuda,
                _ => InferenceBackend::Auto,
            },
            live_transcription: self.live_switch.is_active(),
            retention_policy: match self.retention_dropdown.selected() {
                1 => RetentionPolicy::KeepMixedAndTranscript,
                2 => RetentionPolicy::KeepTranscriptOnly,
                3 => RetentionPolicy::KeepAudioOnly,
                _ => RetentionPolicy::KeepAll,
            },
            theme: match selected_tab_index(&self.theme_tabs) {
                1 => ThemePreference::Light,
                2 => ThemePreference::Dark,
                _ => ThemePreference::System,
            },
            toolbar_compact: true,
            show_audio_meters: self.meters_switch.is_active(),
            always_on_top: self.on_top_switch.is_active(),
        }
    }
}

pub fn add_row(
    grid: &Grid,
    label_group: &SizeGroup,
    row: i32,
    label_text: &str,
    widget: &impl IsA<gtk4::Widget>,
) {
    let label = Label::new(Some(label_text));
    label.set_halign(Align::Start);
    label.set_valign(Align::Center);
    label.set_xalign(0.0);
    label_group.add_widget(&label);
    grid.attach(&label, 0, row, 1, 1);
    grid.attach(widget, 1, row, 1, 1);
}

pub fn build_dropdown(items: &[&str], selected_idx: u32) -> DropDown {
    let dropdown = DropDown::new(Some(StringList::new(items)), None::<gtk4::Expression>);
    dropdown.set_selected(selected_idx);
    dropdown.set_halign(Align::Start);
    dropdown
}

pub fn selected_tab_index(tabs: &[ToggleButton]) -> usize {
    tabs.iter().position(|t| t.is_active()).unwrap_or(0)
}

pub fn build_text_tabs(items: &[&str], selected_idx: usize) -> (GtkBox, Vec<ToggleButton>) {
    let container = GtkBox::new(Orientation::Horizontal, 2);
    container.set_halign(Align::Start);
    container.add_css_class("mom-segmented");

    let mut tabs = Vec::with_capacity(items.len());
    for (idx, label) in items.iter().enumerate() {
        let btn = ToggleButton::with_label(label);
        btn.add_css_class("mom-seg-btn");
        if let Some(first) = tabs.first() {
            btn.set_group(Some(first));
        }
        btn.set_active(idx == selected_idx);
        container.append(&btn);
        tabs.push(btn);
    }
    (container, tabs)
}

pub fn build_icon_tabs(
    items: &[(&str, &str)],
    selected_idx: usize,
    is_dark: bool,
) -> (GtkBox, Vec<ToggleButton>) {
    let container = GtkBox::new(Orientation::Horizontal, 2);
    container.set_halign(Align::Start);
    container.add_css_class("mom-segmented");

    let mut tabs = Vec::with_capacity(items.len());
    for (idx, (icon_name, tooltip)) in items.iter().enumerate() {
        let btn = ToggleButton::new();
        btn.add_css_class("mom-seg-btn");
        btn.add_css_class("mom-seg-icon");
        btn.set_child(Some(&icons::action(icon_name, is_dark)));
        btn.set_tooltip_text(Some(tooltip));
        btn.update_property(&[gtk4::accessible::Property::Label(tooltip)]);
        if let Some(first) = tabs.first() {
            btn.set_group(Some(first));
        }
        btn.set_active(idx == selected_idx);
        container.append(&btn);
        tabs.push(btn);
    }
    (container, tabs)
}

pub fn build_switch(active: bool) -> Switch {
    let sw = Switch::new();
    sw.set_active(active);
    sw.set_halign(Align::Start);
    sw
}

pub fn build_folder_picker(
    parent_win: &Window,
    title: &str,
    tooltip: &str,
    initial_path: &Path,
    is_dark: bool,
) -> (GtkBox, Entry) {
    let container = GtkBox::new(Orientation::Horizontal, 6);
    let entry = Entry::new();
    entry.set_hexpand(true);
    entry.set_text(&initial_path.to_string_lossy());

    let browse = icons::icon_button("folder", tooltip, is_dark);
    container.append(&entry);
    container.append(&browse);

    let win_ref = parent_win.clone();
    let entry_ref = entry.clone();
    let title = title.to_string();
    browse.connect_clicked(move |_| {
        let dialog = FileDialog::builder().title(&title).build();
        let entry_inner = entry_ref.clone();
        dialog.select_folder(Some(&win_ref), None::<&gio::Cancellable>, move |res| {
            if let Ok(file) = res
                && let Some(path) = file.path()
            {
                entry_inner.set_text(&path.to_string_lossy());
            }
        });
    });

    (container, entry)
}

pub fn format_model_status(model_dir: &Path, model_name: &str) -> String {
    let path = resolve_model_path(model_dir, model_name);
    match validate_ggml_model(&path) {
        ModelValidation::Valid => {
            let mb = std::fs::metadata(&path)
                .map(|m| m.len() / (1024 * 1024))
                .unwrap_or(0);
            format!("Installed ({mb} MB)")
        }
        ModelValidation::Missing => "Missing (not downloaded)".to_string(),
        ModelValidation::InvalidFormat(reason) => format!("Invalid ({reason})"),
    }
}

pub fn build_model_actions(
    parent_win: &Window,
    model_tabs: &[ToggleButton],
    model_dir_entry: &Entry,
    is_dark: bool,
) -> GtkBox {
    let model_tabs = model_tabs.to_vec();
    let container = GtkBox::new(Orientation::Horizontal, 8);
    let status = Label::new(Some(&format_model_status(
        Path::new(model_dir_entry.text().as_str()),
        WHISPER_MODELS
            .get(selected_tab_index(&model_tabs))
            .copied()
            .unwrap_or("base"),
    )));
    status.set_hexpand(true);
    status.set_xalign(0.0);

    let dl_btn = icons::icon_button("download", "Download model", is_dark);
    let import_btn = icons::icon_button("upload", "Import model file…", is_dark);
    container.append(&status);
    container.append(&dl_btn);
    container.append(&import_btn);

    let refresh_status = {
        let model_tabs = model_tabs.clone();
        let model_dir_entry = model_dir_entry.clone();
        let status = status.clone();
        move || {
            let name = WHISPER_MODELS
                .get(selected_tab_index(&model_tabs))
                .copied()
                .unwrap_or("base");
            status.set_text(&format_model_status(
                Path::new(model_dir_entry.text().as_str()),
                name,
            ));
        }
    };

    for tab in &model_tabs {
        let refresh = refresh_status.clone();
        tab.connect_toggled(move |btn| {
            if btn.is_active() {
                refresh();
            }
        });
    }
    {
        let refresh = refresh_status.clone();
        model_dir_entry.connect_changed(move |_| refresh());
    }

    {
        let model_tabs = model_tabs.clone();
        let model_dir_entry = model_dir_entry.clone();
        let status = status.clone();
        let dl_btn_ref = dl_btn.clone();
        dl_btn.connect_clicked(move |_| {
            let name = WHISPER_MODELS
                .get(selected_tab_index(&model_tabs))
                .copied()
                .unwrap_or("base")
                .to_string();
            let dir = PathBuf::from(model_dir_entry.text().as_str());
            dl_btn_ref.set_sensitive(false);
            status.set_text(&format!("Downloading {name}…"));

            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(download_model(&dir, &name));
            });

            let status_lbl = status.clone();
            let btn = dl_btn_ref.clone();
            let refresh = refresh_status.clone();
            glib::timeout_add_local(Duration::from_millis(150), move || match rx.try_recv() {
                Ok(Ok(_)) => {
                    btn.set_sensitive(true);
                    refresh();
                    glib::ControlFlow::Break
                }
                Ok(Err(err)) => {
                    btn.set_sensitive(true);
                    status_lbl.set_text(&err);
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(_) => {
                    btn.set_sensitive(true);
                    glib::ControlFlow::Break
                }
            });
        });
    }

    {
        let win_ref = parent_win.clone();
        let model_tabs = model_tabs.clone();
        let model_dir_entry = model_dir_entry.clone();
        let status = status.clone();
        import_btn.connect_clicked(move |_| {
            let dialog = FileDialog::builder()
                .title("Import Whisper GGML Model")
                .build();
            let name = WHISPER_MODELS
                .get(selected_tab_index(&model_tabs))
                .copied()
                .unwrap_or("base")
                .to_string();
            let dir = PathBuf::from(model_dir_entry.text().as_str());
            let status_lbl = status.clone();
            dialog.open(Some(&win_ref), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res
                    && let Some(src) = file.path()
                {
                    match import_model_file(&src, &dir, &name) {
                        Ok(_) => status_lbl.set_text(&format_model_status(&dir, &name)),
                        Err(err) => status_lbl.set_text(&err),
                    }
                }
            });
        });
    }

    container
}
