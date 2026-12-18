use crate::diagnostics::{Span, Stage};
use crate::{
    platform,
    state::{FileEntry, FileEntryFlags, FileEntryKind},
};

use chrono::{DateTime, Local};
use std::{
    ffi::OsStr,
    fs,
    fs::OpenOptions,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::SystemTime,
};

#[cfg(test)]
thread_local! {
    pub static PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static TEST_ROOTS: std::cell::RefCell<Option<Vec<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

pub const ROOTS_LOCATION: &str = "";

#[derive(Clone, Debug, Default)]
pub struct LocalFileSystem;

pub trait VirtualFileSystem {
    fn initial_location(&self) -> String;
    fn list_location(&self, location: &str) -> Result<Vec<FileEntry>, VfsError>;
}

impl VirtualFileSystem for LocalFileSystem {
    fn initial_location(&self) -> String {
        user_profile_location().unwrap_or_else(|| ROOTS_LOCATION.to_owned())
    }

    fn list_location(&self, location: &str) -> Result<Vec<FileEntry>, VfsError> {
        self.list_cancellable(location, &AtomicBool::new(false))
    }
}

impl LocalFileSystem {
    pub fn list_cancellable(
        &self,
        location: &str,
        cancelled: &AtomicBool,
    ) -> Result<Vec<FileEntry>, VfsError> {
        let mut span = Span::begin(Stage::Enumerate);
        if location == ROOTS_LOCATION {
            return Ok(list_drive_roots());
        }
        list_directory(Path::new(location), cancelled).inspect_err(|error| span.code = error.code())
    }
}

impl LocalFileSystem {
    pub fn create_folder(&self, parent_location: &str, name: &str) -> Result<PathBuf, VfsError> {
        let target = child_path(parent_location, name)?;
        fs::create_dir(&target).map_err(|source| VfsError::CreateDirectory {
            path: path_to_location(&target),
            source,
        })?;
        Ok(target)
    }

    pub fn create_empty_file(
        &self,
        parent_location: &str,
        name: &str,
    ) -> Result<PathBuf, VfsError> {
        let target = child_path(parent_location, name)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|source| VfsError::CreateFile {
                path: path_to_location(&target),
                source,
            })?;
        Ok(target)
    }

    pub fn rename_entry(&self, source_location: &str, new_name: &str) -> Result<PathBuf, VfsError> {
        let source_path = Path::new(source_location);
        let parent = source_path
            .parent()
            .ok_or_else(|| VfsError::InvalidOperation {
                message: format!("无法重命名 {}", location_label(source_location)),
            })?;
        let target = parent.join(new_name);
        if target.exists() {
            return Err(VfsError::Conflict {
                path: path_to_location(&target),
            });
        }

        fs::rename(source_path, &target).map_err(|source| VfsError::Rename {
            from: source_location.to_owned(),
            to: path_to_location(&target),
            source,
        })?;
        Ok(target)
    }
}

pub fn location_label(location: &str) -> &str {
    if location == ROOTS_LOCATION {
        platform::ROOTS_LABEL
    } else {
        location
    }
}

pub fn parent_location(location: &str) -> String {
    if location == ROOTS_LOCATION {
        return ROOTS_LOCATION.to_owned();
    }

    let path = Path::new(location);
    path.parent()
        .map(path_to_location)
        .unwrap_or_else(|| ROOTS_LOCATION.to_owned())
}

pub fn location_exists(location: &str) -> bool {
    if location == ROOTS_LOCATION {
        return true;
    }

    #[cfg(test)]
    PROBES.set(PROBES.get() + 1);
    Path::new(location).is_dir()
}

pub fn get_free_space(location: &str) -> Option<u64> {
    if location == ROOTS_LOCATION {
        return None;
    }
    #[cfg(test)]
    PROBES.set(PROBES.get() + 1);
    platform::get_disk_free_space(Path::new(location))
}

