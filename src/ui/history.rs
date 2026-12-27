use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, ApplicationWindow, Box as GtkBox, Button, DropDown, GestureClick, Label, Orientation,
    PolicyType, ScrolledWindow, SearchEntry, StringList, Window,
};

use crate::services::recording_service::RecordingService;
use crate::storage::database::{RecordingRecord, RecordingStatus};
use crate::storage::settings::RetentionPolicy;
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
    rec.transcript_json_path().exists()
}

fn parse_datetime_in_tz(started_at: &str, tz: &glib::TimeZone) -> Option<glib::DateTime> {
    let utc_tz = glib::TimeZone::utc();
    let dt = glib::DateTime::from_iso8601(started_at, Some(&utc_tz)).ok()?;
    dt.to_timezone(tz).ok()
}

pub fn record_date_group_in_tz(started_at: &str, tz: &glib::TimeZone) -> String {
    if let Some(dt) = parse_datetime_in_tz(started_at, tz)
        && let Ok(formatted) = dt.format("%d %b %Y")
    {
        return formatted.to_string();
    }
    started_at
        .split('T')
        .next()
        .filter(|d| !d.is_empty())
        .unwrap_or("Unknown Date")
        .to_string()
}

pub fn record_time_only_in_tz(started_at: &str, tz: &glib::TimeZone) -> String {
    if let Some(dt) = parse_datetime_in_tz(started_at, tz)
        && let Ok(formatted) = dt.format("%I:%M %p")
    {
        return formatted.to_string();
    }
    started_at
        .split_once('T')
        .map(|(_, t)| t.trim_end_matches('Z'))
        .filter(|t| !t.is_empty())
        .unwrap_or(started_at)
        .to_string()
}

