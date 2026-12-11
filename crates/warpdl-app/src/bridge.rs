use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const BRIDGE_PORT: u16 = 48921;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncomingRequest {
    pub url: String,
    #[serde(default)]
    pub audio_url: Option<String>,
    pub filename: Option<String>,
    pub referer: Option<String>,
    pub cookie: Option<String>,
    pub user_agent: Option<String>,
    pub dest_dir: Option<String>,
    #[serde(default)]
    pub subfolder: Option<String>,
    #[serde(default)]
    pub trim_start: Option<f64>,
    #[serde(default)]
    pub trim_end: Option<f64>,
    #[serde(default)]
    pub meta_title: Option<String>,
    #[serde(default)]
    pub meta_artist: Option<String>,
    #[serde(default)]
    pub meta_album: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeItemStatus {
    pub id: u64,
    pub filename: String,
    pub state: String, // "Queued" | "Probing" | "Downloading" | "Paused" | "Completed" | "Cancelled" | "Failed"
    pub downloaded_bytes: u64,
    pub total_size: Option<u64>,
    pub speed_mbs: f64,
    pub supports_ranges: bool,
    pub error: Option<String>,
    pub output_path: Option<String>,
    #[serde(default)]
    pub subfolder: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct BridgeStatusSnapshot {
    pub dest_dir: String,
    pub threads: usize,
    pub auto_sort: bool,
    #[serde(default)]
    pub lang: String,
    pub active_count: usize,
    pub items: Vec<BridgeItemStatus>,
}

#[derive(Debug, Clone, Deserialize)]
struct ConfigUpdateRequest {
    dest_dir: Option<String>,
    threads: Option<usize>,
    #[serde(default)]
    auto_sort: Option<bool>,
    #[serde(default)]
    lang: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct OpenRequest {
    path: String,
    action: String, // "folder" | "file"
}

#[derive(Debug, Clone, Deserialize)]
struct IdRequest {
    id: u64,
}

pub enum BridgeCommand {
    AddDownload(Box<IncomingRequest>),
    CancelDownload(u64),
    PauseDownload(u64),
    ResumeDownload(u64),
    RemoveDownload(u64),
    ExtractAudio(u64),
    ClearFinished,
    SetDestDir(String),
    SetThreads(usize),
    SetAutoSort(bool),
    SetLang(String),
    PickFolder,
}

pub fn show_window_native(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };
        let hwnd = hwnd_raw as windows_sys::Win32::Foundation::HWND;
        ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}

pub fn post_close_native(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let hwnd = hwnd_raw as windows_sys::Win32::Foundation::HWND;
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
}

pub const WM_APP_WAKE: u32 = 0x8001;

pub fn post_wake_native(wake_hwnd_raw: isize) {
    if wake_hwnd_raw == 0 {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
        let hwnd = wake_hwnd_raw as windows_sys::Win32::Foundation::HWND;
        PostMessageW(hwnd, WM_APP_WAKE, 0, 0);
    }
}

pub struct BridgeShared {
    pub commands: Mutex<VecDeque<BridgeCommand>>,
    pub status: Mutex<BridgeStatusSnapshot>,
    pub known_outputs: Mutex<VecDeque<String>>,
    pub known_outputs_by_id: Mutex<HashMap<u64, String>>,
    pub known_output_id_order: Mutex<VecDeque<u64>>,
    pub cmd_notify: tokio::sync::Notify,
    pub hwnd: AtomicIsize,
    pub wake_hwnd: AtomicIsize,
    pub ui_ctx: Mutex<Option<egui::Context>>,
    pub show_requested: AtomicBool,
    pub quit_requested: AtomicBool,
}

impl BridgeShared {
    pub fn new() -> Self {
        Self {
            commands: Mutex::new(VecDeque::new()),
            status: Mutex::new(BridgeStatusSnapshot::default()),
            known_outputs: Mutex::new(VecDeque::new()),
            known_outputs_by_id: Mutex::new(HashMap::new()),
            known_output_id_order: Mutex::new(VecDeque::new()),
            cmd_notify: tokio::sync::Notify::new(),
            hwnd: AtomicIsize::new(0),
            wake_hwnd: AtomicIsize::new(0),
            ui_ctx: Mutex::new(None),
            show_requested: AtomicBool::new(false),
            quit_requested: AtomicBool::new(false),
        }
    }

    pub fn set_hwnd(&self, hwnd: isize) {
        self.hwnd.store(hwnd, Ordering::Relaxed);
    }

    pub fn set_wake_hwnd(&self, hwnd: isize) {
        self.wake_hwnd.store(hwnd, Ordering::Relaxed);
    }

    pub fn set_ui_ctx(&self, ctx: Option<egui::Context>) {
        if let Ok(mut guard) = self.ui_ctx.lock() {
            *guard = ctx;
        }
    }

    pub fn request_repaint_if_open(&self) {
        if let Ok(guard) = self.ui_ctx.lock() {
            if let Some(ctx) = guard.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    pub fn request_show_ui(&self) {
        self.show_requested.store(true, Ordering::SeqCst);
        let hwnd = self.hwnd.load(Ordering::Relaxed);
        if hwnd != 0 {
            show_window_native(hwnd);
            self.request_repaint_if_open();
        } else {
            post_wake_native(self.wake_hwnd.load(Ordering::Relaxed));
        }
    }

    pub fn request_quit(&self) {
        self.quit_requested.store(true, Ordering::SeqCst);
        let hwnd = self.hwnd.load(Ordering::Relaxed);
        if hwnd != 0 {
            post_close_native(hwnd);
            self.request_repaint_if_open();
        } else {
            post_wake_native(self.wake_hwnd.load(Ordering::Relaxed));
        }
    }

    pub fn push_command(&self, cmd: BridgeCommand) {
        if let Ok(mut guard) = self.commands.lock() {
            guard.push_back(cmd);
        }
        self.cmd_notify.notify_one();
    }

    pub fn record_known_output(&self, path: &str) {
        if let Ok(mut guard) = self.known_outputs.lock() {
            if !guard.iter().any(|p| paths_equal(Path::new(p), Path::new(path))) {
                if guard.len() >= 100 {
                    guard.pop_front();
                }
                guard.push_back(path.to_string());
            }
        }
    }

    pub fn record_output_for_id(&self, id: u64, path: &str) {
        self.record_known_output(path);
        let mut map = self.known_outputs_by_id.lock().unwrap();
        let mut order = self.known_output_id_order.lock().unwrap();
        if !map.contains_key(&id) {
            if order.len() >= 500 {
                if let Some(oldest) = order.pop_front() {
                    map.remove(&oldest);
                }
            }
            order.push_back(id);
        }
        map.insert(id, path.to_string());
    }

    pub fn lookup_output_by_id(&self, id: u64) -> Option<PathBuf> {
        if let Ok(map) = self.known_outputs_by_id.lock() {
            if let Some(p) = map.get(&id) {
                return Some(PathBuf::from(p));
            }
        }
        if let Ok(st) = self.status.lock() {
            if let Some(it) = st.items.iter().find(|it| it.id == id) {
                if let Some(ref op) = it.output_path {
                    return Some(PathBuf::from(op));
                }
            }
        }
        None
    }
}

pub fn audio_mime_for_path(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp3" => Some("audio/mpeg"),
        "m4a" | "mp4" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "ogg" | "opus" => Some("audio/ogg"),
        "flac" => Some("audio/flac"),
        "wav" => Some("audio/wav"),
        _ => None,
    }
}

fn parse_stream_id_from_path(path: &str) -> Option<u64> {
    let (route, query) = path.split_once('?')?;
    if route != "/stream" {
        return None;
    }
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "id" {
                return v.trim().parse::<u64>().ok();
            }
        }
    }
    None
}

fn parse_single_http_range(header_val: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header_val.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (start_str, end_str) = spec.split_once('-')?;
    if start_str.is_empty() {
        let suffix = end_str.trim().parse::<u64>().ok()?.min(total_len);
        if suffix == 0 {
            return None;
        }
        return Some((total_len - suffix, total_len - 1));
    }
    let start = start_str.trim().parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_str.trim().is_empty() {
        total_len - 1
    } else {
        end_str.trim().parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        None
    } else {
        Some((start, end))
    }
}

async fn handle_audio_stream_request(
    sock: &mut tokio::net::TcpStream,
    method: &str,
    path: &str,
    head_str: &str,
    allowed_origin: Option<&str>,
    sh: &BridgeShared,
) {
    let acao_line = allowed_origin
        .map(|o| format!("Access-Control-Allow-Origin: {o}\r\nVary: Origin\r\n"))
        .unwrap_or_default();
    let write_simple = |s: &'static str, msg: &'static str| {
        format!(
            "HTTP/1.1 {s}\r\n{acao_line}Content-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{msg}",
            msg.len()
        )
    };

    let Some(id) = parse_stream_id_from_path(path) else {
        let _ = sock.write_all(write_simple("400 Bad Request", "bad id").as_bytes()).await;
        return;
    };
    let Some(file_path) = sh.lookup_output_by_id(id) else {
        let _ = sock.write_all(write_simple("404 Not Found", "not found").as_bytes()).await;
        return;
    };
    let Some(mime) = audio_mime_for_path(&file_path) else {
        let _ = sock.write_all(write_simple("403 Forbidden", "not audio").as_bytes()).await;
        return;
    };
    let Ok(mut file) = tokio::fs::File::open(&file_path).await else {
        let _ = sock.write_all(write_simple("404 Not Found", "missing file").as_bytes()).await;
        return;
    };
    let Ok(meta) = file.metadata().await else {
        let _ = sock.write_all(write_simple("500 Internal Server Error", "stat err").as_bytes()).await;
        return;
    };
    let total_len = meta.len();

    let range_hdr = head_str
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim());

    let (status, start, end, is_partial) = match range_hdr {
        Some(rh) => match parse_single_http_range(rh, total_len) {
            Some((s, e)) => ("206 Partial Content", s, e, true),
            None => {
                let hdr = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\n{acao_line}Content-Range: bytes */{total_len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                return;
            }
        },
        None => ("200 OK", 0, total_len.saturating_sub(1), false),
    };

    let content_len = if total_len == 0 { 0 } else { end - start + 1 };
    let content_range_line = if is_partial {
        format!("Content-Range: bytes {start}-{end}/{total_len}\r\n")
    } else {
        String::new()
    };
    let resp_hdr = format!(
        "HTTP/1.1 {status}\r\n{acao_line}Access-Control-Allow-Headers: Content-Type, Range\r\nAccess-Control-Expose-Headers: Content-Range, Content-Length, Accept-Ranges\r\nAccept-Ranges: bytes\r\n{content_range_line}Content-Type: {mime}\r\nContent-Length: {content_len}\r\nConnection: close\r\n\r\n"
    );
    if sock.write_all(resp_hdr.as_bytes()).await.is_err() {
        return;
    }
    if method == "HEAD" || content_len == 0 {
        return;
    }
    if start > 0 && file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return;
    }

    let mut remaining = content_len;
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        match file.read(&mut buf[..want]).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if sock.write_all(&buf[..n]).await.is_err() {
                    break;
                }
                remaining -= n as u64;
            }
        }
    }
}

