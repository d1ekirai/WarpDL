#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{
    self, pos2, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Rect, RichText, Stroke, Vec2, ViewportCommand,
};
use mslnk::ShellLink;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use winreg::enums::*;
use winreg::RegKey;

#[cfg(feature = "embed-exe")]
const PAYLOAD_EXE: &[u8] = include_bytes!("../../../target/release/WarpDL.exe");

#[cfg(not(feature = "embed-exe"))]
const PAYLOAD_EXE: &[u8] = b"";

const APP_NAME: &str = "WarpDL";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const UNINSTALL_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\WarpDL";

const BG_BLACK: Color32 = Color32::BLACK;
const WHITE: Color32 = Color32::WHITE;
const TEXT_PRIMARY: Color32 = Color32::WHITE;
const TEXT_MUTED: Color32 = Color32::from_rgb(208, 208, 208);

const BG_WALLPAPER_BYTES: &[u8] = include_bytes!("../../warpdl-app/assets/bg_liquid.jpg");
const APP_ICON_PNG_BYTES: &[u8] = include_bytes!("../../warpdl-app/assets/app_icon.png");
const SF_PRO_FONT_BYTES: &[u8] = include_bytes!("../../warpdl-app/assets/SFProUI.ttf");

const EXT_MANIFEST: &[u8] = include_bytes!("../../../extension/manifest.json");
const EXT_SHARED: &[u8] = include_bytes!("../../../extension/shared.js");
const EXT_BG: &[u8] = include_bytes!("../../../extension/background.js");
const EXT_POPUP_HTML: &[u8] = include_bytes!("../../../extension/popup.html");
const EXT_POPUP_JS: &[u8] = include_bytes!("../../../extension/popup.js");
const EXT_ICON: &[u8] = include_bytes!("../../../extension/icon.png");
const EXT_SC_HOOK: &[u8] = include_bytes!("../../../extension/sc_hook.js");
const EXT_SC_UI: &[u8] = include_bytes!("../../../extension/sc_ui.js");
const EXT_YT_HOOK: &[u8] = include_bytes!("../../../extension/yt_hook.js");
const EXT_YT_UI: &[u8] = include_bytes!("../../../extension/yt_ui.js");
const EXT_SF_UI: &[u8] = include_bytes!("../../../extension/sf_ui.js");
const EXT_TT_HOOK: &[u8] = include_bytes!("../../../extension/tt_hook.js");
const EXT_TT_UI: &[u8] = include_bytes!("../../../extension/tt_ui.js");
const EXT_IG_HOOK: &[u8] = include_bytes!("../../../extension/ig_hook.js");
const EXT_IG_UI: &[u8] = include_bytes!("../../../extension/ig_ui.js");
const EXT_X_HOOK: &[u8] = include_bytes!("../../../extension/x_hook.js");
const EXT_X_UI: &[u8] = include_bytes!("../../../extension/x_ui.js");
const EXT_UNIV_UI: &[u8] = include_bytes!("../../../extension/univ_ui.js");
const EXT_OFFSCREEN_HTML: &[u8] = include_bytes!("../../../extension/offscreen.html");
const EXT_OFFSCREEN_JS: &[u8] = include_bytes!("../../../extension/offscreen.js");
const EXT_LOCALE_UK: &[u8] = include_bytes!("../../../extension/_locales/uk/messages.json");
const EXT_LOCALE_EN: &[u8] = include_bytes!("../../../extension/_locales/en/messages.json");
const EXT_LOCALE_RU: &[u8] = include_bytes!("../../../extension/_locales/ru/messages.json");
const EXT_ICON_16: &[u8] = include_bytes!("../../../extension/icons/icon16.png");
const EXT_ICON_32: &[u8] = include_bytes!("../../../extension/icons/icon32.png");
const EXT_ICON_48: &[u8] = include_bytes!("../../../extension/icons/icon48.png");
const EXT_ICON_128: &[u8] = include_bytes!("../../../extension/icons/icon128.png");

