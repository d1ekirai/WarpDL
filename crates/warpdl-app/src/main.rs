#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod i18n;
mod ui_glass;
mod win_drag;

use i18n::{detect_system_lang, fmt_bytes, Lang, Tr};

use warpdl_core::{
    append_trim_suffix, build_http_client, cleanup_orphan_temp_files, extract_audio_m4a,
    format_timestamp_clock, is_trimmable_path, parse_timestamp_str, probe_media_duration,
    probe_url, run_download, sha256_file_hex, trim_media_file, warpdl_root_dir, ControlSignal,
    DownloadConfig, DownloadState, MediaMetadata, ProbeResult, ProgressSnapshot, RequestHeaders,
    TrimRange,
};
use bridge::{
    is_wake_arg, parse_cli_arg, post_wake_native, run_bridge_server,
    try_forward_to_running_instance, try_ping_running_instance, try_show_running_instance,
    BridgeCommand, BridgeItemStatus, BridgeShared, BridgeStatusSnapshot, BRIDGE_PORT, WM_APP_WAKE,
};
use eframe::egui::{
    self, pos2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Rect, ResizeDirection,
    RichText, Stroke, Vec2, ViewportCommand,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::runtime::Runtime;
use tokio::sync::watch;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use ui_glass::{
    badge, drag_pill_button, glass_border, glass_card, glass_card_fill, glass_inner,
    glass_sidebar, load_bg_texture, load_icon_texture_from_data, load_viewport_icon,
    paint_progress_bar, paint_speed_bars, paint_wallpaper_backdrop, pill_button, primary_button,
    sidebar_nav_item, APPLE_SF_FONT_BYTES, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY, WHITE,
};
use winreg::enums::*;
use winreg::RegKey;

const MAX_GRAPH_POINTS: usize = 44;
const RUN_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[derive(Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Home,
    Downloads,
    Probe,
    Settings,
}

fn default_max_concurrent() -> usize {
    3
}

fn default_auto_sort() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct AppSettings {
    dest_dir: String,
    threads: usize,
    #[serde(default = "default_max_concurrent")]
    max_concurrent: usize,
    auto_clipboard: bool,
    #[serde(default = "default_auto_sort")]
    auto_sort: bool,
    #[serde(default = "detect_system_lang")]
    lang: Lang,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dest_dir: default_downloads_dir().to_string_lossy().into_owned(),
            threads: 16,
            max_concurrent: 3,
            auto_clipboard: false,
            auto_sort: true,
            lang: detect_system_lang(),
        }
    }
}

fn default_downloads_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(profile).join("Downloads");
    }
    PathBuf::from(".")
}

fn app_data_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let dir = PathBuf::from(appdata).join("WarpDL");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.to_path_buf();
        }
    }
    PathBuf::from(".")
}

fn settings_file_path() -> PathBuf {
    app_data_dir().join("warpdl_settings.json")
}

fn history_file_path() -> PathBuf {
    app_data_dir().join("warpdl_history.json")
}

fn json_write_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn write_atomic_json<T: Serialize>(path: &Path, val: &T) {
    let _guard = json_write_lock().lock().unwrap();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec_pretty(val) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, &json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

fn load_settings() -> AppSettings {
    let path = settings_file_path();
    if let Ok(bytes) = std::fs::read(&path) {
        if let Ok(mut s) = serde_json::from_slice::<AppSettings>(&bytes) {
            s.threads = s.threads.clamp(1, 64);
            s.max_concurrent = s.max_concurrent.clamp(1, 8);
            return s;
        }
    }
    // Migrate legacy exe-adjacent settings if present
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let legacy = dir.join("warpdl_settings.json");
            if legacy != path {
                if let Ok(bytes) = std::fs::read(&legacy) {
                    if let Ok(mut s) = serde_json::from_slice::<AppSettings>(&bytes) {
                        s.threads = s.threads.clamp(1, 64);
                        s.max_concurrent = s.max_concurrent.clamp(1, 8);
                        save_settings(&s);
                        return s;
                    }
                }
            }
        }
    }
    AppSettings::default()
}

fn save_settings(settings: &AppSettings) {
    write_atomic_json(&settings_file_path(), settings);
}

#[derive(Serialize, Deserialize, Clone)]
struct PersistedDownloadItem {
    id: u64,
    url: String,
    secondary_url: Option<String>,
    dest_dir: PathBuf,
    threads: usize,
    custom_filename: Option<String>,
    #[serde(default)]
    extra_headers: RequestHeaders,
    filename: String,
    state_kind: String,
    error: Option<String>,
    downloaded_bytes: u64,
    total_size: Option<u64>,
    supports_ranges: bool,
    #[serde(default)]
    elapsed_secs: f64,
    output_path: Option<PathBuf>,
    #[serde(default)]
    trim: Option<TrimRange>,
    #[serde(default = "default_auto_sort")]
    auto_sort: bool,
    #[serde(default)]
    subfolder: Option<String>,
    #[serde(default)]
    metadata: Option<MediaMetadata>,
}

fn is_autostart_enabled() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey(RUN_REG_PATH)
        .and_then(|k| k.get_value::<String, _>("WarpDL"))
        .is_ok()
}

fn ensure_autostart_tray_flag() {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey(RUN_REG_PATH) else {
        return;
    };
    let Ok(cur) = key.get_value::<String, _>("WarpDL") else {
        return;
    };
    if let Ok(exe) = std::env::current_exe() {
        let expected = format!("\"{}\" --tray", exe.display());
        if !cur.eq_ignore_ascii_case(&expected) {
            set_autostart(true);
        }
    }
}

fn set_autostart(enabled: bool) {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        if let Ok(exe) = std::env::current_exe() {
            if let Ok((key, _)) = hkcu.create_subkey(RUN_REG_PATH) {
                let val = format!("\"{}\" --tray", exe.display());
                let _ = key.set_value("WarpDL", &val);
            }
        }
    } else if let Ok(key) = hkcu.open_subkey_with_flags(RUN_REG_PATH, KEY_WRITE) {
        let _ = key.delete_value("WarpDL");
    }
}

struct DownloadItem {
    id: u64,
    url: String,
    secondary_url: Option<String>,
    dest_dir: PathBuf,
    threads: usize,
    custom_filename: Option<String>,
    extra_headers: RequestHeaders,
    trim: Option<TrimRange>,
    auto_sort: bool,
    subfolder: Option<String>,
    metadata: Option<MediaMetadata>,
    snapshot: Arc<Mutex<ProgressSnapshot>>,
    speed_history: VecDeque<f64>,
    last_history_at: std::time::Instant,
    control_tx: watch::Sender<ControlSignal>,
    show_chunks: bool,
}

struct SpawnRequest {
    url: String,
    secondary_url: Option<String>,
    dest_dir: PathBuf,
    threads: usize,
    custom_name: Option<String>,
    extra_headers: RequestHeaders,
    trim: Option<TrimRange>,
    auto_sort: bool,
    subfolder: Option<String>,
    metadata: Option<MediaMetadata>,
}

struct AppCore {
    settings: Mutex<AppSettings>,
    items: Mutex<Vec<DownloadItem>>,
    selected_id: Mutex<Option<u64>>,
    next_id: AtomicU64,
    active_running: AtomicUsize,
    slot_notify: tokio::sync::Notify,
}

impl AppCore {
    fn new(settings: AppSettings) -> Self {
        Self {
            settings: Mutex::new(settings),
            items: Mutex::new(Vec::new()),
            selected_id: Mutex::new(None),
            next_id: AtomicU64::new(1),
            active_running: AtomicUsize::new(0),
            slot_notify: tokio::sync::Notify::new(),
        }
    }
}

struct DownloadSlotGuard(Arc<AppCore>);

impl Drop for DownloadSlotGuard {
    fn drop(&mut self) {
        self.0.active_running.fetch_sub(1, Ordering::SeqCst);
        self.0.slot_notify.notify_waiters();
    }
}

async fn acquire_download_slot(
    core: &Arc<AppCore>,
    control_rx: &mut watch::Receiver<ControlSignal>,
) -> Option<DownloadSlotGuard> {
    loop {
        if *control_rx.borrow() != ControlSignal::Run {
            return None;
        }
        let max_c = core.settings.lock().unwrap().max_concurrent.clamp(1, 8);
        let cur = core.active_running.load(Ordering::SeqCst);
        if cur < max_c {
            if core
                .active_running
                .compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return Some(DownloadSlotGuard(Arc::clone(core)));
            }
            continue;
        }
        tokio::select! {
            _ = core.slot_notify.notified() => {}
            _ = control_rx.changed() => {}
            _ = tokio::time::sleep(std::time::Duration::from_millis(400)) => {}
        }
    }
}

fn history_save_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn save_history(core: &AppCore) {
    let tr = Tr(core.settings.lock().unwrap().lang);
    let _serialize_guard = history_save_lock().lock().unwrap();
    let snapshot_list: Vec<PersistedDownloadItem> = {
        let items = core.items.lock().unwrap();
        items
            .iter()
            .take(60)
            .map(|it| {
                let s = it.snapshot.lock().unwrap();
                let (state_kind, error) = match &s.state {
                    DownloadState::Paused => ("Paused".to_string(), None),
                    DownloadState::Completed => ("Completed".to_string(), None),
                    DownloadState::Cancelled => ("Cancelled".to_string(), None),
                    DownloadState::Failed(e) => ("Failed".to_string(), Some(e.clone())),
                    DownloadState::Queued | DownloadState::Probing | DownloadState::Downloading => {
                        if s.supports_ranges {
                            ("Paused".to_string(), None)
                        } else {
                            (
                                "Failed".to_string(),
                                Some(tr.err_interrupted().to_string()),
                            )
                        }
                    }
                };
                let mut headers = it.extra_headers.clone();
                if matches!(s.state, DownloadState::Completed | DownloadState::Cancelled) {
                    headers.cookie = None;
                }
                PersistedDownloadItem {
                    id: it.id,
                    url: it.url.clone(),
                    secondary_url: it.secondary_url.clone(),
                    dest_dir: it.dest_dir.clone(),
                    threads: it.threads,
                    custom_filename: it.custom_filename.clone(),
                    extra_headers: headers,
                    filename: s.filename.clone(),
                    state_kind,
                    error,
                    downloaded_bytes: s.downloaded_bytes,
                    total_size: s.total_size,
                    supports_ranges: s.supports_ranges,
                    elapsed_secs: s.elapsed_secs,
                    output_path: s.output_path.clone(),
                    trim: it.trim,
                    auto_sort: it.auto_sort,
                    subfolder: it.subfolder.clone(),
                    metadata: None,
                }
            })
            .collect()
    };
    write_atomic_json(&history_file_path(), &snapshot_list);
}

fn load_history(core: &AppCore, bridge: &BridgeShared) {
    let tr = Tr(core.settings.lock().unwrap().lang);
    let Ok(bytes) = std::fs::read(history_file_path()) else {
        return;
    };
    let Ok(saved) = serde_json::from_slice::<Vec<PersistedDownloadItem>>(&bytes) else {
        return;
    };
    let mut items = core.items.lock().unwrap();
    let mut max_id = 0u64;
    for p in saved {
        max_id = max_id.max(p.id);
        let state = match p.state_kind.as_str() {
            "Completed" => DownloadState::Completed,
            "Paused" => DownloadState::Paused,
            "Cancelled" => DownloadState::Cancelled,
            _ => DownloadState::Failed(
                p.error
                    .unwrap_or_else(|| tr.err_incomplete().to_string()),
            ),
        };
        if let Some(ref op) = p.output_path {
            bridge.record_output_for_id(p.id, &op.to_string_lossy());
        }
        let snap = ProgressSnapshot {
            state,
            filename: p.filename,
            total_size: p.total_size,
            downloaded_bytes: p.downloaded_bytes,
            supports_ranges: p.supports_ranges,
            speed_bps: 0.0,
            peak_bps: 0.0,
            chunk_progress: vec![],
            elapsed_secs: p.elapsed_secs,
            output_path: p.output_path,
        };
        let (control_tx, _) = watch::channel(ControlSignal::Run);
        items.push(DownloadItem {
            id: p.id,
            url: p.url,
            secondary_url: p.secondary_url,
            dest_dir: p.dest_dir,
            threads: p.threads.clamp(1, 64),
            custom_filename: p.custom_filename,
            extra_headers: p.extra_headers,
            trim: p.trim,
            auto_sort: p.auto_sort,
            subfolder: p.subfolder,
            metadata: p.metadata,
            snapshot: Arc::new(Mutex::new(snap)),
            speed_history: VecDeque::with_capacity(MAX_GRAPH_POINTS),
            last_history_at: std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .unwrap_or_else(std::time::Instant::now),
            control_tx,
            show_chunks: false,
        });
    }
    if max_id > 0 {
        core.next_id.store(max_id + 1, Ordering::SeqCst);
        *core.selected_id.lock().unwrap() = items.first().map(|it| it.id);
    }
}

#[allow(clippy::too_many_arguments)]
fn launch_download_future(
    rt: &Runtime,
    core: &Arc<AppCore>,
    bridge: &Arc<BridgeShared>,
    item_id: u64,
    config: DownloadConfig,
    snapshot: Arc<Mutex<ProgressSnapshot>>,
    mut control_rx: watch::Receiver<ControlSignal>,
) {
    let snap_cb = Arc::clone(&snapshot);
    let snap_err = Arc::clone(&snapshot);
    let core_done = Arc::clone(core);
    let bridge_done = Arc::clone(bridge);

    rt.spawn(async move {
        let Some(_slot_guard) = acquire_download_slot(&core_done, &mut control_rx).await else {
            let sig = *control_rx.borrow();
            if let Ok(mut guard) = snap_err.lock() {
                guard.state = if sig == ControlSignal::Cancel {
                    DownloadState::Cancelled
                } else {
                    DownloadState::Paused
                };
                guard.speed_bps = 0.0;
            }
            save_history(&core_done);
            sync_bridge_status(&core_done, &bridge_done);
            bridge_done.request_repaint_if_open();
            return;
        };

        let res = run_download(config, control_rx, move |prog| {
            if let Ok(mut guard) = snap_cb.lock() {
                *guard = prog;
            }
        })
        .await;

        match res {
            Ok(out_path) => {
                bridge_done.record_output_for_id(item_id, &out_path.to_string_lossy());
            }
            Err(err) => {
                if err != "PAUSED" {
                    if let Ok(mut guard) = snap_err.lock() {
                        if !matches!(guard.state, DownloadState::Cancelled | DownloadState::Paused) {
                            guard.state = DownloadState::Failed(err);
                            guard.speed_bps = 0.0;
                        }
                    }
                }
            }
        }
        drop(_slot_guard);
        save_history(&core_done);
        sync_bridge_status(&core_done, &bridge_done);
        bridge_done.request_repaint_if_open();
    });
}

