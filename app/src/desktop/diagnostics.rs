//! Desktop thread only. Keep client data, paths and raw errors out of both sinks.
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{self, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use windows::Win32::System::SystemInformation::GetLocalTime;

const LIMIT: u64 = 256 * 1024;
const HISTORY: usize = 100;
const NAME: &str = "diagnostics.log";

pub(super) fn input_failure(error: &str) -> &'static str {
    match error {
        "已暂停发送" => "已暂停",
        "正在输入或冷却中" => "输入或冷却中",
        "没有可用消息，请检查所选类别" => "无可用消息",
        "无畏契约不在前台，已忽略快捷键" | "前台窗口已变化" => {
            "前台窗口不匹配"
        }
        "请先松开修饰键" | "请先松开 Shift、Ctrl、Alt 和 Win" => "修饰键按下",
        "已取消输入" => "已取消输入",
        _ => "输入失败",
    }
}

#[derive(Default)]
pub(super) struct Journal {
    dir: Option<PathBuf>,
    history: VecDeque<String>,
    pub(super) failed: bool,
}

impl Journal {
    pub fn open(dir: PathBuf) -> Self {
        let mut journal = Self {
            dir: Some(dir),
            ..Self::default()
        };
        journal.event("application", "启动");
        journal
    }

    pub fn event(&mut self, source: &'static str, status: &'static str) {
        self.record(source, status, false);
    }

    pub fn mcp(&mut self, source: &'static str, status: &'static str) {
        self.record(source, status, true);
    }

    fn record(&mut self, source: &'static str, status: &'static str, mcp: bool) {
        let t = unsafe { GetLocalTime() };
        let line = format!(
            "{:02}:{:02}:{:02}   {source}   {status}",
            t.wHour, t.wMinute, t.wSecond
        );
        if let Some(dir) = &self.dir {
            let entry = format!("{:04}-{:02}-{:02} {line}\r\n", t.wYear, t.wMonth, t.wDay);
            self.failed = append(dir, entry.as_bytes()).is_err();
        }
        if mcp {
            if self.history.len() == HISTORY {
                self.history.pop_back();
            }
            self.history.push_front(line);
        }
    }

    pub fn history(&self) -> String {
        if self.history.is_empty() {
            return "本次运行还没有 MCP 记录。".into();
        }
        self.history
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    pub fn folder(&self) -> io::Result<PathBuf> {
        let dir = self.dir.as_ref().ok_or(io::Error::other("未启用日志。"))?;
        check_dir(dir)?;
        Ok(dir.clone())
    }
}

fn check_dir(dir: &Path) -> io::Result<()> {
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
        return Err(io::Error::other("日志目录不可用。"));
    }
    Ok(())
}

fn append(dir: &Path, bytes: &[u8]) -> io::Result<()> {
    if !dir.try_exists()? {
        fs::create_dir(dir)?;
    }
    check_dir(dir)?;
    let path = dir.join(NAME);
    let mut file = File::options()
        .create(true)
        .append(true)
        .custom_flags(0x00200000) // FILE_FLAG_OPEN_REPARSE_POINT
        .open(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
        return Err(io::Error::other("日志文件不可用。"));
    }
    if meta.len().saturating_add(bytes.len() as u64) > LIMIT {
        drop(file);
        let previous = dir.join("diagnostics.log.1");
        match previous.symlink_metadata() {
            Ok(m) if m.is_file() && m.file_attributes() & 0x400 == 0 => {
                fs::rename(&previous, dir.join("diagnostics.log.2"))?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(io::Error::other("旧日志不可用。")),
        }
        fs::rename(&path, previous)?;
        file = File::create_new(path)?;
    }
    file.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::catalog;

    #[test]
    fn bounded_logs_and_private_history() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("logs");
        let mut log = Journal::open(dir.clone());
        for byte in 1..=3 {
            fs::write(dir.join(NAME), vec![byte; LIMIT as usize])?;
            log.event("application", "启动");
            assert!(!log.failed);
        }
        assert_eq!(fs::read(dir.join("diagnostics.log.2"))?[0], 2);
        assert_eq!(fs::read(dir.join("diagnostics.log.1"))?[0], 3);
        assert_eq!(fs::read_dir(&dir)?.count(), 3);
        log.mcp("MCP", "已启用");
        for _ in 0..99 {
            log.mcp(catalog::known_name("get_status"), "成功");
        }
        log.mcp(catalog::known_name("secret\r\nget_status"), "未完成");
        let history = log.history();
        assert_eq!(history.lines().count(), HISTORY);
        assert!(history.lines().next().unwrap().contains("unknown"));
        assert!(!history.contains("已启用") && !history.contains("secret"));
        let contents = fs::read_to_string(dir.join(NAME))?;
        assert!(contents.contains("get_status") && !contents.contains("secret"));
        let mut broken = Journal::open(dir.join(NAME));
        broken.mcp("MCP", "已启用");
        assert!(broken.failed && broken.history().contains("已启用"));
        assert!(Journal::open(dir).history.is_empty());
        Ok(())
    }
}
