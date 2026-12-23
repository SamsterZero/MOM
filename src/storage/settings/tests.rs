use super::*;

#[test]
fn round_trip_save_and_load() {
    let dir = env::temp_dir().join("mom_settings_roundtrip");
    let _ = fs::remove_dir_all(&dir);
    let path = dir.join("settings.toml");

    let mut settings = AppSettings {
        mic_device: Some("alsa_input.usb".to_string()),
        system_audio_enabled: false,
        language: "hi".to_string(),
        theme: ThemePreference::Dark,
        retention_policy: RetentionPolicy::KeepMixedAndTranscript,
        always_on_top: false,
        ..Default::default()
    };
    settings.export_formats.srt = true;

    settings.save(&path).expect("save should succeed");
    let report = AppSettings::load_or_default(&path);

    assert!(report.warnings.is_empty());
    assert_eq!(report.settings, settings);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_toml_recovers_to_defaults() {
    let dir = env::temp_dir().join("mom_settings_corrupt");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.toml");

    fs::write(&path, "not = [valid toml").unwrap();
    let report = AppSettings::load_or_default(&path);

    assert_eq!(report.settings, AppSettings::default());
    assert_eq!(report.warnings.len(), 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn invalid_fields_are_recovered() {
    let mut settings = AppSettings {
        filename_template: "   ".to_string(),
        whisper_model: "".to_string(),
        export_formats: ExportFormats {
            json: false,
            markdown: false,
            txt: false,
            srt: false,
        },
        ..Default::default()
    };

    let warnings = settings.validate_and_recover();
    assert_eq!(warnings.len(), 3);
    assert_eq!(settings.filename_template, "{date}_{time}_{id}");
    assert_eq!(settings.whisper_model, "base");
    assert!(settings.export_formats.json);
}
