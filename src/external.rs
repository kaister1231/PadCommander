use crate::{
    action::CommanderAction,
    state::{CommandMenuEntry, FileEntry, FileEntryKind},
    tasks::{TaskCompletionData, TaskOutcome, TaskReporter},
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub name: String,
    pub executable: PathBuf,
    pub extensions: Vec<String>,
    pub arguments: Vec<String>,
}

impl Program {
    pub fn parse(input: &str) -> Result<Self, String> {
        let mut fields = input.split('|');
        let name = fields.next().unwrap_or_default().trim();
        let executable = PathBuf::from(fields.next().unwrap_or_default().trim());
        let extensions: Vec<_> = fields
            .next()
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if name.is_empty() || !valid_program(&executable) || extensions.is_empty() {
            return Err(
                "名称|程序绝对路径|txt,md 或 * 或 dir|参数1|参数2（自动追加所选路径）".into(),
            );
        }
        Ok(Self {
            name: name.into(),
            executable,
            extensions,
            arguments: fields.filter(|s| !s.is_empty()).map(String::from).collect(),
        })
    }
    pub fn editor_value(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.name,
            self.executable.display(),
            self.extensions.join(","),
            self.arguments.join("|")
        )
    }
    fn accepts(&self, item: &FileEntry) -> bool {
        self.extensions.iter().any(|ext| match ext.as_str() {
            "dir" => item.kind == FileEntryKind::Directory,
            "*" => item.kind != FileEntryKind::Directory,
            _ => {
                item.kind != FileEntryKind::Directory
                    && extension(item).eq_ignore_ascii_case(ext.trim_start_matches('.'))
            }
        })
    }
}

fn valid_program(path: &Path) -> bool {
    path.is_absolute()
        && (!cfg!(windows)
            || path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe")))
}
fn extension(item: &FileEntry) -> &str {
    Path::new(&item.virtual_path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    Custom(Program),
    Notepad,
    ShellMenu,
    Open,
    Compress,
    CompressFolder,
    CompressOther,
    ExtractHere,
    ExtractFolder,
    ExtractOther,
}
impl Operation {
    pub fn label(&self) -> String {
        match self {
            Self::Custom(program) => return program.name.clone(),
            Self::Notepad => "用记事本打开",
            Self::ShellMenu => "Windows 右键菜单",
            Self::Open => "WinRAR 打开",
            Self::Compress => "WinRAR 压缩到当前目录",
            Self::CompressFolder => "WinRAR 压缩到同名文件夹",
            Self::CompressOther => "WinRAR 压缩到另一栏",
            Self::ExtractHere => "WinRAR 解压到当前目录",
            Self::ExtractFolder => "WinRAR 解压到同名文件夹",
            Self::ExtractOther => "WinRAR 解压到另一栏",
        }
        .into()
    }
}

pub fn available(items: &[FileEntry], other: &Path, programs: &[Program]) -> Vec<CommandMenuEntry> {
    if items.is_empty()
        || items
            .iter()
            .any(|item| !item.is_available_source() || !Path::new(&item.virtual_path).is_absolute())
    {
        return vec![];
    }
    let mut ops: Vec<_> = programs
        .iter()
        .filter(|p| items.iter().all(|i| p.accepts(i)))
        .cloned()
        .map(Operation::Custom)
        .collect();
    if cfg!(windows) {
        if items.iter().all(|i| i.kind != FileEntryKind::Directory) {
            ops.push(Operation::Notepad);
        }
        ops.extend([Operation::ShellMenu, Operation::Compress]);
        if items[0].kind != FileEntryKind::Directory && !extension(&items[0]).is_empty() {
            ops.push(Operation::CompressFolder);
        }
        if other.is_absolute() {
            ops.push(Operation::CompressOther);
        }
        if items.iter().all(|i| {
            i.kind != FileEntryKind::Directory
                && matches!(
                    extension(i).to_ascii_lowercase().as_str(),
                    "rar" | "zip" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "cab" | "zipx"
                )
        }) {
            ops.extend([
                Operation::Open,
                Operation::ExtractHere,
                Operation::ExtractFolder,
            ]);
            if other.is_absolute() {
                ops.push(Operation::ExtractOther);
            }
        }
    }
    ops.into_iter()
        .map(|op| CommandMenuEntry::new(op.label(), CommanderAction::External(op)))
        .collect()
}

pub fn run(
    op: Operation,
    items: Vec<FileEntry>,
    other: PathBuf,
    reporter: TaskReporter,
) -> TaskOutcome {
    let paths: Vec<PathBuf> = items
        .into_iter()
        .map(|item| PathBuf::from(item.virtual_path))
        .collect();
    let result = match op {
        Operation::Custom(p) => launch(&p, &paths),
        _ => crate::platform::run_builtin(op, &paths, &other, &reporter),
    };
    match result {
        Ok(()) => TaskOutcome::Succeeded(TaskCompletionData {
            item_count: paths.len(),
            bytes_done: 0,
        }),
        Err(error) => TaskOutcome::Failed(error),
    }
}

pub fn launch(program: &Program, paths: &[PathBuf]) -> Result<(), String> {
    if !valid_program(&program.executable) || !program.executable.is_file() {
        return Err(format!(
            "找不到可执行程序，请检查路径：{}",
            program.executable.display()
        ));
    }
    let mut child = Command::new(&program.executable)
        .args(&program.arguments)
        .args(paths)
        .spawn()
        .map_err(|e| format!("无法启动 {}：{e}", program.name))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(path: &str) -> FileEntry {
        FileEntry {
            virtual_path: path.into(),
            display_name: path.into(),
            kind: FileEntryKind::File,
            size: None,
            modified: None,
            flags: Default::default(),
        }
    }
    #[test]
    fn filters_whole_selection_and_rejects_ftp() {
        let root = std::env::current_dir().unwrap();
        let program = Program::parse(&format!(
            "阅读|{}|.txt,md|--name|参数 一",
            root.join("reader.exe").display()
        ))
        .unwrap();
        assert_eq!(program.arguments, ["--name", "参数 一"]);
        assert_eq!(Program::parse(&program.editor_value()).unwrap(), program);
        let programs = [program];
        let has_custom = |files: &[FileEntry]| {
            available(files, &root, &programs).iter().any(|entry| {
                matches!(
                    entry.action,
                    CommanderAction::External(Operation::Custom(_))
                )
            })
        };
        let a = file(root.join("中文 A.TXT").to_str().unwrap());
        let b = file(root.join("B.md").to_str().unwrap());
        assert!(has_custom(&[a.clone(), b]));
        assert!(!has_custom(&[
            a,
            file(root.join("B.exe").to_str().unwrap())
        ]));
        assert!(available(&[file("ftp://localhost/foo.txt")], &root, &programs).is_empty());
        assert!(launch(&programs[0], &[]).is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn arguments_are_literal_and_paths_are_separate() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let script = dir.join("测试 程序");
        let output = dir.join("result");
        std::fs::write(
            &script,
            "#!/bin/sh\nout=$1\nshift\nprintf '%s\\n' \"$@\" > \"$out\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let p = Program::parse(&format!(
            "test|{}|*|{}|参数 一",
            script.display(),
            output.display()
        ))
        .unwrap();
        launch(&p, &["/中文 A & B.txt".into(), "/$(echo bad).txt".into()]).unwrap();
        let expected = "参数 一\n/中文 A & B.txt\n/$(echo bad).txt\n";
        for _ in 0..100 {
            if std::fs::read_to_string(&output).unwrap_or_default() == expected {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(std::fs::read_to_string(output).unwrap(), expected);
    }
}
