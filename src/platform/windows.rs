use std::env;
use std::path::PathBuf;
use windows_sys::Win32::Storage::FileSystem::{GetLogicalDrives, GetVolumeInformationW};
use windows_sys::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, SHFILEOPSTRUCTW, SHFileOperationW,
};

pub const ROOTS_LABEL: &str = "此电脑";
pub const SUPPORTS_SHORTCUTS: bool = true;

pub fn home_dir() -> Option<PathBuf> {
    env::var_os("USERPROFILE").map(PathBuf::from).or_else(|| {
        let drive = env::var_os("HOMEDRIVE")?;
        let path = env::var_os("HOMEPATH")?;
        let mut home = PathBuf::from(drive);
        home.push(path);
        Some(home)
    })
}

pub fn config_dir() -> PathBuf {
    env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("PadCommander-Legion-ZH")
}

pub fn logical_drive_roots() -> Vec<PathBuf> {
    // SAFETY: GetLogicalDrives takes no pointers and has no caller-side preconditions.
    let drive_mask = unsafe { GetLogicalDrives() };
    let mut roots = Vec::new();

    for index in 0..26 {
        if drive_mask & (1 << index) != 0 {
            let letter = (b'A' + index as u8) as char;
            roots.push(PathBuf::from(format!("{letter}:\\")));
        }
    }

    roots
}

pub fn get_volume_label(root: &std::path::Path) -> Option<String> {
    let root_wide: Vec<u16> = {
        use std::os::windows::ffi::OsStrExt;
        root.as_os_str().encode_wide().chain([0]).collect()
    };
    let mut name_buf = vec![0u16; 256];

    // SAFETY: root_wide is a valid NUL-terminated UTF-16 path; name_buf is a valid output buffer.
    let ok = unsafe {
        GetVolumeInformationW(
            root_wide.as_ptr(),
            name_buf.as_mut_ptr(),
            name_buf.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };

    if ok == 0 {
        return None;
    }

    let len = name_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(name_buf.len());
    if len == 0 {
        return None;
    }

    String::from_utf16(&name_buf[..len]).ok()
}

pub fn delete_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    let mut from = Vec::new();
    for path in paths {
        let mut wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
        from.append(&mut wide);
        from.push(0);
    }
    from.push(0);

    let mut operation = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: std::ptr::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };

    // SAFETY: SHFileOperationW receives a valid, double-NUL-terminated UTF-16 path list
    // that remains alive for the duration of the call, and all optional pointers are null.
    let result = unsafe { SHFileOperationW(&mut operation) };
    if result != 0 {
        return Err(format!("Recycle Bin delete failed with code {result}."));
    }
    if operation.fAnyOperationsAborted != 0 {
        return Err("Recycle Bin delete was aborted.".to_owned());
    }

    Ok(())
}

pub fn open_with_default_app(path: &std::path::Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;

    let mut file: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
    file.push(0);
    let operation: Vec<u16> = "open\0".encode_utf16().collect();

    // SAFETY: ShellExecuteW receives valid null-terminated UTF-16 strings.
    // hwnd is null (no owner window), parameters and directory are null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        )
    };

    if result as usize > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed with code {:?}.", result))
    }
}

pub fn create_shortcut(
    target_path: &std::path::Path,
    shortcut_path: &std::path::Path,
    working_directory: Option<&std::path::Path>,
    icon_path: Option<&std::path::Path>,
) -> Result<(), String> {
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize, IPersistFile,
            },
            UI::Shell::{IShellLinkW, ShellLink},
        },
        core::{Interface, PCWSTR},
    };

    struct ComApartment;

    impl ComApartment {
        fn init() -> Result<Self, String> {
            // SAFETY: Initializing COM for this thread with no reserved pointer.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
                .ok()
                .map_err(|error| format!("Cannot initialize COM: {error}"))?;
            Ok(Self)
        }
    }

    impl Drop for ComApartment {
        fn drop(&mut self) {
            // SAFETY: Balances a successful CoInitializeEx call on this thread.
            unsafe { CoUninitialize() };
        }
    }

    let _com = ComApartment::init()?;
    let target = wide_null(target_path);
    let shortcut = wide_null(shortcut_path);

    // SAFETY: CoCreateInstance is called after COM initialization and returns a typed interface.
    let shell_link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| format!("Cannot create Shell Link COM object: {error}"))?;

    // SAFETY: All PCWSTR values point to valid, NUL-terminated UTF-16 buffers alive for the call.
    unsafe {
        shell_link
            .SetPath(PCWSTR(target.as_ptr()))
            .map_err(|error| format!("Cannot set shortcut target: {error}"))?;

        if let Some(working_directory) = working_directory {
            let working_directory = wide_null(working_directory);
            shell_link
                .SetWorkingDirectory(PCWSTR(working_directory.as_ptr()))
                .map_err(|error| format!("Cannot set shortcut working directory: {error}"))?;
        }

        if let Some(icon_path) = icon_path {
            let icon_path = wide_null(icon_path);
            shell_link
                .SetIconLocation(PCWSTR(icon_path.as_ptr()), 0)
                .map_err(|error| format!("Cannot set shortcut icon: {error}"))?;
        }
    }

    let persist_file: IPersistFile = shell_link
        .cast()
        .map_err(|error| format!("Cannot access shortcut persistence API: {error}"))?;
    // SAFETY: The shortcut path buffer is valid and NUL-terminated; true allows overwrite.
    unsafe { persist_file.Save(PCWSTR(shortcut.as_ptr()), true) }
        .map_err(|error| format!("Cannot save shortcut {}: {error}", shortcut_path.display()))
}

