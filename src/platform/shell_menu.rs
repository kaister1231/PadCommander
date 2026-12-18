use super::menu_session::Gate;
use crate::action::CommanderAction;
use crate::diagnostics::{Event, Shell, record};
use std::{
    cell::Cell,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        UI::{
            Input::KeyboardAndMouse::GetActiveWindow,
            Shell::{
                BHID_SFUIObject, CMINVOKECOMMANDINFO, Common::ITEMIDLIST, DefSubclassProc,
                IContextMenu, IContextMenu2, IContextMenu3, RemoveWindowSubclass,
                SHCreateShellItemArrayFromIDLists, SHParseDisplayName, SetWindowSubclass,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Error, Interface, PCSTR, PCWSTR, Result, w},
};

// Never accumulate blocked extension threads or retry an in-flight command.
static BUSY: AtomicBool = AtomicBool::new(false);

struct Worker;
impl Drop for Worker {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

struct Shared {
    main: usize,
    owner: AtomicUsize,
    gate: Mutex<Gate>,
}

impl Shared {
    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn restore(&self) {
        let owner = self.owner.load(Ordering::Acquire);
        // Never steal focus from an app the user switched to or a launched command.
        unsafe {
            if owner != 0 && GetForegroundWindow().0 as usize == owner {
                let _ = SetForegroundWindow(HWND(self.main as _));
            }
        }
    }
}

pub struct Session {
    shared: Arc<Shared>,
    result: mpsc::Receiver<Result<bool>>,
}

impl Session {
    pub fn open(paths: Vec<PathBuf>) -> std::result::Result<Self, String> {
        record(Event::Shell {
            step: Shell::Requested,
            code: 0,
        });
        // Called on the eframe thread before handing the selection to a fresh STA.
        let main = unsafe { GetActiveWindow() };
        if main.is_invalid() || unsafe { GetForegroundWindow() } != main {
            record(Event::Shell {
                step: Shell::LostFocus,
                code: 0,
            });
            return Err("请先激活文件窗口".into());
        }
        if BUSY.swap(true, Ordering::AcqRel) {
            record(Event::Shell {
                step: Shell::Busy,
                code: 0,
            });
            return Err("上次 Windows 菜单扩展仍在处理中".into());
        }
        let worker = Worker;
        let shared = Arc::new(Shared {
            main: main.0 as usize,
            owner: AtomicUsize::new(0),
            gate: Mutex::new(Gate::new(Instant::now())),
        });
        let (tx, result) = mpsc::channel();
        let session = Self {
            shared: shared.clone(),
            result,
        };
        std::thread::Builder::new()
            .name("shell-menu".into())
            .spawn(move || {
                let _worker = worker;
                let result = show(&paths, &shared);
                let (step, code) = match &result {
                    Ok(true) => (Shell::Complete, 0),
                    Ok(false) => (Shell::Dismissed, 0),
                    Err(e) => (Shell::Failed, e.code().0),
                };
                record(Event::Shell { step, code });
                let _ = tx.send(result);
            })
            .map_err(|e| format!("无法启动 Windows 菜单：{e}"))?;
        Ok(session)
    }

    pub fn route(&self, action: &CommanderAction) {
        if matches!(action, CommanderAction::Cancel | CommanderAction::GoBack) {
            record(Event::Shell {
                step: Shell::Cancel,
                code: 0,
            });
        }
        self.shared.gate().route(action, Instant::now());
    }

    pub fn poll(&self) -> Option<(String, bool)> {
        use mpsc::TryRecvError;
        match self.result.try_recv() {
            Ok(Ok(true)) => return Some(("Windows 命令已提交".into(), true)),
            Ok(Ok(false)) => return Some(("已关闭 Windows 菜单".into(), false)),
            Ok(Err(e)) => return Some((format!("Windows 菜单失败：{e}"), false)),
            Err(TryRecvError::Disconnected) => return Some(("Windows 菜单已退出".into(), false)),
            Err(TryRecvError::Empty) => {}
        }
        let foreground = unsafe { GetForegroundWindow() }.0 as usize;
        let owner = self.shared.owner.load(Ordering::Acquire);
        let focused = foreground == self.shared.main || (owner != 0 && foreground == owner);
        self.shared
            .gate()
            .status(Instant::now(), focused)
            .map(|s| (s.into(), false))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.gate().close();
        self.shared.restore();
    }
}

struct Handler {
    shared: Arc<Shared>,
    menu2: Option<IContextMenu2>,
    menu3: Option<IContextMenu3>,
    in_extension: Cell<bool>,
}

unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // MenuResources keeps this allocation alive until the subclass is removed.
    let handler = unsafe { &*(data as *const Handler) };
    let shared = &handler.shared;
    unsafe {
        match msg {
            WM_CLOSE => {
                shared.gate().close();
                let _ = EndMenu();
                return LRESULT(0);
            }
            WM_ACTIVATE if wp.0 & 0xffff == 0 => {
                record(Event::Shell {
                    step: Shell::LostFocus,
                    code: 0,
                });
                shared.gate().close();
                let _ = EndMenu();
            }
            WM_TIMER if wp.0 == 1 && !handler.in_extension.get() => {
                let key = shared.gate().heartbeat(Instant::now());
                if GetForegroundWindow() != hwnd || key.is_err() {
                    shared.gate().close();
                    let _ = EndMenu();
                } else if let Ok(Some(key)) = key {
                    // Only this window's own thread can post to its live menu owner.
                    if PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(key as usize), LPARAM(1))
                        .is_err()
                    {
                        shared.gate().close();
                        let _ = EndMenu();
                    }
                }
                return LRESULT(0);
            }
            WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
                if msg == WM_INITMENUPOPUP {
                    record(Event::Shell {
                        step: Shell::Submenu,
                        code: 0,
                    });
                }
                let nested = handler.in_extension.replace(true);
                let mut result = LRESULT(0);
                let handled = if let Some(menu) = &handler.menu3 {
                    menu.HandleMenuMsg2(msg, wp, lp, Some(&mut result)).is_ok()
                } else if let Some(menu) = &handler.menu2 {
                    result = LRESULT(isize::from(matches!(msg, WM_DRAWITEM | WM_MEASUREITEM)));
                    msg != WM_MENUCHAR && menu.HandleMenuMsg(msg, wp, lp).is_ok()
                } else {
                    false
                };
                handler.in_extension.set(nested);
                if handled {
                    return result;
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[derive(Default)]
struct MenuResources {
    pidls: Vec<*const ITEMIDLIST>,
    owner: HWND,
    popup: HMENU,
    handler: Option<Box<Handler>>,
}

impl Drop for MenuResources {
    fn drop(&mut self) {
        unsafe {
            if !self.owner.is_invalid() {
                let _ = KillTimer(Some(self.owner), 1);
                let _ = RemoveWindowSubclass(self.owner, Some(menu_proc), 1);
                if let Some(handler) = &self.handler {
                    handler.shared.restore();
                    handler.shared.owner.store(0, Ordering::Release);
                }
                let _ = DestroyWindow(self.owner);
            }
            if !self.popup.is_invalid() {
                let _ = DestroyMenu(self.popup);
            }
            self.handler.take();
            for pidl in &self.pidls {
                CoTaskMemFree(Some((*pidl).cast()));
            }
            CoUninitialize();
        }
    }
}

fn show(paths: &[PathBuf], shared: &Arc<Shared>) -> Result<bool> {
    unsafe {
        record(Event::Shell {
            step: Shell::Loading,
            code: 0,
        });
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
        let query = menu.QueryContextMenu(resources.popup, 0, 1, 0x7fff, 0);
        query.ok()?;
        let count = query.0 & 0xffff;
        if count == 0 || GetMenuItemCount(Some(resources.popup)) <= 0 {
            return Err(Error::new(E_FAIL, "没有可用菜单项"));
        }
        record(Event::Shell {
            step: Shell::Ready,
            code: 0,
        });
        let main = HWND(shared.main as _);
        let mut rect = RECT::default();
        GetWindowRect(main, &mut rect)?;
        let x = rect.left + (rect.right - rect.left) / 2;
        let y = rect.top + (rect.bottom - rect.top) / 2;
        let owner = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP,
            x,
            y,
            1,
            1,
            None,
            None,
            None,
            None,
        )?;
        resources.owner = owner;
        let handler = resources.handler.insert(Box::new(Handler {
            shared: shared.clone(),
            menu3: menu.cast().ok(),
            menu2: menu.cast().ok(),
            in_extension: Cell::new(false),
        }));
        if !SetWindowSubclass(
            owner,
            Some(menu_proc),
            1,
            &**handler as *const Handler as usize,
        )
        .as_bool()
            || SetTimer(Some(owner), 1, 30, None) == 0
        {
            return Err(Error::new(E_FAIL, "无法初始化菜单窗口"));
        }
        if GetForegroundWindow() != main || !shared.gate().start(Instant::now()) {
            return Ok(false);
        }
        shared.owner.store(owner.0 as usize, Ordering::Release);
        let _ = ShowWindow(owner, SW_SHOWNOACTIVATE);
        record(Event::Shell {
            step: Shell::Foreground,
            code: 0,
        });
        if !SetForegroundWindow(owner).as_bool() || GetForegroundWindow() != owner {
            return Err(Error::new(E_FAIL, "菜单未能获得焦点"));
        }
        if shared.gate().status(Instant::now(), true).is_some() {
            return Ok(false);
        }
        record(Event::Shell {
            step: Shell::Tracking,
            code: 0,
        });
        let id = TrackPopupMenu(
            resources.popup,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_CENTERALIGN | TPM_VCENTERALIGN,
            x,
            y,
            None,
            owner,
            None,
        )
        .0;
        let _ = KillTimer(Some(owner), 1);
        let focused = GetForegroundWindow() == owner;
        let offset = shared.gate().claim(Instant::now(), id, count, focused);
        let _ = RemoveWindowSubclass(owner, Some(menu_proc), 1);
        shared.restore();
        let Some(offset) = offset else {
            return Ok(false);
        };
        let invoke = CMINVOKECOMMANDINFO {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
            hwnd: owner,
            lpVerb: PCSTR(offset as *const u8),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        record(Event::Shell {
            step: Shell::Invoke,
            code: 0,
        });
        menu.InvokeCommand(&invoke)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_shell_selection_can_load_and_cancel_before_activation() {
        let dir = tempfile::tempdir().unwrap();
        let paths = [dir.path().join("菜单 A.txt"), dir.path().join("B & C.txt")];
        for path in &paths {
            std::fs::write(path, "sample").unwrap();
        }
        // Exercise PIDLs, QueryContextMenu and owner setup, never show a popup on CI.
        unsafe {
            let main = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                1280,
                800,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let shared = Arc::new(Shared {
                main: main.0 as usize,
                owner: AtomicUsize::new(0),
                gate: Mutex::new(Gate::new(Instant::now())),
            });
            shared.gate().close();
            let result = show(&paths, &shared);
            DestroyWindow(main).unwrap();
            assert!(!result.unwrap());
            assert_eq!(shared.owner.load(Ordering::Acquire), 0);
        }
        for path in paths {
            assert_eq!(std::fs::read_to_string(path).unwrap(), "sample");
        }
    }

    #[test]
    fn disconnected_worker_releases_session() {
        let (tx, result) = mpsc::channel();
        drop(tx);
        let session = Session {
            shared: Arc::new(Shared {
                main: 0,
                owner: AtomicUsize::new(0),
                gate: Mutex::new(Gate::new(Instant::now())),
            }),
            result,
        };
        assert_eq!(session.poll(), Some(("Windows 菜单已退出".into(), false)));
    }
}