fn spawn_download_task(
    rt: &Runtime,
    core: &Arc<AppCore>,
    bridge: &Arc<BridgeShared>,
    req: SpawnRequest,
) -> Result<u64, String> {
    let tr = Tr(core.settings.lock().unwrap().lang);
    let url = req.url.trim().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(tr.err_invalid_url().to_string());
    }

    let id = core.next_id.fetch_add(1, Ordering::SeqCst);
    *core.selected_id.lock().unwrap() = Some(id);

    let initial_snap = ProgressSnapshot {
        state: DownloadState::Queued,
        filename: req
            .custom_name
            .clone()
            .unwrap_or_else(|| tr.connecting().to_string()),
        total_size: None,
        downloaded_bytes: 0,
        supports_ranges: false,
        speed_bps: 0.0,
        peak_bps: 0.0,
        chunk_progress: vec![],
        elapsed_secs: 0.0,
        output_path: None,
    };

    let snapshot = Arc::new(Mutex::new(initial_snap));
    let (control_tx, control_rx) = watch::channel(ControlSignal::Run);

    {
        let mut items = core.items.lock().unwrap();
        items.insert(
            0,
            DownloadItem {
                id,
                url: url.clone(),
                secondary_url: req.secondary_url.clone(),
                dest_dir: req.dest_dir.clone(),
                threads: req.threads,
                custom_filename: req.custom_name.clone(),
                extra_headers: req.extra_headers.clone(),
                trim: req.trim,
                auto_sort: req.auto_sort,
                subfolder: req.subfolder.clone(),
                metadata: req.metadata.clone(),
                snapshot: Arc::clone(&snapshot),
                speed_history: VecDeque::with_capacity(MAX_GRAPH_POINTS),
                last_history_at: std::time::Instant::now()
                    .checked_sub(std::time::Duration::from_secs(1))
                    .unwrap_or_else(std::time::Instant::now),
                control_tx,
                show_chunks: false,
            },
        );
    }

    save_history(core);
    sync_bridge_status(core, bridge);
    bridge.cmd_notify.notify_one();

    launch_download_future(
        rt,
        core,
        bridge,
        id,
        DownloadConfig {
            url,
            secondary_url: req.secondary_url,
            dest_dir: req.dest_dir,
            threads: req.threads,
            custom_filename: req.custom_name,
            extra_headers: req.extra_headers,
            trim: req.trim,
            auto_sort: req.auto_sort,
            subfolder: req.subfolder,
            metadata: req.metadata,
        },
        snapshot,
        control_rx,
    );

    Ok(id)
}

fn sync_bridge_status(core: &AppCore, bridge: &BridgeShared) -> bool {
    let settings = core.settings.lock().unwrap().clone();
    let mut any_active = false;
    let mut active_count = 0usize;
    let mut bridge_items = Vec::new();
    let now = std::time::Instant::now();

    {
        let mut items = core.items.lock().unwrap();
        bridge_items.reserve(items.len().min(10));
        for (i, item) in items.iter_mut().enumerate() {
            if let Ok(snap) = item.snapshot.lock() {
                let is_act = matches!(
                    snap.state,
                    DownloadState::Queued | DownloadState::Probing | DownloadState::Downloading
                );
                if is_act {
                    any_active = true;
                    active_count += 1;
                    if now.duration_since(item.last_history_at)
                        >= std::time::Duration::from_millis(220)
                    {
                        item.last_history_at = now;
                        if item.speed_history.len() >= MAX_GRAPH_POINTS {
                            item.speed_history.pop_front();
                        }
                        item.speed_history.push_back(snap.speed_bps);
                    }
                }
                if i < 10 {
                    let (state_str, err_msg) = match &snap.state {
                        DownloadState::Queued => ("Queued", None),
                        DownloadState::Probing => ("Probing", None),
                        DownloadState::Downloading => ("Downloading", None),
                        DownloadState::Paused => ("Paused", None),
                        DownloadState::Completed => ("Completed", None),
                        DownloadState::Cancelled => ("Cancelled", None),
                        DownloadState::Failed(e) => ("Failed", Some(e.clone())),
                    };
                    bridge_items.push(BridgeItemStatus {
                        id: item.id,
                        filename: snap.filename.clone(),
                        state: state_str.to_string(),
                        downloaded_bytes: snap.downloaded_bytes,
                        total_size: snap.total_size,
                        speed_mbs: snap.speed_bps / 8.0 / 1_048_576.0,
                        supports_ranges: snap.supports_ranges,
                        error: err_msg,
                        output_path: snap
                            .output_path
                            .as_ref()
                            .map(|p| p.to_string_lossy().into_owned()),
                        subfolder: item.subfolder.clone(),
                    });
                }
            }
        }
    }

    if let Ok(mut st) = bridge.status.lock() {
        *st = BridgeStatusSnapshot {
            dest_dir: settings.dest_dir,
            threads: settings.threads,
            auto_sort: settings.auto_sort,
            lang: settings.lang.code().to_string(),
            active_count,
            items: bridge_items,
        };
    }

    any_active
}

fn cleanup_download_temp_files(
    dir: &Path,
    url: &str,
    sec: Option<&str>,
    custom: Option<&str>,
    fname: &str,
) {
    let root_dir = warpdl_core::warpdl_root_dir(dir);
    cleanup_orphan_temp_files(dir, url, sec, custom, fname);
    if root_dir != dir {
        cleanup_orphan_temp_files(&root_dir, url, sec, custom, fname);
    }
}

fn cancel_download_by_id(core: &AppCore, id: u64) {
    let stopped_cleanup = {
        let items = core.items.lock().unwrap();
        let Some(it) = items.iter().find(|it| it.id == id) else {
            return;
        };
        let _ = it.control_tx.send(ControlSignal::Cancel);
        let mut snap = it.snapshot.lock().unwrap();
        if matches!(snap.state, DownloadState::Paused | DownloadState::Failed(_)) {
            let fname = snap.filename.clone();
            snap.state = DownloadState::Cancelled;
            snap.speed_bps = 0.0;
            Some((
                it.dest_dir.clone(),
                it.url.clone(),
                it.secondary_url.clone(),
                it.custom_filename.clone(),
                fname,
            ))
        } else {
            None
        }
    };
    if let Some((dir, url, sec, custom, fname)) = stopped_cleanup {
        cleanup_download_temp_files(&dir, &url, sec.as_deref(), custom.as_deref(), &fname);
        save_history(core);
    }
}

fn remove_download_by_id(core: &AppCore, id: u64) {
    let cleanup_info = {
        let mut items = core.items.lock().unwrap();
        let Some(pos) = items.iter().position(|it| it.id == id) else {
            return;
        };
        let it = items.remove(pos);
        let _ = it.control_tx.send(ControlSignal::Cancel);
        let snap = it.snapshot.lock().unwrap();
        if !matches!(snap.state, DownloadState::Completed) {
            Some((
                it.dest_dir,
                it.url,
                it.secondary_url,
                it.custom_filename,
                snap.filename.clone(),
            ))
        } else {
            None
        }
    };
    if let Some((dir, url, sec, custom, fname)) = cleanup_info {
        cleanup_download_temp_files(&dir, &url, sec.as_deref(), custom.as_deref(), &fname);
    }
    save_history(core);
}

fn clear_finished_downloads(core: &AppCore) {
    let cleanup_list: Vec<_> = {
        let mut items = core.items.lock().unwrap();
        let mut cleanup = Vec::new();
        let mut i = 0;
        while i < items.len() {
            let state = items[i].snapshot.lock().unwrap().state.clone();
            if matches!(
                state,
                DownloadState::Completed | DownloadState::Cancelled | DownloadState::Failed(_)
            ) {
                let it = items.remove(i);
                if !matches!(state, DownloadState::Completed) {
                    let fname = it.snapshot.lock().unwrap().filename.clone();
                    cleanup.push((
                        it.dest_dir,
                        it.url,
                        it.secondary_url,
                        it.custom_filename,
                        fname,
                    ));
                }
            } else {
                i += 1;
            }
        }
        cleanup
    };
    for (dir, url, sec, custom, fname) in cleanup_list {
        cleanup_download_temp_files(&dir, &url, sec.as_deref(), custom.as_deref(), &fname);
    }
    save_history(core);
}

fn resume_download_by_id(
    rt: &Runtime,
    core: &Arc<AppCore>,
    bridge: &Arc<BridgeShared>,
    item_id: u64,
) {
    let Some((url, secondary_url, dest_dir, threads, custom_filename, extra_headers, trim, auto_sort, subfolder, metadata, snapshot)) =
        ({
            let mut items = core.items.lock().unwrap();
            items.iter_mut().find(|it| it.id == item_id).and_then(|item| {
                let mut s = item.snapshot.lock().unwrap();
                if !matches!(s.state, DownloadState::Paused | DownloadState::Failed(_)) {
                    return None;
                }
                let (tx, rx) = watch::channel(ControlSignal::Run);
                item.control_tx = tx;
                s.state = DownloadState::Queued;
                s.speed_bps = 0.0;
                drop(s);
                Some((
                    item.url.clone(),
                    item.secondary_url.clone(),
                    item.dest_dir.clone(),
                    item.threads,
                    item.custom_filename.clone(),
                    item.extra_headers.clone(),
                    item.trim,
                    item.auto_sort,
                    item.subfolder.clone(),
                    item.metadata.clone(),
                    (Arc::clone(&item.snapshot), rx),
                ))
            })
        })
    else {
        return;
    };

    let (snap_ref, control_rx) = snapshot;
    bridge.cmd_notify.notify_one();
    launch_download_future(
        rt,
        core,
        bridge,
        item_id,
        DownloadConfig {
            url,
            secondary_url,
            dest_dir,
            threads,
            custom_filename,
            extra_headers,
            trim,
            auto_sort,
            subfolder,
            metadata,
        },
        snap_ref,
        control_rx,
    );
}

fn pause_or_stop_active_for_exit(core: &AppCore) {
    let items = core.items.lock().unwrap();
    for item in items.iter() {
        let supports_ranges = item
            .snapshot
            .lock()
            .map(|s| s.supports_ranges)
            .unwrap_or(false);
        let sig = if supports_ranges {
            ControlSignal::Pause
        } else {
            ControlSignal::Cancel
        };
        let _ = item.control_tx.send(sig);
    }
}

#[derive(Clone)]
enum ProbeState {
    Idle,
    Loading,
    Ready(ProbeResult),
    Error(String),
}

#[derive(Clone)]
enum HashState {
    Idle,
    Computing(String),
    Ready {
        filename: String,
        size: u64,
        hex: String,
    },
    Error(String),
}

fn is_video_extractable_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| matches!(s.to_ascii_lowercase().as_str(), "mp4" | "m4v" | "mov"))
        .unwrap_or(false)
}

fn unique_m4a_output_path(dir: &Path, stem: &str) -> PathBuf {
    let clean_stem = if stem.trim().is_empty() { "audio" } else { stem.trim() };
    let first = dir.join(format!("{clean_stem}.m4a"));
    if !first.exists() {
        return first;
    }
    for i in 1..10_000 {
        let cand = dir.join(format!("{clean_stem}_{i}.m4a"));
        if !cand.exists() {
            return cand;
        }
    }
    first
}

fn record_local_completed_item(
    core: &Arc<AppCore>,
    bridge: &Arc<BridgeShared>,
    out_path: &Path,
) -> String {
    let fname = out_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("clip")
        .to_string();
    let sz = std::fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
    let id = core.next_id.fetch_add(1, Ordering::SeqCst);
    let dest_dir = out_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(&core.settings.lock().unwrap().dest_dir));
    let snap = ProgressSnapshot {
        state: DownloadState::Completed,
        filename: fname.clone(),
        total_size: Some(sz),
        downloaded_bytes: sz,
        supports_ranges: false,
        speed_bps: 0.0,
        peak_bps: 0.0,
        chunk_progress: vec![(sz, sz)],
        elapsed_secs: 0.1,
        output_path: Some(out_path.to_path_buf()),
    };
    let (control_tx, _) = watch::channel(ControlSignal::Run);
    {
        let mut items = core.items.lock().unwrap();
        items.insert(
            0,
            DownloadItem {
                id,
                url: out_path.to_string_lossy().into_owned(),
                secondary_url: None,
                dest_dir,
                threads: 1,
                custom_filename: Some(fname.clone()),
                extra_headers: RequestHeaders::default(),
                trim: None,
                auto_sort: false,
                subfolder: None,
                metadata: None,
                snapshot: Arc::new(Mutex::new(snap)),
                speed_history: VecDeque::with_capacity(MAX_GRAPH_POINTS),
                last_history_at: std::time::Instant::now(),
                control_tx,
                show_chunks: false,
            },
        );
    }
    *core.selected_id.lock().unwrap() = Some(id);
    bridge.record_output_for_id(id, &out_path.to_string_lossy());
    save_history(core);
    sync_bridge_status(core, bridge);
    bridge.request_repaint_if_open();
    fname
}

fn spawn_extract_audio_for_item(
    rt: &Runtime,
    core: &Arc<AppCore>,
    bridge: &Arc<BridgeShared>,
    item_id: u64,
    toast_out: Option<Arc<Mutex<Option<String>>>>,
) {
    let src_opt = {
        let items = core.items.lock().unwrap();
        items.iter().find(|it| it.id == item_id).and_then(|it| {
            let s = it.snapshot.lock().unwrap();
            s.output_path.clone()
        })
    };
    let Some(src_path) = src_opt else {
        return;
    };
    let settings = core.settings.lock().unwrap().clone();
    let tr = Tr(settings.lang);
    if !src_path.is_file() || !is_video_extractable_path(&src_path) {
        if let Some(t) = toast_out {
            *t.lock().unwrap() = Some(tr.toast_audio_unsupported().to_string());
        }
        return;
    }

    let dst_dir = if settings.auto_sort {
        let audio_dir = warpdl_root_dir(Path::new(&settings.dest_dir)).join("Audio");
        let _ = std::fs::create_dir_all(&audio_dir);
        audio_dir
    } else {
        src_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(&settings.dest_dir))
    };
    let stem = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("audio")
        .to_string();
    let dst_path = unique_m4a_output_path(&dst_dir, &stem);

    let core_c = Arc::clone(core);
    let bridge_c = Arc::clone(bridge);
    rt.spawn_blocking(move || {
        match extract_audio_m4a(&src_path, &dst_path) {
            Ok(_) => {
                let fname = record_local_completed_item(&core_c, &bridge_c, &dst_path);
                if let Some(t) = toast_out {
                    *t.lock().unwrap() = Some(tr.toast_audio_done(&fname));
                }
            }
            Err(e) => {
                if let Some(t) = toast_out {
                    *t.lock().unwrap() = Some(tr.toast_audio_err(&e));
                }
            }
        }
        bridge_c.request_repaint_if_open();
    });
}

