use ::windows::{
    core::{implement, Ref, Result},
    Win32::{
        Foundation::{HWND, LPARAM, POINTL, WPARAM},
        System::{
            Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            Ole::*,
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::{
            Shell::{DragQueryFileW, HDROP},
            WindowsAndMessaging::{PostMessageW, WM_APP},
        },
    },
};
use std::{
    cell::Cell,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
};
pub const DROPPED: u32 = WM_APP + 91;

pub fn paths(drop: HDROP) -> Vec<PathBuf> {
    unsafe {
        let mut paths = Vec::new();
        for i in 0..DragQueryFileW(drop, u32::MAX, None) {
            let n = DragQueryFileW(drop, i, None);
            let mut buf = vec![0u16; n as usize + 1];
            let n = DragQueryFileW(drop, i, Some(&mut buf));
            paths.push(PathBuf::from(OsString::from_wide(&buf[..n as usize])));
        }
        paths
    }
}
fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

#[implement(IDropTarget)]
struct Target {
    window: HWND,
    tx: Sender<Vec<PathBuf>>,
    accept: Cell<bool>,
}
impl Target {
    fn effect(&self, effect: *mut DROPEFFECT) {
        if let Some(value) = unsafe { effect.as_mut() } {
            *value = if self.accept.get() && value.contains(DROPEFFECT_COPY) {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accept.set(
            data.as_ref()
                .is_some_and(|obj| unsafe { obj.QueryGetData(&format()).is_ok() }),
        );
        self.effect(effect);
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.effect(effect);
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.accept.set(false);
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.effect(effect);
        if let Some(obj) = data.as_ref().filter(|_| self.accept.get()) {
            unsafe {
                let mut medium = obj.GetData(&format())?;
                let folders = paths(HDROP(medium.u.hGlobal.0));
                ReleaseStgMedium(&mut medium);
                if self.tx.send(folders).is_ok() {
                    PostMessageW(Some(self.window), DROPPED, WPARAM(0), LPARAM(0))?;
                }
            }
        }
        self.accept.set(false);
        Ok(())
    }
}
pub struct Registration {
    window: HWND,
    pub queue: Receiver<Vec<PathBuf>>,
}
impl Registration {
    pub fn new(window: HWND) -> Result<Self> {
        unsafe {
            OleInitialize(None)?;
            let (tx, queue) = mpsc::channel();
            let target: IDropTarget = Target {
                window,
                tx,
                accept: Cell::new(false),
            }
            .into();
            if let Err(e) = RegisterDragDrop(window, &target) {
                OleUninitialize();
                return Err(e);
            }
            Ok(Self { window, queue })
        }
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.window);
            OleUninitialize();
        }
    }
}
