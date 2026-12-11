# Privacy Policy — WarpDL / Політика конфіденційності — WarpDL

_Last updated: 2026-12-11_

## English

### Overview
**WarpDL - Download Accelerator** is a local-first browser extension that works exclusively with the **WarpDL desktop application** running on your own computer (`http://127.0.0.1:48921`).

### Data Collection and Transmission
- **No external servers or analytics:** WarpDL does not collect, sell, track, or transmit your browsing history, personal data, telemetry, or analytics to any third-party servers.
- **Localhost-only communication:** When you trigger or intercept a download, the extension sends only the necessary download metadata (target URL, suggested filename, optional referer/User-Agent, optional cookies for authenticated/protected file downloads, and selected trim/audio/folder preferences) directly to your local WarpDL desktop instance at `http://127.0.0.1:48921`.
- **Local storage only:** Preferences such as selected UI language, download capture toggles, minimum capture size threshold, destination folder path, and detected per-tab stream metadata are stored strictly locally inside `chrome.storage.local` and in-memory browser session state.

### Browser Permissions Justification (Chrome Web Store / Edge Add-ons)
- **`downloads`**: Intercepts standard browser file downloads (when enabled by the user and above the configured size threshold) and hands them off to WarpDL for multi-threaded acceleration.
- **`contextMenus`**: Adds the right-click *"Download with WarpDL"* menu item for links, videos, audio, and images.
- **`storage`**: Persists user preferences (language, capture rules, minimum file size, folder sorting, and destination path) in `chrome.storage.local`.
- **`cookies`**: Reads session cookies strictly when handing off authenticated file/media downloads to the local WarpDL desktop engine so private/logged-in downloads do not fail with HTTP 401/403. Cookies are never sent anywhere outside `127.0.0.1`.
- **`notifications`**: Displays desktop notifications when downloads finish, with quick actions to open the file or folder.
- **`alarms`**: Periodically polls local bridge download progress while active transfers are running and keeps service worker state synchronized with the desktop app.
- **`tabs`**: Inspects the active tab URL/title to detect supported pages and deliver media resolution responses back to the initiating tab.
- **`webRequest`**: Observes network stream requests (MP4, HLS `.m3u8`, DASH `.mpd`, MP3/M4A/WEBM) in the active tab so the universal page detector can offer downloadable video/audio streams.
- **`offscreen`**: Runs an offscreen document when needed to handle browser-side preview/audio playback or MV3 background helpers that cannot run directly in a service worker.
- **Host permissions (`http://127.0.0.1:48921/*` and `<all_urls>`)**: `127.0.0.1:48921` communicates with the local WarpDL desktop bridge; `<all_urls>` is required because downloads, right-click targets, and HTML5/HLS/DASH streams can originate on any website the user visits.

### Contact
For questions or privacy requests, please open an issue in the WarpDL project repository.

---

## Українська

### Загальні положення
**WarpDL - Прискорювач завантажень** — це локальне розширення для браузера, яке працює виключно у зв'язці з десктопним додатком **WarpDL**, запущеним на вашому комп'ютері (`http://127.0.0.1:48921`).

### Збір і передача даних
- **Жодних сторонніх серверів чи аналітики:** WarpDL не збирає, не продає, не відстежує й не передає історію переглядів, персональні дані, телеметрію або аналітику на будь-які зовнішні сервери.
- **Обмін лише через localhost:** Коли ви ініціюєте або перехоплюєте завантаження, розширення передає виключно потрібні метадані завантаження (URL файлу, ім'я файлу, опційні заголовки Referer/User-Agent, cookies для авторизованих завантажень і вибрані налаштування обрізання/папки) безпосередньо до вашого локального додатку WarpDL на `http://127.0.0.1:48921`.
- **Лише локальне зберігання:** Налаштування користувача (мова інтерфейсу, параметри перехоплення, мінімальний поріг розміру, шлях збереження, а також тимчасові медіа-потоки поточної вкладки) зберігаються виключно локально в `chrome.storage.local` та оперативній пам'яті браузера.

### Пояснення дозволів (для Chrome Web Store / Edge Add-ons)
- **`downloads`**: Перехоплює стандартні завантаження браузера (коли функцію увімкнено користувачем і розмір перевищує поріг) та передає їх у WarpDL для багатопотокового прискорення.
- **`contextMenus`**: Додає пункт контекстного меню *«Завантажити через WarpDL»* для посилань, відео, аудіо та зображень.
- **`storage`**: Зберігає налаштування користувача (мову, правила перехоплення, мінімальний розмір, сортування та папку призначення) у `chrome.storage.local`.
- **`cookies`**: Зчитує cookies сесії лише під час передачі авторизованих завантажень у локальний рушій WarpDL, щоб файли, які потребують входу в акаунт, не повертали HTTP 401/403. Cookies ніколи не передаються за межі `127.0.0.1`.
- **`notifications`**: Показує сповіщення про завершення завантаження зі швидким переходом до файлу або папки.
- **`alarms`**: Періодично оновлює прогрес активних завантажень від локального мосту та синхронізує стан service worker із програмою.
- **`tabs`**: Перевіряє URL/заголовок активної вкладки для визначення підтримуваних сторінок та повернення результатів пошуку медіа у відповідну вкладку.
- **`webRequest`**: Відстежує запити медіапотоків (MP4, HLS `.m3u8`, DASH `.mpd`, MP3/M4A/WEBM) у вкладці, щоб універсальний детектор міг запропонувати завантаження відео чи аудіо зі сторінки.
- **`offscreen`**: Використовує offscreen-документ для допоміжних операцій відтворення/фонової обробки у Manifest V3, недоступних напряму в service worker.
- **Доступи до хостів (`http://127.0.0.1:48921/*` та `<all_urls>`)**: `127.0.0.1:48921` — локальний міст WarpDL на ПК користувача; `<all_urls>` потрібен тому, що завантаження файлів і медіапотоки HLS/DASH/MP4 можуть знаходитися на будь-якому сайті, який відвідує користувач.