struct LocalTrimPanel {
    source_path: PathBuf,
    display_name: String,
    duration_secs: Option<f64>,
    dur_result: Arc<Mutex<Option<Option<f64>>>>,
    start_input: String,
    end_input: String,
    busy: Arc<AtomicBool>,
    done: Arc<Mutex<Option<Result<PathBuf, String>>>>,
}

fn format_digits_as_timestamp(raw: &str) -> String {
    let d: String = raw.chars().filter(|c| c.is_ascii_digit()).take(6).collect();
    match d.len() {
        0..=2 => d,
        3 => format!("{}:{}", &d[..1], &d[1..]),
        4 => format!("{}:{}", &d[..2], &d[2..]),
        5 => format!("{}:{}:{}", &d[..1], &d[1..3], &d[3..]),
        _ => format!("{}:{}:{}", &d[..2], &d[2..4], &d[4..]),
    }
}

fn auto_format_timestamp_field(ui: &egui::Ui, resp: &egui::Response, buf: &mut String) {
    if !resp.changed() {
        return;
    }
    let key = resp.id.with("manual_colon");
    if buf.is_empty() {
        ui.ctx().data_mut(|d| d.insert_temp(key, false));
        return;
    }
    if buf.contains('.') || buf.contains(',') || !buf.bytes().all(|b| b.is_ascii_digit() || b == b':') {
        return;
    }
    if !buf.contains(':') {
        ui.ctx().data_mut(|d| d.insert_temp(key, false));
    } else if buf.ends_with(':') {
        ui.ctx().data_mut(|d| d.insert_temp(key, true));
        return;
    } else {
        let manual = ui.ctx().data(|d| d.get_temp::<bool>(key).unwrap_or(false));
        if manual && buf.split(':').all(|p| p.len() <= 2) {
            return;
        }
        ui.ctx().data_mut(|d| d.insert_temp(key, false));
    }

    let formatted = format_digits_as_timestamp(buf);
    if formatted != *buf {
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
            let cur_char = state
                .cursor
                .char_range()
                .map(|r| r.primary.index)
                .unwrap_or_else(|| buf.chars().count());
            let digits_before = buf
                .chars()
                .take(cur_char)
                .filter(|c| c.is_ascii_digit())
                .count();
            let mut next_char = 0usize;
            let mut seen = 0usize;
            for ch in formatted.chars() {
                if seen >= digits_before {
                    break;
                }
                if ch.is_ascii_digit() {
                    seen += 1;
                }
                next_char += 1;
            }
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(
                    next_char,
                ))));
            state.store(ui.ctx(), resp.id);
        }
        *buf = formatted;
    }
}

fn parse_trim_fields(start_raw: &str, end_raw: &str) -> Result<Option<TrimRange>, String> {
    let s = parse_timestamp_str(start_raw)?;
    let e = parse_timestamp_str(end_raw)?;
    if s.is_none() && e.is_none() {
        return Ok(None);
    }
    let tr = TrimRange {
        start_secs: s.unwrap_or(0.0),
        end_secs: e,
    }
    .normalized()?;
    Ok(Some(tr))
}

fn build_trim_from_opts(start: Option<f64>, end: Option<f64>) -> Option<TrimRange> {
    if start.is_none() && end.is_none() {
        return None;
    }
    TrimRange {
        start_secs: start.unwrap_or(0.0).max(0.0),
        end_secs: end.filter(|v| v.is_finite() && *v > 0.0),
    }
    .normalized()
    .ok()
}

fn unique_trim_output_path(src_path: &Path, trim: TrimRange) -> PathBuf {
    let parent = src_path.parent().unwrap_or_else(|| Path::new("."));
    let base = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("clip.mp4");
    let suffixed = append_trim_suffix(base, trim);
    let cand = parent.join(&suffixed);
    if !cand.exists() {
        return cand;
    }
    let p = Path::new(&suffixed);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("clip");
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
    for i in 1..10_000 {
        let next = if ext.is_empty() {
            parent.join(format!("{stem}_{i}"))
        } else {
            parent.join(format!("{stem}_{i}.{ext}"))
        };
        if !next.exists() {
            return next;
        }
    }
    cand
}

struct UiPersistentState {
    tab: NavTab,
    url_input: String,
    custom_name: String,
    dl_trim_start: String,
    dl_trim_end: String,
    local_trim: Option<LocalTrimPanel>,
    status_toast: Option<String>,
    probe_state: Arc<Mutex<ProbeState>>,
    probe_url_input: String,
    hash_state: Arc<Mutex<HashState>>,
    hash_expected_input: String,
    hash_pick_result: Arc<Mutex<Option<Option<PathBuf>>>>,
    hash_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    async_toast: Arc<Mutex<Option<String>>>,
    last_clip_text: String,
    folder_pick_result: Arc<Mutex<Option<Option<PathBuf>>>>,
    trim_pick_result: Arc<Mutex<Option<Option<PathBuf>>>>,
    dialog_busy: Arc<AtomicBool>,
    show_quick_opts: bool,
}

impl UiPersistentState {
    fn new() -> Self {
        Self {
            tab: NavTab::Home,
            url_input: String::new(),
            custom_name: String::new(),
            dl_trim_start: String::new(),
            dl_trim_end: String::new(),
            local_trim: None,
            status_toast: None,
            probe_state: Arc::new(Mutex::new(ProbeState::Idle)),
            probe_url_input: String::new(),
            hash_state: Arc::new(Mutex::new(HashState::Idle)),
            hash_expected_input: String::new(),
            hash_pick_result: Arc::new(Mutex::new(None)),
            hash_cancel: Arc::new(Mutex::new(None)),
            async_toast: Arc::new(Mutex::new(None)),
            last_clip_text: String::new(),
            folder_pick_result: Arc::new(Mutex::new(None)),
            trim_pick_result: Arc::new(Mutex::new(None)),
            dialog_busy: Arc::new(AtomicBool::new(false)),
            show_quick_opts: false,
        }
    }
}

struct WarpDlApp {
    rt: Arc<Runtime>,
    core: Arc<AppCore>,
    ui_state: Arc<Mutex<UiPersistentState>>,
    tab: NavTab,
    url_input: String,
    custom_name: String,
    dl_trim_start: String,
    dl_trim_end: String,
    local_trim: Option<LocalTrimPanel>,
    status_toast: Option<String>,
    probe_state: Arc<Mutex<ProbeState>>,
    probe_url_input: String,
    hash_state: Arc<Mutex<HashState>>,
    hash_expected_input: String,
    hash_pick_result: Arc<Mutex<Option<Option<PathBuf>>>>,
    hash_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    async_toast: Arc<Mutex<Option<String>>>,
    bg_tex: Option<egui::TextureHandle>,
    icon_tex: Option<egui::TextureHandle>,
    closing_started: Option<std::time::Instant>,
    force_closing: bool,
    hide_to_tray: bool,
    bridge_shared: Arc<BridgeShared>,
    bridge_online: Arc<AtomicBool>,
    clipboard: Option<arboard::Clipboard>,
    last_clip_check: std::time::Instant,
    last_clip_text: String,
    last_bridge_sync: std::time::Instant,
    last_any_active: bool,
    pending_pick_folder: Arc<AtomicBool>,
    pending_pick_folder_frames: u8,
    folder_pick_result: Arc<Mutex<Option<Option<PathBuf>>>>,
    trim_pick_result: Arc<Mutex<Option<Option<PathBuf>>>>,
    dialog_busy: Arc<AtomicBool>,
    autostart_enabled: bool,
    show_quick_opts: bool,
    tray_handles: Option<std::rc::Rc<TrayHandles>>,
}

impl Drop for WarpDlApp {
    fn drop(&mut self) {
        self.bridge_shared.set_hwnd(0);
        self.bridge_shared.set_ui_ctx(None);
        if let Ok(mut st) = self.ui_state.lock() {
            st.tab = self.tab;
            st.url_input = std::mem::take(&mut self.url_input);
            st.custom_name = std::mem::take(&mut self.custom_name);
            st.dl_trim_start = std::mem::take(&mut self.dl_trim_start);
            st.dl_trim_end = std::mem::take(&mut self.dl_trim_end);
            st.local_trim = self.local_trim.take();
            st.status_toast = self.status_toast.take();
            st.probe_url_input = std::mem::take(&mut self.probe_url_input);
            st.hash_expected_input = std::mem::take(&mut self.hash_expected_input);
            st.last_clip_text = std::mem::take(&mut self.last_clip_text);
            st.show_quick_opts = self.show_quick_opts;
        }
    }
}

fn extract_hwnd(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(wh) = cc.window_handle() {
        if let RawWindowHandle::Win32(h) = wh.as_raw() {
            return h.hwnd.get();
        }
    }
    0
}

struct TrayHandles {
    tray_icon: TrayIcon,
    show_item: MenuItem,
    quit_item: MenuItem,
    current_lang: std::cell::Cell<Lang>,
}

impl TrayHandles {
    fn sync_lang(&self, lang: Lang) {
        if self.current_lang.get() == lang {
            return;
        }
        let tr = Tr(lang);
        self.show_item.set_text(tr.tray_open());
        self.quit_item.set_text(tr.tray_exit());
        let _ = self.tray_icon.set_tooltip(Some(tr.tray_tooltip()));
        self.current_lang.set(lang);
    }
}

fn init_tray(
    bridge: Arc<BridgeShared>,
    icon_data: Option<&egui::IconData>,
    lang: Lang,
) -> Option<std::rc::Rc<TrayHandles>> {
    let icon_data = icon_data?;
    let tray_icon =
        tray_icon::Icon::from_rgba(icon_data.rgba.clone(), icon_data.width, icon_data.height)
            .ok()?;

    let tr = Tr(lang);
    let menu = Menu::new();
    let show_item = MenuItem::new(tr.tray_open(), true, None);
    let quit_item = MenuItem::new(tr.tray_exit(), true, None);
    let show_id = show_item.id().clone();
    let quit_id = quit_item.id().clone();
    let _ = menu.append(&show_item);
    let _ = menu.append(&quit_item);

    let bridge_click = Arc::clone(&bridge);
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        let should_open = matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
        );
        if should_open {
            bridge_click.request_show_ui();
        }
    }));

    let bridge_menu = bridge;
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == show_id {
            bridge_menu.request_show_ui();
        } else if event.id == quit_id {
            bridge_menu.request_quit();
        }
    }));

    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(tr.tray_tooltip())
        .with_icon(tray_icon)
        .build()
        .ok()?;

    Some(std::rc::Rc::new(TrayHandles {
        tray_icon,
        show_item,
        quit_item,
        current_lang: std::cell::Cell::new(lang),
    }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrayWaitOutcome {
    ShowUi,
    Quit,
}

#[cfg(windows)]
static WAKE_BRIDGE: OnceLock<Arc<BridgeShared>> = OnceLock::new();

#[cfg(windows)]
unsafe extern "system" fn wake_wnd_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DefWindowProcW, WM_CLOSE};
    if msg == WM_CLOSE {
        if let Some(b) = WAKE_BRIDGE.get() {
            b.quit_requested.store(true, Ordering::SeqCst);
            post_wake_native(hwnd as isize);
        }
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(windows)]
fn create_wake_window(bridge: Arc<BridgeShared>) -> isize {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, RegisterClassW, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
    };
    let _ = WAKE_BRIDGE.set(Arc::clone(&bridge));
    let class_name: Vec<u16> = std::ffi::OsStr::new("WarpDLWakeWindow")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wake_wnd_proc),
            lpszClassName: class_name.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        let raw = hwnd as isize;
        bridge.set_wake_hwnd(raw);
        raw
    }
}

#[cfg(not(windows))]
fn create_wake_window(_bridge: Arc<BridgeShared>) -> isize {
    0
}

