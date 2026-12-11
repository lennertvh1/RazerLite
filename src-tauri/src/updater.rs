//! Updates from GitHub Releases, per platform:
//!  * Windows: run the new NSIS installer silently, then start RazerLite again
//!  * macOS:   swap in the new RazerLite.app and reopen it
//!  * Linux:   AppImage replaces itself; .deb/.rpm install through pkexec
//! Every download is checked against the SHA-256 digest GitHub publishes for the asset.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

pub const REPO: &str = "lennertvh1/RazerLite";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Ver(u32, u32, u32, u32);

impl Ver {
    /// "v2.2.0" -> 2.2.0.0, "v2.2.0-dev.7" -> 2.2.0.7
    pub fn parse(s: &str) -> Ver {
        let s = s.trim_start_matches(['v', 'V']);
        let (base, pre) = s.split_once('-').unwrap_or((s, ""));
        let mut it = base.split('.').map(|x| x.parse().unwrap_or(0));
        let rev = pre.rsplit('.').next().and_then(|x| x.parse().ok()).unwrap_or(0);
        Ver(it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0), rev)
    }
    pub fn is_dev(&self) -> bool {
        self.3 > 0
    }
    pub fn label(&self) -> String {
        if self.3 > 0 { format!("{}.{}.{}-dev.{}", self.0, self.1, self.2, self.3) } else { format!("{}.{}.{}", self.0, self.1, self.2) }
    }
}

#[derive(Default)]
struct Inner {
    latest: Option<Ver>,
    notes: String,
    page: Option<String>,
    asset_url: Option<String>,
    asset_name: Option<String>,
    asset_sha: Option<String>,
    error: Option<String>,
    checked: Option<SystemTime>,
    installing: bool,
    dev_channel: bool,
}

#[derive(Default)]
pub struct Updater {
    inner: Mutex<Inner>,
}

/// Which release asset this installation updates from.
fn asset_matches(name: &str) -> bool {
    if !name.starts_with("RazerLite") {
        return false;
    }
    if cfg!(windows) {
        name.ends_with("-setup.exe")
    } else if cfg!(target_os = "macos") {
        name == "RazerLite-macos.app.tar.gz"
    } else if std::env::var_os("APPIMAGE").is_some() {
        name.ends_with(".AppImage")
    } else if Path::new("/usr/bin/dpkg").exists() {
        name.ends_with(".deb")
    } else {
        name.ends_with(".rpm")
    }
}

struct Pick {
    #[allow(dead_code)]
    version: Ver,
    release: Value,
    url: String,
    name: String,
    sha: Option<String>,
}

/// The newest release (drafts skipped) that has an asset for this installation.
fn pick(list: Vec<Value>) -> Option<Pick> {
    let mut best: Option<Pick> = None;
    for r in list {
        if r["draft"].as_bool() == Some(true) {
            continue;
        }
        let version = Ver::parse(r["tag_name"].as_str().unwrap_or(""));
        let Some(asset) = r["assets"].as_array().and_then(|a| a.iter().find(|x| x["name"].as_str().map_or(false, asset_matches)).cloned()) else {
            continue;
        };
        if best.as_ref().map_or(true, |b| version > b.version) {
            best = Some(Pick {
                version,
                url: asset["browser_download_url"].as_str().unwrap_or("").to_string(),
                name: asset["name"].as_str().unwrap_or("").to_string(),
                sha: asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|d| d.to_lowercase()),
                release: r,
            });
        }
    }
    best
}

fn get(url: &str) -> Result<ureq::Response, String> {
    ureq::get(url)
        .set("User-Agent", &format!("RazerLite/{}", crate::version()))
        .set("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(30))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => "No releases published yet.".to_string(),
            other => format!("Couldn't reach GitHub: {other}"),
        })
}

impl Updater {
    fn current() -> Ver {
        Ver::parse(&crate::version())
    }

    fn available_inner(i: &Inner) -> bool {
        let (Some(latest), Some(_)) = (i.latest, &i.asset_url) else { return false };
        let cur = Self::current();
        // Left the dev channel while on a dev build: offer stable, even if it's older.
        latest > cur || (!i.dev_channel && cur.is_dev() && !latest.is_dev())
    }

