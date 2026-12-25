//! Preferences kept between runs, in settings.json inside the app's config folder.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownDevice {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Last device used; the app connects to it without searching
    pub last_device: Option<KnownDevice>,
    pub auto_connect: bool,
    pub low_battery_alert: bool,
    /// Closing the window keeps the app in the tray
    pub run_in_background: bool,
    /// Global shortcut that cycles the noise modes, such as "Ctrl+Shift+F9"
    pub shortcut: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            last_device: None,
            auto_connect: true,
            low_battery_alert: true,
            run_in_background: false,
            shortcut: None,
        }
    }
}

#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    pub current: Settings,
}

impl Store {
    /// A missing or damaged file means defaults.
    pub fn load(path: PathBuf) -> Self {
        let current = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self { path: Some(path), current }
    }

    pub fn update(&mut self, settings: Settings) -> std::io::Result<()> {
        if self.current == settings {
            return Ok(());
        }
        if let Some(path) = &self.path {
            write(path, &settings)?;
        }
        self.current = settings;
        Ok(())
    }
}

/// Written aside and renamed, so a crash cannot leave half a file.
fn write(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(settings)?)?;
    std::fs::rename(temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_restart_and_damaged_file() {
        let dir = std::env::temp_dir().join(format!("shc-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut store = Store::load(path.clone());
        assert_eq!(store.current, Settings::default());

        let device = KnownDevice { name: "WF-1000XM3".into(), address: "00:11:22:33:44:55".into() };
        let changed = Settings { last_device: Some(device), auto_connect: false, ..Default::default() };
        store.update(changed.clone()).unwrap();
        assert_eq!(Store::load(path.clone()).current, changed);

        std::fs::write(&path, b"{\"auto_connect\": fal").unwrap();
        assert_eq!(Store::load(path).current, Settings::default());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
