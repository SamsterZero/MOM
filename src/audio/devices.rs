use std::fmt;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSourceDevice {
    pub id: String,
    pub name: String,
    pub is_monitor: bool,
}

#[derive(Debug)]
pub enum DeviceDiscoveryError {
    CommandFailed(String),
}

impl fmt::Display for DeviceDiscoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CommandFailed(msg) => write!(f, "audio device discovery failed: {msg}"),
        }
    }
}

impl std::error::Error for DeviceDiscoveryError {}

/// Lists audio sources via `pactl list short sources` (backed by `pipewire-pulse`).
pub fn list_sources() -> Result<Vec<AudioSourceDevice>, DeviceDiscoveryError> {
    let output = Command::new("pactl")
        .args(["list", "short", "sources"])
        .output()
        .map_err(|e| DeviceDiscoveryError::CommandFailed(format!("failed to run pactl: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(DeviceDiscoveryError::CommandFailed(
            stderr.trim().to_string(),
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let devices = stdout
        .lines()
        .filter_map(|line| {
            let mut cols = line.split('\t');
            let id = cols.next()?.trim().to_string();
            let name = cols.next()?.trim().to_string();
            let is_monitor = name.ends_with(".monitor");
            Some(AudioSourceDevice {
                id,
                name,
                is_monitor,
            })
        })
        .collect();

    Ok(devices)
}

/// Returns the Pulse/PipeWire-Pulse `.monitor` source for the current default output sink.
pub fn default_monitor_source() -> Option<String> {
    if let Ok(output) = Command::new("pactl").arg("get-default-sink").output()
        && output.status.success()
    {
        let sink = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !sink.is_empty() {
            return Some(format!("{sink}.monitor"));
        }
    }

    list_sources()
        .ok()?
        .into_iter()
        .find(|d| d.is_monitor)
        .map(|d| d.name)
}