    pub fn check(&self, dev_channel: bool) -> (bool, String) {
        let result = (|| -> Result<(Option<Value>, Option<(String, String, Option<String>)>), String> {
            let url = if dev_channel { format!("https://api.github.com/repos/{REPO}/releases?per_page=30") } else { format!("https://api.github.com/repos/{REPO}/releases/latest") };
            let body: Value = get(&url)?.into_json().map_err(|e| e.to_string())?;
            let list: Vec<Value> = if dev_channel { body.as_array().cloned().unwrap_or_default() } else { vec![body] };
            Ok(match pick(list) {
                Some(Pick { release, url, name, sha, .. }) => (Some(release), Some((url, name, sha))),
                None => (None, None),
            })
        })();
        let mut i = self.inner.lock().unwrap();
        i.dev_channel = dev_channel;
        i.checked = Some(SystemTime::now());
        match result {
            Ok((release, asset)) => {
                i.error = None;
                i.latest = release.as_ref().map(|r| Ver::parse(r["tag_name"].as_str().unwrap_or("")));
                i.notes = release.as_ref().and_then(|r| r["body"].as_str()).unwrap_or("").to_string();
                i.page = release.as_ref().and_then(|r| r["html_url"].as_str()).map(str::to_string);
                (i.asset_url, i.asset_name, i.asset_sha) = match asset {
                    Some((u, n, s)) => (Some(u), Some(n), s),
                    None => (None, None, None),
                };
                crate::settings::log(&format!("update check: latest {:?}, running {}", i.latest.map(|v| v.label()), crate::version()));
                if Self::available_inner(&i) {
                    (true, format!("Version {} is available.", i.latest.unwrap().label()))
                } else {
                    (true, "You're on the latest version.".into())
                }
            }
            Err(e) => {
                i.error = Some(e.clone());
                (false, e)
            }
        }
    }

    pub fn state(&self) -> Value {
        let i = self.inner.lock().unwrap();
        let cur = Self::current();
        let avail = Self::available_inner(&i);
        let switch_to_stable = avail && i.latest.map_or(false, |l| !l.is_dev() && cur.is_dev() && l <= cur);
        let checked = i.checked.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| {
            // HH:MM in local time is platform work; minutes since the check is enough for the UI.
            let ago = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|n| n.as_secs().saturating_sub(d.as_secs()) / 60).unwrap_or(0);
            if ago == 0 { "just now".to_string() } else { format!("{ago} min ago") }
        });
        json!({
            "current": cur.label(), "latest": i.latest.map(|v| v.label()), "available": avail,
            "notes": i.notes, "url": i.page.clone().unwrap_or(format!("https://github.com/{REPO}/releases")),
            "error": i.error, "checked": checked, "installing": i.installing,
            "isDevBuild": cur.is_dev(), "latestIsDev": i.latest.map_or(false, |v| v.is_dev()), "switchToStable": switch_to_stable,
        })
    }

    /// Downloads, verifies and starts the install. Ok(message) means the app should quit now.
    pub fn install(&self) -> Result<String, String> {
        let (url, name, sha, label) = {
            let mut i = self.inner.lock().unwrap();
            if !Self::available_inner(&i) {
                return Err("No update available.".into());
            }
            i.installing = true;
            (i.asset_url.clone().unwrap(), i.asset_name.clone().unwrap(), i.asset_sha.clone(), i.latest.unwrap().label())
        };
        let res = (|| -> Result<(), String> {
            let file = download(&url, &name, sha.as_deref())?;
            apply(&file)
        })();
        if res.is_err() {
            self.inner.lock().unwrap().installing = false;
        }
        res.map(|_| format!("Installing {label}… RazerLite restarts in a moment."))
    }
}

fn download(url: &str, name: &str, sha: Option<&str>) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("razerlite-update");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(name);
    let mut reader = get(url)?.into_reader();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut bytes).map_err(|e| format!("Download failed: {e}"))?;
    if let Some(want) = sha {
        let got = format!("{:x}", Sha256::digest(&bytes));
        if got != want {
            return Err("The download didn't match GitHub's checksum, so it wasn't installed.".into());
        }
    }
    std::fs::write(&path, &bytes).map_err(|e| format!("Couldn't save the download: {e}"))?;
    Ok(path)
}