fn wait_in_tray(
    bridge: &BridgeShared,
    core: &AppCore,
    tray: Option<&std::rc::Rc<TrayHandles>>,
) -> TrayWaitOutcome {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, TranslateMessage, MSG,
        };
        let mut msg: MSG = std::mem::zeroed();
        loop {
            if let Some(th) = tray {
                let lang = core.settings.lock().unwrap().lang;
                th.sync_lang(lang);
            }
            if bridge.quit_requested.load(Ordering::SeqCst) {
                return TrayWaitOutcome::Quit;
            }
            if bridge.show_requested.swap(false, Ordering::SeqCst) {
                return TrayWaitOutcome::ShowUi;
            }
            let ret = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
            if ret <= 0 {
                return TrayWaitOutcome::Quit;
            }
            if msg.message == WM_APP_WAKE {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    #[cfg(not(windows))]
    {
        loop {
            if let Some(th) = tray {
                let lang = core.settings.lock().unwrap().lang;
                th.sync_lang(lang);
            }
            if bridge.quit_requested.load(Ordering::SeqCst) {
                return TrayWaitOutcome::Quit;
            }
            if bridge.show_requested.swap(false, Ordering::SeqCst) {
                return TrayWaitOutcome::ShowUi;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

impl WarpDlApp {
    #[allow(clippy::too_many_arguments)]
    fn new(
        cc: &eframe::CreationContext<'_>,
        rt: Arc<Runtime>,
        core: Arc<AppCore>,
        bridge_shared: Arc<BridgeShared>,
        bridge_online: Arc<AtomicBool>,
        pending_pick_folder: Arc<AtomicBool>,
        ui_state: Arc<Mutex<UiPersistentState>>,
        decoded_icon: Option<&egui::IconData>,
        tray_handles: Option<std::rc::Rc<TrayHandles>>,
    ) -> Self {
        setup_fonts(&cc.egui_ctx);
        apply_monochrome_theme(&cc.egui_ctx);
        let bg_tex = load_bg_texture(&cc.egui_ctx);
        let icon_tex = decoded_icon.map(|d| load_icon_texture_from_data(&cc.egui_ctx, d));
        let hwnd_raw = extract_hwnd(cc);
        bridge_shared.set_hwnd(hwnd_raw);
        bridge_shared.set_ui_ctx(Some(cc.egui_ctx.clone()));
        let last_any_active = sync_bridge_status(&core, &bridge_shared);
        let autostart_enabled = is_autostart_enabled();

        let (
            tab,
            url_input,
            custom_name,
            dl_trim_start,
            dl_trim_end,
            local_trim,
            status_toast,
            probe_state,
            probe_url_input,
            hash_state,
            hash_expected_input,
            hash_pick_result,
            hash_cancel,
            async_toast,
            last_clip_text,
            folder_pick_result,
            trim_pick_result,
            dialog_busy,
            show_quick_opts,
        ) = {
            let mut st = ui_state.lock().unwrap();
            (
                st.tab,
                std::mem::take(&mut st.url_input),
                std::mem::take(&mut st.custom_name),
                std::mem::take(&mut st.dl_trim_start),
                std::mem::take(&mut st.dl_trim_end),
                st.local_trim.take(),
                st.status_toast.take(),
                Arc::clone(&st.probe_state),
                std::mem::take(&mut st.probe_url_input),
                Arc::clone(&st.hash_state),
                std::mem::take(&mut st.hash_expected_input),
                Arc::clone(&st.hash_pick_result),
                Arc::clone(&st.hash_cancel),
                Arc::clone(&st.async_toast),
                std::mem::take(&mut st.last_clip_text),
                Arc::clone(&st.folder_pick_result),
                Arc::clone(&st.trim_pick_result),
                Arc::clone(&st.dialog_busy),
                st.show_quick_opts,
            )
        };

        if pending_pick_folder.load(Ordering::Relaxed) {
            cc.egui_ctx.request_repaint();
        }

        Self {
            rt,
            core,
            ui_state,
            tab,
            url_input,
            custom_name,
            dl_trim_start,
            dl_trim_end,
            local_trim,
            status_toast,
            probe_state,
            probe_url_input,
            hash_state,
            hash_expected_input,
            hash_pick_result,
            hash_cancel,
            async_toast,
            bg_tex,
            icon_tex,
            closing_started: None,
            force_closing: false,
            hide_to_tray: false,
            bridge_shared,
            bridge_online,
            clipboard: None,
            last_clip_check: std::time::Instant::now(),
            last_clip_text,
            last_bridge_sync: std::time::Instant::now(),
            last_any_active,
            pending_pick_folder,
            pending_pick_folder_frames: 0,
            folder_pick_result,
            trim_pick_result,
            dialog_busy,
            autostart_enabled,
            show_quick_opts,
            tray_handles,
        }
    }

    fn tr(&self) -> Tr {
        Tr(self.core.settings.lock().unwrap().lang)
    }

    fn spawn_pick_folder(&self, ctx: &egui::Context) {
        if self.dialog_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let cur_dir = PathBuf::from(&self.core.settings.lock().unwrap().dest_dir);
        let slot = Arc::clone(&self.folder_pick_result);
        let busy = Arc::clone(&self.dialog_busy);
        let ui_ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new();
            if cur_dir.exists() {
                dlg = dlg.set_directory(&cur_dir);
            }
            let picked = dlg.pick_folder();
            if let Ok(mut g) = slot.lock() {
                *g = Some(picked);
            }
            busy.store(false, Ordering::SeqCst);
            ui_ctx.request_repaint();
        });
    }

    fn spawn_pick_trim_file(&self, ctx: &egui::Context) {
        if self.dialog_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let tr = self.tr();
        let cur_dir = PathBuf::from(&self.core.settings.lock().unwrap().dest_dir);
        let slot = Arc::clone(&self.trim_pick_result);
        let busy = Arc::clone(&self.dialog_busy);
        let ui_ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new()
                .add_filter(tr.media_filter(), &["mp4", "m4a", "mov", "m4v", "mp3", "wav"]);
            if cur_dir.exists() {
                dlg = dlg.set_directory(&cur_dir);
            }
            let picked = dlg.pick_file();
            if let Ok(mut g) = slot.lock() {
                *g = Some(picked);
            }
            busy.store(false, Ordering::SeqCst);
            ui_ctx.request_repaint();
        });
    }

    fn spawn_pick_hash_file(&self, ctx: &egui::Context) {
        if self.dialog_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let cur_dir = PathBuf::from(&self.core.settings.lock().unwrap().dest_dir);
        let slot = Arc::clone(&self.hash_pick_result);
        let busy = Arc::clone(&self.dialog_busy);
        let ui_ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new();
            if cur_dir.exists() {
                dlg = dlg.set_directory(&cur_dir);
            }
            let picked = dlg.pick_file();
            if let Ok(mut g) = slot.lock() {
                *g = Some(picked);
            }
            busy.store(false, Ordering::SeqCst);
            ui_ctx.request_repaint();
        });
    }

    fn trigger_hash_file(&self, path: PathBuf, ctx: &egui::Context) {
        let tr = self.tr();
        if !path.is_file() {
            if let Ok(mut g) = self.hash_state.lock() {
                *g = HashState::Error(tr.err_file_missing().to_string());
            }
            return;
        }
        if let Ok(mut guard) = self.hash_cancel.lock() {
            if let Some(prev) = guard.take() {
                prev.store(true, Ordering::Relaxed);
            }
            let cancel = Arc::new(AtomicBool::new(false));
            *guard = Some(Arc::clone(&cancel));
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if let Ok(mut hs) = self.hash_state.lock() {
                *hs = HashState::Computing(fname.clone());
            }
            let state_ref = Arc::clone(&self.hash_state);
            let ui_ctx = ctx.clone();
            self.rt.spawn_blocking(move || {
                let res = sha256_file_hex(&path, &cancel);
                if !cancel.load(Ordering::Relaxed) {
                    if let Ok(mut hs) = state_ref.lock() {
                        *hs = match res {
                            Ok(hex) => HashState::Ready {
                                filename: fname,
                                size,
                                hex,
                            },
                            Err(e) => HashState::Error(e),
                        };
                    }
                    ui_ctx.request_repaint();
                }
            });
        }
    }

    fn open_local_trim(&mut self, path: PathBuf, ctx: &egui::Context) {
        let tr = self.tr();
        if !path.is_file() {
            self.status_toast = Some(tr.err_file_missing().to_string());
            return;
        }
        if !is_trimmable_path(&path) {
            self.status_toast = Some(tr.trim_unsupported().to_string());
            return;
        }
        let display_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("media")
            .to_string();
        let dur_result = Arc::new(Mutex::new(None));
        let dur_slot = Arc::clone(&dur_result);
        let p_probe = path.clone();
        let ui_ctx = ctx.clone();
        self.rt.spawn_blocking(move || {
            let dur = probe_media_duration(&p_probe);
            if let Ok(mut g) = dur_slot.lock() {
                *g = Some(dur);
            }
            ui_ctx.request_repaint();
        });
        self.local_trim = Some(LocalTrimPanel {
            source_path: path,
            display_name,
            duration_secs: None,
            dur_result,
            start_input: "0:00".to_string(),
            end_input: String::new(),
            busy: Arc::new(AtomicBool::new(false)),
            done: Arc::new(Mutex::new(None)),
        });
    }

    fn poll_local_trim_done(&mut self, ctx: &egui::Context) {
        if let Some(panel) = self.local_trim.as_mut() {
            let probed = panel.dur_result.lock().ok().and_then(|mut g| g.take());
            if let Some(dur) = probed {
                panel.duration_secs = dur;
                if panel.end_input.trim().is_empty() {
                    if let Some(d) = dur {
                        panel.end_input = format_timestamp_clock(d);
                    }
                }
            }
        }
        let mut finished: Option<Result<PathBuf, String>> = None;
        if let Some(panel) = &self.local_trim {
            if let Ok(mut g) = panel.done.lock() {
                finished = g.take();
            }
        }
        let Some(res) = finished else {
            return;
        };
        let tr = self.tr();
        match res {
            Ok(out_path) => {
                let fname = record_local_completed_item(&self.core, &self.bridge_shared, &out_path);
                self.local_trim = None;
                self.status_toast = Some(tr.trim_saved(&fname));
                ctx.request_repaint();
            }
            Err(e) => {
                self.status_toast = Some(tr.trim_err(&e));
                ctx.request_repaint();
            }
        }
    }

    fn render_local_trim_panel(&mut self, ui: &mut egui::Ui, content_w: f32, ctx: &egui::Context) {
        let tr = self.tr();
        let Some(panel) = self.local_trim.as_mut() else {
            return;
        };
        let inner_w = (content_w - 30.0).max(200.0);
        let busy = panel.busy.load(Ordering::Relaxed);
        let mut close_clicked = false;
        let mut run_clicked = false;

        glass_card(ui, Color32::from_rgba_unmultiplied(24, 24, 28, 240), 11, 12, |ui| {
            ui.set_width(inner_w);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !busy && ui.small_button("✕").clicked() {
                        close_clicked = true;
                    }
                    if let Some(d) = panel.duration_secs {
                        badge(ui, &tr.trim_dur(&format_timestamp_clock(d)), false);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(tr.trim_title(&panel.display_name))
                                    .size(14.0)
                                    .strong()
                                    .color(WHITE),
                            )
                            .truncate(),
                        );
                    });
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr.trim_from()).color(TEXT_MUTED));
                let r_start = ui.add_enabled(
                    !busy,
                    egui::TextEdit::singleline(&mut panel.start_input)
                        .desired_width(72.0)
                        .hint_text("0:00"),
                );
                auto_format_timestamp_field(ui, &r_start, &mut panel.start_input);
                ui.label(RichText::new(tr.trim_to()).color(TEXT_MUTED));
                let r_end = ui.add_enabled(
                    !busy,
                    egui::TextEdit::singleline(&mut panel.end_input)
                        .desired_width(72.0)
                        .hint_text(tr.trim_end_hint()),
                );
                auto_format_timestamp_field(ui, &r_end, &mut panel.end_input);

                if let Some(d) = panel.duration_secs {
                    if d > 35.0 && !busy {
                        if pill_button(ui, tr.trim_first30(), false).clicked() {
                            panel.start_input = "0:00".to_string();
                            panel.end_input = "0:30".to_string();
                        }
                        if pill_button(ui, tr.trim_mid30(), false).clicked() {
                            let mid = (d * 0.5 - 15.0).max(0.0);
                            panel.start_input = format_timestamp_clock(mid);
                            panel.end_input = format_timestamp_clock((mid + 30.0).min(d));
                        }
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lbl = if busy { tr.trim_busy() } else { tr.trim_save() };
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(RichText::new(lbl).strong().color(Color32::BLACK))
                                .fill(WHITE)
                                .corner_radius(CornerRadius::same(8))
                                .min_size(Vec2::new(124.0, 28.0)),
                        )
                        .clicked()
                    {
                        run_clicked = true;
                    }
                });
            });

            if let Ok(Some(tr_range)) = parse_trim_fields(&panel.start_input, &panel.end_input) {
                let preview = unique_trim_output_path(&panel.source_path, tr_range);
                if let Some(name) = preview.file_name().and_then(|n| n.to_str()) {
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr.trim_file_preview(name)).size(11.5).color(TEXT_DIM));
                }
            }
        });
        ui.add_space(8.0);

        if close_clicked {
            self.local_trim = None;
            return;
        }
        if run_clicked {
            if let Some(panel) = self.local_trim.as_ref() {
                match parse_trim_fields(&panel.start_input, &panel.end_input) {
                    Ok(Some(tr_range)) => {
                        let src = panel.source_path.clone();
                        let dst = unique_trim_output_path(&src, tr_range);
                        panel.busy.store(true, Ordering::Relaxed);
                        let busy_flag = Arc::clone(&panel.busy);
                        let done_slot = Arc::clone(&panel.done);
                        let ui_ctx = ctx.clone();
                        self.rt.spawn_blocking(move || {
                            let res = trim_media_file(&src, &dst, tr_range).map(|_| dst);
                            if let Ok(mut g) = done_slot.lock() {
                                *g = Some(res);
                            }
                            busy_flag.store(false, Ordering::Relaxed);
                            ui_ctx.request_repaint();
                        });
                    }
                    Ok(None) => {
                        self.status_toast = Some(tr.trim_need_time().to_string());
                    }
                    Err(e) => {
                        self.status_toast = Some(e);
                    }
                }
            }
        }
    }

    fn trigger_start(&mut self, ctx: &egui::Context) {
        let trim = match parse_trim_fields(&self.dl_trim_start, &self.dl_trim_end) {
            Ok(t) => t,
            Err(e) => {
                self.status_toast = Some(e);
                return;
            }
        };
        let urls: Vec<String> = self
            .url_input
            .split_whitespace()
            .map(str::trim)
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
            .map(str::to_string)
            .collect();
        let (dir, threads) = {
            let s = self.core.settings.lock().unwrap();
            (PathBuf::from(&s.dest_dir), s.threads)
        };
        if urls.len() <= 1 {
            let url = urls.into_iter().next().unwrap_or_else(|| self.url_input.clone());
            let cname = non_empty(&self.custom_name);
            self.start_download(ctx, url, dir, threads, cname, RequestHeaders::default(), trim);
        } else {
            let count = urls.len();
            for url in urls {
                self.start_download(
                    ctx,
                    url,
                    dir.clone(),
                    threads,
                    None,
                    RequestHeaders::default(),
                    trim,
                );
            }
            self.status_toast = Some(self.tr().toast_queued(count));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_download(
        &mut self,
        _ctx: &egui::Context,
        url: String,
        dest_dir: PathBuf,
        threads: usize,
        custom_name: Option<String>,
        extra_headers: RequestHeaders,
        trim: Option<TrimRange>,
    ) {
        let auto_sort = self.core.settings.lock().unwrap().auto_sort;
        match spawn_download_task(
            &self.rt,
            &self.core,
            &self.bridge_shared,
            SpawnRequest {
                url,
                secondary_url: None,
                dest_dir,
                threads,
                custom_name,
                extra_headers,
                trim,
                auto_sort,
                subfolder: None,
                metadata: None,
            },
        ) {
            Ok(_) => {
                self.status_toast = None;
                self.tab = NavTab::Home;
            }
            Err(e) => {
                self.status_toast = Some(e);
            }
        }
    }

    fn resume_item(&mut self, item_id: u64, _ctx: &egui::Context) {
        resume_download_by_id(&self.rt, &self.core, &self.bridge_shared, item_id);
    }

    fn trigger_probe(&self, url: String, ctx: &egui::Context) {
        let tr = self.tr();
        let url = url.trim().to_string();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            if let Ok(mut g) = self.probe_state.lock() {
                *g = ProbeState::Error(tr.err_invalid_url().to_string());
            }
            return;
        }
        if let Ok(mut g) = self.probe_state.lock() {
            *g = ProbeState::Loading;
        }
        let state_ref = Arc::clone(&self.probe_state);
        let ui_ctx = ctx.clone();
        self.rt.spawn(async move {
            let res = match build_http_client() {
                Ok(client) => probe_url(&client, &url).await,
                Err(e) => Err(e),
            };
            if let Ok(mut g) = state_ref.lock() {
                *g = match res {
                    Ok(p) => ProbeState::Ready(p),
                    Err(e) => ProbeState::Error(e),
                };
            }
            ui_ctx.request_repaint();
        });
    }
}