pub fn startup_location(saved: Option<&str>, on_demand: bool) -> String {
    // Even checking a saved folder or Documents can reconnect a mapped drive.
    if on_demand {
        return ROOTS_LOCATION.to_owned();
    }
    saved
        .filter(|location| location_exists(location))
        .map(str::to_owned)
        .unwrap_or_else(|| default_open_location(&LocalFileSystem.initial_location()))
}

pub fn default_open_location(initial_location: &str) -> String {
    user_documents_location().unwrap_or_else(|| initial_location.to_owned())
}

fn user_documents_location() -> Option<String> {
    platform::home_dir()
        .map(|home| home.join("Documents"))
        .filter(|path| path.is_dir())
        .map(|path| path_to_location(&path))
}

fn user_profile_location() -> Option<String> {
    platform::home_dir()
        .filter(|path| path.is_dir())
        .map(|path| path_to_location(&path))
}

fn list_drive_roots() -> Vec<FileEntry> {
    #[cfg(test)]
    let roots = TEST_ROOTS
        .with_borrow(Clone::clone)
        .unwrap_or_else(platform::logical_drive_roots);
    #[cfg(not(test))]
    let roots = platform::logical_drive_roots();
    roots
        .into_iter()
        .map(|root| FileEntry {
            display_name: path_to_location(&root),
            virtual_path: path_to_location(&root),
            kind: FileEntryKind::Drive,
            size: None,
            modified: None,
            flags: FileEntryFlags::default(),
        })
        .collect()
}

fn list_directory(path: &Path, cancelled: &AtomicBool) -> Result<Vec<FileEntry>, VfsError> {
    let mut entries = Vec::new();

    if let Some(parent) = path.parent() {
        entries.push(FileEntry {
            display_name: "..".to_owned(),
            virtual_path: path_to_location(parent),
            kind: FileEntryKind::Parent,
            size: None,
            modified: None,
            flags: FileEntryFlags::default(),
        });
    } else {
        entries.push(FileEntry {
            display_name: "..".to_owned(),
            virtual_path: ROOTS_LOCATION.to_owned(),
            kind: FileEntryKind::Parent,
            size: None,
            modified: None,
            flags: FileEntryFlags::default(),
        });
    }

    #[cfg(test)]
    PROBES.set(PROBES.get() + 1);
    let mut directory = fs::read_dir(path).map_err(|source| VfsError::ReadDirectory {
        location: path_to_location(path),
        source,
    })?;
    while !cancelled.load(Ordering::Acquire) {
        let Some(entry) = directory.next() else { break };
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let entry = entry.map_err(|source| VfsError::ReadDirectoryEntry {
            location: path_to_location(path),
            source,
        })?;
        let metadata = entry.metadata().ok();
        let file_type = metadata
            .as_ref()
            .map(|metadata| entry_kind_from_path_metadata(&entry.path(), metadata))
            .unwrap_or(FileEntryKind::Unknown);
        let size = metadata
            .as_ref()
            .filter(|_| matches!(file_type, FileEntryKind::File | FileEntryKind::Archive))
            .map(|metadata| metadata.len());
        let modified = metadata
            .as_ref()
            .and_then(|metadata| metadata.modified().ok());
        let flags = metadata
            .as_ref()
            .map(|metadata| flags_from_metadata(&entry.file_name(), metadata))
            .unwrap_or_default();

        entries.push(FileEntry {
            display_name: entry.file_name().to_string_lossy().to_string(),
            virtual_path: path_to_location(&entry.path()),
            kind: file_type,
            size,
            modified,
            flags,
        });
    }

    let _sort = Span::begin(Stage::Sort);
    sort_entries(&mut entries);
    Ok(entries)
}

fn entry_kind_from_path_metadata(path: &Path, metadata: &fs::Metadata) -> FileEntryKind {
    if metadata.is_dir() {
        FileEntryKind::Directory
    } else if is_archive_path(path) {
        FileEntryKind::Archive
    } else if metadata.is_file() {
        FileEntryKind::File
    } else {
        FileEntryKind::Unknown
    }
}

