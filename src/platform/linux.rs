use crate::diagnostics::{Span, Stage};
use std::{
    env,
    ffi::CString,
    fs,
    mem::MaybeUninit,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
};

pub const ROOTS_LABEL: &str = "设备";
pub const SUPPORTS_SHORTCUTS: bool = false;

pub fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

pub fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|home| home.join(".config")))
        .unwrap_or_else(env::temp_dir)
        .join("PadCommander-Legion-ZH")
}

pub fn logical_drive_roots() -> Vec<PathBuf> {
    let _drives = Span::begin(Stage::Drives);
    let mut roots = vec![PathBuf::from("/")];
    roots.extend(home_dir());

    // Removable media mounts: udisks uses /run/media/$USER (SteamOS SD cards land here),
    // Debian-based distros use /media/$USER, and manual mounts go under /mnt.
    let user = env::var_os("USER").unwrap_or_default();
    for mount_parent in [
        Path::new("/run/media").join(&user),
        Path::new("/media").join(&user),
        PathBuf::from("/mnt"),
    ] {
        let Ok(entries) = fs::read_dir(&mount_parent) else {
            continue;
        };
        roots.extend(
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir()),
        );
    }

    roots
}

pub fn delete_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    trash::delete_all(paths).map_err(|error| format!("Move to Trash failed: {error}"))
}

pub fn open_with_default_app(path: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("xdg-open failed: {error}"))
}

pub fn create_shortcut(
    _target_path: &Path,
    _shortcut_path: &Path,
    _working_directory: Option<&Path>,
    _icon_path: Option<&Path>,
) -> Result<(), String> {
    Err("Shortcuts are only supported on Windows.".to_owned())
}

pub fn get_disk_free_space(path: &Path) -> Option<u64> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut disk = Span::begin(Stage::DiskSpace);
    let mut stats = MaybeUninit::<libc::statvfs>::uninit();

    // SAFETY: path is a valid NUL-terminated C string and stats points to writable memory
    // large enough for a statvfs struct.
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        disk.error(&std::io::Error::last_os_error());
        return None;
    }

    // SAFETY: statvfs returned 0, so it fully initialized stats.
    let stats = unsafe { stats.assume_init() };
    Some(stats.f_bavail.saturating_mul(stats.f_frsize))
}

pub fn run_builtin(
    _: crate::external::Operation,
    _: &[PathBuf],
    _: &std::path::Path,
    _: &crate::tasks::TaskReporter,
) -> Result<(), String> {
    Err("此操作仅支持 Windows".into())
}

pub fn system_chinese_font() -> Option<eframe::egui::FontData> {
    let bytes = std::fs::read("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc").ok()?;
    let mut font = eframe::egui::FontData::from_owned(bytes);
    font.index = 2;
    Some(font)
}
