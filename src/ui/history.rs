use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    Align, ApplicationWindow, Box as GtkBox, Button, DropDown, Label, Orientation, PolicyType,
    ScrolledWindow, SearchEntry, StringList, Window,
};

use crate::services::recording_service::RecordingService;
use crate::storage::database::{RecordingRecord, RecordingStatus};
use crate::ui::components::icons;

const PAGE_SIZE: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFilter {
    All,
    Completed,
    Interrupted,
    Recovered,
    TranscriptionFailed,
    ExportFailed,
}

pub fn filter_records<'a>(
    records: &'a [RecordingRecord],
    query: &str,
    filter: HistoryFilter,
) -> Vec<&'a RecordingRecord> {
    let q = query.trim().to_lowercase();
    records
        .iter()
        .filter(|rec| {
            let status_ok = match filter {
                HistoryFilter::All => true,
                HistoryFilter::Completed => rec.status == RecordingStatus::Completed,
                HistoryFilter::Interrupted => rec.status == RecordingStatus::Interrupted,
                HistoryFilter::Recovered => rec.status == RecordingStatus::Recovered,
                HistoryFilter::TranscriptionFailed => {
                    matches!(
                        rec.status,
                        RecordingStatus::TranscriptionFailed | RecordingStatus::Failed
                    )
                }
                HistoryFilter::ExportFailed => rec.status == RecordingStatus::ExportFailed,
            };
            let title_ok = q.is_empty() || rec.title.to_lowercase().contains(&q);
            status_ok && title_ok
        })
        .collect()
}

pub fn status_display_label(status: RecordingStatus) -> &'static str {
    match status {
        RecordingStatus::Completed => "Completed",
        RecordingStatus::Interrupted => "Interrupted",
        RecordingStatus::Recovered => "Recovered",
        RecordingStatus::TranscriptionFailed | RecordingStatus::Failed => "Transcription Failed",
        RecordingStatus::ExportFailed => "Export Failed",
        RecordingStatus::Recording => "Recording",
        RecordingStatus::Transcribing => "Transcribing",
    }
}

pub fn has_usable_transcript(rec: &RecordingRecord) -> bool {
    rec.export_paths
        .iter()
        .any(|p| p.extension().and_then(|e| e.to_str()) == Some("json") && p.exists())
        || rec.session_dir.join("transcript.json").exists()
}

fn open_path_with_system(path: &Path) {
    let _ = Command::new("xdg-open").arg(path).spawn();
}

