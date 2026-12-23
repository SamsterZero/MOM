use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    Align, ApplicationWindow, Box as GtkBox, Button, Label, Orientation, PolicyType,
    ScrolledWindow, Window,
};

use crate::services::recording_service::RecordingService;
use crate::storage::database::RecordingStatus;
use crate::ui::components::icons;

pub fn open_history_window(
    parent: &ApplicationWindow,
    service: Rc<RefCell<RecordingService>>,
    is_dark: bool,
) {
    let win = Window::builder()
        .title("Mom Recording History")
        .transient_for(parent)
        .modal(true)
        .default_width(580)
        .default_height(460)
        .build();

    let outer = GtkBox::new(Orientation::Vertical, 10);
    outer.set_margin_top(14);
    outer.set_margin_bottom(14);
    outer.set_margin_start(16);
    outer.set_margin_end(16);

    let scroll = ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .overlay_scrolling(false)
        .hscrollbar_policy(PolicyType::Never)
        .build();
    let list_box = GtkBox::new(Orientation::Vertical, 8);
    scroll.set_child(Some(&list_box));
    outer.append(&scroll);

    let records = service
        .borrow()
        .store()
        .and_then(|s| s.list_recent(50).ok())
        .unwrap_or_default();

    if records.is_empty() {
        let empty = Label::new(Some("No recordings in library yet."));
        empty.add_css_class("dim-label");
        empty.set_margin_top(24);
        list_box.append(&empty);
    } else {
        for rec in records {
            let row = GtkBox::new(Orientation::Horizontal, 10);
            row.set_margin_bottom(4);

            let info = GtkBox::new(Orientation::Vertical, 2);
            info.set_hexpand(true);

            let title = Label::new(Some(&rec.title));
            title.set_halign(Align::Start);
            info.append(&title);

            let status_txt = match rec.status {
                RecordingStatus::Completed => format!(
                    "{:.1}s • {} • {}",
                    rec.duration_seconds,
                    rec.started_at,
                    rec.retention_summary.as_deref().unwrap_or("completed")
                ),
                RecordingStatus::Failed => format!(
                    "{:.1}s • Failed: {}",
                    rec.duration_seconds,
                    rec.error_message.as_deref().unwrap_or("unknown error")
                ),
                RecordingStatus::Recording => "Recording…".to_string(),
                RecordingStatus::Transcribing => "Transcribing…".to_string(),
            };
            let sub = Label::new(Some(&status_txt));
            sub.set_halign(Align::Start);
            sub.set_wrap(true);
            sub.add_css_class("dim-label");
            info.append(&sub);
            row.append(&info);

            if rec.status == RecordingStatus::Failed
                && rec.mixed_path.as_ref().is_some_and(|p| p.exists())
            {
                let retry_btn = icons::icon_button("rotate-cw", "Retry transcription", is_dark);
                let svc_ref = Rc::clone(&service);
                let win_ref = win.clone();
                let rec_clone = rec.clone();
                retry_btn.connect_clicked(move |_| {
                    if let Err(err) = svc_ref.borrow_mut().retry_history_record(rec_clone.clone()) {
                        eprintln!("history retry ignored: {err}");
                    }
                    win_ref.close();
                });
                row.append(&retry_btn);
            }

            list_box.append(&row);
        }
    }

    let close_btn = Button::with_label("Close");
    close_btn.set_halign(Align::End);
    {
        let win_ref = win.clone();
        close_btn.connect_clicked(move |_| win_ref.close());
    }
    outer.append(&close_btn);

    win.set_child(Some(&outer));
    win.present();
}
