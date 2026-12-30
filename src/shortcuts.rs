//! Migrate only shortcuts pointing at our old per-user install. Portable runs
//! and unrelated links (including custom targets) must remain untouched.
use anyhow::{Context, Result};
use std::path::Path;
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, IPersistFile, STGM_READ,
        },
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegOpenKeyExW,
            RegSetValueExW,
        },
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{HSTRING, Interface, w},
};

fn repair(path: &Path, old: &Path, exe: &Path) -> Result<()> {
    if !path.is_file() {
        return Ok(());
    }
    // IShellLink reads the stored path without invoking or resolving the target.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        let name = HSTRING::from(path);
        file.Load(&name, STGM_READ)?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
        let target =
            String::from_utf16_lossy(&buf[..buf.iter().position(|&n| n == 0).unwrap_or(buf.len())]);
        if !target.eq_ignore_ascii_case(&old.to_string_lossy()) {
            return Ok(());
        }
        let new = HSTRING::from(exe);
        link.SetPath(&new)?;
        link.SetIconLocation(&new, 0)?;
        link.SetWorkingDirectory(&HSTRING::from(
            exe.parent().context("Installation directory")?,
        ))?;
        file.Save(&name, true)?;
    }
    Ok(())
}
pub fn maintain() -> Result<()> {
    let exe = std::env::current_exe()?;
    if exe.file_name().is_none_or(|s| s != "SFX Library.exe")
        || !exe
            .with_file_name("Uninstall SFX Library Rust.exe")
            .is_file()
    {
        return Ok(());
    }
    let dirs = directories::BaseDirs::new().context("AppData")?;
    let old = dirs
        .data_local_dir()
        .join(r"Programs\SFX Library\SFX Library.exe");
    let mut places = vec![
        dirs.data_dir()
            .join(r"Microsoft\Windows\Start Menu\Programs"),
        dirs.data_dir()
            .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"),
    ];
    if let Some(users) = directories::UserDirs::new()
        && let Some(desktop) = users.desktop_dir()
    {
        places.push(desktop.into());
    }
    // This runs on a private COM apartment, never on the window thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? }
    for folder in places {
        let _ = repair(&folder.join("SFX Library.lnk"), &old, &exe);
    }
    unsafe {
        CoUninitialize();
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SFXLibraryRust"),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
        .is_ok()
        {
            let bytes: Vec<u8> = concat!(env!("CARGO_PKG_VERSION"), "\0")
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
            let _ = RegSetValueExW(key, w!("DisplayVersion"), None, REG_SZ, Some(&bytes));
            let _ = RegCloseKey(key);
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_retarget_old_sfx_link() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("SFX Library.lnk");
        let old = tmp.path().join("old.exe");
        let new = tmp.path().join("new.exe");
        std::fs::write(&old, [])?;
        std::fs::write(&new, [])?;
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(old.as_path()))?;
            let file: IPersistFile = link.cast()?;
            let name = HSTRING::from(path.as_path());
            file.Save(&name, true)?;
            let before = std::fs::read(&path)?;
            repair(&path, &tmp.path().join("other.exe"), &new)?;
            assert_eq!(before, std::fs::read(&path)?);
            repair(&path, &old, &new)?;
            file.Load(&name, STGM_READ)?;
            let mut buf = [0u16; 1024];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
            let target =
                String::from_utf16_lossy(&buf[..buf.iter().position(|&n| n == 0).unwrap()]);
            assert!(target.eq_ignore_ascii_case(&new.to_string_lossy()));
            drop(file);
            drop(link);
            CoUninitialize();
        }
        Ok(())
    }
}