impl eframe::App for WarpDlApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_local_trim_done(ctx);

        if self.pending_pick_folder.swap(false, Ordering::SeqCst) {
            self.pending_pick_folder_frames = 2;
        }

        if self.pending_pick_folder_frames > 0 {
            self.pending_pick_folder_frames -= 1;
            if self.pending_pick_folder_frames == 0 {
                self.spawn_pick_folder(ctx);
            } else {
                ctx.request_repaint();
            }
        }

        let tr = self.tr();
        if let Some(Some(folder)) = self.folder_pick_result.lock().ok().and_then(|mut g| g.take()) {
            let s_path = folder.to_string_lossy().into_owned();
            {
                let mut s = self.core.settings.lock().unwrap();
                s.dest_dir = s_path.clone();
                save_settings(&s);
            }
            sync_bridge_status(&self.core, &self.bridge_shared);
            self.status_toast = Some(tr.toast_folder_set(&s_path));
        }
        if let Some(Some(file)) = self.trim_pick_result.lock().ok().and_then(|mut g| g.take()) {
            self.open_local_trim(file, ctx);
        }
        if let Some(Some(file)) = self.hash_pick_result.lock().ok().and_then(|mut g| g.take()) {
            self.tab = NavTab::Probe;
            self.trigger_hash_file(file, ctx);
        }
        if let Some(msg) = self.async_toast.lock().ok().and_then(|mut g| g.take()) {
            self.status_toast = Some(msg);
        }

        let dropped_files = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(df) = dropped_files.into_iter().next() {
            if let Some(path) = df.path {
                if path.is_file() {
                    if is_trimmable_path(&path) {
                        self.open_local_trim(path, ctx);
                        self.tab = NavTab::Home;
                    } else {
                        let is_text_link = path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| matches!(e.to_ascii_lowercase().as_str(), "txt" | "url"))
                            .unwrap_or(false);
                        if is_text_link {
                            if let Ok(content) = std::fs::read_to_string(&path) {
                                if let Some(found) = content.split_whitespace().find_map(|tok| {
                                    let t = tok.trim().trim_start_matches("URL=");
                                    if t.starts_with("http://") || t.starts_with("https://") {
                                        Some(t.to_string())
                                    } else {
                                        None
                                    }
                                }) {
                                    self.url_input = found;
                                    self.tab = NavTab::Home;
                                    self.status_toast = Some(tr.toast_url_from_file().to_string());
                                }
                            }
                        } else {
                            self.tab = NavTab::Probe;
                            self.trigger_hash_file(path, ctx);
                        }
                    }
                }
            }
        }

        let auto_clip = self.core.settings.lock().unwrap().auto_clipboard;
        if auto_clip && self.last_clip_check.elapsed() >= std::time::Duration::from_millis(750) {
            self.last_clip_check = std::time::Instant::now();
            if self.clipboard.is_none() {
                self.clipboard = arboard::Clipboard::new().ok();
            }
            if let Some(cb) = self.clipboard.as_mut() {
                if let Ok(text) = cb.get_text() {
                    let t = text.trim();
                    if t != self.last_clip_text {
                        self.last_clip_text = t.to_string();
                        if t.starts_with("http://") || t.starts_with("https://") {
                            self.url_input = t.to_string();
                        }
                    }
                }
            }
        }

        if self.last_bridge_sync.elapsed() >= std::time::Duration::from_millis(150)
            || self.closing_started.is_some()
            || ctx.input(|i| i.viewport().close_requested())
        {
            self.last_bridge_sync = std::time::Instant::now();
            self.last_any_active = sync_bridge_status(&self.core, &self.bridge_shared);
        }
        let any_active = self.last_any_active;
        let trim_busy = self
            .local_trim
            .as_ref()
            .map(|p| p.busy.load(Ordering::Relaxed))
            .unwrap_or(false);
        let probe_loading = self
            .probe_state
            .lock()
            .map(|g| matches!(*g, ProbeState::Loading))
            .unwrap_or(false);
        let hash_loading = self
            .hash_state
            .lock()
            .map(|g| matches!(*g, HashState::Computing(_)))
            .unwrap_or(false);

        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if any_active || trim_busy || probe_loading || hash_loading || self.closing_started.is_some() {
            let delay = if is_minimized && self.closing_started.is_none() {
                500
            } else {
                100
            };
            ctx.request_repaint_after(std::time::Duration::from_millis(delay));
        } else if auto_clip {
            let delay = if is_minimized { 1500 } else { 750 };
            ctx.request_repaint_after(std::time::Duration::from_millis(delay));
        }

        if let Some(th) = self.tray_handles.as_ref() {
            th.sync_lang(tr.0);
        }

        if let Some(started_close) = self.closing_started {
            if !any_active || started_close.elapsed() >= std::time::Duration::from_millis(1800) {
                self.closing_started = None;
                self.force_closing = true;
                self.bridge_shared.quit_requested.store(true, Ordering::SeqCst);
                save_history(&self.core);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        } else if self.hide_to_tray {
            if ctx.input(|i| i.viewport().close_requested()) {
                save_history(&self.core);
            }
        } else if self.bridge_shared.quit_requested.load(Ordering::Relaxed)
            || ctx.input(|i| i.viewport().close_requested())
        {
            self.bridge_shared.quit_requested.store(true, Ordering::SeqCst);
            if !self.force_closing && any_active {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                pause_or_stop_active_for_exit(&self.core);
                self.closing_started = Some(std::time::Instant::now());
                self.status_toast = Some(tr.toast_saving_exit().to_string());
            } else {
                save_history(&self.core);
                if !ctx.input(|i| i.viewport().close_requested()) {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        handle_window_resize_edges(ctx);
        let full_rect = ctx.screen_rect();

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                paint_wallpaper_backdrop(ui.painter(), full_rect, self.bg_tex.as_ref());

                ui.painter().rect_stroke(
                    full_rect.shrink(0.5),
                    0.0_f32,
                    Stroke::new(1.0_f32, glass_border()),
                    egui::StrokeKind::Inside,
                );

                let titlebar_h = 48.0_f32;
                let (tb_rect, tb_resp) = ui.allocate_exact_size(
                    Vec2::new(full_rect.width(), titlebar_h),
                    egui::Sense::click_and_drag(),
                );
                if tb_resp.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if tb_resp.double_clicked() {
                    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                }

                let mut start_clicked = false;
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(tb_rect.shrink2(Vec2::new(12.0, 8.0))),
                    |ui| {
                        ui.horizontal_centered(|ui| {
                            if let Some(icon) = &self.icon_tex {
                                let (irec, _) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), egui::Sense::hover());
                                ui.painter().image(
                                    icon.id(),
                                    irec,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    WHITE,
                                );
                                ui.add_space(4.0);
                            }
                            ui.label(RichText::new("WarpDL").size(17.5).strong().color(TEXT_PRIMARY));
                            badge(ui, "v0.1", false);
                            ui.add_space(10.0);

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if window_ctrl_btn(ui, "×").clicked() {
                                    self.bridge_shared.quit_requested.store(true, Ordering::SeqCst);
                                    if any_active && self.closing_started.is_none() {
                                        pause_or_stop_active_for_exit(&self.core);
                                        self.closing_started = Some(std::time::Instant::now());
                                        self.status_toast = Some(tr.toast_saving_exit().to_string());
                                    } else {
                                        ctx.send_viewport_cmd(ViewportCommand::Close);
                                    }
                                }
                                let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                                if window_ctrl_btn(ui, if is_max { "❐" } else { "□" }).clicked() {
                                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                                }
                                if window_ctrl_btn(ui, "—").clicked() {
                                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                                }
                                if window_tray_btn(ui, tr.minimize_to_tray_tip()).clicked() {
                                    self.hide_to_tray = true;
                                    ctx.send_viewport_cmd(ViewportCommand::Close);
                                }
                                ui.add_space(8.0);
                                if primary_button(ui, tr.btn_download(), 88.0).clicked() {
                                    start_clicked = true;
                                }
                                ui.add_space(6.0);

                                let bar_w = ui.available_width().max(120.0);
                                egui::Frame::new()
                                    .fill(Color32::from_rgba_unmultiplied(12, 12, 12, 232))
                                    .stroke(Stroke::new(1.0_f32, glass_border()))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(10, 3))
                                    .show(ui, |ui| {
                                        ui.set_width((bar_w - 22.0).max(100.0));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button(tr.btn_paste()).clicked() {
                                                if self.clipboard.is_none() {
                                                    self.clipboard = arboard::Clipboard::new().ok();
                                                }
                                                if let Some(cb) = self.clipboard.as_mut() {
                                                    if let Ok(text) = cb.get_text() {
                                                        self.url_input = text.trim().to_string();
                                                    }
                                                }
                                            }
                                            let edit_w = ui.available_width().max(60.0);
                                            let edit = egui::TextEdit::singleline(&mut self.url_input)
                                                .frame(false)
                                                .hint_text(tr.url_hint())
                                                .desired_width(edit_w);
                                            let resp = ui.add(edit);
                                            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                                start_clicked = true;
                                            }
                                        });
                                    });
                            });
                        });
                    },
                );

                if start_clicked {
                    self.trigger_start(ctx);
                }

                ui.painter().line_segment(
                    [
                        pos2(full_rect.left() + 12.0, full_rect.top() + titlebar_h),
                        pos2(full_rect.right() - 12.0, full_rect.top() + titlebar_h),
                    ],
                    Stroke::new(1.0_f32, glass_border()),
                );

                let body_rect = Rect::from_min_max(
                    pos2(full_rect.left() + 12.0, full_rect.top() + titlebar_h + 10.0),
                    pos2(full_rect.right() - 12.0, full_rect.bottom() - 12.0),
                );

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(body_rect), |ui| {
                    let body_h = body_rect.height();
                    let sidebar_w = 186.0_f32;
                    let gap = 10.0_f32;
                    let content_w = (body_rect.width() - sidebar_w - gap).max(300.0);

                    let sidebar_rows: Vec<(u64, String, DownloadState)> = {
                        let items = self.core.items.lock().unwrap();
                        items
                            .iter()
                            .map(|it| {
                                let s = it.snapshot.lock().unwrap();
                                (it.id, s.filename.clone(), s.state.clone())
                            })
                            .collect()
                    };
                    let sel_id = *self.core.selected_id.lock().unwrap();

                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(sidebar_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                glass_card(ui, glass_sidebar(), 11, 9, |ui| {
                                    ui.set_min_height((body_h - 20.0).max(180.0));
                                    ui.set_width(sidebar_w - 20.0);

                                    if sidebar_nav_item(ui, tr.nav_home(), self.tab == NavTab::Home).clicked() {
                                        self.tab = NavTab::Home;
                                    }
                                    ui.add_space(2.0);
                                    if sidebar_nav_item(
                                        ui,
                                        &tr.nav_downloads(sidebar_rows.len()),
                                        self.tab == NavTab::Downloads,
                                    )
                                    .clicked()
                                    {
                                        self.tab = NavTab::Downloads;
                                    }
                                    ui.add_space(2.0);
                                    if sidebar_nav_item(ui, tr.nav_probe(), self.tab == NavTab::Probe).clicked() {
                                        self.tab = NavTab::Probe;
                                        if self.probe_url_input.is_empty() && !self.url_input.is_empty() {
                                            self.probe_url_input = self.url_input.clone();
                                        }
                                    }
                                    ui.add_space(2.0);
                                    if sidebar_nav_item(ui, tr.nav_settings(), self.tab == NavTab::Settings).clicked() {
                                        self.tab = NavTab::Settings;
                                    }

                                    ui.add_space(10.0);
                                    ui.separator();
                                    ui.add_space(6.0);
                                    ui.label(RichText::new(tr.recent_title()).size(12.0).color(TEXT_MUTED));
                                    ui.add_space(4.0);

                                    egui::ScrollArea::vertical()
                                        .max_height((ui.available_height() - 6.0).max(50.0))
                                        .show(ui, |ui| {
                                            if sidebar_rows.is_empty() {
                                                ui.label(RichText::new(tr.empty_label()).size(12.0).color(TEXT_DIM));
                                            }
                                            let mut clicked_id = None;
                                            for (id, fname, st) in &sidebar_rows {
                                                let selected = sel_id == Some(*id);
                                                let dot_col = match st {
                                                    DownloadState::Completed => WHITE,
                                                    DownloadState::Downloading => Color32::from_rgb(215, 215, 215),
                                                    _ => TEXT_DIM,
                                                };
                                                let row_fill = if selected {
                                                    Color32::from_rgba_unmultiplied(255, 255, 255, 18)
                                                } else {
                                                    Color32::TRANSPARENT
                                                };
                                                let r = egui::Frame::new()
                                                    .fill(row_fill)
                                                    .corner_radius(CornerRadius::same(7))
                                                    .inner_margin(egui::Margin::symmetric(7, 5))
                                                    .show(ui, |ui| {
                                                        ui.horizontal(|ui| {
                                                            let (drect, _) = ui.allocate_exact_size(Vec2::new(7.0, 7.0), egui::Sense::hover());
                                                            ui.painter().circle_filled(drect.center(), 3.0_f32, dot_col);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(fname)
                                                                        .size(12.5)
                                                                        .color(if selected { WHITE } else { TEXT_MUTED }),
                                                                )
                                                                .truncate(),
                                                            );
                                                        });
                                                    });
                                                if ui
                                                    .interact(
                                                        r.response.rect,
                                                        egui::Id::new(("sb_item", *id)),
                                                        egui::Sense::click(),
                                                    )
                                                    .clicked()
                                                {
                                                    clicked_id = Some(*id);
                                                }
                                            }
                                            if let Some(id) = clicked_id {
                                                *self.core.selected_id.lock().unwrap() = Some(id);
                                                self.tab = NavTab::Home;
                                            }
                                        });
                                });
                            },
                        );

                        ui.add_space(gap);

                        ui.allocate_ui_with_layout(
                            Vec2::new(content_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_height(body_h);
                                ui.set_max_width(content_w);

                                let mut clear_toast = false;
                                if let Some(msg) = &self.status_toast {
                                    glass_card(
                                        ui,
                                        Color32::from_rgba_unmultiplied(26, 26, 26, 235),
                                        10,
                                        10,
                                        |ui| {
                                            ui.set_width((content_w - 22.0).max(200.0));
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(msg).color(WHITE));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if ui.small_button("✕").clicked() {
                                                        clear_toast = true;
                                                    }
                                                });
                                            });
                                        },
                                    );
                                    ui.add_space(8.0);
                                }
                                if clear_toast {
                                    self.status_toast = None;
                                }

                                self.render_local_trim_panel(ui, content_w, ctx);

                                match self.tab {
                                    NavTab::Home => self.render_home(ui, content_w),
                                    NavTab::Downloads => self.render_downloads_list(ui, content_w),
                                    NavTab::Probe => self.render_probe_tab(ui, content_w),
                                    NavTab::Settings => self.render_settings_tab(ui, content_w),
                                }
                            },
                        );
                    });
                });
            });
    }
}