pub fn paths_equal(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        let na = a
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_string();
        let nb = b
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_string();
        na.eq_ignore_ascii_case(&nb)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

pub fn parse_cli_arg(arg: &str) -> Option<IncomingRequest> {
    let trimmed = arg.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Some(IncomingRequest {
            url: trimmed.to_string(),
            audio_url: None,
            filename: None,
            referer: None,
            cookie: None,
            user_agent: None,
            dest_dir: None,
            subfolder: None,
            trim_start: None,
            trim_end: None,
            meta_title: None,
            meta_artist: None,
            meta_album: None,
            cover_url: None,
        });
    }
    if let Some(rest) = trimmed.strip_prefix("warpdl://") {
        if let Some(query) = rest.strip_prefix("add?").or_else(|| rest.strip_prefix("add/?")) {
            let mut url = None;
            let mut filename = None;
            let mut trim_start = None;
            let mut trim_end = None;
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    match k {
                        "url" => url = Some(percent_decode(v, false)),
                        "filename" => filename = Some(percent_decode(v, true)),
                        "trim_start" => trim_start = percent_decode(v, false).parse::<f64>().ok(),
                        "trim_end" => trim_end = percent_decode(v, false).parse::<f64>().ok(),
                        _ => {}
                    }
                }
            }
            if let Some(u) = url {
                if warpdl_core::is_allowed_download_url(&u) {
                    return Some(IncomingRequest {
                        url: u,
                        audio_url: None,
                        filename: filename.filter(|s| !s.trim().is_empty()),
                        referer: None,
                        cookie: None,
                        user_agent: None,
                        dest_dir: None,
                        subfolder: None,
                        trim_start,
                        trim_end,
                        meta_title: None,
                        meta_artist: None,
                        meta_album: None,
                        cover_url: None,
                    });
                }
            }
        } else {
            let decoded = percent_decode(rest, false);
            if warpdl_core::is_allowed_download_url(&decoded) {
                return Some(IncomingRequest {
                    url: decoded,
                    audio_url: None,
                    filename: None,
                    referer: None,
                    cookie: None,
                    user_agent: None,
                    dest_dir: None,
                    subfolder: None,
                    trim_start: None,
                    trim_end: None,
                    meta_title: None,
                    meta_artist: None,
                    meta_album: None,
                    cover_url: None,
                });
            }
        }
    }
    None
}