pub fn open_history_window(
    parent: &ApplicationWindow,
    service: Rc<RefCell<RecordingService>>,
    is_dark: bool,
) {
    let win = Window::builder()
        .title("Mom Recording History")
        .transient_for(parent)
        .modal(true)
        .default_width(640)
        .default_height(500)
        .build();

    let outer = GtkBox::new(Orientation::Vertical, 10);
    outer.set_margin_top(14);
    outer.set_margin_bottom(14);
    outer.set_margin_start(16);
    outer.set_margin_end(16);

    // Search + Status filter + Refresh bar
    let filter_bar = GtkBox::new(Orientation::Horizontal, 8);
    let search_entry = SearchEntry::new();
    search_entry.set_hexpand(true);
    search_entry.set_placeholder_text(Some("Search recordings by title…"));
    let filter_dropdown = DropDown::new(
        Some(StringList::new(&[
            "All",
            "Completed",
            "Interrupted",
            "Recovered",
            "Transcription Failed",
            "Export Failed",
        ])),
        None::<gtk4::Expression>,
    );
    let refresh_btn = icons::icon_button("rotate-cw", "Refresh history", is_dark);
    filter_bar.append(&search_entry);
    filter_bar.append(&filter_dropdown);
    filter_bar.append(&refresh_btn);
    outer.append(&filter_bar);

    let scroll = ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .overlay_scrolling(false)
        .hscrollbar_policy(PolicyType::Never)
        .build();
    let list_box = GtkBox::new(Orientation::Vertical, 8);
    scroll.set_child(Some(&list_box));
    outer.append(&scroll);

    let load_page = |svc: &Rc<RefCell<RecordingService>>,
                     limit: usize,
                     offset: usize|
     -> Result<(Vec<RecordingRecord>, usize), String> {
        let borrowed = svc.borrow();
        let store = borrowed
            .store()
            .ok_or_else(|| "Recording history database is unavailable.".to_string())?;
        let total = store.count_all()?;
        let page = store.list_page(limit, offset)?;
        Ok((page, total))
    };
    type HistoryPageState = Rc<RefCell<Result<(Vec<RecordingRecord>, usize), String>>>;
    let state: HistoryPageState = Rc::new(RefCell::new(load_page(&service, PAGE_SIZE, 0)));

    let load_more_btn = Button::with_label("Load More");
    load_more_btn.set_halign(Align::Center);

    let rebuild_list = {
        let state = Rc::clone(&state);
        let list_box = list_box.clone();
        let search_entry = search_entry.clone();
        let filter_dropdown = filter_dropdown.clone();
        let service = Rc::clone(&service);
        let win_ref = win.clone();
        let load_more_btn = load_more_btn.clone();
        move || {
            while let Some(child) = list_box.first_child() {
                list_box.remove(&child);
            }
            let guard = state.borrow();
            let (records, total) = match &*guard {
                Ok(pair) => pair,
                Err(err) => {
                    load_more_btn.set_visible(false);
                    let err_lbl = Label::new(Some(err));
                    err_lbl.set_wrap(true);
                    err_lbl.add_css_class("dim-label");
                    err_lbl.set_margin_top(24);
                    list_box.append(&err_lbl);
                    return;
                }
            };
            load_more_btn.set_visible(records.len() < *total);
            if *total > records.len() {
                load_more_btn
                    .set_label(&format!("Load More ({} remaining)", total - records.len()));
            }
            if records.is_empty() {
                let empty = Label::new(Some("No recordings in library yet."));
                empty.add_css_class("dim-label");
                empty.set_margin_top(24);
                list_box.append(&empty);
                return;
            }
            let filter = match filter_dropdown.selected() {
                1 => HistoryFilter::Completed,
                2 => HistoryFilter::Interrupted,
                3 => HistoryFilter::Recovered,
                4 => HistoryFilter::TranscriptionFailed,
                5 => HistoryFilter::ExportFailed,
                _ => HistoryFilter::All,
            };
            let matches = filter_records(records, search_entry.text().as_str(), filter);
            if matches.is_empty() {
                let empty = Label::new(Some("No matching recordings found."));
                empty.add_css_class("dim-label");
                empty.set_margin_top(24);
                list_box.append(&empty);
                return;
            }
            for rec in matches {
                list_box.append(&build_history_row(rec, &service, &win_ref, is_dark));
            }
        }
    };

    rebuild_list();
    {
        let rebuild = rebuild_list.clone();
        search_entry.connect_search_changed(move |_| rebuild());
    }
    {
        let rebuild = rebuild_list.clone();
        filter_dropdown.connect_selected_notify(move |_| rebuild());
    }
    {
        let svc = Rc::clone(&service);
        let state = Rc::clone(&state);
        let rebuild = rebuild_list.clone();
        refresh_btn.connect_clicked(move |_| {
            let loaded_len = state
                .borrow()
                .as_ref()
                .map(|(r, _)| r.len().max(PAGE_SIZE))
                .unwrap_or(PAGE_SIZE);
            *state.borrow_mut() = load_page(&svc, loaded_len, 0);
            rebuild();
        });
    }
    {
        let svc = Rc::clone(&service);
        let state = Rc::clone(&state);
        let rebuild = rebuild_list;
        load_more_btn.connect_clicked(move |_| {
            let offset = state.borrow().as_ref().map(|(r, _)| r.len()).unwrap_or(0);
            if let Ok((mut next_page, total)) = load_page(&svc, PAGE_SIZE, offset)
                && let Ok((existing, total_ref)) = &mut *state.borrow_mut()
            {
                existing.append(&mut next_page);
                *total_ref = total;
            }
            rebuild();
        });
    }

    let footer = GtkBox::new(Orientation::Horizontal, 8);
    footer.append(&load_more_btn);
    let spacer = GtkBox::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    footer.append(&spacer);
    let close_btn = Button::with_label("Close");
    {
        let win_ref = win.clone();
        close_btn.connect_clicked(move |_| win_ref.close());
    }
    footer.append(&close_btn);
    outer.append(&footer);

    win.set_child(Some(&outer));
    win.present();
}

