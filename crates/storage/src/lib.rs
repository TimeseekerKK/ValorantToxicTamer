#![forbid(unsafe_code)]
pub mod migration;
mod pack;
pub mod preferences;
pub mod snapshots;
mod text;
pub use pack::{read_pack, read_pack_bytes, write_pack};
use serde::{Serialize, de::DeserializeOwned};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
use tempfile::{Builder, NamedTempFile};
pub use text::{Import, MAX_BYTES, MAX_LINES, export_rows, export_txt, import_txt};
use vtt_core::*;

pub const DESKTOP_SNAPSHOT_LIMIT: usize = 10;

fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn decode<T: DeserializeOwned>(data: &[u8]) -> io::Result<T> {
    serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data)).map_err(invalid)
}

pub fn settings(data: &[u8]) -> io::Result<Settings> {
    let config: Settings = decode(data)?;
    config.validate().map_err(invalid)?;
    Ok(config)
}
pub fn wheel_settings(data: &[u8]) -> io::Result<WheelSettings> {
    let config: WheelSettings = decode(data)?;
    config.validate().map_err(invalid)?;
    Ok(config)
}

pub fn read_library(data: &[u8]) -> io::Result<(Library, bool)> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let legacy = data.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'[');
    let library = if legacy {
        let entries: Vec<String> = serde_json::from_slice(data).map_err(invalid)?;
        Library {
            messages: entries
                .into_iter()
                .map(|text| Message {
                    text,
                    category: UNCATEGORIZED.into(),
                })
                .collect(),
            ..Library::default()
        }
    } else {
        serde_json::from_slice(data).map_err(invalid)?
    };
    library.validate().map_err(invalid)?;
    Ok((library, legacy))
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
pub fn atomic(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let mut temp = NamedTempFile::new_in(parent(path))?;
    write(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    atomic(path, |file| {
        serde_json::to_writer_pretty(&mut *file, value).map_err(invalid)?;
        file.write_all(b"\n")
    })
}

pub fn save_settings(path: &Path, config: &Settings) -> io::Result<()> {
    config.validate().map_err(invalid)?;
    if path.try_exists()? {
        settings(&fs::read(path)?)?;
    }
    json(path, config)
}
pub fn save_wheel(path: &Path, config: &WheelSettings) -> io::Result<()> {
    config.validate().map_err(invalid)?;
    if path.try_exists()? {
        wheel_settings(&fs::read(path)?)?;
    }
    json(path, config)
}

pub fn export_library(path: &Path, library: &Library) -> io::Result<()> {
    library.validate().map_err(invalid)?;
    json(path, library)
}

pub struct Store {
    file: LibraryFile,
    session: Session,
}

pub struct LibraryFile {
    _lock: File,
    path: PathBuf,
    original: Option<Vec<u8>>,
    legacy: bool,
}

impl Store {
    pub fn open(path: &Path) -> io::Result<Self> {
        // Qt uses the same filename. Never break an existing lock, including
        // one left by an older build. Windows closes our handle on process exit.
        let lock = migration::lock(&parent(path).join("application.lock"))?;
        let (original, library, legacy) = match fs::read(path) {
            Ok(data) => {
                let (lib, old) = read_library(&data)?;
                (Some(data), lib, old)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (None, Library::default(), false),
            Err(e) => return Err(e),
        };
        Ok(Self {
            file: LibraryFile {
                _lock: lock,
                path: path.into(),
                original,
                legacy,
            },
            session: Session::new(library).map_err(invalid)?,
        })
    }
    pub fn into_parts(self) -> (Session, LibraryFile) {
        (self.session, self.file)
    }
    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn select(&mut self, ids: &[String]) -> Result<(), &'static str> {
        self.session.select(ids)
    }
    pub fn advance(&mut self) -> Option<usize> {
        self.session.advance()
    }

    pub fn commit(&mut self, change: Change) -> io::Result<Option<PathBuf>> {
        self.file.commit(&mut self.session, change)
    }
}

impl LibraryFile {
    pub fn commit(&mut self, session: &mut Session, change: Change) -> io::Result<Option<PathBuf>> {
        self.commit_inner(session, change, false)
    }

    pub fn commit_mcp(
        &mut self,
        session: &mut Session,
        change: Change,
    ) -> io::Result<Option<String>> {
        let Some(path) = self.commit_inner(session, change, true)? else {
            return Ok(None);
        };
        let id = path.file_stem().unwrap().to_string_lossy().into_owned();
        // Cleanup failure must not report an already committed mutation as failed.
        snapshots::trim(parent(&self.path), &id);
        Ok(Some(id))
    }

    fn commit_inner(
        &mut self,
        session: &mut Session,
        change: Change,
        mcp: bool,
    ) -> io::Result<Option<PathBuf>> {
        let snapshot_tag = match &change {
            Change::Restore(_) => Some("before-restore"),
            Change::Clear(_) => Some("before-clear"),
            Change::ImportPack { .. } => Some("before-import-pack"),
            _ if self.legacy => Some("legacy"),
            _ => None,
        };
        let mut backup = None;
        session.apply_with_previous(change, |previous, candidate| {
            let bytes = match fs::read(&self.path) {
                Ok(data) => Some(data),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
            if bytes != self.original || (bytes.is_none() && !previous.messages.is_empty()) {
                return Err(invalid("磁盘文件已变化，请重新加载"));
            }
            if mcp {
                backup = Some(snapshots::save(parent(&self.path), previous, "auto")?);
            } else if let (Some(source), Some(tag)) = (bytes, snapshot_tag) {
                let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
                let mut snapshot = Builder::new()
                    .prefix(&format!("{stem}.{tag}-"))
                    .rand_bytes(16)
                    .suffix(".json")
                    .tempfile_in(parent(&self.path))?;
                snapshot.write_all(&source)?;
                snapshot.as_file().sync_all()?;
                backup = Some(snapshot.keep().map_err(|e| e.error)?.1);
            }
            let mut output = serde_json::to_vec_pretty(candidate).map_err(invalid)?;
            output.push(b'\n');
            atomic(&self.path, |f| f.write_all(&output))?;
            self.original = Some(output);
            self.legacy = false;
            Ok(())
        })?;
        if !mcp
            && matches!(
                snapshot_tag,
                Some("before-restore" | "before-clear" | "before-import-pack")
            )
            && let Some(newest) = backup.as_deref()
        {
            let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
            // Cleanup failure must not report an already committed mutation as failed.
            trim_desktop_snapshots(parent(&self.path), &stem, newest);
        }
        Ok(backup)
    }
}

fn is_desktop_auto_snapshot(name: &str, stem: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(stem)
        .and_then(|s| s.strip_prefix('.'))
        .and_then(|s| s.strip_suffix(".json"))
    else {
        return false;
    };
    ["before-restore-", "before-clear-", "before-import-pack-"]
        .iter()
        .any(|prefix| {
            rest.strip_prefix(prefix)
                .is_some_and(|suffix| !suffix.is_empty())
        })
}

fn trim_desktop_snapshots(dir: &Path, stem: &str, newest: &Path) {
    const REPARSE_POINT: u32 = 0x400;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let newest_name = newest.file_name();
    let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if Some(name.as_os_str()) == newest_name {
            continue;
        }
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !is_desktop_auto_snapshot(name_str, stem) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 {
            continue;
        }
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        candidates.push((modified, entry.path()));
    }
    candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, path) in candidates
        .into_iter()
        .skip(DESKTOP_SNAPSHOT_LIMIT.saturating_sub(1))
    {
        let _ = fs::remove_file(path);
    }
}
