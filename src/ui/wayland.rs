use std::env;
use std::process::Command;

const RULE_GROUP: &str = "mom-always-on-top";
const TOOLBAR_TITLE: &str = "Mom — WhisperBar";

fn is_kde_wayland() -> bool {
    let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let wayland = env::var("WAYLAND_DISPLAY").unwrap_or_default();
    desktop.to_uppercase().contains("KDE") && !wayland.is_empty()
}

/// Applies or disables a KWin window rule so the toolbar stays above other windows on KDE Wayland.
///
/// Standard Wayland xdg-shell does not expose an always-on-top protocol to GTK4 clients, so on
/// KDE Plasma Wayland we configure a targeted KWin rule matching the toolbar title and reload KWin.
pub fn apply_always_on_top(enabled: bool) {
    if !is_kde_wayland() {
        return;
    }

    let existing = Command::new("kreadconfig6")
        .args([
            "--file",
            "kwinrulesrc",
            "--group",
            "General",
            "--key",
            "rules",
        ])
        .output();

    let mut rules: Vec<String> = match existing {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .trim()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    };

    if enabled {
        if !rules.iter().any(|r| r == RULE_GROUP) {
            rules.push(RULE_GROUP.to_string());
        }
        let joined = rules.join(",");
        let count = rules.len().to_string();

        let _ = Command::new("kwriteconfig6")
            .args([
                "--file",
                "kwinrulesrc",
                "--group",
                "General",
                "--key",
                "rules",
                &joined,
            ])
            .status();
        let _ = Command::new("kwriteconfig6")
            .args([
                "--file",
                "kwinrulesrc",
                "--group",
                "General",
                "--key",
                "count",
                &count,
            ])
            .status();

        let entries = [
            ("Description", "Mom WhisperBar Always On Top"),
            ("title", TOOLBAR_TITLE),
            ("titlematch", "1"),
            ("types", "1"),
            ("above", "true"),
            ("aboverule", "2"),
        ];
        for (key, val) in entries {
            let _ = Command::new("kwriteconfig6")
                .args([
                    "--file",
                    "kwinrulesrc",
                    "--group",
                    RULE_GROUP,
                    "--key",
                    key,
                    val,
                ])
                .status();
        }
    } else if rules.iter().any(|r| r == RULE_GROUP) {
        let _ = Command::new("kwriteconfig6")
            .args([
                "--file",
                "kwinrulesrc",
                "--group",
                RULE_GROUP,
                "--key",
                "above",
                "false",
            ])
            .status();
        let _ = Command::new("kwriteconfig6")
            .args([
                "--file",
                "kwinrulesrc",
                "--group",
                RULE_GROUP,
                "--key",
                "aboverule",
                "0",
            ])
            .status();
    }

    let _ = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.kde.KWin",
            "--object-path",
            "/KWin",
            "--method",
            "org.kde.KWin.reconfigure",
        ])
        .output();
}