fn glass_card() -> Color32 { Color32::from_rgba_unmultiplied(14, 14, 14, 212) }
fn glass_border() -> Color32 { Color32::from_rgba_unmultiplied(255, 255, 255, 36) }
fn glass_specular() -> Color32 { Color32::from_rgba_unmultiplied(255, 255, 255, 68) }

#[derive(Clone)]
enum SetupMode {
    Install {
        install_dir: String,
        create_desktop: bool,
        create_start_menu: bool,
        register_uninstall: bool,
        autostart_tray: bool,
        done: bool,
        copied_ext: bool,
        error: Option<String>,
    },
    Uninstall {
        target_dir: PathBuf,
        remove_user_data: bool,
        done: bool,
        error: Option<String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SetupLang {
    Uk,
    En,
    Ru,
}

impl SetupLang {
    const ALL: [SetupLang; 3] = [SetupLang::Uk, SetupLang::En, SetupLang::Ru];

    fn code(self) -> &'static str {
        match self {
            SetupLang::Uk => "uk",
            SetupLang::En => "en",
            SetupLang::Ru => "ru",
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            SetupLang::Uk => "UA",
            SetupLang::En => "EN",
            SetupLang::Ru => "RU",
        }
    }

    fn pick(self, uk: &'static str, en: &'static str, ru: &'static str) -> &'static str {
        match self {
            SetupLang::Uk => uk,
            SetupLang::En => en,
            SetupLang::Ru => ru,
        }
    }
}

fn detect_setup_lang() -> SetupLang {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(r"Control Panel\International") {
        if let Ok(locale) = key.get_value::<String, _>("LocaleName") {
            let low = locale.trim().to_ascii_lowercase();
            if low.starts_with("uk") || low.starts_with("ua") {
                return SetupLang::Uk;
            }
            if low.starts_with("ru") {
                return SetupLang::Ru;
            }
            return SetupLang::En;
        }
    }
    SetupLang::En
}

struct SetupApp {
    mode: SetupMode,
    bg_tex: Option<egui::TextureHandle>,
    lang: SetupLang,
}

impl SetupApp {
    fn new(cc: &eframe::CreationContext<'_>, uninstall_dir: Option<PathBuf>) -> Self {
        setup_fonts(&cc.egui_ctx);
        apply_monochrome_theme(&cc.egui_ctx);
        let bg_tex = image::load_from_memory(BG_WALLPAPER_BYTES)
            .ok()
            .map(|im| {
                let rgba = im.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let cimg = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                cc.egui_ctx.load_texture("setup_bg", cimg, egui::TextureOptions::LINEAR)
            });
        let mode = match uninstall_dir {
            Some(dir) => SetupMode::Uninstall {
                target_dir: dir,
                remove_user_data: false,
                done: false,
                error: None,
            },
            None => SetupMode::Install {
                install_dir: default_install_dir().to_string_lossy().into_owned(),
                create_desktop: true,
                create_start_menu: true,
                register_uninstall: true,
                autostart_tray: true,
                done: false,
                copied_ext: false,
                error: None,
            },
        };
        Self {
            mode,
            bg_tex,
            lang: detect_setup_lang(),
        }
    }
}

fn default_install_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("Programs").join(APP_NAME);
    }
    PathBuf::from(r"C:\Programs\WarpDL")
}

fn desktop_shortcut_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Desktop").join("WarpDL.lnk"))
}

fn start_menu_shortcut_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| {
        PathBuf::from(p)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("WarpDL.lnk")
    })
}

fn create_shortcut(target: &Path, shortcut_path: &Path, lang: SetupLang) -> Result<(), String> {
    if let Some(parent) = shortcut_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "{}: {e}",
                lang.pick(
                    "Не вдалося створити папку ярликів",
                    "Failed to create shortcuts folder",
                    "Не удалось создать папку ярлыков"
                )
            )
        })?;
    }
    let sl = ShellLink::new(target).map_err(|e| {
        format!(
            "{}: {e}",
            lang.pick(
                "Помилка створення ярлика",
                "Failed to create shortcut object",
                "Ошибка создания ярлыка"
            )
        )
    })?;
    sl.create_lnk(shortcut_path).map_err(|e| {
        format!(
            "{} {}: {e}",
            lang.pick(
                "Не вдалося записати ярлик",
                "Failed to write shortcut",
                "Не удалось записать ярлык"
            ),
            shortcut_path.display()
        )
    })?;
    Ok(())
}

