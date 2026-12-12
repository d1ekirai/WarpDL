use futures_util::StreamExt;

mod dash;
pub mod media_trim;
mod mp4_remux;
pub mod sha256;
use dash::StreamSegment;
pub use media_trim::{
    append_trim_suffix, format_timestamp_clock, is_trimmable_path, parse_timestamp_str,
    probe_media_duration, trim_media_file, TrimRange,
};
pub use mp4_remux::{embed_mp4_metadata, extract_audio_m4a, Mp4MetadataTags};
pub use sha256::{sha256_bytes_hex, sha256_file_hex};
use reqwest::header::{
    HeaderValue, ACCEPT_ENCODING, ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH,
    CONTENT_RANGE, CONTENT_TYPE, COOKIE, RANGE, REFERER, RETRY_AFTER,
};
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

#[cfg(windows)]
use std::os::windows::fs::FileExt;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;

#[cfg(unix)]
use std::os::unix::fs::FileExt;

/// Marks a newly created file as sparse on Windows NTFS so high-offset writes
/// in multistream mode do not trigger synchronous multi-gigabyte zero-filling.
#[cfg(windows)]
fn try_mark_sparse(file: &File) {
    #[link(name = "kernel32")]
    extern "system" {
        fn DeviceIoControl(
            h_device: *mut std::ffi::c_void,
            dw_io_control_code: u32,
            lp_in_buffer: *const std::ffi::c_void,
            n_in_buffer_size: u32,
            lp_out_buffer: *mut std::ffi::c_void,
            n_out_buffer_size: u32,
            lp_bytes_returned: *mut u32,
            lp_overlapped: *mut std::ffi::c_void,
        ) -> i32;
    }
    const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
    let mut returned: u32 = 0;
    unsafe {
        let _ = DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        );
    }
}

#[cfg(not(windows))]
fn try_mark_sparse(_file: &File) {}

const USER_AGENT: &str = "WarpDL/0.1 (Windows NT 10.0; Win64; x64)";
const MIN_MULTISTREAM_SIZE: u64 = 1024 * 1024; // 1 MiB
const MIN_STEAL_BYTES: u64 = 1024 * 1024; // 1 MiB remaining before a free worker steals half
const WRITE_BUFFER_BYTES: usize = 2 * 1024 * 1024; // 2 MiB per flush
const MAX_CHUNK_RETRIES: u32 = 12;
const MAX_GOOGLEVIDEO_RANGE_BYTES: u64 = 4 * 1024 * 1024; // Avoid YouTube CDN throttling on >10 MiB Range requests

fn cap_range_end_for_url(url: &str, start: u64, end: u64) -> u64 {
    if url.contains(".googlevideo.com/") {
        end.min(start.saturating_add(MAX_GOOGLEVIDEO_RANGE_BYTES - 1))
    } else {
        end
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum DownloadState {
    Queued,
    Probing,
    Downloading,
    Paused,
    Completed,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlSignal {
    Run,
    Pause,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct ProbeResult {
    pub final_url: String,
    pub filename: String,
    pub total_size: Option<u64>,
    pub supports_ranges: bool,
    pub is_hls: bool,
    pub is_dash: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkState {
    pub id: usize,
    pub start: u64,
    pub end: u64, // inclusive
    pub downloaded: u64,
}

impl ChunkState {
    pub fn total_len(&self) -> u64 {
        self.end.saturating_sub(self.start) + 1
    }

    pub fn is_done(&self) -> bool {
        self.downloaded >= self.total_len()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResumeMetadata {
    pub url: String,
    pub final_url: String,
    pub filename: String,
    pub total_size: u64,
    pub chunks: Vec<ChunkState>,
}

#[derive(Debug, Clone)]
pub struct ProgressSnapshot {
    pub state: DownloadState,
    pub filename: String,
    pub total_size: Option<u64>,
    pub downloaded_bytes: u64,
    pub supports_ranges: bool,
    pub speed_bps: f64,
    pub peak_bps: f64,
    pub chunk_progress: Vec<(u64, u64)>, // (downloaded, total) per segment
    pub elapsed_secs: f64,
    pub output_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RequestHeaders {
    pub referer: Option<String>,
    pub cookie: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_url: Option<String>,
}

impl MediaMetadata {
    pub fn is_empty(&self) -> bool {
        self.title.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.artist.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.album.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.cover_url.as_deref().map(str::trim).unwrap_or("").is_empty()
    }
}

#[derive(Default)]
pub struct DownloadConfig {
    pub url: String,
    pub secondary_url: Option<String>,
    pub dest_dir: PathBuf,
    pub threads: usize,
    pub custom_filename: Option<String>,
    pub extra_headers: RequestHeaders,
    pub trim: Option<TrimRange>,
    pub auto_sort: bool,
    pub subfolder: Option<String>,
    pub metadata: Option<MediaMetadata>,
}

#[derive(Debug, Clone)]
struct Segment {
    id: usize,
    start: u64,
    end: u64,
    reserved: u64,
    persisted: u64,
    buffered: u64,
    in_use: bool,
}

impl Segment {
    fn total_len(&self) -> u64 {
        self.end - self.start + 1
    }

    fn unreserved_len(&self) -> u64 {
        (self.end + 1).saturating_sub(self.start + self.reserved)
    }

    fn undownloaded_len(&self) -> u64 {
        self.unreserved_len().saturating_sub(self.buffered)
    }
}

struct SchedulerState {
    segments: Vec<Segment>,
    next_id: usize,
}

impl SchedulerState {
    fn from_chunks(chunks: Vec<ChunkState>) -> Self {
        let next_id = chunks.iter().map(|c| c.id + 1).max().unwrap_or(0);
        let segments = chunks
            .into_iter()
            .map(|c| Segment {
                id: c.id,
                start: c.start,
                end: c.end,
                reserved: c.downloaded,
                persisted: c.downloaded,
                buffered: 0,
                in_use: false,
            })
            .collect();
        Self { segments, next_id }
    }

    fn claim_initial(&mut self, max_workers: usize) -> Vec<usize> {
        let mut claimed = Vec::new();
        for (idx, seg) in self.segments.iter_mut().enumerate() {
            if claimed.len() >= max_workers {
                break;
            }
            if seg.reserved < seg.total_len() && !seg.in_use {
                seg.in_use = true;
                claimed.push(idx);
            }
        }
        claimed
    }

    fn add_buffered(&mut self, idx: usize, delta: u64) {
        self.segments[idx].buffered = self.segments[idx].buffered.saturating_add(delta);
    }

    fn clear_buffered(&mut self, idx: usize) {
        self.segments[idx].buffered = 0;
    }

    /// Reserves up to `desired_len` bytes at `start + reserved` for writing without overlap.
    /// Returns `(write_offset, actual_len, seg_end)`.
    fn reserve_write(&mut self, idx: usize, desired_len: usize) -> (u64, usize, u64) {
        let seg = &mut self.segments[idx];
        let write_offset = seg.start + seg.reserved;
        let allowed = seg.unreserved_len().min(desired_len as u64) as usize;
        seg.reserved += allowed as u64;
        seg.buffered = seg.buffered.saturating_sub(desired_len as u64);
        (write_offset, allowed, seg.end)
    }

    fn confirm_persisted(&mut self, idx: usize, written: u64) {
        self.segments[idx].persisted += written;
    }

    fn current_bounds(&self, idx: usize) -> (u64, u64) {
        let seg = &self.segments[idx];
        (seg.start + seg.reserved, seg.end)
    }

    fn release_and_find_next(&mut self, finished_idx: Option<usize>) -> Option<usize> {
        if let Some(i) = finished_idx {
            self.segments[i].in_use = false;
            self.segments[i].buffered = 0;
        }

        for (idx, seg) in self.segments.iter_mut().enumerate() {
            if seg.reserved < seg.total_len() && !seg.in_use {
                seg.in_use = true;
                return Some(idx);
            }
        }

        // Work stealing: split only truly undownloaded tail (excluding victim's local buffer)
        let best = self
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.in_use && s.undownloaded_len() >= MIN_STEAL_BYTES)
            .max_by_key(|(_, s)| s.undownloaded_len())
            .map(|(idx, s)| (idx, s.undownloaded_len()));

        if let Some((victim_idx, undownloaded)) = best {
            let victim = &mut self.segments[victim_idx];
            let mid = victim.start + victim.reserved + victim.buffered + (undownloaded / 2);
            if mid > victim.start + victim.reserved && mid <= victim.end {
                let old_end = victim.end;
                victim.end = mid - 1;

                let new_id = self.next_id;
                self.next_id += 1;
                self.segments.push(Segment {
                    id: new_id,
                    start: mid,
                    end: old_end,
                    reserved: 0,
                    persisted: 0,
                    buffered: 0,
                    in_use: true,
                });
                return Some(self.segments.len() - 1);
            }
        }

        None
    }

    fn to_chunk_states(&self) -> Vec<ChunkState> {
        let mut out: Vec<ChunkState> = self
            .segments
            .iter()
            .map(|s| ChunkState {
                id: s.id,
                start: s.start,
                end: s.end,
                downloaded: s.persisted,
            })
            .collect();
        out.sort_by_key(|c| c.start);
        out
    }

    fn chunk_progress(&self) -> Vec<(u64, u64)> {
        let mut segs: Vec<&Segment> = self.segments.iter().collect();
        segs.sort_by_key(|s| s.start);
        segs.into_iter()
            .map(|s| ((s.reserved + s.buffered).min(s.total_len()), s.total_len()))
            .collect()
    }

    fn verify_complete(&self, total_size: u64) -> Result<(), String> {
        let mut segs: Vec<&Segment> = self.segments.iter().collect();
        segs.sort_by_key(|s| s.start);
        let mut expected_start = 0u64;
        for s in segs {
            if s.start != expected_start {
                return Err(format!(
                    "Segment integrity error: expected offset {expected_start}, got {}",
                    s.start
                ));
            }
            if s.persisted != s.total_len() {
                return Err(format!(
                    "Segment {} is incomplete ({} of {} bytes)",
                    s.id,
                    s.persisted,
                    s.total_len()
                ));
            }
            expected_start = s.end + 1;
        }
        if expected_start != total_size {
            return Err(format!(
                "Final size mismatch: wrote {expected_start} of {total_size} bytes"
            ));
        }
        Ok(())
    }
}

fn http_client_pool() -> &'static Mutex<HashMap<String, Client>> {
    static POOL: OnceLock<Mutex<HashMap<String, Client>>> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn build_http_client() -> Result<Client, String> {
    build_http_client_with_ua(None)
}

pub fn build_http_client_with_ua(user_agent: Option<&str>) -> Result<Client, String> {
    let ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|s| HeaderValue::from_str(s).is_ok())
        .unwrap_or(USER_AGENT);

    if let Ok(pool) = http_client_pool().lock() {
        if let Some(existing) = pool.get(ua) {
            return Ok(existing.clone());
        }
    }

    let client = Client::builder()
        .user_agent(ua)
        .tcp_nodelay(true)
        .pool_max_idle_per_host(128)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    if let Ok(mut pool) = http_client_pool().lock() {
        if pool.len() >= 16 {
            pool.clear();
        }
        pool.insert(ua.to_string(), client.clone());
    }
    Ok(client)
}

fn build_http_client_no_redirect_with_ua(user_agent: Option<&str>) -> Result<Client, String> {
    let ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|s| HeaderValue::from_str(s).is_ok())
        .unwrap_or(USER_AGENT);
    Client::builder()
        .user_agent(ua)
        .redirect(reqwest::redirect::Policy::none())
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))
}

pub fn is_allowed_download_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h_low = host.trim_matches(['[', ']']).to_ascii_lowercase();
    let is_loopback = h_low == "localhost"
        || h_low == "::1"
        || h_low == "0.0.0.0"
        || h_low.parse::<std::net::Ipv4Addr>().map(|ip| ip.is_loopback()).unwrap_or(false)
        || h_low.parse::<std::net::Ipv6Addr>().map(|ip| ip.is_loopback()).unwrap_or(false);
    if is_loopback && parsed.port_or_known_default() == Some(48921) {
        return false;
    }
    true
}

fn same_host_for_cookie(orig_url: &str, target_url: &str) -> bool {
    let Ok(orig) = Url::parse(orig_url) else {
        return false;
    };
    let Ok(target) = Url::parse(target_url) else {
        return false;
    };
    if orig.scheme().eq_ignore_ascii_case("https") && !target.scheme().eq_ignore_ascii_case("https")
    {
        return false;
    }
    let (Some(oh), Some(th)) = (orig.host_str(), target.host_str()) else {
        return false;
    };
    let o_low = oh.to_ascii_lowercase();
    let t_low = th.to_ascii_lowercase();
    if o_low == t_low {
        return true;
    }
    t_low.ends_with(&format!(".{o_low}"))
}

fn apply_extra_headers(
    req: reqwest::RequestBuilder,
    headers: &RequestHeaders,
) -> reqwest::RequestBuilder {
    apply_extra_headers_for_url(req, headers, None, None)
}

fn apply_extra_headers_for_url(
    mut req: reqwest::RequestBuilder,
    headers: &RequestHeaders,
    origin_url: Option<&str>,
    target_url: Option<&str>,
) -> reqwest::RequestBuilder {
    if let Some(ref r) = headers.referer {
        let t = r.trim();
        if !t.is_empty() {
            if let Ok(hv) = HeaderValue::from_str(t) {
                req = req.header(REFERER, hv);
            }
        }
    }
    let allow_cookie = match (origin_url, target_url) {
        (Some(o), Some(tgt)) => same_host_for_cookie(o, tgt),
        _ => true,
    };
    if allow_cookie {
        if let Some(ref c) = headers.cookie {
            let t = c.trim();
            if !t.is_empty() {
                if let Ok(hv) = HeaderValue::from_str(t) {
                    req = req.header(COOKIE, hv);
                }
            }
        }
    }
    req
}

fn is_windows_reserved_stem(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Sanitize filename for Windows filesystem.
pub fn sanitize_filename(raw: &str) -> String {
    let invalid = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_control() || invalid.contains(&c) { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() {
        return "download.bin".to_string();
    }

    let mut result = trimmed.to_string();
    let first_stem = result.split('.').next().unwrap_or("");
    if is_windows_reserved_stem(first_stem) {
        result = format!("_{result}");
    }

    const MAX_CHARS: usize = 160;
    if result.chars().count() > MAX_CHARS {
        let ext_opt = Path::new(&result)
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty() && e.chars().count() <= 12);
        if let Some(ext) = ext_opt {
            let ext_len = ext.chars().count() + 1;
            let keep = MAX_CHARS.saturating_sub(ext_len).max(16);
            let stem_cut: String = result
                .chars()
                .take(keep)
                .collect::<String>()
                .trim_end_matches(['.', ' '])
                .to_string();
            result = if stem_cut.is_empty() {
                format!("download.{ext}")
            } else {
                format!("{stem_cut}.{ext}")
            };
        } else {
            result = result
                .chars()
                .take(MAX_CHARS)
                .collect::<String>()
                .trim_end_matches(['.', ' '])
                .to_string();
            if result.is_empty() {
                result = "download.bin".to_string();
            }
        }
    }

    result
}

fn percent_decode(input: &str) -> String {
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

fn parse_content_disposition_filename(header_val: &str) -> Option<String> {
    for part in header_val.split(';') {
        if let Some((key, rest)) = part.split_once('=') {
            if key.trim().eq_ignore_ascii_case("filename*") {
                let val = rest.trim().trim_matches(['"', '\'']);
                let encoded = if let Some((_, rhs)) = val.split_once("''") {
                    rhs
                } else {
                    val
                };
                let decoded = percent_decode(encoded);
                if !decoded.trim().is_empty() {
                    return Some(sanitize_filename(&decoded));
                }
            }
        }
    }
    for part in header_val.split(';') {
        if let Some((key, rest)) = part.split_once('=') {
            if key.trim().eq_ignore_ascii_case("filename") {
                let val = rest.trim().trim_matches(['"', '\'']);
                let decoded = percent_decode(val);
                if !decoded.trim().is_empty() {
                    return Some(sanitize_filename(&decoded));
                }
            }
        }
    }
    None
}

fn content_disposition_from_headers(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let val = headers.get(CONTENT_DISPOSITION)?;
    let raw = String::from_utf8_lossy(val.as_bytes());
    parse_content_disposition_filename(&raw)
}

fn filename_from_url(url: &str) -> String {
    if let Ok(parsed) = Url::parse(url) {
        for (k, v) in parsed.query_pairs() {
            if k.eq_ignore_ascii_case("response-content-disposition") {
                if let Some(cd_name) = parse_content_disposition_filename(&v) {
                    return cd_name;
                }
            }
        }
    }
    let without_frag = url.split('#').next().unwrap_or(url);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let seg = without_query.rsplit('/').next().unwrap_or("");
    let seg_decoded = percent_decode(seg);
    let seg_trimmed = seg_decoded.trim();
    let seg_has_ext = Path::new(seg_trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| !e.is_empty() && e.len() <= 8)
        .unwrap_or(false);
    let is_generic_seg = seg_trimmed.is_empty()
        || (!seg_has_ext
            && matches!(
                seg_trimmed.to_ascii_lowercase().as_str(),
                "download" | "file" | "get" | "dl" | "fetch" | "stream"
            ));
    if is_generic_seg {
        if let Ok(parsed) = Url::parse(url) {
            for (k, v) in parsed.query_pairs() {
                if k.eq_ignore_ascii_case("filename") || k.eq_ignore_ascii_case("file") {
                    let t = v.trim();
                    if !t.is_empty() {
                        return sanitize_filename(t);
                    }
                }
            }
        }
    }
    if seg_trimmed.is_empty() {
        "download.bin".to_string()
    } else {
        sanitize_filename(seg_trimmed)
    }
}

fn parse_content_range_total(val: &str) -> Option<u64> {
    let (_, total_str) = val.rsplit_once('/')?;
    if total_str.trim() == "*" {
        return None;
    }
    total_str.trim().parse::<u64>().ok()
}

fn parse_content_range_start(val: &str) -> Option<u64> {
    let trimmed = val.trim();
    let (unit, after_unit) = trimmed.split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range_part, _) = after_unit.trim_start().split_once('/')?;
    let (start_str, _) = range_part.split_once('-')?;
    start_str.trim().parse::<u64>().ok()
}

fn is_hls_resource(url: &str, content_type: Option<&str>) -> bool {
    let clean = url.split('#').next().unwrap_or(url).split('?').next().unwrap_or(url);
    if clean.to_ascii_lowercase().ends_with(".m3u8") {
        return true;
    }
    if let Some(ct) = content_type {
        let low = ct.to_ascii_lowercase();
        if low.contains("mpegurl") {
            return true;
        }
    }
    false
}

fn is_dash_resource(url: &str, content_type: Option<&str>) -> bool {
    let clean = url.split('#').next().unwrap_or(url).split('?').next().unwrap_or(url);
    if clean.to_ascii_lowercase().ends_with(".mpd") {
        return true;
    }
    if let Some(ct) = content_type {
        let low = ct.to_ascii_lowercase();
        if low.contains("dash+xml") {
            return true;
        }
    }
    false
}

fn infer_ext_from_content_type(ct: &str) -> Option<&'static str> {
    let mime = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match mime.as_str() {
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/quicktime" => Some("mov"),
        "video/x-matroska" => Some("mkv"),
        "video/mp2t" => Some("ts"),
        "video/x-flv" => Some("flv"),
        "video/x-msvideo" => Some("avi"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" | "audio/x-m4a" => Some("m4a"),
        "audio/aac" => Some("aac"),
        "audio/ogg" => Some("ogg"),
        "audio/opus" => Some("opus"),
        "audio/flac" => Some("flac"),
        "audio/wav" | "audio/x-wav" => Some("wav"),
        "application/zip" | "application/x-zip-compressed" => Some("zip"),
        "application/vnd.rar" | "application/x-rar-compressed" => Some("rar"),
        "application/x-7z-compressed" => Some("7z"),
        "application/gzip" | "application/x-gzip" => Some("gz"),
        "application/x-tar" => Some("tar"),
        "application/x-xz" => Some("xz"),
        "application/zstd" => Some("zst"),
        "application/pdf" => Some("pdf"),
        "application/x-msdownload" | "application/vnd.microsoft.portable-executable" => Some("exe"),
        "application/x-msi" => Some("msi"),
        "application/vnd.android.package-archive" => Some("apk"),
        "application/x-iso9660-image" => Some("iso"),
        "application/x-apple-diskimage" => Some("dmg"),
        "application/json" => Some("json"),
        "text/plain" => Some("txt"),
        "text/csv" => Some("csv"),
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/svg+xml" => Some("svg"),
        "image/avif" => Some("avif"),
        _ => None,
    }
}

fn append_ext_if_missing(name: String, ct: Option<&str>) -> String {
    let Some(ext) = ct.and_then(infer_ext_from_content_type) else {
        return name;
    };
    if name == "download.bin" {
        return sanitize_filename(&format!("download.{ext}"));
    }
    let has_reasonable_ext = Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| !e.is_empty() && e.len() <= 6 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or(false);
    if has_reasonable_ext {
        name
    } else {
        sanitize_filename(&format!("{name}.{ext}"))
    }
}

pub async fn probe_url(client: &Client, url: &str) -> Result<ProbeResult, String> {
    probe_url_with_headers(client, url, &RequestHeaders::default()).await
}

pub async fn probe_url_with_headers(
    client: &Client,
    url: &str,
    extra: &RequestHeaders,
) -> Result<ProbeResult, String> {
    let (probe, _resp) = probe_url_internal(client, url, extra).await?;
    Ok(probe)
}

async fn send_respecting_cookie_scope(
    default_client: &Client,
    method: reqwest::Method,
    start_url: &str,
    orig_url: &str,
    extra: &RequestHeaders,
    range_header: Option<&str>,
) -> Result<reqwest::Response, reqwest::Error> {
    if extra.cookie.is_none() {
        let mut rb = default_client
            .request(method, start_url)
            .header(ACCEPT_ENCODING, "identity");
        if let Some(r) = range_header {
            rb = rb.header(RANGE, r);
        }
        return apply_extra_headers_for_url(rb, extra, Some(orig_url), Some(start_url))
            .send()
            .await;
    }

    let Ok(no_redir) = build_http_client_no_redirect_with_ua(extra.user_agent.as_deref()) else {
        let mut rb = default_client
            .request(method, start_url)
            .header(ACCEPT_ENCODING, "identity");
        if let Some(r) = range_header {
            rb = rb.header(RANGE, r);
        }
        return apply_extra_headers_for_url(rb, extra, Some(orig_url), Some(start_url))
            .send()
            .await;
    };

    let mut cur_url = start_url.to_string();
    let mut cur_method = method;
    for _ in 0..10 {
        let mut rb = no_redir
            .request(cur_method.clone(), &cur_url)
            .header(ACCEPT_ENCODING, "identity");
        if let Some(r) = range_header {
            rb = rb.header(RANGE, r);
        }
        let resp = apply_extra_headers_for_url(rb, extra, Some(orig_url), Some(&cur_url))
            .send()
            .await?;
        if resp.status().is_redirection() {
            if let Some(loc) = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()) {
                if let Ok(base) = Url::parse(&cur_url) {
                    if let Ok(next) = base.join(loc.trim()) {
                        let next_str = next.to_string();
                        if !is_allowed_download_url(&next_str) {
                            return Ok(resp);
                        }
                        if resp.status() == StatusCode::SEE_OTHER {
                            cur_method = reqwest::Method::GET;
                        }
                        cur_url = next_str;
                        continue;
                    }
                }
            }
        }
        return Ok(resp);
    }

    let mut rb = no_redir
        .request(cur_method, &cur_url)
        .header(ACCEPT_ENCODING, "identity");
    if let Some(r) = range_header {
        rb = rb.header(RANGE, r);
    }
    apply_extra_headers_for_url(rb, extra, Some(orig_url), Some(&cur_url))
        .send()
        .await
}

async fn probe_url_internal(
    client: &Client,
    url: &str,
    extra: &RequestHeaders,
) -> Result<(ProbeResult, Option<reqwest::Response>), String> {
    if !is_allowed_download_url(url) {
        return Err("Invalid download URL".to_string());
    }
    if is_hls_resource(url, None) || is_dash_resource(url, None) {
        let is_dash = is_dash_resource(url, None);
        return Ok((
            ProbeResult {
                filename: filename_from_url(url),
                final_url: url.to_string(),
                total_size: None,
                supports_ranges: false,
                is_hls: !is_dash,
                is_dash,
            },
            None,
        ));
    }

    let head_res = send_respecting_cookie_scope(
        client,
        reqwest::Method::HEAD,
        url,
        url,
        extra,
        None,
    )
    .await;

    let mut redirected_cross_host: Option<String> = None;

    if let Ok(resp) = head_res {
        let r_url = resp.url().to_string();
        if !same_host_for_cookie(url, &r_url) {
            redirected_cross_host = Some(r_url.clone());
        }
        if resp.status().is_success() {
            let headers = resp.headers();
            let ct = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok());
            let is_hls = is_hls_resource(&r_url, ct);
            let is_dash = !is_hls && is_dash_resource(&r_url, ct);
            let is_manifest = is_hls || is_dash;
            let total_size = headers
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok());
            let ar_val = headers
                .get(ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_ascii_lowercase());
            let accept_ranges = ar_val
                .as_deref()
                .map(|s| s.contains("bytes"))
                .unwrap_or(false);
            let explicit_no_ranges = ar_val
                .as_deref()
                .map(|s| s.trim() == "none")
                .unwrap_or(false);
            let cd_name = content_disposition_from_headers(headers);

            if is_manifest || (total_size.is_some() && (accept_ranges || explicit_no_ranges)) {
                let filename = cd_name
                    .unwrap_or_else(|| append_ext_if_missing(filename_from_url(&r_url), ct));
                return Ok((
                    ProbeResult {
                        filename,
                        final_url: r_url,
                        total_size: if is_manifest { None } else { total_size },
                        supports_ranges: !is_manifest && accept_ranges,
                        is_hls,
                        is_dash,
                    },
                    None,
                ));
            }
        }
    }

    let probe_target = redirected_cross_host.as_deref().unwrap_or(url);
    let mut get_resp = send_respecting_cookie_scope(
        client,
        reqwest::Method::GET,
        probe_target,
        url,
        extra,
        Some("bytes=0-0"),
    )
    .await
    .map_err(|e| format!("Failed to connect to server: {e}"))?;

    // If an origin Cookie header followed a cross-host redirect inside reqwest, S3/CDNs may reject with 400/403
    if (get_resp.status() == StatusCode::BAD_REQUEST || get_resp.status() == StatusCode::FORBIDDEN)
        && extra.cookie.is_some()
        && !same_host_for_cookie(url, get_resp.url().as_str())
    {
        let clean_url = get_resp.url().to_string();
        let no_cookie = RequestHeaders {
            referer: extra.referer.clone(),
            cookie: None,
            user_agent: extra.user_agent.clone(),
        };
        if let Ok(clean_resp) = apply_extra_headers(
            client
                .get(&clean_url)
                .header(ACCEPT_ENCODING, "identity")
                .header(RANGE, "bytes=0-0"),
            &no_cookie,
        )
        .send()
        .await
        {
            get_resp = clean_resp;
        }
    }

    if !get_resp.status().is_success() && get_resp.status() != StatusCode::PARTIAL_CONTENT {
        let fallback_target = get_resp.url().to_string();
        let plain_req = apply_extra_headers_for_url(
            client.get(&fallback_target).header(ACCEPT_ENCODING, "identity"),
            extra,
            Some(url),
            Some(&fallback_target),
        );
        if let Ok(plain_resp) = plain_req.send().await {
            if plain_resp.status().is_success() || plain_resp.status() == StatusCode::PARTIAL_CONTENT {
                get_resp = plain_resp;
            }
        }
    }

    let status = get_resp.status();
    if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
        return Err(format!("Server returned HTTP {status}"));
    }

    let final_url = get_resp.url().to_string();
    let (total_size, supports_ranges, is_hls, is_dash, filename) = {
        let headers = get_resp.headers();
        let ct = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok());
        let is_hls = is_hls_resource(&final_url, ct);
        let is_dash = !is_hls && is_dash_resource(&final_url, ct);
        let is_manifest = is_hls || is_dash;
        let cd_name = content_disposition_from_headers(headers);

        let (total_size, supports_ranges) = if is_manifest {
            (None, false)
        } else if status == StatusCode::PARTIAL_CONTENT {
            let total = headers
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_total);
            (total, total.is_some())
        } else {
            let len = headers
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok());
            (len, false)
        };

        let filename = cd_name
            .unwrap_or_else(|| append_ext_if_missing(filename_from_url(&final_url), ct));
        (total_size, supports_ranges, is_hls, is_dash, filename)
    };

    // Reuse the already-open 200 OK full-body response directly for singlestream downloads
    let reusable_resp = if !is_hls && !is_dash && status != StatusCode::PARTIAL_CONTENT && status.is_success() {
        Some(get_resp)
    } else {
        None
    };

    Ok((
        ProbeResult {
            filename,
            final_url,
            total_size,
            supports_ranges,
            is_hls,
            is_dash,
        },
        reusable_resp,
    ))
}

