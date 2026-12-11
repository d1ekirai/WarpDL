# WarpDL - Multi-Threaded Download Manager & Browser Extension

**WarpDL** is a fast, lightweight Windows download accelerator written in Rust (`warpdl-core` + `egui`/`eframe`) paired with a Manifest V3 browser extension for Chromium browsers (Chrome, Edge, Brave, Opera, Vivaldi).

---
## Demo

[![WarpDL Demo](https://img.youtube.com/vi/H5a_NOB4gE8/maxresdefault.jpg)](https://www.youtube.com/watch?v=H5a_NOB4gE8)

---
## Features / Можливості

- **Multi-threaded HTTP/HTTPS downloads** with dynamic chunk work-stealing, pause/resume support, and SHA-256 verification.
- **HLS (`.m3u8`) & DASH (`.mpd`) stream downloads** with fMP4 muxing and optional lossless time-range trimming (`MM:SS`).
- **One-click media capture** via the browser extension (YouTube, TikTok without watermark / slideshows, Instagram posts & Reels, X / Twitter, SoundCloud tracks & playlists, SampleFocus, and universal HTML5/HLS/DASH video detection).
- **Zero-idle-CPU tray mode:** closing the window unloads the OpenGL renderer into a native Win32 tray message loop (`~0%` CPU idle).
- **Auto-sort into `WarpDL/` categories:** `Video`, `Audio`, `Images`, `Archives`, `Programs`, `Documents`, `Other`.
- **Full localization:** Українська (`uk`), English (`en`), Русский (`ru`) across the desktop app, tray menu, setup/uninstaller, extension popup, and page controls.
- **Privacy-first:** 100% local communication between extension and desktop app (`http://127.0.0.1:48921`). See [PRIVACY.md](PRIVACY.md).

---

## Architecture / Архітектура

- `crates/warpdl-core` - multi-stream downloader, HLS/DASH parser, MP4/MP3/WAV trimmer & fMP4 remuxer.
- `crates/warpdl-app` - Windows desktop UI (`WarpDL.exe`), native Win32 tray daemon, local HTTP bridge (`127.0.0.1:48921`).
- `crates/warpdl-setup` - Windows installer & uninstaller (`WarpDL-Setup.exe`) with embedded `WarpDL.exe` and extension bundle.
- `extension/` - Manifest V3 browser extension (`_locales/{en,uk,ru}`, icons `16`/`32`/`48`/`128`).

---

## Building from Source / Збірка з вихідного коду

Requirements on Windows:
- Rust toolchain (`cargo`, `rustc`)
- PowerShell

Run tests and build the complete release package (`WarpDL-Release/`):

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1
```

Build outputs (placed in the parent folder of the repository):
- `WarpDL-Release/WarpDL.exe` - standalone desktop app
- `WarpDL-Release/WarpDL-Setup.exe` - GUI installer (also registers `Uninstall.exe`)
- `WarpDL-Release/WarpDL-Installer.zip` - installer + multilingual `README.txt`
- `WarpDL-Release/WarpDL-Extension/` - unpacked extension folder
- `WarpDL-Release/WarpDL-Extension-Full.zip` — full extension package (Edge Add-ons / manual install)
- `WarpDL-Release/WarpDL-Extension-CWS.zip` - Chrome Web Store package (excludes YouTube hooks to comply with CWS policies)
- `WarpDL-Release/SHA256SUMS.txt` - SHA-256 checksums for all release binaries & archives

---

## Installing / Встановлення

1. Run `WarpDL-Setup.exe` (if Windows SmartScreen shows a warning on an unsigned build, click **More info** → **Run anyway**).
2. Click **Install WarpDL**, then **Copy extension path**.
3. Open `chrome://extensions` or `edge://extensions`, enable **Developer mode**, click **Load unpacked**, and paste the copied path (default: `%LOCALAPPDATA%\Programs\WarpDL\WarpDL-Extension`).
4. Click **Start in tray** and pin the WarpDL icon to your browser toolbar.

---


## License

Licensed under the [MIT License](LICENSE).