fn is_archive_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "7z" | "bz2" | "gz" | "rar" | "tar" | "xz" | "zip"
            )
        })
        .unwrap_or(false)
}

#[cfg_attr(windows, allow(unused_variables))]
fn flags_from_metadata(name: &OsStr, metadata: &fs::Metadata) -> FileEntryFlags {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;

        let attributes = metadata.file_attributes();
        FileEntryFlags {
            hidden: attributes & FILE_ATTRIBUTE_HIDDEN != 0,
            read_only: attributes & FILE_ATTRIBUTE_READONLY != 0,
        }
    }

    #[cfg(not(windows))]
    {
        FileEntryFlags {
            hidden: name.as_encoded_bytes().starts_with(b"."),
            read_only: metadata.permissions().readonly(),
        }
    }
}

fn sort_entries(entries: &mut [FileEntry]) {
    entries.sort_by(|left, right| {
        entry_sort_group(left)
            .cmp(&entry_sort_group(right))
            .then_with(|| {
                left.display_name
                    .to_lowercase()
                    .cmp(&right.display_name.to_lowercase())
            })
    });
}

fn entry_sort_group(entry: &FileEntry) -> u8 {
    match entry.kind {
        FileEntryKind::Parent => 0,
        FileEntryKind::Drive => 1,
        FileEntryKind::Directory => 2,
        FileEntryKind::Archive
        | FileEntryKind::File
        | FileEntryKind::FtpItem
        | FileEntryKind::Unknown => 3,
    }
}

fn path_to_location(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

fn child_path(parent_location: &str, name: &str) -> Result<PathBuf, VfsError> {
    if parent_location == ROOTS_LOCATION {
        return Err(VfsError::InvalidOperation {
            message: "请先选择驱动器或目录".to_owned(),
        });
    }

    Ok(Path::new(parent_location).join(name))
}

#[derive(Debug)]
pub enum VfsError {
    ReadDirectory {
        location: String,
        source: io::Error,
    },
    ReadDirectoryEntry {
        location: String,
        source: io::Error,
    },
    CreateDirectory {
        path: String,
        source: io::Error,
    },
    CreateFile {
        path: String,
        source: io::Error,
    },
    Rename {
        from: String,
        to: String,
        source: io::Error,
    },
    Conflict {
        path: String,
    },
    InvalidOperation {
        message: String,
    },
    Delete {
        message: String,
    },
}

impl VfsError {
    pub fn code(&self) -> i32 {
        match self {
            Self::ReadDirectory { source, .. } | Self::ReadDirectoryEntry { source, .. } => {
                source.raw_os_error().unwrap_or(-1)
            }
            _ => -1,
        }
    }
    pub fn user_message(&self) -> String {
        match self {
            VfsError::ReadDirectory { location, source }
            | VfsError::ReadDirectoryEntry { location, source } => {
                format!("无法读取 {}：{source}", location_label(location))
            }
            VfsError::CreateDirectory { path, source } => {
                format!("无法创建文件夹 {}：{source}", location_label(path))
            }
            VfsError::CreateFile { path, source } => {
                format!("无法创建文件 {}：{source}", location_label(path))
            }
            VfsError::Rename { from, to, source } => {
                format!(
                    "无法将 {} 重命名为 {}：{source}",
                    location_label(from),
                    location_label(to)
                )
            }
            VfsError::Conflict { path } => format!("{} 已存在。", location_label(path)),
            VfsError::InvalidOperation { message } | VfsError::Delete { message } => {
                message.clone()
            }
        }
    }
}

pub fn delete_paths_to_recycle_bin(paths: &[PathBuf]) -> Result<(), VfsError> {
    if paths.is_empty() {
        return Err(VfsError::InvalidOperation {
            message: "请选择要删除的项目".to_owned(),
        });
    }

    platform::delete_to_recycle_bin(paths).map_err(|message| VfsError::Delete { message })
}

pub fn delete_paths_permanently(paths: &[PathBuf]) -> Result<(), VfsError> {
    if paths.is_empty() {
        return Err(VfsError::InvalidOperation {
            message: "请选择要删除的项目".to_owned(),
        });
    }

    for path in paths {
        delete_path_permanently(path)?;
    }

    Ok(())
}

fn delete_path_permanently(path: &Path) -> Result<(), VfsError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| VfsError::Delete {
        message: format!("删除前无法检查 {}：{source}", path.display()),
    })?;

    if metadata.is_dir() {
        fs::remove_dir_all(path).map_err(|source| VfsError::Delete {
            message: format!("无法永久删除 {}：{source}", path.display()),
        })
    } else {
        fs::remove_file(path).map_err(|source| VfsError::Delete {
            message: format!("无法永久删除 {}：{source}", path.display()),
        })
    }
}