fn percent_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        } else if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn is_wake_arg(arg: &str) -> bool {
    let trimmed = arg.trim().trim_end_matches('/');
    trimmed.eq_ignore_ascii_case("warpdl://wake")
}

pub fn try_ping_running_instance() -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], BRIDGE_PORT).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    let http_req = format!(
        "GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{BRIDGE_PORT}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(http_req.as_bytes()).is_err() {
        return false;
    }
    let mut resp = [0u8; 64];
    match stream.read(&mut resp) {
        Ok(n) if n > 0 => String::from_utf8_lossy(&resp[..n]).contains("200 OK"),
        _ => false,
    }
}

pub fn try_show_running_instance() -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], BRIDGE_PORT).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    let http_req = format!(
        "POST /show HTTP/1.1\r\nHost: 127.0.0.1:{BRIDGE_PORT}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(http_req.as_bytes()).is_err() {
        return false;
    }
    let mut resp = [0u8; 64];
    match stream.read(&mut resp) {
        Ok(n) if n > 0 => String::from_utf8_lossy(&resp[..n]).contains("200 OK"),
        _ => false,
    }
}

pub fn try_forward_to_running_instance(req: &IncomingRequest) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], BRIDGE_PORT).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    let Ok(body) = serde_json::to_vec(req) else {
        return false;
    };
    let http_req = format!(
        "POST /add HTTP/1.1\r\nHost: 127.0.0.1:{BRIDGE_PORT}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    if stream.write_all(http_req.as_bytes()).is_err() || stream.write_all(&body).is_err() {
        return false;
    }
    let mut resp = [0u8; 64];
    match stream.read(&mut resp) {
        Ok(n) if n > 0 => String::from_utf8_lossy(&resp[..n]).contains("200 OK"),
        _ => false,
    }
}

