//! Windows images may contain a newer WebView2 folder than the version
//! registered by EdgeUpdate. Only fall back to a system installation.
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFilesX86, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

fn version(folder: &Path) -> Option<[u32; 4]> {
    let s = folder.file_name()?.to_str()?;
    let numbers = s
        .split('.')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    numbers.try_into().ok()
}

fn fallback(root: &Path, registered: Option<&str>) -> Option<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        let folder = entry.path();
        if let Some(v) = version(&folder)
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && folder.join("msedgewebview2.exe").is_file()
        {
            if folder.file_name()?.to_str() == registered {
                return None;
            }
            found.push((v, folder));
        }
    }
    found
        .into_iter()
        .max_by_key(|(v, _)| *v)
        .map(|(_, folder)| folder)
}

pub fn use_installed_runtime() {
    if std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_some() {
        return;
    }
    let Ok(path) =
        (unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFilesX86, KF_FLAG_DEFAULT, None) })
    else {
        return;
    };
    let root =
        PathBuf::from(webview2_com::take_pwstr(path)).join("Microsoft/EdgeWebView/Application");
    let registered = wry::webview_version().ok();
    if let Some(v) = registered.as_deref()
        && let Some(base) = directories::BaseDirs::new()
        && base
            .data_local_dir()
            .join("Microsoft/EdgeWebView/Application")
            .join(v)
            .join("msedgewebview2.exe")
            .is_file()
    {
        return;
    }
    if let Some(folder) = fallback(&root, registered.as_deref()) {
        // Process-local setting, before the event loop or worker threads start.
        unsafe { std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", folder) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn correct_stale_registration_only() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["159.0.4402.9", "159.0.4402.78", "160.0.0.1", "backup"] {
            let path = tmp.path().join(name);
            std::fs::create_dir(&path).unwrap();
            if name != "160.0.0.1" {
                std::fs::write(path.join("msedgewebview2.exe"), []).unwrap();
            }
        }
        assert_eq!(
            fallback(tmp.path(), Some("159.0.4402.72")),
            Some(tmp.path().join("159.0.4402.78"))
        );
        assert!(fallback(tmp.path(), Some("159.0.4402.78")).is_none());
    }
}