fn stop_running_warpdl() {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let graceful_ok = Command::new("taskkill")
            .args(["/IM", "WarpDL.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if graceful_ok {
            std::thread::sleep(std::time::Duration::from_millis(1200));
        }
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", "WarpDL.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

fn perform_install(
    install_dir: &Path,
    create_desktop: bool,
    create_start_menu: bool,
    register_uninstall: bool,
    autostart_tray: bool,
    lang: SetupLang,
) -> Result<(), String> {
    if PAYLOAD_EXE.is_empty() {
        return Err(lang
            .pick(
                "Інсталятор зібрано без вбудованого WarpDL.exe (потрібен прапорець --features embed-exe)",
                "Installer was built without embedded WarpDL.exe (--features embed-exe required)",
                "Установщик собран без встроенного WarpDL.exe (нужен флаг --features embed-exe)",
            )
            .to_string());
    }

    stop_running_warpdl();

    fs::create_dir_all(install_dir).map_err(|e| {
        format!(
            "{}: {e}",
            lang.pick(
                "Не вдалося створити папку встановлення",
                "Failed to create install folder",
                "Не удалось создать папку установки"
            )
        )
    })?;

    let target_exe = install_dir.join("WarpDL.exe");
    fs::write(&target_exe, PAYLOAD_EXE).map_err(|e| {
        format!(
            "{}: {e}",
            lang.pick(
                "Не вдалося записати WarpDL.exe",
                "Failed to write WarpDL.exe",
                "Не удалось записать WarpDL.exe"
            )
        )
    })?;

    let ext_dir = install_dir.join("WarpDL-Extension");
    fs::create_dir_all(&ext_dir).map_err(|e| {
        format!(
            "{}: {e}",
            lang.pick(
                "Не вдалося створити папку розширення",
                "Failed to create extension folder",
                "Не удалось создать папку расширения"
            )
        )
    })?;
    let ext_files: &[(&str, &[u8])] = &[
        ("manifest.json", EXT_MANIFEST),
        ("shared.js", EXT_SHARED),
        ("background.js", EXT_BG),
        ("popup.html", EXT_POPUP_HTML),
        ("popup.js", EXT_POPUP_JS),
        ("icon.png", EXT_ICON),
        ("sc_hook.js", EXT_SC_HOOK),
        ("sc_ui.js", EXT_SC_UI),
        ("yt_hook.js", EXT_YT_HOOK),
        ("yt_ui.js", EXT_YT_UI),
        ("sf_ui.js", EXT_SF_UI),
        ("tt_hook.js", EXT_TT_HOOK),
        ("tt_ui.js", EXT_TT_UI),
        ("ig_hook.js", EXT_IG_HOOK),
        ("ig_ui.js", EXT_IG_UI),
        ("x_hook.js", EXT_X_HOOK),
        ("x_ui.js", EXT_X_UI),
        ("univ_ui.js", EXT_UNIV_UI),
        ("offscreen.html", EXT_OFFSCREEN_HTML),
        ("offscreen.js", EXT_OFFSCREEN_JS),
        ("_locales/uk/messages.json", EXT_LOCALE_UK),
        ("_locales/en/messages.json", EXT_LOCALE_EN),
        ("_locales/ru/messages.json", EXT_LOCALE_RU),
        ("icons/icon16.png", EXT_ICON_16),
        ("icons/icon32.png", EXT_ICON_32),
        ("icons/icon48.png", EXT_ICON_48),
        ("icons/icon128.png", EXT_ICON_128),
    ];
    for (name, bytes) in ext_files {
        let dest = ext_dir.join(name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "{} {name}: {e}",
                    lang.pick(
                        "Не вдалося створити підпапку розширення для",
                        "Failed to create extension subfolder for",
                        "Не удалось создать подпапку расширения для"
                    )
                )
            })?;
        }
        fs::write(&dest, bytes).map_err(|e| {
            format!(
                "{} {name}: {e}",
                lang.pick(
                    "Не вдалося записати файл розширення",
                    "Failed to write extension file",
                    "Не удалось записать файл расширения"
                )
            )
        })?;
    }

    {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok((proto_key, _)) = hkcu.create_subkey(r"Software\Classes\warpdl") {
            let _ = proto_key.set_value("", &"URL:WarpDL Protocol");
            let _ = proto_key.set_value("URL Protocol", &"");
            if let Ok((cmd_key, _)) = proto_key.create_subkey(r"shell\open\command") {
                let cmd_val = format!("\"{}\" \"%1\"", target_exe.display());
                let _ = cmd_key.set_value("", &cmd_val);
            }
        }
    }

    let uninstaller_exe = install_dir.join("Uninstall.exe");
    if let Ok(self_exe) = std::env::current_exe() {
        if self_exe != uninstaller_exe {
            fs::copy(&self_exe, &uninstaller_exe).map_err(|e| {
                format!(
                    "{}: {e}",
                    lang.pick(
                        "Не вдалося записати Uninstall.exe",
                        "Failed to write Uninstall.exe",
                        "Не удалось записать Uninstall.exe"
                    )
                )
            })?;
        }
    }

    if create_desktop {
        if let Some(p) = desktop_shortcut_path() {
            create_shortcut(&target_exe, &p, lang)?;
        }
    }

    if create_start_menu {
        if let Some(p) = start_menu_shortcut_path() {
            create_shortcut(&target_exe, &p, lang)?;
        }
    }

    if register_uninstall {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu.create_subkey(UNINSTALL_REG_PATH).map_err(|e| {
            format!(
                "{}: {e}",
                lang.pick(
                    "Помилка запису в реєстр",
                    "Failed to write registry entry",
                    "Ошибка записи в реестр"
                )
            )
        })?;
        let _ = key.set_value("DisplayName", &APP_NAME);
        let _ = key.set_value("DisplayVersion", &APP_VERSION);
        let _ = key.set_value("Publisher", &"WarpDL");
        let _ = key.set_value("InstallLocation", &install_dir.to_string_lossy().as_ref());
        let _ = key.set_value("DisplayIcon", &target_exe.to_string_lossy().as_ref());
        let uninstall_cmd = format!(
            "\"{}\" --uninstall \"{}\"",
            uninstaller_exe.display(),
            install_dir.display()
        );
        let _ = key.set_value("UninstallString", &uninstall_cmd);
        let _ = key.set_value("NoModify", &1u32);
        let _ = key.set_value("NoRepair", &1u32);
    }

    if autostart_tray {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok((run_key, _)) = hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run") {
            let val = format!("\"{}\" --tray", target_exe.display());
            let _ = run_key.set_value("WarpDL", &val);
        }
    }

    if let Some(appdata) = std::env::var_os("APPDATA") {
        let app_dir = PathBuf::from(appdata).join(APP_NAME);
        let settings_path = app_dir.join("warpdl_settings.json");
        if !settings_path.exists() {
            let _ = fs::create_dir_all(&app_dir);
            let json = format!("{{\n  \"lang\": \"{}\"\n}}\n", lang.code());
            let _ = fs::write(&settings_path, json);
        }
    }

    Ok(())
}

