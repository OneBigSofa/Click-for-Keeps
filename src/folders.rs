//! Manual PNG, automatic PNG and MP4 destinations are independent.
use crate::i18n::tr;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::{Path, PathBuf, Prefix, Component}};
use windows::{
    core::{HSTRING, Result as WinResult},
    Win32::{Foundation::{HWND, ERROR_CANCELLED}, System::Com::*, UI::Shell::*},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind { Photo, AutoPhoto, Video }

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub photo: Option<PathBuf>,
    pub auto_photo: Option<PathBuf>,
    pub video: Option<PathBuf>,
}

// Ask Windows for this user's library (including redirected locations).
// Resolving a default does not create directories.
fn library(id: &windows_sys::core::GUID, missing: &str) -> Result<PathBuf, String> {
    known_folder(id, missing).map(|root| root.join(crate::brand::NAME))
}

pub(crate) fn known_folder(id: &windows_sys::core::GUID, missing: &str) -> Result<PathBuf, String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    unsafe {
        let mut ptr = null_mut();
        let hr = SHGetKnownFolderPath(id, 0, null_mut(), &mut ptr);
        if hr < 0 || ptr.is_null() {
            CoTaskMemFree(Some(ptr.cast()));
            return Err(missing.into());
        }
        let name = windows::core::PWSTR(ptr);
        let root = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(ptr.cast()));
        let root = PathBuf::from(root);
        if !root.is_absolute() { return Err(missing.into()); }
        Ok(root)
    }
}

fn valid(path: &Path) -> bool {
    path.is_absolute() && path.to_str().is_some_and(|s| !s.contains(['\0','\r','\n']))
        && matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::UNC(..)))
}

impl Folders {
    pub fn read(s: &str) -> Self {
        let mut result = Self::default();
        for line in s.lines() {
            if let Some((key, value)) = line.split_once(' ') {
                let slot = match key {
                    "photo-dir" => &mut result.photo,
                    "auto-photo-dir" => &mut result.auto_photo,
                    "video-dir" => &mut result.video,
                    _ => continue,
                };
                if valid(Path::new(value)) { *slot = Some(value.into()); }
            }
        }
        result
    }

    pub fn append(&self, s: &mut String) {
        for (key, slot) in [("photo-dir", &self.photo), ("auto-photo-dir", &self.auto_photo), ("video-dir", &self.video)] {
            if let Some(path) = slot {
                s.push_str(&format!("{key} {}\n", path.display()));
            }
        }
    }

    pub fn photo_target(&self) -> Option<PathBuf> {
        self.photo.as_ref().map(|dir| dir.join(crate::native::stamp().1))
    }

    pub fn video_path(&self) -> Result<PathBuf, String> {
        self.video.clone().map_or_else(|| library(&windows_sys::Win32::UI::Shell::FOLDERID_Videos,
            tr("Windows 동영상 폴더를 찾을 수 없어요.", "Windows Videos folder not found.")), Ok)
    }

    pub fn auto_path(&self) -> Result<PathBuf, String> {
        self.auto_photo.clone().map_or_else(|| library(&windows_sys::Win32::UI::Shell::FOLDERID_Pictures,
            tr("Windows 사진 폴더를 찾을 수 없어요.", "Windows Pictures folder not found.")), Ok)
    }
}

// The shell dialog is modal and owns no files. Release the result and COM
// interfaces before balancing CoInitializeEx, including on cancel/error.
pub(crate) struct Apartment;
impl Apartment {
    pub(crate) fn enter() -> WinResult<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?; }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize() } }
}

fn browse(owner: isize, kind: Kind, current: Option<&Path>) -> WinResult<Option<PathBuf>> {
    unsafe {
        let _com = Apartment::enter()?;
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM
            | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT)?;
        let title = match kind {
            Kind::Photo => tr("사진 저장 폴더 선택", "Choose a folder for screenshots"),
            Kind::AutoPhoto => tr("사진 자동 저장 폴더 선택", "Choose a folder for auto-saved screenshots"),
            Kind::Video => tr("동영상 저장 폴더 선택", "Choose a folder for recordings"),
        };
        dialog.SetTitle(&HSTRING::from(title))?;
        dialog.SetOkButtonLabel(&HSTRING::from(tr("폴더 선택", "Select folder")))?;
        if let Some(path) = current {
            let start: WinResult<IShellItem> = SHCreateItemFromParsingName(&HSTRING::from(path), None);
            if let Ok(item) = start { let _ = dialog.SetFolder(&item); }
        }
        if let Err(error) = dialog.Show(HWND(owner as _)) {
            if error.code() == ERROR_CANCELLED.to_hresult() { return Ok(None); }
            return Err(error);
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let folder = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(folder))
    }
}

pub fn choose(owner: isize, kind: Kind, current: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let folder = browse(owner, kind, current).map_err(|e|
        tr_format!("폴더 선택 창을 열 수 없어요. {e}", "Could not open folder picker. {e}"))?;
    if folder.as_deref().is_some_and(|p| !valid(p) || !p.is_dir()) {
        return Err(tr("사용할 수 있는 폴더를 선택하세요.", "Choose an accessible folder.").into());
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branded_windows_library_defaults(){
        let defaults=Folders::default();
        assert!(defaults.photo_target().is_none());
        for path in [defaults.video_path().unwrap(),defaults.auto_path().unwrap()]{
            assert!(path.is_absolute());
            assert!(path.ends_with("Click for Keeps"));
        }
    }

    #[test]
    fn same_millisecond_preserves_both_originals(){
        let dir=std::env::temp_dir().join(format!("CFK collision {} {}",std::process::id(),crate::native::stamp().1));
        let image=image::RgbaImage::new(15,7);
        let next=image::RgbaImage::new(8,5);
        let name=crate::native::stamp().1;
        let first=crate::document::save_capture(&dir,&name,&image).unwrap();
        let second=crate::document::save_capture(&dir,&name,&next).unwrap();
        assert_ne!(first,second);
        assert_eq!(crate::document::open_png(&first).unwrap(),image);
        assert_eq!(crate::document::open_png(&second).unwrap(),next);
        std::fs::remove_file(first).unwrap();
        std::fs::remove_file(second).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn save_png_to_selected_folder_without_overwriting() {
        let dir=std::env::temp_dir().join(format!("CFK 사진 {} {}",std::process::id(),crate::native::stamp().1));
        std::fs::create_dir(&dir).unwrap();
        let folders=Folders{photo:Some(dir.clone()),..Default::default()};
        let path=folders.photo_target().unwrap();
        assert_eq!(path.parent(),Some(dir.as_path()));
        assert!(path.file_name().unwrap().to_str().unwrap().starts_with("ClickForKeeps_"));
        assert_eq!(path.extension().unwrap(),"png");
        let image=image::RgbaImage::new(42,17);
        crate::document::save_new(&path,&image).unwrap();
        assert_eq!(crate::document::open_png(&path).unwrap(),image);
        assert_eq!(crate::document::save_new(&path,&image).unwrap_err().kind(),std::io::ErrorKind::AlreadyExists);
        assert!(Folders::default().photo_target().is_none());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
