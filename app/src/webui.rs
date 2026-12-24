//! On-demand WebView2 subprocess (`vtt-preview.exe --ui`).
mod assets;

use serde_json::{Value, json};
use std::{env, path::PathBuf, thread, time::Duration};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::WindowExtWindows,
    window::WindowBuilder,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::windows::named_pipe::ClientOptions,
    runtime,
    sync::mpsc as tokio_mpsc,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Dwm::{
        DWM_WINDOW_CORNER_PREFERENCE, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{ICON_BIG, ICON_SMALL, LoadIconW, SendMessageW, WM_SETICON},
};
use windows::core::PCWSTR;
use wry::{
    MemoryUsageLevel, ScrollBarStyle, Theme, WebContext, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const LIMIT: usize = 2 * 1024 * 1024;
const WEBVIEW_BROWSER_ARGS: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter,AutofillServerCommunication,SpellCheck ",
    "--disable-gpu ",
    "--disable-extensions ",
    "--disable-background-networking ",
    "--disable-sync ",
    "--disable-component-update ",
    "--disable-domain-reliability ",
    "--renderer-process-limit=1 ",
    "--disk-cache-size=1 ",
    "--media-cache-size=1 ",
    "--js-flags=--max-old-space-size=64"
);

#[derive(Debug)]
enum UserEvent {
    Ipc(String),
    Eval(String),
    Focus { search: bool, panel: Option<String> },
    RevealFallback,
    TrimMemory,
    Quit,
}

fn origin_prefix(url: &str) -> Option<String> {
    let scheme_end = url.find("://")?;
    let rest = &url[scheme_end + 3..];
    let end = rest
        .find(['/', '?', '#'])
        .map_or(url.len(), |i| scheme_end + 3 + i);
    Some(url[..end].to_ascii_lowercase())
}

fn matches_origin(url: &str, origin: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.strip_prefix(origin).is_some_and(|tail| {
        tail.is_empty() || tail.starts_with('/') || tail.starts_with('?') || tail.starts_with('#')
    })
}

fn is_trusted_url(url: &str, dev_origin: Option<&str>) -> bool {
    if matches_origin(url, "https://vtt.localhost") || matches_origin(url, "vtt://localhost") {
        return true;
    }
    dev_origin.is_some_and(|origin| matches_origin(url, origin))
}

fn webview_data_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("ValorantToxicTamer")
        .join("webview2")
}

fn set_immersive_dark_mode(hwnd_raw: isize, dark: bool) {
    let hwnd = HWND(hwnd_raw as _);
    let value: i32 = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast(),
            size_of::<i32>() as u32,
        );
    }
}

fn emit_window_state(webview: &wry::WebView, maximized: bool) {
    let _ = webview.evaluate_script(&format!(
        "window.__vttBridge&&window.__vttBridge.onEvent({{\"event\":\"window_state\",\"maximized\":{maximized}}});"
    ));
}