pub async fn run_bridge_server(
    shared: Arc<BridgeShared>,
    listening_flag: Arc<std::sync::atomic::AtomicBool>,
) {
    let addr = format!("127.0.0.1:{BRIDGE_PORT}");
    let Ok(listener) = TcpListener::bind(&addr).await else {
        listening_flag.store(false, std::sync::atomic::Ordering::Relaxed);
        return;
    };
    listening_flag.store(true, std::sync::atomic::Ordering::Relaxed);

    while let Ok((mut sock, _)) = listener.accept().await {
        let sh = Arc::clone(&shared);
        tokio::spawn(async move {
            let mut raw = Vec::with_capacity(4096);
            let mut tmp = [0u8; 4096];
            let header_end;
            loop {
                match tokio::time::timeout(Duration::from_secs(5), sock.read(&mut tmp)).await {
                    Ok(Ok(0)) | Ok(Err(_)) | Err(_) => return,
                    Ok(Ok(n)) => {
                        raw.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = find_header_end(&raw) {
                            header_end = pos;
                            break;
                        }
                        if raw.len() > 32 * 1024 {
                            return;
                        }
                    }
                }
            }

            let head_str = String::from_utf8_lossy(&raw[..header_end]).into_owned();
            let mut lines = head_str.lines();
            let first = lines.next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();

            let content_len: usize = lines
                .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                .and_then(|l| l.split_once(':'))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0)
                .min(256 * 1024);

            while raw.len() < header_end + content_len {
                match tokio::time::timeout(Duration::from_secs(5), sock.read(&mut tmp)).await {
                    Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
                    Ok(Ok(n)) => raw.extend_from_slice(&tmp[..n]),
                }
            }

            let body = &raw[header_end..raw.len().min(header_end + content_len)];

            let sec = validate_bridge_request_security(&method, &path, &head_str, body.len());
            let allowed_origin = match sec {
                Ok(orig) => orig,
                Err((status, resp_body)) => {
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    return;
                }
            };

            if (method == "GET" || method == "HEAD") && path.starts_with("/stream?") {
                handle_audio_stream_request(
                    &mut sock,
                    &method,
                    &path,
                    &head_str,
                    allowed_origin.as_deref(),
                    &sh,
                )
                .await;
                return;
            }

            let (status, resp_body) =
                handle_bridge_http_request(&method, &path, body, &sh);

            let acao_hdr = allowed_origin
                .as_deref()
                .map(|o| format!("Access-Control-Allow-Origin: {o}\r\nVary: Origin\r\n"))
                .unwrap_or_default();
            let resp = format!(
                "HTTP/1.1 {status}\r\n{acao_hdr}Access-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Range\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });
    }
}

fn find_header_ci<'a>(head_str: &'a str, name: &str) -> Option<&'a str> {
    head_str
        .lines()
        .skip(1)
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            if k.trim().eq_ignore_ascii_case(name) {
                Some(v.trim())
            } else {
                None
            }
        })
}

