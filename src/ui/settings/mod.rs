mod fields;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, Entry, Grid, Label,
    Orientation, PolicyType, ScrolledWindow, SizeGroup, SizeGroupMode, Stack, StackTransitionType,
    ToggleButton, Window,
};

use crate::audio::devices::list_sources;
use crate::services::recording_service::RecordingService;
use crate::storage::settings::{AppSettings, InferenceBackend, RetentionPolicy, ThemePreference};
use crate::ui::theme::ThemeManager;
use crate::ui::wayland;
use fields::{
    LANGUAGES, SettingsForm, WHISPER_MODELS, add_row, build_dropdown, build_folder_picker,
    build_icon_tabs, build_model_actions, build_switch, build_text_tabs,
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
        .default_width(660)
        .default_height(640)
        .build();
    win.add_css_class("mom-glass-window");
    win.add_css_class("mom-settings-window");
    if !theme_manager.borrow().is_dark() {
        win.add_css_class("mom-light");
    }

    let outer = GtkBox::new(Orientation::Vertical, 0);

    let main_split = GtkBox::new(Orientation::Horizontal, 0);
    main_split.set_vexpand(true);
    main_split.set_hexpand(true);

    let nav_box = GtkBox::new(Orientation::Vertical, 4);
    nav_box.add_css_class("mom-settings-nav");
    nav_box.add_css_class("mom-settings-sidebar");

    let stack = Stack::builder()
        .transition_type(StackTransitionType::Crossfade)
        .transition_duration(120)
        .hhomogeneous(false)
        .vhomogeneous(false)
        .hexpand(true)
        .vexpand(true)
        .build();

    let scroll = ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .overlay_scrolling(false)
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .build();
    scroll.set_child(Some(&stack));

    main_split.append(&nav_box);
    main_split.append(&scroll);
    outer.append(&main_split);

    let label_group = SizeGroup::new(SizeGroupMode::Horizontal);
    let mut nav_buttons: Vec<ToggleButton> = Vec::with_capacity(4);
    let mut build_section = |id: &str, heading: &str| -> (GtkBox, Grid) {
        let nav_btn = ToggleButton::with_label(heading);
        nav_btn.add_css_class("mom-nav-btn");
        if let Some(first) = nav_buttons.first() {
            nav_btn.set_group(Some(first));
        }
        if nav_buttons.is_empty() {
            nav_btn.set_active(true);
        }
        {
            let stack_ref = stack.clone();
            let page_id = id.to_string();
            nav_btn.connect_toggled(move |btn| {
                if btn.is_active() {
                    stack_ref.set_visible_child_name(&page_id);
                }
            });
        }
        nav_box.append(&nav_btn);
        nav_buttons.push(nav_btn);

        let page = GtkBox::new(Orientation::Vertical, 12);
        page.add_css_class("mom-settings-page");
        page.set_margin_top(16);
        page.set_margin_bottom(16);
        page.set_margin_start(18);
        page.set_margin_end(14);

        let title = Label::new(Some(heading));
        title.set_halign(Align::Start);
        title.add_css_class("mom-settings-section-title");
        page.append(&title);

        let grid = Grid::builder().row_spacing(10).column_spacing(14).build();
        page.append(&grid);
        stack.add_named(&page, Some(id));
        (page, grid)
    };

    // 1. Audio section
    let (_audio_section, audio_grid) = build_section("audio", "Audio");
    let mut row = 0;

    let mic_switch = build_switch(current.mic_enabled);
    add_row(
        &audio_grid,
        &label_group,
        row,
        "Capture microphone",
        &mic_switch,
    );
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
    add_row(
        &audio_grid,
        &label_group,
        row,
        "Microphone device",
        &mic_dropdown,
    );
    row += 1;

    if let Some(warn_msg) = device_warning {
        let warn_lbl = Label::new(Some(&warn_msg));
        warn_lbl.set_halign(Align::Start);
        warn_lbl.set_wrap(true);
        warn_lbl.add_css_class("dim-label");
        audio_grid.attach(&warn_lbl, 1, row, 1, 1);
        row += 1;
    }

    let sys_switch = build_switch(current.system_audio_enabled);
    add_row(
        &audio_grid,
        &label_group,
        row,
        "Capture system audio",
        &sys_switch,
    );

    let is_dark = theme_manager.borrow().is_dark();

    // 2. Transcription section
    let (_transcription_section, transcription_grid) =
        build_section("transcription", "Transcription");
    let mut row = 0;

    let model_idx = WHISPER_MODELS
        .iter()
        .position(|&m| m == current.whisper_model)
        .unwrap_or(1);
    let (model_box, model_tabs) = build_text_tabs(WHISPER_MODELS, model_idx);
    add_row(
        &transcription_grid,
        &label_group,
        row,
        "Whisper model",
        &model_box,
    );
    row += 1;

    let (model_dir_box, model_dir_entry) = build_folder_picker(
        &win,
        "Select Model Directory",
        "Browse model directory",
        &current.model_dir,
        is_dark,
    );
    add_row(
        &transcription_grid,
        &label_group,
        row,
        "Model location",
        &model_dir_box,
    );
    row += 1;

    let model_actions = build_model_actions(&win, &model_tabs, &model_dir_entry, is_dark);
    add_row(
        &transcription_grid,
        &label_group,
        row,
        "Model status",
        &model_actions,
    );
    row += 1;

    let whisper_cli_entry = Entry::new();
    whisper_cli_entry.set_placeholder_text(Some("Auto-detect whisper-cli on PATH"));
    if let Some(cli_path) = &current.whisper_cli_path {
        whisper_cli_entry.set_text(&cli_path.to_string_lossy());
    }
    add_row(
        &transcription_grid,
        &label_group,
        row,
        "Whisper CLI path",
        &whisper_cli_entry,
    );
    row += 1;

    let lang_labels = ["Auto-detect", "English (en)", "Hindi (hi)", "Marathi (mr)"];
    let lang_idx = LANGUAGES
        .iter()
        .position(|&l| l == current.language)
        .unwrap_or(0) as u32;
    let lang_dropdown = build_dropdown(&lang_labels, lang_idx);
    add_row(
        &transcription_grid,
        &label_group,
        row,
        "Language",
        &lang_dropdown,
    );
    row += 1;

    let (backend_box, backend_tabs) = build_text_tabs(
        &["Auto", "CPU", "CUDA"],
        match current.inference_backend {
            InferenceBackend::Auto => 0,
            InferenceBackend::Cpu => 1,
            InferenceBackend::Cuda => 2,
        },
    );
    add_row(
        &transcription_grid,
        &label_group,
        row,
        "Inference backend",
        &backend_box,
    );
    row += 1;

    let backend_hint = Label::new(Some("Checking whisper-cli availability…"));
    backend_hint.set_halign(Align::Start);
    backend_hint.set_wrap(true);
    backend_hint.add_css_class("dim-label");
    transcription_grid.attach(&backend_hint, 1, row, 1, 1);
    row += 1;

    let cli_check_gen = Rc::new(Cell::new(0u64));
    let trigger_cli_check = {
        let backend_hint = backend_hint.clone();
        let cli_check_gen = Rc::clone(&cli_check_gen);
        move |raw_path: &str| {
            let trimmed = raw_path.trim();
            let path = (!trimmed.is_empty()).then(|| PathBuf::from(trimmed));
            let next_gen = cli_check_gen.get().wrapping_add(1);
            cli_check_gen.set(next_gen);

            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let found =
                    crate::transcription::whisper::WhisperCliEngine::find_binary(path.as_deref())
                        .is_some();
                let _ = tx.send(found);
            });

            let hint = backend_hint.clone();
            let gen_ref = Rc::clone(&cli_check_gen);
            glib::timeout_add_local(Duration::from_millis(40), move || match rx.try_recv() {
                Ok(found) => {
                    if gen_ref.get() == next_gen {
                        let text = if found {
                            "Auto/CUDA automatically falls back to CPU (-ng) if GPU initialization fails."
                        } else {
                            "whisper-cli not found — set the binary path above or install whisper.cpp."
                        };
                        hint.set_text(text);
                    }
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if gen_ref.get() != next_gen {
                        glib::ControlFlow::Break
                    } else {
                        glib::ControlFlow::Continue
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            });
        }
    };

    trigger_cli_check(&whisper_cli_entry.text());
    {
        let trigger = trigger_cli_check.clone();
        whisper_cli_entry.connect_changed(move |entry| {
            trigger(&entry.text());
        });
    }

    let live_switch = build_switch(current.live_transcription);
    add_row(
        &transcription_grid,
        &label_group,
        row,
        "Live transcription",
        &live_switch,
    );

    // 3. Output section
    let (_output_section, output_grid) = build_section("output", "Output");
    let mut row = 0;

    let (out_box, out_entry) = build_folder_picker(
        &win,
        "Select Output Directory",
        "Browse output directory",
        &current.output_dir,
        is_dark,
    );
    add_row(
        &output_grid,
        &label_group,
        row,
        "Output directory",
        &out_box,
    );
    row += 1;

    let template_entry = Entry::new();
    template_entry.set_text(&current.filename_template);
    add_row(
        &output_grid,
        &label_group,
        row,
        "Filename template",
        &template_entry,
    );
    row += 1;

    let fmt_box = GtkBox::new(Orientation::Horizontal, 10);
    fmt_box.set_halign(Align::Start);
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
    add_row(&output_grid, &label_group, row, "Export formats", &fmt_box);
    row += 1;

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
    add_row(
        &output_grid,
        &label_group,
        row,
        "Retention policy",
        &retention_dropdown,
    );

    // 4. Appearance section
    let (appearance_content, appearance_grid) = build_section("appearance", "Appearance");
    let mut row = 0;

    let (theme_box, theme_tabs) = build_icon_tabs(
        &[("monitor", "System"), ("sun", "Light"), ("moon", "Dark")],
        match current.theme {
            ThemePreference::System => 0,
            ThemePreference::Light => 1,
            ThemePreference::Dark => 2,
        },
        is_dark,
    );
    add_row(&appearance_grid, &label_group, row, "Theme", &theme_box);
    row += 1;

    let meters_switch = build_switch(current.show_audio_meters);
    add_row(
        &appearance_grid,
        &label_group,
        row,
        "Show audio meters",
        &meters_switch,
    );
    row += 1;

    let on_top_switch = build_switch(current.always_on_top);
    add_row(
        &appearance_grid,
        &label_group,
        row,
        "Always on top",
        &on_top_switch,
    );

    let wayland_note = Label::new(Some(
        "On KDE Wayland, 'Always on top' configures a KWin window rule for the toolbar.",
    ));
    wayland_note.set_wrap(true);
    wayland_note.set_xalign(0.0);
    wayland_note.add_css_class("dim-label");
    appearance_content.append(&wayland_note);

    // Status message + action buttons
    let status_lbl = Label::new(None);
    status_lbl.set_xalign(0.0);
    status_lbl.set_margin_top(6);
    status_lbl.set_margin_start(16);
    status_lbl.set_margin_end(16);
    status_lbl.set_visible(false);
    outer.append(&status_lbl);

    let btn_row = GtkBox::new(Orientation::Horizontal, 8);
    btn_row.set_margin_top(10);
    btn_row.set_margin_bottom(14);
    btn_row.set_margin_start(16);
    btn_row.set_margin_end(16);
    let quit_btn = Button::with_label("Quit Mom");
    quit_btn.add_css_class("mom-quit-btn");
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
        model_tabs,
        model_dir_entry,
        whisper_cli_entry,
        lang_dropdown,
        backend_tabs,
        live_switch,
        retention_dropdown,
        theme_tabs,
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
                status_lbl.set_visible(true);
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

    // Adaptive navigation: sidebar when wide, top pill tabs when narrow
    let apply_nav_layout = {
        let main_split = main_split.clone();
        let nav_box = nav_box.clone();
        let nav_buttons = nav_buttons.clone();
        let last_wide = RefCell::new(None::<bool>);
        move |width: i32| {
            let is_wide = width >= 560;
            if *last_wide.borrow() == Some(is_wide) {
                return;
            }
            *last_wide.borrow_mut() = Some(is_wide);
            for btn in &nav_buttons {
                if let Some(lbl) = btn.child().and_then(|c| c.downcast::<Label>().ok()) {
                    lbl.set_xalign(if is_wide { 0.0 } else { 0.5 });
                }
            }
            if is_wide {
                main_split.set_orientation(Orientation::Horizontal);
                nav_box.set_orientation(Orientation::Vertical);
                nav_box.set_vexpand(true);
                nav_box.set_hexpand(false);
                nav_box.set_halign(Align::Fill);
                nav_box.set_width_request(156);
                nav_box.remove_css_class("mom-settings-top-tabs");
                nav_box.add_css_class("mom-settings-sidebar");
            } else {
                main_split.set_orientation(Orientation::Vertical);
                nav_box.set_orientation(Orientation::Horizontal);
                nav_box.set_vexpand(false);
                nav_box.set_hexpand(false);
                nav_box.set_halign(Align::Center);
                nav_box.set_width_request(-1);
                nav_box.remove_css_class("mom-settings-sidebar");
                nav_box.add_css_class("mom-settings-top-tabs");
            }
        }
    };
    apply_nav_layout(win.default_width());
    win.connect_default_width_notify(move |w| {
        let width = if w.width() > 0 {
            w.width()
        } else {
            w.default_width()
        };
        apply_nav_layout(width);
    });

    win.set_child(Some(&outer));
    win.present();
}
