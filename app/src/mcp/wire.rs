//! Same framing and domain-separated challenge/response as mcp_wire.py.
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    time::timeout,
};

pub const LIMIT: usize = 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;
const BAD: &str = "本机连接认证失败。";
const LOST: &str = "本机连接中断或超时，请检查软件状态，勿自动重试。";

pub fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "无法生成随机数。")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
pub(super) fn valid(data: &[u8]) -> bool {
    data.len() == 64
        && data
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}
pub fn path(token: &str) -> String {
    let hash = format!("{:x}", Sha256::digest(token.as_bytes()));
    format!(r"\\.\pipe\VTT-MCP-{}", &hash[..32])
}
fn mac(token: &str, context: &str, body: &[u8]) -> Hmac<Sha256> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(token.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(context.as_bytes());
    mac.update(body);
    mac
}
fn pack(token: &str, context: &str, value: &Value) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(value).map_err(|_| BAD)?;
    if body.len() > LIMIT - 66 {
        return Err("数据过大，请缩小查询范围。");
    }
    let mut line =
        format!("{:x} ", mac(token, context, &body).finalize().into_bytes()).into_bytes();
    line.extend(body);
    line.push(b'\n');
    Ok(line)
}
fn unpack(token: &str, context: &str, line: &[u8]) -> Result<Value> {
    if line.len() < 66 || line[64] != b' ' || !valid(&line[..64]) {
        return Err(BAD);
    }
    let mut tag = [0u8; 32];
    for (val, pair) in tag.iter_mut().zip(line[..64].as_chunks::<2>().0) {
        *val =
            u8::from_str_radix(std::str::from_utf8(pair).map_err(|_| BAD)?, 16).map_err(|_| BAD)?;
    }
    let body = &line[65..];
    mac(token, context, body)
        .verify_slice(&tag)
        .map_err(|_| BAD)?;
    serde_json::from_slice(body).map_err(|_| BAD)
}
struct Peer<T>(BufReader<T>);
impl<T: AsyncRead + AsyncWrite + Unpin> Peer<T> {
    async fn read(&mut self) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        (&mut self.0)
            .take(LIMIT as u64)
            .read_until(b'\n', &mut buf)
            .await
            .map_err(|_| LOST)?;
        if buf.pop() != Some(b'\n') {
            return Err(LOST);
        }
        Ok(buf)
    }
    async fn send(&mut self, data: &[u8]) -> Result<()> {
        self.0.get_mut().write_all(data).await.map_err(|_| LOST)
    }
}
pub async fn exchange(token: &str, request: Value) -> Result<Value> {
    if !valid(token.as_bytes()) {
        return Err("缺少或无效的 VTT_MCP_TOKEN，请重新复制客户端配置。");
    }
    let name = path(token);
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1500);
    // Only retry opening a busy pipe. Never replay a submitted request.
    let client = loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => break client,
            Err(e)
                if e.raw_os_error()
                    == Some(windows::Win32::Foundation::ERROR_PIPE_BUSY.0 as i32)
                    && tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            Err(_) => return Err("请启动托盘程序，启用 MCP 并检查客户端配置。"),
        }
    };
    let mut peer = Peer(BufReader::new(client));
    let nonce = random()?;
    timeout(Duration::from_secs(4), async {
        peer.send(format!("{nonce}\n").as_bytes()).await?;
        let challenge = unpack(token, &format!("hello{nonce}"), &peer.read().await?)?;
        let challenge = challenge
            .as_str()
            .filter(|s| valid(s.as_bytes()))
            .ok_or(BAD)?;
        peer.send(&pack(token, &format!("request{challenge}"), &request)?)
            .await
    })
    .await
    .map_err(|_| LOST)??;
    let line = timeout(Duration::from_secs(45), peer.read())
        .await
        .map_err(|_| LOST)??;
    let reply = unpack(token, &format!("response{nonce}"), &line)?;
    if reply.get("result").is_none() && !reply["error"].is_string() {
        return Err(BAD);
    }
    Ok(reply)
}

pub fn listen(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let mut security = vtt_platform::CurrentUserPipeSecurity::new()?;
    // SAFETY: `security` remains alive for the duration of the synchronous pipe creation call.
    unsafe {
        ServerOptions::new()
            .reject_remote_clients(true)
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(name, security.as_raw_mut())
    }
}

pub async fn serve(
    pipe: NamedPipeServer,
    token: &str,
    ask: impl AsyncFnOnce(Value) -> Value,
) -> Result<()> {
    let mut peer = Peer(BufReader::new(pipe));
    let nonce = timeout(Duration::from_secs(2), peer.read())
        .await
        .map_err(|_| LOST)??;
    if !valid(&nonce) {
        return Err(BAD);
    }
    let nonce = std::str::from_utf8(&nonce).map_err(|_| BAD)?;
    let challenge = random()?;
    peer.send(&pack(token, &format!("hello{nonce}"), &json!(challenge))?)
        .await?;
    let req = unpack(
        token,
        &format!("request{challenge}"),
        &timeout(Duration::from_secs(3), peer.read())
            .await
            .map_err(|_| LOST)??,
    )?;
    let response = ask(req).await;
    let context = format!("response{nonce}");
    let line = pack(token, &context, &response)
        .or_else(|err| pack(token, &context, &json!({"error":err})))?;
    peer.send(&line).await?;
    // Let the peer drain the response before the server handle is closed.
    let _ = timeout(Duration::from_secs(2), peer.0.read_u8()).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tampering_and_replay_are_rejected() {
        let token = random().unwrap();
        let mut frame = pack(&token, "request1", &json!({"text":"测试"})).unwrap();
        assert_eq!(frame.pop(), Some(b'\n'));
        assert_eq!(unpack(&token, "request1", &frame).unwrap()["text"], "测试");
        assert!(unpack(&token, "request2", &frame).is_err());
        assert!(unpack(&token, "response1", &frame).is_err());
        frame[0] = if frame[0] == b'0' { b'1' } else { b'0' };
        assert!(unpack(&token, "request1", &frame).is_err());
        assert!(pack(&token, "test", &json!("a".repeat(LIMIT))).is_err());
    }
}
