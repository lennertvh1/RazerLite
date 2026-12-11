//! key=value settings in <config dir>/RazerLite/settings.ini, the same file the Windows
//! C# version used (%APPDATA%\RazerLite on Windows), so settings carry over.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

pub fn dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("RazerLite")
}

#[derive(Default)]
pub struct Settings {
    values: BTreeMap<String, String>,
}

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings::default();
        if let Ok(text) = fs::read_to_string(dir().join("settings.ini")) {
            for line in text.lines() {
                if line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    s.values.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
        s
    }

    pub fn save(&self) {
        let _ = fs::create_dir_all(dir());
        let mut out = String::from("# RazerLite settings\n");
        for (k, v) in &self.values {
            out.push_str(&format!("{k}={v}\n"));
        }
        let _ = fs::write(dir().join("settings.ini"), out);
    }

    pub fn get(&self, k: &str, default: &str) -> String {
        self.values.get(k).cloned().unwrap_or_else(|| default.to_string())
    }
    pub fn get_int(&self, k: &str, default: i64) -> i64 {
        self.values.get(k).and_then(|v| v.parse().ok()).unwrap_or(default)
    }
    pub fn get_bool(&self, k: &str, default: bool) -> bool {
        match self.values.get(k).map(String::as_str) {
            Some("1") => true,
            Some("0") => false,
            _ => default,
        }
    }
    pub fn set(&mut self, k: &str, v: impl ToString) {
        self.values.insert(k.to_string(), v.to_string());
    }
    pub fn set_bool(&mut self, k: &str, v: bool) {
        self.set(k, if v { "1" } else { "0" });
    }
}

pub fn log(msg: &str) {
    use std::io::Write;
    let _ = fs::create_dir_all(dir());
    let path = dir().join("log.txt");
    if fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
        let _ = fs::remove_file(&path);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "{now} {msg}");
    }
}