fn perform_uninstall(
    target_dir: &Path,
    lang: SetupLang,
    remove_user_data: bool,
) -> Result<(), String> {
    stop_running_warpdl();

    let exe_path = target_dir.join("WarpDL.exe");
    if exe_path.exists() {
        fs::remove_file(&exe_path).map_err(|e| {
            format!(
                "{}: {e}",
                lang.pick(
                    "Не вдалося видалити WarpDL.exe (можливо, програма запущена)",
                    "Failed to remove WarpDL.exe (the app may still be running)",
                    "Не удалось удалить WarpDL.exe (возможно, программа запущена)"
                )
            )
        })?;
    }
    let _ = fs::remove_file(target_dir.join("warpdl_settings.json"));
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let app_data_dir = PathBuf::from(appdata).join("WarpDL");
        if remove_user_data {
            let _ = fs::remove_dir_all(&app_data_dir);
        } else {
            let _ = fs::remove_file(app_data_dir.join("warpdl_settings.json"));
        }
    }
    let _ = fs::remove_dir_all(target_dir.join("WarpDL-Extension"));
    if let Some(p) = desktop_shortcut_path() {
        let _ = fs::remove_file(p);
    }
    if let Some(p) = start_menu_shortcut_path() {
        let _ = fs::remove_file(p);
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(UNINSTALL_REG_PATH);
    let _ = hkcu.delete_subkey_all(r"Software\Classes\warpdl");
    if let Ok(run_key) = hkcu.open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_WRITE) {
        let _ = run_key.delete_value("WarpDL");
    }

    let uninst = target_dir.join("Uninstall.exe");
    let cmd = "for /L %i in (1,1,60) do (ping 127.0.0.1 -n 2 > nul & del /f /q \"%WARPDL_UNINST%\" > nul 2>&1 & if not exist \"%WARPDL_UNINST%\" (rmdir \"%WARPDL_DIR%\" > nul 2>&1 & exit))";
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("cmd")
            .args(["/C", cmd])
            .env("WARPDL_UNINST", &uninst)
            .env("WARPDL_DIR", target_dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("cmd")
            .args(["/C", cmd])
            .env("WARPDL_UNINST", &uninst)
            .env("WARPDL_DIR", target_dir)
            .spawn();
    }
    Ok(())
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let full_rect = ctx.screen_rect();

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                paint_backdrop(ui.painter(), full_rect, self.bg_tex.as_ref());
                ui.painter().rect_stroke(
                    full_rect.shrink(0.5),
                    0.0_f32,
                    Stroke::new(1.0_f32, glass_border()),
                    egui::StrokeKind::Inside,
                );

                let (tb_rect, tb_resp) = ui.allocate_exact_size(
                    Vec2::new(full_rect.width(), 44.0_f32),
                    egui::Sense::click_and_drag(),
                );
                if tb_resp.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(tb_rect.shrink2(Vec2::new(16.0, 8.0))), |ui| {
                    ui.horizontal(|ui| {
                        let title = match self.mode {
                            SetupMode::Install { .. } => self.lang.pick(
                                "Встановлення WarpDL",
                                "WarpDL Setup",
                                "Установка WarpDL",
                            ),
                            SetupMode::Uninstall { .. } => self.lang.pick(
                                "Видалення WarpDL",
                                "Uninstall WarpDL",
                                "Удаление WarpDL",
                            ),
                        };
                        ui.label(RichText::new(title).size(17.0).strong().color(TEXT_PRIMARY));
                        ui.label(
                            RichText::new(format!("v{APP_VERSION}"))
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), egui::Sense::click());
                            let fill = if resp.hovered() {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 32)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter().rect_filled(r, CornerRadius::same(7), fill);
                            ui.painter().text(r.center(), Align2::CENTER_CENTER, "×", FontId::proportional(14.0), WHITE);
                            if resp.clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }

                            ui.add_space(6.0);
                            for l in SetupLang::ALL.into_iter().rev() {
                                let active = self.lang == l;
                                let (sz, resp) = ui.allocate_exact_size(Vec2::new(30.0, 22.0), egui::Sense::click());
                                let fill = if active {
                                    WHITE
                                } else if resp.hovered() {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 26)
                                } else {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 10)
                                };
                                let fg = if active { BG_BLACK } else { TEXT_MUTED };
                                ui.painter().rect_filled(sz, CornerRadius::same(6), fill);
                                ui.painter().text(
                                    sz.center(),
                                    Align2::CENTER_CENTER,
                                    l.short_label(),
                                    FontId::proportional(11.0),
                                    fg,
                                );
                                if resp.clicked() {
                                    self.lang = l;
                                }
                            }
                        });
                    });
                });

                let body_rect = Rect::from_min_max(
                    pos2(full_rect.left() + 14.0, full_rect.top() + 48.0),
                    pos2(full_rect.right() - 14.0, full_rect.bottom() - 14.0),
                );
                let mut close_now = false;
                let lang = self.lang;

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(body_rect), |ui| {
                    let card_resp = egui::Frame::new()
                        .fill(glass_card())
                        .stroke(Stroke::new(1.0_f32, glass_border()))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(18)
                        .show(ui, |ui| {
                            match &mut self.mode {
                                SetupMode::Install {
                                    install_dir,
                                    create_desktop,
                                    create_start_menu,
                                    register_uninstall,
                                    autostart_tray,
                                    done,
                                    copied_ext,
                                    error,
                                } => {
                                    if !*done {
                                        ui.label(
                                            RichText::new(lang.pick(
                                                "Швидкий багатопотоковий завантажувач файлів",
                                                "Fast multi-threaded file downloader",
                                                "Быстрый многопоточный загрузчик файлов",
                                            ))
                                                .size(16.0)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(lang.pick(
                                                "Працює без встановлення додаткових бібліотек",
                                                "Works standalone with no extra dependencies",
                                                "Работает без установки дополнительных библиотек",
                                            ))
                                                .size(12.5)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.add_space(14.0);
                                        ui.label(RichText::new(lang.pick(
                                            "Папка встановлення:",
                                            "Install folder:",
                                            "Папка установки:",
                                        )).color(TEXT_MUTED));
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            let w = (ui.available_width() - 110.0).max(180.0);
                                            ui.add_sized([w, 30.0], egui::TextEdit::singleline(install_dir));
                                            if pill_btn(ui, lang.pick("Обрати...", "Browse...", "Выбрать...")).clicked() {
                                                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                                    let already_named = folder
                                                        .file_name()
                                                        .and_then(|n| n.to_str())
                                                        .map(|n| n.eq_ignore_ascii_case(APP_NAME))
                                                        .unwrap_or(false);
                                                    let chosen = if already_named {
                                                        folder
                                                    } else {
                                                        folder.join(APP_NAME)
                                                    };
                                                    *install_dir = chosen.to_string_lossy().into_owned();
                                                }
                                            }
                                        });
                                        ui.add_space(10.0);
                                        ui.checkbox(create_desktop, lang.pick(
                                            "Створити ярлик на Робочому столі",
                                            "Create Desktop shortcut",
                                            "Создать ярлык на Рабочем столе",
                                        ));
                                        ui.checkbox(create_start_menu, lang.pick(
                                            "Додати ярлик у меню «Пуск»",
                                            "Add Start Menu shortcut",
                                            "Добавить ярлык в меню «Пуск»",
                                        ));
                                        ui.checkbox(register_uninstall, lang.pick(
                                            "Додати видалення в налаштування Windows",
                                            "Register uninstaller in Windows Settings",
                                            "Добавить удаление в настройки Windows",
                                        ));
                                        ui.checkbox(autostart_tray, lang.pick(
                                            "Запускати разом із Windows (згорнутим у трей)",
                                            "Launch with Windows (minimized to tray)",
                                            "Запускать вместе с Windows (свёрнутым в трей)",
                                        ));

                                        if let Some(err) = error {
                                            ui.add_space(8.0);
                                            ui.label(RichText::new(err.as_str()).color(WHITE));
                                        }

                                        ui.add_space(14.0);
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if primary_btn(ui, lang.pick(
                                                "Встановити WarpDL",
                                                "Install WarpDL",
                                                "Установить WarpDL",
                                            ), 170.0).clicked() {
                                                let path = PathBuf::from(install_dir.trim());
                                                match perform_install(
                                                    &path,
                                                    *create_desktop,
                                                    *create_start_menu,
                                                    *register_uninstall,
                                                    *autostart_tray,
                                                    lang,
                                                ) {
                                                    Ok(()) => {
                                                        *done = true;
                                                        *error = None;
                                                    }
                                                    Err(e) => *error = Some(e),
                                                }
                                            }
                                        });
                                    } else {
                                        ui.label(
                                            RichText::new(lang.pick(
                                                "WarpDL успішно встановлено!",
                                                "WarpDL installed successfully!",
                                                "WarpDL успешно установлен!",
                                            ))
                                                .size(18.0)
                                                .strong()
                                                .color(WHITE),
                                        );
                                        ui.add_space(6.0);
                                        let ext_dir = PathBuf::from(install_dir.trim()).join("WarpDL-Extension");
                                        let ext_str = ext_dir.to_string_lossy().into_owned();
                                        let ext_lbl = lang.pick(
                                            "Розширення для браузера:",
                                            "Browser extension:",
                                            "Расширение для браузера:",
                                        );
                                        ui.label(
                                            RichText::new(format!("{ext_lbl}\n{ext_str}"))
                                                .size(12.5)
                                                .color(TEXT_MUTED),
                                        );
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(lang.pick(
                                                "Відкрийте сторінку розширень у браузері (chrome://extensions, edge://extensions, brave://extensions тощо), увімкніть режим розробника й оберіть «Завантажити розпаковане».",
                                                "Open your browser's extensions page (chrome://extensions, edge://extensions, brave://extensions, etc.), enable Developer Mode and click 'Load unpacked'.",
                                                "Откройте страницу расширений в браузере (chrome://extensions, edge://extensions, brave://extensions и т.п.), включите режим разработчика и выберите «Загрузить распакованное».",
                                            ))
                                            .size(12.0)
                                            .color(TEXT_MUTED),
                                        );
                                        ui.add_space(10.0);
                                        ui.horizontal(|ui| {
                                            let copy_lbl = if *copied_ext {
                                                lang.pick("Шлях скопійовано ✓", "Path copied ✓", "Путь скопирован ✓")
                                            } else {
                                                lang.pick("Скопіювати шлях розширення", "Copy extension path", "Скопировать путь расширения")
                                            };
                                            if pill_btn(ui, copy_lbl).clicked() {
                                                ctx.copy_text(ext_str.clone());
                                                *copied_ext = true;
                                            }
                                            if pill_btn(ui, lang.pick("Відкрити папку", "Open folder", "Открыть папку")).clicked() {
                                                let _ = Command::new("explorer").arg(&ext_dir).spawn();
                                            }
                                        });
                                        ui.add_space(12.0);
                                        ui.horizontal(|ui| {
                                            if primary_btn(ui, lang.pick("Запустити в трей", "Start in tray", "Запустить в трей"), 165.0).clicked() {
                                                let exe = PathBuf::from(install_dir.trim()).join("WarpDL.exe");
                                                let _ = Command::new(exe).arg("--tray").spawn();
                                                close_now = true;
                                            }
                                            if pill_btn(ui, lang.pick("Закрити", "Close", "Закрыть")).clicked() {
                                                close_now = true;
                                            }
                                        });
                                    }
                                }
                                SetupMode::Uninstall {
                                    target_dir,
                                    remove_user_data,
                                    done,
                                    error,
                                } => {
                                    if !*done {
                                        let prompt = match lang {
                                            SetupLang::Uk => format!("Видалити WarpDL з {}?", target_dir.display()),
                                            SetupLang::En => format!("Uninstall WarpDL from {}?", target_dir.display()),
                                            SetupLang::Ru => format!("Удалить WarpDL из {}?", target_dir.display()),
                                        };
                                        ui.label(
                                            RichText::new(prompt)
                                                .size(15.0)
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.add_space(10.0);
                                        ui.checkbox(
                                            remove_user_data,
                                            lang.pick(
                                                "Видалити історію завантажень та локальні дані (%APPDATA%\\WarpDL)",
                                                "Delete download history and local app data (%APPDATA%\\WarpDL)",
                                                "Удалить историю загрузок и локальные данные (%APPDATA%\\WarpDL)",
                                            ),
                                        );
                                        if let Some(err) = error {
                                            ui.add_space(6.0);
                                            ui.label(RichText::new(err.as_str()).color(WHITE));
                                        }
                                        ui.add_space(14.0);
                                        ui.horizontal(|ui| {
                                            if primary_btn(ui, lang.pick("Видалити", "Uninstall", "Удалить"), 120.0).clicked() {
                                                match perform_uninstall(target_dir, lang, *remove_user_data) {
                                                    Ok(()) => *done = true,
                                                    Err(e) => *error = Some(e),
                                                }
                                            }
                                            if pill_btn(ui, lang.pick("Скасувати", "Cancel", "Отмена")).clicked() {
                                                close_now = true;
                                            }
                                        });
                                    } else {
                                        ui.label(
                                            RichText::new(lang.pick(
                                                "WarpDL видалено з комп'ютера.",
                                                "WarpDL has been removed from your computer.",
                                                "WarpDL удалён с компьютера.",
                                            ))
                                                .size(15.0)
                                                .color(WHITE),
                                        );
                                        ui.add_space(12.0);
                                        if pill_btn(ui, lang.pick("Закрити", "Close", "Закрыть")).clicked() {
                                            close_now = true;
                                        }
                                    }
                                }
                            }
                        });

                    let cr = card_resp.response.rect;
                    ui.painter().line_segment(
                        [pos2(cr.left() + 10.0, cr.top() + 0.5), pos2(cr.right() - 10.0, cr.top() + 0.5)],
                        Stroke::new(1.0_f32, glass_specular()),
                    );
                });

                if close_now {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            });
    }
}