impl WarpDlApp {
    fn render_home(&mut self, ui: &mut egui::Ui, content_w: f32) {
        let inner_w = (content_w - 30.0).max(200.0);
        let mut settings = self.core.settings.lock().unwrap().clone();
        let tr = Tr(settings.lang);
        let mut settings_changed = false;

        glass_card(ui, glass_card_fill(), 11, 10, |ui| {
            ui.set_width(inner_w);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lbl = if self.show_quick_opts { tr.btn_hide() } else { tr.btn_options() };
                    if pill_button(ui, lbl, self.show_quick_opts).clicked() {
                        self.show_quick_opts = !self.show_quick_opts;
                    }
                    if pill_button(ui, tr.btn_open_folder(), false).clicked() {
                        let p = PathBuf::from(&settings.dest_dir);
                        let _ = std::fs::create_dir_all(&p);
                        let _ = Command::new("explorer").arg(&p).spawn();
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(tr.folder_summary(&settings.dest_dir, settings.threads))
                                .size(12.5)
                                .color(TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    });
                });
            });

            if self.show_quick_opts {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr.lbl_folder()).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if pill_button(ui, tr.btn_choose(), false).clicked() {
                            self.spawn_pick_folder(ui.ctx());
                        }
                        let edit_w = ui.available_width().max(100.0);
                        if ui
                            .add_sized([edit_w, 28.0], egui::TextEdit::singleline(&mut settings.dest_dir))
                            .changed()
                        {
                            settings_changed = true;
                        }
                    });
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr.lbl_threads()).color(TEXT_MUTED));
                    for &(t, label) in &[(8usize, "8"), (16usize, "16"), (32usize, "32"), (64usize, "64")] {
                        if pill_button(ui, label, settings.threads == t).clicked() {
                            settings.threads = t;
                            settings_changed = true;
                        }
                    }
                    if ui
                        .add(egui::Slider::new(&mut settings.threads, 1..=64).show_value(false))
                        .changed()
                    {
                        settings_changed = true;
                    }
                    ui.label(RichText::new(format!("{}", settings.threads)).strong().color(WHITE));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_sized(
                            [150.0, 26.0],
                            egui::TextEdit::singleline(&mut self.custom_name).hint_text(tr.name_hint()),
                        );
                        ui.label(RichText::new(tr.lbl_name()).color(TEXT_MUTED));
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr.lbl_trim()).color(TEXT_MUTED));
                    let r_dl_start = ui.add_sized(
                        [70.0, 24.0],
                        egui::TextEdit::singleline(&mut self.dl_trim_start).hint_text(tr.trim_from_hint()),
                    );
                    auto_format_timestamp_field(ui, &r_dl_start, &mut self.dl_trim_start);
                    ui.label(RichText::new("—").color(TEXT_DIM));
                    let r_dl_end = ui.add_sized(
                        [70.0, 24.0],
                        egui::TextEdit::singleline(&mut self.dl_trim_end).hint_text(tr.trim_to_hint()),
                    );
                    auto_format_timestamp_field(ui, &r_dl_end, &mut self.dl_trim_end);
                    if (!self.dl_trim_start.is_empty() || !self.dl_trim_end.is_empty())
                        && ui.small_button("✕").clicked()
                    {
                        self.dl_trim_start.clear();
                        self.dl_trim_end.clear();
                    }
                    ui.label(
                        RichText::new("MP4, M4A, MP3, WAV, HLS")
                            .size(11.5)
                            .color(TEXT_DIM),
                    );
                });
            }
        });

        if settings_changed {
            save_settings(&settings);
            *self.core.settings.lock().unwrap() = settings;
        }

        ui.add_space(10.0);

        let selected_id = {
            let sid = *self.core.selected_id.lock().unwrap();
            let items = self.core.items.lock().unwrap();
            sid.filter(|s| items.iter().any(|it| it.id == *s))
                .or_else(|| items.first().map(|it| it.id))
        };

        if let Some(item_id) = selected_id {
            self.render_featured_card(ui, item_id, content_w);
        } else {
            glass_card(ui, glass_card_fill(), 11, 14, |ui| {
                ui.set_width(inner_w);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr.ready_title()).strong().color(WHITE));
                    ui.label(
                        RichText::new(tr.ready_hint())
                            .color(TEXT_MUTED),
                    );
                });
            });
        }
    }

    fn render_featured_card(&mut self, ui: &mut egui::Ui, item_id: u64, content_w: f32) {
        let tr = self.tr();
        let inner_w = (content_w - 30.0).max(200.0);
        let mut action_pause = false;
        let mut action_resume = false;
        let mut action_cancel = false;
        let mut action_trim_path: Option<PathBuf> = None;
        let mut action_extract_audio = false;
        let mut action_drag_path: Option<PathBuf> = None;
        let mut toggle_chunks = false;

        let Some((snap, history, show_chunks, url)) = ({
            let items = self.core.items.lock().unwrap();
            items.iter().find(|it| it.id == item_id).map(|item| {
                let snap_clone = item.snapshot.lock().unwrap().clone();
                (
                    snap_clone,
                    item.speed_history.clone(),
                    item.show_chunks,
                    item.url.clone(),
                )
            })
        }) else {
            return;
        };

        let frac = match snap.total_size {
            Some(tot) if tot > 0 => (snap.downloaded_bytes as f32 / tot as f32).clamp(0.0, 1.0),
            _ => 0.0,
        };
        let is_done = matches!(snap.state, DownloadState::Completed);

        glass_card(ui, glass_card_fill(), 11, 14, |ui| {
            ui.set_width(inner_w);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match &snap.state {
                        DownloadState::Downloading | DownloadState::Probing | DownloadState::Queued => {
                            if pill_button(ui, tr.btn_cancel(), false).clicked() {
                                action_cancel = true;
                            }
                            if snap.supports_ranges && pill_button(ui, tr.btn_pause(), false).clicked() {
                                action_pause = true;
                            }
                        }
                        DownloadState::Paused | DownloadState::Failed(_) => {
                            if primary_button(ui, tr.btn_resume(), 110.0).clicked() {
                                action_resume = true;
                            }
                        }
                        DownloadState::Completed => {
                            if let Some(out) = &snap.output_path {
                                if primary_button(ui, tr.btn_open_in_folder(), 130.0).clicked() {
                                    open_in_explorer_select(out);
                                }
                                if out.is_file() && drag_pill_button(ui, tr.btn_drag()).drag_started() {
                                    action_drag_path = Some(out.clone());
                                }
                                if is_video_extractable_path(out) && pill_button(ui, tr.btn_audio_m4a(), false).clicked() {
                                    action_extract_audio = true;
                                }
                                if is_trimmable_path(out) && pill_button(ui, tr.btn_trim(), false).clicked() {
                                    action_trim_path = Some(out.clone());
                                }
                            }
                        }
                        DownloadState::Cancelled => {}
                    }

                    match &snap.state {
                        DownloadState::Probing => badge(ui, tr.st_probing(), false),
                        DownloadState::Queued => badge(ui, tr.st_queued(), false),
                        DownloadState::Paused => badge(ui, tr.st_paused(), false),
                        DownloadState::Completed => badge(ui, tr.st_completed(), true),
                        DownloadState::Cancelled => badge(ui, tr.st_cancelled(), false),
                        DownloadState::Failed(_) => badge(ui, tr.st_failed(), false),
                        DownloadState::Downloading => {}
                    }
                    if snap.supports_ranges {
                        badge(ui, &format!("{}x", snap.chunk_progress.len().max(1)), false);
                    } else if matches!(snap.state, DownloadState::Downloading | DownloadState::Completed) {
                        badge(ui, "1x", false);
                    }

                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&snap.filename)
                                    .size(17.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            )
                            .truncate(),
                        );
                    });
                });
            });

            ui.add(egui::Label::new(RichText::new(&url).size(11.5).color(TEXT_DIM)).truncate());
            ui.add_space(8.0);
            paint_progress_bar(ui, frac);
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                let size_line = match snap.total_size {
                    Some(tot) => tr.size_of(snap.downloaded_bytes, tot, frac),
                    None => fmt_bytes(tr.0, snap.downloaded_bytes),
                };
                ui.label(RichText::new(size_line).strong().color(TEXT_PRIMARY));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let eta_text = if is_done {
                        if snap.elapsed_secs >= 0.05 {
                            tr.done_in(snap.elapsed_secs)
                        } else {
                            tr.done_short().to_string()
                        }
                    } else if let Some(tot) = snap.total_size {
                        if snap.speed_bps > 1024.0 && tot > snap.downloaded_bytes {
                            let eta = ((tot - snap.downloaded_bytes) as f64 * 8.0) / snap.speed_bps;
                            tr.eta_left(eta)
                        } else {
                            tr.estimating().to_string()
                        }
                    } else {
                        String::new()
                    };
                    if !eta_text.is_empty() {
                        ui.label(RichText::new(eta_text).size(12.5).color(TEXT_MUTED));
                    }
                });
            });

            if let DownloadState::Failed(err) = &snap.state {
                ui.add_space(4.0);
                ui.label(RichText::new(tr.err_prefix(err)).size(12.5).color(WHITE));
            }

            ui.add_space(8.0);

            glass_card(ui, glass_inner(), 9, 10, |ui| {
                ui.set_width((inner_w - 22.0).max(160.0));
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(225.0, 64.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            let mbps = snap.speed_bps / 1_000_000.0;
                            let mbs = snap.speed_bps / 8.0 / 1_048_576.0;
                            let peak_mbs = snap.peak_bps / 8.0 / 1_048_576.0;
                            let peak_mbps = snap.peak_bps / 1_000_000.0;
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(tr.lbl_speed()).size(12.5).color(TEXT_MUTED));
                                ui.label(
                                    RichText::new(tr.speed_fmt(mbs, mbps))
                                        .strong()
                                        .color(WHITE),
                                );
                            });
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(tr.lbl_peak()).size(12.5).color(TEXT_MUTED));
                                ui.label(
                                    RichText::new(tr.speed_fmt(peak_mbs, peak_mbps))
                                        .size(12.5)
                                        .color(TEXT_PRIMARY),
                                );
                            });
                            if snap.chunk_progress.len() > 1 {
                                ui.add_space(3.0);
                                let lbl = if show_chunks { tr.hide_chunks() } else { tr.show_chunks() };
                                if ui.small_button(lbl).clicked() {
                                    toggle_chunks = true;
                                }
                            }
                        },
                    );
                    ui.add_space(8.0);
                    paint_speed_bars(ui, &history, MAX_GRAPH_POINTS);
                });
            });

            if show_chunks && snap.chunk_progress.len() > 1 {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let cols = snap.chunk_progress.len().min(16);
                    let bar_w = ((ui.available_width() - (cols as f32 * 5.0)) / cols as f32).max(14.0);
                    for (done, tot) in &snap.chunk_progress {
                        let f = if *tot > 0 { (*done as f32 / *tot as f32).clamp(0.0, 1.0) } else { 0.0 };
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 5.0), egui::Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(rect, 2.5_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 22));
                        let fill_rect = egui::Rect::from_min_size(
                            rect.min,
                            Vec2::new(rect.width() * f, rect.height()),
                        );
                        p.rect_filled(
                            fill_rect,
                            2.5_f32,
                            if f >= 0.999 {
                                WHITE
                            } else {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 175)
                            },
                        );
                    }
                });
            }
        });

        if toggle_chunks {
            let mut items = self.core.items.lock().unwrap();
            if let Some(it) = items.iter_mut().find(|it| it.id == item_id) {
                it.show_chunks = !it.show_chunks;
            }
        }
        if action_pause {
            let items = self.core.items.lock().unwrap();
            if let Some(it) = items.iter().find(|it| it.id == item_id) {
                let _ = it.control_tx.send(ControlSignal::Pause);
            }
        }
        if action_cancel {
            cancel_download_by_id(&self.core, item_id);
        }
        if action_resume {
            self.resume_item(item_id, ui.ctx());
        }
        if let Some(p) = action_trim_path {
            self.open_local_trim(p, ui.ctx());
        }
        if action_extract_audio {
            self.status_toast = Some(tr.toast_extracting_audio().to_string());
            spawn_extract_audio_for_item(
                &self.rt,
                &self.core,
                &self.bridge_shared,
                item_id,
                Some(Arc::clone(&self.async_toast)),
            );
        }
        if let Some(drag_p) = action_drag_path {
            if let Err(e) = win_drag::start_native_file_drag(&drag_p) {
                self.status_toast = Some(e);
            }
        }
    }

    fn render_downloads_list(&mut self, ui: &mut egui::Ui, content_w: f32) {
        let tr = self.tr();
        let inner_w = (content_w - 30.0).max(200.0);
        let mut action_pause: Option<u64> = None;
        let mut action_resume: Option<u64> = None;
        let mut action_cancel: Option<u64> = None;
        let mut action_remove: Option<u64> = None;
        let mut action_trim: Option<PathBuf> = None;
        let mut action_extract_id: Option<u64> = None;
        let mut action_drag_path: Option<PathBuf> = None;
        let mut pick_local_trim = false;

        struct RowSummary {
            id: u64,
            filename: String,
            state: DownloadState,
            downloaded_bytes: u64,
            total_size: Option<u64>,
            speed_bps: f64,
            supports_ranges: bool,
            output_path: Option<PathBuf>,
        }

        let rows: Vec<RowSummary> = {
            let items = self.core.items.lock().unwrap();
            items
                .iter()
                .map(|it| {
                    let s = it.snapshot.lock().unwrap();
                    RowSummary {
                        id: it.id,
                        filename: s.filename.clone(),
                        state: s.state.clone(),
                        downloaded_bytes: s.downloaded_bytes,
                        total_size: s.total_size,
                        speed_bps: s.speed_bps,
                        supports_ranges: s.supports_ranges,
                        output_path: s.output_path.clone(),
                    }
                })
                .collect()
        };

        let mut clear_finished = false;
        let has_finished = rows.iter().any(|r| {
            matches!(
                r.state,
                DownloadState::Completed | DownloadState::Cancelled | DownloadState::Failed(_)
            )
        });

        egui::ScrollArea::vertical().show(ui, |ui| {
            if rows.is_empty() {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if pill_button(ui, tr.btn_trim_file(), false).clicked() {
                            pick_local_trim = true;
                        }
                    });
                });
                ui.add_space(6.0);
                glass_card(ui, glass_card_fill(), 11, 18, |ui| {
                    ui.set_width(inner_w);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(tr.empty_downloads()).color(TEXT_MUTED));
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if has_finished && pill_button(ui, tr.btn_clear_finished(), false).clicked() {
                            clear_finished = true;
                        }
                        if pill_button(ui, tr.btn_trim_file(), false).clicked() {
                            pick_local_trim = true;
                        }
                    });
                });
                ui.add_space(6.0);
            }

            for snap in rows.into_iter() {
                let item_id = snap.id;
                let frac = match snap.total_size {
                    Some(t) if t > 0 => (snap.downloaded_bytes as f32 / t as f32).clamp(0.0, 1.0),
                    _ => 0.0,
                };

                glass_card(ui, glass_card_fill(), 11, 12, |ui| {
                    ui.set_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            match &snap.state {
                                DownloadState::Downloading | DownloadState::Probing | DownloadState::Queued => {
                                    if pill_button(ui, tr.btn_cancel(), false).clicked() {
                                        action_cancel = Some(item_id);
                                    }
                                    if snap.supports_ranges && pill_button(ui, tr.btn_pause(), false).clicked() {
                                        action_pause = Some(item_id);
                                    }
                                }
                                DownloadState::Paused | DownloadState::Failed(_) => {
                                    if pill_button(ui, tr.btn_remove(), false).clicked() {
                                        action_remove = Some(item_id);
                                    }
                                    if pill_button(ui, tr.btn_resume(), true).clicked() {
                                        action_resume = Some(item_id);
                                    }
                                }
                                DownloadState::Completed => {
                                    if pill_button(ui, tr.btn_remove(), false).clicked() {
                                        action_remove = Some(item_id);
                                    }
                                    if let Some(out) = &snap.output_path {
                                        if out.is_file() && drag_pill_button(ui, "⋮⋮").drag_started() {
                                            action_drag_path = Some(out.clone());
                                        }
                                        if is_video_extractable_path(out) && pill_button(ui, "M4A", false).clicked() {
                                            action_extract_id = Some(item_id);
                                        }
                                        if is_trimmable_path(out) && pill_button(ui, tr.btn_trim(), false).clicked() {
                                            action_trim = Some(out.clone());
                                        }
                                        if pill_button(ui, tr.btn_open(), true).clicked() {
                                            open_in_explorer_select(out);
                                        }
                                    }
                                }
                                DownloadState::Cancelled => {
                                    if pill_button(ui, tr.btn_remove(), false).clicked() {
                                        action_remove = Some(item_id);
                                    }
                                }
                            }

                            let mbs = snap.speed_bps / 8.0 / 1_048_576.0;
                            if matches!(snap.state, DownloadState::Downloading) {
                                badge(ui, &tr.speed_short(mbs), false);
                            } else if matches!(snap.state, DownloadState::Queued) {
                                badge(ui, tr.st_queued(), false);
                            } else if matches!(snap.state, DownloadState::Completed) {
                                badge(ui, tr.st_completed(), true);
                            } else if matches!(snap.state, DownloadState::Paused) {
                                badge(ui, tr.st_paused(), false);
                            } else if matches!(snap.state, DownloadState::Failed(_)) {
                                badge(ui, tr.st_failed(), false);
                            }

                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(&snap.filename)
                                                .size(14.5)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                    )
                                    .clicked()
                                {
                                    *self.core.selected_id.lock().unwrap() = Some(item_id);
                                    self.tab = NavTab::Home;
                                }
                            });
                        });
                    });

                    ui.add_space(6.0);
                    paint_progress_bar(ui, frac);
                    ui.add_space(4.0);
                    let mut size_txt = match snap.total_size {
                        Some(t) => tr.size_of(snap.downloaded_bytes, t, frac),
                        None => fmt_bytes(tr.0, snap.downloaded_bytes),
                    };
                    if matches!(snap.state, DownloadState::Downloading) {
                        if let Some(t) = snap.total_size {
                            if snap.speed_bps > 1024.0 && t > snap.downloaded_bytes {
                                let eta = ((t - snap.downloaded_bytes) as f64 * 8.0) / snap.speed_bps;
                                size_txt.push_str(&tr.eta_list_left(eta));
                            }
                        }
                    }
                    ui.label(RichText::new(size_txt).size(12.0).color(TEXT_MUTED));
                });
                ui.add_space(8.0);
            }
        });

        if let Some(id) = action_pause {
            let items = self.core.items.lock().unwrap();
            if let Some(it) = items.iter().find(|it| it.id == id) {
                let _ = it.control_tx.send(ControlSignal::Pause);
            }
        }
        if let Some(id) = action_cancel {
            cancel_download_by_id(&self.core, id);
        }
        if let Some(id) = action_resume {
            self.resume_item(id, ui.ctx());
        }
        if let Some(id) = action_remove {
            remove_download_by_id(&self.core, id);
        }
        if clear_finished {
            clear_finished_downloads(&self.core);
        }
        if let Some(p) = action_trim {
            self.open_local_trim(p, ui.ctx());
        } else if pick_local_trim {
            self.spawn_pick_trim_file(ui.ctx());
        }
        if let Some(eid) = action_extract_id {
            self.status_toast = Some(tr.toast_extracting_audio().to_string());
            spawn_extract_audio_for_item(
                &self.rt,
                &self.core,
                &self.bridge_shared,
                eid,
                Some(Arc::clone(&self.async_toast)),
            );
        }
        if let Some(dp) = action_drag_path {
            if let Err(e) = win_drag::start_native_file_drag(&dp) {
                self.status_toast = Some(e);
            }
        }
    }

    fn render_probe_tab(&mut self, ui: &mut egui::Ui, content_w: f32) {
        let tr = self.tr();
        let inner_w = (content_w - 30.0).max(200.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
        glass_card(ui, glass_card_fill(), 11, 14, |ui| {
            ui.set_width(inner_w);
            ui.label(
                RichText::new(tr.probe_title())
                    .size(16.5)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr.probe_desc())
                    .size(12.5)
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, tr.btn_probe(), 110.0).clicked() {
                        self.trigger_probe(self.probe_url_input.clone(), ui.ctx());
                    }
                    let w = ui.available_width().max(120.0);
                    let resp = ui.add_sized(
                        [w, 30.0],
                        egui::TextEdit::singleline(&mut self.probe_url_input)
                            .hint_text("https://..."),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        self.trigger_probe(self.probe_url_input.clone(), ui.ctx());
                    }
                });
            });

            ui.add_space(12.0);
            let st = self.probe_state.lock().unwrap().clone();
            match st {
                ProbeState::Idle => {
                    ui.label(RichText::new(tr.probe_idle()).color(TEXT_MUTED));
                }
                ProbeState::Loading => {
                    ui.label(RichText::new(tr.probe_loading()).color(WHITE));
                }
                ProbeState::Error(e) => {
                    ui.label(RichText::new(tr.err_prefix(&e)).color(WHITE));
                }
                ProbeState::Ready(p) => {
                    glass_card(ui, glass_inner(), 9, 12, |ui| {
                        ui.set_width((inner_w - 26.0).max(160.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr.probe_filename()).color(TEXT_MUTED));
                            ui.label(RichText::new(&p.filename).strong().color(TEXT_PRIMARY));
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr.probe_size()).color(TEXT_MUTED));
                            let sz = p
                                .total_size
                                .map(|b| fmt_bytes(tr.0, b))
                                .unwrap_or_else(|| tr.probe_unknown_size().to_string());
                            ui.label(RichText::new(sz).strong().color(TEXT_PRIMARY));
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr.probe_accel()).color(TEXT_MUTED));
                            if p.supports_ranges {
                                badge(ui, tr.probe_ranges_yes(), true);
                            } else {
                                badge(ui, tr.probe_ranges_no(), false);
                            }
                        });
                        ui.add_space(8.0);
                        if primary_button(ui, tr.btn_download_this(), 160.0).clicked() {
                            self.url_input = p.final_url.clone();
                            let (dir, threads) = {
                                let s = self.core.settings.lock().unwrap();
                                (PathBuf::from(&s.dest_dir), s.threads)
                            };
                            self.start_download(
                                ui.ctx(),
                                p.final_url,
                                dir,
                                threads,
                                Some(p.filename),
                                RequestHeaders::default(),
                                None,
                            );
                        }
                    });
                }
            }
        });

        ui.add_space(10.0);

        let last_completed_path: Option<PathBuf> = {
            let items = self.core.items.lock().unwrap();
            items.iter().find_map(|it| {
                let s = it.snapshot.lock().unwrap();
                if matches!(s.state, DownloadState::Completed) {
                    s.output_path.clone().filter(|p| p.is_file())
                } else {
                    None
                }
            })
        };

        glass_card(ui, glass_card_fill(), 11, 14, |ui| {
            ui.set_width(inner_w);
            ui.label(
                RichText::new(tr.hash_title())
                    .size(16.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr.hash_desc())
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if pill_button(ui, tr.btn_pick_file(), false).clicked() {
                    self.spawn_pick_hash_file(ui.ctx());
                }
                if let Some(lp) = last_completed_path {
                    if pill_button(ui, tr.btn_last_downloaded(), false).clicked() {
                        self.trigger_hash_file(lp, ui.ctx());
                    }
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr.lbl_expected_hash()).color(TEXT_MUTED));
                let w = ui.available_width().max(120.0);
                ui.add_sized(
                    [w, 28.0],
                    egui::TextEdit::singleline(&mut self.hash_expected_input)
                        .hint_text(tr.expected_hash_hint()),
                );
            });
            ui.add_space(10.0);
            let hstate = self.hash_state.lock().unwrap().clone();
            match hstate {
                HashState::Idle => {
                    ui.label(RichText::new(tr.hash_no_file()).size(12.0).color(TEXT_DIM));
                }
                HashState::Computing(name) => {
                    ui.label(RichText::new(tr.hash_computing(&name)).color(WHITE));
                }
                HashState::Error(err) => {
                    ui.label(RichText::new(tr.err_prefix(&err)).color(WHITE));
                }
                HashState::Ready { filename, size, hex } => {
                    glass_card(ui, glass_inner(), 9, 12, |ui| {
                        ui.set_width((inner_w - 26.0).max(160.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&filename).strong().color(TEXT_PRIMARY));
                            ui.label(RichText::new(format!("· {}", fmt_bytes(tr.0, size))).size(12.0).color(TEXT_MUTED));
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if pill_button(ui, tr.btn_copy(), false).clicked() {
                                    if self.clipboard.is_none() {
                                        self.clipboard = arboard::Clipboard::new().ok();
                                    }
                                    if let Some(cb) = self.clipboard.as_mut() {
                                        let _ = cb.set_text(hex.clone());
                                        self.status_toast = Some(tr.hash_copied().to_string());
                                    }
                                }
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(&hex)
                                            .monospace()
                                            .size(11.5)
                                            .color(WHITE),
                                    );
                                });
                            });
                        });
                        let exp_clean: String = self
                            .hash_expected_input
                            .chars()
                            .filter(|c| !c.is_whitespace())
                            .collect::<String>()
                            .to_ascii_lowercase();
                        if !exp_clean.is_empty() {
                            ui.add_space(6.0);
                            if exp_clean == hex {
                                badge(ui, tr.hash_match(), true);
                            } else {
                                badge(ui, tr.hash_mismatch(), false);
                            }
                        }
                    });
                }
            }
        });
        });
    }

    fn render_settings_tab(&mut self, ui: &mut egui::Ui, content_w: f32) {
        let inner_w = (content_w - 30.0).max(200.0);
        let mut settings = self.core.settings.lock().unwrap().clone();
        let tr = Tr(settings.lang);
        let mut changed = false;

        glass_card(ui, glass_card_fill(), 11, 14, |ui| {
            ui.set_width(inner_w);
            ui.label(
                RichText::new(tr.settings_title())
                    .size(16.5)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr.lbl_language()).color(TEXT_MUTED));
                for lang_opt in Lang::ALL {
                    if pill_button(ui, lang_opt.label(), settings.lang == lang_opt).clicked()
                        && settings.lang != lang_opt
                    {
                        settings.lang = lang_opt;
                        changed = true;
                    }
                }
            });
            ui.add_space(8.0);
            if ui
                .checkbox(
                    &mut settings.auto_sort,
                    tr.chk_auto_sort(),
                )
                .changed()
            {
                changed = true;
            }
            ui.label(
                RichText::new(tr.auto_sort_desc())
                    .size(12.0)
                    .color(TEXT_MUTED),
            );

            ui.add_space(10.0);

            ui.label(RichText::new(tr.lbl_default_dir()).color(TEXT_MUTED));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pill_button(ui, tr.btn_open(), false).clicked() {
                        let base = PathBuf::from(&settings.dest_dir);
                        let p = if settings.auto_sort {
                            warpdl_core::warpdl_root_dir(&base)
                        } else {
                            base
                        };
                        let _ = std::fs::create_dir_all(&p);
                        let _ = Command::new("explorer").arg(&p).spawn();
                    }
                    if pill_button(ui, tr.btn_choose(), false).clicked() {
                        self.spawn_pick_folder(ui.ctx());
                    }
                    let w = ui.available_width().max(120.0);
                    if ui
                        .add_sized([w, 28.0], egui::TextEdit::singleline(&mut settings.dest_dir))
                        .changed()
                    {
                        changed = true;
                    }
                });
            });

            ui.add_space(10.0);
            ui.label(
                RichText::new(tr.lbl_default_threads(settings.threads))
                    .color(TEXT_MUTED),
            );
            ui.add_space(4.0);
            if ui
                .add(egui::Slider::new(&mut settings.threads, 1..=64))
                .changed()
            {
                changed = true;
            }

            ui.add_space(8.0);
            ui.label(
                RichText::new(tr.lbl_max_concurrent(settings.max_concurrent))
                    .color(TEXT_MUTED),
            );
            ui.add_space(4.0);
            if ui
                .add(egui::Slider::new(&mut settings.max_concurrent, 1..=8))
                .changed()
            {
                changed = true;
            }

            ui.add_space(8.0);
            if ui
                .checkbox(
                    &mut self.autostart_enabled,
                    tr.chk_autostart(),
                )
                .changed()
            {
                set_autostart(self.autostart_enabled);
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr.browser_title())
                        .size(15.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(8.0);
                if self.bridge_online.load(Ordering::Relaxed) {
                    badge(ui, &tr.bridge_active(BRIDGE_PORT), true);
                } else {
                    badge(ui, tr.bridge_busy(), false);
                }
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(tr.browser_desc())
                .size(12.5)
                .color(TEXT_MUTED),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if pill_button(ui, tr.btn_open_ext(), false).clicked() {
                    if let Some(ext_dir) = extension_folder_path() {
                        let _ = Command::new("explorer").arg(ext_dir).spawn();
                    }
                }
                if pill_button(ui, tr.btn_copy_ext(), false).clicked() {
                    if let Some(ext_dir) = extension_folder_path() {
                        if self.clipboard.is_none() {
                            self.clipboard = arboard::Clipboard::new().ok();
                        }
                        if let Some(cb) = self.clipboard.as_mut() {
                            let _ = cb.set_text(ext_dir.to_string_lossy().into_owned());
                            self.status_toast = Some(tr.ext_copied().to_string());
                        }
                    }
                }
            });

            ui.add_space(8.0);
            if ui
                .checkbox(
                    &mut settings.auto_clipboard,
                    tr.chk_auto_clipboard(),
                )
                .changed()
            {
                changed = true;
            }
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("WarpDL v{}", env!("CARGO_PKG_VERSION")))
                    .size(11.5)
                    .color(TEXT_DIM),
            );
        });

        if changed {
            let next_lang = settings.lang;
            save_settings(&settings);
            *self.core.settings.lock().unwrap() = settings;
            sync_bridge_status(&self.core, &self.bridge_shared);
            if let Some(th) = self.tray_handles.as_ref() {
                th.sync_lang(next_lang);
            }
        }
    }
}