pub fn format_recording_duration(duration_seconds: f64) -> String {
    if !duration_seconds.is_finite() || duration_seconds <= 0.0 {
        return "00:00".to_string();
    }
    let total_secs = duration_seconds.round() as u64;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

pub fn record_date_group(started_at: &str) -> String {
    record_date_group_in_tz(started_at, &glib::TimeZone::local())
}

pub fn record_time_only(started_at: &str) -> String {
    record_time_only_in_tz(started_at, &glib::TimeZone::local())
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
    win.add_css_class("mom-glass-window");
    if !is_dark {
        win.add_css_class("mom-light");
    }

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
    load_more_btn.add_css_class("mom-btn-secondary");
    load_more_btn.set_halign(Align::Center);

    let on_refresh: Rc<dyn Fn()> = Rc::new({
        let refresh_btn = refresh_btn.clone();
        move || refresh_btn.emit_clicked()
    });

    let rebuild_list = {
        let state = Rc::clone(&state);
        let list_box = list_box.clone();
        let search_entry = search_entry.clone();
        let filter_dropdown = filter_dropdown.clone();
        let service = Rc::clone(&service);
        let win_ref = win.clone();
        let load_more_btn = load_more_btn.clone();
        let on_refresh = Rc::clone(&on_refresh);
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
            let mut current_date: Option<String> = None;
            for rec in matches {
                let date = record_date_group(&rec.started_at);
                if current_date.as_deref() != Some(date.as_str()) {
                    let date_lbl = Label::new(Some(&date));
                    date_lbl.set_halign(Align::Start);
                    date_lbl.add_css_class("mom-history-date");
                    list_box.append(&date_lbl);
                    current_date = Some(date);
                }
                list_box.append(&build_history_row(
                    rec,
                    &service,
                    &win_ref,
                    is_dark,
                    &on_refresh,
                ));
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
    close_btn.add_css_class("mom-btn-secondary");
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
    on_refresh: &Rc<dyn Fn()>,
) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 10);
    row.add_css_class("mom-history-row");

    let time_lbl = Label::new(Some(&record_time_only(&rec.started_at)));
    time_lbl.set_halign(Align::Start);
    time_lbl.set_valign(Align::Center);
    time_lbl.set_xalign(0.0);
    time_lbl.add_css_class("mom-history-time");
    row.append(&time_lbl);

    let info = GtkBox::new(Orientation::Vertical, 4);
    info.set_hexpand(true);

    let header_row = GtkBox::new(Orientation::Horizontal, 8);
    let title = Label::new(Some(&rec.title));
    title.set_halign(Align::Start);
    header_row.append(&title);

    match rec.status {
        RecordingStatus::Completed => {
            let check_icon = icons::action_sized("check", 14, icons::COLOR_SAVED);
            check_icon.set_tooltip_text(Some("Completed"));
            header_row.append(&check_icon);
        }
        RecordingStatus::Interrupted => {
            let warn_icon = icons::action_sized("alert-triangle", 14, icons::COLOR_WARNING);
            warn_icon.set_tooltip_text(Some("Interrupted"));
            header_row.append(&warn_icon);
        }
        _ => {
            let pill = Label::new(Some(status_display_label(rec.status)));
            pill.add_css_class("mom-pill");
            match rec.status {
                RecordingStatus::Recovered => pill.add_css_class("mom-pill-recovered"),
                RecordingStatus::TranscriptionFailed
                | RecordingStatus::ExportFailed
                | RecordingStatus::Failed => pill.add_css_class("mom-pill-failed"),
                RecordingStatus::Completed
                | RecordingStatus::Interrupted
                | RecordingStatus::Recording
                | RecordingStatus::Transcribing => {}
            }
            header_row.append(&pill);
        }
    }
    info.append(&header_row);

    let retention_txt = if rec.status == RecordingStatus::Completed {
        if !rec.retention_applied {
            "retention pending"
        } else {
            match rec.retention_policy {
                RetentionPolicy::KeepAll => "kept all audio tracks and transcript",
                RetentionPolicy::KeepMixedAndTranscript => "kept mixed audio and transcript",
                RetentionPolicy::KeepTranscriptOnly => "kept transcript only",
                RetentionPolicy::KeepAudioOnly => "kept audio only",
            }
        }
    } else {
        "audio preserved"
    };
    let detail = rec
        .error_message
        .as_deref()
        .map(|e| format!(" • {e}"))
        .unwrap_or_default();
    let status_txt = format!("{retention_txt}{detail}");
    let sub = Label::new(Some(&status_txt));
    sub.set_halign(Align::Start);
    sub.set_wrap(true);
    sub.add_css_class("dim-label");
    info.append(&sub);

    if rec.output_dir.exists() {
        info.set_tooltip_text(Some("Click to open recording folder"));
        info.set_cursor_from_name(Some("pointer"));
        let click = GestureClick::new();
        let dir_path = rec.output_dir.clone();
        click.connect_released(move |_, _, _, _| open_path_with_system(&dir_path));
        info.add_controller(click);
    }

    row.append(&info);

    let duration_lbl = Label::new(Some(&format_recording_duration(rec.duration_seconds)));
    duration_lbl.set_valign(Align::Center);
    duration_lbl.add_css_class("mom-history-duration");
    duration_lbl.set_tooltip_text(Some("Total recording duration"));
    row.append(&duration_lbl);

    if rec.status == RecordingStatus::ExportFailed && has_usable_transcript(rec) {
        let export_btn = Button::with_label("Retry Export");
        export_btn.add_css_class("mom-btn-secondary");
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
    ) && rec.mixed_wav_path().exists()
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

    let delete_btn = icons::icon_button("trash-2", "Delete recording and files", is_dark);
    delete_btn.set_child(Some(&icons::action_sized(
        "trash-2",
        16,
        icons::COLOR_ON_ACCENT,
    )));
    delete_btn.add_css_class("mom-btn-danger");
    {
        let svc_ref = Rc::clone(service);
        let rec_clone = rec.clone();
        let on_refresh = Rc::clone(on_refresh);
        delete_btn.connect_clicked(move |_| {
            if let Err(err) = svc_ref.borrow_mut().delete_history_record(&rec_clone) {
                eprintln!("history delete failed: {err}");
            } else {
                on_refresh();
            }
        });
    }
    row.append(&delete_btn);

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
            output_dir: PathBuf::from("/tmp"),
            retention_policy: RetentionPolicy::KeepAll,
            retention_applied: false,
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
        let utc = glib::TimeZone::utc();
        assert_eq!(
            record_date_group_in_tz("2026-12-23T14:29:23Z", &utc),
            "23 Dec 2026"
        );
        assert_eq!(
            record_time_only_in_tz("2026-12-23T14:29:23Z", &utc),
            "02:29 PM"
        );

        let ist = glib::TimeZone::from_offset(5 * 3600 + 30 * 60);
        assert_eq!(
            record_date_group_in_tz("2026-12-23T18:55:16Z", &ist),
            "24 Dec 2026"
        );
        assert_eq!(
            record_time_only_in_tz("2026-12-23T18:55:16Z", &ist),
            "12:25 AM"
        );

        assert_eq!(format_recording_duration(0.0), "00:00");
        assert_eq!(format_recording_duration(65.0), "01:05");
        assert_eq!(format_recording_duration(3665.0), "1:01:05");
    }
}