pub fn build_chunks(total_size: u64, threads: usize) -> Vec<ChunkState> {
    if total_size == 0 {
        return Vec::new();
    }
    let threads = threads.clamp(1, 64) as u64;
    let count = if total_size < MIN_MULTISTREAM_SIZE {
        1
    } else {
        threads.min(total_size / (256 * 1024)).max(1)
    };
    let base_size = total_size / count;
    let mut chunks = Vec::with_capacity(count as usize);
    let mut offset = 0u64;
    for i in 0..count {
        let start = offset;
        let end = if i == count - 1 {
            total_size - 1
        } else {
            offset + base_size - 1
        };
        offset = end + 1;
        chunks.push(ChunkState {
            id: i as usize,
            start,
            end,
            downloaded: 0,
        });
    }
    chunks
}

fn write_all_at(file: &File, mut buf: &[u8], mut offset: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        #[cfg(windows)]
        let n = file.seek_write(buf, offset)?;
        #[cfg(unix)]
        let n = file.write_at(buf, offset)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "failed to write whole buffer",
            ));
        }
        buf = &buf[n..];
        offset += n as u64;
    }
    Ok(())
}

fn unique_final_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(filename);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|e| e.to_str());
    for i in 1..=9999 {
        let name = match ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{filename}.downloaded"))
}

fn active_parts_set() -> &'static Mutex<HashSet<PathBuf>> {
    static ACTIVE_PARTS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    ACTIVE_PARTS.get_or_init(|| Mutex::new(HashSet::new()))
}

struct ActivePartGuard(PathBuf);

impl Drop for ActivePartGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = active_parts_set().lock() {
            set.remove(&self.0);
        }
    }
}

fn try_claim_exact_part_path(path: &Path) -> Option<ActivePartGuard> {
    let mut set = active_parts_set().lock().unwrap();
    if set.contains(path) {
        None
    } else {
        let p = path.to_path_buf();
        set.insert(p.clone());
        Some(ActivePartGuard(p))
    }
}

fn claim_unique_part_paths(
    dest_dir: &Path,
    filename: &str,
) -> (String, PathBuf, PathBuf, ActivePartGuard) {
    let mut set = active_parts_set().lock().unwrap();
    let default_part = dest_dir.join(format!("{filename}.part"));
    if !set.contains(&default_part) {
        set.insert(default_part.clone());
        let meta = dest_dir.join(format!("{filename}.part.warp"));
        return (
            filename.to_string(),
            default_part.clone(),
            meta,
            ActivePartGuard(default_part),
        );
    }

    let path = Path::new(filename);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|e| e.to_str());
    for i in 1..=9999 {
        let cand_name = match ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let part = dest_dir.join(format!("{cand_name}.part"));
        if !set.contains(&part) && !part.exists() {
            set.insert(part.clone());
            let meta = dest_dir.join(format!("{cand_name}.part.warp"));
            return (
                cand_name,
                part.clone(),
                meta,
                ActivePartGuard(part),
            );
        }
    }

    let fallback_name = format!("{filename}.part_{}", std::process::id());
    let part = dest_dir.join(format!("{fallback_name}.part"));
    set.insert(part.clone());
    let meta = dest_dir.join(format!("{fallback_name}.part.warp"));
    (
        fallback_name,
        part.clone(),
        meta,
        ActivePartGuard(part),
    )
}

fn fnv1a_64_parts(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for part in parts {
        for &b in part.as_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn remove_file_if_unclaimed(path: &Path) {
    let unclaimed = active_parts_set()
        .lock()
        .map(|set| !set.contains(path))
        .unwrap_or(false);
    if unclaimed {
        let _ = fs::remove_file(path);
    }
}

/// Remove unreferenced `.part` / `.part.warp` / `.warp_*` temp files left behind by a cancelled/failed download.
pub fn cleanup_orphan_temp_files(
    dest_dir: &Path,
    url: &str,
    secondary_url: Option<&str>,
    custom_filename: Option<&str>,
    resolved_filename: &str,
) {
    if let Some(audio_url) = secondary_url {
        let final_name = custom_filename
            .map(sanitize_filename)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "video.mp4".to_string());
        let tag = fnv1a_64_parts(&[&final_name, url, audio_url]);
        for suffix in [
            format!(".warp_v_{tag:016x}.tmp"),
            format!(".warp_v_{tag:016x}.tmp.part"),
            format!(".warp_v_{tag:016x}.tmp.part.warp"),
            format!(".warp_a_{tag:016x}.tmp"),
            format!(".warp_a_{tag:016x}.tmp.part"),
            format!(".warp_a_{tag:016x}.tmp.part.warp"),
            format!(".warp_mux_{tag:016x}.part"),
        ] {
            remove_file_if_unclaimed(&dest_dir.join(suffix));
        }
    }

    for candidate in [
        custom_filename.map(sanitize_filename),
        Some(sanitize_filename(resolved_filename)),
        Some(filename_from_url(url)),
    ]
    .into_iter()
    .flatten()
    {
        if candidate.is_empty() {
            continue;
        }
        remove_file_if_unclaimed(&dest_dir.join(format!("{candidate}.part")));
        remove_file_if_unclaimed(&dest_dir.join(format!("{candidate}.part.warp")));
    }
}

fn save_metadata_atomic(meta_path: &Path, meta: &ResumeMetadata) -> std::io::Result<()> {
    let tmp_path = meta_path.with_extension("warp.tmp");
    let json = serde_json::to_vec(meta).map_err(std::io::Error::other)?;
    let mut f = File::create(&tmp_path)?;
    f.write_all(&json)?;
    f.sync_data()?;
    drop(f);
    fs::rename(&tmp_path, meta_path)?;
    Ok(())
}

fn load_metadata(meta_path: &Path) -> Option<ResumeMetadata> {
    let data = fs::read(meta_path).ok()?;
    serde_json::from_slice::<ResumeMetadata>(&data).ok()
}

pub fn warpdl_root_dir(base_dir: &Path) -> PathBuf {
    let already_warpdl = base_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.eq_ignore_ascii_case("WarpDL"))
        .unwrap_or(false);
    if already_warpdl {
        base_dir.to_path_buf()
    } else {
        base_dir.join("WarpDL")
    }
}

fn host_matches(url_or_ref: &str, needles: &[&str]) -> bool {
    let low = url_or_ref.to_ascii_lowercase();
    needles.iter().any(|n| low.contains(n))
}

pub fn resolve_sorted_media_dir(
    base_dir: &Path,
    filename: &str,
    url: &str,
    referer: Option<&str>,
) -> PathBuf {
    let root = warpdl_root_dir(base_dir);
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let ctx_url = url;
    let ctx_ref = referer.unwrap_or("");
    let fname_low = filename.to_ascii_lowercase();

    match ext.as_str() {
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "ts" | "flv" | "wmv" | "m4v" => {
            let sub = if host_matches(ctx_url, &["youtube.com", "youtu.be", "googlevideo.com"])
                || host_matches(ctx_ref, &["youtube.com", "youtu.be"])
            {
                Some("YouTube")
            } else if host_matches(ctx_url, &["tiktok.com", "tiktokcdn", "tiktokv.com"])
                || host_matches(ctx_ref, &["tiktok.com"])
                || fname_low.starts_with("tiktok_")
            {
                Some("TikTok")
            } else if host_matches(ctx_url, &["pinterest.", "pinimg.com"])
                || host_matches(ctx_ref, &["pinterest."])
            {
                Some("Pinterest")
            } else if host_matches(ctx_url, &["instagram.com", "cdninstagram.com"])
                || host_matches(ctx_ref, &["instagram.com"])
                || fname_low.starts_with("ig_")
            {
                Some("Instagram")
            } else if host_matches(ctx_url, &["x.com", "twitter.com", "twimg.com"])
                || host_matches(ctx_ref, &["x.com", "twitter.com"])
                || fname_low.starts_with("x_")
            {
                Some("X")
            } else {
                None
            };
            let video_dir = root.join("Video");
            match sub {
                Some(site) => video_dir.join(site),
                None => video_dir,
            }
        }
        "mp3" | "m4a" | "flac" | "wav" | "ogg" | "opus" | "aac" | "wma" | "alac" => {
            let sub = if host_matches(ctx_url, &["soundcloud.com", "sndcdn.com"])
                || host_matches(ctx_ref, &["soundcloud.com"])
            {
                Some("SoundCloud")
            } else if host_matches(ctx_url, &["samplefocus.com"])
                || host_matches(ctx_ref, &["samplefocus.com"])
            {
                Some("SampleFocus")
            } else {
                None
            };
            let audio_dir = root.join("Audio");
            match sub {
                Some(site) => audio_dir.join(site),
                None => audio_dir,
            }
        }
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "svg" | "avif" | "ico" | "tiff" => {
            let img_dir = root.join("Images");
            let sub = if host_matches(ctx_url, &["tiktok.com", "tiktokcdn", "tiktokv.com"])
                || host_matches(ctx_ref, &["tiktok.com"])
                || fname_low.starts_with("tiktok_")
            {
                Some("TikTok")
            } else if host_matches(ctx_url, &["instagram.com", "cdninstagram.com"])
                || host_matches(ctx_ref, &["instagram.com"])
                || fname_low.starts_with("ig_")
            {
                Some("Instagram")
            } else if host_matches(ctx_url, &["x.com", "twitter.com", "twimg.com"])
                || host_matches(ctx_ref, &["x.com", "twitter.com"])
                || fname_low.starts_with("x_")
            {
                Some("X")
            } else {
                None
            };
            match sub {
                Some(site) => img_dir.join(site),
                None => img_dir,
            }
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" => root.join("Archives"),
        "exe" | "msi" | "msix" | "appx" | "dmg" | "deb" | "rpm" | "apk" => root.join("Programs"),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "csv"
        | "epub" | "fb2" => root.join("Documents"),
        _ => root.join("Other"),
    }
}

fn sanitize_subfolder_name(raw: &str) -> Option<String> {
    let cleaned = sanitize_filename(raw);
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        None
    } else {
        Some(trimmed.to_string())
    }
}

async fn apply_media_metadata_if_needed(path: &Path, metadata: Option<&MediaMetadata>) {
    let Some(meta) = metadata else {
        return;
    };
    if meta.is_empty() {
        return;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "mp4" | "m4a" | "m4v" | "mov") {
        return;
    }

    let mut cover_bytes = None;
    let mut cover_is_png = false;
    if let Some(cover_url) = meta.cover_url.as_deref().map(str::trim).filter(|u| is_allowed_download_url(u)) {
        if let Ok(client) = build_http_client() {
            if let Ok(Ok(resp)) = tokio::time::timeout(
                Duration::from_secs(5),
                client.get(cover_url).send(),
            )
            .await
            {
                if resp.status().is_success() {
                    if let Ok(Ok(bytes)) = tokio::time::timeout(Duration::from_secs(5), resp.bytes()).await {
                        if !bytes.is_empty() && bytes.len() <= 4 * 1024 * 1024 {
                            cover_is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
                            cover_bytes = Some(bytes.to_vec());
                        }
                    }
                }
            }
        }
    }

    let tags = Mp4MetadataTags {
        title: meta.title.clone(),
        artist: meta.artist.clone(),
        album: meta.album.clone(),
        cover_bytes,
        cover_is_png,
    };
    if tags.is_empty() {
        return;
    }
    let path_buf = path.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || {
        let _ = embed_mp4_metadata(&path_buf, &tags);
    })
    .await;
}

pub async fn run_download<F>(
    mut config: DownloadConfig,
    control_rx: watch::Receiver<ControlSignal>,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let base_dest = config.dest_dir.clone();
    let auto_sort = config.auto_sort;
    let subfolder = config
        .subfolder
        .as_deref()
        .and_then(sanitize_subfolder_name);
    let metadata = config.metadata.take();
    let orig_url = config.url.clone();
    let orig_referer = config.extra_headers.referer.clone();

    if auto_sort {
        config.dest_dir = warpdl_root_dir(&base_dest);
    }

    let needs_post_move = auto_sort || subfolder.is_some();
    let outer_progress = Arc::new(on_progress);
    let held_completed: Arc<Mutex<Option<ProgressSnapshot>>> = Arc::new(Mutex::new(None));
    let inner_progress_cb = {
        let outer = Arc::clone(&outer_progress);
        let held = Arc::clone(&held_completed);
        move |snap: ProgressSnapshot| {
            if needs_post_move && matches!(snap.state, DownloadState::Completed) {
                if let Ok(mut g) = held.lock() {
                    *g = Some(snap);
                }
                return;
            }
            outer(snap);
        }
    };

    let out_path = run_download_inner(config, control_rx, inner_progress_cb).await?;
    if !needs_post_move {
        apply_media_metadata_if_needed(&out_path, metadata.as_ref()).await;
        return Ok(out_path);
    }

    let raw_name = out_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.bin")
        .to_string();
    let mut target_dir = if auto_sort {
        resolve_sorted_media_dir(&base_dest, &raw_name, &orig_url, orig_referer.as_deref())
    } else {
        base_dest
    };
    if let Some(sub) = subfolder {
        target_dir = target_dir.join(sub);
    }
    let final_path = if target_dir != out_path.parent().unwrap_or_else(|| Path::new("")) {
        fs::create_dir_all(&target_dir)
            .map_err(|e| format!("Failed to create category folder: {e}"))?;
        let candidate = unique_final_path(&target_dir, &raw_name);
        if fs::rename(&out_path, &candidate).is_ok() {
            candidate
        } else {
            out_path
        }
    } else {
        out_path
    };

    apply_media_metadata_if_needed(&final_path, metadata.as_ref()).await;

    if let Some(mut snap) = held_completed.lock().ok().and_then(|mut g| g.take()) {
        if let Some(name) = final_path.file_name().and_then(|n| n.to_str()) {
            snap.filename = name.to_string();
        }
        snap.output_path = Some(final_path.clone());
        outer_progress(snap);
    }

    Ok(final_path)
}