fn apply_windows_chrome(hwnd_raw: isize) {
    set_immersive_dark_mode(hwnd_raw, false);
    let hwnd = HWND(hwnd_raw as _);
    unsafe {
        let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        if let Ok(module) = GetModuleHandleW(None)
            && let Ok(icon) = LoadIconW(
                Some(windows::Win32::Foundation::HINSTANCE(module.0)),
                PCWSTR(1 as _),
            )
        {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }
}

fn start_pipe_client(
    pipe_name: String,
    token: String,
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
) -> tokio_mpsc::UnboundedSender<String> {
    let (tx, mut rx) = tokio_mpsc::unbounded_channel::<String>();
    thread::Builder::new()
        .name("vtt-ui-pipe".into())
        .spawn(move || {
            let Ok(rt) = runtime::Builder::new_current_thread().enable_all().build() else {
                let _ = proxy.send_event(UserEvent::Quit);
                return;
            };
            rt.block_on(async move {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
                let client = loop {
                    match ClientOptions::new().open(&pipe_name) {
                        Ok(c) => break c,
                        Err(_) if tokio::time::Instant::now() < deadline => {
                            tokio::time::sleep(Duration::from_millis(15)).await;
                        }
                        Err(_) => {
                            let _ = proxy.send_event(UserEvent::Quit);
                            return;
                        }
                    }
                };
                let (read_half, mut write_half) = tokio::io::split(client);
                let hello = format!("{}\n", json!({ "hello": token }));
                if write_half.write_all(hello.as_bytes()).await.is_err() {
                    let _ = proxy.send_event(UserEvent::Quit);
                    return;
                }
                let writer = tokio::spawn(async move {
                    while let Some(line) = rx.recv().await {
                        if write_half.write_all(line.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                });
                let mut reader = BufReader::new(read_half);
                loop {
                    let mut buf = Vec::new();
                    let ok = (&mut reader)
                        .take(LIMIT as u64)
                        .read_until(b'\n', &mut buf)
                        .await
                        .unwrap_or(0);
                    if ok == 0 || buf.pop() != Some(b'\n') {
                        break;
                    }
                    let Ok(line_str) = String::from_utf8(buf) else {
                        continue;
                    };
                    let Ok(val) = serde_json::from_str::<Value>(&line_str) else {
                        continue;
                    };
                    if val.get("id").is_some() {
                        let _ = proxy.send_event(UserEvent::Eval(format!(
                            "window.__vttBridge&&window.__vttBridge.onMessage({line_str});"
                        )));
                        continue;
                    }
                    match val.get("event").and_then(Value::as_str) {
                        Some("shutdown") => {
                            let _ = proxy.send_event(UserEvent::Quit);
                            break;
                        }
                        Some("focus") => {
                            let search =
                                val.get("search").and_then(Value::as_bool).unwrap_or(false);
                            let panel = val.get("panel").and_then(Value::as_str).map(str::to_owned);
                            let _ = proxy.send_event(UserEvent::Focus { search, panel });
                        }
                        _ => {
                            let _ = proxy.send_event(UserEvent::Eval(format!(
                                "window.__vttBridge&&window.__vttBridge.onEvent({line_str});"
                            )));
                        }
                    }
                }
                writer.abort();
                let _ = proxy.send_event(UserEvent::Quit);
            });
        })
        .expect("spawn pipe client");
    tx
}

pub fn run() -> Result<()> {
    let pipe = env::var("VTT_UI_PIPE").map_err(|_| "缺少 VTT_UI_PIPE")?;
    let token = env::var("VTT_UI_TOKEN").map_err(|_| "缺少 VTT_UI_TOKEN")?;
    let initial_focus_search = env::var("VTT_UI_FOCUS_SEARCH").ok().as_deref() == Some("1");
    let mut pending_panel = env::var("VTT_UI_OPEN_PANEL").ok().filter(|s| !s.is_empty());

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let pipe_tx = start_pipe_client(pipe, token, proxy.clone());

    let window = WindowBuilder::new()
        .with_title("ValorantToxicTamer")
        .with_inner_size(LogicalSize::new(1180.0, 760.0))
        .with_min_inner_size(LogicalSize::new(880.0, 620.0))
        .with_decorations(false)
        .with_resizable(true)
        .with_visible(false)
        .build(&event_loop)?;

    apply_windows_chrome(window.hwnd());

    let mut web_context = WebContext::new(Some(webview_data_dir()));
    let dev_url = if cfg!(debug_assertions) {
        env::var("VTT_UI_DEV_URL").ok().filter(|s| !s.is_empty())
    } else {
        None
    };
    let url = dev_url.clone().unwrap_or_else(|| "vtt://localhost/".into());
    let dev_origin = dev_url.as_deref().and_then(origin_prefix);
    let devtools = cfg!(debug_assertions);

    let nav_origin = dev_origin.clone();
    let ipc_proxy = proxy.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_additional_browser_args(WEBVIEW_BROWSER_ARGS)
        .with_theme(Theme::Light)
        .with_background_color((231, 227, 219, 255))
        .with_scroll_bar_style(ScrollBarStyle::FluentOverlay)
        .with_https_scheme(true)
        .with_custom_protocol("vtt".into(), |_id, req| assets::serve(req.uri().path()))
        .with_url(&url)
        .with_devtools(devtools)
        .with_navigation_handler(move |target| is_trusted_url(&target, nav_origin.as_deref()))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_ipc_handler(move |req| {
            if is_trusted_url(&req.uri().to_string(), dev_origin.as_deref()) {
                let _ = ipc_proxy.send_event(UserEvent::Ipc(req.into_body()));
            }
        })
        .build(&window)?;

    let trim_proxy = proxy.clone();
    let fallback_proxy = proxy;
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(1500));
        let _ = fallback_proxy.send_event(UserEvent::RevealFallback);
    });

    let mut revealed = false;
    let mut bridge_ready = false;
    let mut trim_scheduled = false;
    let mut pending_focus_search = initial_focus_search;
    let mut last_maximized = window.is_maximized();

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => {
                if bridge_ready && window.is_maximized() != last_maximized {
                    last_maximized = window.is_maximized();
                    emit_window_state(&webview, last_maximized);
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(false),
                ..
            } => {
                let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
            }
            Event::UserEvent(UserEvent::Quit) => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::TrimMemory) => {
                let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
            }
            Event::UserEvent(UserEvent::RevealFallback) => {
                if !revealed {
                    revealed = true;
                    window.set_visible(true);
                    window.set_focus();
                }
                if !trim_scheduled {
                    trim_scheduled = true;
                    let tx = trim_proxy.clone();
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(1500));
                        let _ = tx.send_event(UserEvent::TrimMemory);
                    });
                }
            }
            Event::UserEvent(UserEvent::Focus { search, panel }) => {
                if !revealed {
                    revealed = true;
                    window.set_visible(true);
                }
                if window.is_minimized() {
                    window.set_minimized(false);
                }
                window.set_focus();
                if bridge_ready {
                    if search {
                        let _ = webview.evaluate_script(
                            "window.__vttBridge&&window.__vttBridge.onEvent({\"event\":\"focus_search\"});",
                        );
                    }
                    if let Some(panel) = panel {
                        let ev = json!({"event": "open_panel", "panel": panel});
                        let _ = webview.evaluate_script(&format!(
                            "window.__vttBridge&&window.__vttBridge.onEvent({ev});"
                        ));
                    }
                } else {
                    pending_focus_search |= search;
                    if let Some(panel) = panel {
                        pending_panel = Some(panel);
                    }
                }
            }
            Event::UserEvent(UserEvent::Eval(js)) => {
                let _ = webview.evaluate_script(&js);
            }
            Event::UserEvent(UserEvent::Ipc(raw)) => {
                let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                    return;
                };
                if let Some(cmd) = val.get("window").and_then(Value::as_str) {
                    match cmd {
                        "ready" => {
                            bridge_ready = true;
                            emit_window_state(&webview, last_maximized);
                            if !revealed {
                                revealed = true;
                                window.set_visible(true);
                                window.set_focus();
                            }
                            if !trim_scheduled {
                                trim_scheduled = true;
                                let tx = trim_proxy.clone();
                                thread::spawn(move || {
                                    thread::sleep(Duration::from_millis(1500));
                                    let _ = tx.send_event(UserEvent::TrimMemory);
                                });
                            }
                            if pending_focus_search {
                                pending_focus_search = false;
                                let _ = webview.evaluate_script(
                                    "window.__vttBridge&&window.__vttBridge.onEvent({\"event\":\"focus_search\"});",
                                );
                            }
                            if let Some(panel) = pending_panel.take() {
                                let ev = json!({"event": "open_panel", "panel": panel});
                                let _ = webview.evaluate_script(&format!(
                                    "window.__vttBridge&&window.__vttBridge.onEvent({ev});"
                                ));
                            }
                        }
                        "drag" => {
                            let _ = window.drag_window();
                        }
                        "minimize" => {
                            window.set_minimized(true);
                            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
                        }
                        "toggle_maximize" => {
                            window.set_maximized(!window.is_maximized());
                            last_maximized = window.is_maximized();
                            if bridge_ready {
                                emit_window_state(&webview, last_maximized);
                            }
                        }
                        "set_theme" => {
                            let dark = val.get("dark").and_then(Value::as_bool).unwrap_or(false);
                            set_immersive_dark_mode(window.hwnd(), dark);
                        }
                        "close" => *control_flow = ControlFlow::Exit,
                        _ => (),
                    }
                    return;
                }
                if let Ok(mut line) = serde_json::to_string(&val) {
                    line.push('\n');
                    let _ = pipe_tx.send(line);
                }
            }
            _ => (),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_url_validation_blocks_spoofing_and_external_origins() {
        assert!(is_trusted_url("https://vtt.localhost/", None));
        assert!(is_trusted_url("https://vtt.localhost/assets/app.js", None));
        assert!(is_trusted_url("vtt://localhost/", None));
        assert!(is_trusted_url("VTT://LOCALHOST/?x=1", None));

        assert!(!is_trusted_url("https://vtt.localhost.evil.com/", None));
        assert!(!is_trusted_url("https://example.com/", None));
        assert!(!is_trusted_url("file:///C:/test.html", None));
        assert!(!is_trusted_url("javascript:alert(1)", None));

        let dev = origin_prefix("http://127.0.0.1:5173/index.html");
        assert_eq!(dev.as_deref(), Some("http://127.0.0.1:5173"));
        assert!(is_trusted_url("http://127.0.0.1:5173/app", dev.as_deref()));
        assert!(!is_trusted_url(
            "http://127.0.0.1:5173.evil.com/",
            dev.as_deref()
        ));
    }

    #[test]
    fn browser_args_keep_wry_defaults_and_memory_limits() {
        for flag in [
            "msWebOOUI",
            "msPdfOOUI",
            "msSmartScreenProtection",
            "--disable-gpu",
            "--disk-cache-size=1",
            "--js-flags=--max-old-space-size=64",
        ] {
            assert!(
                WEBVIEW_BROWSER_ARGS.contains(flag),
                "missing expected WebView2 flag: {flag}"
            );
        }
    }
}
