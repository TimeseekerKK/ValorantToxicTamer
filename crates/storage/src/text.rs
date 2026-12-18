use super::{atomic, invalid};
use std::{
    collections::HashSet,
    io::{self, BufWriter, Read, Write},
    path::Path,
};
use vtt_core::{ALL, Library, validate_message};

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_LINES: usize = 20_000;

#[derive(Debug)]
pub struct Import {
    rows: Vec<(String, bool)>,
    duplicates: usize,
}

impl Import {
    pub fn count(&self, skip: bool) -> usize {
        self.rows.len() - if skip { self.duplicates } else { 0 }
    }

    pub fn preview(&self) -> impl Iterator<Item = (&str, bool)> {
        self.rows
            .iter()
            .map(|(line, duplicate)| (line.as_str(), *duplicate))
    }

    pub fn into_messages(self, skip: bool) -> Vec<String> {
        self.rows
            .into_iter()
            .filter_map(|(line, duplicate)| (!skip || !duplicate).then_some(line))
            .collect()
    }
}

pub fn import_txt(
    mut input: impl Read,
    library: &Library,
    cancel: impl Fn() -> bool,
) -> io::Result<Import> {
    let mut raw = Vec::new();
    let mut buf = [0; 65536];
    let check = || {
        if cancel() {
            Err(io::Error::from(io::ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    };
    loop {
        check()?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if raw.len() + n > MAX_BYTES {
            return Err(invalid("TXT 文件不能超过 8 MiB"));
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let contents = match std::str::from_utf8(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw)) {
        Ok(s) => std::borrow::Cow::Borrowed(s),
        Err(_) => encoding_rs::GB18030
            .decode_without_bom_handling_and_without_replacement(&raw)
            .ok_or_else(|| invalid("无法识别文本编码"))?,
    };
    let mut seen = HashSet::with_capacity(library.messages.len());
    for message in &library.messages {
        check()?;
        seen.insert(message.text.as_str());
    }
    let mut preview = Import {
        rows: vec![],
        duplicates: 0,
    };
    for line in contents.split([
        '\r', '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        check()?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if preview.rows.len() >= MAX_LINES {
            return Err(invalid("单次最多导入 20000 条消息"));
        }
        validate_message(line).map_err(invalid)?;
        let duplicate = !seen.insert(line);
        preview.duplicates += usize::from(duplicate);
        preview.rows.push((line.into(), duplicate));
    }
    if preview.rows.is_empty() {
        return Err(invalid("TXT 文件中没有非空消息"));
    }
    Ok(preview)
}

pub fn export_txt(path: &Path, library: &Library, category: &str) -> io::Result<()> {
    library.validate().map_err(invalid)?;
    if library.category_name(category).is_none() {
        return Err(invalid("类别不存在"));
    }
    write_txt(
        path,
        library
            .messages
            .iter()
            .filter(|m| category == ALL || m.category == category)
            .map(|m| m.text.as_str()),
    )
}

/// A selection always follows library order, even after toggling rows individually.
pub fn export_rows(path: &Path, library: &Library, rows: &[usize]) -> io::Result<()> {
    library.validate().map_err(invalid)?;
    if rows.is_empty()
        || rows.last().is_some_and(|&i| i >= library.messages.len())
        || rows.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(invalid("没有可导出的消息或选择已失效"));
    }
    write_txt(
        path,
        rows.iter().map(|&row| library.messages[row].text.as_str()),
    )
}

fn write_txt<'a>(path: &Path, lines: impl Iterator<Item = &'a str>) -> io::Result<()> {
    atomic(path, |file| {
        let mut out = BufWriter::new(file);
        out.write_all(b"\xef\xbb\xbf")?;
        for line in lines {
            write!(out, "{line}\r\n")?;
        }
        out.flush()
    })
}
