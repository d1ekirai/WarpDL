use serde::{Deserialize, Serialize};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Uk,
    En,
    Ru,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Uk, Lang::En, Lang::Ru];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Uk => "uk",
            Lang::En => "en",
            Lang::Ru => "ru",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lang::Uk => "Українська",
            Lang::En => "English",
            Lang::Ru => "Русский",
        }
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        let low = raw.trim().to_ascii_lowercase();
        if low.starts_with("uk") || low.starts_with("ua") {
            Some(Lang::Uk)
        } else if low.starts_with("ru") {
            Some(Lang::Ru)
        } else if low.starts_with("en") {
            Some(Lang::En)
        } else {
            None
        }
    }
}

pub fn detect_system_lang() -> Lang {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(r"Control Panel\International") {
        if let Ok(locale) = key.get_value::<String, _>("LocaleName") {
            if let Some(lang) = Lang::from_code(&locale) {
                return lang;
            }
        }
    }
    Lang::En
}

impl Default for Lang {
    fn default() -> Self {
        detect_system_lang()
    }
}

pub fn fmt_bytes(lang: Lang, bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    let (u_b, u_kb, u_mb, u_gb) = match lang {
        Lang::Uk | Lang::Ru => ("Б", "КБ", "МБ", "ГБ"),
        Lang::En => ("B", "KB", "MB", "GB"),
    };
    if b >= GB {
        format!("{:.2} {u_gb}", b / GB)
    } else if b >= MB {
        format!("{:.1} {u_mb}", b / MB)
    } else if b >= KB {
        format!("{:.0} {u_kb}", b / KB)
    } else {
        format!("{bytes} {u_b}")
    }
}