fn pill_btn(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), WHITE);
    let size = Vec2::new(galley.size().x + 24.0, 32.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 24)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 34)),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        pos2(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5),
        galley,
        WHITE,
    );
    resp
}

fn primary_btn(ui: &mut egui::Ui, label: &str, min_w: f32) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.5), BG_BLACK);
    let size = Vec2::new((galley.size().x + 28.0).max(min_w), 34.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if resp.hovered() {
        Color32::from_rgb(230, 230, 230)
    } else {
        WHITE
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0_f32, WHITE),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        pos2(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5),
        galley,
        BG_BLACK,
    );
    resp
}

fn paint_backdrop(painter: &egui::Painter, rect: Rect, bg_tex: Option<&egui::TextureHandle>) {
    painter.rect_filled(rect, 0.0_f32, BG_BLACK);
    if let Some(tex) = bg_tex {
        let ts = tex.size_vec2();
        if ts.x > 0.0 && ts.y > 0.0 && rect.width() > 0.0 && rect.height() > 0.0 {
            let ta = ts.x / ts.y;
            let ra = rect.width() / rect.height();
            let uv = if ra > ta {
                let h = ta / ra;
                let y0 = (1.0 - h) * 0.5;
                Rect::from_min_max(pos2(0.0, y0), pos2(1.0, y0 + h))
            } else {
                let w = ra / ta;
                let x0 = (1.0 - w) * 0.5;
                Rect::from_min_max(pos2(x0, 0.0), pos2(x0 + w, 1.0))
            };
            painter.image(tex.id(), rect, uv, WHITE);
            painter.rect_filled(rect, 0.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 92));
        }
    }
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "sf_pro".to_owned(),
        Arc::new(FontData::from_static(SF_PRO_FONT_BYTES)),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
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
    }
    ctx.set_fonts(fonts);
}

