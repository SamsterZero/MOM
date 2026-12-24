mod fields;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk4::gio;
use gtk4::prelude::*;
use gtk4::{
    Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, Entry, Grid, Label,
    Orientation, PolicyType, ScrolledWindow, Window,
};

use crate::audio::devices::list_sources;
use crate::services::recording_service::RecordingService;
use crate::storage::settings::{AppSettings, InferenceBackend, RetentionPolicy, ThemePreference};
use crate::ui::theme::ThemeManager;
use crate::ui::wayland;
use fields::{
    LANGUAGES, SettingsForm, WHISPER_MODELS, add_row, build_dropdown, build_folder_picker,
    build_model_actions, build_switch,
};

pub fn open_settings_window(
    app: &Application,
    parent: &ApplicationWindow,
    config_path: PathBuf,
    settings: Rc<RefCell<AppSettings>>,
    service: Rc<RefCell<RecordingService>>,
    theme_manager: Rc<RefCell<ThemeManager>>,
    app_hold: Rc<RefCell<Option<gio::ApplicationHoldGuard>>>,
) {
    let current = settings.borrow().clone();

    let win = Window::builder()
        .title("Mom Settings")
        .transient_for(parent)
        .modal(true)
        .default_width(580)
        .default_height(680)
        .build();
    win.add_css_class("mom-glass-window");
    if !theme_manager.borrow().is_dark() {
        win.add_css_class("mom-light");
    }

    let outer = GtkBox::new(Orientation::Vertical, 12);
    outer.set_margin_top(14);
    outer.set_margin_bottom(14);
    outer.set_margin_start(16);
    outer.set_margin_end(16);

    let scroll = ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .overlay_scrolling(false)
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .build();
    let grid = Grid::builder()
        .row_spacing(10)
        .column_spacing(14)
        .margin_end(6)
        .build();
    grid.add_css_class("mom-glass-section");
    scroll.set_child(Some(&grid));
    outer.append(&scroll);

    let mut row = 0;

    // 1. Microphone toggle & device selection
    let mic_switch = build_switch(current.mic_enabled);
    add_row(&grid, row, "Capture microphone", &mic_switch);
    row += 1;

    let mut mic_ids: Vec<Option<String>> = vec![None];
    let mut mic_labels: Vec<String> = vec!["System Default".to_string()];
    let mut device_warning: Option<String> = None;
    match list_sources() {
        Ok(devices) => {
            let mics: Vec<_> = devices.into_iter().filter(|d| !d.is_monitor).collect();
            if mics.is_empty() {
                device_warning =
                    Some("No dedicated microphone sources detected; using System Default.".into());
            }
            for dev in mics {
                mic_labels.push(dev.name.clone());
                mic_ids.push(Some(dev.name));
            }
        }
        Err(err) => {
            crate::core::logging::warn(&format!("audio device discovery error: {err}"));
            device_warning = Some(format!("Audio device discovery unavailable: {err}"));
        }
    }
    let mic_strs: Vec<&str> = mic_labels.iter().map(|s| s.as_str()).collect();
    let mic_selected = mic_ids
        .iter()
        .position(|id| id == &current.mic_device)
        .unwrap_or(0) as u32;
    let mic_dropdown = build_dropdown(&mic_strs, mic_selected);
    add_row(&grid, row, "Microphone device", &mic_dropdown);
    row += 1;

    if let Some(warn_msg) = device_warning {
        let warn_lbl = Label::new(Some(&warn_msg));
        warn_lbl.set_halign(gtk4::Align::Start);
        warn_lbl.set_wrap(true);
        warn_lbl.add_css_class("dim-label");
        grid.attach(&warn_lbl, 1, row, 1, 1);
        row += 1;
    }

    // 2. System audio capture toggle
    let sys_switch = build_switch(current.system_audio_enabled);
    add_row(&grid, row, "Capture system audio", &sys_switch);
    row += 1;

    let is_dark = theme_manager.borrow().is_dark();

    // 3. Output directory
    let (out_box, out_entry) = build_folder_picker(
        &win,
        "Select Output Directory",
        "Browse output directory",
        &current.output_dir,
        is_dark,
    );
    add_row(&grid, row, "Output directory", &out_box);
    row += 1;

    // 4. Filename template
    let template_entry = Entry::new();
    template_entry.set_text(&current.filename_template);
    add_row(&grid, row, "Filename template", &template_entry);
    row += 1;

    // 5. Export formats
    let fmt_box = GtkBox::new(Orientation::Horizontal, 10);
    let chk_json = CheckButton::with_label("JSON");
    chk_json.set_active(current.export_formats.json);
    let chk_md = CheckButton::with_label("Markdown");
    chk_md.set_active(current.export_formats.markdown);
    let chk_txt = CheckButton::with_label("TXT");
    chk_txt.set_active(current.export_formats.txt);
    let chk_srt = CheckButton::with_label("SRT");
    chk_srt.set_active(current.export_formats.srt);
    fmt_box.append(&chk_json);
    fmt_box.append(&chk_md);
    fmt_box.append(&chk_txt);
    fmt_box.append(&chk_srt);
    add_row(&grid, row, "Export formats", &fmt_box);
    row += 1;

    // 6. Whisper model
    let model_idx = WHISPER_MODELS
        .iter()
        .position(|&m| m == current.whisper_model)
        .unwrap_or(1) as u32;
    let model_dropdown = build_dropdown(WHISPER_MODELS, model_idx);
    add_row(&grid, row, "Whisper model", &model_dropdown);
    row += 1;

    // 7. Model directory
    let (model_dir_box, model_dir_entry) = build_folder_picker(
        &win,
        "Select Model Directory",
        "Browse model directory",
        &current.model_dir,
        is_dark,
    );
    add_row(&grid, row, "Model location", &model_dir_box);
    row += 1;

    let model_actions = build_model_actions(&win, &model_dropdown, &model_dir_entry);
    add_row(&grid, row, "Model status", &model_actions);
    row += 1;

    let whisper_cli_entry = Entry::new();
    whisper_cli_entry.set_placeholder_text(Some("Auto-detect whisper-cli on PATH"));
    if let Some(cli_path) = &current.whisper_cli_path {
        whisper_cli_entry.set_text(&cli_path.to_string_lossy());
    }
    add_row(&grid, row, "Whisper CLI path", &whisper_cli_entry);
    row += 1;

    // 8. Language
    let lang_labels = ["Auto-detect", "English (en)", "Hindi (hi)", "Marathi (mr)"];
    let lang_idx = LANGUAGES
        .iter()
        .position(|&l| l == current.language)
        .unwrap_or(0) as u32;
    let lang_dropdown = build_dropdown(&lang_labels, lang_idx);
    add_row(&grid, row, "Language", &lang_dropdown);
    row += 1;

    // 9. Inference backend
    let backend_dropdown = build_dropdown(
        &["Auto", "CPU", "CUDA"],
        match current.inference_backend {
            InferenceBackend::Auto => 0,
            InferenceBackend::Cpu => 1,
            InferenceBackend::Cuda => 2,
        },
    );
    add_row(&grid, row, "Inference backend", &backend_dropdown);
    row += 1;

    let cli_found = crate::transcription::whisper::WhisperCliEngine::find_binary(
        current.whisper_cli_path.as_deref(),
    )
    .is_some();
    let backend_hint_text = if cli_found {
        "Auto/CUDA automatically falls back to CPU (-ng) if GPU initialization fails."
    } else {
        "whisper-cli not found — set the binary path above or install whisper.cpp."
    };
    let backend_hint = Label::new(Some(backend_hint_text));
    backend_hint.set_halign(gtk4::Align::Start);
    backend_hint.set_wrap(true);
    backend_hint.add_css_class("dim-label");
    grid.attach(&backend_hint, 1, row, 1, 1);
    row += 1;

    // 10. Live transcription toggle
    let live_switch = build_switch(current.live_transcription);
    add_row(&grid, row, "Live transcription", &live_switch);
    row += 1;

    // 11. Retention policy
    let retention_dropdown = build_dropdown(
        &[
            "Keep all tracks & transcript",
            "Keep mixed audio & transcript",
            "Keep transcript only",
            "Keep audio only",
        ],
        match current.retention_policy {
            RetentionPolicy::KeepAll => 0,
            RetentionPolicy::KeepMixedAndTranscript => 1,
            RetentionPolicy::KeepTranscriptOnly => 2,
            RetentionPolicy::KeepAudioOnly => 3,
        },
    );
    add_row(&grid, row, "Retention policy", &retention_dropdown);
    row += 1;

    // 12. Theme preference
    let theme_dropdown = build_dropdown(
        &["System", "Light", "Dark"],
        match current.theme {
            ThemePreference::System => 0,
            ThemePreference::Light => 1,
            ThemePreference::Dark => 2,
        },
    );
    add_row(&grid, row, "Theme", &theme_dropdown);
    row += 1;

    // 13. Show audio meters & Always on top toggles
    let meters_switch = build_switch(current.show_audio_meters);
    add_row(&grid, row, "Show audio meters", &meters_switch);
    row += 1;

    let on_top_switch = build_switch(current.always_on_top);
    add_row(&grid, row, "Always on top", &on_top_switch);
    row += 1;

    let wayland_note = Label::new(Some(
        "On KDE Wayland, 'Always on top' configures a KWin window rule for the toolbar.",
    ));
    wayland_note.set_wrap(true);
    wayland_note.set_xalign(0.0);
    wayland_note.add_css_class("dim-label");
    grid.attach(&wayland_note, 0, row, 2, 1);

    // Status message + action buttons
    let status_lbl = Label::new(None);
    status_lbl.set_xalign(0.0);
    outer.append(&status_lbl);

    let btn_row = GtkBox::new(Orientation::Horizontal, 8);
    let quit_btn = Button::with_label("Quit Mom");
    quit_btn.add_css_class("destructive-action");
    let spacer = GtkBox::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    let cancel_btn = Button::with_label("Cancel");
    cancel_btn.add_css_class("mom-btn-secondary");
    let save_btn = Button::with_label("Save");
    save_btn.add_css_class("suggested-action");
    btn_row.append(&quit_btn);
    btn_row.append(&spacer);
    btn_row.append(&cancel_btn);
    btn_row.append(&save_btn);
    outer.append(&btn_row);

    {
        let app = app.clone();
        let win_ref = win.clone();
        let service = Rc::clone(&service);
        quit_btn.connect_clicked(move |_| {
            service
                .borrow_mut()
                .finalize_blocking(std::time::Instant::now());
            app_hold.borrow_mut().take();
            win_ref.close();
            app.quit();
        });
    }

    {
        let win_ref = win.clone();
        cancel_btn.connect_clicked(move |_| win_ref.close());
    }

    let form = SettingsForm {
        mic_switch,
        mic_ids,
        mic_dropdown,
        sys_switch,
        out_entry,
        template_entry,
        chk_json,
        chk_md,
        chk_txt,
        chk_srt,
        model_dropdown,
        model_dir_entry,
        whisper_cli_entry,
        lang_dropdown,
        backend_dropdown,
        live_switch,
        retention_dropdown,
        theme_dropdown,
        meters_switch,
        on_top_switch,
    };

    {
        let win_ref = win.clone();
        let settings = Rc::clone(&settings);
        let service = Rc::clone(&service);
        let theme_manager = Rc::clone(&theme_manager);
        save_btn.connect_clicked(move |_| {
            let mut updated = form.collect();

            let warnings = updated.validate_and_recover();
            if let Err(err) = updated.save(&config_path) {
                status_lbl.set_text(&format!("Failed to save settings: {err}"));
                return;
            }
            for w in warnings {
                eprintln!("settings validation: {w}");
            }

            theme_manager.borrow_mut().set_mode(updated.theme);
            wayland::apply_always_on_top(updated.always_on_top);
            service.borrow_mut().update_settings(&updated);
            *settings.borrow_mut() = updated;
            win_ref.close();
        });
    }

    win.set_child(Some(&outer));
    win.present();
}
