use crate::{Event, Proxy, notify};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use tempfile::TempDir;
const ROOT: &str = "https://github.com/fggtf24-cyber/sfx-library/releases";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const FEED: &str = "latest-rust.json";
#[derive(Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}
#[derive(Deserialize)]
struct Release {
    version: String,
    #[cfg_attr(windows, serde(rename = "windows"))]
    #[cfg_attr(target_os = "macos", serde(rename = "macos"))]
    asset: Asset,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    sha256: String,
}
fn manifest(bytes: &[u8]) -> Result<Release> {
    let env: Envelope = serde_json::from_slice(bytes)?;
    let msg = STANDARD.decode(env.payload)?;
    let sig = Signature::from_slice(&STANDARD.decode(env.signature)?)?;
    VerifyingKey::from_bytes(include_bytes!("update-key.bin"))?
        .verify_strict(&msg, &sig)
        .context("Недействительная подпись обновления")?;
    let rel: Release = serde_json::from_slice(&msg)?;
    let v = Version::parse(&rel.version)?;
    let suffix = if cfg!(windows) {
        "win-x64.exe"
    } else {
        "mac-arm64.zip"
    };
    ensure!(
        v.pre.is_empty()
            && v.build.is_empty()
            && rel.asset.name == format!("SFXLibrary-{v}-{suffix}")
            && (1..=256 * 1024 * 1024).contains(&rel.asset.size),
        "Unexpected release"
    );
    Ok(rel)
}
fn fetch(local: Option<&Path>, route: &str, name: &str, output: &Path, limit: u64) -> Result<()> {
    if let Some(dir) = local {
        fs::copy(dir.join(name), output)?;
    } else {
        download(&format!("{ROOT}/{route}/{name}"), output, limit)?;
    }
    ensure!(fs::metadata(output)?.len() <= limit, "Oversized download");
    Ok(())
}
pub fn download(url: &str, output: &Path, limit: u64) -> Result<()> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(
            Path::new(&std::env::var_os("SystemRoot").context("Windows")?)
                .join("System32/curl.exe"),
        );
        c.creation_flags(0x08000000);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("/usr/bin/curl");
    let r = cmd
        .args([
            "-q",
            "-fsSL",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "12",
            "--max-time",
            "180",
            "--retry",
            "1",
            "--max-filesize",
            &limit.to_string(),
            "-H",
            "Cache-Control: no-cache",
            "-o",
        ])
        .arg(output)
        .arg(url)
        .output()?;
    ensure!(
        r.status.success(),
        "{}",
        String::from_utf8_lossy(&r.stderr).trim()
    );
    ensure!(fs::metadata(output)?.len() <= limit, "Oversized download");
    Ok(())
}
fn verify(file: &Path, asset: &Asset) -> Result<()> {
    ensure!(
        file.symlink_metadata()?.is_file() && file.metadata()?.len() == asset.size,
        "Invalid file size"
    );
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(file)?, &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()) == asset.sha256,
        "SHA-256 mismatch"
    );
    Ok(())
}
struct Pending {
    dir: TempDir,
    bundle: PathBuf,
    destination: PathBuf,
    release: Release,
}
fn check(
    local: Option<&Path>,
    current: &Version,
    destination: &Path,
    report: impl Fn(&str, &str),
) -> Result<Option<Pending>> {
    report("checking", "");
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join(FEED);
    fetch(local, "latest/download", FEED, &path, 65536)?;
    let release = manifest(&fs::read(path)?)?;
    if Version::parse(&release.version)? <= *current {
        report("current", VERSION);
        return Ok(None);
    }
    report("downloading", &release.version);
    let parent = destination.parent().context("Installation directory")?;
    ensure!(
        !parent.to_string_lossy().contains("/AppTranslocation/"),
        "Перенеси SFX Library в Программы и перезапусти"
    );
    let dir = tempfile::Builder::new()
        .prefix(".sfx-update-")
        .tempdir_in(parent)
        .context("Нет прав на обновление в этой папке")?;
    let a = &release.asset;
    let path = dir.path().join(&a.name);
    fetch(
        local,
        &format!("download/v{}", release.version),
        &a.name,
        &path,
        a.size,
    )?;
    verify(&path, a)?;
    #[cfg(windows)]
    let bundle = path;
    #[cfg(target_os = "macos")]
    let bundle = {
        ensure!(
            Command::new("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(&path)
                .arg(dir.path())
                .status()?
                .success(),
            "ditto failed"
        );
        let app = dir.path().join("SFX Library.app");
        ensure!(app.symlink_metadata()?.is_dir(), "Missing application");
        for (field, expected) in [
            ("CFBundleIdentifier", "com.fggtf24.sfxlibrary.rust"),
            ("CFBundleShortVersionString", &release.version),
        ] {
            let v = Command::new("/usr/bin/plutil")
                .args(["-extract", field, "raw", "-o", "-"])
                .arg(app.join("Contents/Info.plist"))
                .output()?;
            ensure!(
                v.status.success() && String::from_utf8_lossy(&v.stdout).trim() == expected,
                "Invalid {field}"
            );
        }
        check_bundle(&app)?;
        app
    };
    Ok(Some(Pending {
        dir,
        bundle,
        destination: destination.into(),
        release,
    }))
}
#[cfg(target_os = "macos")]
fn check_bundle(app: &Path) -> Result<()> {
    ensure!(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--deep"])
            .arg(app)
            .status()?
            .success(),
        "Invalid app signature"
    );
    Ok(())
}
fn executable(app: &Path) -> PathBuf {
    if cfg!(windows) {
        app.to_owned()
    } else {
        app.join("Contents/MacOS/SFX Library")
    }
}
fn installed() -> Result<PathBuf> {
    let app = std::env::current_exe()?;
    #[cfg(target_os = "macos")]
    let app = {
        let root = app.ancestors().nth(3).context("Run from .app")?;
        ensure!(
            root.extension().is_some_and(|s| s == "app") && executable(root) == app,
            "Run from .app"
        );
        root.to_owned()
    };
    Ok(app)
}
#[derive(PartialEq)]
enum Mode {
    Restart,
    OnExit,
    Test,
}
impl Pending {
    fn install(self, mode: Mode) -> Result<()> {
        #[cfg(windows)]
        verify(&self.bundle, &self.release.asset)?;
        #[cfg(target_os = "macos")]
        check_bundle(&self.bundle)?;
        let previous = self.dir.path().join("previous");
        fs::rename(&self.destination, &previous).context("Не удалось переместить старую версию")?;
        let result = (|| -> Result<()> {
            fs::rename(&self.bundle, &self.destination)?;
            if mode == Mode::OnExit {
                return Ok(());
            }
            let mut cmd = Command::new(executable(&self.destination));
            if mode == Mode::Test {
                ensure!(cmd.arg("--version").status()?.success(), "Relaunch failed");
            } else {
                cmd.arg("--updated")
                    .arg(self.dir.path().file_name().unwrap())
                    .spawn()?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            if self.destination.exists() {
                let _ = fs::rename(&self.destination, &self.bundle);
            }
            if let Err(restore) = fs::rename(&previous, &self.destination) {
                let path = self.dir.keep();
                anyhow::bail!("{e}. Restore: {restore}. Backup: {}", path.display());
            }
            return Err(e);
        }
        #[cfg(windows)]
        if mode != Mode::Test {
            if mode == Mode::OnExit {
                // Windows keeps the previous running image locked until process exit.
                let marker = self.destination.with_extension("exe.sfx-cleanup");
                if let Ok(mut file) = fs::File::create_new(marker) {
                    use std::io::Write;
                    let _ = file.write_all(self.dir.path().file_name().unwrap().as_encoded_bytes());
                }
            }
            let _ = self.dir.keep();
        }
        Ok(())
    }
}
#[cfg(windows)]
pub fn cleanup() {
    let Ok(exe) = installed() else { return };
    let marker = exe.with_extension("exe.sfx-cleanup");
    if std::env::args().nth(1).as_deref() == Some("--updated")
        && let Some(name) = std::env::args().nth(2)
    {
        remove_previous(&exe, &name);
    }
    if marker
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() < 64)
        && let Ok(name) = fs::read_to_string(&marker)
        && remove_previous(&exe, &name)
    {
        let _ = fs::remove_file(marker);
    }
}
#[cfg(windows)]
fn remove_previous(exe: &Path, name: &str) -> bool {
    if !name
        .strip_prefix(".sfx-update-")
        .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return false;
    }
    let dir = exe.with_file_name(name);
    if dir
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !m.is_symlink())
    {
        let _ = fs::remove_file(dir.join("previous"));
        return fs::remove_dir(dir).is_ok();
    }
    !dir.exists()
}
pub enum Action {
    Check,
    Install,
}
pub struct Updater {
    pub tx: mpsc::SyncSender<Action>,
    ready: Arc<Mutex<Option<Pending>>>,
}
impl Updater {
    pub fn on_exit(&self) -> Result<()> {
        // A download in progress never holds this lock or delays closing.
        if let Some(next) = self.ready.lock().unwrap().take() {
            next.install(Mode::OnExit)?;
        }
        Ok(())
    }
}
pub fn start(proxy: Proxy) -> Updater {
    let (tx, rx) = mpsc::sync_channel(1);
    let ready = Arc::new(Mutex::new(None::<Pending>));
    let pending = ready.clone();
    thread::spawn(move || {
        let report = |state: &str, version: &str| {
            notify(
                &proxy,
                "updateState",
                json!({"state":state,"version":version}),
            )
        };
        loop {
            let action = match rx.recv_timeout(Duration::from_secs(4 * 3600)) {
                Ok(a) => a,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) => Action::Check,
            };
            let res = (|| -> Result<()> {
                match action {
                    Action::Check => {
                        if pending.lock().unwrap().is_none() {
                            let next =
                                check(None, &Version::parse(VERSION)?, &installed()?, report)?;
                            *pending.lock().unwrap() = next;
                        }
                        if let Some(p) = pending.lock().unwrap().as_ref() {
                            report("ready", &p.release.version)
                        }
                    }
                    Action::Install => {
                        let mut guard = pending.lock().unwrap();
                        let next = guard.take().context("No update ready")?;
                        report("installing", &next.release.version);
                        next.install(Mode::Restart)?;
                        let _ = proxy.send_event(Event::Restart);
                    }
                }
                Ok(())
            })();
            if let Err(e) = res {
                report("error", &format!("{e:#}"));
            }
        }
    });
    Updater { tx, ready }
}
pub fn smoke(local: Option<&Path>) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dest = tmp.path().join(if cfg!(windows) {
        "Test.exe"
    } else {
        "Test.app"
    });
    #[cfg(windows)]
    fs::copy(std::env::current_exe()?, &dest)?;
    #[cfg(target_os = "macos")]
    ensure!(
        Command::new("/usr/bin/ditto")
            .arg(installed()?)
            .arg(&dest)
            .status()?
            .success(),
        "Copy app"
    );
    let pending = check(local, &Version::new(2, 0, 0), &dest, |s, v| {
        println!("{s} {v}")
    })?
    .context("No release")?;
    ensure!(
        pending.release.version == VERSION,
        "Release version mismatch"
    );
    let mut running = Command::new(executable(&dest))
        .arg("--verify-running")
        .spawn()?;
    thread::sleep(Duration::from_millis(200));
    ensure!(running.try_wait()?.is_none(), "Old copy failed to launch");
    let result = pending.install(Mode::Test);
    ensure!(running.wait()?.success(), "Previous process failed");
    result?;
    if local.is_some() {
        let pending =
            check(local, &Version::new(2, 0, 1), &dest, |_, _| {})?.context("No update on exit")?;
        let (tx, _) = mpsc::sync_channel(1);
        Updater {
            tx,
            ready: Arc::new(Mutex::new(Some(pending))),
        }
        .on_exit()?;
        ensure!(
            Command::new(executable(&dest))
                .arg("--version")
                .status()?
                .success(),
            "Failed to start after exit"
        );
        println!("Automatic install on exit OK");
    }
    ensure!(
        check(local, &Version::parse(VERSION)?, &dest, |s, v| println!(
            "{s} {v}"
        ))?
        .is_none(),
        "Update loop"
    );
    println!("Signed update, swap and relaunch OK");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_unsigned() {
        assert!(manifest(br#"{"payload":"e30=","signature":"AA=="}"#).is_err());
    }
    #[test]
    fn rejects_changes() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), "abc").unwrap();
        let a = Asset {
            name: String::new(),
            size: 3,
            sha256: format!("{:x}", Sha256::digest("abc")),
        };
        verify(file.path(), &a).unwrap();
        fs::write(file.path(), "abd").unwrap();
        assert!(verify(file.path(), &a).is_err());
    }
}