fn is_allowed_extension_origin(origin: &str) -> bool {
    if origin.is_empty() || origin.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let low = origin.to_ascii_lowercase();
    let rest = if let Some(r) = low.strip_prefix("chrome-extension://") {
        r
    } else if let Some(r) = low.strip_prefix("moz-extension://") {
        r
    } else if let Some(r) = low.strip_prefix("extension://") {
        r
    } else if let Some(r) = low.strip_prefix("safari-web-extension://") {
        r
    } else {
        return false;
    };
    !rest.is_empty() && !rest.contains('/')
}

fn is_allowed_bridge_host(host: &str) -> bool {
    let low = host.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "127.0.0.1:48921" | "localhost:48921" | "[::1]:48921"
    )
}

fn validate_bridge_request_security(
    method: &str,
    path: &str,
    head_str: &str,
    body_len: usize,
) -> Result<Option<String>, (&'static str, &'static str)> {
    if let Some(host) = find_header_ci(head_str, "host") {
        if !is_allowed_bridge_host(host) {
            return Err(("403 Forbidden", r#"{"ok":false,"error":"forbidden host"}"#));
        }
    }

    let allowed_origin = match find_header_ci(head_str, "origin") {
        Some(orig) => {
            if !is_allowed_extension_origin(orig) {
                return Err(("403 Forbidden", r#"{"ok":false,"error":"forbidden origin"}"#));
            }
            Some(orig.to_string())
        }
        None => {
            if let Some(sfs) = find_header_ci(head_str, "sec-fetch-site") {
                if !sfs.eq_ignore_ascii_case("none") {
                    return Err(("403 Forbidden", r#"{"ok":false,"error":"forbidden fetch site"}"#));
                }
            }
            if let Some(referer) = find_header_ci(head_str, "referer") {
                let origin_part = referer
                    .split('/')
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("/");
                if !is_allowed_extension_origin(&origin_part) {
                    return Err(("403 Forbidden", r#"{"ok":false,"error":"forbidden referer"}"#));
                }
            }
            None
        }
    };

    if method == "POST" {
        let needs_json = body_len > 0
            || matches!(
                path,
                "/add" | "/cancel" | "/pause" | "/resume" | "/remove" | "/extract_audio" | "/config" | "/open"
            );
        if needs_json {
            let ct = find_header_ci(head_str, "content-type")
                .map(|v| v.to_ascii_lowercase())
                .unwrap_or_default();
            if !ct.starts_with("application/json") {
                return Err((
                    "415 Unsupported Media Type",
                    r#"{"ok":false,"error":"json required"}"#,
                ));
            }
        }
    }

    Ok(allowed_origin)
}

fn handle_bridge_http_request(
    method: &str,
    path: &str,
    body: &[u8],
    sh: &BridgeShared,
) -> (&'static str, String) {
    let wake_ui = || {
        sh.request_repaint_if_open();
    };

    match (method, path) {
        ("OPTIONS", _) => ("204 No Content", String::new()),
        ("GET", "/ping") => (
            "200 OK",
            format!(r#"{{"app":"WarpDL","version":"{}"}}"#, env!("CARGO_PKG_VERSION")),
        ),
        ("GET", "/status") => {
            let snap = sh.status.lock().unwrap().clone();
            let json = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string());
            ("200 OK", json)
        }
        ("POST", "/show") => {
            sh.request_show_ui();
            ("200 OK", r#"{"ok":true}"#.to_string())
        }
        ("POST", "/add") => match serde_json::from_slice::<IncomingRequest>(body) {
            Ok(req) if warpdl_core::is_allowed_download_url(&req.url) => {
                sh.push_command(BridgeCommand::AddDownload(Box::new(req)));
                wake_ui();
                ("200 OK", r#"{"ok":true}"#.to_string())
            }
            _ => (
                "400 Bad Request",
                r#"{"ok":false,"error":"invalid url"}"#.to_string(),
            ),
        },
        ("POST", "/cancel") => match serde_json::from_slice::<IdRequest>(body) {
            Ok(req) => {
                sh.push_command(BridgeCommand::CancelDownload(req.id));
                wake_ui();
                ("200 OK", r#"{"ok":true}"#.to_string())
            }
            Err(_) => ("400 Bad Request", r#"{"ok":false}"#.to_string()),
        },
        ("POST", "/pause") => match serde_json::from_slice::<IdRequest>(body) {
            Ok(req) => {
                sh.push_command(BridgeCommand::PauseDownload(req.id));
                wake_ui();
                ("200 OK", r#"{"ok":true}"#.to_string())
            }
            Err(_) => ("400 Bad Request", r#"{"ok":false}"#.to_string()),
        },
        ("POST", "/resume") => match serde_json::from_slice::<IdRequest>(body) {
            Ok(req) => {
                sh.push_command(BridgeCommand::ResumeDownload(req.id));
                wake_ui();
                ("200 OK", r#"{"ok":true}"#.to_string())
            }
            Err(_) => ("400 Bad Request", r#"{"ok":false}"#.to_string()),
        },
        ("POST", "/remove") => match serde_json::from_slice::<IdRequest>(body) {
            Ok(req) => {
                sh.push_command(BridgeCommand::RemoveDownload(req.id));
                wake_ui();
                ("200 OK", r#"{"ok":true}"#.to_string())
            }
            Err(_) => ("400 Bad Request", r#"{"ok":false}"#.to_string()),
        },
        ("POST", "/extract_audio") => match serde_json::from_slice::<IdRequest>(body) {
            Ok(req) => {
                sh.push_command(BridgeCommand::ExtractAudio(req.id));
                wake_ui();
                ("200 OK", r#"{"ok":true}"#.to_string())
            }
            Err(_) => ("400 Bad Request", r#"{"ok":false}"#.to_string()),
        },
        ("POST", "/clear") => {
            sh.push_command(BridgeCommand::ClearFinished);
            wake_ui();
            ("200 OK", r#"{"ok":true}"#.to_string())
        }
        ("POST", "/config") => match serde_json::from_slice::<ConfigUpdateRequest>(body) {
            Ok(cfg) => {
                if let Some(dir) = cfg.dest_dir {
                    let t = dir.trim().to_string();
                    if !t.is_empty() {
                        sh.push_command(BridgeCommand::SetDestDir(t));
                    }
                }
                if let Some(th) = cfg.threads {
                    sh.push_command(BridgeCommand::SetThreads(th.clamp(1, 64)));
                }
                if let Some(asort) = cfg.auto_sort {
                    sh.push_command(BridgeCommand::SetAutoSort(asort));
                }
                if let Some(lang) = cfg.lang {
                    let l = lang.trim().to_string();
                    if !l.is_empty() {
                        sh.push_command(BridgeCommand::SetLang(l));
                    }
                }
                wake_ui();
                ("200 OK", r#"{"ok":true}"#.to_string())
            }
            Err(_) => ("400 Bad Request", r#"{"ok":false}"#.to_string()),
        },
        ("POST", "/pick_folder") => {
            sh.push_command(BridgeCommand::PickFolder);
            sh.request_show_ui();
            ("200 OK", r#"{"ok":true,"started":true}"#.to_string())
        }
        ("POST", "/open") => match serde_json::from_slice::<OpenRequest>(body) {
            Ok(req) => {
                let snap = sh.status.lock().unwrap().clone();
                let req_path = PathBuf::from(req.path.trim());
                let sorted_root = warpdl_core::warpdl_root_dir(Path::new(&snap.dest_dir));
                let is_dest_dir = paths_equal(Path::new(&snap.dest_dir), &req_path)
                    || paths_equal(&sorted_root, &req_path);
                let is_known_in_status = snap
                    .items
                    .iter()
                    .filter_map(|it| it.output_path.as_deref())
                    .any(|op| paths_equal(Path::new(op), &req_path));
                let is_known_in_history = sh
                    .known_outputs
                    .lock()
                    .map(|ko| ko.iter().any(|op| paths_equal(Path::new(op), &req_path)))
                    .unwrap_or(false);
                let is_known_output = is_known_in_status || is_known_in_history;

                if !is_dest_dir && !is_known_output {
                    ("403 Forbidden", r#"{"ok":false,"error":"forbidden path"}"#.to_string())
                } else if req.action == "file" && is_known_output && req_path.is_file() {
                    let clean = req_path.to_string_lossy().replace('/', "\\");
                    let _ = Command::new("explorer.exe").arg(clean).spawn();
                    ("200 OK", r#"{"ok":true}"#.to_string())
                } else if is_known_output && !is_dest_dir {
                    crate::open_in_explorer_select(&req_path);
                    ("200 OK", r#"{"ok":true}"#.to_string())
                } else {
                    let _ = std::fs::create_dir_all(&req_path);
                    let clean = req_path.to_string_lossy().replace('/', "\\");
                    let _ = Command::new("explorer.exe").arg(clean).spawn();
                    ("200 OK", r#"{"ok":true}"#.to_string())
                }
            }
            Err(_) => ("400 Bad Request", r#"{"ok":false}"#.to_string()),
        },
        _ => ("404 Not Found", r#"{"error":"not found"}"#.to_string()),
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|pos| pos + 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_arg_preserves_plus_in_urls() {
        let r1 = parse_cli_arg("warpdl://https://example.com/a+b/file+v1.zip").unwrap();
        assert_eq!(r1.url, "https://example.com/a+b/file+v1.zip");

        let r2 = parse_cli_arg("warpdl://add?url=https%3A%2F%2Fexample.com%2Fa+b.zip&filename=My+File.zip&trim_start=12.5&trim_end=45").unwrap();
        assert_eq!(r2.url, "https://example.com/a+b.zip");
        assert_eq!(r2.filename.as_deref(), Some("My File.zip"));
        assert_eq!(r2.trim_start, Some(12.5));
        assert_eq!(r2.trim_end, Some(45.0));
    }

    #[test]
    fn paths_equal_handles_case_and_slashes() {
        assert!(paths_equal(
            Path::new(r"G:\Downloads\"),
            Path::new("g:/downloads")
        ));
    }

    #[test]
    fn bridge_open_allows_known_history_and_blocks_unknown() {
        let sh = BridgeShared::new();
        {
            let mut st = sh.status.lock().unwrap();
            st.dest_dir = r"G:\TestDL".to_string();
        }
        sh.record_known_output(r"G:\TestDL\old_file.zip");

        let (st_ok, _) = handle_bridge_http_request(
            "POST",
            "/open",
            br#"{"path":"g:/testdl/old_file.zip","action":"folder"}"#,
            &sh,
        );
        assert_eq!(st_ok, "200 OK");

        let (st_forbid, _) = handle_bridge_http_request(
            "POST",
            "/open",
            br#"{"path":"C:\\Windows\\System32\\cmd.exe","action":"file"}"#,
            &sh,
        );
        assert_eq!(st_forbid, "403 Forbidden");
    }

    #[test]
    fn bridge_add_queues_valid_url_and_rejects_invalid() {
        let sh = BridgeShared::new();
        let (st_bad, _) = handle_bridge_http_request(
            "POST",
            "/add",
            br#"{"url":"file:///C:/secret.txt"}"#,
            &sh,
        );
        assert_eq!(st_bad, "400 Bad Request");

        let (st_ok, _) = handle_bridge_http_request(
            "POST",
            "/add",
            br#"{"url":"https://example.com/file.bin","filename":"file.bin"}"#,
            &sh,
        );
        assert_eq!(st_ok, "200 OK");

        let (st_cancel, _) = handle_bridge_http_request(
            "POST",
            "/cancel",
            br#"{"id":42}"#,
            &sh,
        );
        assert_eq!(st_cancel, "200 OK");

        let (st_clear, _) = handle_bridge_http_request("POST", "/clear", b"{}", &sh);
        assert_eq!(st_clear, "200 OK");
        assert!(parse_cli_arg("warpdl://wake").is_none());
        assert_eq!(sh.commands.lock().unwrap().len(), 3);
    }

    #[test]
    fn audio_stream_helpers_validate_extensions_and_ranges() {
        assert_eq!(audio_mime_for_path(Path::new("track.mp3")), Some("audio/mpeg"));
        assert_eq!(audio_mime_for_path(Path::new("song.m4a")), Some("audio/mp4"));
        assert!(audio_mime_for_path(Path::new("evil.exe")).is_none());
        assert_eq!(parse_stream_id_from_path("/stream?id=42"), Some(42));
        assert_eq!(parse_stream_id_from_path("/other?id=42"), None);
        assert_eq!(parse_single_http_range("bytes=0-1023", 5000), Some((0, 1023)));
        assert_eq!(parse_single_http_range("bytes=100-", 5000), Some((100, 4999)));
        assert_eq!(parse_single_http_range("bytes=9000-9999", 5000), None);
    }

    #[test]
    fn bridge_security_blocks_web_origins_dns_rebinding_and_form_csrf() {
        let evil_get = "GET /status HTTP/1.1\r\nHost: 127.0.0.1:48921\r\nOrigin: https://evil.com\r\n\r\n";
        assert_eq!(
            validate_bridge_request_security("GET", "/status", evil_get, 0).unwrap_err().0,
            "403 Forbidden"
        );

        let null_orig = "POST /open HTTP/1.1\r\nHost: 127.0.0.1:48921\r\nOrigin: null\r\nContent-Type: application/json\r\n\r\n";
        assert_eq!(
            validate_bridge_request_security("POST", "/open", null_orig, 10).unwrap_err().0,
            "403 Forbidden"
        );

        let rebind = "GET /status HTTP/1.1\r\nHost: evil.attacker:48921\r\n\r\n";
        assert_eq!(
            validate_bridge_request_security("GET", "/status", rebind, 0).unwrap_err().0,
            "403 Forbidden"
        );

        let form_csrf = "POST /add HTTP/1.1\r\nHost: 127.0.0.1:48921\r\nOrigin: chrome-extension://abcdefghijklmnop\r\nContent-Type: text/plain\r\n\r\n";
        assert_eq!(
            validate_bridge_request_security("POST", "/add", form_csrf, 10).unwrap_err().0,
            "415 Unsupported Media Type"
        );

        let ext_ok = "POST /add HTTP/1.1\r\nHost: 127.0.0.1:48921\r\nOrigin: chrome-extension://abcdefghijklmnop\r\nContent-Type: application/json\r\n\r\n";
        assert_eq!(
            validate_bridge_request_security("POST", "/add", ext_ok, 12).unwrap(),
            Some("chrome-extension://abcdefghijklmnop".to_string())
        );

        let ff_ok = "GET /status HTTP/1.1\r\nHost: 127.0.0.1:48921\r\nOrigin: moz-extension://1234-5678\r\n\r\n";
        assert_eq!(
            validate_bridge_request_security("GET", "/status", ff_ok, 0).unwrap(),
            Some("moz-extension://1234-5678".to_string())
        );

        let cli_ok = "POST /add HTTP/1.1\r\nHost: 127.0.0.1:48921\r\nContent-Type: application/json\r\n\r\n";
        assert_eq!(
            validate_bridge_request_security("POST", "/add", cli_ok, 12).unwrap(),
            None
        );

        let sh = BridgeShared::new();
        let (st_loop, _) = handle_bridge_http_request(
            "POST",
            "/add",
            br#"{"url":"http://127.0.0.1:48921/stream?id=1"}"#,
            &sh,
        );
        assert_eq!(st_loop, "400 Bad Request");
        assert!(parse_cli_arg("warpdl://add?url=http%3A%2F%2F127.0.0.1%3A48921%2Fstatus").is_none());
    }

    #[test]
    fn bridge_config_queues_lang_update() {
        let sh = BridgeShared::new();
        let (st, _) = handle_bridge_http_request(
            "POST",
            "/config",
            br#"{"lang":"uk"}"#,
            &sh,
        );
        assert_eq!(st, "200 OK");
        let cmds = sh.commands.lock().unwrap();
        assert!(matches!(cmds.front(), Some(BridgeCommand::SetLang(l)) if l == "uk"));
    }
}
