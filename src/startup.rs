//! Current-user Startup shortcut shared with Setup. Never change it merely by launching the app.
use crate::{folders, i18n::tr};
use std::{ffi::OsString, fs, os::windows::ffi::OsStringExt, path::Path};
use windows::{
    core::{HSTRING, Interface},
    Win32::{System::Com::*, UI::Shell::{IShellLinkW, ShellLink}},
};

pub const ARG: &str = "--startup";
const NAME: &str = "Click for Keeps (Auto Start).lnk";

pub fn registration(change: Option<bool>) -> Result<bool, String> {
    let problem = tr("Windows 시작프로그램 바로 가기를 확인해 주세요.",
        "Check the Click for Keeps shortcut in your Windows Startup folder.");
    let dir = folders::known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Startup, problem)?;
    let exe = std::env::current_exe().map_err(|_| problem)?;
    shortcut(&dir.join(NAME), &exe, change).map_err(|_| problem.to_owned())
}

fn from_wide(buf: &[u16]) -> OsString {
    OsString::from_wide(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

fn shortcut(file: &Path, exe: &Path, change: Option<bool>) -> Result<bool, Box<dyn std::error::Error>> {
    let exists = file.try_exists()?;
    if !exists && change != Some(true) { return Ok(false); }
    let _com = folders::Apartment::enter()?;
    let path = HSTRING::from(file.as_os_str());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let persist: IPersistFile = link.cast()?;
        if exists {
            // Never replace or remove a different shortcut with the same name.
            if !fs::symlink_metadata(file)?.file_type().is_file() { return Err("not a file".into()); }
            persist.Load(&path, STGM_READ)?;
            let mut target = vec![0u16; 32768];
            let mut args = [0u16; 256];
            link.GetPath(&mut target, std::ptr::null_mut(), 0)?;
            link.GetArguments(&mut args)?;
            if from_wide(&args) != ARG || Path::new(&from_wide(&target)) != exe {
                return Err("another shortcut".into());
            }
            if change == Some(false) {
                drop(persist);
                drop(link);
                fs::remove_file(file)?;
                return Ok(false);
            }
        } else {
            link.SetPath(&HSTRING::from(exe.as_os_str()))?;
            link.SetArguments(&HSTRING::from(ARG))?;
            persist.Save(&path, true)?;
        }
    }
    Ok(true)
}

#[test]
fn temporary_link_only() {
    let dir = std::env::temp_dir().join(format!("Keeps 시작 테스트 {}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join(NAME);
    let exe = std::env::current_exe().unwrap();
    assert!(!shortcut(&file, &exe, None).unwrap());
    assert!(shortcut(&file, &exe, Some(true)).unwrap());
    assert!(shortcut(&file, &exe, None).unwrap());
    assert!(shortcut(&file, &dir.join("other.exe"), Some(false)).is_err());
    assert!(file.exists());
    assert!(!shortcut(&file, &exe, Some(false)).unwrap());
    assert!(!file.exists());
    fs::remove_dir(dir).unwrap();
}
