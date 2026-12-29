//! Authenticated local named-pipe bridge between the resident daemon and `--ui`.
use super::*;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    process::{Child, Command},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::windows::named_pipe::ServerOptions,
    runtime,
    sync::{mpsc as tokio_mpsc, oneshot},
    time::timeout,
};
use vtt_core::{ALL, Category, Change, Message, UNCATEGORIZED, WheelSettings, validate_message};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};

pub(super) const UI_REQUEST: u32 = 0x8012;
pub(super) const UI_CLOSED: u32 = 0x8013;
pub(super) const UI_NATIVE: u32 = 0x8014;
const LIMIT: usize = 2 * 1024 * 1024;

pub(super) struct UiCall {
    pub method: String,
    pub params: Value,
    pub reply: oneshot::Sender<Value>,
}

static NEXT_UI_ID: AtomicUsize = AtomicUsize::new(1);

fn next_ui_id() -> usize {
    loop {
        let id = NEXT_UI_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

pub(super) struct UiHost {
    id: usize,
    child: Child,
    inbox: mpsc::Receiver<UiCall>,
    events: tokio_mpsc::UnboundedSender<String>,
    stop: StopSignal,
    worker: Option<thread::JoinHandle<()>>,
    connected: Arc<AtomicBool>,
}

impl Drop for UiHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn random_hex(bytes_len: usize) -> std::io::Result<String> {
    let mut bytes = vec![0u8; bytes_len];
    getrandom::fill(&mut bytes).map_err(|_| std::io::Error::other("无法生成随机数"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

async fn read_line_limited<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let n = reader
        .take(LIMIT as u64)
        .read_until(b'\n', &mut buf)
        .await
        .ok()?;
    if n == 0 || buf.pop() != Some(b'\n') {
        return None;
    }
    Some(buf)
}

async fn verify_hello<R: AsyncRead + Unpin>(reader: &mut BufReader<R>, token: &str) -> bool {
    let Ok(Some(line)) = timeout(Duration::from_secs(5), read_line_limited(reader)).await else {
        return false;
    };
    let Ok(msg) = serde_json::from_slice::<Value>(&line) else {
        return false;
    };
    msg.get("hello").and_then(Value::as_str) == Some(token)
}

#[derive(Clone)]
struct StopSignal {
    flag: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
}

impl StopSignal {
    fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }
    fn trigger(&self) {
        self.flag.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }
    fn is_stopped(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
    async fn wait(&self) {
        if !self.is_stopped() {
            self.notify.notified().await;
        }
    }
}

async fn serve_pipe<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    pipe: S,
    token: &str,
    connected: Arc<AtomicBool>,
    inbox_tx: mpsc::SyncSender<UiCall>,
    mut event_rx: tokio_mpsc::UnboundedReceiver<String>,
    stop: StopSignal,
    owner: usize,
) {
    let (read_half, mut write_half) = tokio::io::split(pipe);
    let mut reader = BufReader::new(read_half);
    if !verify_hello(&mut reader, token).await {
        return;
    }
    connected.store(true, Ordering::Release);
    let (out_tx, mut out_rx) = tokio_mpsc::unbounded_channel::<String>();
    let event_forwarder = out_tx.clone();
    let event_task = tokio::spawn(async move {
        while let Some(ev) = event_rx.recv().await {
            if event_forwarder.send(ev).is_err() {
                break;
            }
        }
    });
    let writer_task = tokio::spawn(async move {
        while let Some(text) = out_rx.recv().await {
            if write_half.write_all(text.as_bytes()).await.is_err() {
                break;
            }
        }
    });

    let reader_tx = out_tx.clone();
    let mut reader_task = tokio::spawn(async move {
        while let Some(bytes) = read_line_limited(&mut reader).await {
            let Ok(req) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            let Some(method) = req.get("method").and_then(Value::as_str).map(str::to_owned) else {
                let _ = reader_tx.send(format!(
                    "{}\n",
                    json!({"id": id, "ok": false, "error": "缺少 method"})
                ));
                continue;
            };
            let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
            let (reply_tx, reply_rx) = oneshot::channel();
            if inbox_tx
                .try_send(UiCall {
                    method,
                    params,
                    reply: reply_tx,
                })
                .is_err()
                || unsafe { PostMessageW(Some(HWND(owner as _)), UI_REQUEST, WPARAM(0), LPARAM(0)) }
                    .is_err()
            {
                let _ = reader_tx.send(format!(
                    "{}\n",
                    json!({"id": id, "ok": false, "error": "桌面程序忙"})
                ));
                continue;
            }
            let out = reader_tx.clone();
            tokio::spawn(async move {
                let payload = reply_rx
                    .await
                    .unwrap_or_else(|_| json!({"ok": false, "error": "请求已取消"}));
                let envelope = match payload {
                    Value::Object(mut map) => {
                        map.insert("id".into(), id);
                        Value::Object(map)
                    }
                    other => json!({"id": id, "ok": true, "result": other}),
                };
                if let Ok(mut text) = serde_json::to_string(&envelope) {
                    text.push('\n');
                    let _ = out.send(text);
                }
            });
        }
    });

    let (done_tx, mut done_rx) = tokio_mpsc::channel::<bool>(2);
    let stop_tx_done = done_tx.clone();
    let stop_task = tokio::spawn(async move {
        stop.wait().await;
        let _ = stop_tx_done.send(false).await;
    });
    let reader_abort = reader_task.abort_handle();
    let reader_waiter = tokio::spawn(async move {
        let _ = (&mut reader_task).await;
        let _ = done_tx.send(true).await;
    });
    let reader_ended = done_rx.recv().await.unwrap_or(true);
    if !reader_ended {
        let _ = timeout(Duration::from_millis(120), done_rx.recv()).await;
    }
    stop_task.abort();
    reader_abort.abort();
    reader_waiter.abort();
    let _ = stop_task.await;
    let _ = reader_waiter.await;
    event_task.abort();
    drop(out_tx);
    let _ = writer_task.await;
}

impl UiHost {
    pub fn open(hwnd: HWND, panel: Option<&str>) -> Result<Self> {
        let id = next_ui_id();
        let token = random_hex(32)?;
        let suffix = random_hex(8)?;
        let pipe_name = format!(r"\\.\pipe\VTT-UI-{suffix}");
        let rt = runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let server = {
            let _guard = rt.enter();
            let mut security = vtt_platform::CurrentUserPipeSecurity::new()?;
            // SAFETY: `security` remains alive for the synchronous pipe creation call.
            unsafe {
                ServerOptions::new()
                    .reject_remote_clients(true)
                    .first_pipe_instance(true)
                    .create_with_security_attributes_raw(&pipe_name, security.as_raw_mut())?
            }
        };
        let exe = std::env::current_exe()?;
        let mut cmd = Command::new(exe);
        cmd.arg("--ui")
            .env("VTT_UI_PIPE", &pipe_name)
            .env("VTT_UI_TOKEN", &token)
            .env(
                "VTT_UI_FOCUS_SEARCH",
                if panel == Some("search") { "1" } else { "0" },
            );
        if let Some(p) = panel
            && p != "search"
        {
            cmd.env("VTT_UI_OPEN_PANEL", p);
        }
        let child = cmd.spawn()?;
        let (inbox_tx, inbox) = mpsc::sync_channel(64);
        let (event_tx, event_rx) = tokio_mpsc::unbounded_channel();
        let stop = StopSignal::new();
        let stop_worker = stop.clone();
        let connected = Arc::new(AtomicBool::new(false));
        let connected_worker = Arc::clone(&connected);
        let owner = hwnd.0 as usize;

        let worker = thread::Builder::new()
            .name("vtt-ui-bridge".into())
            .spawn(move || {
                rt.block_on(async move {
                    let (conn_tx, mut conn_rx) = tokio_mpsc::channel(2);
                    let stop_conn_tx = conn_tx.clone();
                    let stop_watch_sig = stop_worker.clone();
                    let stop_watch = tokio::spawn(async move {
                        stop_watch_sig.wait().await;
                        let _ = stop_conn_tx.send(None).await;
                    });
                    let connect_task = tokio::spawn(async move {
                        let connected_ok = timeout(Duration::from_secs(8), server.connect())
                            .await
                            .is_ok_and(|res| res.is_ok());
                        let _ = conn_tx.send(connected_ok.then_some(server)).await;
                    });
                    let server = conn_rx.recv().await.flatten();
                    stop_watch.abort();
                    connect_task.abort();
                    let _ = stop_watch.await;
                    let _ = connect_task.await;
                    if let Some(server) = server
                        && !stop_worker.is_stopped()
                    {
                        serve_pipe(
                            server,
                            &token,
                            connected_worker,
                            inbox_tx,
                            event_rx,
                            stop_worker,
                            owner,
                        )
                        .await;
                    }
                    unsafe {
                        let _ =
                            PostMessageW(Some(HWND(owner as _)), UI_CLOSED, WPARAM(id), LPARAM(0));
                    }
                });
            })?;

        Ok(Self {
            id,
            child,
            inbox,
            events: event_tx,
            stop,
            worker: Some(worker),
            connected,
        })
    }

    pub fn id(&self) -> usize {
        self.id
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn was_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    pub fn notify_changed(&self) {
        let _ = self
            .events
            .send(format!("{}\n", json!({"event": "state_changed"})));
    }

    pub fn focus(&self, panel: Option<&str>) {
        let search = panel == Some("search");
        let open_panel = panel.filter(|p| *p != "search");
        let _ = self.events.send(format!(
            "{}\n",
            json!({"event": "focus", "search": search, "panel": open_panel})
        ));
    }

    pub fn shutdown(&mut self) {
        let _ = self
            .events
            .send(format!("{}\n", json!({"event": "shutdown"})));
        self.stop.trigger();
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if !self.is_alive() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        if self.is_alive() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(super) struct WebImport {
    filename: String,
    snapshot: Arc<Library>,
    cancel: Arc<AtomicBool>,
    worker: Option<JoinHandle<std::io::Result<vtt_storage::Import>>>,
    ready: Option<vtt_storage::Import>,
    error: Option<String>,
}

impl Drop for WebImport {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl WebImport {
    fn start(view: &View, path: &Path) -> Result<Self> {
        let snapshot = view.session.snapshot();
        let library = Arc::clone(&snapshot);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let path_owned = path.to_path_buf();
        let worker = thread::Builder::new()
            .name("vtt-import".into())
            .spawn(move || {
                let file = fs::File::open(path_owned)?;
                vtt_storage::import_txt(file, &library, || flag.load(Ordering::Relaxed))
            })?;
        Ok(Self {
            filename,
            snapshot,
            cancel,
            worker: Some(worker),
            ready: None,
            error: None,
        })
    }

    fn poll_state(&mut self) -> Value {
        if let Some(worker) = &self.worker {
            if !worker.is_finished() {
                return json!({
                    "status": "loading",
                    "filename": self.filename,
                });
            }
            let finished = self.worker.take().expect("worker present");
            match finished.join() {
                Ok(Ok(data)) => {
                    self.ready = Some(data);
                }
                Ok(Err(e)) => {
                    self.error = Some(e.to_string());
                }
                Err(_) => {
                    self.error = Some("读取 TXT 的任务意外结束".into());
                }
            }
        }
        if let Some(err) = &self.error {
            return json!({
                "status": "error",
                "filename": self.filename,
                "error": err,
            });
        }
        if let Some(data) = &self.ready {
            let total = data.count(false);
            let unique_count = data.count(true);
            let duplicate_count = total.saturating_sub(unique_count);
            let preview: Vec<Value> = data
                .preview()
                .take(5)
                .map(|(text, duplicate)| {
                    let mut chars = text.chars();
                    let mut excerpt: String = chars.by_ref().take(120).collect();
                    if chars.next().is_some() {
                        excerpt.push('…');
                    }
                    json!({
                        "text": excerpt,
                        "duplicate": duplicate,
                    })
                })
                .collect();
            return json!({
                "status": "ready",
                "filename": self.filename,
                "total": total,
                "unique_count": unique_count,
                "duplicate_count": duplicate_count,
                "preview": preview,
            });
        }
        json!({
            "status": "idle",
            "filename": self.filename,
        })
    }
}

enum WebUpdateOutcome {
    Checked(Option<crate::updates::Release>),
    Verified(crate::updates::Package),
}

pub(super) struct WebUpdate {
    preferences: vtt_storage::preferences::Preferences,
    worker: Option<JoinHandle<std::result::Result<WebUpdateOutcome, String>>>,
    cancel: Arc<crate::updates::Cancel>,
    received: Arc<AtomicU64>,
    expected: u64,
    available: Option<crate::updates::Release>,
    verified: Option<crate::updates::Package>,
    phase: &'static str,
    message: String,
}

impl Drop for WebUpdate {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl WebUpdate {
    fn new(app: &mut Desktop) -> Result<Self> {
        let dir = app.local.as_ref().ok_or("未打开本地消息库。")?.dir.clone();
        let preferences = vtt_storage::preferences::Preferences::load(&dir);
        if preferences.invalid {
            app.journal.event("update", "更新设置读取失败，暂用正式版");
        }
        let mut st = Self {
            preferences,
            worker: None,
            cancel: Arc::new(crate::updates::Cancel::default()),
            received: Arc::new(AtomicU64::new(0)),
            expected: 0,
            available: None,
            verified: None,
            phase: "idle",
            message: format!(
                "启动时自动检查一次当前渠道更新，也可随时手动重新检查。\n{}",
                crate::updates::FEED
            ),
        };
        st.sync_from_notice(&app.update_notice);
        Ok(st)
    }

    pub(super) fn is_busy(&self) -> bool {
        self.worker.is_some()
    }

    pub(super) fn sync_from_notice(&mut self, notice: &UpdateNotice) {
        if self.worker.is_some()
            || self.phase != "idle"
            || self.available.is_some()
            || self.verified.is_some()
        {
            return;
        }
        if let Some(release) = notice.available_for(self.preferences.channel) {
            self.phase = "available";
            self.message = format!("发现可用版本 {}（{} 字节）", release.version, release.size);
            self.available = Some(release.clone());
        }
    }

    fn poll(&mut self, app: &mut Desktop) {
        let Some(worker) = &self.worker else {
            return;
        };
        if !worker.is_finished() {
            return;
        }
        let result = self
            .worker
            .take()
            .expect("worker present")
            .join()
            .unwrap_or_else(|_| Err("更新任务异常退出。".into()));
        app.journal.event(
            "update",
            match &result {
                Ok(WebUpdateOutcome::Checked(_)) => "检查完成",
                Ok(WebUpdateOutcome::Verified(_)) => "校验完成",
                Err(_) => "检查或下载失败",
            },
        );
        match result {
            Ok(WebUpdateOutcome::Checked(None)) => {
                self.phase = "up_to_date";
                self.message = "当前渠道没有可用更新。".to_owned();
                app.update_notice.record(self.preferences.channel, None);
                if let Some(ui) = &app.ui {
                    ui.notify_changed();
                }
            }
            Ok(WebUpdateOutcome::Checked(Some(r))) => {
                self.phase = "available";
                self.message = format!("发现可用版本 {}（{} 字节）", r.version, r.size);
                app.update_notice.record(self.preferences.channel, Some(&r));
                self.available = Some(r);
                if let Some(ui) = &app.ui {
                    ui.notify_changed();
                }
            }
            Ok(WebUpdateOutcome::Verified(p)) => {
                self.phase = "verified";
                self.message = format!(
                    "{} 安装包已通过大小、EXE 文件头和 SHA-256 校验。",
                    p.version()
                );
                self.verified = Some(p);
            }
            Err(e) => {
                self.phase = "error";
                self.message = e;
            }
        }
    }

    fn to_json(&self) -> Value {
        use vtt_storage::preferences::Channel;
        let available = self.available.as_ref().map(|r| {
            let downgrade =
                crate::updates::downgrade(crate::updates::CURRENT, &r.version).unwrap_or(false);
            json!({
                "version": r.version,
                "url": r.url,
                "size": r.size,
                "digest": r.digest,
                "downgrade_warning": downgrade,
            })
        });
        let verified = self.verified.as_ref().map(|p| {
            let downgrade =
                crate::updates::downgrade(crate::updates::CURRENT, p.version()).unwrap_or(false);
            json!({
                "version": p.version(),
                "downgrade_warning": downgrade,
            })
        });
        json!({
            "current": crate::updates::CURRENT,
            "feed": crate::updates::FEED,
            "channel": if self.preferences.channel == Channel::Beta { "beta" } else { "stable" },
            "invalid_prefs": self.preferences.invalid,
            "busy": self.worker.is_some(),
            "phase": self.phase,
            "message": self.message,
            "received": self.received.load(Ordering::Relaxed),
            "expected": self.expected,
            "available": available,
            "verified": verified,
        })
    }
}

fn ensure_web_update(app: &mut Desktop) -> Result<()> {
    if app.webui_update.is_none() {
        app.webui_update = Some(WebUpdate::new(app)?);
    }
    Ok(())
}

fn next_row(session: &vtt_core::Session) -> Option<usize> {
    session.preview(1).first().copied()
}

fn wheel_preview_items(session: &vtt_core::Session, ids: &[String]) -> Vec<Value> {
    let lib = session.library();
    let rows = if ids.is_empty() {
        session.draft_preview(&[])
    } else {
        session.draft_preview(ids)
    };
    rows.into_iter()
        .filter_map(|row| {
            let msg = lib.messages.get(row)?;
            Some(json!({
                "row": row,
                "text": msg.text,
                "category": msg.category,
                "category_name": lib.category_name(&msg.category).unwrap_or("未分类"),
            }))
        })
        .collect()
}

pub(super) fn build_snapshot(app: &Desktop) -> Value {
    let view = &app.view;
    let session = &view.session;
    let lib = session.library();
    let categories: Vec<Value> = lib
        .categories
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "count": session.count(&c.id),
                "builtin": c.id == UNCATEGORIZED,
            })
        })
        .collect();
    let options: Vec<Value> = view
        .wheel
        .options
        .iter()
        .map(|id| {
            json!({
                "id": id,
                "name": lib.category_name(id).unwrap_or("未分类"),
                "count": session.count(id),
                "available": session.available(id),
                "is_all": id == ALL,
            })
        })
        .collect();
    let preview: Vec<Value> = session
        .preview(5)
        .into_iter()
        .filter_map(|row| {
            let msg = lib.messages.get(row)?;
            Some(json!({
                "row": row,
                "text": msg.text,
                "category": msg.category,
                "category_name": lib.category_name(&msg.category).unwrap_or("未分类"),
            }))
        })
        .collect();
    let clear_count = session.count(&view.filter);
    let next = next_row(session);
    let next_filtered_index = next.and_then(|r| view.rows.iter().position(|&row| row == r));
    let clear_label = if view.filter == ALL {
        "全部消息".to_string()
    } else {
        format!("类别「{}」", lib.category_name(&view.filter).unwrap_or(""))
    };
    json!({
        "version": crate::updates::CURRENT,
        "local": view.local,
        "has_tray": app.tray.is_some(),
        "enabled": view.enabled,
        "paused": view.paused,
        "busy": app.sender.busy(),
        "mcp_active": app.mcp.is_some(),
        "update_available": app.update_notice.has_update(),
        "update_version": app.update_notice.version(),
        "keys": view.keys,
        "status": view.status,
        "font_size": view.font_size,
        "filter": view.filter,
        "query": view.query,
        "total_messages": lib.messages.len(),
        "filtered_count": view.rows.len(),
        "scope_count": session.count(&view.filter),
        "revision": session.revision(),
        "mode_label": view.mode_label(),
        "progress_label": view.progress_label(),
        "selected_categories": session.selected(),
        "next_row": next,
        "next_filtered_index": next_filtered_index,
        "clear_label": clear_label,
        "clear_count": clear_count,
        "categories": categories,
        "wheel": {
            "options": options,
            "order": view.wheel.order,
            "sorting": view.wheel.sorting,
            "preview": preview,
        }
    })
}

pub(super) fn query_page_data(
    view: &mut View,
    filter: Option<&str>,
    query: Option<&str>,
    offset: usize,
    limit: usize,
) -> Value {
    let next_filter = filter.unwrap_or(&view.filter).to_owned();
    let next_query = query.unwrap_or(&view.query).to_owned();
    view.set_filter_and_query(next_filter, next_query);
    let total = view.rows.len();
    let start = offset.min(total);
    let end = start.saturating_add(limit.clamp(1, 200)).min(total);
    let lib = view.session.library();
    let items: Vec<Value> = view.rows[start..end]
        .iter()
        .filter_map(|&row| {
            let msg = lib.messages.get(row)?;
            Some(json!({
                "row": row,
                "text": msg.text,
                "category": msg.category,
                "category_name": lib.category_name(&msg.category).unwrap_or("未分类"),
            }))
        })
        .collect();
    json!({
        "total": total,
        "scope_count": view.session.count(&view.filter),
        "revision": view.session.revision(),
        "next_row": next_row(&view.session),
        "offset": start,
        "items": items,
    })
}

pub(super) fn query_scope_rows_data(
    view: &mut View,
    filter: Option<&str>,
    query: Option<&str>,
    start: Option<usize>,
    end: Option<usize>,
) -> Value {
    let next_filter = filter.unwrap_or(&view.filter).to_owned();
    let next_query = query.unwrap_or(&view.query).to_owned();
    view.set_filter_and_query(next_filter, next_query);
    let total = view.rows.len();
    let lo = start.unwrap_or(0).min(total);
    let hi = end.unwrap_or(total).min(total).max(lo);
    let slice = &view.rows[lo..hi];
    let lib = view.session.library();
    let preview: Vec<Value> = slice
        .iter()
        .take(5)
        .filter_map(|&row| {
            let msg = lib.messages.get(row)?;
            Some(json!({
                "row": row,
                "text": msg.text,
                "category": msg.category,
                "category_name": lib.category_name(&msg.category).unwrap_or("未分类"),
            }))
        })
        .collect();
    json!({
        "revision": view.session.revision(),
        "rows": slice,
        "preview": preview,
    })
}

fn build_settings_state(app: &Desktop) -> Result<Value> {
    let local = app.local.as_ref().ok_or("只读预览模式不支持修改设置")?;
    let cfg = &local.config;
    Ok(json!({
        "team_hotkey": cfg.team_hotkey,
        "all_hotkey": cfg.all_hotkey,
        "cooldown": cfg.cooldown,
        "font_size": cfg.font_size,
        "start_hidden": cfg.start_hidden,
        "autostart": cfg.autostart,
        "auto_enable_hotkeys": cfg.auto_enable_hotkeys,
        "hotkeys_enabled": local.hotkeys.enabled(),
        "data_dir": local.dir.to_string_lossy(),
        "logs_failed": app.journal.failed,
    }))
}

fn build_wheel_presets_state(app: &Desktop) -> Result<Value> {
    let local = app.local.as_ref().ok_or("只读预览模式不支持修改轮盘预设")?;
    Ok(json!({
        "enabled": local.wheel.enabled,
        "categories": local.wheel.categories,
    }))
}

fn build_mcp_state(app: &Desktop) -> Result<Value> {
    use crate::mcp::{Service, catalog};
    let local = app.local.as_ref().ok_or("只读预览模式不提供 MCP 服务")?;
    let saved = app.mcp.is_none() && Service::has_saved(&local.dir)?;
    Ok(json!({
        "active": app.mcp.is_some(),
        "saved": saved,
        "remembered": app.mcp.as_ref().is_some_and(|s| s.remembered),
        "grants": app.mcp.as_ref().map_or(catalog::DEFAULT, |s| s.grants),
        "history": app.journal.history(),
    }))
}

fn parse_grants(params: &Value) -> Result<crate::mcp::catalog::Permissions> {
    let arr = params
        .get("grants")
        .and_then(Value::as_array)
        .ok_or("无效的权限配置")?;
    if arr.len() != crate::mcp::catalog::PERMISSIONS.len() {
        return Err("无效的权限配置".into());
    }
    let mut grants = [false; crate::mcp::catalog::PERMISSIONS.len()];
    for (slot, val) in grants.iter_mut().zip(arr.iter()) {
        *slot = val.as_bool().ok_or("无效的权限配置")?;
    }
    Ok(grants)
}

fn validate_wheel_presets(ids: &[String]) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mut cleaned = Vec::new();
    for raw in ids {
        let id = raw.trim();
        if id.is_empty() {
            continue;
        }
        if !seen.insert(id.to_owned()) {
            return Err("预设类别不能重复".into());
        }
        cleaned.push(id.to_owned());
    }
    if cleaned.len() > 6 {
        return Err("最多选择 6 个预设类别".into());
    }
    Ok(cleaned)
}

fn blocks_when_modal(method: &str) -> bool {
    matches!(
        method,
        "add_message"
            | "update_message"
            | "delete_messages"
            | "move_messages"
            | "swap_message"
            | "create_category"
            | "rename_category"
            | "delete_category"
            | "wheel_choose"
            | "use_all"
            | "toggle_pause"
            | "simulate_next"
            | "save_settings"
            | "save_wheel_presets"
            | "mcp_toggle"
            | "mcp_rotate"
            | "clear_messages"
            | "import_txt_commit"
            | "packs_import_commit"
            | "update_install"
            | "open_native"
    )
}

fn native_target_id(target: &str) -> Option<usize> {
    match target {
        "settings" => Some(1),
        "categories" => Some(2),
        "wheel" => Some(3),
        "import_txt" => Some(11),
        "export_txt" => Some(12),
        "backup_json" => Some(13),
        "restore_json" => Some(14),
        "import_legacy" => Some(15),
        "clear" => Some(18),
        "mcp" => Some(19),
        _ => None,
    }
}

pub(super) fn run_deferred_native(hwnd: HWND, id: usize) {
    let action = match id {
        1 => management::Action::Editor(Editor::Settings),
        2 => management::Action::Editor(Editor::Categories),
        3 => management::Action::Editor(Editor::Wheel),
        11 => management::Action::File(1),
        12 => management::Action::File(2),
        13 => management::Action::File(3),
        14 => management::Action::File(4),
        15 => management::Action::File(5),
        18 => management::Action::File(8),
        19 => management::Action::Mcp,
        _ => return,
    };
    management::run(hwnd, action);
}

fn verify_revision(current: u64, params: &Value) -> Result<()> {
    let Some(raw) = params.get("revision") else {
        return Ok(());
    };
    let Some(expected) = raw.as_u64() else {
        return Err("无效的消息库版本".into());
    };
    if expected != current {
        return Err("消息库已更新，请重新确认后再操作。".into());
    }
    Ok(())
}

fn handle_call(hwnd: HWND, app: &mut Desktop, method: &str, params: &Value) -> Value {
    let ok = |result: Value| json!({"ok": true, "result": result});
    let err = |msg: &str| json!({"ok": false, "error": msg});
    if app.modal && blocks_when_modal(method) {
        return err("请先完成当前桌面确认窗口。");
    }
    match method {
        "get_snapshot" => ok(build_snapshot(app)),
        "set_view_scope" => {
            let next_filter = params
                .get("filter")
                .and_then(Value::as_str)
                .unwrap_or(&app.view.filter)
                .to_owned();
            let next_query = params
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or(&app.view.query)
                .to_owned();
            app.view.set_filter_and_query(next_filter, next_query);
            ok(build_snapshot(app))
        }
        "query_page" => {
            let filter = params.get("filter").and_then(Value::as_str);
            let query = params.get("query").and_then(Value::as_str);
            let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(80) as usize;
            ok(query_page_data(&mut app.view, filter, query, offset, limit))
        }
        "query_scope_rows" => {
            let filter = params.get("filter").and_then(Value::as_str);
            let query = params.get("query").and_then(Value::as_str);
            let start = params
                .get("start")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let end = params
                .get("end")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            ok(query_scope_rows_data(
                &mut app.view,
                filter,
                query,
                start,
                end,
            ))
        }
        "wheel_preview" => {
            let ids: Vec<String> = params
                .get("categories")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            ok(json!({"preview": wheel_preview_items(&app.view.session, &ids)}))
        }
        "add_message" => {
            let Some(text) = params.get("text").and_then(Value::as_str) else {
                return err("缺少消息内容");
            };
            let text = text.trim().to_owned();
            if let Err(msg) = validate_message(&text) {
                return err(msg);
            }
            let category = params
                .get("category")
                .and_then(Value::as_str)
                .filter(|c| *c != ALL)
                .unwrap_or(UNCATEGORIZED)
                .to_owned();
            match app.change(Change::Append(category, vec![text])) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "update_message" => {
            if let Err(e) = verify_revision(app.view.session.revision(), params) {
                return err(&e.to_string());
            }
            let Some(row) = params
                .get("row")
                .and_then(Value::as_u64)
                .map(|r| r as usize)
            else {
                return err("缺少消息行号");
            };
            let Some(text) = params.get("text").and_then(Value::as_str) else {
                return err("缺少消息内容");
            };
            let text = text.trim().to_owned();
            if let Err(msg) = validate_message(&text) {
                return err(msg);
            }
            let category = params
                .get("category")
                .and_then(Value::as_str)
                .filter(|c| *c != ALL)
                .unwrap_or(UNCATEGORIZED)
                .to_owned();
            match app.change(Change::Replace(row, Message { text, category })) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "delete_messages" => {
            if let Err(e) = verify_revision(app.view.session.revision(), params) {
                return err(&e.to_string());
            }
            let rows: Vec<usize> = params
                .get("rows")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_u64)
                        .map(|r| r as usize)
                        .collect()
                })
                .unwrap_or_default();
            if rows.is_empty() {
                return err("未选择消息");
            }
            match app.change(Change::Delete(rows)) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "move_messages" => {
            if let Err(e) = verify_revision(app.view.session.revision(), params) {
                return err(&e.to_string());
            }
            let rows: Vec<usize> = params
                .get("rows")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_u64)
                        .map(|r| r as usize)
                        .collect()
                })
                .unwrap_or_default();
            let Some(category) = params.get("category").and_then(Value::as_str) else {
                return err("缺少目标类别");
            };
            if rows.is_empty() {
                return err("未选择消息");
            }
            match app.change(Change::Move(rows, category.to_owned())) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "swap_message" => {
            if let Err(e) = verify_revision(app.view.session.revision(), params) {
                return err(&e.to_string());
            }
            let Some(row) = params
                .get("row")
                .and_then(Value::as_u64)
                .map(|r| r as usize)
            else {
                return err("缺少消息行号");
            };
            let delta = match params.get("direction").and_then(Value::as_str) {
                Some("up") => -1,
                Some("down") => 1,
                _ => return err("无效的移动方向"),
            };
            let Some(target) = management::swap_target(&app.view, row, delta) else {
                return err("当前无法调整顺序");
            };
            match app.change(Change::Swap(row, target)) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "create_category" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return err("缺少类别名称");
            };
            let id = match new_category_id() {
                Ok(id) => id,
                Err(e) => return err(&e.to_string()),
            };
            match app.change(Change::Create(Category {
                id,
                name: name.trim().to_owned(),
            })) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "rename_category" => {
            let Some(id) = params.get("id").and_then(Value::as_str) else {
                return err("缺少类别 ID");
            };
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return err("缺少类别名称");
            };
            match app.change(Change::Rename(id.to_owned(), name.trim().to_owned())) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "delete_category" => {
            let Some(id) = params.get("id").and_then(Value::as_str) else {
                return err("缺少类别 ID");
            };
            match app.change(Change::Remove(id.to_owned())) {
                Ok(()) => {
                    if app.view.filter == id {
                        app.view.set_filter(ALL.into());
                    }
                    ok(build_snapshot(app))
                }
                Err(e) => err(&e.to_string()),
            }
        }
        "wheel_choose" => {
            if app.sender.busy() {
                return err("输入中，请稍后再切换");
            }
            let ids: Vec<String> = params
                .get("categories")
                .and_then(Value::as_array)
                .map(|arr| {
                    let mut seen = HashSet::new();
                    arr.iter()
                        .filter_map(Value::as_str)
                        .filter(|id| *id != ALL && seen.insert((*id).to_owned()))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            match app.view.choose(&ids) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(e),
            }
        }
        "use_all" => {
            app.use_all();
            ok(build_snapshot(app))
        }
        "toggle_pause" => {
            app.toggle_pause();
            ok(build_snapshot(app))
        }
        "simulate_next" => {
            if !app.view.enabled {
                app.view.status = if app.view.session.advance().is_some() {
                    "已模拟推进一条，没有提交输入。"
                } else {
                    "没有可用消息，请先添加消息或重新选择类别。"
                }
                .into();
                app.reset_wheel();
            }
            ok(build_snapshot(app))
        }
        "open_native" => {
            let Some(target) = params.get("target").and_then(Value::as_str) else {
                return err("缺少目标操作");
            };
            let Some(id) = native_target_id(target) else {
                return err("未知原生操作");
            };
            if !app.view.local {
                return err("只读预览模式不支持此操作");
            }
            if app.modal || app.sender.busy() {
                return err("当前有未完成的操作");
            }
            unsafe {
                let _ = PostMessageW(Some(hwnd), UI_NATIVE, WPARAM(id), LPARAM(0));
            }
            ok(json!({"opened": true}))
        }
        "get_settings" => match build_settings_state(app) {
            Ok(state) => ok(state),
            Err(e) => err(&e.to_string()),
        },
        "save_settings" => {
            let mut cfg = match app.local.as_ref() {
                Some(local) => local.config.clone(),
                None => return err("只读预览模式不支持修改设置"),
            };
            let Some(team_hotkey) = params.get("team_hotkey").and_then(Value::as_str) else {
                return err("缺少队伍快捷键");
            };
            let Some(all_hotkey) = params.get("all_hotkey").and_then(Value::as_str) else {
                return err("缺少全体快捷键");
            };
            let Some(cooldown) = params.get("cooldown").and_then(Value::as_f64) else {
                return err("冷却时间应为 0.2 至 2 之间的数字");
            };
            let Some(font_size) = params.get("font_size").and_then(Value::as_u64) else {
                return err("缺少消息字号");
            };
            let Ok(font_size) = u8::try_from(font_size) else {
                return err("消息字号无效");
            };
            let Some(start_hidden) = params.get("start_hidden").and_then(Value::as_bool) else {
                return err("缺少隐藏设置");
            };
            let Some(autostart) = params.get("autostart").and_then(Value::as_bool) else {
                return err("缺少自启设置");
            };
            let Some(auto_enable_hotkeys) =
                params.get("auto_enable_hotkeys").and_then(Value::as_bool)
            else {
                return err("缺少启动自动开启发送快捷键设置");
            };
            let Some(hotkeys_enabled) = params.get("hotkeys_enabled").and_then(Value::as_bool)
            else {
                return err("缺少热键启用状态");
            };
            cfg.team_hotkey = team_hotkey.trim().to_owned();
            cfg.all_hotkey = all_hotkey.trim().to_owned();
            cfg.cooldown = cooldown;
            cfg.font_size = font_size;
            cfg.start_hidden = start_hidden;
            cfg.autostart = autostart;
            cfg.auto_enable_hotkeys = auto_enable_hotkeys;
            if let Err(e) = cfg.validate() {
                return err(e);
            }
            match app.configure(hwnd, cfg, hotkeys_enabled) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "get_wheel_presets" => match build_wheel_presets_state(app) {
            Ok(state) => ok(state),
            Err(e) => err(&e.to_string()),
        },
        "save_wheel_presets" => {
            let Some(enabled) = params.get("enabled").and_then(Value::as_bool) else {
                return err("缺少浮动轮盘开关");
            };
            let raw_ids: Vec<String> = params
                .get("categories")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let categories = match validate_wheel_presets(&raw_ids) {
                Ok(c) => c,
                Err(e) => return err(&e.to_string()),
            };
            match app.set_presets(
                hwnd,
                WheelSettings {
                    categories,
                    enabled,
                },
            ) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "get_mcp_state" => match build_mcp_state(app) {
            Ok(state) => ok(state),
            Err(e) => err(&e.to_string()),
        },
        "mcp_toggle" => {
            use crate::mcp::Service;
            let dir = match app.local.as_ref() {
                Some(local) => local.dir.clone(),
                None => return err("只读预览模式不提供 MCP 服务"),
            };
            let saved = match Service::has_saved(&dir) {
                Ok(s) => s,
                Err(e) => return err(&e.to_string()),
            };
            if app.mcp.is_some() || saved {
                if let Err(e) = Service::forget(&dir) {
                    return err(&format!("清除已保存的 MCP 配置失败，停用未生效。{e}"));
                }
                app.cancel_pending(hwnd);
                app.mcp = None;
                app.journal.mcp("MCP", "已停用，旧密钥失效");
            } else {
                let grants = match parse_grants(params) {
                    Ok(g) => g,
                    Err(e) => return err(&e.to_string()),
                };
                if !grants.contains(&true) {
                    return err("请至少选择一项权限。");
                }
                let remember = params
                    .get("remember")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut service = match Service::start(hwnd, grants) {
                    Ok(s) => s,
                    Err(e) => return err(&e.to_string()),
                };
                if remember && let Err(e) = service.remember(&dir) {
                    return err(&e.to_string());
                }
                app.mcp = Some(service);
                app.journal.mcp("MCP", "已启用");
            }
            let _ = dialogs::mcp_title(hwnd, app);
            match build_mcp_state(app) {
                Ok(mcp) => ok(json!({"mcp": mcp, "snapshot": build_snapshot(app)})),
                Err(e) => err(&e.to_string()),
            }
        }
        "mcp_rotate" => {
            let dir = match app.local.as_ref() {
                Some(local) => local.dir.clone(),
                None => return err("只读预览模式不提供 MCP 服务"),
            };
            let Some(service) = app.mcp.as_mut() else {
                return err("请先启用服务。");
            };
            if let Err(e) = service.rotate(hwnd, &dir) {
                app.journal.mcp("MCP", "密钥重置失败");
                return err(&format!("重置失败，原密钥仍有效。{e}"));
            }
            app.cancel_pending(hwnd);
            app.journal.mcp("MCP", "密钥已重置，请更新客户端配置");
            let _ = dialogs::mcp_title(hwnd, app);
            match build_mcp_state(app) {
                Ok(mcp) => ok(json!({"mcp": mcp, "snapshot": build_snapshot(app)})),
                Err(e) => err(&e.to_string()),
            }
        }
        "mcp_config" => {
            let toml = params.get("toml").and_then(Value::as_bool).unwrap_or(false);
            let Some(service) = app.mcp.as_ref() else {
                return err("请先启用服务。");
            };
            match service.config(toml) {
                Ok(config) => ok(json!({"config": config})),
                Err(e) => err(&e.to_string()),
            }
        }
        "clear_messages" => {
            if !app.view.local {
                return err("只读预览模式不支持此操作");
            }
            if app.sender.busy() {
                return err("输入中，请稍后再试");
            }
            let Some(category) = params.get("category").and_then(Value::as_str) else {
                return err("缺少目标类别");
            };
            let Some(revision) = params.get("revision").and_then(Value::as_u64) else {
                return err("缺少消息库版本号");
            };
            let Some(expected_count) = params
                .get("expected_count")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
            else {
                return err("缺少待清空数量");
            };
            if expected_count == 0 {
                return err("当前范围没有可清空的消息");
            }
            if app.view.filter != category
                || app.view.session.revision() != revision
                || app.view.session.count(category) != expected_count
            {
                return err("消息库或当前类别已更改，已取消清空。");
            }
            match app.change(Change::Clear(category.to_owned())) {
                Ok(()) => ok(build_snapshot(app)),
                Err(e) => err(&e.to_string()),
            }
        }
        "import_txt_poll" => {
            let Some(imp) = app.webui_import.as_mut() else {
                return ok(json!({"status": "idle"}));
            };
            ok(imp.poll_state())
        }
        "import_txt_cancel" => {
            app.webui_import = None;
            ok(json!({"cancelled": true}))
        }
        "import_txt_commit" => {
            if !app.view.local {
                return err("只读预览模式不支持导入");
            }
            let Some(cat_id) = params.get("category").and_then(Value::as_str) else {
                return err("缺少目标类别");
            };
            let skip = params
                .get("skip_duplicates")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let Some(mut imp) = app.webui_import.take() else {
                return err("没有待确认的导入预览");
            };
            if !Arc::ptr_eq(&imp.snapshot, &app.view.session.snapshot()) {
                return err("预览期间消息库发生变化，请重新导入。");
            }
            let Some(cat_name) = imp
                .snapshot
                .categories
                .iter()
                .find(|c| c.id == cat_id)
                .map(|c| c.name.clone())
            else {
                app.webui_import = Some(imp);
                return err("目标类别不存在");
            };
            let Some(ready) = imp.ready.as_ref() else {
                app.webui_import = Some(imp);
                return err("TXT 文件尚未读取完成");
            };
            let count = ready.count(skip);
            if count == 0 {
                app.webui_import = Some(imp);
                return err("没有可追加的消息");
            }
            let rows = imp.ready.take().expect("ready checked").into_messages(skip);
            match app.change(Change::Append(cat_id.to_owned(), rows)) {
                Ok(()) => {
                    app.view.status = format!("已向「{cat_name}」追加 {count} 条消息。");
                    ok(build_snapshot(app))
                }
                Err(e) => err(&e.to_string()),
            }
        }
        "update_state" => {
            if !app.view.local {
                return err("只读预览模式不支持检查更新");
            }
            if let Err(e) = ensure_web_update(app) {
                return err(&e.to_string());
            }
            let mut st = app.webui_update.take().expect("update initialized");
            st.poll(app);
            st.sync_from_notice(&app.update_notice);
            let payload = st.to_json();
            app.webui_update = Some(st);
            ok(payload)
        }
        "update_set_channel" => {
            use vtt_storage::preferences::Channel;
            if !app.view.local {
                return err("只读预览模式不支持检查更新");
            }
            if let Err(e) = ensure_web_update(app) {
                return err(&e.to_string());
            }
            let dir = app.local.as_ref().expect("local").dir.clone();
            let repair = params
                .get("repair")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let requested = match params.get("channel").and_then(Value::as_str) {
                Some("beta") => Channel::Beta,
                _ => Channel::Stable,
            };
            let st = app.webui_update.as_mut().expect("update initialized");
            if st.worker.is_some() {
                return err("更新任务进行中，请稍候");
            }
            let channel = if repair { Channel::Stable } else { requested };
            if !(repair && !st.preferences.invalid)
                && (st.preferences.channel != channel || st.preferences.invalid)
            {
                match st.preferences.save(&dir, channel) {
                    Ok(backup) => {
                        app.journal.event("update", "更新设置已保存");
                        app.update_notice.clear();
                        st.available = None;
                        st.verified = None;
                        st.phase = "idle";
                        st.message = match backup {
                            Some(p) => format!("已修复设置，原文件已备份到 {}", p.display()),
                            None => format!("已切换更新渠道。\n{}", crate::updates::FEED),
                        };
                        if let Some(ui) = &app.ui {
                            ui.notify_changed();
                        }
                    }
                    Err(e) => {
                        app.journal.event("update", "更新设置保存失败");
                        return err(&format!("无法保存更新设置，仍使用原渠道。{e}"));
                    }
                }
            }
            ok(st.to_json())
        }
        "update_check" => {
            if !app.view.local {
                return err("只读预览模式不支持检查更新");
            }
            if let Err(e) = ensure_web_update(app) {
                return err(&e.to_string());
            }
            app.update_notice.suppress_auto_check();
            let st = app.webui_update.as_mut().expect("update initialized");
            if st.worker.is_some() {
                return err("已有更新任务正在进行");
            }
            st.available = None;
            st.verified = None;
            st.expected = 0;
            st.received.store(0, Ordering::Relaxed);
            st.cancel = Arc::new(crate::updates::Cancel::default());
            let cancel = Arc::clone(&st.cancel);
            let channel = st.preferences.channel.key();
            app.journal.event("update", "开始检查");
            st.phase = "checking";
            st.message = "正在检查更新清单…".into();
            match thread::Builder::new()
                .name("vtt-update".into())
                .spawn(move || {
                    crate::updates::online(channel, &cancel)
                        .map(WebUpdateOutcome::Checked)
                        .map_err(|e| e.to_string())
                }) {
                Ok(worker) => st.worker = Some(worker),
                Err(e) => {
                    st.phase = "error";
                    st.message = e.to_string();
                }
            }
            ok(st.to_json())
        }
        "update_download" => {
            if !app.view.local {
                return err("只读预览模式不支持下载更新");
            }
            if let Err(e) = ensure_web_update(app) {
                return err(&e.to_string());
            }
            let st = app.webui_update.as_mut().expect("update initialized");
            if st.worker.is_some() {
                return err("已有更新任务正在进行");
            }
            let Some(release) = st.available.take() else {
                return err("请先检查更新。");
            };
            st.verified = None;
            st.expected = release.size;
            st.received.store(0, Ordering::Relaxed);
            st.cancel = Arc::new(crate::updates::Cancel::default());
            let cancel = Arc::clone(&st.cancel);
            let received = Arc::clone(&st.received);
            app.journal.event("update", "开始下载");
            st.phase = "downloading";
            st.message = "正在下载并校验安装包…".into();
            match thread::Builder::new()
                .name("vtt-update".into())
                .spawn(move || {
                    crate::updates::Package::download(release, &cancel, &received)
                        .map(WebUpdateOutcome::Verified)
                        .map_err(|e| e.to_string())
                }) {
                Ok(worker) => st.worker = Some(worker),
                Err(e) => {
                    st.phase = "error";
                    st.message = e.to_string();
                }
            }
            ok(st.to_json())
        }
        "update_cancel" => {
            app.webui_update = None;
            ok(json!({"cancelled": true}))
        }
        "update_install" => {
            let Some(st) = app.webui_update.as_mut() else {
                return err("没有通过校验的更新包。");
            };
            let Some(package) = st.verified.take() else {
                return err("没有通过校验的更新包。");
            };
            app.update = Some(package);
            ok(json!({"installing": true}))
        }
        "packs_state" => {
            if !app.view.local {
                return err("只读预览模式不支持语录广场");
            }
            let mut st = app
                .webui_packs
                .take()
                .unwrap_or_else(packs_bridge::WebPacks::new);
            st.poll(app);
            let payload = st.state_json(app);
            app.webui_packs = Some(st);
            ok(payload)
        }
        "packs_fetch_index" => {
            if !app.view.local {
                return err("只读预览模式不支持语录广场");
            }
            let mut st = app
                .webui_packs
                .take()
                .unwrap_or_else(packs_bridge::WebPacks::new);
            let res = st.start_fetch_index(app);
            let payload = st.state_json(app);
            app.webui_packs = Some(st);
            match res {
                Ok(()) => ok(payload),
                Err(e) => err(&e.to_string()),
            }
        }
        "packs_preview_online" => {
            if !app.view.local {
                return err("只读预览模式不支持语录广场");
            }
            let Some(id) = params.get("id").and_then(Value::as_str) else {
                return err("缺少语录包 ID");
            };
            let mut st = app
                .webui_packs
                .take()
                .unwrap_or_else(packs_bridge::WebPacks::new);
            st.poll(app);
            let res = st.start_preview_online(app, id);
            let payload = st.state_json(app);
            app.webui_packs = Some(st);
            match res {
                Ok(()) => ok(payload),
                Err(e) => err(&e.to_string()),
            }
        }
        "packs_preview_local_text" => {
            if !app.view.local {
                return err("只读预览模式不支持导入语录包");
            }
            let filename = params
                .get("filename")
                .and_then(Value::as_str)
                .unwrap_or("local.vttpack.json")
                .to_owned();
            let Some(content) = params.get("content").and_then(Value::as_str) else {
                return err("缺少语录包内容");
            };
            let mut st = app
                .webui_packs
                .take()
                .unwrap_or_else(packs_bridge::WebPacks::new);
            let res = st.load_preview_local_text(app, filename, content);
            let payload = st.state_json(app);
            app.webui_packs = Some(st);
            match res {
                Ok(()) => ok(payload),
                Err(e) => err(&e.to_string()),
            }
        }
        "packs_preview_refresh" => {
            let mut st = app
                .webui_packs
                .take()
                .unwrap_or_else(packs_bridge::WebPacks::new);
            st.refresh_preview_analysis(app);
            let payload = st.state_json(app);
            app.webui_packs = Some(st);
            ok(payload)
        }
        "packs_preview_page" => {
            let Some(st) = app.webui_packs.as_ref() else {
                return err("当前没有可预览的语录包。");
            };
            let category_index = params
                .get("category_index")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let query = params.get("query").and_then(Value::as_str).unwrap_or("");
            let only_new = params
                .get("only_new")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(60) as usize;
            match st.preview_page(category_index, query, only_new, offset, limit) {
                Ok(page) => ok(page),
                Err(e) => err(&e.to_string()),
            }
        }
        "packs_preview_close" => {
            if let Some(st) = app.webui_packs.as_mut() {
                st.close_preview();
            }
            ok(json!({"closed": true}))
        }
        "packs_import_commit" => {
            if !app.view.local {
                return err("只读预览模式不支持导入语录包");
            }
            let mut st = app
                .webui_packs
                .take()
                .unwrap_or_else(packs_bridge::WebPacks::new);
            let res = st.commit_import(hwnd, app, params);
            let state = st.state_json(app);
            app.webui_packs = Some(st);
            match res {
                Ok(report) => ok(json!({
                    "report": report,
                    "state": state,
                    "snapshot": build_snapshot(app),
                })),
                Err(e) => err(&e.to_string()),
            }
        }
        "packs_build_export" => {
            if !app.view.local {
                return err("只读预览模式不支持导出语录包");
            }
            match packs_bridge::build_export_pack(app, params) {
                Ok(b) => ok(json!({
                    "meta": b.pack.meta,
                    "category_count": b.pack.categories.len(),
                    "message_count": b.pack.message_count(),
                    "size_bytes": b.pack_json.len(),
                    "pack_json": b.pack_json,
                    "compact_json": b.compact_json,
                    "share_intro": b.share_intro,
                    "submit_url": b.submit_link.url,
                    "submit_prefilled": b.submit_link.prefilled_json,
                    "submit_too_large": b.submit_link.too_large,
                    "submit_chars": b.submit_link.compact_chars,
                })),
                Err(e) => err(&e.to_string()),
            }
        }
        _ => err("未知指令"),
    }
}

pub(super) fn dispatch(hwnd: HWND) {
    let mut pending = Vec::new();
    access(|app| {
        if let Some(ui) = &app.ui {
            while let Ok(call) = ui.inbox.try_recv() {
                pending.push(call);
            }
        }
    });
    for call in pending {
        if call.method == "open_folder" {
            let logs = call.params.get("target").and_then(Value::as_str) == Some("logs");
            let response = match dialogs::open_folder(hwnd, logs) {
                Ok(()) => json!({"ok": true, "result": {"opened": true}}),
                Err(e) => json!({"ok": false, "error": e.to_string()}),
            };
            let _ = call.reply.send(response);
            continue;
        }
        if call.method == "packs_open_submit" {
            let url = call.params.get("url").and_then(Value::as_str).unwrap_or("");
            let response = match dialogs::open_submit_url(hwnd, url) {
                Ok(()) => json!({"ok": true, "result": {"opened": true}}),
                Err(e) => json!({"ok": false, "error": e.to_string()}),
            };
            let _ = call.reply.send(response);
            continue;
        }
        if call.method == "packs_preview_local_pick" {
            let guard = access(|app| {
                if !app.view.local {
                    return Err("只读预览模式不支持导入语录包");
                }
                if app.modal || app.sender.busy() {
                    return Err("当前有未完成的操作");
                }
                app.modal = true;
                Ok(())
            });
            let response = match guard {
                None => json!({"ok": false, "error": "窗口不可用"}),
                Some(Err(msg)) => json!({"ok": false, "error": msg}),
                Some(Ok(())) => {
                    let picked = management::choose_pack(hwnd, false, None);
                    access(|app| app.modal = false);
                    match picked {
                        Ok(None) => json!({"ok": true, "result": {"cancelled": true}}),
                        Ok(Some(path)) => access(|app| {
                            let mut st = app
                                .webui_packs
                                .take()
                                .unwrap_or_else(packs_bridge::WebPacks::new);
                            let res = st.start_preview_local_file(app, path);
                            let state = st.state_json(app);
                            app.webui_packs = Some(st);
                            match res {
                                Ok(()) => json!({"ok": true, "result": {"cancelled": false, "state": state}}),
                                Err(e) => json!({"ok": false, "error": e.to_string()}),
                            }
                        })
                        .unwrap_or_else(|| json!({"ok": false, "error": "窗口不可用"})),
                        Err(e) => json!({"ok": false, "error": e.to_string()}),
                    }
                }
            };
            let _ = call.reply.send(response);
            continue;
        }
        if call.method == "packs_export_save" {
            let built = access(|app| -> Result<_> {
                if !app.view.local {
                    return Err("只读预览模式不支持导出语录包".into());
                }
                if app.modal || app.sender.busy() {
                    return Err("当前有未完成的操作".into());
                }
                let result = packs_bridge::build_export_pack(app, &call.params)?;
                app.modal = true;
                Ok(result)
            });
            let response = match built {
                None => json!({"ok": false, "error": "窗口不可用"}),
                Some(Err(e)) => json!({"ok": false, "error": e.to_string()}),
                Some(Ok(b)) => {
                    let suggested = format!("{}.vttpack.json", b.pack.meta.id);
                    let picked = management::choose_pack(hwnd, true, Some(&suggested));
                    access(|app| app.modal = false);
                    match picked {
                        Ok(None) => json!({"ok": true, "result": {"cancelled": true}}),
                        Ok(Some(path)) => access(|app| -> Result<Value> {
                            management::validate_export_path(app, &path)?;
                            vtt_storage::write_pack(&path, &b.pack)?;
                            app.view.status = format!("已导出语录包到 {}", path.display());
                            Ok(json!({
                                "cancelled": false,
                                "path": path.display().to_string(),
                                "meta": b.pack.meta,
                                "category_count": b.pack.categories.len(),
                                "message_count": b.pack.message_count(),
                                "size_bytes": b.pack_json.len(),
                                "pack_json": b.pack_json,
                                "compact_json": b.compact_json,
                                "share_intro": b.share_intro,
                                "submit_url": b.submit_link.url,
                                "submit_prefilled": b.submit_link.prefilled_json,
                                "submit_too_large": b.submit_link.too_large,
                                "submit_chars": b.submit_link.compact_chars,
                            }))
                        })
                        .map(|res| match res {
                            Ok(result) => json!({"ok": true, "result": result}),
                            Err(e) => json!({"ok": false, "error": e.to_string()}),
                        })
                        .unwrap_or_else(|| json!({"ok": false, "error": "窗口不可用"})),
                        Err(e) => json!({"ok": false, "error": e.to_string()}),
                    }
                }
            };
            let _ = call.reply.send(response);
            continue;
        }
        if call.method == "import_txt_pick" {
            let guard = access(|app| {
                if !app.view.local {
                    return Err("只读预览模式不支持导入");
                }
                if app.modal || app.sender.busy() {
                    return Err("当前有未完成的操作");
                }
                app.modal = true;
                Ok(())
            });
            let response = match guard {
                None => json!({"ok": false, "error": "窗口不可用"}),
                Some(Err(msg)) => json!({"ok": false, "error": msg}),
                Some(Ok(())) => {
                    let picked = management::choose(hwnd, false, true);
                    access(|app| app.modal = false);
                    match picked {
                        Ok(None) => json!({"ok": true, "result": {"cancelled": true}}),
                        Ok(Some(path)) => access(|app| match WebImport::start(&app.view, &path) {
                            Ok(imp) => {
                                let filename = imp.filename.clone();
                                let default_cat = if app.view.filter == ALL {
                                    UNCATEGORIZED.to_owned()
                                } else {
                                    app.view.filter.clone()
                                };
                                app.webui_import = Some(imp);
                                json!({
                                    "ok": true,
                                    "result": {
                                        "cancelled": false,
                                        "filename": filename,
                                        "default_category": default_cat,
                                    }
                                })
                            }
                            Err(e) => json!({"ok": false, "error": e.to_string()}),
                        })
                        .unwrap_or_else(|| json!({"ok": false, "error": "窗口不可用"})),
                        Err(e) => json!({"ok": false, "error": e.to_string()}),
                    }
                }
            };
            let _ = call.reply.send(response);
            continue;
        }

        let mut mutated = false;
        let mut trigger_exit = false;
        let response = access(|app| {
            let res = handle_call(hwnd, app, &call.method, &call.params);
            mutated = matches!(
                call.method.as_str(),
                "add_message"
                    | "update_message"
                    | "delete_messages"
                    | "move_messages"
                    | "swap_message"
                    | "create_category"
                    | "rename_category"
                    | "delete_category"
                    | "wheel_choose"
                    | "use_all"
                    | "toggle_pause"
                    | "simulate_next"
                    | "save_settings"
                    | "save_wheel_presets"
                    | "mcp_toggle"
                    | "mcp_rotate"
                    | "clear_messages"
                    | "import_txt_commit"
                    | "packs_import_commit"
            );
            trigger_exit = call.method == "update_install"
                && res.get("ok").and_then(Value::as_bool) == Some(true);
            res
        })
        .unwrap_or_else(|| json!({"ok": false, "error": "窗口不可用"}));
        let _ = call.reply.send(response);
        if mutated {
            tray::sync();
        }
        if trigger_exit {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(EXIT), LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_rejects_wrong_token() {
        let rt = runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (mut client, server) = tokio::io::duplex(1024);
            client.write_all(b"{\"hello\":\"wrong\"}\n").await.unwrap();
            let (_read, write) = tokio::io::split(server);
            let _ = write;
            let (client2, server2) = tokio::io::duplex(1024);
            let mut client2 = client2;
            client2.write_all(b"{\"hello\":\"wrong\"}\n").await.unwrap();
            let mut reader = BufReader::new(server2);
            assert!(!verify_hello(&mut reader, "expected").await);

            let (mut client3, server3) = tokio::io::duplex(1024);
            client3
                .write_all(b"{\"hello\":\"expected\"}\n")
                .await
                .unwrap();
            let mut reader3 = BufReader::new(server3);
            assert!(verify_hello(&mut reader3, "expected").await);
        });
    }

    #[test]
    fn query_page_handles_filtering_and_paging() {
        let lib = samples(25);
        let mut view = model(lib).unwrap();
        let page = query_page_data(&mut view, Some("team"), Some(""), 2, 3);
        assert_eq!(page["total"], 7);
        assert_eq!(page["offset"], 2);
        assert_eq!(page["items"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn query_scope_rows_returns_full_range_subrange_and_clamps() {
        let lib = samples(25);
        let mut view = model(lib).unwrap();
        let all = query_scope_rows_data(&mut view, Some("team"), Some(""), None, None);
        assert_eq!(all["rows"].as_array().unwrap().len(), 7);
        assert_eq!(all["preview"].as_array().unwrap().len(), 5);
        let sub = query_scope_rows_data(&mut view, Some("team"), Some(""), Some(2), Some(4));
        assert_eq!(sub["rows"].as_array().unwrap().len(), 2);
        let clamped = query_scope_rows_data(&mut view, Some("team"), Some(""), Some(5), Some(99));
        assert_eq!(clamped["rows"].as_array().unwrap().len(), 2);
        let inverted = query_scope_rows_data(&mut view, Some("team"), Some(""), Some(6), Some(1));
        assert!(inverted["rows"].as_array().unwrap().is_empty());
    }

    #[test]
    fn wheel_presets_and_grants_validation() {
        let cleaned =
            validate_wheel_presets(&["".into(), "team".into(), "  ".into(), "info".into()])
                .unwrap();
        assert_eq!(cleaned, vec!["team", "info"]);
        assert!(validate_wheel_presets(&["a".into(), "a".into()]).is_err());
        assert!(
            validate_wheel_presets(&[
                "1".into(),
                "2".into(),
                "3".into(),
                "4".into(),
                "5".into(),
                "6".into(),
                "7".into(),
            ])
            .is_err()
        );
        let ok_grants = parse_grants(&json!({
            "grants": [true, false, false, false, false, false, false, false, false, false]
        }))
        .unwrap();
        assert!(ok_grants[0] && !ok_grants[1]);
        assert!(parse_grants(&json!({"grants": [true]})).is_err());
    }

    #[test]
    fn revision_verification_rejects_stale_or_invalid_values() {
        assert!(verify_revision(5, &json!({})).is_ok());
        assert!(verify_revision(5, &json!({"revision": 5})).is_ok());
        assert!(verify_revision(5, &json!({"revision": 4})).is_err());
        assert!(verify_revision(5, &json!({"revision": "5"})).is_err());
    }

    #[test]
    fn modal_guard_blocks_mutations_and_allows_reads() {
        assert!(blocks_when_modal("save_settings"));
        assert!(blocks_when_modal("update_install"));
        assert!(blocks_when_modal("delete_messages"));
        assert!(blocks_when_modal("packs_import_commit"));
        assert!(blocks_when_modal("open_native"));
        assert!(!blocks_when_modal("packs_state"));
        assert!(!blocks_when_modal("packs_preview_page"));
        assert!(!blocks_when_modal("get_snapshot"));
        assert!(!blocks_when_modal("query_page"));
        assert!(!blocks_when_modal("query_scope_rows"));
        assert!(!blocks_when_modal("set_view_scope"));
        assert!(!blocks_when_modal("get_settings"));
    }

    fn sample_release(tag: &str) -> crate::updates::Release {
        crate::updates::Release {
            version: tag.to_owned(),
            url: format!(
                "https://github.com/TimeseekerKK/ValorantToxicTamer/releases/download/{tag}/ValorantToxicTamer-Setup-{tag}.exe"
            ),
            size: 1024,
            digest: "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .to_owned(),
        }
    }

    #[test]
    fn update_notice_tracks_newer_versions_and_ignores_downgrades() {
        use vtt_storage::preferences::Channel;
        let mut notice = UpdateNotice::default();
        assert!(notice.should_auto_check());
        assert!(!notice.has_update());
        assert_eq!(notice.version(), None);

        // Beta -> older stable downgrade must not trigger a red dot.
        let older_stable = sample_release("v3.3.0");
        notice.record_for_version(Channel::Stable, Some(&older_stable), "3.4.0-beta.3");
        assert!(!notice.should_auto_check());
        assert!(!notice.has_update());
        assert_eq!(notice.version(), None);

        // Beta -> same base stable is newer and triggers a red dot.
        let same_base_stable = sample_release("v3.4.0");
        notice.record_for_version(Channel::Stable, Some(&same_base_stable), "3.4.0-beta.3");
        assert!(notice.has_update());
        assert_eq!(notice.version(), Some("v3.4.0"));
        assert!(notice.available_for(Channel::Stable).is_some());
        assert!(notice.available_for(Channel::Beta).is_none());

        // Switching channel clears the old red dot.
        notice.clear();
        assert!(!notice.has_update());
        assert_eq!(notice.version(), None);
        assert!(notice.available_for(Channel::Stable).is_none());

        // Newer beta triggers red dot on beta channel only.
        let newer_beta = sample_release("v3.4.0-beta.4");
        notice.record_for_version(Channel::Beta, Some(&newer_beta), "3.4.0-beta.3");
        assert!(notice.has_update());
        assert_eq!(notice.version(), Some("v3.4.0-beta.4"));

        // Suppressing auto check preserves existing notice.
        notice.suppress_auto_check();
        assert!(!notice.should_auto_check());
        assert!(notice.has_update());
    }

    #[test]
    fn update_notice_stale_generation_and_channel_mismatch_are_ignored() {
        use vtt_storage::preferences::Channel;
        let mut notice = UpdateNotice::default();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let stale_gen = notice.generation;
        let newer = sample_release("v99.0.0");
        tx.send((Channel::Beta, Ok(Some(newer)))).unwrap();
        notice.rx = Some(rx);

        // Clear bumps generation, invalidating the pending result.
        notice.clear();
        assert!(notice.finish(stale_gen, Channel::Beta).is_none());
        assert!(!notice.has_update());

        // Mismatched channel is ignored even with matching generation.
        let (tx2, rx2) = std::sync::mpsc::sync_channel(1);
        let gen2 = notice.generation;
        tx2.send((Channel::Beta, Ok(Some(sample_release("v99.0.0")))))
            .unwrap();
        notice.rx = Some(rx2);
        assert!(notice.finish(gen2, Channel::Stable).is_none());
        assert!(!notice.has_update());
    }

    #[test]
    fn web_update_syncs_cached_notice_only_when_idle_and_matching_channel() {
        use vtt_storage::preferences::{Channel, Preferences};
        let mut notice = UpdateNotice::default();
        let newer = sample_release("v3.4.0-beta.4");
        notice.record_for_version(Channel::Beta, Some(&newer), "3.4.0-beta.3");

        let mut stable_state = WebUpdate {
            preferences: Preferences {
                channel: Channel::Stable,
                invalid: false,
            },
            worker: None,
            cancel: Arc::new(crate::updates::Cancel::default()),
            received: Arc::new(AtomicU64::new(0)),
            expected: 0,
            available: None,
            verified: None,
            phase: "idle",
            message: String::new(),
        };
        stable_state.sync_from_notice(&notice);
        assert_eq!(stable_state.phase, "idle");
        assert!(stable_state.available.is_none());

        let mut beta_state = WebUpdate {
            preferences: Preferences {
                channel: Channel::Beta,
                invalid: false,
            },
            worker: None,
            cancel: Arc::new(crate::updates::Cancel::default()),
            received: Arc::new(AtomicU64::new(0)),
            expected: 0,
            available: None,
            verified: None,
            phase: "idle",
            message: String::new(),
        };
        beta_state.sync_from_notice(&notice);
        assert_eq!(beta_state.phase, "available");
        assert_eq!(
            beta_state.available.as_ref().map(|r| r.version.as_str()),
            Some("v3.4.0-beta.4")
        );

        let mut up_to_date_state = WebUpdate {
            preferences: Preferences {
                channel: Channel::Beta,
                invalid: false,
            },
            worker: None,
            cancel: Arc::new(crate::updates::Cancel::default()),
            received: Arc::new(AtomicU64::new(0)),
            expected: 0,
            available: None,
            verified: None,
            phase: "up_to_date",
            message: String::new(),
        };
        up_to_date_state.sync_from_notice(&notice);
        assert_eq!(up_to_date_state.phase, "up_to_date");
        assert!(up_to_date_state.available.is_none());
    }
}