pub fn modified_label(modified: Option<SystemTime>) -> String {
    let Some(modified) = modified else {
        return "-".to_owned();
    };

    DateTime::<Local>::from(modified)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: FileEntryKind) -> FileEntry {
        FileEntry {
            display_name: name.to_owned(),
            virtual_path: name.to_owned(),
            kind,
            size: None,
            modified: None,
            flags: FileEntryFlags::default(),
        }
    }

    #[test]
    fn sort_places_parent_then_directories_then_files_case_insensitive() {
        let mut entries = vec![
            entry("z-file.txt", FileEntryKind::File),
            entry("beta", FileEntryKind::Directory),
            entry("Alpha.txt", FileEntryKind::File),
            entry("..", FileEntryKind::Parent),
            entry("alpha", FileEntryKind::Directory),
        ];

        let _sort = Span::begin(Stage::Sort);
        sort_entries(&mut entries);

        let names: Vec<_> = entries
            .iter()
            .map(|entry| entry.display_name.as_str())
            .collect();
        assert_eq!(names, ["..", "alpha", "beta", "Alpha.txt", "z-file.txt"]);
    }

    #[test]
    fn location_exists_returns_true_for_roots_location() {
        assert!(location_exists(ROOTS_LOCATION));
    }

    #[cfg(windows)]
    #[test]
    fn default_open_location_uses_documents_folder_when_available() {
        let temp_home = std::env::temp_dir().join("pad_commander_test_home");
        let documents = temp_home.join("Documents");
        std::fs::create_dir_all(&documents).expect("create documents folder");

        let original_userprofile = std::env::var_os("USERPROFILE");
        unsafe { std::env::set_var("USERPROFILE", &temp_home) };

        let default_location = default_open_location("C:\\");

        if let Some(original) = original_userprofile {
            unsafe { std::env::set_var("USERPROFILE", original) };
        } else {
            unsafe { std::env::remove_var("USERPROFILE") };
        }

        assert_eq!(default_location, documents.to_string_lossy());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn default_open_location_uses_home_documents_folder_on_linux() {
        let temp_home = std::env::temp_dir().join("pad_commander_test_linux_home");
        let documents = temp_home.join("Documents");
        std::fs::create_dir_all(&documents).expect("create documents folder");

        let original_home = std::env::var_os("HOME");
        unsafe { std::env::set_var("HOME", &temp_home) };

        let default_location = default_open_location("/");

        if let Some(original) = original_home {
            unsafe { std::env::set_var("HOME", original) };
        } else {
            unsafe { std::env::remove_var("HOME") };
        }

        assert_eq!(default_location, documents.to_string_lossy());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn dot_files_are_hidden_on_linux() {
        let metadata = std::fs::metadata(std::env::temp_dir()).expect("temp dir metadata");

        assert!(flags_from_metadata(OsStr::new(".config"), &metadata).hidden);
        assert!(!flags_from_metadata(OsStr::new("Documents"), &metadata).hidden);
    }
}