async fn run_download_inner<F>(
    config: DownloadConfig,
    control_rx: watch::Receiver<ControlSignal>,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let on_progress = Arc::new(on_progress);
    let started = Instant::now();
    let trim = config.trim.map(|t| t.normalized()).transpose()?;

    on_progress(ProgressSnapshot {
        state: DownloadState::Probing,
        filename: config
            .custom_filename
            .clone()
            .unwrap_or_else(|| filename_from_url(&config.url)),
        total_size: None,
        downloaded_bytes: 0,
        supports_ranges: false,
        speed_bps: 0.0,
        peak_bps: 0.0,
        chunk_progress: vec![],
        elapsed_secs: 0.0,
        output_path: None,
    });

    if !is_allowed_download_url(&config.url) {
        return Err("Invalid download URL".to_string());
    }
    if let Some(ref sec) = config.secondary_url {
        if !is_allowed_download_url(sec) {
            return Err("Invalid audio stream URL".to_string());
        }
    }

    if *control_rx.borrow() == ControlSignal::Cancel {
        return Err("Cancelled by user".to_string());
    }

    fs::create_dir_all(&config.dest_dir)
        .map_err(|e| format!("Failed to create downloads folder: {e}"))?;

    let client = build_http_client_with_ua(config.extra_headers.user_agent.as_deref())?;

    if let Some(audio_url) = config.secondary_url.clone() {
        return run_muxed_video_audio(
            client,
            config.url,
            audio_url,
            config.dest_dir,
            config.custom_filename,
            config.threads,
            config.extra_headers,
            trim,
            control_rx,
            on_progress,
            started,
        )
        .await;
    }

    if let Some(tr) = trim {
        if let Some(trimmed_path) = try_run_single_fmp4_sidx_trimmed(
            &client,
            &config.url,
            &config.dest_dir,
            config.custom_filename.as_deref(),
            config.threads,
            &config.extra_headers,
            tr,
            control_rx.clone(),
            Arc::clone(&on_progress),
            started,
        )
        .await?
        {
            return Ok(trimmed_path);
        }
    }

    let (out_path, already_remuxed_or_hls_trimmed) = run_single_target(
        client,
        config.url,
        config.dest_dir.clone(),
        config.custom_filename.clone(),
        config.threads,
        config.extra_headers,
        trim,
        control_rx,
        Arc::clone(&on_progress),
        started,
        true,
    )
    .await?;

    if let Some(tr) = trim {
        if !already_remuxed_or_hls_trimmed {
            if !media_trim::is_trimmable_path(&out_path) {
                let _ = fs::remove_file(&out_path);
                return Err(
                    "Trimming is supported for MP4, M4A, MOV, MP3, WAV, and HLS (.m3u8)"
                        .to_string(),
                );
            }
            let base_name = out_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("clip.mp4");
            let suffixed = append_trim_suffix(base_name, tr);
            let final_trimmed = unique_final_path(&config.dest_dir, &suffixed);
            let final_name = final_trimmed
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&suffixed)
                .to_string();

            let src_clone = out_path.clone();
            let dst_clone = final_trimmed.clone();
            let trim_res = tokio::task::spawn_blocking(move || {
                media_trim::trim_media_file(&src_clone, &dst_clone, tr)
            })
            .await
            .map_err(|e| format!("Trim task error: {e}"))?;

            let _ = fs::remove_file(&out_path);
            let written = match trim_res {
                Ok(n) => n,
                Err(e) => {
                    let _ = fs::remove_file(&final_trimmed);
                    return Err(e);
                }
            };

            on_progress(ProgressSnapshot {
                state: DownloadState::Completed,
                filename: final_name,
                total_size: Some(written),
                downloaded_bytes: written,
                supports_ranges: false,
                speed_bps: 0.0,
                peak_bps: 0.0,
                chunk_progress: vec![(written, written)],
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: Some(final_trimmed.clone()),
            });
            return Ok(final_trimmed);
        }
        return Ok(out_path);
    }

    // Remux standalone fMP4 .m4a (e.g. YouTube audio-only DASH) so players can seek
    if !already_remuxed_or_hls_trimmed
        && out_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("m4a"))
            .unwrap_or(false)
    {
        let remux_target = out_path.clone();
        if let Ok(Some(remux_len)) = tokio::task::spawn_blocking(move || {
            mp4_remux::remux_fmp4_file_in_place(&remux_target, None)
        })
        .await
        {
            let fname = out_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("audio.m4a")
                .to_string();
            on_progress(ProgressSnapshot {
                state: DownloadState::Completed,
                filename: fname,
                total_size: Some(remux_len),
                downloaded_bytes: remux_len,
                supports_ranges: false,
                speed_bps: 0.0,
                peak_bps: 0.0,
                chunk_progress: vec![(remux_len, remux_len)],
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: Some(out_path.clone()),
            });
        }
    }

    Ok(out_path)
}

async fn probe_fmp4_prefix(
    client: &Client,
    url: &str,
    extra: &RequestHeaders,
) -> Option<Vec<u8>> {
    let resp = apply_extra_headers_for_url(
        client
            .get(url)
            .header(ACCEPT_ENCODING, "identity")
            .header(RANGE, "bytes=0-65535"),
        extra,
        Some(url),
        Some(url),
    )
    .send()
    .await
    .ok()?;
    if resp.status() != StatusCode::PARTIAL_CONTENT && !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(bytes.to_vec())
}

#[allow(clippy::too_many_arguments)]
async fn download_range_window_to_file<F>(
    client: &Client,
    url: &str,
    extra: &RequestHeaders,
    init_bytes: &[u8],
    byte_start: u64,
    byte_end_inclusive: u64,
    out_file_path: &Path,
    threads: usize,
    control_rx: watch::Receiver<ControlSignal>,
    on_bytes: F,
) -> Result<(), String>
where
    F: Fn(u64, u64) + Send + Sync + 'static,
{
    if byte_end_inclusive < byte_start {
        return Err("Invalid byte range".to_string());
    }
    let win_len = byte_end_inclusive - byte_start + 1;
    let total_target = init_bytes.len() as u64 + win_len;

    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .open(out_file_path)
        .map_err(|e| format!("Failed to create range file: {e}"))?;
    try_mark_sparse(&file);
    file.set_len(total_target)
        .map_err(|e| format!("Insufficient disk space: {e}"))?;
    write_all_at(&file, init_bytes, 0).map_err(|e| format!("Failed to write init MP4: {e}"))?;

    let dl_counter = Arc::new(AtomicU64::new(init_bytes.len() as u64));
    let on_bytes = Arc::new(on_bytes);
    on_bytes(init_bytes.len() as u64, total_target);

    let workers = adaptive_threads_for_size(threads, Some(win_len), url).clamp(1, 16);
    let chunk_size = win_len.div_ceil(workers as u64).max(1);
    let file_arc = Arc::new(file);
    let extra_arc = Arc::new(extra.clone());
    let (abort_tx, abort_rx) = watch::channel(false);
    let mut handles = Vec::new();

    for idx in 0..workers {
        let local_s = (idx as u64) * chunk_size;
        if local_s >= win_len {
            break;
        }
        let local_e = (((idx as u64) + 1) * chunk_size - 1).min(win_len - 1);
        let remote_s = byte_start + local_s;
        let remote_e = byte_start + local_e;
        let write_base = init_bytes.len() as u64 + local_s;

        let w_client = client.clone();
        let w_url = url.to_string();
        let w_extra = Arc::clone(&extra_arc);
        let w_file = Arc::clone(&file_arc);
        let w_cnt = Arc::clone(&dl_counter);
        let w_cb = Arc::clone(&on_bytes);
        let mut w_ctrl = control_rx.clone();
        let mut w_abort = abort_rx.clone();
        let w_abort_tx = abort_tx.clone();

        handles.push(tokio::spawn(async move {
            let mut cur_local = 0u64;
            let need_len = remote_e - remote_s + 1;
            let mut retries = 0u32;
            let mut buf = Vec::with_capacity(WRITE_BUFFER_BYTES);
            let mut spare_buf = Vec::with_capacity(WRITE_BUFFER_BYTES);
            let mut pending_write: Option<tokio::task::JoinHandle<Result<Vec<u8>, String>>> = None;

            async fn flush_range_buf(
                buf: &mut Vec<u8>,
                spare_buf: &mut Vec<u8>,
                pending: &mut Option<tokio::task::JoinHandle<Result<Vec<u8>, String>>>,
                file_arc: &Arc<File>,
                write_off: u64,
            ) -> Result<(), String> {
                if let Some(h) = pending.take() {
                    let mut recycled = h.await.map_err(|e| e.to_string())??;
                    recycled.clear();
                    *spare_buf = recycled;
                }
                if buf.is_empty() {
                    return Ok(());
                }
                let next_spare = std::mem::take(spare_buf);
                let to_write = std::mem::replace(buf, next_spare);
                let f_ref = Arc::clone(file_arc);
                *pending = Some(tokio::task::spawn_blocking(move || {
                    write_all_at(&f_ref, &to_write, write_off)
                        .map_err(|e| format!("Range write error: {e}"))?;
                    Ok(to_write)
                }));
                Ok(())
            }

            while cur_local < need_len {
                if *w_ctrl.borrow() != ControlSignal::Run || *w_abort.borrow() {
                    break;
                }
                let rs = remote_s + cur_local;
                let req_re = cap_range_end_for_url(&w_url, rs, remote_e);
                let expected_sub = (req_re.saturating_sub(rs) + 1).min(need_len - cur_local);
                let req = apply_extra_headers_for_url(
                    w_client
                        .get(&w_url)
                        .header(ACCEPT_ENCODING, "identity")
                        .header(RANGE, format!("bytes={rs}-{req_re}")),
                    &w_extra,
                    Some(&w_url),
                    Some(&w_url),
                );
                let resp_res = tokio::select! {
                    r = req.send() => r,
                    _ = w_ctrl.changed() => break,
                    _ = w_abort.changed() => break,
                };
                match resp_res {
                    Ok(r) if r.status() == StatusCode::PARTIAL_CONTENT => {
                        let mut stream = r.bytes_stream();
                        let mut buf_start_local = cur_local;
                        let mut sub_got = 0u64;
                        while cur_local < need_len && sub_got < expected_sub {
                            let item = tokio::select! {
                                it = stream.next() => it,
                                _ = w_ctrl.changed() => break,
                                _ = w_abort.changed() => break,
                            };
                            match item {
                                Some(Ok(chunk)) => {
                                    if chunk.is_empty() {
                                        continue;
                                    }
                                    let sub_rem = expected_sub.saturating_sub(sub_got) as usize;
                                    let take = chunk.len().min((need_len - cur_local) as usize).min(sub_rem);
                                    if take == 0 {
                                        break;
                                    }
                                    buf.extend_from_slice(&chunk[..take]);
                                    cur_local += take as u64;
                                    sub_got += take as u64;
                                    let tot_now = w_cnt.fetch_add(take as u64, Ordering::Relaxed) + take as u64;
                                    w_cb(tot_now.min(total_target), total_target);

                                    if buf.len() >= WRITE_BUFFER_BYTES {
                                        flush_range_buf(
                                            &mut buf,
                                            &mut spare_buf,
                                            &mut pending_write,
                                            &w_file,
                                            write_base + buf_start_local,
                                        )
                                        .await?;
                                        buf_start_local = cur_local;
                                    }
                                }
                                Some(Err(e)) => {
                                    retries += 1;
                                    if retries > 8 {
                                        let _ = w_abort_tx.send(true);
                                        return Err(format!("Range read error: {e}"));
                                    }
                                    break;
                                }
                                None => break,
                            }
                        }
                        if sub_got >= expected_sub {
                            retries = 0;
                        }
                        flush_range_buf(
                            &mut buf,
                            &mut spare_buf,
                            &mut pending_write,
                            &w_file,
                            write_base + buf_start_local,
                        )
                        .await?;
                    }
                    Ok(r) => {
                        let st = r.status();
                        if matches!(
                            st,
                            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::GONE
                        ) {
                            let _ = w_abort_tx.send(true);
                            return Err(format!("Server returned HTTP {st}"));
                        }
                        retries += 1;
                        if retries > 6 {
                            let _ = w_abort_tx.send(true);
                            return Err(format!("Server returned HTTP {st}"));
                        }
                    }
                    Err(e) => {
                        retries += 1;
                        if retries > 6 {
                            let _ = w_abort_tx.send(true);
                            return Err(format!("Network error: {e}"));
                        }
                    }
                }
            }
            if let Some(h) = pending_write.take() {
                let _ = h.await.map_err(|e| e.to_string())??;
            }
            Ok(())
        }));
    }

    let mut first_err = None;
    for h in handles {
        match h.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e.to_string());
                }
            }
        }
    }
    let _ = abort_tx;
    if *control_rx.borrow() == ControlSignal::Cancel {
        let _ = fs::remove_file(out_file_path);
        return Err("Cancelled".to_string());
    }
    if *control_rx.borrow() == ControlSignal::Pause {
        let _ = fs::remove_file(out_file_path);
        return Err("PAUSED".to_string());
    }
    if let Some(e) = first_err {
        let _ = fs::remove_file(out_file_path);
        return Err(e);
    }
    let _ = file_arc.sync_all();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn try_run_single_fmp4_sidx_trimmed<F>(
    client: &Client,
    url: &str,
    dest_dir: &Path,
    custom_filename: Option<&str>,
    threads: usize,
    extra: &RequestHeaders,
    trim: TrimRange,
    control_rx: watch::Receiver<ControlSignal>,
    on_progress: Arc<F>,
    started: Instant,
) -> Result<Option<PathBuf>, String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let Some(prefix) = probe_fmp4_prefix(client, url, extra).await else {
        return Ok(None);
    };
    let Some(sidx) = mp4_remux::parse_fmp4_init_and_sidx(&prefix) else {
        return Ok(None);
    };
    let win = mp4_remux::plan_sidx_byte_window(&sidx, trim.start_secs, trim.end_secs)
        .ok_or_else(|| "Trim range exceeds stream duration".to_string())?;
    let Some(init_slice) = prefix.get(..win.init_end as usize) else {
        return Ok(None);
    };

    let raw_name = custom_filename
        .map(sanitize_filename)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| filename_from_url(url));
    let suffixed = append_trim_suffix(&raw_name, trim);
    let (filename, part_path, _meta, _guard) = claim_unique_part_paths(dest_dir, &suffixed);

    let p_cb = Arc::clone(&on_progress);
    let fname_cb = filename.clone();
    let dl_res = download_range_window_to_file(
        client,
        url,
        extra,
        init_slice,
        win.byte_start,
        win.byte_end_inclusive,
        &part_path,
        threads,
        control_rx.clone(),
        move |dl, tot| {
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let bps = (dl as f64) * 8.0 / elapsed;
            p_cb(ProgressSnapshot {
                state: DownloadState::Downloading,
                filename: fname_cb.clone(),
                total_size: Some(tot),
                downloaded_bytes: dl,
                supports_ranges: false,
                speed_bps: bps,
                peak_bps: bps,
                chunk_progress: vec![(dl, tot)],
                elapsed_secs: elapsed,
                output_path: None,
            });
        },
    )
    .await;
    if let Err(e) = dl_res {
        let ctrl_now = *control_rx.borrow();
        if ctrl_now != ControlSignal::Run {
            let st = if ctrl_now == ControlSignal::Cancel {
                DownloadState::Cancelled
            } else {
                DownloadState::Paused
            };
            on_progress(ProgressSnapshot {
                state: st,
                filename,
                total_size: None,
                downloaded_bytes: 0,
                supports_ranges: false,
                speed_bps: 0.0,
                peak_bps: 0.0,
                chunk_progress: vec![],
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: None,
            });
        }
        return Err(e);
    }

    let rel_s = (trim.start_secs - win.window_start_secs).max(0.0);
    let rel_e = trim.end_secs.map(|e| (e - win.window_start_secs).max(0.05));
    let p_trim = part_path.clone();
    let trim_res = tokio::task::spawn_blocking(move || -> Result<u64, String> {
        mp4_remux::remux_fmp4_file_in_place(&p_trim, Some((rel_s, rel_e)))
            .ok_or_else(|| "Failed to trim stream segments".to_string())
    })
    .await
    .map_err(|e| e.to_string())?;

    let final_len = match trim_res {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            return Err(e);
        }
    };

    let final_path = unique_final_path(dest_dir, &filename);
    fs::rename(&part_path, &final_path).map_err(|e| format!("Failed to save file: {e}"))?;

    on_progress(ProgressSnapshot {
        state: DownloadState::Completed,
        filename,
        total_size: Some(final_len),
        downloaded_bytes: final_len,
        supports_ranges: false,
        speed_bps: 0.0,
        peak_bps: 0.0,
        chunk_progress: vec![(final_len, final_len)],
        elapsed_secs: started.elapsed().as_secs_f64(),
        output_path: Some(final_path.clone()),
    });

    Ok(Some(final_path))
}

fn adaptive_threads_for_size(requested: usize, total_size: Option<u64>, url: &str) -> usize {
    let req = requested.clamp(1, 64);
    let size_cap = match total_size {
        Some(sz) if sz < 4 * 1024 * 1024 => 4,
        Some(sz) if sz < 20 * 1024 * 1024 => 8,
        Some(sz) if sz < 100 * 1024 * 1024 => 16,
        _ => 64,
    };
    let host_cap = if url.contains(".googlevideo.com/") {
        8
    } else if url.contains(".tiktok.com/") || url.contains(".tiktokcdn") || url.contains(".tiktokv.com/") {
        4
    } else {
        64
    };
    req.min(size_cap).min(host_cap).max(1)
}

#[allow(clippy::too_many_arguments)]
async fn try_download_mux_sidx_pair<F>(
    client: &Client,
    video_url: &str,
    audio_url: &str,
    dest_dir: &Path,
    tmp_v_name: &str,
    tmp_a_name: &str,
    final_name: &str,
    threads: usize,
    extra: &RequestHeaders,
    trim: TrimRange,
    control_rx: &watch::Receiver<ControlSignal>,
    on_progress: &Arc<F>,
    started: Instant,
) -> Result<Option<(PathBuf, PathBuf, f64, f64)>, String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let (v_pref_opt, a_pref_opt) = tokio::join!(
        probe_fmp4_prefix(client, video_url, extra),
        probe_fmp4_prefix(client, audio_url, extra),
    );
    let (Some(v_pref), Some(a_pref)) = (v_pref_opt, a_pref_opt) else {
        return Ok(None);
    };
    let (Some(v_sidx), Some(a_sidx)) = (
        mp4_remux::parse_fmp4_init_and_sidx(&v_pref),
        mp4_remux::parse_fmp4_init_and_sidx(&a_pref),
    ) else {
        return Ok(None);
    };
    let v_win = mp4_remux::plan_sidx_byte_window(&v_sidx, trim.start_secs, trim.end_secs)
        .ok_or_else(|| "Trim range exceeds video duration".to_string())?;
    let a_start_req = v_win.window_start_secs.min(trim.start_secs);
    let a_end_req = trim.end_secs.map(|e| e + 6.0);
    let a_win = mp4_remux::plan_sidx_byte_window(&a_sidx, a_start_req, a_end_req)
        .ok_or_else(|| "Trim range exceeds audio duration".to_string())?;

    let (Some(v_init), Some(a_init)) = (
        v_pref.get(..v_win.init_end as usize),
        a_pref.get(..a_win.init_end as usize),
    ) else {
        return Ok(None);
    };

    let v_path = dest_dir.join(tmp_v_name);
    let a_path = dest_dir.join(tmp_a_name);
    let v_tot = (v_init.len() as u64) + (v_win.byte_end_inclusive - v_win.byte_start + 1);
    let a_tot = (a_init.len() as u64) + (a_win.byte_end_inclusive - a_win.byte_start + 1);
    let comb_tot = v_tot + a_tot;
    let v_dl_acc = Arc::new(AtomicU64::new(0));
    let a_dl_acc = Arc::new(AtomicU64::new(0));

    let v_dl_c = Arc::clone(&v_dl_acc);
    let a_dl_c = Arc::clone(&a_dl_acc);
    let prog_v = Arc::clone(on_progress);
    let name_v = final_name.to_string();

    let v_dl_c2 = Arc::clone(&v_dl_acc);
    let a_dl_c2 = Arc::clone(&a_dl_acc);
    let prog_a = Arc::clone(on_progress);
    let name_a = final_name.to_string();

    let v_threads = (threads * 3 / 4).max(1);
    let a_threads = (threads.saturating_sub(v_threads)).clamp(1, 8);

    let v_fut = download_range_window_to_file(
        client,
        video_url,
        extra,
        v_init,
        v_win.byte_start,
        v_win.byte_end_inclusive,
        &v_path,
        v_threads,
        control_rx.clone(),
        move |dl, _| {
            v_dl_c.store(dl, Ordering::Relaxed);
            let cur = dl + a_dl_c.load(Ordering::Relaxed);
            let el = started.elapsed().as_secs_f64().max(0.05);
            let bps = (cur as f64) * 8.0 / el;
            prog_v(ProgressSnapshot {
                state: DownloadState::Downloading,
                filename: name_v.clone(),
                total_size: Some(comb_tot),
                downloaded_bytes: cur.min(comb_tot),
                supports_ranges: false,
                speed_bps: bps,
                peak_bps: bps,
                chunk_progress: vec![],
                elapsed_secs: el,
                output_path: None,
            });
        },
    );

    let a_fut = download_range_window_to_file(
        client,
        audio_url,
        extra,
        a_init,
        a_win.byte_start,
        a_win.byte_end_inclusive,
        &a_path,
        a_threads,
        control_rx.clone(),
        move |dl, _| {
            a_dl_c2.store(dl, Ordering::Relaxed);
            let cur = v_dl_c2.load(Ordering::Relaxed) + dl;
            let el = started.elapsed().as_secs_f64().max(0.05);
            let bps = (cur as f64) * 8.0 / el;
            prog_a(ProgressSnapshot {
                state: DownloadState::Downloading,
                filename: name_a.clone(),
                total_size: Some(comb_tot),
                downloaded_bytes: cur.min(comb_tot),
                supports_ranges: false,
                speed_bps: bps,
                peak_bps: bps,
                chunk_progress: vec![],
                elapsed_secs: el,
                output_path: None,
            });
        },
    );

    if let Err(e) = tokio::try_join!(v_fut, a_fut) {
        let _ = fs::remove_file(&v_path);
        let _ = fs::remove_file(&a_path);
        let ctrl_now = *control_rx.borrow();
        if ctrl_now != ControlSignal::Run {
            let st = if ctrl_now == ControlSignal::Cancel {
                DownloadState::Cancelled
            } else {
                DownloadState::Paused
            };
            on_progress(ProgressSnapshot {
                state: st,
                filename: final_name.to_string(),
                total_size: None,
                downloaded_bytes: 0,
                supports_ranges: false,
                speed_bps: 0.0,
                peak_bps: 0.0,
                chunk_progress: vec![],
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: None,
            });
        }
        return Err(e);
    }

    Ok(Some((
        v_path,
        a_path,
        v_win.window_start_secs,
        a_win.window_start_secs,
    )))
}