pub fn fmt_duration(lang: Lang, secs: f64) -> String {
    let s = secs.round() as u64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    match lang {
        Lang::Uk => {
            if h > 0 {
                format!("{h} год {m:02} хв")
            } else if m > 0 {
                format!("{m} хв {sec:02} сек")
            } else {
                format!("{sec} сек")
            }
        }
        Lang::En => {
            if h > 0 {
                format!("{h}h {m:02}m")
            } else if m > 0 {
                format!("{m}m {sec:02}s")
            } else {
                format!("{sec}s")
            }
        }
        Lang::Ru => {
            if h > 0 {
                format!("{h} ч {m:02} мин")
            } else if m > 0 {
                format!("{m} мин {sec:02} сек")
            } else {
                format!("{sec} сек")
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct Tr(pub Lang);

impl Tr {
    pub fn pick(self, uk: &'static str, en: &'static str, ru: &'static str) -> &'static str {
        match self.0 {
            Lang::Uk => uk,
            Lang::En => en,
            Lang::Ru => ru,
        }
    }

    pub fn tray_open(self) -> &'static str {
        self.pick("Відкрити WarpDL", "Open WarpDL", "Открыть WarpDL")
    }

    pub fn tray_exit(self) -> &'static str {
        self.pick("Вихід", "Exit", "Выход")
    }

    pub fn tray_tooltip(self) -> &'static str {
        self.pick("WarpDL — Завантажувач", "WarpDL — Downloader", "WarpDL — Загрузчик")
    }

    pub fn minimize_to_tray_tip(self) -> &'static str {
        self.pick("Згорнути в трей", "Minimize to tray", "Свернуть в трей")
    }

    pub fn btn_download(self) -> &'static str {
        self.pick("Завантажити", "Download", "Скачать")
    }

    pub fn btn_paste(self) -> &'static str {
        self.pick("Вставити", "Paste", "Вставить")
    }

    pub fn url_hint(self) -> &'static str {
        self.pick(
            "Вставте пряме http/https посилання...",
            "Paste a direct http/https link...",
            "Вставьте прямую http/https ссылку...",
        )
    }

    pub fn nav_home(self) -> &'static str {
        self.pick("Завантажити", "Download", "Скачать")
    }

    pub fn nav_downloads(self, count: usize) -> String {
        match self.0 {
            Lang::Uk => format!("Завантаження ({count})"),
            Lang::En => format!("Downloads ({count})"),
            Lang::Ru => format!("Загрузки ({count})"),
        }
    }

    pub fn nav_probe(self) -> &'static str {
        self.pick("Перевірка URL", "Inspect URL", "Проверка URL")
    }

    pub fn nav_settings(self) -> &'static str {
        self.pick("Налаштування", "Settings", "Настройки")
    }

    pub fn recent_title(self) -> &'static str {
        self.pick("Останні", "Recent", "Недавние")
    }

    pub fn empty_label(self) -> &'static str {
        self.pick("Порожньо", "Empty", "Пусто")
    }

    pub fn btn_hide(self) -> &'static str {
        self.pick("Сховати", "Hide", "Скрыть")
    }

    pub fn btn_options(self) -> &'static str {
        self.pick("Параметри", "Options", "Параметры")
    }

    pub fn btn_open_folder(self) -> &'static str {
        self.pick("Відкрити папку", "Open folder", "Открыть папку")
    }

    pub fn folder_summary(self, dir: &str, threads: usize) -> String {
        match self.0 {
            Lang::Uk => format!("Папка: {dir}  ·  {threads} потоків"),
            Lang::En => format!("Folder: {dir}  ·  {threads} threads"),
            Lang::Ru => format!("Папка: {dir}  ·  {threads} потоков"),
        }
    }

    pub fn lbl_folder(self) -> &'static str {
        self.pick("Папка:", "Folder:", "Папка:")
    }

    pub fn btn_choose(self) -> &'static str {
        self.pick("Обрати...", "Browse...", "Выбрать...")
    }

    pub fn lbl_threads(self) -> &'static str {
        self.pick("Потоки:", "Threads:", "Потоки:")
    }

    pub fn lbl_name(self) -> &'static str {
        self.pick("Ім'я:", "Name:", "Имя:")
    }

    pub fn name_hint(self) -> &'static str {
        self.pick("Авто (з посилання)", "Auto (from URL)", "Авто (из ссылки)")
    }

    pub fn lbl_trim(self) -> &'static str {
        self.pick("Обрізка:", "Trim:", "Обрезка:")
    }

    pub fn trim_from_hint(self) -> &'static str {
        self.pick("Від (0:00)", "From (0:00)", "От (0:00)")
    }

    pub fn trim_to_hint(self) -> &'static str {
        self.pick("До", "To", "До")
    }

    pub fn ready_title(self) -> &'static str {
        self.pick("Готовий до роботи.", "Ready.", "Готов к работе.")
    }

    pub fn ready_hint(self) -> &'static str {
        self.pick(
            "Вставте пряме http/https посилання зверху або згорніть у трей стрілкою ↓.",
            "Paste a direct http/https link above or minimize to tray using ↓.",
            "Вставьте прямую http/https ссылку сверху или сверните в трей стрелкой ↓.",
        )
    }

    pub fn btn_cancel(self) -> &'static str {
        self.pick("Скасувати", "Cancel", "Отмена")
    }

    pub fn btn_pause(self) -> &'static str {
        self.pick("Пауза", "Pause", "Пауза")
    }

    pub fn btn_resume(self) -> &'static str {
        self.pick("Продовжити", "Resume", "Продолжить")
    }

    pub fn btn_open_in_folder(self) -> &'static str {
        self.pick("Відкрити в папці", "Show in folder", "Открыть в папке")
    }

    pub fn btn_drag(self) -> &'static str {
        self.pick("Перетягнути ⋮⋮", "Drag ⋮⋮", "Перетащить ⋮⋮")
    }

    pub fn btn_audio_m4a(self) -> &'static str {
        self.pick("Аудіо M4A", "Audio M4A", "Аудио M4A")
    }

    pub fn btn_trim(self) -> &'static str {
        self.pick("Обрізати", "Trim", "Обрезать")
    }

    pub fn st_probing(self) -> &'static str {
        self.pick("Перевірка...", "Checking...", "Проверка...")
    }

    pub fn st_queued(self) -> &'static str {
        self.pick("У черзі", "Queued", "В очереди")
    }

    pub fn st_paused(self) -> &'static str {
        self.pick("Пауза", "Paused", "Пауза")
    }

    pub fn st_completed(self) -> &'static str {
        self.pick("Завантажено", "Completed", "Скачано")
    }

    pub fn st_cancelled(self) -> &'static str {
        self.pick("Скасовано", "Cancelled", "Отменено")
    }

    pub fn st_failed(self) -> &'static str {
        self.pick("Помилка", "Failed", "Ошибка")
    }

    pub fn connecting(self) -> &'static str {
        self.pick(
            "Підключення до сервера...",
            "Connecting to server...",
            "Подключение к серверу...",
        )
    }

    pub fn size_of(self, downloaded: u64, total: u64, frac: f32) -> String {
        let d = fmt_bytes(self.0, downloaded);
        let t = fmt_bytes(self.0, total);
        let pct = frac * 100.0;
        match self.0 {
            Lang::Uk => format!("{d} з {t} ({pct:.1}%)"),
            Lang::En => format!("{d} of {t} ({pct:.1}%)"),
            Lang::Ru => format!("{d} из {t} ({pct:.1}%)"),
        }
    }

    pub fn done_in(self, secs: f64) -> String {
        match self.0 {
            Lang::Uk => format!("За {secs:.1} с"),
            Lang::En => format!("In {secs:.1}s"),
            Lang::Ru => format!("За {secs:.1} сек"),
        }
    }

    pub fn done_short(self) -> &'static str {
        self.pick("Готово", "Done", "Готово")
    }

    pub fn eta_left(self, eta_secs: f64) -> String {
        let d = fmt_duration(self.0, eta_secs);
        match self.0 {
            Lang::Uk => format!("Залишилось ~{d}"),
            Lang::En => format!("~{d} left"),
            Lang::Ru => format!("Осталось ~{d}"),
        }
    }

    pub fn eta_list_left(self, eta_secs: f64) -> String {
        let d = fmt_duration(self.0, eta_secs);
        match self.0 {
            Lang::Uk => format!(" · залишилось ~{d}"),
            Lang::En => format!(" · ~{d} left"),
            Lang::Ru => format!(" · осталось ~{d}"),
        }
    }

    pub fn estimating(self) -> &'static str {
        self.pick("Оцінка...", "Estimating...", "Оценка...")
    }

    pub fn err_prefix(self, err: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Помилка: {err}"),
            Lang::En => format!("Error: {err}"),
            Lang::Ru => format!("Ошибка: {err}"),
        }
    }

    pub fn lbl_speed(self) -> &'static str {
        self.pick("Швидкість:", "Speed:", "Скорость:")
    }

    pub fn lbl_peak(self) -> &'static str {
        self.pick("Пік:", "Peak:", "Пик:")
    }

    pub fn speed_fmt(self, mbs: f64, mbps: f64) -> String {
        match self.0 {
            Lang::Uk => format!("{mbs:.1} МБ/с ({mbps:.0} Мбіт/с)"),
            Lang::En => format!("{mbs:.1} MB/s ({mbps:.0} Mbps)"),
            Lang::Ru => format!("{mbs:.1} МБ/с ({mbps:.0} Мбит/с)"),
        }
    }

    pub fn speed_short(self, mbs: f64) -> String {
        match self.0 {
            Lang::Uk | Lang::Ru => format!("{mbs:.1} МБ/с"),
            Lang::En => format!("{mbs:.1} MB/s"),
        }
    }

    pub fn hide_chunks(self) -> &'static str {
        self.pick("Сховати потоки ▲", "Hide threads ▲", "Скрыть потоки ▲")
    }

    pub fn show_chunks(self) -> &'static str {
        self.pick("Потоки ▼", "Threads ▼", "Потоки ▼")
    }

    pub fn btn_trim_file(self) -> &'static str {
        self.pick("Обрізати файл...", "Trim file...", "Обрезать файл...")
    }

    pub fn empty_downloads(self) -> &'static str {
        self.pick(
            "Список завантажень порожній",
            "Download list is empty",
            "Список загрузок пуст",
        )
    }

    pub fn btn_clear_finished(self) -> &'static str {
        self.pick("Очистити завершені", "Clear finished", "Очистить завершённые")
    }

    pub fn btn_remove(self) -> &'static str {
        self.pick("Прибрати", "Remove", "Убрать")
    }

    pub fn btn_open(self) -> &'static str {
        self.pick("Відкрити", "Open", "Открыть")
    }

    pub fn trim_dur(self, clock: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Трив: {clock}"),
            Lang::En => format!("Dur: {clock}"),
            Lang::Ru => format!("Длит: {clock}"),
        }
    }

    pub fn trim_title(self, name: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Обрізка: {name}"),
            Lang::En => format!("Trim: {name}"),
            Lang::Ru => format!("Обрезка: {name}"),
        }
    }

    pub fn trim_from(self) -> &'static str {
        self.pick("Від:", "From:", "От:")
    }

    pub fn trim_to(self) -> &'static str {
        self.pick("До:", "To:", "До:")
    }

    pub fn trim_end_hint(self) -> &'static str {
        self.pick("кінець", "end", "конец")
    }

    pub fn trim_first30(self) -> &'static str {
        self.pick("Перші 30с", "First 30s", "Первые 30с")
    }

    pub fn trim_mid30(self) -> &'static str {
        self.pick("Середина 30с", "Middle 30s", "Середина 30с")
    }

    pub fn trim_busy(self) -> &'static str {
        self.pick("Нарізка...", "Trimming...", "Нарезка...")
    }

    pub fn trim_save(self) -> &'static str {
        self.pick("Зберегти кліп", "Save clip", "Сохранить клип")
    }

    pub fn trim_file_preview(self, name: &str) -> String {
        match self.0 {
            Lang::Uk | Lang::Ru => format!("Файл: {name}"),
            Lang::En => format!("File: {name}"),
        }
    }

    pub fn trim_need_time(self) -> &'static str {
        self.pick(
            "Вкажіть час «Від» або «До»",
            "Specify 'From' or 'To' time",
            "Укажите время «От» или «До»",
        )
    }

    pub fn trim_saved(self, name: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Кліп збережено: {name}"),
            Lang::En => format!("Clip saved: {name}"),
            Lang::Ru => format!("Клип сохранён: {name}"),
        }
    }

    pub fn trim_err(self, err: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Помилка обрізки: {err}"),
            Lang::En => format!("Trim error: {err}"),
            Lang::Ru => format!("Ошибка обрезки: {err}"),
        }
    }

    pub fn trim_unsupported(self) -> &'static str {
        self.pick(
            "Обрізка підтримується для MP4, M4A, MOV, MP3 та WAV",
            "Trimming is supported for MP4, M4A, MOV, MP3 and WAV",
            "Обрезка поддерживается для MP4, M4A, MOV, MP3 и WAV",
        )
    }

    pub fn media_filter(self) -> &'static str {
        self.pick("Медіа", "Media", "Медиа")
    }

    pub fn probe_title(self) -> &'static str {
        self.pick(
            "Перевірка посилання перед завантаженням",
            "Inspect URL before downloading",
            "Проверка ссылки перед загрузкой",
        )
    }

    pub fn probe_desc(self) -> &'static str {
        self.pick(
            "Покаже ім'я, розмір файлу та чи підтримує сервер багатопоточність.",
            "Shows filename, file size, and whether multi-threaded downloads are supported.",
            "Покажет имя, размер файла и поддерживает ли сервер многопоточность.",
        )
    }

    pub fn btn_probe(self) -> &'static str {
        self.pick("Перевірити", "Inspect", "Проверить")
    }

    pub fn probe_idle(self) -> &'static str {
        self.pick(
            "Вставте посилання та натисніть «Перевірити».",
            "Paste a link and click 'Inspect'.",
            "Вставьте ссылку и нажмите «Проверить».",
        )
    }

    pub fn probe_loading(self) -> &'static str {
        self.pick(
            "Перевіряємо відповідь сервера...",
            "Checking server response...",
            "Проверяем ответ сервера...",
        )
    }

    pub fn probe_filename(self) -> &'static str {
        self.pick("Ім'я файлу:", "Filename:", "Имя файла:")
    }

    pub fn probe_size(self) -> &'static str {
        self.pick("Розмір:", "Size:", "Размер:")
    }

    pub fn probe_unknown_size(self) -> &'static str {
        self.pick(
            "Не вказано сервером",
            "Not specified by server",
            "Не указан сервером",
        )
    }

    pub fn probe_accel(self) -> &'static str {
        self.pick("Прискорення:", "Acceleration:", "Ускорение:")
    }

    pub fn probe_ranges_yes(self) -> &'static str {
        self.pick(
            "Так — багатопотокове завантаження та пауза працюють",
            "Yes — multi-threaded download and pause supported",
            "Да — многопоточная загрузка и пауза работают",
        )
    }

    pub fn probe_ranges_no(self) -> &'static str {
        self.pick(
            "Ні — сервер віддає лише в 1 потік",
            "No — server supports single stream only",
            "Нет — сервер отдаёт только в 1 поток",
        )
    }

    pub fn btn_download_this(self) -> &'static str {
        self.pick("Завантажити цей файл", "Download this file", "Скачать этот файл")
    }

    pub fn hash_title(self) -> &'static str {
        self.pick(
            "Перевірка контрольної суми (SHA-256)",
            "Checksum verification (SHA-256)",
            "Проверка контрольной суммы (SHA-256)",
        )
    }

    pub fn hash_desc(self) -> &'static str {
        self.pick(
            "Оберіть файл або перетягніть його у вікно, щоб порахувати SHA-256 і звірити з еталоном.",
            "Choose a file or drop it into the window to compute SHA-256 and compare with an expected hash.",
            "Выберите файл или перетащите его в окно, чтобы посчитать SHA-256 и сверить с эталоном.",
        )
    }

    pub fn btn_pick_file(self) -> &'static str {
        self.pick("Обрати файл...", "Choose file...", "Выбрать файл...")
    }

    pub fn btn_last_downloaded(self) -> &'static str {
        self.pick("Останній завантажений", "Last downloaded", "Последний скачанный")
    }

    pub fn lbl_expected_hash(self) -> &'static str {
        self.pick("Еталон:", "Expected:", "Эталон:")
    }

    pub fn expected_hash_hint(self) -> &'static str {
        self.pick(
            "Вставте очікуваний SHA-256 (необов'язково)",
            "Paste expected SHA-256 (optional)",
            "Вставьте ожидаемый SHA-256 (необязательно)",
        )
    }

    pub fn hash_no_file(self) -> &'static str {
        self.pick("Файл не обрано.", "No file selected.", "Файл не выбран.")
    }

    pub fn hash_computing(self, name: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Обчислюємо SHA-256 для «{name}»..."),
            Lang::En => format!("Computing SHA-256 for '{name}'..."),
            Lang::Ru => format!("Считаем SHA-256 для «{name}»..."),
        }
    }

    pub fn btn_copy(self) -> &'static str {
        self.pick("Копіювати", "Copy", "Копировать")
    }

    pub fn hash_copied(self) -> &'static str {
        self.pick(
            "SHA-256 скопійовано в буфер",
            "SHA-256 copied to clipboard",
            "SHA-256 скопирован в буфер",
        )
    }

    pub fn hash_match(self) -> &'static str {
        self.pick("Збігається ✓", "Match ✓", "Совпадает ✓")
    }

    pub fn hash_mismatch(self) -> &'static str {
        self.pick("Не збігається ✕", "Mismatch ✕", "Не совпадает ✕")
    }

    pub fn settings_title(self) -> &'static str {
        self.pick("Налаштування", "Settings", "Настройки")
    }

    pub fn lbl_language(self) -> &'static str {
        self.pick("Мова інтерфейсу:", "Language:", "Язык интерфейса:")
    }

    pub fn chk_auto_sort(self) -> &'static str {
        self.pick(
            "Створювати папку WarpDL і сортувати медіа за категоріями",
            "Create WarpDL folder and sort media into categories",
            "Создавать папку WarpDL и сортировать медиа по категориям",
        )
    }

    pub fn auto_sort_desc(self) -> &'static str {
        self.pick(
            "Усередині шляху створюється WarpDL\\Video (YouTube/TikTok/Instagram/X/Pinterest), Audio, Images, Archives, Programs, Documents.",
            "Creates WarpDL\\Video, Audio, Images, Archives, Programs, Documents inside the folder.",
            "Внутри пути создаётся WarpDL\\Video (YouTube/TikTok/Instagram/X/Pinterest), Audio, Images, Archives, Programs, Documents.",
        )
    }

    pub fn lbl_default_dir(self) -> &'static str {
        self.pick(
            "Папка збереження за замовчуванням:",
            "Default download folder:",
            "Папка сохранения по умолчанию:",
        )
    }

    pub fn lbl_default_threads(self, threads: usize) -> String {
        match self.0 {
            Lang::Uk => format!("Потоків за замовчуванням (великі файли): {threads}"),
            Lang::En => format!("Default threads (large files): {threads}"),
            Lang::Ru => format!("Потоков по умолчанию (крупные файлы): {threads}"),
        }
    }

    pub fn lbl_max_concurrent(self, max_c: usize) -> String {
        match self.0 {
            Lang::Uk => format!("Максимум одночасних завантажень: {max_c}"),
            Lang::En => format!("Max concurrent downloads: {max_c}"),
            Lang::Ru => format!("Максимум одновременных загрузок: {max_c}"),
        }
    }

    pub fn chk_autostart(self) -> &'static str {
        self.pick(
            "Запускати WarpDL разом із Windows (згорнутим у трей)",
            "Start WarpDL with Windows (minimized to tray)",
            "Запускать WarpDL вместе с Windows (свёрнутым в трей)",
        )
    }

    pub fn browser_title(self) -> &'static str {
        self.pick(
            "Інтеграція з браузером",
            "Browser integration",
            "Интеграция с браузером",
        )
    }

    pub fn bridge_active(self, port: u16) -> String {
        match self.0 {
            Lang::Uk => format!("Активно · 127.0.0.1:{port}"),
            Lang::En => format!("Active · 127.0.0.1:{port}"),
            Lang::Ru => format!("Активно · 127.0.0.1:{port}"),
        }
    }

    pub fn bridge_busy(self) -> &'static str {
        self.pick("Порт зайнятий", "Port in use", "Порт занят")
    }

    pub fn browser_desc(self) -> &'static str {
        self.pick(
            "Коли WarpDL запущено або згорнуто в трей (↓), розширення автоматично перехоплює завантаження з браузера.",
            "While WarpDL is running or minimized to tray (↓), the extension automatically captures browser downloads.",
            "Когда WarpDL запущен или свёрнут в трей (↓), расширение автоматически перехватывает загрузки из браузера.",
        )
    }

    pub fn btn_open_ext(self) -> &'static str {
        self.pick(
            "Відкрити папку WarpDL-Extension",
            "Open WarpDL-Extension folder",
            "Открыть папку WarpDL-Extension",
        )
    }

    pub fn btn_copy_ext(self) -> &'static str {
        self.pick(
            "Скопіювати шлях розширення",
            "Copy extension path",
            "Скопировать путь расширения",
        )
    }

    pub fn ext_copied(self) -> &'static str {
        self.pick(
            "Шлях до WarpDL-Extension скопійовано — завантажте папку на сторінці розширень браузера",
            "WarpDL-Extension path copied — load the folder on your browser's extensions page",
            "Путь к WarpDL-Extension скопирован — загрузите папку на странице расширений браузера",
        )
    }

    pub fn chk_auto_clipboard(self) -> &'static str {
        self.pick(
            "Автопідставляти скопійовані http/https посилання з буфера обміну",
            "Auto-fill copied http/https links from clipboard",
            "Автоподставлять скопированные http/https ссылки из буфера обмена",
        )
    }

    pub fn err_invalid_url(self) -> &'static str {
        self.pick(
            "Вкажіть пряме посилання, що починається з http:// або https://",
            "Enter a direct link starting with http:// or https://",
            "Укажите прямую ссылку, начинающуюся с http:// или https://",
        )
    }

    pub fn toast_folder_set(self, path: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Папка збереження: {path}"),
            Lang::En => format!("Download folder: {path}"),
            Lang::Ru => format!("Папка сохранения: {path}"),
        }
    }

    pub fn toast_url_from_file(self) -> &'static str {
        self.pick(
            "Посилання з файлу підставлено",
            "Link from file filled in",
            "Ссылка из файла подставлена",
        )
    }

    pub fn toast_queued(self, count: usize) -> String {
        match self.0 {
            Lang::Uk => format!("Додано посилань у чергу: {count}"),
            Lang::En => format!("Added links to queue: {count}"),
            Lang::Ru => format!("Добавлено ссылок в очередь: {count}"),
        }
    }

    pub fn toast_saving_exit(self) -> &'static str {
        self.pick(
            "Зберігаємо прогрес завантажень перед виходом...",
            "Saving download progress before exit...",
            "Сохраняем прогресс загрузок перед выходом...",
        )
    }

    pub fn toast_extracting_audio(self) -> &'static str {
        self.pick(
            "Витягування аудіодоріжки M4A...",
            "Extracting M4A audio track...",
            "Извлечение аудиодорожки M4A...",
        )
    }

    pub fn toast_audio_unsupported(self) -> &'static str {
        self.pick(
            "Витягування аудіо підтримується для MP4/MOV файлів",
            "Audio extraction is supported for MP4/MOV files",
            "Извлечение аудио поддерживается для MP4/MOV файлов",
        )
    }

    pub fn toast_audio_done(self, fname: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Аудіо витягнуто: {fname}"),
            Lang::En => format!("Audio extracted: {fname}"),
            Lang::Ru => format!("Аудио извлечено: {fname}"),
        }
    }

    pub fn toast_audio_err(self, err: &str) -> String {
        match self.0 {
            Lang::Uk => format!("Помилка витягування аудіо: {err}"),
            Lang::En => format!("Audio extraction error: {err}"),
            Lang::Ru => format!("Ошибка извлечения аудио: {err}"),
        }
    }

    pub fn err_file_missing(self) -> &'static str {
        self.pick(
            "Файл не знайдено на диску",
            "File not found on disk",
            "Файл не найден на диске",
        )
    }

    pub fn err_interrupted(self) -> &'static str {
        self.pick(
            "Перервано при закритті",
            "Interrupted on close",
            "Прервано при закрытии",
        )
    }

    pub fn err_incomplete(self) -> &'static str {
        self.pick(
            "Завантаження не завершено",
            "Download incomplete",
            "Загрузка не завершена",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_code_roundtrip_and_aliases() {
        assert_eq!(Lang::from_code("uk-UA"), Some(Lang::Uk));
        assert_eq!(Lang::from_code("ua"), Some(Lang::Uk));
        assert_eq!(Lang::from_code("en-US"), Some(Lang::En));
        assert_eq!(Lang::from_code("ru-RU"), Some(Lang::Ru));
        assert_eq!(Lang::from_code("fr-FR"), None);
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
    }

    #[test]
    fn translations_and_units_differ_per_lang() {
        assert_eq!(Tr(Lang::Uk).nav_settings(), "Налаштування");
        assert_eq!(Tr(Lang::En).nav_settings(), "Settings");
        assert_eq!(Tr(Lang::Ru).nav_settings(), "Настройки");
        assert_eq!(fmt_bytes(Lang::En, 1024), "1 KB");
        assert_eq!(fmt_bytes(Lang::Uk, 1024), "1 КБ");
    }
}