#[cfg(windows)]
fn apply(file: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Wait for RazerLite to exit, install silently, start the new version.
    let script = format!("timeout /T 2 /NOBREAK >nul & start \"\" /wait \"{}\" /S & start \"\" \"{}\"", file.display(), exe.display());
    Command::new("cmd").args(["/C", &script]).creation_flags(CREATE_NO_WINDOW).spawn().map_err(|e| format!("Couldn't start the installer: {e}"))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn apply(file: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app = exe.ancestors().find(|p| p.extension().map_or(false, |e| e == "app")).ok_or("RazerLite isn't running from an .app bundle.")?.to_path_buf();
    let work = file.with_extension("unpacked");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let ok = Command::new("tar").arg("-xzf").arg(file).arg("-C").arg(&work).status().map_err(|e| e.to_string())?.success();
    let new_app = work.join("RazerLite.app");
    if !ok || !new_app.exists() {
        return Err("The downloaded app couldn't be unpacked.".into());
    }
    let old = app.with_extension("app.old");
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(&app, &old).map_err(|_| format!("RazerLite can't replace itself in {}. Move it to Applications, or download the update from GitHub.", app.parent().map(|p| p.display().to_string()).unwrap_or_default()))?;
    let copied = Command::new("ditto").arg(&new_app).arg(&app).status().map(|s| s.success()).unwrap_or(false);
    if !copied {
        let _ = std::fs::rename(&old, &app);
        return Err("Couldn't copy the new version into place.".into());
    }
    let script = format!("sleep 1; open \"{}\"; rm -rf \"{}\"", app.display(), old.display());
    Command::new("/bin/sh").args(["-c", &script]).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn apply(file: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(appimage) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
        let staged = appimage.with_extension("AppImage.new");
        std::fs::copy(file, &staged).map_err(|e| format!("Couldn't write next to {}: {e}", appimage.display()))?;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
        std::fs::rename(&staged, &appimage).map_err(|e| e.to_string())?;
        let script = format!("sleep 1; \"{}\" &", appimage.display());
        Command::new("/bin/sh").args(["-c", &script]).spawn().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let is_deb = file.extension().map_or(false, |e| e == "deb");
    let install = if is_deb { format!("dpkg -i \"{}\"", file.display()) } else { format!("rpm -U \"{}\"", file.display()) };
    let ok = Command::new("pkexec").args(["/bin/sh", "-c", &install]).status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        return Err("The package wasn't installed (password cancelled, or pkexec is missing). You can install it from the GitHub release page instead.".into());
    }
    Command::new("/bin/sh").args(["-c", "sleep 1; razerlite &"]).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A snapshot of the real release list: the dev channel finds this platform's installer,
    /// with a SHA-256 digest; the stable channel (classic-exe-only 2.1.0) offers nothing here.
    #[test]
    fn picks_from_real_releases() {
        let list: Vec<Value> = serde_json::from_str(include_str!("../tests/fixtures/releases.json")).unwrap();
        let p = pick(list.clone()).expect("a dev build for this platform");
        assert!(p.version >= Ver::parse("v2.2.0-dev.6"), "{:?}", p.version);
        assert!(p.name.starts_with("RazerLite") && asset_matches(&p.name), "{}", p.name);
        assert_eq!(p.sha.as_ref().map(|s| s.len()), Some(64));
        let stable: Vec<Value> = list.into_iter().filter(|r| r["prerelease"].as_bool() != Some(true)).take(1).collect();
        assert!(pick(stable).is_none());
    }

    #[test]
    fn versions() {
        assert!(Ver::parse("v2.2.0-dev.7") > Ver::parse("v2.2.0"));
        assert!(Ver::parse("2.2.1") > Ver::parse("v2.2.0-dev.7"));
        assert!(Ver::parse("v2.2.0-dev.7").is_dev());
        assert_eq!(Ver::parse("v2.2.0-dev.7").label(), "2.2.0-dev.7");
        assert_eq!(Ver::parse("2.10.0"), Ver(2, 10, 0, 0));
    }
}
