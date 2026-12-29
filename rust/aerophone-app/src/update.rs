//! Updates for the macOS and Windows releases, from the public repo's GitHub
//! Releases.
//!
//! - Check: `releases/latest` from the GitHub API, at most once a day (and on
//!   request). A newer version is offered, never installed unasked.
//! - Install: download the release's `.dmg` (macOS) or `-windows-x64.zip`
//!   (Windows), check its size and the SHA-256 GitHub lists for it, then:
//!   - macOS: mount the DMG, copy the app next to the running one, check its
//!     signature and that the Developer ID team is the running app's, swap
//!     the bundles, relaunch once this process has quit.
//!   - Windows: take `AerophoneEditor.exe` out of the zip, rename the running
//!     exe to `….old` (Windows allows that), put the new one in its place,
//!     start it (it waits for this process to end, then deletes the `.old`).
//! - Where that can't work (a development build, an unsigned or ad-hoc
//!   signed app, macOS running the app from the DMG or a read-only place),
//!   the release page is offered instead.
//!
//! The release assets must keep their names: `AerophoneEditor-<v>.dmg` and
//! `AerophoneEditor-<v>-windows-x64.zip`, with `AerophoneEditor.exe` inside.
//! Dev aids: `AE30_UPDATE_VERSION=1.0.0` pretends to be that version;
//! `AE30_NO_UPDATE=1` turns off the automatic check.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Whether this build can update itself (the desktop releases).
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

pub const RELEASES_PAGE: &str = "https://github.com/ericdano/AerophoneEditor/releases/latest";
#[cfg(any(target_os = "macos", windows))]
const LATEST_API: &str = "https://api.github.com/repos/ericdano/AerophoneEditor/releases/latest";

/// How long after a check the next automatic one is due.
const CHECK_EVERY: Duration = Duration::from_secs(20 * 3600);

/// The running version (or `AE30_UPDATE_VERSION`, to test updating).
pub fn current_version() -> String {
    std::env::var("AE30_UPDATE_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into())
}

/// `1.2.10` → [1, 2, 10]; a leading `v` and anything after `-`/`+` ignored.
pub fn parse_version(v: &str) -> Option<Vec<u64>> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let v = v.split(['-', '+']).next()?;
    v.split('.').map(|n| n.parse().ok()).collect()
}

/// Whether `latest` is a later version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Lowercase hex, from GitHub's `digest` ("sha256:…").
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// Without the `v`: "1.2.0".
    pub version: String,
    pub notes: String,
    pub page: String,
    /// This platform's download, if the release has one.
    pub asset: Option<Asset>,
    /// Why it can't be installed from here (then: download it by hand).
    pub blocker: Option<String>,
}

/// Whether an asset name is this platform's download.
pub fn asset_matches(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if cfg!(windows) {
        n.ends_with("-windows-x64.zip")
    } else if cfg!(target_os = "macos") {
        n.ends_with(".dmg")
    } else {
        false
    }
}

/// A `releases/latest` answer from the GitHub API.
#[cfg(any(target_os = "macos", windows))]
pub fn parse_release(json: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| crate::tr!("unexpected answer from GitHub: {e}", e))?;
    let tag = v["tag_name"]
        .as_str()
        .ok_or(crate::i18n::tr("the release has no version"))?;
    let asset = v["assets"].as_array().and_then(|list| {
        list.iter()
            .find(|a| a["name"].as_str().is_some_and(asset_matches))
            .map(|a| Asset {
                name: a["name"].as_str().unwrap_or_default().into(),
                url: a["browser_download_url"]
                    .as_str()
                    .unwrap_or_default()
                    .into(),
                size: a["size"].as_u64().unwrap_or(0),
                sha256: a["digest"]
                    .as_str()
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(str::to_ascii_lowercase),
            })
    });
    Ok(Release {
        version: tag.trim_start_matches(['v', 'V']).into(),
        notes: v["body"].as_str().unwrap_or_default().replace('\r', ""),
        page: v["html_url"].as_str().unwrap_or(RELEASES_PAGE).into(),
        asset,
        blocker: None,
    })
}