fn extension_folder_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let parent = exe.parent()?;
    let direct = parent.join("WarpDL-Extension");
    if direct.exists() {
        return Some(direct);
    }
    let upper = parent.parent()?.parent()?.parent()?.join("WarpDL-Extension");
    if upper.exists() {
        return Some(upper);
    }
    Some(direct)
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn window_ctrl_btn(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let size = Vec2::new(28.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 32)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(14.5),
        WHITE,
    );
    resp
}

fn window_tray_btn(ui: &mut egui::Ui, tooltip: &str) -> egui::Response {
    let size = Vec2::new(28.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 32)
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(7), fill);

    let c = rect.center();
    let stroke = Stroke::new(1.6_f32, WHITE);
    p.line_segment([pos2(c.x, c.y - 5.0), pos2(c.x, c.y + 4.5)], stroke);
    p.line_segment([pos2(c.x - 4.0, c.y + 0.5), pos2(c.x, c.y + 4.5)], stroke);
    p.line_segment([pos2(c.x + 4.0, c.y + 0.5), pos2(c.x, c.y + 4.5)], stroke);

    resp.on_hover_text(tooltip)
}

fn handle_window_resize_edges(ctx: &egui::Context) {
    let rect = ctx.screen_rect();
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    let pressed = ctx.input(|i| i.pointer.primary_pressed());
    let margin = 6.0_f32;

    if let Some(pos) = pointer {
        let left = pos.x - rect.left() < margin;
        let right = rect.right() - pos.x < margin;
        let top = pos.y - rect.top() < margin;
        let bottom = rect.bottom() - pos.y < margin;

        let dir = match (left, right, top, bottom) {
            (true, false, true, false) => Some(ResizeDirection::NorthWest),
            (false, true, true, false) => Some(ResizeDirection::NorthEast),
            (true, false, false, true) => Some(ResizeDirection::SouthWest),
            (false, true, false, true) => Some(ResizeDirection::SouthEast),
            (true, false, false, false) => Some(ResizeDirection::West),
            (false, true, false, false) => Some(ResizeDirection::East),
            (false, false, true, false) => Some(ResizeDirection::North),
            (false, false, false, true) => Some(ResizeDirection::South),
            _ => None,
        };

        if let Some(d) = dir {
            let icon = match d {
                ResizeDirection::North | ResizeDirection::South => egui::CursorIcon::ResizeVertical,
                ResizeDirection::East | ResizeDirection::West => egui::CursorIcon::ResizeHorizontal,
                ResizeDirection::NorthWest | ResizeDirection::SouthEast => egui::CursorIcon::ResizeNwSe,
                ResizeDirection::NorthEast | ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
            };
            ctx.set_cursor_icon(icon);
            if pressed {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }
    }
}

#[cfg(windows)]
fn shell_open_and_select(win_path: &str) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "shell32")]
    extern "system" {
        fn ILCreateFromPathW(psz_path: *const u16) -> *mut c_void;
        fn SHOpenFolderAndSelectItems(
            pidl_folder: *const c_void,
            cidl: u32,
            apidl: *const *const c_void,
            dw_flags: u32,
        ) -> i32;
        fn ILFree(pidl: *mut c_void);
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
    }

    let wide: Vec<u16> = std::ffi::OsStr::new(win_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null_mut(), 0x2);
        let pidl = ILCreateFromPathW(wide.as_ptr());
        if pidl.is_null() {
            if co_hr >= 0 {
                CoUninitialize();
            }
            return false;
        }
        let hr = SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0);
        ILFree(pidl);
        if co_hr >= 0 {
            CoUninitialize();
        }
        hr >= 0
    }
}

