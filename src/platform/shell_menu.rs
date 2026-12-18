use crate::action::CommanderAction;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicPtr, Ordering},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        UI::{
            Shell::{
                BHID_SFUIObject, CMINVOKECOMMANDINFO, Common::ITEMIDLIST, IContextMenu,
                SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{PCSTR, PCWSTR, Result, w},
};

static OWNER: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

pub fn route(action: &CommanderAction) -> bool {
    let owner = OWNER.load(Ordering::Acquire);
    if owner.is_null() {
        return false;
    }
    let key = match action {
        CommanderAction::MoveSelectionUp => 0x26,
        CommanderAction::MoveSelectionDown => 0x28,
        CommanderAction::Confirm | CommanderAction::OpenSelected => 0x0d,
        CommanderAction::Cancel | CommanderAction::GoBack => 0x1b,
        _ => return true,
    };
    // Only send menu navigation to the temporary owner, never to unrelated foreground windows.
    unsafe {
        let _ = PostMessageW(Some(HWND(owner)), WM_KEYDOWN, WPARAM(key), LPARAM(1));
    }
    true
}

#[derive(Default)]
struct MenuResources {
    pidls: Vec<*const ITEMIDLIST>,
    owner: HWND,
    popup: HMENU,
}

impl Drop for MenuResources {
    fn drop(&mut self) {
        // All handles and PIDLs are created and released on the same STA thread.
        unsafe {
            if !self.popup.is_invalid() {
                let _ = DestroyMenu(self.popup);
            }
            if !self.owner.is_invalid() {
                let _ = DestroyWindow(self.owner);
            }
            for pidl in &self.pidls {
                CoTaskMemFree(Some((*pidl).cast()));
            }
            CoUninitialize();
        }
    }
}

pub fn show(paths: &[PathBuf]) -> Result<()> {
    // The array retains the entire selection. PIDLs outlive both COM interfaces.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let mut resources = MenuResources::default();
        for path in paths {
            let mut pidl = std::ptr::null_mut();
            SHParseDisplayName(
                PCWSTR(super::windows::wide_null(path).as_ptr()),
                None,
                &mut pidl,
                0,
                None,
            )?;
            resources.pidls.push(pidl);
        }
        let items = SHCreateShellItemArrayFromIDLists(&resources.pidls)?;
        let menu: IContextMenu = items.BindToHandler(None, &BHID_SFUIObject)?;
        resources.popup = CreatePopupMenu()?;
        menu.QueryContextMenu(resources.popup, 0, 1, 0x7fff, 0)
            .ok()?;
        let mut point = POINT::default();
        GetCursorPos(&mut point)?;
        resources.owner = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP | WS_VISIBLE,
            point.x,
            point.y,
            1,
            1,
            None,
            None,
            None,
            None,
        )?;
        let _ = SetForegroundWindow(resources.owner);
        OWNER.store(resources.owner.0, Ordering::Release);
        let id = TrackPopupMenu(
            resources.popup,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            resources.owner,
            None,
        )
        .0;
        OWNER.store(std::ptr::null_mut(), Ordering::Release);
        if id > 0 {
            let invoke = CMINVOKECOMMANDINFO {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                hwnd: resources.owner,
                lpVerb: PCSTR((id - 1) as usize as *const u8),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            menu.InvokeCommand(&invoke)?;
        }
        Ok(())
    }
}
