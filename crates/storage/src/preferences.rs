//! Optional update preferences. An unreadable file never blocks manual checks.
use super::*;
use serde::Deserialize;
use std::{io::Read, os::windows::fs::MetadataExt};

const NAME: &str = "update_settings.json";
const MAX_SIZE: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Beta,
}

impl Channel {
    pub fn key(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsFile {
    channel: Channel,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub channel: Channel,
    pub invalid: bool,
}

fn open(path: &Path) -> io::Result<Option<File>> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
        return Err(invalid("更新设置必须为普通文件。"));
    }
    File::open(path).map(Some)
}

fn parse(file: &mut File) -> io::Result<Channel> {
    let mut data = Vec::new();
    file.take(MAX_SIZE + 1).read_to_end(&mut data)?;
    let body = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    if data.len() as u64 > MAX_SIZE || !body.trim_ascii_start().starts_with(b"{") {
        return Err(invalid("更新渠道设置无效。"));
    }
    Ok(decode::<SettingsFile>(&data)?.channel)
}

impl Preferences {
    pub fn load(dir: &Path) -> Self {
        match open(&dir.join(NAME)).and_then(|mut f| f.as_mut().map(parse).transpose()) {
            Ok(channel) => Self {
                channel: channel.unwrap_or_default(),
                invalid: false,
            },
            Err(_) => Self {
                channel: Channel::Stable,
                invalid: true,
            },
        }
    }

    pub fn save(&mut self, dir: &Path, channel: Channel) -> io::Result<Option<PathBuf>> {
        use std::io::Seek;
        let path = dir.join(NAME);
        let mut backup = None;
        if let Some(mut file) = open(&path)? {
            match parse(&mut file) {
                Ok(current) if self.invalid || current != self.channel => {
                    return Err(invalid("更新设置已变化，请重新打开更新窗口。"));
                }
                Ok(_) => (),
                Err(_) => {
                    file.rewind()?;
                    let mut copy = Builder::new()
                        .prefix("update_settings.invalid-")
                        .suffix(".json")
                        .tempfile_in(dir)?;
                    io::copy(&mut file, &mut copy)?;
                    copy.as_file().sync_all()?;
                    backup = Some(copy.keep().map_err(|e| e.error)?.1);
                }
            }
        }
        json(&path, &SettingsFile { channel })?;
        self.channel = channel;
        self.invalid = false;
        Ok(backup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Channel::*;

    #[test]
    fn saved_channel_repair_and_failed_writes() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let path = dir.join(NAME);
        let mut prefs = Preferences::load(dir);
        assert_eq!(prefs, Preferences::default());
        assert!(!path.exists());
        assert!(prefs.save(dir, Beta)?.is_none());
        assert_eq!(Preferences::load(dir).channel, Beta);
        let guard = File::options().read(true).share_mode(1).open(&path)?;
        assert!(prefs.save(dir, Stable).is_err());
        assert_eq!(prefs.channel, Beta);
        assert_eq!(Preferences::load(dir), prefs);
        drop(guard);
        for bytes in [
            b"bad".as_slice(),
            br#"["beta"]"#,
            br#"{"channel":"dev"}"#,
            br#"{"channel":"beta","extra":1}"#,
            br#"{"channel":"stable","channel":"beta"}"#,
        ] {
            fs::write(&path, bytes)?;
            let mut prefs = Preferences::load(dir);
            assert!(prefs.invalid && prefs.channel == Stable);
            assert_eq!(fs::read(&path)?, bytes);
            let copy = prefs.save(dir, Stable)?.unwrap();
            assert_eq!(fs::read(copy)?, bytes);
            assert_eq!(Preferences::load(dir), Preferences::default());
        }
        fs::write(&path, "broken")?;
        assert!(prefs.save(dir, Beta)?.is_some());
        fs::remove_file(&path)?;
        fs::create_dir(&path)?;
        let mut prefs = Preferences::load(dir);
        assert!(prefs.save(dir, Beta).is_err());
        assert!(path.is_dir() && prefs.invalid && prefs.channel == Stable);
        Ok(())
    }
}