#[allow(clippy::too_many_arguments)]
async fn run_muxed_video_audio<F>(
    client: Client,
    video_url: String,
    audio_url: String,
    dest_dir: PathBuf,
    custom_filename: Option<String>,
    threads: usize,
    extra_headers: RequestHeaders,
    trim: Option<TrimRange>,
    control_rx: watch::Receiver<ControlSignal>,
    on_progress: Arc<F>,
    started: Instant,
) -> Result<PathBuf, String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let raw_name = custom_filename
        .as_deref()
        .map(sanitize_filename)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "video.mp4".to_string());
    let final_name = match trim {
        Some(tr) => append_trim_suffix(&raw_name, tr),
        None => raw_name,
    };

    // Deterministic tag per (final_name, video_url, audio_url) so Pause/Resume reuses temp files.
    // If an identical mux job is already running in this process, pick a disambiguated suffix.
    let mut tag = fnv1a_64_parts(&[&final_name, &video_url, &audio_url]);
    let (tmp_v_name, tmp_a_name, mux_part, expected_v_path, _mux_guard) = loop {
        let tv = format!(".warp_v_{tag:016x}.tmp");
        let ta = format!(".warp_a_{tag:016x}.tmp");
        let mp = dest_dir.join(format!(".warp_mux_{tag:016x}.part"));
        if let Some(guard) = try_claim_exact_part_path(&mp) {
            let ev = dest_dir.join(&tv);
            break (tv, ta, mp, ev, guard);
        }
        tag = tag.wrapping_add(1);
    };
    let expected_v_part = dest_dir.join(format!("{tmp_v_name}.part"));
    let expected_v_meta = dest_dir.join(format!("{tmp_v_name}.part.warp"));
    let expected_a_path = dest_dir.join(&tmp_a_name);
    let expected_a_part = dest_dir.join(format!("{tmp_a_name}.part"));
    let expected_a_meta = dest_dir.join(format!("{tmp_a_name}.part.warp"));

    let mut v_win_offset = 0.0f64;
    let mut a_win_offset = 0.0f64;
    let mut sidx_pair = None;
    if let Some(tr) = trim {
        sidx_pair = try_download_mux_sidx_pair(
            &client,
            &video_url,
            &audio_url,
            &dest_dir,
            &tmp_v_name,
            &tmp_a_name,
            &final_name,
            threads,
            &extra_headers,
            tr,
            &control_rx,
            &on_progress,
            started,
        )
        .await?;
    }

    let v_ready = expected_v_path.is_file()
        && fs::metadata(&expected_v_path).map(|m| m.len()).unwrap_or(0) > 0
        && !expected_v_part.exists()
        && !expected_v_meta.exists();
    let a_ready = expected_a_path.is_file()
        && fs::metadata(&expected_a_path).map(|m| m.len()).unwrap_or(0) > 0
        && !expected_a_part.exists()
        && !expected_a_meta.exists();

    let (v_path, a_path) = if let Some((vp, ap, vo, ao)) = sidx_pair {
        v_win_offset = vo;
        a_win_offset = ao;
        (vp, ap)
    } else if v_ready && a_ready {
        (expected_v_path, expected_a_path)
    } else if v_ready {
        let v_size = fs::metadata(&expected_v_path).map(|m| m.len()).unwrap_or(0);
        let prog_a = Arc::clone(&on_progress);
        let name_a = final_name.clone();
        let a_res = run_single_target(
            client,
            audio_url,
            dest_dir.clone(),
            Some(tmp_a_name),
            threads,
            extra_headers,
            None,
            control_rx.clone(),
            Arc::new(move |mut snap: ProgressSnapshot| {
                snap.filename = name_a.clone();
                snap.output_path = None;
                snap.downloaded_bytes = snap.downloaded_bytes.saturating_add(v_size);
                snap.total_size = snap.total_size.map(|t| t.saturating_add(v_size));
                if snap.state == DownloadState::Completed {
                    snap.state = DownloadState::Downloading;
                }
                prog_a(snap);
            }),
            started,
            false,
        )
        .await;
        let (ap, _) = match a_res {
            Ok(res) => res,
            Err(e) => {
                if *control_rx.borrow() == ControlSignal::Cancel {
                    let _ = fs::remove_file(&expected_v_path);
                }
                return Err(e);
            }
        };
        (expected_v_path, ap)
    } else if a_ready {
        let a_size = fs::metadata(&expected_a_path).map(|m| m.len()).unwrap_or(0);
        let prog_v = Arc::clone(&on_progress);
        let name_v = final_name.clone();
        let v_res = run_single_target(
            client,
            video_url,
            dest_dir.clone(),
            Some(tmp_v_name),
            threads,
            extra_headers,
            None,
            control_rx.clone(),
            Arc::new(move |mut snap: ProgressSnapshot| {
                snap.filename = name_v.clone();
                snap.output_path = None;
                snap.downloaded_bytes = snap.downloaded_bytes.saturating_add(a_size);
                snap.total_size = snap.total_size.map(|t| t.saturating_add(a_size));
                if snap.state == DownloadState::Completed {
                    snap.state = DownloadState::Downloading;
                }
                prog_v(snap);
            }),
            started,
            false,
        )
        .await;
        let (vp, _) = match v_res {
            Ok(res) => res,
            Err(e) => {
                if *control_rx.borrow() == ControlSignal::Cancel {
                    let _ = fs::remove_file(&expected_a_path);
                }
                return Err(e);
            }
        };
        (vp, expected_a_path)
    } else {
        #[derive(Default)]
        struct MuxProgress {
            v_dl: u64,
            v_tot: Option<u64>,
            v_bps: f64,
            v_peak: f64,
            v_ranges: bool,
            a_dl: u64,
            a_tot: Option<u64>,
            a_bps: f64,
            a_peak: f64,
            a_ranges: bool,
        }

        let mux_prog = Arc::new(Mutex::new(MuxProgress::default()));
        fn emit_mux<F: Fn(ProgressSnapshot)>(
            mp: &Mutex<MuxProgress>,
            prog_fn: &F,
            fname: &str,
            snap_state: DownloadState,
            started: Instant,
        ) {
            let g = mp.lock().unwrap();
            let total = match (g.v_tot, g.a_tot) {
                (Some(v), Some(a)) => Some(v.saturating_add(a)),
                (Some(v), None) => Some(v.saturating_add(g.a_dl)),
                _ => None,
            };
            let st = if snap_state == DownloadState::Completed {
                DownloadState::Downloading
            } else {
                snap_state
            };
            prog_fn(ProgressSnapshot {
                state: st,
                filename: fname.to_string(),
                total_size: total,
                downloaded_bytes: g.v_dl.saturating_add(g.a_dl),
                supports_ranges: g.v_ranges || g.a_ranges,
                speed_bps: g.v_bps + g.a_bps,
                peak_bps: (g.v_peak + g.a_peak).max(g.v_bps + g.a_bps),
                chunk_progress: vec![],
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: None,
            });
        }

        let v_threads = if threads <= 2 { 1 } else { (threads * 3 / 4).max(1) };
        let a_threads = (threads.saturating_sub(v_threads)).clamp(1, 8);

        let mp_v = Arc::clone(&mux_prog);
        let prog_v = Arc::clone(&on_progress);
        let name_v = final_name.clone();
        let v_fut = run_single_target(
            client.clone(),
            video_url,
            dest_dir.clone(),
            Some(tmp_v_name),
            v_threads,
            extra_headers.clone(),
            None,
            control_rx.clone(),
            Arc::new(move |snap: ProgressSnapshot| {
                {
                    let mut g = mp_v.lock().unwrap();
                    g.v_dl = snap.downloaded_bytes;
                    if snap.total_size.is_some() {
                        g.v_tot = snap.total_size;
                    }
                    g.v_bps = snap.speed_bps;
                    g.v_peak = g.v_peak.max(snap.peak_bps);
                    g.v_ranges = snap.supports_ranges;
                }
                emit_mux(&mp_v, &*prog_v, &name_v, snap.state, started);
            }),
            started,
            false,
        );

        let expected_v_clone = expected_v_path.clone();
        let expected_a_clone = expected_a_path.clone();
        let expected_a_part_c = expected_a_part.clone();
        let expected_a_meta_c = expected_a_meta.clone();
        let mp_a = Arc::clone(&mux_prog);
        let prog_a = Arc::clone(&on_progress);
        let name_a = final_name.clone();
        let a_fut = run_single_target(
            client,
            audio_url,
            dest_dir.clone(),
            Some(tmp_a_name),
            a_threads,
            extra_headers,
            None,
            control_rx.clone(),
            Arc::new(move |snap: ProgressSnapshot| {
                {
                    let mut g = mp_a.lock().unwrap();
                    g.a_dl = snap.downloaded_bytes;
                    if snap.total_size.is_some() {
                        g.a_tot = snap.total_size;
                    }
                    g.a_bps = snap.speed_bps;
                    g.a_peak = g.a_peak.max(snap.peak_bps);
                    g.a_ranges = snap.supports_ranges;
                }
                emit_mux(&mp_a, &*prog_a, &name_a, snap.state, started);
            }),
            started,
            false,
        );

        match tokio::try_join!(v_fut, a_fut) {
            Ok(((vp, _), (ap, _))) => (vp, ap),
            Err(e) => {
                if *control_rx.borrow() == ControlSignal::Cancel {
                    let _ = fs::remove_file(&expected_v_clone);
                    let _ = fs::remove_file(&expected_v_part);
                    let _ = fs::remove_file(&expected_v_meta);
                    let _ = fs::remove_file(&expected_a_clone);
                    let _ = fs::remove_file(&expected_a_part_c);
                    let _ = fs::remove_file(&expected_a_meta_c);
                }
                return Err(e);
            }
        }
    };

    let final_path = unique_final_path(&dest_dir, &final_name);
    let v_p = v_path.clone();
    let a_p = a_path.clone();
    let m_p = mux_part.clone();
    let trim_bounds = trim.map(|t| (t.start_secs, t.end_secs));

    let mux_res = tokio::task::spawn_blocking(move || -> Result<u64, String> {
        let out_file = File::create(&m_p).map_err(|e| format!("Failed to create MP4: {e}"))?;
        let mut writer = std::io::BufWriter::with_capacity(4 * 1024 * 1024, out_file);
        let written = mp4_remux::mux_fmp4_files_trimmed_to_writer(
            &v_p,
            &a_p,
            trim_bounds,
            v_win_offset,
            a_win_offset,
            &mut writer,
        )
        .ok_or_else(|| {
            if trim_bounds.is_some() {
                "Failed to trim video and audio in the specified range".to_string()
            } else {
                "Failed to mux MP4 video and audio".to_string()
            }
        })?;
        Ok(written)
    })
    .await
    .map_err(|e| format!("Mux task error: {e}"))?;

    let _ = fs::remove_file(&v_path);
    let _ = fs::remove_file(&a_path);

    let total_bytes = match mux_res {
        Ok(sz) => sz,
        Err(e) => {
            let _ = fs::remove_file(&mux_part);
            return Err(e);
        }
    };

    fs::rename(&mux_part, &final_path).map_err(|e| {
        let _ = fs::remove_file(&mux_part);
        format!("Failed to save MP4: {e}")
    })?;

    on_progress(ProgressSnapshot {
        state: DownloadState::Completed,
        filename: final_name,
        total_size: Some(total_bytes),
        downloaded_bytes: total_bytes,
        supports_ranges: false,
        speed_bps: 0.0,
        peak_bps: 0.0,
        chunk_progress: vec![(total_bytes, total_bytes)],
        elapsed_secs: started.elapsed().as_secs_f64(),
        output_path: Some(final_path.clone()),
    });

    Ok(final_path)
}

#[allow(clippy::too_many_arguments)]
async fn run_single_target<F>(
    client: Client,
    url: String,
    dest_dir: PathBuf,
    custom_filename: Option<String>,
    threads: usize,
    extra_headers: RequestHeaders,
    trim: Option<TrimRange>,
    mut control_rx: watch::Receiver<ControlSignal>,
    on_progress: Arc<F>,
    started: Instant,
    allow_sanitize_override: bool,
) -> Result<(PathBuf, bool), String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let (probe, reusable_resp) = tokio::select! {
        p = probe_url_internal(&client, &url, &extra_headers) => p?,
        _ = control_rx.changed() => {
            let st = if *control_rx.borrow() == ControlSignal::Cancel {
                DownloadState::Cancelled
            } else {
                DownloadState::Paused
            };
            on_progress(ProgressSnapshot {
                state: st,
                filename: custom_filename.unwrap_or_else(|| filename_from_url(&url)),
                total_size: None,
                downloaded_bytes: 0,
                supports_ranges: false,
                speed_bps: 0.0,
                peak_bps: 0.0,
                chunk_progress: vec![],
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: None,
            });
            return Err("Stopped".to_string());
        }
    };
    let clean_custom = custom_filename
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let has_custom = clean_custom.is_some();
    let raw_filename = match clean_custom {
        Some(ref name) if allow_sanitize_override => sanitize_filename(name),
        Some(name) => name,
        None => probe.filename,
    };

    if probe.is_hls {
        return run_hls_download(
            client,
            url,
            probe.final_url,
            dest_dir,
            raw_filename,
            has_custom,
            threads,
            &extra_headers,
            trim,
            &mut control_rx,
            on_progress,
            started,
        )
        .await;
    }

    if probe.is_dash {
        return run_dash_download(
            client,
            url,
            probe.final_url,
            dest_dir,
            raw_filename,
            has_custom,
            threads,
            &extra_headers,
            trim,
            &mut control_rx,
            on_progress,
            started,
        )
        .await;
    }

    if trim.is_some() && !media_trim::is_trimmable_path(Path::new(&raw_filename)) {
        return Err("Trimming is supported for MP4, M4A, MOV, MP3, WAV, HLS (.m3u8), and DASH (.mpd)".to_string());
    }

    let (filename, part_path, meta_path, _part_guard) =
        claim_unique_part_paths(&dest_dir, &raw_filename);

    let effective_threads =
        adaptive_threads_for_size(threads, probe.total_size, &probe.final_url);

    if probe.supports_ranges {
        if let Some(total_size) = probe.total_size {
            if total_size >= MIN_MULTISTREAM_SIZE {
                let p = run_multistream(
                    client,
                    url,
                    probe.final_url,
                    dest_dir,
                    filename,
                    part_path,
                    meta_path,
                    total_size,
                    effective_threads,
                    extra_headers,
                    control_rx,
                    on_progress,
                    started,
                )
                .await?;
                return Ok((p, false));
            }
        }
    }

    let p = run_singlestream(
        client,
        url,
        probe.final_url,
        dest_dir,
        filename,
        part_path,
        probe.total_size,
        probe.supports_ranges,
        &extra_headers,
        reusable_resp,
        &mut control_rx,
        on_progress,
        started,
    )
    .await?;
    Ok((p, false))
}

#[allow(clippy::too_many_arguments)]
async fn run_multistream<F>(
    client: Client,
    orig_url: String,
    final_url: String,
    dest_dir: PathBuf,
    filename: String,
    part_path: PathBuf,
    meta_path: PathBuf,
    total_size: u64,
    threads: usize,
    extra_headers: RequestHeaders,
    control_rx: watch::Receiver<ControlSignal>,
    on_progress: Arc<F>,
    started: Instant,
) -> Result<PathBuf, String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let workers = threads.clamp(1, 64);

    let meta = match load_metadata(&meta_path) {
        Some(m)
            if m.total_size == total_size
                && (m.url == orig_url || m.final_url == final_url)
                && part_path.exists()
                && fs::metadata(&part_path).map(|md| md.len()).unwrap_or(0) == total_size =>
        {
            m
        }
        _ => ResumeMetadata {
            url: orig_url.clone(),
            final_url: final_url.clone(),
            filename: filename.clone(),
            total_size,
            chunks: build_chunks(total_size, workers),
        },
    };

    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&part_path)
        .map_err(|e| format!("Failed to open file: {e}"))?;
    try_mark_sparse(&file);
    file.set_len(total_size)
        .map_err(|e| format!("Insufficient disk space or file error: {e}"))?;
    let file = Arc::new(file);

    let initial_downloaded: u64 = meta.chunks.iter().map(|c| c.downloaded).sum();
    let total_downloaded = Arc::new(AtomicU64::new(initial_downloaded));
    let scheduler = Arc::new(Mutex::new(SchedulerState::from_chunks(meta.chunks)));
    let stop_monitor = Arc::new(AtomicBool::new(false));

    let mon_stop = Arc::clone(&stop_monitor);
    let mon_total = Arc::clone(&total_downloaded);
    let mon_sched = Arc::clone(&scheduler);
    let mon_meta_path = meta_path.clone();
    let mon_prog = Arc::clone(&on_progress);
    let mon_filename = filename.clone();
    let mon_orig_url = orig_url.clone();
    let mon_final_url = final_url.clone();

    let monitor_handle = tokio::spawn(async move {
        let mut last_bytes = mon_total.load(Ordering::Relaxed);
        let mut last_tick = Instant::now();
        let mut ema_bps = 0.0_f64;
        let mut peak_bps = 0.0_f64;
        let mut ticks = 0u64;

        while !mon_stop.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if mon_stop.load(Ordering::Relaxed) {
                break;
            }
            let now = Instant::now();
            let dt = now.duration_since(last_tick).as_secs_f64().max(0.05);
            let cur_bytes = mon_total.load(Ordering::Relaxed).min(total_size);
            let delta = cur_bytes.saturating_sub(last_bytes);
            let inst_bps = (delta as f64) * 8.0 / dt;
            ema_bps = if ema_bps == 0.0 {
                inst_bps
            } else {
                ema_bps * 0.65 + inst_bps * 0.35
            };
            if ema_bps > peak_bps {
                peak_bps = ema_bps;
            }
            last_bytes = cur_bytes;
            last_tick = now;

            let (chunk_progress, opt_meta) = {
                let g = mon_sched.lock().unwrap();
                let cp = g.chunk_progress();
                ticks += 1;
                let m = if ticks.is_multiple_of(12) {
                    Some(ResumeMetadata {
                        url: mon_orig_url.clone(),
                        final_url: mon_final_url.clone(),
                        filename: mon_filename.clone(),
                        total_size,
                        chunks: g.to_chunk_states(),
                    })
                } else {
                    None
                };
                (cp, m)
            };

            mon_prog(ProgressSnapshot {
                state: DownloadState::Downloading,
                filename: mon_filename.clone(),
                total_size: Some(total_size),
                downloaded_bytes: cur_bytes,
                supports_ranges: true,
                speed_bps: ema_bps,
                peak_bps,
                chunk_progress,
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: None,
            });

            if let Some(snapshot_meta) = opt_meta {
                let mp = mon_meta_path.clone();
                let _ = tokio::task::spawn_blocking(move || save_metadata_atomic(&mp, &snapshot_meta))
                    .await;
            }
        }
        peak_bps
    });

    let mut initial_slots = {
        let mut g = scheduler.lock().unwrap();
        g.claim_initial(workers)
    };
    while initial_slots.len() < workers {
        let stolen = {
            let mut g = scheduler.lock().unwrap();
            g.release_and_find_next(None)
        };
        match stolen {
            Some(idx) => initial_slots.push(idx),
            None => break,
        }
    }

    let extra_arc = Arc::new(extra_headers);
    let (abort_tx, abort_rx) = watch::channel(false);
    let mut handles = Vec::with_capacity(initial_slots.len());
    for (worker_num, seg_idx) in initial_slots.into_iter().enumerate() {
        let w_client = client.clone();
        let w_orig_url = orig_url.clone();
        let w_url = final_url.clone();
        let w_file = Arc::clone(&file);
        let w_sched = Arc::clone(&scheduler);
        let w_total_dl = Arc::clone(&total_downloaded);
        let w_extra = Arc::clone(&extra_arc);
        let mut w_ctrl = control_rx.clone();
        let mut w_abort = abort_rx.clone();
        let w_abort_tx = abort_tx.clone();

        handles.push(tokio::spawn(async move {
            if worker_num > 0
                && !sleep_with_signals(
                    Duration::from_millis((worker_num as u64) * 2),
                    &mut w_ctrl,
                    &mut w_abort,
                )
                .await
            {
                return Ok(());
            }
            let res = worker_loop(
                worker_num,
                seg_idx,
                w_client,
                &w_orig_url,
                &w_url,
                w_file,
                w_sched,
                w_total_dl,
                &w_extra,
                &mut w_ctrl,
                &mut w_abort,
            )
            .await;
            if res.is_err() {
                let _ = w_abort_tx.send(true);
            }
            res
        }));
    }

    let mut first_err: Option<String> = None;
    for h in handles {
        match h.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(format!("Download task error: {e}"));
                }
            }
        }
    }

    stop_monitor.store(true, Ordering::Relaxed);
    let peak_bps = monitor_handle.await.unwrap_or(0.0);

    let (saved_chunks, chunk_progress, verify_res) = {
        let g = scheduler.lock().unwrap();
        (g.to_chunk_states(), g.chunk_progress(), g.verify_complete(total_size))
    };
    let final_meta = ResumeMetadata {
        url: orig_url,
        final_url,
        filename: filename.clone(),
        total_size,
        chunks: saved_chunks,
    };

    let ctrl_now = *control_rx.borrow();
    if ctrl_now == ControlSignal::Cancel {
        drop(file);
        let _ = fs::remove_file(&part_path);
        let _ = fs::remove_file(&meta_path);
        on_progress(ProgressSnapshot {
            state: DownloadState::Cancelled,
            filename,
            total_size: Some(total_size),
            downloaded_bytes: total_downloaded.load(Ordering::Relaxed).min(total_size),
            supports_ranges: true,
            speed_bps: 0.0,
            peak_bps,
            chunk_progress: vec![],
            elapsed_secs: started.elapsed().as_secs_f64(),
            output_path: None,
        });
        return Err("Download cancelled".to_string());
    }

    if ctrl_now == ControlSignal::Pause {
        let _ = file.sync_data();
        let _ = save_metadata_atomic(&meta_path, &final_meta);
        let persisted_total: u64 = final_meta.chunks.iter().map(|c| c.downloaded).sum();
        on_progress(ProgressSnapshot {
            state: DownloadState::Paused,
            filename,
            total_size: Some(total_size),
            downloaded_bytes: persisted_total,
            supports_ranges: true,
            speed_bps: 0.0,
            peak_bps,
            chunk_progress,
            elapsed_secs: started.elapsed().as_secs_f64(),
            output_path: None,
        });
        return Err("PAUSED".to_string());
    }

    if let Some(err) = first_err {
        let _ = file.sync_data();
        let _ = save_metadata_atomic(&meta_path, &final_meta);
        let persisted_total: u64 = final_meta.chunks.iter().map(|c| c.downloaded).sum();
        on_progress(ProgressSnapshot {
            state: DownloadState::Failed(err.clone()),
            filename,
            total_size: Some(total_size),
            downloaded_bytes: persisted_total,
            supports_ranges: true,
            speed_bps: 0.0,
            peak_bps,
            chunk_progress,
            elapsed_secs: started.elapsed().as_secs_f64(),
            output_path: None,
        });
        return Err(err);
    }

    if let Err(integrity_err) = verify_res {
        let _ = file.sync_data();
        let _ = save_metadata_atomic(&meta_path, &final_meta);
        return Err(integrity_err);
    }

    file.sync_all()
        .map_err(|e| format!("Disk flush error: {e}"))?;
    drop(file);

    let disk_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if disk_len != total_size {
        return Err(format!(
            "File size on disk ({disk_len}) does not match expected ({total_size})"
        ));
    }

    let final_path = unique_final_path(&dest_dir, &filename);
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed to rename finished file: {e}"))?;
    let _ = fs::remove_file(&meta_path);

    on_progress(ProgressSnapshot {
        state: DownloadState::Completed,
        filename,
        total_size: Some(total_size),
        downloaded_bytes: total_size,
        supports_ranges: true,
        speed_bps: 0.0,
        peak_bps,
        chunk_progress,
        elapsed_secs: started.elapsed().as_secs_f64(),
        output_path: Some(final_path.clone()),
    });

    Ok(final_path)
}