/// Release notes as lines to show: (heading?, text). Markdown marks are
/// dropped, and the "Installing" section (about installing by hand) left out.
pub fn note_lines(notes: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut skipping = false;
    for line in notes.lines() {
        let t = line.trim();
        let heading = t.starts_with('#');
        let text = t.trim_start_matches('#').trim();
        if heading {
            skipping = text.eq_ignore_ascii_case("installing");
            // The release's own title repeats the version shown above it.
            if skipping || t.starts_with("# ") || t.starts_with("## ") {
                continue;
            }
        }
        if skipping
            || (text.is_empty()
                && out
                    .last()
                    .is_none_or(|(_, l): &(bool, String)| l.is_empty()))
        {
            continue;
        }
        let text = text.replace("**", "").replace('`', "");
        let text = match text.strip_prefix("- ").or_else(|| text.strip_prefix("* ")) {
            Some(rest) => format!("•  {rest}"),
            None => text,
        };
        out.push((heading, text));
    }
    while out.last().is_some_and(|(_, l)| l.is_empty()) {
        out.pop();
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    /// A check found nothing newer.
    UpToDate,
    Available(Release),
    Downloading {
        release: Release,
        done: u64,
        total: u64,
    },
    Installing(Release),
    /// Installed; the app should quit now (the new one starts after it).
    Relaunch,
    Failed {
        release: Option<Release>,
        message: String,
    },
}

impl State {
    /// The release on offer, if any.
    pub fn release(&self) -> Option<&Release> {
        match self {
            State::Available(r) | State::Downloading { release: r, .. } | State::Installing(r) => {
                Some(r)
            }
            State::Failed { release, .. } => release.as_ref(),
            _ => None,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(
            self,
            State::Checking | State::Downloading { .. } | State::Installing(_) | State::Relaunch
        )
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Updater {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    /// The version the user chose to skip (not offered by automatic checks).
    skipped: Option<String>,
    last_check: Option<SystemTime>,
}

impl Default for Updater {
    fn default() -> Self {
        Self::new()
    }
}

fn memo_path() -> Option<std::path::PathBuf> {
    Some(crate::paths::dirs()?.cache_dir().join("update.txt"))
}

impl Updater {
    pub fn new() -> Self {
        let mut u = Updater {
            state: Arc::new(Mutex::new(State::Idle)),
            cancel: Arc::new(AtomicBool::new(false)),
            skipped: None,
            last_check: None,
        };
        let text = memo_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("checked", v)) => {
                    u.last_check = v
                        .trim()
                        .parse()
                        .ok()
                        .map(|s| UNIX_EPOCH + Duration::from_secs(s))
                }
                Some(("skip", v)) if !v.trim().is_empty() => u.skipped = Some(v.trim().into()),
                _ => {}
            }
        }
        u
    }

    fn save_memo(&self) {
        let Some(p) = memo_path() else { return };
        let secs = self
            .last_check
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let mut text = format!("checked={secs}\n");
        if let Some(s) = &self.skipped {
            text += &format!("skip={s}\n");
        }
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, text);
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    fn set(&self, s: State) {
        *self.state.lock().unwrap() = s;
    }

    /// Whether an automatic check is due (none in the last 20 hours).
    pub fn due(&self) -> bool {
        SUPPORTED
            && self.state().eq(&State::Idle)
            && self
                .last_check
                .and_then(|t| t.elapsed().ok())
                .is_none_or(|d| d >= CHECK_EVERY)
    }

    /// Look for a newer release in the background. An automatic check
    /// (`manual` false) stays quiet when there's nothing to offer, a skipped
    /// version included, or it fails.
    pub fn check(&mut self, manual: bool, wake: Wake) {
        if !SUPPORTED || self.state().busy() {
            return;
        }
        self.last_check = Some(SystemTime::now());
        self.save_memo();
        self.set(State::Checking);
        #[cfg(any(target_os = "macos", windows))]
        {
            let state = self.state.clone();
            let skipped = if manual { None } else { self.skipped.clone() };
            std::thread::spawn(move || {
                let result = imp::latest();
                let current = current_version();
                let next = match result {
                    Ok(r) if is_newer(&r.version, &current) => {
                        if skipped.as_deref() == Some(r.version.as_str()) {
                            State::Idle
                        } else {
                            State::Available(r)
                        }
                    }
                    Ok(_) if manual => State::UpToDate,
                    Err(message) if manual => State::Failed {
                        release: None,
                        message,
                    },
                    _ => State::Idle,
                };
                *state.lock().unwrap() = next;
                wake();
            });
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = (manual, wake);
    }

    /// Download and install the release on offer, in the background. Ends
    /// in `Relaunch` (quit now) or `Failed`.
    pub fn install(&mut self, wake: Wake) {
        let Some(release) = self.state().release().cloned() else {
            return;
        };
        if self.state().busy() || release.blocker.is_some() {
            return;
        }
        self.cancel.store(false, Ordering::Relaxed);
        self.set(State::Downloading {
            release: release.clone(),
            done: 0,
            total: release.asset.as_ref().map_or(0, |a| a.size),
        });
        #[cfg(any(target_os = "macos", windows))]
        {
            let state = self.state.clone();
            let cancel = self.cancel.clone();
            std::thread::spawn(move || {
                let progress = {
                    let state = state.clone();
                    let wake = wake.clone();
                    let release = release.clone();
                    move |done, total| {
                        *state.lock().unwrap() = State::Downloading {
                            release: release.clone(),
                            done,
                            total,
                        };
                        wake();
                    }
                };
                let result = imp::download(&release, &cancel, progress).and_then(|file| {
                    *state.lock().unwrap() = State::Installing(release.clone());
                    wake();
                    let installed = imp::install(&file);
                    let _ = std::fs::remove_file(&file);
                    imp::relaunch(&installed?)
                });
                *state.lock().unwrap() = match result {
                    Ok(()) => State::Relaunch,
                    Err(_) if cancel.load(Ordering::Relaxed) => State::Available(release),
                    Err(message) => State::Failed {
                        release: Some(release),
                        message,
                    },
                };
                wake();
            });
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = wake;
    }

    /// Stop a download (installing itself isn't interrupted).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Don't offer this version again (automatic checks).
    pub fn skip(&mut self, version: &str) {
        self.skipped = Some(version.into());
        self.save_memo();
        // Unlike `dismiss`, drop the offer too, so the status bar notice goes.
        if !self.state().busy() {
            self.set(State::Idle);
        }
    }

    /// Back to idle (closing the dialog), unless something is running.
    pub fn dismiss(&mut self) {
        let s = self.state();
        if !s.busy() && !matches!(s, State::Available(_)) {
            self.set(State::Idle);
        }
    }
}

/// Run first thing when the GUI starts: after an update, wait for the old
/// process to end (`AE30_WAIT_PID`), then clear what it left (Windows: the
/// renamed old exe).
pub fn after_launch() {
    let Some(pid) = std::env::var("AE30_WAIT_PID")
        .ok()
        .and_then(|p| p.parse::<u32>().ok())
    else {
        return;
    };
    std::env::remove_var("AE30_WAIT_PID");
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        // SAFETY: plain handle calls; a null handle (process gone) is skipped.
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                WaitForSingleObject(h, 15_000);
                CloseHandle(h);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            let old = imp::sibling(&exe, ".old");
            for _ in 0..20 {
                if !old.exists() || std::fs::remove_file(&old).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/// Command line: `update` shows what's offered; `update --install`
/// downloads and installs it over this copy without relaunching (testing).
pub fn cli(args: &[String]) -> Result<(), String> {
    #[cfg(any(target_os = "macos", windows))]
    {
        let current = current_version();
        let r = imp::latest()?;
        println!("this version:   {current}");
        println!("latest release: {} ({})", r.version, r.page);
        match &r.asset {
            Some(a) => println!(
                "download:       {} ({} bytes, sha256 {})",
                a.name,
                a.size,
                a.sha256.as_deref().unwrap_or("not listed")
            ),
            None => println!("download:       none for this platform"),
        }
        if let Some(b) = &r.blocker {
            println!("can't install:  {b}");
        }
        if !is_newer(&r.version, &current) {
            println!("Up to date.");
            return Ok(());
        }
        if args.iter().any(|a| a == "--install") {
            if let Some(b) = r.blocker {
                return Err(b);
            }
            let cancel = AtomicBool::new(false);
            let file = imp::download(&r, &cancel, |done, total| {
                eprint!("\rdownloading {done}/{total}");
            })?;
            eprintln!();
            let installed = imp::install(&file);
            let _ = std::fs::remove_file(&file);
            println!("installed {} at {}", r.version, installed?.display());
        } else {
            println!("Newer version available (install with: update --install).");
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = args;
        Err(crate::i18n::tr("updates are only for the macOS and Windows releases").into())
    }
}

/// One file out of a zip archive (stored or deflated), found by file name
/// (any folder, case ignored); size and CRC checked.
#[cfg(any(target_os = "macos", windows))]
pub fn zip_file(zip: &[u8], file_name: &str) -> Result<Vec<u8>, String> {
    let u16_at = |i: usize| {
        zip.get(i..i + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
    };
    let u32_at = |i: usize| {
        zip.get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let bad = || crate::i18n::tr("the download isn't a readable zip file").to_string();
    // The end-of-central-directory record is in the last 22 + 65535 bytes.
    let last = zip.len().checked_sub(22).ok_or_else(bad)?;
    let eocd = (last.saturating_sub(65_535)..=last)
        .rev()
        .find(|&i| u32_at(i) == Some(0x0605_4b50))
        .ok_or_else(bad)?;
    let count = u16_at(eocd + 10).ok_or_else(bad)?;
    let mut p = u32_at(eocd + 16).ok_or_else(bad)? as usize;
    for _ in 0..count {
        if u32_at(p) != Some(0x0201_4b50) {
            return Err(bad());
        }
        let field = |o| u16_at(p + o).ok_or_else(bad);
        let word = |o| u32_at(p + o).ok_or_else(bad);
        let (method, crc) = (field(10)?, word(16)?);
        let (packed, size) = (word(20)? as usize, word(24)? as usize);
        let (name_len, extra_len, comment_len) = (field(28)?, field(30)?, field(32)?);
        let local = word(42)? as usize;
        let name = zip.get(p + 46..p + 46 + name_len).ok_or_else(bad)?;
        p += 46 + name_len + extra_len + comment_len;
        let name = String::from_utf8_lossy(name);
        if !name
            .rsplit(['/', '\\'])
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case(file_name))
        {
            continue;
        }
        if u32_at(local) != Some(0x0403_4b50) {
            return Err(bad());
        }
        let start = local
            + 30
            + u16_at(local + 26).ok_or_else(bad)?
            + u16_at(local + 28).ok_or_else(bad)?;
        let data = zip.get(start..start + packed).ok_or_else(bad)?;
        let out = match method {
            0 => data.to_vec(),
            8 => {
                miniz_oxide::inflate::decompress_to_vec_with_limit(data, size).map_err(|_| bad())?
            }
            m => {
                return Err(crate::tr!(
                    "{file} is compressed in an unknown way ({method})",
                    file = file_name,
                    method = m
                ))
            }
        };
        if out.len() != size || crc32fast::hash(&out) != crc {
            return Err(crate::tr!(
                "{file} in the download is damaged",
                file = file_name
            ));
        }
        return Ok(out);
    }
    Err(crate::tr!("{file} isn't in the download", file = file_name))
}

#[cfg(any(target_os = "macos", windows))]
mod imp {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};

    fn agent() -> ureq::Agent {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(Duration::from_secs(15)))
            .user_agent(format!("AerophoneEditor/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    }

    fn net_error(e: ureq::Error) -> String {
        match e {
            ureq::Error::StatusCode(code) => crate::tr!("GitHub answered with error {code}", code),
            e => crate::tr!("couldn't reach GitHub ({e})", e),
        }
    }

    /// The latest release, with anything that keeps it from installing here.
    pub fn latest() -> Result<Release, String> {
        let json = agent()
            .get(LATEST_API)
            .header("Accept", "application/vnd.github+json")
            .config()
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .call()
            .map_err(net_error)?
            .body_mut()
            .read_to_string()
            .map_err(net_error)?;
        let mut r = parse_release(&json)?;
        r.blocker = match &r.asset {
            None => Some(crate::i18n::tr("This release has no download for this computer.").into()),
            Some(a) if cfg!(windows) && a.sha256.is_none() => {
                Some(crate::i18n::tr("GitHub doesn't list a checksum for this download.").into())
            }
            Some(_) => blocker(),
        };
        Ok(r)
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Fetch the release's download into the cache folder; size and SHA-256
    /// checked. `progress(done, total)` follows along.
    pub fn download(
        r: &Release,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<PathBuf, String> {
        let a = r
            .asset
            .as_ref()
            .ok_or(crate::i18n::tr("no download for this computer"))?;
        let dir = crate::paths::dirs()
            .ok_or(crate::i18n::tr("no cache folder"))?
            .cache_dir()
            .join("updates");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(&a.name);
        let mut resp = agent().get(&a.url).call().map_err(net_error)?;
        let total = resp.body().content_length().unwrap_or(a.size);
        if total > 300_000_000 || (a.size > 0 && total != a.size) {
            return Err(crate::i18n::tr("the download's size isn't the one GitHub lists").into());
        }
        let mut reader = resp.body_mut().as_reader();
        let mut file =
            std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut done = 0u64;
        let mut shown = std::time::Instant::now();
        let result = loop {
            if cancel.load(Ordering::Relaxed) {
                break Err(crate::i18n::tr("cancelled").to_string());
            }
            let n = match reader.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) => break Err(crate::tr!("the download stopped ({e})", e)),
            };
            hash.update(&buf[..n]);
            if let Err(e) = file.write_all(&buf[..n]) {
                break Err(crate::tr!("couldn't save the download ({e})", e));
            }
            done += n as u64;
            if done > total {
                break Err(crate::i18n::tr("the download is bigger than GitHub said").into());
            }
            if shown.elapsed() > Duration::from_millis(100) {
                shown = std::time::Instant::now();
                progress(done, total);
            }
        };
        drop(file);
        let result = result.and_then(|()| {
            progress(done, total);
            if done != total {
                return Err(crate::i18n::tr("the download is incomplete").into());
            }
            match &a.sha256 {
                Some(want) if *want != hex(&hash.finalize()) => {
                    Err(crate::i18n::tr("the download doesn't match its checksum").into())
                }
                _ => Ok(()),
            }
        });
        match result {
            Ok(()) => Ok(path),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        }
    }

    /// `path` with `suffix` added to its file name.
    pub fn sibling(path: &Path, suffix: &str) -> PathBuf {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(suffix);
        path.with_file_name(name)
    }

    #[cfg(target_os = "macos")]
    fn run(cmd: &mut std::process::Command) -> Result<String, String> {
        let what = cmd.get_program().to_string_lossy().into_owned();
        let out = cmd
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| crate::tr!("couldn't run {what} ({e})", what, e))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        if out.status.success() {
            Ok(text)
        } else {
            Err(crate::tr!(
                "{what} failed: {error}",
                what,
                error = text.trim()
            ))
        }
    }

    // ---- macOS ---------------------------------------------------------------

    /// The running app bundle (`…/Aerophone Editor.app`).
    #[cfg(target_os = "macos")]
    fn bundle() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
        let app = exe.parent()?.parent()?.parent()?;
        (app.extension()? == "app" && exe.parent()?.ends_with("Contents/MacOS"))
            .then(|| app.to_path_buf())
    }

    /// The Developer ID team that signed an app, if any (ad-hoc: none).
    #[cfg(target_os = "macos")]
    fn team(app: &Path) -> Option<String> {
        let out = run(std::process::Command::new("/usr/bin/codesign")
            .args(["-dv", "--verbose=2"])
            .arg(app))
        .ok()?;
        out.lines()
            .find_map(|l| l.strip_prefix("TeamIdentifier="))
            .map(str::trim)
            .filter(|t| !t.is_empty() && *t != "not set")
            .map(String::from)
    }

    /// Whether the folder holding `path` takes new files.
    fn writable(dir: &Path) -> bool {
        let probe = dir.join(format!(".ae30-update-{}", std::process::id()));
        let ok = std::fs::write(&probe, b"").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    }

    #[cfg(target_os = "macos")]
    pub fn blocker() -> Option<String> {
        let Some(app) = bundle() else {
            return Some(crate::i18n::tr("This copy doesn't run from an app bundle.").into());
        };
        if app.to_string_lossy().contains("/AppTranslocation/") {
            return Some(
                crate::i18n::tr(
                    "Move Aerophone Editor to the Applications folder first, then update.",
                )
                .into(),
            );
        }
        if team(&app).is_none() {
            return Some(crate::i18n::tr("This copy isn't signed by the developer.").into());
        }
        if !app.parent().is_some_and(writable) {
            return Some(crate::tr!(
                "The folder it's in ({folder}) can't be changed from this account.",
                folder = app.parent().unwrap_or(&app).display()
            ));
        }
        None
    }

    /// Put the app from the downloaded DMG in place of the running one.
    #[cfg(target_os = "macos")]
    pub fn install(dmg: &Path) -> Result<PathBuf, String> {
        use std::process::Command;
        let app = bundle().ok_or(crate::i18n::tr("not running from an app bundle"))?;
        let team_now =
            team(&app).ok_or(crate::i18n::tr("this copy isn't signed by the developer"))?;
        let dir = app
            .parent()
            .ok_or(crate::i18n::tr("no folder"))?
            .to_path_buf();
        let mount = dmg.with_extension("mount");
        let _ = std::fs::create_dir_all(&mount);
        run(Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(&mount)
            .arg(dmg))?;
        let staged = dir.join(format!(
            ".{}.update",
            app.file_name().unwrap_or_default().to_string_lossy()
        ));
        let _ = std::fs::remove_dir_all(&staged);
        let copied = std::fs::read_dir(&mount)
            .map_err(|e| e.to_string())
            .and_then(|entries| {
                entries
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| p.extension().is_some_and(|x| x == "app") && !p.is_symlink())
                    .ok_or_else(|| crate::i18n::tr("the DMG holds no app").to_string())
            })
            .and_then(|src| run(Command::new("/usr/bin/ditto").arg(&src).arg(&staged)));
        let _ = run(Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(&mount));
        let _ = std::fs::remove_dir(&mount);
        let checked = copied
            .and_then(|_| {
                run(Command::new("/usr/bin/codesign")
                    .args(["--verify", "--deep", "--strict"])
                    .arg(&staged))
                .map_err(|_| crate::i18n::tr("the new version's signature isn't valid").to_string())
            })
            .and_then(|_| match team(&staged) {
                Some(t) if t == team_now => Ok(()),
                _ => Err(
                    crate::i18n::tr("the new version isn't signed by the same developer").into(),
                ),
            });
        if let Err(e) = checked {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(e);
        }
        let old = sibling(&staged, ".old");
        let _ = std::fs::remove_dir_all(&old);
        std::fs::rename(&app, &old).map_err(|e| {
            let _ = std::fs::remove_dir_all(&staged);
            crate::tr!("couldn't replace {path} ({e})", path = app.display(), e)
        })?;
        if let Err(e) = std::fs::rename(&staged, &app) {
            let _ = std::fs::rename(&old, &app);
            let _ = std::fs::remove_dir_all(&staged);
            return Err(crate::tr!(
                "couldn't replace {path} ({e})",
                path = app.display(),
                e
            ));
        }
        // This process keeps running from the files it has open.
        let _ = std::fs::remove_dir_all(&old);
        Ok(app)
    }

    /// Open the new app once this process has quit.
    #[cfg(target_os = "macos")]
    pub fn relaunch(app: &Path) -> Result<(), String> {
        std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open \"$2\"",
                "sh",
            ])
            .arg(std::process::id().to_string())
            .arg(app)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| crate::tr!("couldn't relaunch ({e})", e))
    }

    // ---- Windows -------------------------------------------------------------

    #[cfg(windows)]
    pub fn blocker() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        if !exe.parent().is_some_and(writable) {
            return Some(crate::tr!(
                "The folder it's in ({folder}) can't be changed from this account.",
                folder = exe.parent().unwrap_or(&exe).display()
            ));
        }
        None
    }

    /// Put the exe from the downloaded zip in place of the running one.
    #[cfg(windows)]
    pub fn install(zip: &Path) -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let data =
            std::fs::read(zip).map_err(|e| crate::tr!("couldn't read the download ({e})", e))?;
        let new = zip_file(&data, "AerophoneEditor.exe")?;
        if !new.starts_with(b"MZ") {
            return Err(
                crate::i18n::tr("the download's AerophoneEditor.exe isn't a program").into(),
            );
        }
        let staged = sibling(&exe, ".new");
        std::fs::write(&staged, &new)
            .map_err(|e| crate::tr!("couldn't save the new version ({e})", e))?;
        let old = sibling(&exe, ".old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old).map_err(|e| {
            let _ = std::fs::remove_file(&staged);
            crate::tr!("couldn't replace {path} ({e})", path = exe.display(), e)
        })?;
        if let Err(e) = std::fs::rename(&staged, &exe) {
            let _ = std::fs::rename(&old, &exe);
            let _ = std::fs::remove_file(&staged);
            return Err(crate::tr!(
                "couldn't replace {path} ({e})",
                path = exe.display(),
                e
            ));
        }
        Ok(exe)
    }

    /// Start the new exe; it waits for this process to end (`after_launch`).
    #[cfg(windows)]
    pub fn relaunch(exe: &Path) -> Result<(), String> {
        std::process::Command::new(exe)
            .env("AE30_WAIT_PID", std::process::id().to_string())
            .spawn()
            .map(|_| ())
            .map_err(|e| crate::tr!("couldn't start the new version ({e})", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.10"), Some(vec![1, 2, 10]));
        assert_eq!(parse_version("1.2.0-beta"), Some(vec![1, 2, 0]));
        assert_eq!(parse_version("x"), None);
        assert!(is_newer("v1.2.0", "1.1.0"));
        assert!(is_newer("1.10.0", "1.9.3"));
        assert!(is_newer("1.1.1", "1.1"));
        assert!(!is_newer("1.1.0", "1.1"));
        assert!(!is_newer("1.1.0", "1.1.0"));
        assert!(!is_newer("1.0.9", "1.1.0"));
        assert!(!is_newer("junk", "1.1.0"));
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn release_json() {
        let json = r#"{"tag_name":"v1.2.0","html_url":"https://example.com/r","body":"Hi\r\n",
            "assets":[
              {"name":"AerophoneEditor-1.2.0-windows-x64.zip","size":7,"browser_download_url":"https://example.com/w",
               "digest":"sha256:ABCD"},
              {"name":"AerophoneEditor-1.2.0.dmg","size":9,"browser_download_url":"https://example.com/m"}]}"#;
        let r = parse_release(json).unwrap();
        assert_eq!(r.version, "1.2.0");
        assert_eq!(r.notes, "Hi\n");
        let a = r.asset.unwrap();
        if cfg!(windows) {
            assert_eq!((a.size, a.sha256.as_deref()), (7, Some("abcd")));
        } else {
            assert_eq!(
                (a.name.as_str(), a.sha256),
                ("AerophoneEditor-1.2.0.dmg", None)
            );
        }
        assert!(parse_release("{}").is_err());
    }

    #[test]
    fn notes_without_install_section() {
        let notes = "## v1.2.0 — 2026-12-20\n\nNew things.\n\n### Added\n\n- **Updates:** built in.\n\n### Installing\n\n- **macOS:** drag it.\n\n### Fixed\n\n- `x`\n";
        assert_eq!(
            note_lines(notes),
            vec![
                (false, "New things.".into()),
                (false, "".into()),
                (true, "Added".into()),
                (false, "".into()),
                (false, "•  Updates: built in.".into()),
                (false, "".into()),
                (true, "Fixed".into()),
                (false, "".into()),
                (false, "•  x".into()),
            ]
        );
    }

    #[cfg(any(target_os = "macos", windows))]
    /// A zip with one stored and one deflated file, as `zip` writes them.
    fn make_zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let (mut out, mut central) = (Vec::new(), Vec::new());
        for &(name, data, deflate) in files {
            let packed = if deflate {
                miniz_oxide::deflate::compress_to_vec(data, 6)
            } else {
                data.to_vec()
            };
            let crc = crc32fast::hash(data);
            let method: u16 = if deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            let header = |sig: u32, central: bool| {
                let mut h = sig.to_le_bytes().to_vec();
                if central {
                    h.extend(20u16.to_le_bytes());
                }
                h.extend(20u16.to_le_bytes());
                h.extend(0u16.to_le_bytes());
                h.extend(method.to_le_bytes());
                h.extend([0; 4]);
                h.extend(crc.to_le_bytes());
                h.extend((packed.len() as u32).to_le_bytes());
                h.extend((data.len() as u32).to_le_bytes());
                h.extend((name.len() as u16).to_le_bytes());
                h.extend(0u16.to_le_bytes());
                if central {
                    h.extend([0; 6]); // comment length, disk, internal attributes
                    h.extend([0; 4]); // external attributes
                    h.extend(offset.to_le_bytes());
                }
                h.extend(name.as_bytes());
                h
            };
            let local = header(0x0403_4b50, false);
            central.extend(header(0x0201_4b50, true));
            out.extend(local);
            out.extend(&packed);
        }
        let start = out.len() as u32;
        let size = central.len() as u32;
        out.extend(central);
        out.extend(0x0605_4b50u32.to_le_bytes());
        out.extend([0; 4]);
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend(size.to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn zip_reading() {
        let exe: Vec<u8> = (0..5000u32).map(|i| (i % 7) as u8).collect();
        let zip = make_zip(&[
            ("AerophoneEditor/README.txt", b"read me", false),
            ("AerophoneEditor/AerophoneEditor.exe", &exe, true),
        ]);
        assert_eq!(zip_file(&zip, "aerophoneeditor.exe").unwrap(), exe);
        assert_eq!(zip_file(&zip, "README.txt").unwrap(), b"read me");
        assert!(zip_file(&zip, "other.exe").is_err());
        let mut damaged = zip.clone();
        // A byte of the exe's compressed data, just after its local header.
        let name = b"AerophoneEditor/AerophoneEditor.exe";
        let at = zip.windows(name.len()).position(|w| w == name).unwrap() + name.len() + 10;
        damaged[at] ^= 0xFF;
        assert!(zip_file(&damaged, "AerophoneEditor.exe").is_err());
        assert!(zip_file(b"nope", "x").is_err());
    }

    /// A real Windows release: `AE30_TEST_ZIP=…-windows-x64.zip cargo test
    /// -p aerophone-app release_zip -- --ignored`.
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    #[ignore]
    fn release_zip() {
        let path = std::env::var("AE30_TEST_ZIP").expect("AE30_TEST_ZIP");
        let exe = zip_file(&std::fs::read(path).unwrap(), "AerophoneEditor.exe").unwrap();
        assert!(exe.starts_with(b"MZ") && exe.len() > 1_000_000);
    }
}