fn build_history_row(
    rec: &RecordingRecord,
    service: &Rc<RefCell<RecordingService>>,
    win: &Window,
    is_dark: bool,
) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 8);
    row.set_margin_bottom(4);

    let info = GtkBox::new(Orientation::Vertical, 2);
    info.set_hexpand(true);

    let title = Label::new(Some(&rec.title));
    title.set_halign(Align::Start);
    info.append(&title);

    let status_lbl = status_display_label(rec.status);
    let retention_txt = if let Some(summary) = rec.retention_summary.as_deref() {
        summary.to_string()
    } else if rec.status == RecordingStatus::Completed && !rec.retention_applied {
        "retention pending".to_string()
    } else {
        "audio preserved".to_string()
    };
    let detail = rec
        .error_message
        .as_deref()
        .map(|e| format!(" • {e}"))
        .unwrap_or_default();
    let status_txt = format!(
        "{status_lbl} • {:.1}s • {} • {retention_txt}{detail}",
        rec.duration_seconds, rec.started_at
    );
    let sub = Label::new(Some(&status_txt));
    sub.set_halign(Align::Start);
    sub.set_wrap(true);
    sub.add_css_class("dim-label");
    info.append(&sub);
    row.append(&info);

    if let Some(transcript) = rec.export_paths.iter().find(|p| p.exists()) {
        let open_btn = Button::with_label("Transcript");
        open_btn.set_tooltip_text(Some("Open transcript file"));
        let path = transcript.clone();
        open_btn.connect_clicked(move |_| open_path_with_system(&path));
        row.append(&open_btn);
    }

    if rec.session_dir.exists() {
        let dir_btn = icons::icon_button("folder", "Open recording folder", is_dark);
        let dir_path = rec.session_dir.clone();
        dir_btn.connect_clicked(move |_| open_path_with_system(&dir_path));
        row.append(&dir_btn);
    }

    if rec.status == RecordingStatus::ExportFailed && has_usable_transcript(rec) {
        let export_btn = Button::with_label("Retry Export");
        export_btn.set_tooltip_text(Some("Retry exporting from existing transcript"));
        let svc_ref = Rc::clone(service);
        let win_ref = win.clone();
        let rec_clone = rec.clone();
        export_btn.connect_clicked(move |_| {
            if let Err(err) = svc_ref
                .borrow_mut()
                .retry_export_history_record(rec_clone.clone())
            {
                eprintln!("history export retry ignored: {err}");
            }
            win_ref.close();
        });
        row.append(&export_btn);
    }

    if matches!(
        rec.status,
        RecordingStatus::Interrupted
            | RecordingStatus::Recovered
            | RecordingStatus::TranscriptionFailed
            | RecordingStatus::ExportFailed
            | RecordingStatus::Failed
    ) && rec.mixed_path.as_ref().is_some_and(|p| p.exists())
    {
        let retry_btn = icons::icon_button("rotate-cw", "Retry transcription", is_dark);
        let svc_ref = Rc::clone(service);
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

    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::settings::RetentionPolicy;
    use std::path::PathBuf;

    fn sample(id: &str, title: &str, status: RecordingStatus) -> RecordingRecord {
        RecordingRecord {
            id: id.into(),
            title: title.into(),
            started_at: "2026-12-23T10:00:00Z".into(),
            duration_seconds: 10.0,
            status,
            error_message: None,
            session_dir: PathBuf::from("/tmp"),
            mic_path: None,
            system_path: None,
            mixed_path: None,
            export_paths: vec![],
            retention_policy: RetentionPolicy::KeepAll,
            retention_applied: false,
            retention_summary: None,
            settings_snapshot_json: "{}".into(),
        }
    }

    #[test]
    fn filters_history_by_title_and_status() {
        let records = vec![
            sample("1", "Weekly Standup", RecordingStatus::Completed),
            sample("2", "Design Review", RecordingStatus::Interrupted),
            sample("3", "Standup Retro", RecordingStatus::TranscriptionFailed),
            sample("4", "Export Check", RecordingStatus::ExportFailed),
            sample("5", "Crash Recovery", RecordingStatus::Recovered),
        ];

        assert_eq!(filter_records(&records, "", HistoryFilter::All).len(), 5);
        let standup_failed =
            filter_records(&records, "standup", HistoryFilter::TranscriptionFailed);
        assert_eq!(standup_failed.len(), 1);
        assert_eq!(standup_failed[0].id, "3");
        assert_eq!(
            filter_records(&records, "", HistoryFilter::Interrupted).len(),
            1
        );
        assert_eq!(
            filter_records(&records, "", HistoryFilter::Recovered).len(),
            1
        );
        assert_eq!(
            filter_records(&records, "", HistoryFilter::ExportFailed).len(),
            1
        );
        assert_eq!(
            status_display_label(RecordingStatus::ExportFailed),
            "Export Failed"
        );
    }
}