async fn sleep_with_signals(
    dur: Duration,
    control_rx: &mut watch::Receiver<ControlSignal>,
    abort_rx: &mut watch::Receiver<bool>,
) -> bool {
    if *control_rx.borrow() != ControlSignal::Run || *abort_rx.borrow() {
        return false;
    }
    tokio::select! {
        _ = tokio::time::sleep(dur) => *control_rx.borrow() == ControlSignal::Run && !*abort_rx.borrow(),
        _ = control_rx.changed() => false,
        _ = abort_rx.changed() => false,
    }
}

#[allow(clippy::too_many_arguments)]
async fn worker_loop(
    worker_num: usize,
    initial_idx: usize,
    client: Client,
    orig_url: &str,
    url: &str,
    file: Arc<File>,
    scheduler: Arc<Mutex<SchedulerState>>,
    total_dl: Arc<AtomicU64>,
    extra: &RequestHeaders,
    control_rx: &mut watch::Receiver<ControlSignal>,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<(), String> {
    let mut current_idx = Some(initial_idx);

    while let Some(seg_idx) = current_idx {
        download_segment(
            worker_num,
            seg_idx,
            &client,
            orig_url,
            url,
            &file,
            &scheduler,
            &total_dl,
            extra,
            control_rx,
            abort_rx,
        )
        .await?;

        if *control_rx.borrow() != ControlSignal::Run || *abort_rx.borrow() {
            let mut g = scheduler.lock().unwrap();
            g.segments[seg_idx].in_use = false;
            return Ok(());
        }

        let mut g = scheduler.lock().unwrap();
        current_idx = g.release_and_find_next(Some(seg_idx));
    }

    Ok(())
}

type PendingWrite = tokio::task::JoinHandle<Result<(Vec<u8>, u64, bool), String>>;

async fn await_pending_write(
    pending: &mut Option<PendingWrite>,
    spare_buf: &mut Vec<u8>,
    seg_idx: usize,
    scheduler: &Arc<Mutex<SchedulerState>>,
) -> Result<bool, String> {
    let Some(handle) = pending.take() else {
        return Ok(false);
    };
    let (mut recycled_buf, written, seg_done) = handle.await.map_err(|e| e.to_string())??;
    recycled_buf.clear();
    *spare_buf = recycled_buf;
    if written > 0 {
        scheduler.lock().unwrap().confirm_persisted(seg_idx, written);
    }
    Ok(seg_done)
}

async fn start_flush_segment_buf(
    seg_idx: usize,
    buf: &mut Vec<u8>,
    spare_buf: &mut Vec<u8>,
    file: &Arc<File>,
    scheduler: &Arc<Mutex<SchedulerState>>,
    total_dl: &Arc<AtomicU64>,
    pending: &mut Option<PendingWrite>,
) -> Result<bool, String> {
    if await_pending_write(pending, spare_buf, seg_idx, scheduler).await? {
        if !buf.is_empty() {
            total_dl.fetch_sub(buf.len() as u64, Ordering::Relaxed);
            buf.clear();
        }
        scheduler.lock().unwrap().clear_buffered(seg_idx);
        return Ok(true);
    }

    if buf.is_empty() {
        let mut g = scheduler.lock().unwrap();
        g.clear_buffered(seg_idx);
        let (pos, end) = g.current_bounds(seg_idx);
        return Ok(pos > end);
    }

    let next_buf = if spare_buf.capacity() > 0 {
        std::mem::take(spare_buf)
    } else {
        Vec::with_capacity(WRITE_BUFFER_BYTES)
    };
    let mut to_write = std::mem::replace(buf, next_buf);
    let raw_len = to_write.len();

    let (write_off, actual_len, seg_end) = {
        let mut g = scheduler.lock().unwrap();
        g.reserve_write(seg_idx, raw_len)
    };

    if actual_len < raw_len {
        let discarded = (raw_len - actual_len) as u64;
        total_dl.fetch_sub(discarded, Ordering::Relaxed);
        to_write.truncate(actual_len);
    }

    let seg_done_after = write_off + (actual_len as u64) > seg_end;
    if actual_len > 0 {
        let f_clone = Arc::clone(file);
        let written_u64 = actual_len as u64;
        let handle = tokio::task::spawn_blocking(move || {
            write_all_at(&f_clone, &to_write, write_off)
                .map_err(|e| format!("Disk write error: {e}"))?;
            Ok((to_write, written_u64, seg_done_after))
        });
        *pending = Some(handle);
        if seg_done_after {
            return await_pending_write(pending, spare_buf, seg_idx, scheduler).await;
        }
    } else {
        to_write.clear();
        *spare_buf = to_write;
    }

    Ok(seg_done_after)
}

async fn flush_all_pending(
    seg_idx: usize,
    buf: &mut Vec<u8>,
    spare_buf: &mut Vec<u8>,
    file: &Arc<File>,
    scheduler: &Arc<Mutex<SchedulerState>>,
    total_dl: &Arc<AtomicU64>,
    pending: &mut Option<PendingWrite>,
) -> Result<bool, String> {
    if start_flush_segment_buf(seg_idx, buf, spare_buf, file, scheduler, total_dl, pending).await? {
        return Ok(true);
    }
    await_pending_write(pending, spare_buf, seg_idx, scheduler).await
}

#[allow(clippy::too_many_arguments)]
async fn download_segment(
    worker_num: usize,
    seg_idx: usize,
    client: &Client,
    orig_url: &str,
    url: &str,
    file: &Arc<File>,
    scheduler: &Arc<Mutex<SchedulerState>>,
    total_dl: &Arc<AtomicU64>,
    extra: &RequestHeaders,
    control_rx: &mut watch::Receiver<ControlSignal>,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<(), String> {
    let mut retries = 0u32;

    loop {
        if *control_rx.borrow() != ControlSignal::Run || *abort_rx.borrow() {
            return Ok(());
        }

        let (range_start, range_end) = scheduler.lock().unwrap().current_bounds(seg_idx);
        if range_start > range_end {
            return Ok(());
        }

        let req_end = cap_range_end_for_url(url, range_start, range_end);
        let expected_subrange = req_end.saturating_sub(range_start) + 1;
        let range_header = format!("bytes={range_start}-{req_end}");
        let send_fut = apply_extra_headers_for_url(
            client
                .get(url)
                .header(ACCEPT_ENCODING, "identity")
                .header(RANGE, &range_header),
            extra,
            Some(orig_url),
            Some(url),
        )
        .send();

        let resp_res = tokio::select! {
            _ = control_rx.changed() => {
                if *control_rx.borrow() != ControlSignal::Run {
                    return Ok(());
                }
                continue;
            }
            _ = abort_rx.changed() => {
                if *abort_rx.borrow() {
                    return Ok(());
                }
                continue;
            }
            res = send_fut => res,
        };

        let resp = match resp_res {
            Ok(r) if r.status() == StatusCode::PARTIAL_CONTENT => {
                // Verify server didn't return wrong Content-Range start
                if let Some(cr) = r.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
                    if let Some(actual_start) = parse_content_range_start(cr) {
                        if actual_start != range_start {
                            return Err(format!(
                                "Server returned invalid range ({actual_start} instead of {range_start})"
                            ));
                        }
                    }
                }
                r
            }
            Ok(r) if r.status().is_success() && range_start == 0 => {
                // Only valid if we requested from byte 0
                r
            }
            Ok(r) if r.status().is_success() => {
                return Err("Server ignored Range request during resume".to_string());
            }
            Ok(r) => {
                let st = r.status();
                if matches!(
                    st,
                    StatusCode::UNAUTHORIZED
                        | StatusCode::FORBIDDEN
                        | StatusCode::NOT_FOUND
                        | StatusCode::GONE
                        | StatusCode::RANGE_NOT_SATISFIABLE
                        | StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
                ) {
                    if st == StatusCode::FORBIDDEN && url.contains(".googlevideo.com/") {
                        return Err(
                            "YouTube rejected stream request (HTTP 403 — PO-token restriction)".to_string(),
                        );
                    }
                    return Err(format!("Worker {}: HTTP {}", worker_num, st));
                }
                retries += 1;
                if retries > MAX_CHUNK_RETRIES {
                    return Err(format!("Worker {}: HTTP {}", worker_num, st));
                }
                let retry_after_ms = r
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .map(|secs| secs.clamp(1, 15) * 1000);
                let backoff = retry_after_ms.unwrap_or_else(|| {
                    (350u64 * (1u64 << retries.min(4))) + ((worker_num as u64 % 7) * 80)
                });
                if !sleep_with_signals(Duration::from_millis(backoff), control_rx, abort_rx).await {
                    return Ok(());
                }
                continue;
            }
            Err(e) => {
                retries += 1;
                if retries > MAX_CHUNK_RETRIES {
                    return Err(format!("Worker {}: network error ({e})", worker_num));
                }
                let backoff = (350u64 * (1u64 << retries.min(4))) + ((worker_num as u64 % 7) * 80);
                if !sleep_with_signals(Duration::from_millis(backoff), control_rx, abort_rx).await {
                    return Ok(());
                }
                continue;
            }
        };

        let mut stream = resp.bytes_stream();
        let mut buf: Vec<u8> = Vec::with_capacity(WRITE_BUFFER_BYTES);
        let mut spare_buf: Vec<u8> = Vec::with_capacity(WRITE_BUFFER_BYTES);
        let mut pending_write: Option<PendingWrite> = None;
        let mut errored = false;
        let mut subrange_received = 0u64;

        loop {
            tokio::select! {
                _ = control_rx.changed() => {
                    if *control_rx.borrow() != ControlSignal::Run {
                        let _ = flush_all_pending(seg_idx, &mut buf, &mut spare_buf, file, scheduler, total_dl, &mut pending_write).await?;
                        return Ok(());
                    }
                }
                _ = abort_rx.changed() => {
                    if *abort_rx.borrow() {
                        let _ = flush_all_pending(seg_idx, &mut buf, &mut spare_buf, file, scheduler, total_dl, &mut pending_write).await?;
                        return Ok(());
                    }
                }
                item = stream.next() => {
                    match item {
                        Some(Ok(bytes)) => {
                            let (slice_len, remaining) = {
                                let mut g = scheduler.lock().unwrap();
                                let (cur_pos, cur_end) = g.current_bounds(seg_idx);
                                let seg_rem = (cur_end + 1)
                                    .saturating_sub(cur_pos + buf.len() as u64) as usize;
                                let sub_rem = expected_subrange.saturating_sub(subrange_received) as usize;
                                let rem = seg_rem.min(sub_rem);
                                if rem == 0 {
                                    (0, 0)
                                } else {
                                    let take = bytes.len().min(rem);
                                    if take > 0 {
                                        g.add_buffered(seg_idx, take as u64);
                                    }
                                    (take, rem)
                                }
                            };
                            if remaining == 0 {
                                break;
                            }
                            let slice = &bytes[..slice_len];
                            if !slice.is_empty() {
                                buf.extend_from_slice(slice);
                                subrange_received += slice.len() as u64;
                                total_dl.fetch_add(slice.len() as u64, Ordering::Relaxed);
                            }
                            if buf.len() >= WRITE_BUFFER_BYTES {
                                let seg_done = start_flush_segment_buf(
                                    seg_idx,
                                    &mut buf,
                                    &mut spare_buf,
                                    file,
                                    scheduler,
                                    total_dl,
                                    &mut pending_write,
                                )
                                .await?;
                                if seg_done {
                                    return Ok(());
                                }
                            }
                            if slice.len() == remaining || subrange_received >= expected_subrange {
                                break;
                            }
                        }
                        Some(Err(_e)) => {
                            let seg_done = flush_all_pending(seg_idx, &mut buf, &mut spare_buf, file, scheduler, total_dl, &mut pending_write).await?;
                            if seg_done {
                                return Ok(());
                            }
                            errored = true;
                            break;
                        }
                        None => break,
                    }
                }
            }
        }

        let seg_done = flush_all_pending(seg_idx, &mut buf, &mut spare_buf, file, scheduler, total_dl, &mut pending_write).await?;
        if seg_done {
            return Ok(());
        }

        if !errored && subrange_received >= expected_subrange {
            retries = 0;
            continue;
        }

        if errored {
            retries += 1;
            if retries > MAX_CHUNK_RETRIES {
                return Err(format!(
                    "Worker {}: retry limit exceeded after connection drop",
                    worker_num
                ));
            }
            let backoff = (350u64 * (1u64 << retries.min(4))) + ((worker_num as u64 % 7) * 80);
            if !sleep_with_signals(Duration::from_millis(backoff), control_rx, abort_rx).await {
                return Ok(());
            }
        } else {
            // Stream ended early without reaching cur_end: retry remaining range
            retries += 1;
            if retries > MAX_CHUNK_RETRIES {
                return Err(format!(
                    "Worker {}: server closed connection before end of segment",
                    worker_num
                ));
            }
            if !sleep_with_signals(Duration::from_millis(250), control_rx, abort_rx).await {
                return Ok(());
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_singlestream<F>(
    client: Client,
    orig_url: String,
    url: String,
    dest_dir: PathBuf,
    filename: String,
    part_path: PathBuf,
    total_size: Option<u64>,
    supports_ranges: bool,
    extra: &RequestHeaders,
    mut initial_resp: Option<reqwest::Response>,
    control_rx: &mut watch::Receiver<ControlSignal>,
    on_progress: Arc<F>,
    started: Instant,
) -> Result<PathBuf, String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let mut retries = 0u32;
    let resp = if let Some(r) = initial_resp.take() {
        r
    } else {
        loop {
            if *control_rx.borrow() != ControlSignal::Run {
                let state = if *control_rx.borrow() == ControlSignal::Cancel {
                    DownloadState::Cancelled
                } else {
                    DownloadState::Paused
                };
                on_progress(ProgressSnapshot {
                    state,
                    filename,
                    total_size,
                    downloaded_bytes: 0,
                    supports_ranges,
                    speed_bps: 0.0,
                    peak_bps: 0.0,
                    chunk_progress: vec![],
                    elapsed_secs: started.elapsed().as_secs_f64(),
                    output_path: None,
                });
                return Err("Stopped".to_string());
            }

            let mut req = client.get(&url).header(ACCEPT_ENCODING, "identity");
            if supports_ranges {
                if let Some(total) = total_size {
                    if total > 0 {
                        req = req.header(RANGE, format!("bytes=0-{}", total - 1));
                    }
                }
            }
            let send_fut = apply_extra_headers_for_url(req, extra, Some(&orig_url), Some(&url)).send();
            let res = tokio::select! {
                _ = control_rx.changed() => continue,
                r = send_fut => r,
            };

            let mut retry_after_ms: Option<u64> = None;
            match res {
                Ok(r) if r.status().is_success() => break r,
                Ok(r) => {
                    let st = r.status();
                    if st == StatusCode::FORBIDDEN && url.contains(".googlevideo.com/") {
                        return Err(
                            "YouTube rejected stream request (HTTP 403 — PO-token restriction)".to_string(),
                        );
                    }
                    retries += 1;
                    if retries > 4 || (!st.is_server_error() && st != StatusCode::TOO_MANY_REQUESTS) {
                        return Err(format!("Server returned HTTP {st}"));
                    }
                    retry_after_ms = r
                        .headers()
                        .get(RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .map(|secs| secs.clamp(1, 15) * 1000);
                }
                Err(e) => {
                    retries += 1;
                    if retries > 4 {
                        return Err(format!("Download error: {e}"));
                    }
                }
            }
            let backoff = Duration::from_millis(retry_after_ms.unwrap_or(400 * retries as u64));
            tokio::select! {
                _ = tokio::time::sleep(backoff) => {}
                _ = control_rx.changed() => {}
            }
        }
    };

    let raw_file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|e| format!("Failed to create file: {e}"))?;
    let mut writer = tokio::io::BufWriter::with_capacity(512 * 1024, raw_file);
    let mut stream = resp.bytes_stream();
    let mut downloaded = 0u64;
    let mut last_tick = Instant::now();
    let mut last_bytes = 0u64;
    let mut ema_bps = 0.0_f64;
    let mut peak_bps = 0.0_f64;

    loop {
        tokio::select! {
            _ = control_rx.changed() => {
                match *control_rx.borrow() {
                    ControlSignal::Cancel | ControlSignal::Pause => {
                        drop(writer);
                        let _ = fs::remove_file(&part_path);
                        let state = if *control_rx.borrow() == ControlSignal::Cancel {
                            DownloadState::Cancelled
                        } else {
                            DownloadState::Paused
                        };
                        on_progress(ProgressSnapshot {
                            state,
                            filename,
                            total_size,
                            downloaded_bytes: downloaded,
                            supports_ranges,
                            speed_bps: 0.0,
                            peak_bps,
                            chunk_progress: vec![(downloaded, total_size.unwrap_or(downloaded))],
                            elapsed_secs: started.elapsed().as_secs_f64(),
                            output_path: None,
                        });
                        return Err("Stopped".to_string());
                    }
                    ControlSignal::Run => {}
                }
            }
            item = stream.next() => {
                match item {
                    Some(Ok(bytes)) => {
                        writer
                            .write_all(&bytes)
                            .await
                            .map_err(|e| format!("Disk write error: {e}"))?;
                        downloaded += bytes.len() as u64;
                        let now = Instant::now();
                        let dt = now.duration_since(last_tick).as_secs_f64();
                        if dt >= 0.2 {
                            let inst_bps = ((downloaded - last_bytes) as f64) * 8.0 / dt;
                            ema_bps = if ema_bps == 0.0 { inst_bps } else { ema_bps * 0.65 + inst_bps * 0.35 };
                            if ema_bps > peak_bps { peak_bps = ema_bps; }
                            last_tick = now;
                            last_bytes = downloaded;

                            on_progress(ProgressSnapshot {
                                state: DownloadState::Downloading,
                                filename: filename.clone(),
                                total_size,
                                downloaded_bytes: downloaded,
                                supports_ranges,
                                speed_bps: ema_bps,
                                peak_bps,
                                chunk_progress: vec![(downloaded, total_size.unwrap_or(downloaded))],
                                elapsed_secs: started.elapsed().as_secs_f64(),
                                output_path: None,
                            });
                        }
                    }
                    Some(Err(e)) => {
                        drop(writer);
                        let _ = fs::remove_file(&part_path);
                        return Err(format!("Connection dropped: {e}"));
                    }
                    None => break,
                }
            }
        }
    }

    if let Some(expected) = total_size {
        if downloaded != expected {
            drop(writer);
            let _ = fs::remove_file(&part_path);
            return Err(format!(
                "Downloaded {downloaded} of {expected} bytes — stream interrupted"
            ));
        }
    }

    writer
        .flush()
        .await
        .map_err(|e| format!("Disk write error: {e}"))?;
    let file = writer.into_inner();
    file.sync_all()
        .await
        .map_err(|e| format!("Disk write error: {e}"))?;
    drop(file);

    let final_path = unique_final_path(&dest_dir, &filename);
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed to save file: {e}"))?;

    on_progress(ProgressSnapshot {
        state: DownloadState::Completed,
        filename,
        total_size: Some(downloaded),
        downloaded_bytes: downloaded,
        supports_ranges,
        speed_bps: 0.0,
        peak_bps,
        chunk_progress: vec![(downloaded, downloaded)],
        elapsed_secs: started.elapsed().as_secs_f64(),
        output_path: Some(final_path.clone()),
    });

    Ok(final_path)
}

fn parse_m3u8_attr(line: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let pos = line.find(&needle)?;
    let rest = &line[pos + needle.len()..];
    if let Some(quoted) = rest.strip_prefix('"') {
        let end = quoted.find('"')?;
        Some(quoted[..end].to_string())
    } else {
        let end = rest.find(',').unwrap_or(rest.len());
        Some(rest[..end].trim().to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HlsMediaKind {
    Video,
    AudioOnly,
    Unknown,
}

fn classify_hls_stream_inf(line: &str) -> HlsMediaKind {
    if parse_m3u8_attr(line, "RESOLUTION").is_some() {
        return HlsMediaKind::Video;
    }
    if let Some(codecs) = parse_m3u8_attr(line, "CODECS") {
        let low = codecs.to_ascii_lowercase();
        if low.contains("avc1")
            || low.contains("hev1")
            || low.contains("hvc1")
            || low.contains("vp09")
            || low.contains("av01")
        {
            return HlsMediaKind::Video;
        }
        if low.contains("mp4a") || low.contains("opus") || low.contains("mp3") {
            return HlsMediaKind::AudioOnly;
        }
    }
    HlsMediaKind::Unknown
}

#[cfg(test)]
fn pick_best_master_variant(base_url: &Url, playlist: &str) -> Option<(String, HlsMediaKind)> {
    pick_best_master_variant_with_audio(base_url, playlist)
        .map(|(url, kind, _)| (url, kind))
}

fn pick_hls_audio_group_uri(base_url: &Url, playlist: &str, group_id: &str) -> Option<String> {
    let mut best_priority = 0u8;
    let mut best_uri: Option<String> = None;

    for raw_line in playlist.lines() {
        let line = raw_line.trim();
        if !line.starts_with("#EXT-X-MEDIA:") {
            continue;
        }
        let media_type = parse_m3u8_attr(line, "TYPE").unwrap_or_default();
        if !media_type.eq_ignore_ascii_case("AUDIO") {
            continue;
        }
        let gid = parse_m3u8_attr(line, "GROUP-ID").unwrap_or_default();
        if gid != group_id {
            continue;
        }
        let Some(uri) = parse_m3u8_attr(line, "URI") else {
            continue;
        };
        let Ok(joined) = base_url.join(&uri) else {
            continue;
        };
        let is_default = parse_m3u8_attr(line, "DEFAULT")
            .map(|v| v.eq_ignore_ascii_case("YES"))
            .unwrap_or(false);
        let is_auto = parse_m3u8_attr(line, "AUTOSELECT")
            .map(|v| v.eq_ignore_ascii_case("YES"))
            .unwrap_or(false);
        let prio = if is_default { 3 } else if is_auto { 2 } else { 1 };
        if prio > best_priority {
            best_priority = prio;
            best_uri = Some(joined.to_string());
        }
    }

    best_uri
}

fn pick_best_master_variant_with_audio(
    base_url: &Url,
    playlist: &str,
) -> Option<(String, HlsMediaKind, Option<String>)> {
    let mut best_bw: u64 = 0;
    let mut best_url: Option<String> = None;
    let mut best_kind = HlsMediaKind::Unknown;
    let mut best_audio_group: Option<String> = None;
    let mut next_info: Option<(u64, HlsMediaKind, Option<String>)> = None;

    for raw_line in playlist.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXT-X-STREAM-INF:") {
            let bw = parse_m3u8_attr(line, "BANDWIDTH")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(1);
            let audio_group = parse_m3u8_attr(line, "AUDIO");
            next_info = Some((bw, classify_hls_stream_inf(line), audio_group));
        } else if !line.starts_with('#') {
            if let Some((bw, kind, audio_group)) = next_info.take() {
                if bw >= best_bw {
                    if let Ok(joined) = base_url.join(line) {
                        best_bw = bw;
                        best_url = Some(joined.to_string());
                        best_kind = kind;
                        best_audio_group = audio_group;
                    }
                }
            }
        }
    }
    let audio_url = best_audio_group
        .as_deref()
        .and_then(|gid| pick_hls_audio_group_uri(base_url, playlist, gid));
    best_url.map(|u| (u, best_kind, audio_url))
}

fn infer_hls_extension(
    variant_kind: HlsMediaKind,
    has_map: bool,
    segments: &[HlsSegment],
) -> &'static str {
    let mut saw_ts = false;
    let mut saw_mp3 = false;
    let mut saw_aac = false;
    for seg in segments.iter().take(6) {
        let clean = seg.url.split('#').next().unwrap_or(&seg.url).split('?').next().unwrap_or(&seg.url);
        let low = clean.to_ascii_lowercase();
        if low.ends_with(".ts") {
            saw_ts = true;
        } else if low.ends_with(".mp3") {
            saw_mp3 = true;
        } else if low.ends_with(".aac") {
            saw_aac = true;
        }
    }
    if has_map {
        match variant_kind {
            HlsMediaKind::AudioOnly => "m4a",
            HlsMediaKind::Video | HlsMediaKind::Unknown => "mp4",
        }
    } else if saw_ts || variant_kind == HlsMediaKind::Video {
        "ts"
    } else if saw_aac {
        "aac"
    } else if saw_mp3 || variant_kind == HlsMediaKind::AudioOnly {
        "mp3"
    } else {
        "ts"
    }
}

type HlsSegment = StreamSegment;

fn parse_extinf_duration(line: &str) -> Option<f64> {
    let rest = line.strip_prefix("#EXTINF:")?;
    let num_part = rest.split(',').next()?.trim();
    num_part.parse::<f64>().ok().filter(|d| d.is_finite() && *d >= 0.0)
}

fn parse_hls_byterange(spec: &str, prev_end: Option<u64>) -> Option<(u64, u64)> {
    let trimmed = spec.trim().trim_matches('"');
    let (len_str, off_opt) = match trimmed.split_once('@') {
        Some((l, o)) => (l.trim(), Some(o.trim().parse::<u64>().ok()?)),
        None => (trimmed, None),
    };
    let len = len_str.parse::<u64>().ok()?;
    if len == 0 {
        return None;
    }
    let start = match off_opt {
        Some(o) => o,
        None => prev_end.map(|e| e + 1).unwrap_or(0),
    };
    let end = start + len - 1;
    Some((start, end))
}

fn parse_hls_segments(base_url: &Url, playlist: &str) -> Result<(Vec<HlsSegment>, bool), String> {
    let mut segs = Vec::new();
    let mut has_map = false;
    let mut last_map_key: Option<(String, Option<(u64, u64)>)> = None;
    let mut next_byterange: Option<(u64, u64)> = None;
    let mut last_byterange_end: Option<u64> = None;
    let mut next_dur_secs = 0.0f64;

    for raw_line in playlist.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXT-X-KEY:") && !line.contains("METHOD=NONE") {
            return Err("HLS stream is encrypted (#EXT-X-KEY), downloading is not supported".to_string());
        }
        if line.starts_with("#EXTINF:") {
            if let Some(d) = parse_extinf_duration(line) {
                next_dur_secs = d;
            }
        } else if line.starts_with("#EXT-X-MAP:") {
            if let Some(uri) = parse_m3u8_attr(line, "URI") {
                if let Ok(joined) = base_url.join(&uri) {
                    let br = parse_m3u8_attr(line, "BYTERANGE")
                        .and_then(|r| parse_hls_byterange(&r, None));
                    let map_url = joined.to_string();
                    let map_key = (map_url.clone(), br);
                    if last_map_key.as_ref() != Some(&map_key) {
                        segs.push(HlsSegment {
                            url: map_url,
                            byte_range: br,
                            duration_secs: 0.0,
                            is_init: true,
                        });
                        last_map_key = Some(map_key);
                    }
                    has_map = true;
                }
            }
        } else if let Some(spec) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            next_byterange = parse_hls_byterange(spec, last_byterange_end);
        } else if !line.starts_with('#') {
            if let Ok(joined) = base_url.join(line) {
                let br = next_byterange.take();
                if let Some((_, end)) = br {
                    last_byterange_end = Some(end);
                }
                let dur = next_dur_secs;
                next_dur_secs = 0.0;
                segs.push(HlsSegment {
                    url: joined.to_string(),
                    byte_range: br,
                    duration_secs: dur,
                    is_init: false,
                });
            }
        }
    }

    if segs.is_empty() {
        return Err("No downloadable segments found in m3u8 playlist".to_string());
    }
    Ok((segs, has_map))
}

fn filter_hls_segments_for_trim(
    segs: Vec<HlsSegment>,
    trim: TrimRange,
) -> Result<(Vec<HlsSegment>, f64), String> {
    let mut cur_t = 0.0f64;
    let mut kept = Vec::new();
    let mut first_kept_t: Option<f64> = None;
    let mut media_kept_count = 0usize;

    for seg in segs {
        if seg.is_init {
            kept.push(seg);
            continue;
        }
        let dur = if seg.duration_secs > 0.0 {
            seg.duration_secs
        } else {
            4.0
        };
        let s_start = cur_t;
        let s_end = cur_t + dur;
        cur_t = s_end;

        if s_end <= trim.start_secs {
            continue;
        }
        if let Some(end_s) = trim.end_secs {
            if s_start >= end_s {
                continue;
            }
        }
        if first_kept_t.is_none() {
            first_kept_t = Some(s_start);
        }
        media_kept_count += 1;
        kept.push(seg);
    }

    if media_kept_count == 0 {
        return Err("Trim range exceeds HLS stream duration".to_string());
    }
    Ok((kept, first_kept_t.unwrap_or(0.0)))
}

#[allow(clippy::too_many_arguments)]
async fn fetch_hls_playlist<F>(
    client: &Client,
    orig_url: &str,
    url: Url,
    extra: &RequestHeaders,
    control_rx: &mut watch::Receiver<ControlSignal>,
    on_progress: &Arc<F>,
    filename: &str,
    started: Instant,
) -> Result<(Url, String), String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let target_str = url.to_string();
    let req_fut = async {
        let resp = apply_extra_headers_for_url(client.get(url), extra, Some(orig_url), Some(&target_str))
            .send()
            .await
            .map_err(|e| format!("Failed to fetch m3u8 playlist: {e}"))?
            .error_for_status()
            .map_err(|e| format!("m3u8 playlist error: {e}"))?;
        let final_url = resp.url().clone();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("Failed to read m3u8 playlist: {e}"))?;
        Ok((final_url, text))
    };
    tokio::select! {
        r = req_fut => r,
        _ = control_rx.changed() => {
            let st = if *control_rx.borrow() == ControlSignal::Cancel {
                DownloadState::Cancelled
            } else {
                DownloadState::Paused
            };
            on_progress(ProgressSnapshot {
                state: st,
                filename: filename.to_string(),
                total_size: None,
                downloaded_bytes: 0,
                supports_ranges: false,
                speed_bps: 0.0,
                peak_bps: 0.0,
                chunk_progress: vec![],
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: None,
            });
            Err("Stopped".to_string())
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_hls_download<F>(
    client: Client,
    orig_url: String,
    playlist_url: String,
    dest_dir: PathBuf,
    mut filename: String,
    has_custom_name: bool,
    threads: usize,
    extra: &RequestHeaders,
    trim: Option<TrimRange>,
    control_rx: &mut watch::Receiver<ControlSignal>,
    on_progress: Arc<F>,
    started: Instant,
) -> Result<(PathBuf, bool), String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let initial_url = Url::parse(&playlist_url)
        .map_err(|e| format!("Invalid playlist URL: {e}"))?;

    let (mut media_url, mut playlist_text) = fetch_hls_playlist(
        &client,
        &orig_url,
        initial_url,
        extra,
        control_rx,
        &on_progress,
        &filename,
        started,
    )
    .await?;

    let mut variant_kind = HlsMediaKind::Unknown;
    let mut separate_audio_url: Option<String> = None;
    if playlist_text.contains("#EXT-X-STREAM-INF:") {
        if let Some((variant_url, kind, audio_url)) =
            pick_best_master_variant_with_audio(&media_url, &playlist_text)
        {
            variant_kind = kind;
            separate_audio_url = audio_url;
            let v_url = Url::parse(&variant_url)
                .map_err(|e| format!("Invalid m3u8 variant URL: {e}"))?;
            let (resolved_url, text) = fetch_hls_playlist(
                &client,
                &orig_url,
                v_url,
                extra,
                control_rx,
                &on_progress,
                &filename,
                started,
            )
            .await?;
            media_url = resolved_url;
            playlist_text = text;
        }
    }

    let (segments, has_map) = parse_hls_segments(&media_url, &playlist_text)?;

    let mut audio_track: Option<Vec<StreamSegment>> = None;
    if has_map {
        if let Some(ref a_url_str) = separate_audio_url {
            if let Ok(a_url) = Url::parse(a_url_str) {
                if let Ok((resolved_a_url, a_text)) = fetch_hls_playlist(
                    &client,
                    &orig_url,
                    a_url,
                    extra,
                    control_rx,
                    &on_progress,
                    &filename,
                    started,
                )
                .await
                {
                    if let Ok((a_segs, a_has_map)) = parse_hls_segments(&resolved_a_url, &a_text) {
                        if a_has_map && !a_segs.is_empty() {
                            audio_track = Some(a_segs);
                        }
                    }
                }
            }
        }
    }

    if !has_custom_name && filename.to_ascii_lowercase().ends_with(".m3u8") {
        let stem = &filename[..filename.len() - 5];
        let ext = if audio_track.is_some() {
            "mp4"
        } else {
            infer_hls_extension(variant_kind, has_map, &segments)
        };
        filename = format!("{stem}.{ext}");
    }

    download_segment_tracks(
        client,
        orig_url,
        dest_dir,
        filename,
        threads,
        extra,
        trim,
        control_rx,
        on_progress,
        started,
        segments,
        audio_track,
        has_map,
        variant_kind,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_dash_download<F>(
    client: Client,
    orig_url: String,
    manifest_url_str: String,
    dest_dir: PathBuf,
    mut filename: String,
    has_custom_name: bool,
    threads: usize,
    extra: &RequestHeaders,
    trim: Option<TrimRange>,
    control_rx: &mut watch::Receiver<ControlSignal>,
    on_progress: Arc<F>,
    started: Instant,
) -> Result<(PathBuf, bool), String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let initial_url = Url::parse(&manifest_url_str)
        .map_err(|e| format!("Invalid DASH manifest URL: {e}"))?;

    let (resolved_url, mpd_text) = fetch_hls_playlist(
        &client,
        &orig_url,
        initial_url,
        extra,
        control_rx,
        &on_progress,
        &filename,
        started,
    )
    .await?;

    let plan = dash::parse_dash_mpd(&resolved_url, &mpd_text)?;
    let (primary_segs, audio_track, kind) = if !plan.video.is_empty() {
        let a_opt = if plan.audio.is_empty() { None } else { Some(plan.audio) };
        (plan.video, a_opt, HlsMediaKind::Video)
    } else {
        (plan.audio, None, HlsMediaKind::AudioOnly)
    };

    if !has_custom_name && filename.to_ascii_lowercase().ends_with(".mpd") {
        let stem = &filename[..filename.len() - 4];
        let ext = if kind == HlsMediaKind::AudioOnly { "m4a" } else { "mp4" };
        filename = format!("{stem}.{ext}");
    }

    download_segment_tracks(
        client,
        orig_url,
        dest_dir,
        filename,
        threads,
        extra,
        trim,
        control_rx,
        on_progress,
        started,
        primary_segs,
        audio_track,
        plan.has_init_segments,
        kind,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn download_segments_to_part(
    client: Client,
    orig_url: Arc<String>,
    segments: Arc<Vec<StreamSegment>>,
    part_path: PathBuf,
    concurrency: usize,
    extra: Arc<RequestHeaders>,
    control_rx: watch::Receiver<ControlSignal>,
    abort_tx: watch::Sender<bool>,
    abort_rx: watch::Receiver<bool>,
    downloaded_bytes: Arc<AtomicU64>,
    done_segs: Arc<AtomicU64>,
) -> Result<(), String> {
    let total_segs = segments.len();
    let writer = Arc::new(Mutex::new(BufWriter::with_capacity(
        2 * 1024 * 1024,
        File::create(&part_path).map_err(|e| format!("Failed to create file: {e}"))?,
    )));

    let max_reorder_window = concurrency.max(1) * 3;
    let next_claim = Arc::new(AtomicUsize::new(0));
    let completed: Arc<Mutex<Vec<Option<Vec<u8>>>>> =
        Arc::new(Mutex::new(vec![None; total_segs]));
    let next_write = Arc::new(AtomicUsize::new(0));
    let flush_notify = Arc::new(tokio::sync::Notify::new());
    let flush_lock = Arc::new(tokio::sync::Mutex::new(()));

    let worker_count = concurrency.max(1).min(total_segs.max(1));
    let mut handles = Vec::with_capacity(worker_count);

    for _ in 0..worker_count {
        let segs_c = Arc::clone(&segments);
        let claim_c = Arc::clone(&next_claim);
        let client_c = client.clone();
        let extra_c = Arc::clone(&extra);
        let orig_c = Arc::clone(&orig_url);
        let comp_c = Arc::clone(&completed);
        let next_c = Arc::clone(&next_write);
        let notify_c = Arc::clone(&flush_notify);
        let flush_c = Arc::clone(&flush_lock);
        let writer_c = Arc::clone(&writer);
        let dl_c = Arc::clone(&downloaded_bytes);
        let done_c = Arc::clone(&done_segs);
        let mut ctrl_c = control_rx.clone();
        let mut abort_c = abort_rx.clone();
        let abort_tx_c = abort_tx.clone();

        handles.push(tokio::spawn(async move {
            loop {
                if *ctrl_c.borrow() != ControlSignal::Run || *abort_c.borrow() {
                    return Ok(());
                }
                let idx = claim_c.fetch_add(1, Ordering::Relaxed);
                if idx >= total_segs {
                    return Ok(());
                }

                while idx.saturating_sub(next_c.load(Ordering::Acquire)) > max_reorder_window {
                    if *ctrl_c.borrow() != ControlSignal::Run || *abort_c.borrow() {
                        return Ok(());
                    }
                    tokio::select! {
                        _ = notify_c.notified() => {}
                        _ = ctrl_c.changed() => return Ok(()),
                        _ = abort_c.changed() => return Ok(()),
                    }
                }

                let seg = &segs_c[idx];
                let mut retries = 0u32;
                let bytes = loop {
                    if *ctrl_c.borrow() != ControlSignal::Run || *abort_c.borrow() {
                        return Ok(());
                    }
                    let mut req = apply_extra_headers_for_url(
                        client_c.get(&seg.url),
                        &extra_c,
                        Some(orig_c.as_str()),
                        Some(&seg.url),
                    );
                    if let Some((rs, re)) = seg.byte_range {
                        req = req.header(RANGE, format!("bytes={rs}-{re}"));
                    }
                    let res = tokio::select! {
                        r = req.send() => r,
                        _ = ctrl_c.changed() => return Ok(()),
                        _ = abort_c.changed() => return Ok(()),
                    };
                    match res {
                        Ok(r) if r.status().is_success() => {
                            let body_res = tokio::select! {
                                b = r.bytes() => b,
                                _ = ctrl_c.changed() => return Ok(()),
                                _ = abort_c.changed() => return Ok(()),
                            };
                            match body_res {
                                Ok(b) => break b.to_vec(),
                                Err(e) => {
                                    retries += 1;
                                    if retries > 6 {
                                        let _ = abort_tx_c.send(true);
                                        notify_c.notify_waiters();
                                        return Err(format!("Segment {idx}: read error ({e})"));
                                    }
                                }
                            }
                        }
                        Ok(r) => {
                            let st = r.status();
                            if matches!(
                                st,
                                StatusCode::UNAUTHORIZED
                                    | StatusCode::FORBIDDEN
                                    | StatusCode::NOT_FOUND
                                    | StatusCode::GONE
                                    | StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
                            ) {
                                let _ = abort_tx_c.send(true);
                                notify_c.notify_waiters();
                                return Err(format!("Segment {idx}: HTTP {st}"));
                            }
                            retries += 1;
                            if retries > 6 {
                                let _ = abort_tx_c.send(true);
                                notify_c.notify_waiters();
                                return Err(format!("Segment {idx}: HTTP {st}"));
                            }
                        }
                        Err(e) => {
                            retries += 1;
                            if retries > 6 {
                                let _ = abort_tx_c.send(true);
                                notify_c.notify_waiters();
                                return Err(format!("Segment {idx}: network error ({e})"));
                            }
                        }
                    }
                    if !sleep_with_signals(
                        Duration::from_millis(300 * retries as u64),
                        &mut ctrl_c,
                        &mut abort_c,
                    )
                    .await
                    {
                        return Ok(());
                    }
                };

                dl_c.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                done_c.fetch_add(1, Ordering::Relaxed);

                {
                    let mut g = comp_c.lock().unwrap();
                    g[idx] = Some(bytes);
                }

                let _flush_guard = flush_c.lock().await;
                let mut batch: Vec<Vec<u8>> = Vec::new();
                {
                    let mut g = comp_c.lock().unwrap();
                    let mut nw = next_c.load(Ordering::Relaxed);
                    while nw < total_segs {
                        if let Some(chunk) = g[nw].take() {
                            batch.push(chunk);
                            nw += 1;
                        } else {
                            break;
                        }
                    }
                    next_c.store(nw, Ordering::Release);
                }
                if !batch.is_empty() {
                    let w_ref = Arc::clone(&writer_c);
                    tokio::task::spawn_blocking(move || {
                        let mut w = w_ref.lock().unwrap();
                        for chunk in batch {
                            w.write_all(&chunk)?;
                        }
                        Ok::<(), std::io::Error>(())
                    })
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| format!("Failed to write segments to disk: {e}"))?;
                    notify_c.notify_waiters();
                }
            }
        }));
    }

    let mut first_err: Option<String> = None;
    for h in handles {
        match h.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e.to_string());
                }
            }
        }
    }

    if let Some(err) = first_err {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }
    if *control_rx.borrow() != ControlSignal::Run {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        return Err("Stopped".to_string());
    }

    {
        let mut w = writer.lock().unwrap();
        w.flush()
            .map_err(|e| format!("Disk flush error: {e}"))?;
        w.get_ref()
            .sync_all()
            .map_err(|e| format!("Disk flush error: {e}"))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn download_segment_tracks<F>(
    client: Client,
    orig_url: String,
    dest_dir: PathBuf,
    mut filename: String,
    threads: usize,
    extra: &RequestHeaders,
    trim: Option<TrimRange>,
    control_rx: &mut watch::Receiver<ControlSignal>,
    on_progress: Arc<F>,
    started: Instant,
    mut segments: Vec<StreamSegment>,
    mut audio_segments: Option<Vec<StreamSegment>>,
    has_map: bool,
    variant_kind: HlsMediaKind,
) -> Result<(PathBuf, bool), String>
where
    F: Fn(ProgressSnapshot) + Send + Sync + 'static,
{
    let mut kept_offset_secs = 0.0f64;
    let mut audio_kept_offset_secs = 0.0f64;
    if let Some(tr) = trim {
        let (filtered, offset) = filter_hls_segments_for_trim(segments, tr)?;
        segments = filtered;
        kept_offset_secs = offset;
        if let Some(a_segs) = audio_segments.take() {
            if let Ok((a_filtered, a_offset)) = filter_hls_segments_for_trim(a_segs, tr) {
                audio_kept_offset_secs = a_offset;
                audio_segments = Some(a_filtered);
            }
        }
        filename = append_trim_suffix(&filename, tr);
    }

    let (filename, part_path, _meta_path, _part_guard) =
        claim_unique_part_paths(&dest_dir, &filename);

    let total_segs = segments.len() + audio_segments.as_ref().map(|a| a.len()).unwrap_or(0);
    let concurrency = threads.clamp(1, 16);
    let downloaded_bytes = Arc::new(AtomicU64::new(0));
    let done_segs = Arc::new(AtomicU64::new(0));
    let stop_mon = Arc::new(AtomicBool::new(false));
    let (abort_tx, abort_rx) = watch::channel(false);

    let mon_stop = Arc::clone(&stop_mon);
    let mon_dl = Arc::clone(&downloaded_bytes);
    let mon_done = Arc::clone(&done_segs);
    let mon_prog = Arc::clone(&on_progress);
    let mon_name = filename.clone();

    let mon_handle = tokio::spawn(async move {
        let mut last_bytes = 0u64;
        let mut last_tick = Instant::now();
        let mut ema_bps = 0.0_f64;
        let mut peak_bps = 0.0_f64;

        while !mon_stop.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if mon_stop.load(Ordering::Relaxed) {
                break;
            }
            let now = Instant::now();
            let dt = now.duration_since(last_tick).as_secs_f64().max(0.05);
            let cur = mon_dl.load(Ordering::Relaxed);
            let delta = cur.saturating_sub(last_bytes);
            let inst_bps = (delta as f64) * 8.0 / dt;
            ema_bps = if ema_bps == 0.0 { inst_bps } else { ema_bps * 0.65 + inst_bps * 0.35 };
            if ema_bps > peak_bps { peak_bps = ema_bps; }
            last_bytes = cur;
            last_tick = now;

            let segs_done = mon_done.load(Ordering::Relaxed);
            let est_total = if segs_done > 0 {
                Some((cur as f64 * (total_segs as f64 / segs_done as f64)) as u64)
            } else {
                None
            };

            mon_prog(ProgressSnapshot {
                state: DownloadState::Downloading,
                filename: mon_name.clone(),
                total_size: est_total,
                downloaded_bytes: cur,
                supports_ranges: false,
                speed_bps: ema_bps,
                peak_bps,
                chunk_progress: vec![(segs_done, total_segs as u64)],
                elapsed_secs: started.elapsed().as_secs_f64(),
                output_path: None,
            });
        }
        peak_bps
    });

    let extra_arc = Arc::new(extra.clone());
    let orig_url_arc = Arc::new(orig_url);

    let dl_result: Result<Option<PathBuf>, String> = if let Some(a_segs) = audio_segments {
        let v_part = part_path.with_extension("vpart");
        let a_part = part_path.with_extension("apart");
        let half_threads = (concurrency / 2).max(1);
        let v_fut = download_segments_to_part(
            client.clone(),
            Arc::clone(&orig_url_arc),
            Arc::new(segments),
            v_part.clone(),
            half_threads,
            Arc::clone(&extra_arc),
            control_rx.clone(),
            abort_tx.clone(),
            abort_rx.clone(),
            Arc::clone(&downloaded_bytes),
            Arc::clone(&done_segs),
        );
        let a_fut = download_segments_to_part(
            client,
            orig_url_arc,
            Arc::new(a_segs),
            a_part.clone(),
            half_threads,
            extra_arc,
            control_rx.clone(),
            abort_tx,
            abort_rx,
            Arc::clone(&downloaded_bytes),
            done_segs,
        );
        match tokio::try_join!(v_fut, a_fut) {
            Ok(((), ())) => Ok(Some(a_part)),
            Err(e) => {
                let _ = fs::remove_file(&v_part);
                let _ = fs::remove_file(&a_part);
                Err(e)
            }
        }
    } else {
        download_segments_to_part(
            client,
            orig_url_arc,
            Arc::new(segments),
            part_path.clone(),
            concurrency,
            extra_arc,
            control_rx.clone(),
            abort_tx,
            abort_rx,
            Arc::clone(&downloaded_bytes),
            done_segs,
        )
        .await
        .map(|()| None)
    };

    stop_mon.store(true, Ordering::Relaxed);
    let peak_bps = mon_handle.await.unwrap_or(0.0);

    let ctrl_now = *control_rx.borrow();
    if ctrl_now != ControlSignal::Run {
        let _ = fs::remove_file(&part_path);
        let _ = fs::remove_file(part_path.with_extension("vpart"));
        let _ = fs::remove_file(part_path.with_extension("apart"));
        let dl = downloaded_bytes.load(Ordering::Relaxed);
        let st = if ctrl_now == ControlSignal::Cancel {
            DownloadState::Cancelled
        } else {
            DownloadState::Paused
        };
        on_progress(ProgressSnapshot {
            state: st,
            filename,
            total_size: None,
            downloaded_bytes: dl,
            supports_ranges: false,
            speed_bps: 0.0,
            peak_bps,
            chunk_progress: vec![],
            elapsed_secs: started.elapsed().as_secs_f64(),
            output_path: None,
        });
        return Err("Stopped".to_string());
    }

    let dual_audio_part = dl_result?;
    let mut total_dl = downloaded_bytes.load(Ordering::Relaxed);
    let mut did_remux = trim.is_some();

    if let Some(a_part) = dual_audio_part {
        let v_part = part_path.with_extension("vpart");
        let p_out = part_path.clone();
        let v_p = v_part.clone();
        let a_p = a_part.clone();
        let trim_bounds = trim.map(|t| (t.start_secs, t.end_secs));
        let mux_len = tokio::task::spawn_blocking(move || -> Result<u64, String> {
            let out_file = File::create(&p_out).map_err(|e| format!("Failed to create MP4: {e}"))?;
            let mut writer = BufWriter::with_capacity(4 * 1024 * 1024, out_file);
            mp4_remux::mux_fmp4_files_trimmed_to_writer(
                &v_p,
                &a_p,
                trim_bounds,
                kept_offset_secs,
                audio_kept_offset_secs,
                &mut writer,
            )
            .ok_or_else(|| "Failed to mux video and audio streams".to_string())
        })
        .await
        .map_err(|e| format!("Mux task error: {e}"))?;
        let _ = fs::remove_file(&v_part);
        let _ = fs::remove_file(&a_part);
        match mux_len {
            Ok(len) => {
                total_dl = len;
                did_remux = true;
            }
            Err(e) => {
                let _ = fs::remove_file(&part_path);
                return Err(e);
            }
        }
    } else {
        let is_audio_m4a = filename.to_ascii_lowercase().ends_with(".m4a")
            || variant_kind == HlsMediaKind::AudioOnly;
        if has_map && (is_audio_m4a || trim.is_some()) {
            let p_remux = part_path.clone();
            if let Ok(Some(remux_len)) = tokio::task::spawn_blocking(move || {
                if let Some(tr) = trim {
                    let rel_s = (tr.start_secs - kept_offset_secs).max(0.0);
                    let rel_e = tr
                        .end_secs
                        .map(|e| (e - kept_offset_secs).max(rel_s + 0.05));
                    mp4_remux::remux_fmp4_file_in_place(&p_remux, Some((rel_s, rel_e)))
                        .or_else(|| mp4_remux::remux_fmp4_file_in_place(&p_remux, None))
                } else {
                    mp4_remux::remux_fmp4_file_in_place(&p_remux, None)
                }
            })
            .await
            {
                total_dl = remux_len;
                did_remux = true;
            }
        }
    }

    let final_path = unique_final_path(&dest_dir, &filename);
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed to save file: {e}"))?;

    on_progress(ProgressSnapshot {
        state: DownloadState::Completed,
        filename,
        total_size: Some(total_dl),
        downloaded_bytes: total_dl,
        supports_ranges: false,
        speed_bps: 0.0,
        peak_bps,
        chunk_progress: vec![(total_dl, total_dl)],
        elapsed_secs: started.elapsed().as_secs_f64(),
        output_path: Some(final_path.clone()),
    });

    Ok((final_path, did_remux))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn sanitize_and_filename_parsing() {
        assert_eq!(sanitize_filename("  game:part<1>?.zip "), "game_part_1__.zip");
        assert_eq!(
            parse_content_disposition_filename("attachment; filename=\"My%20Game.iso\""),
            Some("My Game.iso".to_string())
        );
        assert_eq!(
            parse_content_disposition_filename("attachment; filename*=UTF-8''%D0%98%D0%B3%D1%80%D0%B0.zip"),
            Some("Игра.zip".to_string())
        );
        assert_eq!(
            filename_from_url("https://example.com/files/setup_v1.exe?token=123#top"),
            "setup_v1.exe"
        );
        assert_eq!(
            parse_content_disposition_filename("attachment; filename='single_quoted.zip'"),
            Some("single_quoted.zip".to_string())
        );
        let mut hmap = reqwest::header::HeaderMap::new();
        hmap.insert(
            CONTENT_DISPOSITION,
            HeaderValue::from_bytes("attachment; filename=\"Привет.mp3\"".as_bytes()).unwrap(),
        );
        assert_eq!(
            content_disposition_from_headers(&hmap),
            Some("Привет.mp3".to_string())
        );
        assert_eq!(
            filename_from_url(
                "https://cdn.example.com/abc123?response-content-disposition=attachment%3B%20filename%3D%22RealMod.zip%22"
            ),
            "RealMod.zip"
        );
        assert_eq!(
            filename_from_url("https://example.com/download?filename=archive.7z"),
            "archive.7z"
        );
    }

    #[test]
    fn chunks_cover_exact_range() {
        let size = 10 * 1024 * 1024 + 123;
        let chunks = build_chunks(size, 64);
        assert_eq!(chunks[0].start, 0);
        assert_eq!(chunks.last().unwrap().end, size - 1);
        let sum: u64 = chunks.iter().map(|c| c.total_len()).sum();
        assert_eq!(sum, size);
    }

    async fn spawn_test_server(
        payload: Arc<Vec<u8>>,
        support_range: bool,
        throttle_first_get: bool,
        slow_range_start_zero: bool,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let req_counter = Arc::new(AtomicUsize::new(0));

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let data = Arc::clone(&payload);
                let cnt = Arc::clone(&req_counter);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let is_head = first_line.starts_with("HEAD ");

                    let range_hdr = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                        .and_then(|l| l.split_once(':'))
                        .map(|(_, v)| v.trim().to_string());

                    if !is_head && throttle_first_get {
                        let c = cnt.fetch_add(1, Ordering::SeqCst);
                        // Return 429 on 2nd and 3rd GET requests to exercise retry recovery
                        if c == 1 || c == 2 {
                            let hdr = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            return;
                        }
                    }

                    if support_range {
                        if let Some(r) = range_hdr.and_then(|v| v.strip_prefix("bytes=").map(str::to_string)) {
                            let (s_str, e_str) = r.split_once('-').unwrap_or(("0", ""));
                            let start: usize = s_str.parse().unwrap_or(0);
                            let end: usize = if e_str.is_empty() {
                                data.len() - 1
                            } else {
                                e_str.parse::<usize>().unwrap_or(data.len() - 1).min(data.len() - 1)
                            };
                            let slice = &data[start..=end];
                            let hdr = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nContent-Disposition: attachment; filename=\"test_archive.bin\"\r\nConnection: close\r\n\r\n",
                                slice.len(),
                                start,
                                end,
                                data.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            if !is_head {
                                if slow_range_start_zero && start == 0 && slice.len() > 1 {
                                    // Drip feed chunk 0 slowly so other workers steal its tail
                                    for chunk in slice.chunks(64 * 1024) {
                                        if sock.write_all(chunk).await.is_err() {
                                            break;
                                        }
                                        tokio::time::sleep(Duration::from_millis(12)).await;
                                    }
                                } else {
                                    let _ = sock.write_all(slice).await;
                                }
                            }
                            return;
                        }
                    }

                    let accept_ranges = if support_range { "bytes" } else { "none" };
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: {}\r\nContent-Disposition: attachment; filename=\"test_archive.bin\"\r\nConnection: close\r\n\r\n",
                        data.len(),
                        accept_ranges
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    if !is_head {
                        let _ = sock.write_all(&data).await;
                    }
                });
            }
        });

        format!("http://{addr}/test_archive.bin")
    }

    #[tokio::test]
    async fn multistream_download_matches_bytes() {
        let size = 3 * 1024 * 1024 + 777;
        let payload: Vec<u8> = (0..size).map(|i| ((i * 31 + 7) % 251) as u8).collect();
        let payload = Arc::new(payload);
        let url = spawn_test_server(Arc::clone(&payload), true, false, false).await;

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_multi");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let out_path = run_download(
            DownloadConfig {
                url,
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 6,
                custom_filename: None,
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .expect("multistream download should succeed");

        let downloaded = fs::read(&out_path).unwrap();
        assert_eq!(downloaded, *payload);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn work_stealing_and_429_recovery_match_bytes() {
        let size = 6 * 1024 * 1024 + 321;
        let payload: Vec<u8> = (0..size).map(|i| ((i * 37 + 5) % 251) as u8).collect();
        let payload = Arc::new(payload);
        let url = spawn_test_server(Arc::clone(&payload), true, true, true).await;

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_steal");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let out_path = run_download(
            DownloadConfig {
                url,
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 4,
                custom_filename: None,
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .expect("work-stealing + 429 recovery should succeed");

        let downloaded = fs::read(&out_path).unwrap();
        assert_eq!(downloaded.len(), payload.len());
        assert_eq!(downloaded, *payload);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn singlestream_fallback_matches_bytes() {
        let size = 2 * 1024 * 1024 + 55;
        let payload: Vec<u8> = (0..size).map(|i| ((i * 17 + 3) % 241) as u8).collect();
        let payload = Arc::new(payload);
        let url = spawn_test_server(Arc::clone(&payload), false, false, false).await;

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_single");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let out_path = run_download(
            DownloadConfig {
                url,
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 8,
                custom_filename: None,
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .expect("singlestream download should succeed");

        let downloaded = fs::read(&out_path).unwrap();
        assert_eq!(downloaded, *payload);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn pause_and_resume_preserves_bytes() {
        let size = 4 * 1024 * 1024 + 999;
        let payload: Vec<u8> = (0..size).map(|i| ((i * 29 + 11) % 251) as u8).collect();
        let payload = Arc::new(payload);
        let url = spawn_test_server(Arc::clone(&payload), true, false, false).await;

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_resume");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (tx, rx) = watch::channel(ControlSignal::Run);
        let tx_pause = tx.clone();
        let paused_once = Arc::new(AtomicBool::new(false));
        let paused_flag = Arc::clone(&paused_once);

        let first_res = run_download(
            DownloadConfig {
                url: url.clone(),
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 4,
                custom_filename: None,
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            move |snap| {
                if snap.downloaded_bytes > 512 * 1024 && !paused_flag.swap(true, Ordering::SeqCst) {
                    let _ = tx_pause.send(ControlSignal::Pause);
                }
            },
        )
        .await;

        let final_path = match first_res {
            Err(e) if e == "PAUSED" => {
                assert!(temp_dir.join("test_archive.bin.part.warp").exists());
                let (_tx2, rx2) = watch::channel(ControlSignal::Run);
                run_download(
                    DownloadConfig {
                        url,
                        secondary_url: None,
                        dest_dir: temp_dir.clone(),
                        threads: 4,
                        custom_filename: None,
                        extra_headers: RequestHeaders::default(),
                trim: None,
                        auto_sort: false,
                        subfolder: None,
                metadata: None,
                    },
                    rx2,
                    |_| {},
                )
                .await
                .expect("resume download should succeed")
            }
            Ok(p) => p,
            Err(e) => panic!("unexpected error: {e}"),
        };

        let downloaded = fs::read(&final_path).unwrap();
        assert_eq!(downloaded, *payload);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn hls_m3u8_concurrent_download_matches_bytes() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let init_seg: Vec<u8> = b"INIT_HDR_".to_vec();
        let seg1: Vec<u8> = vec![11u8; 40000];
        let seg2: Vec<u8> = vec![22u8; 50000];
        let seg3: Vec<u8> = vec![33u8; 30000];

        let mut expected = Vec::new();
        expected.extend_from_slice(&init_seg);
        expected.extend_from_slice(&seg1);
        expected.extend_from_slice(&seg2);
        expected.extend_from_slice(&seg3);

        let init_arc = Arc::new(init_seg);
        let s1_arc = Arc::new(seg1);
        let s2_arc = Arc::new(seg2);
        let s3_arc = Arc::new(seg3);

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let i_d = Arc::clone(&init_arc);
                let s1_d = Arc::clone(&s1_arc);
                let s2_d = Arc::clone(&s2_arc);
                let s3_d = Arc::clone(&s3_arc);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let is_head = first.starts_with("HEAD ");
                    let has_range = req.lines().any(|l| l.to_ascii_lowercase().starts_with("range:"));
                    let path = first.split_whitespace().nth(1).unwrap_or("/");

                    if path == "/track.m3u8" && (is_head || has_range) {
                        let err_hdr = "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(err_hdr.as_bytes()).await;
                        return;
                    }

                    let (ctype, body): (&str, Vec<u8>) = match path {
                        "/track.m3u8" => (
                            "application/vnd.apple.mpegurl",
                            "#EXTM3U\n#EXT-X-MAP:URI=\"/init.mp4\"\n#EXTINF:5.0,\n/seg1.m4s\n#EXTINF:5.0,\n/seg2.m4s\n#EXTINF:5.0,\n/seg3.m4s\n#EXT-X-ENDLIST\n"
                                .as_bytes()
                                .to_vec(),
                        ),
                        "/init.mp4" => ("audio/mp4", (*i_d).clone()),
                        "/seg1.m4s" => ("audio/mp4", (*s1_d).clone()),
                        "/seg2.m4s" => ("audio/mp4", (*s2_d).clone()),
                        "/seg3.m4s" => ("audio/mp4", (*s3_d).clone()),
                        _ => ("text/plain", Vec::new()),
                    };

                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    if !is_head {
                        let _ = sock.write_all(&body).await;
                    }
                });
            }
        });

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_hls");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let out_path = run_download(
            DownloadConfig {
                url: format!("http://{addr}/track.m3u8"),
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 4,
                custom_filename: Some("Artist - Track.m4a".to_string()),
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .expect("HLS download should succeed");

        let downloaded = fs::read(&out_path).unwrap();
        assert_eq!(downloaded, expected);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn small_range_capable_file_sends_range_header() {
        let payload = Arc::new(vec![42u8; 320 * 1024]); // < MIN_MULTISTREAM_SIZE
        let payload_c = Arc::clone(&payload);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let data = Arc::clone(&payload_c);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    if first.starts_with("HEAD ") {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            data.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        return;
                    }
                    let has_range = req.lines().any(|l| l.to_ascii_lowercase().starts_with("range:"));
                    if !has_range {
                        let hdr = "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        return;
                    }
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len() - 1,
                        data.len(),
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&data).await;
                });
            }
        });

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_small_range");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let out_path = run_download(
            DownloadConfig {
                url: format!("http://{addr}/small_audio.m4a"),
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 8,
                custom_filename: Some("small_audio.m4a".to_string()),
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .expect("small Range-capable file should send Range and succeed");

        assert_eq!(fs::read(&out_path).unwrap(), *payload);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn edge_cases_zero_chunks_case_insensitive_cd_and_hls_byterange() {
        assert!(build_chunks(0, 16).is_empty());

        assert_eq!(
            parse_content_disposition_filename("attachment; Filename = \"Test_File.zip\""),
            Some("Test_File.zip".to_string())
        );
        assert_eq!(
            parse_content_disposition_filename("inline; fileName*=utf-8''%D0%A2%D0%B5%D1%81%D1%82.mp3"),
            Some("Тест.mp3".to_string())
        );

        let base = Url::parse("https://cdn.example.com/live/list.m3u8").unwrap();
        let playlist = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"100@0\"\n#EXT-X-BYTERANGE:200@100\nseg.m4s\n#EXT-X-BYTERANGE:150\nseg.m4s\n";
        let (segs, has_map) = parse_hls_segments(&base, playlist).unwrap();
        assert!(has_map);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].byte_range, Some((0, 99)));
        assert_eq!(segs[1].byte_range, Some((100, 299)));
        assert_eq!(segs[2].byte_range, Some((300, 449)));

        // Non-ASCII headers must not poison reqwest builder
        let client = build_http_client_with_ua(Some("Bad\nUA")).unwrap();
        let req = apply_extra_headers(
            client.get("https://example.com/"),
            &RequestHeaders {
                referer: Some("https://example.com/\r\nbad".to_string()),
                cookie: Some("k=привіт".to_string()),
                user_agent: None,
            },
        )
        .build();
        assert!(req.is_ok());
    }

    #[tokio::test]
    async fn hls_cancel_emits_cancelled_state() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let path = first.split_whitespace().nth(1).unwrap_or("/");
                    if path == "/slow.m3u8" {
                        let body = "#EXTM3U\n#EXTINF:5.0,\n/seg1.mp3\n#EXTINF:5.0,\n/seg2.mp3\n#EXT-X-ENDLIST\n";
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(body.as_bytes()).await;
                    } else {
                        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 4096\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                });
            }
        });

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_hls_cancel");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (tx, rx) = watch::channel(ControlSignal::Run);
        let saw_cancelled = Arc::new(AtomicBool::new(false));
        let saw_failed = Arc::new(AtomicBool::new(false));
        let sc = Arc::clone(&saw_cancelled);
        let sf = Arc::clone(&saw_failed);

        let tx_c = tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            let _ = tx_c.send(ControlSignal::Cancel);
        });

        let t0 = Instant::now();
        let res = run_download(
            DownloadConfig {
                url: format!("http://{addr}/slow.m3u8"),
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 2,
                custom_filename: Some("cancelled_track.mp3".to_string()),
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            move |snap| {
                if matches!(snap.state, DownloadState::Cancelled) {
                    sc.store(true, Ordering::SeqCst);
                }
                if matches!(snap.state, DownloadState::Failed(_)) {
                    sf.store(true, Ordering::SeqCst);
                }
            },
        )
        .await;

        assert!(res.is_err());
        assert!(t0.elapsed() < Duration::from_secs(2), "HLS cancel should abort promptly");
        assert!(saw_cancelled.load(Ordering::SeqCst));
        assert!(!saw_failed.load(Ordering::SeqCst));
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn concurrent_same_filename_downloads_do_not_collide() {
        let size = 128 * 1024;
        let payload_a: Vec<u8> = vec![b'A'; size];
        let payload_b: Vec<u8> = vec![b'B'; size];
        let pa = Arc::new(payload_a.clone());
        let pb = Arc::new(payload_b.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let da = Arc::clone(&pa);
                let db = Arc::clone(&pb);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let is_head = first.starts_with("HEAD ");
                    let path = first.split_whitespace().nth(1).unwrap_or("/");
                    let data = if path.starts_with("/a") { &da } else { &db };
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: none\r\nContent-Disposition: attachment; filename=\"same.bin\"\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    if !is_head {
                        for chunk in data.chunks(16 * 1024) {
                            if sock.write_all(chunk).await.is_err() {
                                break;
                            }
                            tokio::time::sleep(Duration::from_millis(8)).await;
                        }
                    }
                });
            }
        });

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_collide");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx1, rx1) = watch::channel(ControlSignal::Run);
        let (_tx2, rx2) = watch::channel(ControlSignal::Run);
        let (res1, res2) = tokio::join!(
            run_download(
                DownloadConfig {
                    url: format!("http://{addr}/a/same.bin"),
                    secondary_url: None,
                    dest_dir: temp_dir.clone(),
                    threads: 2,
                    custom_filename: Some("same.bin".to_string()),
                    extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
                },
                rx1,
                |_| {},
            ),
            run_download(
                DownloadConfig {
                    url: format!("http://{addr}/b/same.bin"),
                    secondary_url: None,
                    dest_dir: temp_dir.clone(),
                    threads: 2,
                    custom_filename: Some("same.bin".to_string()),
                    extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
                },
                rx2,
                |_| {},
            ),
        );

        let p1 = res1.unwrap();
        let p2 = res2.unwrap();
        assert_ne!(p1, p2);
        assert_eq!(fs::read(&p1).unwrap(), payload_a);
        assert_eq!(fs::read(&p2).unwrap(), payload_b);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn multistream_aborts_promptly_when_one_worker_fails() {
        let size = 4 * 1024 * 1024;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    if first.starts_with("HEAD ") {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        return;
                    }
                    let range_hdr = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                        .unwrap_or("");
                    if range_hdr.contains("bytes=0-") {
                        // Simulate a worker hanging / drip-feeding slowly
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-1048575/{size}\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        tokio::time::sleep(Duration::from_secs(10)).await;
                    } else {
                        // Simulate server ignoring Range on another chunk (fatal error)
                        let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(hdr.as_bytes()).await;
                    }
                });
            }
        });

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_fast_abort");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let t0 = Instant::now();
        let res = run_download(
            DownloadConfig {
                url: format!("http://{addr}/fail_fast.bin"),
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 4,
                custom_filename: None,
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await;

        assert!(res.is_err());
        assert!(t0.elapsed() < Duration::from_secs(3), "Should abort without waiting 10s for slow workers");
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    #[ignore]
    async fn bench_local_128mib_throughput() {
        let size = 128 * 1024 * 1024;
        let payload: Vec<u8> = (0..size).map(|i| ((i * 17 + 3) & 0xFF) as u8).collect();
        let payload = Arc::new(payload);
        let url = spawn_test_server(Arc::clone(&payload), true, false, false).await;

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_bench");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let t0 = Instant::now();
        let out_path = run_download(
            DownloadConfig {
                url,
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 32,
                custom_filename: Some("bench_128m.bin".to_string()),
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .expect("128 MiB benchmark download should succeed");
        let elapsed = t0.elapsed();
        let mb_per_sec = (size as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64();
        let gbps = (size as f64 * 8.0 / 1_000_000_000.0) / elapsed.as_secs_f64();
        println!(
            "BENCH 128 MiB (32 threads, HTTP+disk): {:.3} s | {:.1} MiB/s ({:.2} Gbps)",
            elapsed.as_secs_f64(),
            mb_per_sec,
            gbps
        );
        assert_eq!(fs::metadata(&out_path).unwrap().len(), size as u64);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn sanitize_handles_reserved_win32_and_long_names() {
        assert_eq!(sanitize_filename("CON.mp4"), "_CON.mp4");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("Com3.zip"), "_Com3.zip");

        let long = format!("{}.mp4", "a".repeat(220));
        let sanitized = sanitize_filename(&long);
        assert!(sanitized.chars().count() <= 160);
        assert!(sanitized.ends_with(".mp4"));
    }

    #[test]
    fn cookie_host_scope_prevents_cross_origin_leaks() {
        assert!(same_host_for_cookie(
            "https://github.com/org/repo/releases/download/v1/app.zip",
            "https://release.github.com/app.zip"
        ));
        assert!(!same_host_for_cookie(
            "https://github.com/org/repo/releases/download/v1/app.zip",
            "https://objects.githubusercontent.com/bucket/app.zip"
        ));
    }

    #[test]
    fn hls_variant_and_map_dedup_work_for_video_and_audio() {
        let base = Url::parse("https://cdn.example.com/live/master.m3u8").unwrap();
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=1280x720,CODECS=\"avc1.4d401f,mp4a.40.2\"\n720p/media.m3u8\n";
        let (picked, kind) = pick_best_master_variant(&base, master).unwrap();
        assert_eq!(picked, "https://cdn.example.com/live/720p/media.m3u8");
        assert_eq!(kind, HlsMediaKind::Video);

        let media = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4.0,\nseg1.m4s\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4.0,\nseg2.m4s\n";
        let (segs, has_map) = parse_hls_segments(&base, media).unwrap();
        assert!(has_map);
        assert_eq!(segs.len(), 3);
        assert_eq!(infer_hls_extension(kind, has_map, &segs), "mp4");
        assert_eq!(
            infer_hls_extension(HlsMediaKind::AudioOnly, true, &segs),
            "m4a"
        );
    }

    #[test]
    fn cookie_host_scope_blocks_https_downgrade_and_self_bridge_url() {
        assert!(same_host_for_cookie(
            "https://example.com/a",
            "https://cdn.example.com/b"
        ));
        assert!(!same_host_for_cookie(
            "https://example.com/a",
            "http://example.com/b"
        ));
        assert!(!same_host_for_cookie(
            "https://example.com/a",
            "https://evil.com/b"
        ));
        assert!(is_allowed_download_url("https://example.com/file.zip"));
        assert!(is_allowed_download_url("http://127.0.0.1:8080/test.bin"));
        assert!(!is_allowed_download_url("http://127.0.0.1:48921/status"));
        assert!(!is_allowed_download_url("http://localhost:48921/stream?id=1"));
        assert!(!is_allowed_download_url("file:///C:/Windows/win.ini"));
    }

    #[tokio::test]
    async fn probe_infers_extension_and_drops_cross_host_cookie_on_redirect() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    if first.starts_with("HEAD ") {
                        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/zip; charset=binary\r\nContent-Length: 4096\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(hdr.as_bytes()).await;
                    }
                });
            }
        });

        let client = build_http_client_with_ua(None).unwrap();
        let res = probe_url(&client, &format!("http://{addr}/download?id=42"))
            .await
            .unwrap();
        assert_eq!(res.filename, "download.zip");
        assert_eq!(res.total_size, Some(4096));
        assert!(res.supports_ranges);
    }

    #[test]
    fn adaptive_threads_scales_by_size_and_host() {
        assert_eq!(
            adaptive_threads_for_size(64, Some(2 * 1024 * 1024), "https://cdn.example.com/a.zip"),
            4
        );
        assert_eq!(
            adaptive_threads_for_size(64, Some(15 * 1024 * 1024), "https://cdn.example.com/b.zip"),
            8
        );
        assert_eq!(
            adaptive_threads_for_size(64, Some(50 * 1024 * 1024), "https://cdn.example.com/c.zip"),
            16
        );
        assert_eq!(
            adaptive_threads_for_size(64, Some(500 * 1024 * 1024), "https://cdn.example.com/d.iso"),
            64
        );
        assert_eq!(
            adaptive_threads_for_size(32, Some(500 * 1024 * 1024), "https://rr2---sn.googlevideo.com/videoplayback"),
            8
        );
        assert_eq!(
            adaptive_threads_for_size(32, Some(500 * 1024 * 1024), "https://v16-webapp-prime.tiktok.com/video/tos/"),
            4
        );
        assert_eq!(
            adaptive_threads_for_size(32, Some(500 * 1024 * 1024), "https://v16m.tiktokcdn.com/video/tos/"),
            4
        );
    }

    #[tokio::test]
    async fn hls_trim_filters_segments_before_download() {
        let base = Url::parse("https://cdn.example.com/vod/list.m3u8").unwrap();
        let playlist = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:5.0,\nseg0.m4s\n#EXTINF:5.0,\nseg1.m4s\n#EXTINF:5.0,\nseg2.m4s\n#EXTINF:5.0,\nseg3.m4s\n";
        let (segs, _) = parse_hls_segments(&base, playlist).unwrap();
        let (kept, first_t) = filter_hls_segments_for_trim(
            segs,
            TrimRange {
                start_secs: 6.0,
                end_secs: Some(14.0),
            },
        )
        .unwrap();
        assert_eq!(first_t, 5.0);
        assert_eq!(kept.len(), 3); // init.mp4 + seg1 (5..10) + seg2 (10..15)
        assert!(kept[0].is_init);
        assert!(kept[1].url.ends_with("seg1.m4s"));
        assert!(kept[2].url.ends_with("seg2.m4s"));
    }

    #[tokio::test]
    async fn run_download_with_trim_trims_wav_and_suffixes_filename() {
        let mut wav = Vec::with_capacity(44 + 4000);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + 4000u32).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1000u32.to_le_bytes());
        wav.extend_from_slice(&1000u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&4000u32.to_le_bytes());
        for s in 0u8..4 {
            wav.extend(std::iter::repeat_n(s + 20, 1000));
        }
        let wav_arc = Arc::new(wav);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let w_srv = Arc::clone(&wav_arc);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let w = Arc::clone(&w_srv);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        w.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    if !first.starts_with("HEAD ") {
                        let _ = sock.write_all(&w).await;
                    }
                });
            }
        });

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_wav_trim");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let out = run_download(
            DownloadConfig {
                url: format!("http://{addr}/kick.wav"),
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 2,
                custom_filename: Some("kick.wav".to_string()),
                extra_headers: RequestHeaders::default(),
                trim: Some(TrimRange {
                    start_secs: 1.0,
                    end_secs: Some(3.0),
                }),
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .expect("trimmed download succeeds");

        assert!(out.file_name().unwrap().to_string_lossy().contains("[1s-3s]"));
        assert!((probe_media_duration(&out).unwrap() - 2.0).abs() < 0.01);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn content_range_start_is_case_insensitive() {
        assert_eq!(parse_content_range_start("bytes 0-100/200"), Some(0));
        assert_eq!(parse_content_range_start("Bytes 1024-2047/4096"), Some(1024));
        assert_eq!(parse_content_range_start("BYTES 512-1023/*"), Some(512));
    }

    #[tokio::test]
    async fn hls_redirect_resolves_relative_segments_against_final_url() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let seg1 = vec![0x12u8; 4096];
        let seg2 = vec![0x34u8; 4096];
        let mut expected = Vec::new();
        expected.extend_from_slice(&seg1);
        expected.extend_from_slice(&seg2);

        let s1_arc = Arc::new(seg1);
        let s2_arc = Arc::new(seg2);

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let s1 = Arc::clone(&s1_arc);
                let s2 = Arc::clone(&s2_arc);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let path = first.split_whitespace().nth(1).unwrap_or("/");
                    if path == "/legacy.m3u8" {
                        let hdr = "HTTP/1.1 302 Found\r\nLocation: /cdn/v2/list.m3u8\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        return;
                    }
                    let (ctype, body): (&str, Vec<u8>) = match path {
                        "/cdn/v2/list.m3u8" => (
                            "application/vnd.apple.mpegurl",
                            "#EXTM3U\n#EXTINF:2.0,\nseg1.ts\n#EXTINF:2.0,\nseg2.ts\n#EXT-X-ENDLIST\n"
                                .as_bytes()
                                .to_vec(),
                        ),
                        "/cdn/v2/seg1.ts" => ("video/mp2t", (*s1).clone()),
                        "/cdn/v2/seg2.ts" => ("video/mp2t", (*s2).clone()),
                        _ => {
                            let hdr = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            return;
                        }
                    };
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });

        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_hls_redir");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let out = run_download(
            DownloadConfig {
                url: format!("http://{addr}/legacy.m3u8"),
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 4,
                custom_filename: Some("redirected.ts".to_string()),
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .expect("redirected HLS should resolve relative segments");

        assert_eq!(fs::read(&out).unwrap(), expected);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn auto_sort_creates_warpdl_tree_and_sorts_media_by_type_and_source() {
        let base = Path::new(r"G:\UserDownloads");
        assert_eq!(warpdl_root_dir(base), PathBuf::from(r"G:\UserDownloads\WarpDL"));
        assert_eq!(
            warpdl_root_dir(Path::new(r"G:\UserDownloads\WarpDL")),
            PathBuf::from(r"G:\UserDownloads\WarpDL")
        );

        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "@creator - clip [123].mp4",
                "https://v16.tiktokcdn.com/video/tos/",
                Some("https://www.tiktok.com/"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Video\TikTok")
        );
        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "music.mp4",
                "https://rr2---sn.googlevideo.com/videoplayback",
                Some("https://www.youtube.com/watch?v=abc"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Video\YouTube")
        );
        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "pin_video.mp4",
                "https://v1.pinimg.com/videos/mc/720p/a.mp4",
                Some("https://www.pinterest.com/pin/123/"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Video\Pinterest")
        );
        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "track.mp3",
                "https://cf-hls-media.sndcdn.com/playlist/track.m3u8",
                Some("https://soundcloud.com/artist/track"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Audio\SoundCloud")
        );
        assert_eq!(
            resolve_sorted_media_dir(base, "pack.zip", "https://example.com/pack.zip", None),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Archives")
        );
        assert_eq!(
            resolve_sorted_media_dir(base, "installer.exe", "https://example.com/setup.exe", None),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Programs")
        );
        assert_eq!(
            resolve_sorted_media_dir(base, "book.pdf", "https://example.com/book.pdf", None),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Documents")
        );
        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "@creator - slide [123]_01.jpg",
                "https://p16-sign-va.tiktokcdn.com/photo.jpeg",
                Some("https://www.tiktok.com/@creator/photo/123"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Images\TikTok")
        );
        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "ig_@user - reel [Cx1].mp4",
                "https://scontent.cdninstagram.com/v/t50.mp4",
                Some("https://www.instagram.com/reel/Cx1/"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Video\Instagram")
        );
        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "ig_@user - post [Cx2]_01.jpg",
                "https://scontent.xx.fbcdn.net/v/photo.jpg",
                Some("https://www.instagram.com/p/Cx2/"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Images\Instagram")
        );
        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "x_@user - clip [999].mp4",
                "https://video.twimg.com/ext_tw_video/999/pu/vid/1280x720/a.mp4",
                Some("https://x.com/user/status/999"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Video\X")
        );
        assert_eq!(
            resolve_sorted_media_dir(
                base,
                "x_@user - pic [999].jpg",
                "https://pbs.twimg.com/media/AbCd.jpg?name=orig",
                Some("https://x.com/user/status/999"),
            ),
            PathBuf::from(r"G:\UserDownloads\WarpDL\Images\X")
        );
    }

    #[tokio::test]
    async fn run_download_with_auto_sort_places_file_into_warpdl_category_folder() {
        let payload = vec![0x42u8; 4096];
        let payload = Arc::new(payload);
        let url = spawn_test_server(Arc::clone(&payload), false, false, false).await;
        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_autosort");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let last_snap = Arc::new(Mutex::new(None));
        let snap_ref = Arc::clone(&last_snap);
        let out = run_download(
            DownloadConfig {
                url,
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 2,
                custom_filename: Some("clip.mp4".to_string()),
                extra_headers: RequestHeaders {
                    referer: Some("https://www.tiktok.com/@test/video/123".to_string()),
                    cookie: None,
                    user_agent: None,
                },
                trim: None,
                auto_sort: true,
                subfolder: Some("../Phonk Mix: Vol. 1".to_string()),
                metadata: None,
            },
            rx,
            move |s| {
                if matches!(s.state, DownloadState::Completed) {
                    *snap_ref.lock().unwrap() = s.output_path;
                }
            },
        )
        .await
        .unwrap();

        let expected = temp_dir
            .join("WarpDL")
            .join("Video")
            .join("TikTok")
            .join("_Phonk Mix_ Vol. 1")
            .join("clip.mp4");
        assert_eq!(out, expected);
        assert!(out.is_file());
        assert_eq!(last_snap.lock().unwrap().as_ref(), Some(&expected));
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn cap_range_end_for_googlevideo_caps_to_4mib() {
        let gv = "https://rr1---sn.googlevideo.com/videoplayback?itag=299";
        assert_eq!(
            cap_range_end_for_url(gv, 0, 100_000_000),
            MAX_GOOGLEVIDEO_RANGE_BYTES - 1
        );
        assert_eq!(cap_range_end_for_url(gv, 10_000_000, 11_000_000), 11_000_000);
        assert_eq!(
            cap_range_end_for_url("https://cdn.example.com/file.bin", 0, 100_000_000),
            100_000_000
        );
    }

    #[tokio::test]
    async fn googlevideo_multistream_caps_each_range_request_to_4mib() {
        let size = 9 * 1024 * 1024 + 123;
        let payload: Vec<u8> = (0..size).map(|i| ((i * 17 + 3) % 251) as u8).collect();
        let payload = Arc::new(payload);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let max_seen_span = Arc::new(AtomicU64::new(0));
        let max_seen_ref = Arc::clone(&max_seen_span);

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let data = Arc::clone(&payload);
                let max_span = Arc::clone(&max_seen_ref);
                tokio::spawn(async move {
                    loop {
                        let mut buf = [0u8; 4096];
                        let n = match sock.read(&mut buf).await {
                            Ok(n) if n > 0 => n,
                            _ => return,
                        };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req.lines().next().unwrap_or("");
                        let is_head = first_line.starts_with("HEAD ");
                        let range_hdr = req
                            .lines()
                            .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                            .and_then(|l| l.split_once(':'))
                            .map(|(_, v)| v.trim().to_string());

                        if let Some(r) = range_hdr.and_then(|v| v.strip_prefix("bytes=").map(str::to_string)) {
                            let (s_str, e_str) = r.split_once('-').unwrap_or(("0", ""));
                            let start: usize = s_str.parse().unwrap_or(0);
                            let end: usize = if e_str.is_empty() {
                                data.len() - 1
                            } else {
                                e_str.parse::<usize>().unwrap_or(data.len() - 1).min(data.len() - 1)
                            };
                            let span = (end - start + 1) as u64;
                            max_span.fetch_max(span, Ordering::SeqCst);
                            let slice = &data[start..=end];
                            let hdr = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: keep-alive\r\n\r\n",
                                slice.len(),
                                start,
                                end,
                                data.len()
                            );
                            if sock.write_all(hdr.as_bytes()).await.is_err() {
                                return;
                            }
                            if !is_head && sock.write_all(slice).await.is_err() {
                                return;
                            }
                        } else {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: keep-alive\r\n\r\n",
                                data.len()
                            );
                            if sock.write_all(hdr.as_bytes()).await.is_err() {
                                return;
                            }
                            if !is_head && sock.write_all(&data).await.is_err() {
                                return;
                            }
                        }
                    }
                });
            }
        });

        let url = format!("http://{addr}/.googlevideo.com/videoplayback");
        let temp_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp_gv_cap");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let (_tx, rx) = watch::channel(ControlSignal::Run);
        let out = run_download(
            DownloadConfig {
                url,
                secondary_url: None,
                dest_dir: temp_dir.clone(),
                threads: 1,
                custom_filename: Some("gv.mp4".to_string()),
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
            },
            rx,
            |_| {},
        )
        .await
        .unwrap();

        let downloaded = fs::read(&out).unwrap();
        assert_eq!(downloaded.len(), size);
        assert!(max_seen_span.load(Ordering::SeqCst) <= MAX_GOOGLEVIDEO_RANGE_BYTES);
        let _ = fs::remove_dir_all(&temp_dir);
    }
}