pub(crate) fn open_in_explorer_select(path: &Path) {
    let normalized = path
        .to_string_lossy()
        .replace('/', "\\");
    let clean = normalized
        .strip_prefix(r"\\?\")
        .unwrap_or(&normalized)
        .to_string();

    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            use std::os::windows::process::CommandExt;
            let clean_path = Path::new(&clean);
            if clean_path.is_file() {
                if shell_open_and_select(&clean) {
                    return;
                }
                let escaped = clean.replace('"', "");
                let _ = Command::new("explorer.exe")
                    .raw_arg(format!("/select,\"{escaped}\""))
                    .spawn();
                return;
            }
            if let Some(parent) = clean_path.parent() {
                if parent.is_dir() {
                    let _ = Command::new("explorer.exe").arg(parent).spawn();
                    return;
                }
            }
            if clean_path.is_dir() {
                let _ = Command::new("explorer.exe").arg(clean_path).spawn();
            }
        });
    }

    #[cfg(not(windows))]
    {
        let arg = format!("/select,{clean}");
        let _ = Command::new("explorer").arg(arg).spawn();
    }
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "sf_pro".to_owned(),
        Arc::new(FontData::from_static(APPLE_SF_FONT_BYTES)),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "sf_pro".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "sf_pro".to_owned());

    if let Ok(segoe_bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe_ui".to_owned(),
            Arc::new(FontData::from_owned(segoe_bytes)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(1, "segoe_ui".to_owned());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(1, "segoe_ui".to_owned());
    }

    ctx.set_fonts(fonts);
}

fn apply_monochrome_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(13.5));
    style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
    style.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
    style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(17.5));

    let visuals = &mut style.visuals;
    *visuals = egui::Visuals::dark();
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(215, 215, 215));
    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(32, 32, 32, 230);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, glass_border());
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(225, 225, 225));
    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(48, 48, 48, 240);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 95));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, WHITE);
    visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(64, 64, 64, 245);
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 65);
    visuals.selection.stroke = Stroke::new(1.0_f32, WHITE);
    visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(12, 12, 12, 238);
    ctx.set_style(style);
}

fn spawn_background_services(
    rt: &Arc<Runtime>,
    core: &Arc<AppCore>,
    bridge_shared: &Arc<BridgeShared>,
    bridge_online: &Arc<AtomicBool>,
    pending_pick_folder: &Arc<AtomicBool>,
) {
    let bs = Arc::clone(bridge_shared);
    let bo = Arc::clone(bridge_online);
    rt.spawn(async move {
        run_bridge_server(bs, bo).await;
    });

    let bg_rt = Arc::clone(rt);
    let bg_core = Arc::clone(core);
    let bg_bs = Arc::clone(bridge_shared);
    let bg_pick = Arc::clone(pending_pick_folder);
    rt.spawn(async move {
        let mut last_any_active = sync_bridge_status(&bg_core, &bg_bs);
        loop {
            if last_any_active {
                tokio::select! {
                    _ = bg_bs.cmd_notify.notified() => {}
                    _ = tokio::time::sleep(std::time::Duration::from_millis(450)) => {}
                }
            } else {
                bg_bs.cmd_notify.notified().await;
            }

            let mut cmds = Vec::new();
            if let Ok(mut q) = bg_bs.commands.lock() {
                while let Some(c) = q.pop_front() {
                    cmds.push(c);
                }
            }
            for cmd in cmds {
                match cmd {
                    BridgeCommand::AddDownload(req) => {
                        let req = *req;
                        let (default_dir, threads, auto_sort) = {
                            let s = bg_core.settings.lock().unwrap();
                            (s.dest_dir.clone(), s.threads, s.auto_sort)
                        };
                        let dir = req
                            .dest_dir
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(PathBuf::from)
                            .unwrap_or_else(|| PathBuf::from(default_dir));
                        let headers = RequestHeaders {
                            referer: req.referer,
                            cookie: req.cookie,
                            user_agent: req.user_agent,
                        };
                        let trim = build_trim_from_opts(req.trim_start, req.trim_end);
                        let meta = MediaMetadata {
                            title: req.meta_title.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                            artist: req.meta_artist.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                            album: req.meta_album.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                            cover_url: req.cover_url.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                        };
                        let _ = spawn_download_task(
                            &bg_rt,
                            &bg_core,
                            &bg_bs,
                            SpawnRequest {
                                url: req.url,
                                secondary_url: req.audio_url,
                                dest_dir: dir,
                                threads,
                                custom_name: req
                                    .filename
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty()),
                                extra_headers: headers,
                                trim,
                                auto_sort,
                                subfolder: req
                                    .subfolder
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty()),
                                metadata: if meta.is_empty() { None } else { Some(meta) },
                            },
                        );
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::CancelDownload(id) => {
                        cancel_download_by_id(&bg_core, id);
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::PauseDownload(id) => {
                        if let Ok(items) = bg_core.items.lock() {
                            if let Some(it) = items.iter().find(|it| it.id == id) {
                                let _ = it.control_tx.send(ControlSignal::Pause);
                            }
                        }
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::ResumeDownload(id) => {
                        resume_download_by_id(&bg_rt, &bg_core, &bg_bs, id);
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::RemoveDownload(id) => {
                        remove_download_by_id(&bg_core, id);
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::ExtractAudio(id) => {
                        spawn_extract_audio_for_item(&bg_rt, &bg_core, &bg_bs, id, None);
                    }
                    BridgeCommand::ClearFinished => {
                        clear_finished_downloads(&bg_core);
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::SetDestDir(dir) => {
                        let mut s = bg_core.settings.lock().unwrap();
                        s.dest_dir = dir;
                        save_settings(&s);
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::SetThreads(th) => {
                        let mut s = bg_core.settings.lock().unwrap();
                        s.threads = th;
                        save_settings(&s);
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::SetAutoSort(val) => {
                        let mut s = bg_core.settings.lock().unwrap();
                        s.auto_sort = val;
                        save_settings(&s);
                        bg_bs.request_repaint_if_open();
                    }
                    BridgeCommand::SetLang(code) => {
                        if let Some(lang) = Lang::from_code(&code) {
                            let mut s = bg_core.settings.lock().unwrap();
                            s.lang = lang;
                            save_settings(&s);
                            if bg_bs.hwnd.load(Ordering::Relaxed) != 0 {
                                bg_bs.request_repaint_if_open();
                            } else {
                                post_wake_native(bg_bs.wake_hwnd.load(Ordering::Relaxed));
                            }
                        }
                    }
                    BridgeCommand::PickFolder => {
                        bg_pick.store(true, Ordering::SeqCst);
                        bg_bs.request_show_ui();
                    }
                }
            }
            last_any_active = sync_bridge_status(&bg_core, &bg_bs);
        }
    });
}

fn has_active_downloads(core: &AppCore) -> bool {
    let items = core.items.lock().unwrap();
    items.iter().any(|it| {
        it.snapshot
            .lock()
            .map(|s| {
                matches!(
                    s.state,
                    DownloadState::Queued | DownloadState::Probing | DownloadState::Downloading
                )
            })
            .unwrap_or(false)
    })
}

fn graceful_shutdown_on_exit(core: &AppCore) {
    if has_active_downloads(core) {
        pause_or_stop_active_for_exit(core);
        let started = std::time::Instant::now();
        while has_active_downloads(core) && started.elapsed() < std::time::Duration::from_millis(1800) {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
    save_history(core);
}

#[allow(clippy::too_many_arguments)]
fn run_ui_window(
    rt: Arc<Runtime>,
    core: Arc<AppCore>,
    bridge_shared: Arc<BridgeShared>,
    bridge_online: Arc<AtomicBool>,
    pending_pick_folder: Arc<AtomicBool>,
    ui_state: Arc<Mutex<UiPersistentState>>,
    decoded_icon: Option<egui::IconData>,
    tray_handles: Option<std::rc::Rc<TrayHandles>>,
) -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([880.0, 540.0])
        .with_min_inner_size([740.0, 440.0])
        .with_decorations(false)
        .with_title("WarpDL");
    if let Some(icon) = decoded_icon.clone() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "WarpDL",
        options,
        Box::new(move |cc| {
            Ok(Box::new(WarpDlApp::new(
                cc,
                rt,
                core,
                bridge_shared,
                bridge_online,
                pending_pick_folder,
                ui_state,
                decoded_icon.as_ref(),
                tray_handles,
            )))
        }),
    )
}

fn install_crash_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let log_path = app_data_dir().join("crash.log");
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("unknown panic payload");
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let line = format!(
            "[ts={secs}] WarpDL v{} panic at {loc}: {msg}\n",
            env!("CARGO_PKG_VERSION")
        );
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            use std::io::Write;
            let _ = f.write_all(line.as_bytes());
        }
        default_hook(info);
    }));
}

fn main() -> eframe::Result<()> {
    install_crash_panic_hook();
    let start_in_tray = std::env::args()
        .skip(1)
        .any(|a| a == "--tray" || is_wake_arg(&a));
    let initial_req = std::env::args()
        .skip(1)
        .find_map(|arg| parse_cli_arg(&arg));

    if let Some(ref req) = initial_req {
        if try_forward_to_running_instance(req) {
            return Ok(());
        }
    } else if start_in_tray {
        if try_ping_running_instance() {
            return Ok(());
        }
    } else if try_show_running_instance() {
        return Ok(());
    }

    ensure_autostart_tray_flag();

    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("Failed to create Tokio runtime"),
    );
    let settings = load_settings();
    let initial_lang = settings.lang;
    let core = Arc::new(AppCore::new(settings));
    let bridge_shared = Arc::new(BridgeShared::new());
    load_history(&core, &bridge_shared);
    let bridge_online = Arc::new(AtomicBool::new(false));
    let pending_pick_folder = Arc::new(AtomicBool::new(false));
    let ui_state = Arc::new(Mutex::new(UiPersistentState::new()));
    let decoded_icon = load_viewport_icon();

    let _wake_hwnd = create_wake_window(Arc::clone(&bridge_shared));
    let tray_handles = init_tray(
        Arc::clone(&bridge_shared),
        decoded_icon.as_ref(),
        initial_lang,
    );

    sync_bridge_status(&core, &bridge_shared);
    if let Some(req) = initial_req {
        bridge_shared.push_command(BridgeCommand::AddDownload(Box::new(req)));
    }

    spawn_background_services(
        &rt,
        &core,
        &bridge_shared,
        &bridge_online,
        &pending_pick_folder,
    );

    let mut show_ui = !start_in_tray;
    while !bridge_shared.quit_requested.load(Ordering::SeqCst) {
        if show_ui || bridge_shared.show_requested.swap(false, Ordering::SeqCst) {
            bridge_shared.show_requested.store(false, Ordering::SeqCst);
            run_ui_window(
                Arc::clone(&rt),
                Arc::clone(&core),
                Arc::clone(&bridge_shared),
                Arc::clone(&bridge_online),
                Arc::clone(&pending_pick_folder),
                Arc::clone(&ui_state),
                decoded_icon.clone(),
                tray_handles.clone(),
            )?;
            if bridge_shared.quit_requested.load(Ordering::SeqCst) {
                break;
            }
        }
        match wait_in_tray(&bridge_shared, &core, tray_handles.as_ref()) {
            TrayWaitOutcome::ShowUi => {
                show_ui = true;
            }
            TrayWaitOutcome::Quit => {
                break;
            }
        }
    }

    graceful_shutdown_on_exit(&core);
    Ok(())
}
