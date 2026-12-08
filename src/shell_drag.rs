use ::windows::{
    core::{Result, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{Com::IDataObject, LibraryLoader::GetModuleHandleW, Ole::DROPEFFECT_COPY},
        UI::{Input::KeyboardAndMouse::ReleaseCapture, Shell::*, WindowsAndMessaging::*},
    },
};
use std::cell::RefCell;
const START: u32 = WM_APP + 93;
thread_local! {static PATH:RefCell<Option<String>>=const{RefCell::new(None)};}
pub unsafe fn install(hwnd: HWND) {
    let _ = SetWindowSubclass(hwnd, Some(dispatch), 93, 0);
    if let Ok(module) = GetModuleHandleW(None) {
        for (kind, size) in [(0, 16), (1, 32)] {
            if let Ok(icon) = LoadImageW(
                Some(module.into()),
                PCWSTR(1usize as _),
                IMAGE_ICON,
                size,
                size,
                LR_SHARED,
            ) {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_SETICON,
                    WPARAM(kind),
                    LPARAM(icon.0 as isize),
                );
            }
        }
    }
}
pub fn queue(path: &str) -> Result<()> {
    if let Some(hwnd) = rusterize::windows::current_window() {
        PATH.with(|slot| *slot.borrow_mut() = Some(path.to_owned()));
        unsafe {
            PostMessageW(Some(hwnd), START, WPARAM(0), LPARAM(0))?;
        }
    }
    Ok(())
}
unsafe fn drag(hwnd: HWND, path: &str) -> Result<()> {
    let ordinary = if let Some(tail) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{tail}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
    };
    let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(ordinary), None)?;
    let obj: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
    let _ = ReleaseCapture();
    SHDoDragDrop(Some(hwnd), &obj, None, DROPEFFECT_COPY)?;
    Ok(())
}
// Dispatch after the framework finishes processing the pointer event: the shell runs a modal message loop.
unsafe extern "system" fn dispatch(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == START {
        if let Some(path) = PATH.with(|slot| slot.borrow_mut().take()) {
            let _ = drag(hwnd, &path);
        }
        return LRESULT(0);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(dispatch), id);
    }
    DefSubclassProc(hwnd, msg, w, l)
}