pub(super) fn wide_null(path: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    path.as_os_str().encode_wide().chain([0]).collect()
}

pub fn get_disk_free_space(path: &std::path::Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let path_wide: Vec<u16> = wide_null(path);
    let mut free_bytes = 0u64;

    // SAFETY: GetDiskFreeSpaceExW receives a valid, NUL-terminated UTF-16 path
    // and we pass valid pointers for the output parameter.
    let result = unsafe {
        GetDiskFreeSpaceExW(
            path_wide.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut free_bytes,
        )
    };

    if result != 0 { Some(free_bytes) } else { None }
}

use crate::{
    external::{Operation, Program, launch},
    tasks::{ProgressSnapshot, TaskReporter},
};
use std::{path::Path, process::Command};

pub fn run_builtin(
    op: Operation,
    paths: &[PathBuf],
    other: &Path,
    reporter: &TaskReporter,
) -> Result<(), String> {
    if op == Operation::ShellMenu {
        return super::shell_menu::show(paths).map_err(|e| format!("无法打开 Windows 菜单：{e}"));
    }
    let executable = if op == Operation::Notepad {
        PathBuf::from(env::var_os("SystemRoot").ok_or("找不到系统目录")?)
            .join("System32/notepad.exe")
    } else {
        ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
            .iter()
            .filter_map(env::var_os)
            .map(|base| PathBuf::from(base).join("WinRAR/WinRAR.exe"))
            .find(|p| p.is_file())
            .ok_or("未找到 WinRAR，请安装到默认目录或添加自定义程序")?
    };
    if matches!(op, Operation::Notepad | Operation::Open) {
        let program = Program {
            name: op.label(),
            executable,
            arguments: vec![],
            extensions: vec![],
        };
        for path in paths {
            launch(&program, std::slice::from_ref(path))?;
        }
        return Ok(());
    }
    let first = paths.first().ok_or("未选择文件")?;
    let source = first.parent().ok_or("源目录无效")?;
    if matches!(
        op,
        Operation::Compress | Operation::CompressOther | Operation::CompressFolder
    ) {
        let directory = match op {
            Operation::CompressOther => other.to_owned(),
            _ => source.to_owned(),
        };
        if !directory.is_absolute() || !directory.is_dir() {
            return Err("压缩目录不可用".into());
        }
        let target = directory.canonicalize().map_err(|e| e.to_string())?;
        for path in paths {
            if target.starts_with(path.canonicalize().map_err(|e| e.to_string())?) {
                return Err("压缩目标不能位于所选目录内".into());
            }
        }
        let mut name = first.file_name().ok_or("无效文件名")?.to_owned();
        name.push(".rar");
        let publish_folder = op == Operation::CompressFolder;
        let destination = if publish_folder {
            first.with_extension("")
        } else {
            directory.join(&name)
        };
        if destination.exists() {
            return Err(format!("目标已存在：{}", destination.display()));
        }
        // WinRAR 'a' updates existing archives. Publish a newly built archive without replacing anything.
        let staging = tempfile::tempdir_in(&directory).map_err(|e| e.to_string())?;
        let archive = staging.path().join(name);
        let publish = if publish_folder {
            staging.path()
        } else {
            archive.as_path()
        };
        reporter.progress(ProgressSnapshot {
            current_file: Some(destination.display().to_string()),
            total_items: Some(paths.len() as u64),
            ..Default::default()
        });
        run_rar(
            Command::new(executable)
                .args(["a", "-cfg-", "-ep1", "--"])
                .arg(&archive)
                .args(paths),
        )?;
        // MoveFileW fails atomically if another process has created the destination.
        // SAFETY: Both UTF-16 buffers are NUL-terminated and live through the call.
        let moved = unsafe {
            windows_sys::Win32::Storage::FileSystem::MoveFileW(
                wide_null(publish).as_ptr(),
                wide_null(&destination).as_ptr(),
            )
        };
        if moved == 0 {
            return Err(format!(
                "无法保存压缩包：{}",
                std::io::Error::last_os_error()
            ));
        }
        return Ok(());
    }
    for (index, path) in paths.iter().enumerate() {
        let mut destination = match op {
            Operation::ExtractHere => source.to_owned(),
            Operation::ExtractOther if other.is_dir() => other.to_owned(),
            Operation::ExtractFolder => path.with_extension(""),
            _ => return Err("解压目录不可用".into()),
        };
        if !destination.is_absolute() {
            return Err("只支持本地目录".into());
        }
        destination.push("");
        reporter.progress(ProgressSnapshot {
            current_file: Some(path.display().to_string()),
            items_done: index as u64,
            total_items: Some(paths.len() as u64),
            ..Default::default()
        });
        run_rar(
            Command::new(&executable)
                .args(["x", "-cfg-", "-o-", "--"])
                .arg(path)
                .arg(destination),
        )?;
    }
    Ok(())
}

fn run_rar(command: &mut Command) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|e| format!("无法启动 WinRAR：{e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("WinRAR 操作未完成：{status}"))
    }
}

pub fn system_chinese_font() -> Option<eframe::egui::FontData> {
    let fonts = PathBuf::from(env::var_os("SystemRoot")?).join("Fonts");
    ["msyh.ttc", "simsun.ttc"]
        .into_iter()
        .find_map(|file| std::fs::read(fonts.join(file)).ok())
        .map(eframe::egui::FontData::from_owned)
}
