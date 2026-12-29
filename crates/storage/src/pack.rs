use super::{atomic, invalid};
use std::{
    io::{self, Read, Write},
    path::Path,
};
use vtt_core::{MAX_PACK_BYTES, Pack};

pub fn read_pack(mut input: impl Read, cancel: impl Fn() -> bool) -> io::Result<Pack> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        if cancel() {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if raw.len() + n > MAX_PACK_BYTES {
            return Err(invalid("语录包文件不能超过 1 MiB"));
        }
        raw.extend_from_slice(&buf[..n]);
    }
    read_pack_bytes(&raw)
}

pub fn read_pack_bytes(data: &[u8]) -> io::Result<Pack> {
    if data.len() > MAX_PACK_BYTES {
        return Err(invalid("语录包文件不能超过 1 MiB"));
    }
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let pack: Pack = serde_json::from_slice(data).map_err(invalid)?;
    pack.validate().map_err(invalid)?;
    Ok(pack)
}

pub fn write_pack(path: &Path, pack: &Pack) -> io::Result<()> {
    pack.validate().map_err(invalid)?;
    atomic(path, |file| {
        serde_json::to_writer_pretty(&mut *file, pack).map_err(invalid)?;
        file.write_all(b"\n")
    })
}
