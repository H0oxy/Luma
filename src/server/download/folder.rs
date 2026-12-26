//! Use only a directory selected on the player's desktop. A dock can refer
//! to the selection by ID but cannot supply a filesystem path.
use super::*;
use std::path::PathBuf;

pub(super) async fn choose(slot: &Slot) -> Json<Value> {
    let Ok(_guard) = slot.picker.try_lock() else {
        return error(i18n::text(
            "Выбор папки уже открыт",
            "Folder picker already open",
        ));
    };
    match tokio::task::spawn_blocking(pick).await {
        Ok(Ok(Some(path))) => {
            let id = rand::random::<u128>().to_string();
            let reply = response(json!({"folder":id,"path":path.display().to_string()}));
            *slot.folder.lock() = Some((id, path));
            reply
        }
        Ok(Ok(None)) => response(json!({"cancelled":true})),
        _ => error(i18n::text(
            "Не удалось выбрать папку",
            "Could not select a folder",
        )),
    }
}

#[cfg(windows)]
fn pick() -> Result<Option<PathBuf>, ()> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{System::Com::*, UI::Shell::*};
    let mut name = [0u16; 260];
    let mut path = [0u16; 260];
    let title: Vec<_> = i18n::text("Luma · Куда скачать файлы?", "Luma · Download folder")
        .encode_utf16()
        .chain([0])
        .collect();
    let dialog = BROWSEINFOW {
        pszDisplayName: name.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
        ..Default::default()
    };
    // The blocking thread owns the COM apartment and both MAX_PATH buffers
    // until the modal dialog closes. Release the shell item on every exit.
    unsafe {
        if CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            return Err(());
        }
        let item = SHBrowseForFolderW(&dialog);
        let ok = !item.is_null() && SHGetPathFromIDListW(item, path.as_mut_ptr()) != 0;
        CoTaskMemFree(item.cast());
        CoUninitialize();
        if item.is_null() {
            return Ok(None);
        }
        if !ok {
            return Err(());
        }
    }
    let len = path.iter().position(|&n| n == 0).ok_or(())?;
    Ok(Some(OsString::from_wide(&path[..len]).into()))
}

#[cfg(not(windows))]
fn pick() -> Result<Option<PathBuf>, ()> {
    Err(())
}