fn apply_monochrome_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(13.5));
    style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
    let visuals = &mut style.visuals;
    *visuals = egui::Visuals::dark();
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(215, 215, 215));
    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(32, 32, 32, 230);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(225, 225, 225));
    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(48, 48, 48, 240);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, WHITE);
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 65);
    visuals.selection.stroke = Stroke::new(1.0_f32, WHITE);
    visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(12, 12, 12, 238);
    ctx.set_style(style);
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let uninstall_dir = if args.len() >= 3 && args[1] == "--uninstall" {
        Some(PathBuf::from(&args[2]))
    } else {
        None
    };

    let title = if uninstall_dir.is_some() {
        "WarpDL Uninstall"
    } else {
        "WarpDL Setup"
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([560.0, 390.0])
        .with_resizable(false)
        .with_decorations(false)
        .with_title(title);
    if let Ok(im) = image::load_from_memory(APP_ICON_PNG_BYTES) {
        let rgba = im.to_rgba8();
        let width = rgba.width();
        let height = rgba.height();
        viewport = viewport.with_icon(Arc::new(egui::IconData {
            rgba: rgba.into_raw(),
            width,
            height,
        }));
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "WarpDL-Setup",
        options,
        Box::new(move |cc| Ok(Box::new(SetupApp::new(cc, uninstall_dir)))),
    )
}
