(() => {
  if (globalThis.WarpDLShared) return;

  const SC_RESERVED_ROOTS = new Set([
    "you", "discover", "feed", "library", "stream", "search",
    "upload", "pro", "charts", "stations", "tags", "playlists", "popular",
    "connect", "signin", "signup", "jobs", "press", "mobile", "apps",
    "terms-of-use", "privacy", "imprint", "pages", "messages", "notifications", "settings", "people"
  ]);

  const SC_RESERVED_SEGMENTS = new Set([
    "tracks", "albums", "sets", "reposts", "likes", "followers",
    "following", "popular-tracks", "comments", "spotlight", "recommended",
    "stations", "stream", "search"
  ]);

  function fmtBytes(bytes, zeroLabel = "0 Б", lang = null) {
    if (!bytes || bytes <= 0) return zeroLabel;
    const gb = 1024 * 1024 * 1024;
    const mb = 1024 * 1024;
    const kb = 1024;
    const isEn = lang === "en";
    const uGb = isEn ? "GB" : "ГБ";
    const uMb = isEn ? "MB" : "МБ";
    const uKb = isEn ? "KB" : "КБ";
    const uB = isEn ? "B" : "Б";
    if (bytes >= gb) return `${(bytes / gb).toFixed(2)} ${uGb}`;
    if (bytes >= mb) return `${(bytes / mb).toFixed(1)} ${uMb}`;
    if (bytes >= kb) return `${Math.round(bytes / kb)} ${uKb}`;
    return `${bytes} ${uB}`;
  }

  function normalizeLang(raw) {
    const low = String(raw || "").trim().toLowerCase();
    if (low.startsWith("uk") || low.startsWith("ua")) return "uk";
    if (low.startsWith("ru")) return "ru";
    if (low.startsWith("en")) return "en";
    return null;
  }

  function detectDefaultLang() {
    try {
      const ui = globalThis.chrome && chrome.i18n && typeof chrome.i18n.getUILanguage === "function"
        ? chrome.i18n.getUILanguage()
        : (globalThis.navigator && navigator.language) || "en";
      return normalizeLang(ui) || "en";
    } catch (_) {
      return "en";
    }
  }

  const I18N_MAP = {
    uk: {
      checking: "Перевірка...",
      connected: "Підключено",
      not_running: "Не запущено",
      settings_title: "Налаштування",
      lang_label: "Мова / Language",
      save_folder: "Папка збереження",
      dest_placeholder: "Шлях завантаження...",
      browse: "Огляд",
      open: "Відкрити",
      folder_synced: "Синхронізовано з WarpDL.",
      capture_browser: "Перехоплювати завантаження браузера",
      auto_sort: "Сортувати в папку WarpDL",
      notify_done: "Сповіщати про завершення",
      min_size: "Мінімальний розмір перехоплення",
      size_all: "Усі",
      size_5: "5 МБ",
      size_25: "25 МБ",
      size_100: "100 МБ",
      yt_playlist: "YouTube Плейлист",
      yt_btn: "↓ Завантажити плейлист",
      yt_hint: "Відкриє вибір відео та якості на сторінці.",
      yt_refresh: "Оновіть вкладку YouTube (F5).",
      sc_dl_track: "↓ Завантажити трек",
      sc_dl_playlist: "↓ Завантажити плейлист",
      sc_hint_ready: "Готовий до завантаження в WarpDL.",
      sc_hint_track_ready: "Трек готовий до завантаження.",
      sc_hint_playing: "Виявлено активний трек.",
      sc_hint_none: "Відкрийте трек або увімкніть відтворення.",
      sc_hint_playlist: "Відкриє список треків плейлиста на сторінці.",
      sc_not_selected: "не обрано трек",
      sf_btn: "↓ Завантажити семпл",
      sf_ready: "Семпл готовий до завантаження.",
      sf_none: "не обрано",
      sf_hint_none: "Відкрийте семпл або натисніть Play на сторінці.",
      tt_btn: "↓ Завантажити без водяного знака",
      tt_none: "не визначено",
      tt_hint_none: "Відкрийте ролик TikTok і прокрутіть/запустіть плеєр.",
      tt_slide_audio: "Слайдшоу: фото без водяних знаків + трек.",
      tt_slide_no_audio: "Слайдшоу: фото без водяних знаків готові.",
      tt_audio_only: "Слайдшоу: доступний аудіопотік.",
      tt_video_ready: "Відео без водяного знака готове.",
      ig_btn: "↓ Завантажити медіа",
      ig_none: "не обрано",
      ig_hint_none: "Відкрийте пост або Reels в Instagram.",
      x_btn: "↓ Завантажити медіа",
      x_none: "не обрано",
      x_hint_none: "Відкрийте пост із відео або фото в X.",
      page_media: "Відео на сторінці",
      downloads: "Завантаження",
      clear: "Очистити",
      empty_list: "Поки порожньо. Вставте посилання нижче або завантажте з браузера.",
      close_player: "Закрити плеєр",
      sound: "Звук",
      volume: "Гучність",
      trim_from: "✂ Від",
      trim_to: "До",
      trim_end_ph: "кінець",
      trim_clear: "Очистити",
      url_ph: "Вставити http/https посилання...",
      trim_toggle_title: "Обрізка за часом",
      send_title: "Завантажити в WarpDL",
      dur_s: "{n}с",
      dur_m: "{m}хв",
      dur_ms: "{m}хв {s}с",
      trim_fmt_err: "Невірний формат часу обрізки (ХХ:СС).",
      trim_order_err: "Час «До» має бути більшим за «Від».",
      speed_mbs: "{n} МБ/с",
      st_done: "Готово · {s}",
      st_paused: "Пауза",
      st_queued: "У черзі...",
      st_probing: "Підключення...",
      st_cancelled: "Скасовано",
      st_failed: "Помилка",
      st_failed_err: "Помилка: {e}",
      play_title: "Слухати",
      pause: "Пауза",
      cancel: "Скасувати",
      resume: "Продовжити",
      retry: "Повтор",
      remove_title: "Прибрати зі списку",
      folder_btn: "Папка",
      m4a_title: "Витягнути аудіодоріжку (M4A)",
      open_file: "Відкрити",
      collapse: "Згорнути",
      expand_files: "Показати файли",
      grp_done: "Готово {d}/{t}",
      grp_active: "активно: {n}",
      grp_failed: "помилок: {n}",
      folder_saved: "Папку збережено в WarpDL.",
      saved_ext_offline: "Збережено в розширенні (WarpDL не запущено).",
      saved_ext_run: "Збережено в розширенні (запустіть WarpDL).",
      sort_saved: "Налаштування сортування збережено.",
      lang_saved: "Мову збережено.",
      pick_opening: "Відкриваємо вікно вибору папки у WarpDL...",
      pick_updated: "Папку оновлено.",
      pick_choose_win: "Оберіть папку у вікні WarpDL.",
      pick_cancelled: "Вибір скасовано.",
      pick_resp_err: "Помилка відповіді WarpDL.",
      pick_need_app: "Запустіть WarpDL.exe для «Огляд».",
      sc_offline: "Запустіть WarpDL на ПК.",
      sc_no_cid: "Не знайдено client_id, оновіть сторінку SoundCloud (F5).",
      sc_not_track: "Відкрийте сторінку конкретного треку.",
      sc_region: "Трек недоступний у цьому регіоні.",
      sc_drm: "Трек захищено DRM на SoundCloud.",
      sc_no_stream: "Трек не має доступного аудіопотоку.",
      sending: "Надсилання...",
      sent_ok: "✓ У WarpDL: {name}",
      run_pc: "Запустіть WarpDL на ПК.",
      send_fail: "Не вдалося надіслати.",
      dl_btn: "Завантажити",
      dl_err: "Помилка",
      audio_word: "Аудіо",
      video_word: "Відео",
      photo_count: "{n} фото",
      media_count: "{n} медіа",
      dl_slideshow: "↓ Завантажити слайдшоу ({n} фото)",
      dl_all: "↓ Завантажити все ({n})",
      carousel_ready: "Карусель: {n} фото/відео готові.",
      dl_video: "↓ Завантажити відео",
      dl_photo: "↓ Завантажити фото",
      pl_loading: "Завантаження плейлиста...",
      getting_stream: "Отримання потоку...",
      searching_audio: "Шукаємо аудіопотік...",
      bg_err: "Не вдалося зв'язатися з фоновим сервісом.",
      invalid_url: "Введіть коректне http:// або https:// посилання.",
      sf_fetching: "Отримання аудіо SampleFocus...",
      added_name: "✓ Додано: {name}",
      sf_open_hint: "Відкрийте сторінку семпла в браузері та натисніть «↓ WarpDL».",
      sf_err: "Помилка SampleFocus: {e}",
      sc_fetching: "Отримання аудіопотоку SoundCloud...",
      tt_fetching: "Отримання відео TikTok без водяного знака...",
      tt_open_hint: "Відкрийте це відео в TikTok і натисніть кнопку WarpDL.",
      tt_err: "Помилка TikTok: {e}",
      ig_fetching: "Отримання медіа Instagram...",
      ig_open_hint: "Відкрийте цей пост/Reels в Instagram і натисніть кнопку WarpDL.",
      x_fetching: "Отримання медіа X (Twitter)...",
      x_open_hint: "Відкрийте цей пост у X і натисніть кнопку WarpDL.",
      add_err: "Помилка додавання посилання у WarpDL.",
      sent_short: "✓ Надіслано в WarpDL",
      ctx_menu: "Завантажити через WarpDL",
      notif_done_title: "WarpDL: Завантаження завершено",
      notif_open_folder: "Відкрити папку",
      notif_open_file: "Відкрити файл",
      player_unsupported: "Плеєр не підтримується цим браузером",
      audio_default: "Аудіо",
      no_stream: "немає потоку",
      no_video: "немає відео",
      media_word: "медіа",
      wpl_title_default: "Плейлист",
      wpl_sub_items: "{n} ел.",
      wpl_qlabel: "Якість для завантаження:",
      wpl_folder: "Зберігати в окрему папку плейлиста",
      wpl_selected_partial: "Вибрано: {n} із {t} (усього {all})",
      wpl_selected: "Вибрано: {n} із {t}",
      wpl_deselect_all: "Зняти все",
      wpl_select_all: "Вибрати все",
      wpl_go: "↓ Завантажити ({n})",
      wpl_need_one: "Виберіть хоча б один елемент",
      ui_starting_name: "Запуск: {name}",
      ui_starting_warpdl_for: "Запуск WarpDL для: {name}",
      ui_starting_warpdl_name: "Запуск WarpDL: {name}",
      ui_in_warpdl_name: "У WarpDL: {name}",
      ui_sent_state: "Надіслано",
      ui_send_failed: "Не вдалося передати завантаження у WarpDL",
      ui_send_err: "Помилка надсилання у WarpDL",
      ui_dl_via_warpdl: "Завантажити через WarpDL",
      sf_no_audio: "Не знайдено аудіопотік семпла",
      sf_refresh: "Оновіть вкладку SampleFocus (F5)",
      sf_dl_sample_title: "Завантажити {name} у WarpDL",
      univ_stream_fail: "Не вдалося передати потік у WarpDL",
      univ_conn_err: "Помилка зв'язку з WarpDL",
      univ_pill_title: "Завантажити відео через WarpDL",
      univ_no_stream: "Потік ще не знайдено — запустіть відео та повторіть",
      ig_searching: "Пошук...",
      ig_not_found: "Не вдалося знайти медіа. Відкрийте пост або Reels і повторіть.",
      x_not_found: "Медіа не знайдено. Спробуйте відкрити пост і повторити.",
      x_btn_title: "Завантажити медіа через WarpDL",
      tt_searching_video: "Пошук відео...",
      tt_dl_video_label: "Завантажити відео",
      tt_no_wm_err: "Не вдалося отримати відео без водяного знака. Відкрийте ролик і повторіть.",
      tt_photos_track: "{n} фото + трек",
      tt_photos_only: "{n} фото",
      tt_slideshow_fail: "Не вдалося передати слайдшоу у WarpDL",
      tt_btn_title: "Завантажити без водяного знака через WarpDL",
      tt_float_title: "Завантажити активне відео без водяного знака через WarpDL",
      sc_refresh: "Оновіть вкладку SoundCloud (F5)",
      sc_no_track_det: "Не вдалося визначити трек",
      sc_stream_err: "Помилка потоку: {e}",
      sc_menu_dl: "Завантажити в WarpDL",
      sc_open_pl: "Відкрийте сторінку плейлиста SoundCloud",
      sc_pl_loading: "Завантаження треків плейлиста...",
      sc_pl_no_key: "Не знайдено ключ SoundCloud — оновіть сторінку (F5).",
      sc_pl_fail: "Не вдалося завантажити плейлист. Оновіть сторінку (F5).",
      sc_pl_title_def: "SoundCloud Плейлист",
      sc_pl_sub_avail: "SoundCloud · доступно {p} із {t} треків",
      sc_pl_sub_all: "SoundCloud · {t} треків",
      sc_pl_dl_prog: "Завантаження {i} із {t}...",
      sc_pl_skipped: " (пропущено: {n})",
      sc_pl_added: "У WarpDL додано: {n} треків{tail}",
      sc_pl_add_fail: "Не вдалося додати треки. Запустіть WarpDL.",
      yt_pl_not_found: "Плейлист не знайдено на сторінці",
      yt_pl_loading: "Завантаження списку плейлиста...",
      yt_pl_fail: "Не вдалося завантажити плейлист. Оновіть сторінку (F5).",
      yt_pl_sub: "YouTube · {n} відео",
      yt_q_max: "Макс MP4",
      yt_q_audio: "Аудіо M4A",
      yt_pl_prog: "Обробка {i} із {t}...",
      yt_pl_added: "У WarpDL додано: {n} відео{tail}",
      yt_pl_add_fail: "Не вдалося додати відео з плейлиста. Запустіть WarpDL.",
      yt_track_orig: "Оригінал",
      yt_stable_tag: " · стабільний",
      yt_audio_only: "Лише аудіо (M4A)",
      yt_open_video: "Відкрийте сторінку відео YouTube",
      yt_hdr_loading: "WarpDL - Вибір якості",
      yt_fmt_loading: "Завантаження форматів...",
      yt_fmt_fail: "Не вдалося отримати формати: {e}",
      yt_err_word: "помилка",
      yt_hdr_pick: "Вибір якості (MP4 + аудіо)",
      yt_dl_full_pl: "↓ Завантажити весь плейлист...",
      yt_trim_opt_title: "Обрізання фрагмента (необов'язково)",
      yt_trim_start_title: "Початок (напр. 1:20)",
      yt_snap_start_title: "Взяти поточний час відео у «Від»",
      yt_trim_end_title: "Кінець (напр. 2:45)",
      yt_snap_end_title: "Взяти поточний час відео у «До»",
      yt_trim_reset_title: "Скинути обрізання",
      yt_audio_track: "Озвучка:",
      yt_no_mp4: "Немає доступних MP4 потоків",
      yt_trim_fmt_err: "Невірний формат часу (використовуйте ХВ:СС)",
      yt_start_err: "Помилка запуску: {e}",
      yt_pl_btn_title: "Завантажити плейлист через WarpDL",
      yt_pl_btn_label: "Завантажити плейлист",
      yt_btn_title: "Завантажити відео через WarpDL (з вибором якості)",
      sc_region_short: "Недоступний у регіоні",
      sc_pl_tracks_summary: "{title} ({n} треків)",
      offscreen_play_err: "Не вдалося відтворити трек",
      offscreen_err_generic: "Помилка відтворення",
      app_req_title: "Потрібен десктопний WarpDL",
      app_req_desc: "Встановіть програму для Windows (0% CPU у треї) або запустіть її, якщо вже встановлена.",
      app_req_dl: "↓ Завантажити WarpDL",
      app_req_wake: "Запустити"
    },
    en: {
      checking: "Checking...",
      connected: "Connected",
      not_running: "Not running",
      settings_title: "Settings",
      lang_label: "Language",
      save_folder: "Download folder",
      dest_placeholder: "Download path...",
      browse: "Browse",
      open: "Open",
      folder_synced: "Synced with WarpDL.",
      capture_browser: "Capture browser downloads",
      auto_sort: "Sort into WarpDL folders",
      notify_done: "Notify on completion",
      min_size: "Minimum capture size",
      size_all: "All",
      size_5: "5 MB",
      size_25: "25 MB",
      size_100: "100 MB",
      yt_playlist: "YouTube Playlist",
      yt_btn: "↓ Download playlist",
      yt_hint: "Opens video and quality selection on the page.",
      yt_refresh: "Refresh the YouTube tab (F5).",
      sc_dl_track: "↓ Download track",
      sc_dl_playlist: "↓ Download playlist",
      sc_hint_ready: "Ready to download in WarpDL.",
      sc_hint_track_ready: "Track ready to download.",
      sc_hint_playing: "Playing track detected.",
      sc_hint_none: "Open a track or start playback.",
      sc_hint_playlist: "Opens the playlist track selector on the page.",
      sc_not_selected: "no track selected",
      sf_btn: "↓ Download sample",
      sf_ready: "Sample ready to download.",
      sf_none: "none selected",
      sf_hint_none: "Open a sample or press Play on the page.",
      tt_btn: "↓ Download without watermark",
      tt_none: "not detected",
      tt_hint_none: "Open a TikTok video and scroll or start playback.",
      tt_slide_audio: "Slideshow: clean photos + track.",
      tt_slide_no_audio: "Slideshow: clean photos ready.",
      tt_audio_only: "Slideshow: audio stream available.",
      tt_video_ready: "Video without watermark ready.",
      ig_btn: "↓ Download media",
      ig_none: "none selected",
      ig_hint_none: "Open a post or Reels on Instagram.",
      x_btn: "↓ Download media",
      x_none: "none selected",
      x_hint_none: "Open a post with video or photo on X.",
      page_media: "Media on page",
      downloads: "Downloads",
      clear: "Clear",
      empty_list: "Empty so far. Paste a link below or download from the browser.",
      close_player: "Close player",
      sound: "Mute / unmute",
      volume: "Volume",
      trim_from: "✂ From",
      trim_to: "To",
      trim_end_ph: "end",
      trim_clear: "Clear",
      url_ph: "Paste http/https link...",
      trim_toggle_title: "Trim by time",
      send_title: "Download with WarpDL",
      dur_s: "{n}s",
      dur_m: "{m}m",
      dur_ms: "{m}m {s}s",
      trim_fmt_err: "Invalid trim time format (MM:SS).",
      trim_order_err: "'To' time must be greater than 'From'.",
      speed_mbs: "{n} MB/s",
      st_done: "Done · {s}",
      st_paused: "Paused",
      st_queued: "Queued...",
      st_probing: "Connecting...",
      st_cancelled: "Cancelled",
      st_failed: "Failed",
      st_failed_err: "Error: {e}",
      play_title: "Play",
      pause: "Pause",
      cancel: "Cancel",
      resume: "Resume",
      retry: "Retry",
      remove_title: "Remove from list",
      folder_btn: "Folder",
      m4a_title: "Extract audio track (M4A)",
      open_file: "Open",
      collapse: "Collapse",
      expand_files: "Show files",
      grp_done: "Done {d}/{t}",
      grp_active: "active: {n}",
      grp_failed: "failed: {n}",
      folder_saved: "Folder saved in WarpDL.",
      saved_ext_offline: "Saved in extension (WarpDL is not running).",
      saved_ext_run: "Saved in extension (start WarpDL).",
      sort_saved: "Sorting setting saved.",
      lang_saved: "Language saved.",
      pick_opening: "Opening folder picker in WarpDL...",
      pick_updated: "Folder updated.",
      pick_choose_win: "Choose a folder in the WarpDL window.",
      pick_cancelled: "Selection cancelled.",
      pick_resp_err: "WarpDL response error.",
      pick_need_app: "Start WarpDL.exe to use Browse.",
      sc_offline: "Start WarpDL on your PC.",
      sc_no_cid: "client_id not found, refresh SoundCloud (F5).",
      sc_not_track: "Open a specific track page.",
      sc_region: "Track is unavailable in this region.",
      sc_drm: "Track is DRM-protected on SoundCloud.",
      sc_no_stream: "No playable audio stream found.",
      sending: "Sending...",
      sent_ok: "✓ In WarpDL: {name}",
      run_pc: "Start WarpDL on your PC.",
      send_fail: "Failed to send.",
      dl_btn: "Download",
      dl_err: "Error",
      audio_word: "Audio",
      video_word: "Video",
      photo_count: "{n} photos",
      media_count: "{n} media",
      dl_slideshow: "↓ Download slideshow ({n} photos)",
      dl_all: "↓ Download all ({n})",
      carousel_ready: "Carousel: {n} photos/videos ready.",
      dl_video: "↓ Download video",
      dl_photo: "↓ Download photo",
      pl_loading: "Loading playlist...",
      getting_stream: "Getting stream...",
      searching_audio: "Searching for audio stream...",
      bg_err: "Failed to reach background service.",
      invalid_url: "Enter a valid http:// or https:// link.",
      sf_fetching: "Fetching SampleFocus audio...",
      added_name: "✓ Added: {name}",
      sf_open_hint: "Open the sample page in browser and click '↓ WarpDL'.",
      sf_err: "SampleFocus error: {e}",
      sc_fetching: "Fetching SoundCloud stream...",
      tt_fetching: "Fetching TikTok video without watermark...",
      tt_open_hint: "Open this video on TikTok and click the WarpDL button.",
      tt_err: "TikTok error: {e}",
      ig_fetching: "Fetching Instagram media...",
      ig_open_hint: "Open this post/Reels on Instagram and click WarpDL.",
      x_fetching: "Fetching X (Twitter) media...",
      x_open_hint: "Open this post on X and click WarpDL.",
      add_err: "Failed to add link to WarpDL.",
      sent_short: "✓ Sent to WarpDL",
      ctx_menu: "Download with WarpDL",
      notif_done_title: "WarpDL: Download completed",
      notif_open_folder: "Open folder",
      notif_open_file: "Open file",
      player_unsupported: "Player is not supported by this browser",
      audio_default: "Audio",
      no_stream: "no stream",
      no_video: "no video",
      media_word: "media",
      wpl_title_default: "Playlist",
      wpl_sub_items: "{n} items",
      wpl_qlabel: "Download quality:",
      wpl_folder: "Save into a separate playlist folder",
      wpl_selected_partial: "Selected: {n} of {t} (total {all})",
      wpl_selected: "Selected: {n} of {t}",
      wpl_deselect_all: "Deselect all",
      wpl_select_all: "Select all",
      wpl_go: "↓ Download ({n})",
      wpl_need_one: "Select at least one item",
      ui_starting_name: "Starting: {name}",
      ui_starting_warpdl_for: "Starting WarpDL for: {name}",
      ui_starting_warpdl_name: "Starting WarpDL: {name}",
      ui_in_warpdl_name: "In WarpDL: {name}",
      ui_sent_state: "Sent",
      ui_send_failed: "Failed to pass download to WarpDL",
      ui_send_err: "Error sending to WarpDL",
      ui_dl_via_warpdl: "Download with WarpDL",
      sf_no_audio: "Sample audio stream not found",
      sf_refresh: "Refresh SampleFocus tab (F5)",
      sf_dl_sample_title: "Download {name} with WarpDL",
      univ_stream_fail: "Failed to pass stream to WarpDL",
      univ_conn_err: "WarpDL connection error",
      univ_pill_title: "Download video with WarpDL",
      univ_no_stream: "Stream not found yet — play the video and retry",
      ig_searching: "Searching...",
      ig_not_found: "Media not found. Open the post or Reels and try again.",
      x_not_found: "Media not found. Try opening the post and retrying.",
      x_btn_title: "Download media with WarpDL",
      tt_searching_video: "Searching...",
      tt_dl_video_label: "Download video",
      tt_no_wm_err: "Could not get clean video without watermark. Open the video and retry.",
      tt_photos_track: "{n} photos + track",
      tt_photos_only: "{n} photos",
      tt_slideshow_fail: "Failed to send slideshow to WarpDL",
      tt_btn_title: "Download without watermark via WarpDL",
      tt_float_title: "Download active video without watermark via WarpDL",
      sc_refresh: "Refresh SoundCloud tab (F5)",
      sc_no_track_det: "Could not identify track",
      sc_stream_err: "Stream error: {e}",
      sc_menu_dl: "Download in WarpDL",
      sc_open_pl: "Open a SoundCloud playlist page",
      sc_pl_loading: "Loading playlist tracks...",
      sc_pl_no_key: "SoundCloud key not found — refresh page (F5).",
      sc_pl_fail: "Failed to load playlist. Refresh page (F5).",
      sc_pl_title_def: "SoundCloud Playlist",
      sc_pl_sub_avail: "SoundCloud · {p} of {t} tracks available",
      sc_pl_sub_all: "SoundCloud · {t} tracks",
      sc_pl_dl_prog: "Downloading {i} of {t}...",
      sc_pl_skipped: " (skipped: {n})",
      sc_pl_added: "Added to WarpDL: {n} tracks{tail}",
      sc_pl_add_fail: "Failed to add tracks. Start WarpDL.",
      yt_pl_not_found: "Playlist not found on page",
      yt_pl_loading: "Loading playlist...",
      yt_pl_fail: "Failed to load playlist. Refresh page (F5).",
      yt_pl_sub: "YouTube · {n} videos",
      yt_q_max: "Max MP4",
      yt_q_audio: "Audio M4A",
      yt_pl_prog: "Processing {i} of {t}...",
      yt_pl_added: "Added to WarpDL: {n} videos{tail}",
      yt_pl_add_fail: "Failed to add playlist videos. Start WarpDL.",
      yt_track_orig: "Original",
      yt_stable_tag: " · stable",
      yt_audio_only: "Audio only (M4A)",
      yt_open_video: "Open a YouTube video page",
      yt_hdr_loading: "WarpDL - Quality",
      yt_fmt_loading: "Loading formats...",
      yt_fmt_fail: "Failed to fetch formats: {e}",
      yt_err_word: "error",
      yt_hdr_pick: "Select quality (MP4 + audio)",
      yt_dl_full_pl: "↓ Download full playlist...",
      yt_trim_opt_title: "Trim segment (optional)",
      yt_trim_start_title: "Start (e.g. 1:20)",
      yt_snap_start_title: "Use current video time for From",
      yt_trim_end_title: "End (e.g. 2:45)",
      yt_snap_end_title: "Use current video time for To",
      yt_trim_reset_title: "Reset trim",
      yt_audio_track: "Audio:",
      yt_no_mp4: "No MP4 streams available",
      yt_trim_fmt_err: "Invalid time format (use MM:SS)",
      yt_start_err: "Launch error: {e}",
      yt_pl_btn_title: "Download playlist with WarpDL",
      yt_pl_btn_label: "Download playlist",
      yt_btn_title: "Download video with WarpDL (choose quality)",
      sc_region_short: "Unavailable in region",
      sc_pl_tracks_summary: "{title} ({n} tracks)",
      offscreen_play_err: "Failed to play track",
      offscreen_err_generic: "Playback error",
      app_req_title: "WarpDL Desktop App Required",
      app_req_desc: "Install the Windows app (0% idle CPU) or launch it if already installed.",
      app_req_dl: "↓ Download WarpDL",
      app_req_wake: "Launch"
    },
    ru: {
      checking: "Проверка...",
      connected: "Подключён",
      not_running: "Не запущен",
      settings_title: "Настройки",
      lang_label: "Язык / Language",
      save_folder: "Папка сохранения",
      dest_placeholder: "Путь загрузки...",
      browse: "Обзор",
      open: "Открыть",
      folder_synced: "Синхронизировано с WarpDL.",
      capture_browser: "Перехватывать загрузки браузера",
      auto_sort: "Сортировать в папку WarpDL",
      notify_done: "Уведомлять о завершении",
      min_size: "Минимальный размер перехвата",
      size_all: "Все",
      size_5: "5 МБ",
      size_25: "25 МБ",
      size_100: "100 МБ",
      yt_playlist: "YouTube Плейлист",
      yt_btn: "↓ Скачать плейлист",
      yt_hint: "Откроет выбор видео и качества на странице.",
      yt_refresh: "Обновите вкладку YouTube (F5).",
      sc_dl_track: "↓ Скачать трек",
      sc_dl_playlist: "↓ Скачать плейлист",
      sc_hint_ready: "Готов к загрузке в WarpDL.",
      sc_hint_track_ready: "Трек готов к загрузке.",
      sc_hint_playing: "Определён играющий трек.",
      sc_hint_none: "Откройте трек или включите воспроизведение.",
      sc_hint_playlist: "Откроет список треков плейлиста на странице.",
      sc_not_selected: "не выбран трек",
      sf_btn: "↓ Скачать сэмпл",
      sf_ready: "Сэмпл готов к загрузке.",
      sf_none: "не выбран",
      sf_hint_none: "Откройте сэмпл или нажмите Play на странице.",
      tt_btn: "↓ Скачать без водяного знака",
      tt_none: "не определено",
      tt_hint_none: "Откройте ролик TikTok и прокрутите/запустите плеер.",
      tt_slide_audio: "Слайдшоу: фото без водяных знаков + трек.",
      tt_slide_no_audio: "Слайдшоу: фото без водяных знаков готовы.",
      tt_audio_only: "Слайдшоу: доступен аудиопоток.",
      tt_video_ready: "Видео без водяного знака готово.",
      ig_btn: "↓ Скачать медиа",
      ig_none: "не выбрано",
      ig_hint_none: "Откройте пост или Reels в Instagram.",
      x_btn: "↓ Скачать медиа",
      x_none: "не выбрано",
      x_hint_none: "Откройте пост с видео или фото в X.",
      page_media: "Видео на странице",
      downloads: "Загрузки",
      clear: "Очистить",
      empty_list: "Пока пусто. Вставьте ссылку ниже или скачайте из браузера.",
      close_player: "Закрыть плеер",
      sound: "Звук",
      volume: "Громкость",
      trim_from: "✂ От",
      trim_to: "До",
      trim_end_ph: "конец",
      trim_clear: "Очистить",
      url_ph: "Вставить http/https ссылку...",
      trim_toggle_title: "Обрезка по времени",
      send_title: "Скачать в WarpDL",
      dur_s: "{n}с",
      dur_m: "{m}м",
      dur_ms: "{m}м {s}с",
      trim_fmt_err: "Неверный формат времени обрезки (ММ:СС).",
      trim_order_err: "Время «До» должно быть больше «От».",
      speed_mbs: "{n} МБ/с",
      st_done: "Готово · {s}",
      st_paused: "Пауза",
      st_queued: "В очереди...",
      st_probing: "Подключение...",
      st_cancelled: "Отменено",
      st_failed: "Ошибка",
      st_failed_err: "Ошибка: {e}",
      play_title: "Слушать",
      pause: "Пауза",
      cancel: "Отменить",
      resume: "Продолжить",
      retry: "Повтор",
      remove_title: "Убрать из списка",
      folder_btn: "Папка",
      m4a_title: "Извлечь аудиодорожку (M4A)",
      open_file: "Открыть",
      collapse: "Свернуть",
      expand_files: "Показать файлы",
      grp_done: "Готово {d}/{t}",
      grp_active: "активно: {n}",
      grp_failed: "ошибок: {n}",
      folder_saved: "Папка сохранена в WarpDL.",
      saved_ext_offline: "Сохранено в расширении (WarpDL не запущен).",
      saved_ext_run: "Сохранено в расширении (запустите WarpDL).",
      sort_saved: "Настройка сортировки сохранена.",
      lang_saved: "Язык сохранён.",
      pick_opening: "Открываем окно выбора папки в WarpDL...",
      pick_updated: "Папка обновлена.",
      pick_choose_win: "Выберите папку в окне WarpDL.",
      pick_cancelled: "Выбор отменён.",
      pick_resp_err: "Ошибка ответа WarpDL.",
      pick_need_app: "Запустите WarpDL.exe для «Обзор».",
      sc_offline: "Запустите WarpDL на ПК.",
      sc_no_cid: "Не найден client_id, обновите страницу SoundCloud (F5).",
      sc_not_track: "Откройте страницу конкретного трека.",
      sc_region: "Трек недоступен в этом регионе.",
      sc_drm: "Трек защищён DRM на SoundCloud.",
      sc_no_stream: "У трека нет доступного аудиопотока.",
      sending: "Отправка...",
      sent_ok: "✓ В WarpDL: {name}",
      run_pc: "Запустите WarpDL на ПК.",
      send_fail: "Не удалось отправить.",
      dl_btn: "Скачать",
      dl_err: "Ошибка",
      audio_word: "Аудио",
      video_word: "Видео",
      photo_count: "{n} фото",
      media_count: "{n} медиа",
      dl_slideshow: "↓ Скачать слайдшоу ({n} фото)",
      dl_all: "↓ Скачать все ({n})",
      carousel_ready: "Карусель: {n} фото/видео готовы.",
      dl_video: "↓ Скачать видео",
      dl_photo: "↓ Скачать фото",
      pl_loading: "Загрузка плейлиста...",
      getting_stream: "Получение потока...",
      searching_audio: "Ищем аудиопоток...",
      bg_err: "Не удалось связаться с фоновым сервисом.",
      invalid_url: "Введите корректную http:// или https:// ссылку.",
      sf_fetching: "Получение аудио SampleFocus...",
      added_name: "✓ Добавлено: {name}",
      sf_open_hint: "Откройте страницу сэмпла в браузере и нажмите «↓ WarpDL».",
      sf_err: "Ошибка SampleFocus: {e}",
      sc_fetching: "Получение аудиопотока SoundCloud...",
      tt_fetching: "Получение видео TikTok без водяного знака...",
      tt_open_hint: "Откройте это видео в TikTok и нажмите кнопку WarpDL.",
      tt_err: "Ошибка TikTok: {e}",
      ig_fetching: "Получение медиа Instagram...",
      ig_open_hint: "Откройте этот пост/Reels в Instagram и нажмите кнопку WarpDL.",
      x_fetching: "Получение медиа X (Twitter)...",
      x_open_hint: "Откройте этот пост в X и нажмите кнопку WarpDL.",
      add_err: "Ошибка добавления ссылки в WarpDL.",
      sent_short: "✓ Отправлено в WarpDL",
      ctx_menu: "Скачать через WarpDL",
      notif_done_title: "WarpDL: Загрузка завершена",
      notif_open_folder: "Открыть папку",
      notif_open_file: "Открыть файл",
      player_unsupported: "Плеер не поддерживается этим браузером",
      audio_default: "Аудио",
      no_stream: "нет потока",
      no_video: "нет видео",
      media_word: "медиа",
      wpl_title_default: "Плейлист",
      wpl_sub_items: "{n} элем.",
      wpl_qlabel: "Качество для скачивания:",
      wpl_folder: "Сохранять в отдельную папку плейлиста",
      wpl_selected_partial: "Выбрано: {n} из {t} (всего {all})",
      wpl_selected: "Выбрано: {n} из {t}",
      wpl_deselect_all: "Снять все",
      wpl_select_all: "Выбрать все",
      wpl_go: "↓ Скачать ({n})",
      wpl_need_one: "Выберите хотя бы один элемент",
      ui_starting_name: "Запуск: {name}",
      ui_starting_warpdl_for: "Запуск WarpDL для: {name}",
      ui_starting_warpdl_name: "Запуск WarpDL: {name}",
      ui_in_warpdl_name: "В WarpDL: {name}",
      ui_sent_state: "Отправлено",
      ui_send_failed: "Не удалось передать загрузку в WarpDL",
      ui_send_err: "Ошибка отправки в WarpDL",
      ui_dl_via_warpdl: "Скачать через WarpDL",
      sf_no_audio: "Не найден аудиопоток сэмпла",
      sf_refresh: "Обновите вкладку SampleFocus (F5)",
      sf_dl_sample_title: "Скачать {name} в WarpDL",
      univ_stream_fail: "Не удалось передать поток в WarpDL",
      univ_conn_err: "Ошибка связи с WarpDL",
      univ_pill_title: "Скачать видео через WarpDL",
      univ_no_stream: "Поток ещё не найден — запустите видео и повторите",
      ig_searching: "Поиск...",
      ig_not_found: "Не удалось найти медиа. Откройте пост или Reels и повторите.",
      x_not_found: "Медиа не найдено. Попробуйте открыть пост и повторить.",
      x_btn_title: "Скачать медиа через WarpDL",
      tt_searching_video: "Поиск видео...",
      tt_dl_video_label: "Скачать видео",
      tt_no_wm_err: "Не удалось получить видео без водяного знака. Откройте ролик и повторите.",
      tt_photos_track: "{n} фото + трек",
      tt_photos_only: "{n} фото",
      tt_slideshow_fail: "Не удалось передать слайдшоу в WarpDL",
      tt_btn_title: "Скачать без водяного знака через WarpDL",
      tt_float_title: "Скачать активное видео без водяного знака через WarpDL",
      sc_refresh: "Обновите вкладку SoundCloud (F5)",
      sc_no_track_det: "Не удалось определить трек",
      sc_stream_err: "Ошибка потока: {e}",
      sc_menu_dl: "Скачать в WarpDL",
      sc_open_pl: "Откройте страницу плейлиста SoundCloud",
      sc_pl_loading: "Загрузка треков плейлиста...",
      sc_pl_no_key: "Не найден ключ SoundCloud — обновите страницу (F5).",
      sc_pl_fail: "Не удалось загрузить плейлист. Обновите страницу (F5).",
      sc_pl_title_def: "SoundCloud Плейлист",
      sc_pl_sub_avail: "SoundCloud · доступно {p} из {t} треков",
      sc_pl_sub_all: "SoundCloud · {t} треков",
      sc_pl_dl_prog: "Загрузка {i} из {t}...",
      sc_pl_skipped: " (пропущено: {n})",
      sc_pl_added: "В WarpDL добавлено: {n} треков{tail}",
      sc_pl_add_fail: "Не удалось добавить треки. Запустите WarpDL.",
      yt_pl_not_found: "Плейлист не найден на странице",
      yt_pl_loading: "Загрузка списка плейлиста...",
      yt_pl_fail: "Не удалось загрузить плейлист. Обновите страницу (F5).",
      yt_pl_sub: "YouTube · {n} видео",
      yt_q_max: "Макс MP4",
      yt_q_audio: "Аудио M4A",
      yt_pl_prog: "Обработка {i} из {t}...",
      yt_pl_added: "В WarpDL добавлено: {n} видео{tail}",
      yt_pl_add_fail: "Не удалось добавить видео из плейлиста. Запустите WarpDL.",
      yt_track_orig: "Оригинал",
      yt_stable_tag: " · стабильный",
      yt_audio_only: "Только аудио (M4A)",
      yt_open_video: "Откройте страницу видео YouTube",
      yt_hdr_loading: "WarpDL - Выбор качества",
      yt_fmt_loading: "Загрузка форматов...",
      yt_fmt_fail: "Не удалось получить форматы: {e}",
      yt_err_word: "ошибка",
      yt_hdr_pick: "Выбор качества (MP4 + аудио)",
      yt_dl_full_pl: "↓ Скачать весь плейлист...",
      yt_trim_opt_title: "Обрезка фрагмента (необязательно)",
      yt_trim_start_title: "Начало (напр. 1:20)",
      yt_snap_start_title: "Взять текущее время видео в «От»",
      yt_trim_end_title: "Конец (напр. 2:45)",
      yt_snap_end_title: "Взять текущее время видео в «До»",
      yt_trim_reset_title: "Сбросить обрезку",
      yt_audio_track: "Озвучка:",
      yt_no_mp4: "Нет доступных MP4 потоков",
      yt_trim_fmt_err: "Неверный формат времени (используйте ММ:СС)",
      yt_start_err: "Ошибка запуска: {e}",
      yt_pl_btn_title: "Скачать плейлист через WarpDL",
      yt_pl_btn_label: "Скачать плейлист",
      yt_btn_title: "Скачать видео через WarpDL (с выбором качества)",
      sc_region_short: "Недоступен в регионе",
      sc_pl_tracks_summary: "{title} ({n} треков)",
      offscreen_play_err: "Не удалось воспроизвести трек",
      offscreen_err_generic: "Ошибка воспроизведения",
      app_req_title: "Нужен десктопный WarpDL",
      app_req_desc: "Установите программу для Windows (0% CPU в трее) или запустите её, если уже установлена.",
      app_req_dl: "↓ Скачать WarpDL",
      app_req_wake: "Запустить"
    }
  };

  let cachedExtLang = detectDefaultLang();
  try {
    const extApi = globalThis.chrome || globalThis.browser;
    if (extApi && extApi.storage && extApi.storage.local) {
      extApi.storage.local.get({ lang: "" }, (res) => {
        if (extApi.runtime && extApi.runtime.lastError) return;
        const n = normalizeLang(res && res.lang);
        if (n) cachedExtLang = n;
      });
      if (extApi.storage.onChanged && extApi.storage.onChanged.addListener) {
        extApi.storage.onChanged.addListener((changes, area) => {
          if (area !== "local" || !changes || !changes.lang) return;
          const n = normalizeLang(changes.lang.newValue);
          cachedExtLang = n || detectDefaultLang();
        });
      }
    }
  } catch (_) {}

  function getExtLang() {
    return cachedExtLang || detectDefaultLang();
  }

  function trPage(key, vars) {
    return t(getExtLang(), key, vars);
  }

  function fmtBytesPage(bytes, zeroLabel = "—") {
    return fmtBytes(bytes, zeroLabel, getExtLang());
  }

  function t(lang, key, vars) {
    const code = normalizeLang(lang) || "en";
    const dict = I18N_MAP[code] || I18N_MAP.en;
    let out = dict[key] !== undefined ? dict[key] : (I18N_MAP.en[key] !== undefined ? I18N_MAP.en[key] : key);
    if (vars && typeof vars === "object") {
      for (const [k, v] of Object.entries(vars)) {
        out = out.replaceAll(`{${k}}`, String(v));
      }
    }
    return out;
  }

  function sanitizeFilename(name) {
    return String(name || "")
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
  }

  function formatDigitsAsTimestamp(digits) {
    const d = String(digits || "").replace(/\D/g, "").slice(0, 6);
    if (d.length <= 2) return d;
    if (d.length === 3) return `${d[0]}:${d.slice(1)}`;
    if (d.length === 4) return `${d.slice(0, 2)}:${d.slice(2)}`;
    if (d.length === 5) return `${d[0]}:${d.slice(1, 3)}:${d.slice(3)}`;
    return `${d.slice(0, 2)}:${d.slice(2, 4)}:${d.slice(4)}`;
  }

  function formatTimestampInputEl(input, ev) {
    const raw = String(input.value || "");
    if (!raw) {
      delete input.dataset.manualColon;
      return "";
    }
    if (raw.includes(".") || raw.includes(",") || /[^0-9:]/.test(raw)) {
      return raw;
    }
    if (ev && ev.data === ":") {
      input.dataset.manualColon = "1";
      return raw;
    }
    if (!raw.includes(":")) {
      delete input.dataset.manualColon;
    } else if (input.dataset.manualColon === "1") {
      if (/^\d{0,2}(:\d{0,2}){1,2}$/.test(raw)) {
        return raw;
      }
      delete input.dataset.manualColon;
    }

    const sel = typeof input.selectionStart === "number" ? input.selectionStart : raw.length;
    const digitsBefore = raw.slice(0, sel).replace(/\D/g, "").length;
    const formatted = formatDigitsAsTimestamp(raw);
    if (formatted !== raw) {
      input.value = formatted;
      let nextPos = 0;
      let seen = 0;
      while (nextPos < formatted.length && seen < digitsBefore) {
        if (formatted[nextPos] >= "0" && formatted[nextPos] <= "9") seen++;
        nextPos++;
      }
      try {
        input.setSelectionRange(nextPos, nextPos);
      } catch (_) {}
    }
    return formatted;
  }

  function parseTimestamp(raw) {
    const t = String(raw || "").trim();
    if (!t) return null;
    const parts = t.split(":");
    let sec = NaN;
    if (parts.length === 1) {
      sec = Number(parts[0].replace(",", "."));
    } else if (parts.length === 2) {
      const m = Number(parts[0]);
      const s = Number(parts[1].replace(",", "."));
      if (Number.isInteger(m) && m >= 0 && s >= 0 && s < 60) sec = m * 60 + s;
    } else if (parts.length === 3) {
      const h = Number(parts[0]);
      const m = Number(parts[1]);
      const s = Number(parts[2].replace(",", "."));
      if (Number.isInteger(h) && Number.isInteger(m) && h >= 0 && m >= 0 && m < 60 && s >= 0 && s < 60) {
        sec = h * 3600 + m * 60 + s;
      }
    }
    return Number.isFinite(sec) && sec >= 0 ? sec : NaN;
  }

  function normalizeSfUrl(raw) {
    if (!raw) return null;
    try {
      const u = new URL(raw);
      if (!u.hostname.endsWith("samplefocus.com")) return null;
      const parts = u.pathname.split("/").filter(Boolean);
      if (parts.length >= 2 && parts[0] === "samples") {
        return `${u.origin}/samples/${parts[1]}`;
      }
      return null;
    } catch (_) {
      return null;
    }
  }

  function normalizeScUrl(raw, baseOrigin) {
    if (!raw) return null;
    try {
      const u = baseOrigin ? new URL(raw, baseOrigin) : new URL(raw);
      if (!u.hostname.endsWith("soundcloud.com")) return null;
      const parts = u.pathname.split("/").filter(Boolean);
      if (
        parts.length === 2 &&
        !SC_RESERVED_ROOTS.has(parts[0].toLowerCase()) &&
        !SC_RESERVED_SEGMENTS.has(parts[1].toLowerCase())
      ) {
        return `${u.origin}/${parts[0]}/${parts[1]}`;
      }
      if (
        parts.length === 3 &&
        parts[2].startsWith("s-") &&
        !SC_RESERVED_SEGMENTS.has(parts[1].toLowerCase())
      ) {
        return `${u.origin}/${parts[0]}/${parts[1]}/${parts[2]}`;
      }
      return null;
    } catch (_) {
      return null;
    }
  }

  function normalizeScSetUrl(raw, baseOrigin) {
    if (!raw) return null;
    try {
      const u = baseOrigin ? new URL(raw, baseOrigin) : new URL(raw);
      if (!u.hostname.endsWith("soundcloud.com")) return null;
      const parts = u.pathname.split("/").filter(Boolean);
      if (
        parts.length >= 3 &&
        parts[1].toLowerCase() === "sets" &&
        !SC_RESERVED_ROOTS.has(parts[0].toLowerCase())
      ) {
        if (parts.length === 4 && parts[3].startsWith("s-")) {
          return `${u.origin}/${parts[0]}/sets/${parts[2]}/${parts[3]}`;
        }
        return `${u.origin}/${parts[0]}/sets/${parts[2]}`;
      }
      return null;
    } catch (_) {
      return null;
    }
  }

  function extractTtVideoId(raw) {
    if (!raw) return null;
    try {
      const u = new URL(raw, "https://www.tiktok.com");
      if (!u.hostname.endsWith("tiktok.com")) return null;
      const m = u.pathname.match(/\/(?:video|photo|v)\/(\d{10,24})/i);
      if (m) return m[1];
      const qid = u.searchParams.get("itemId") || u.searchParams.get("share_item_id");
      if (qid && /^\d{10,24}$/.test(qid)) return qid;
      return null;
    } catch (_) {
      return null;
    }
  }

  function normalizeTtUrl(raw) {
    if (!raw) return null;
    try {
      const u = new URL(raw);
      const h = u.hostname.toLowerCase();
      if (!h.endsWith("tiktok.com")) return null;
      const parts = u.pathname.split("/").filter(Boolean);
      if (h === "vm.tiktok.com" || h === "vt.tiktok.com") {
        return parts.length >= 1 ? `${u.origin}/${parts[0]}` : null;
      }
      if (parts.length >= 2 && parts[0] === "t") {
        return `${u.origin}/t/${parts[1]}`;
      }
      if (parts.length >= 3 && parts[0].startsWith("@") && (parts[1] === "video" || parts[1] === "photo")) {
        const id = parts[2].replace(/\D/g, "");
        if (id) return `https://www.tiktok.com/${parts[0]}/${parts[1]}/${id}`;
      }
      const id = extractTtVideoId(raw);
      if (id) return `${u.origin}${u.pathname}`;
      return null;
    } catch (_) {
      return null;
    }
  }

  function pickTtUrlFromList(list) {
    if (!Array.isArray(list) || list.length === 0) return null;
    const valid = list.filter((u) => typeof u === "string" && (u.startsWith("https://") || u.startsWith("http://")));
    if (valid.length === 0) return null;
    const cdn = valid.find((u) => !u.includes("/aweme/v1/play/") && u.startsWith("https://"));
    return cdn || valid.find((u) => u.startsWith("https://")) || valid[0];
  }

  function parseTtRes(pa, gear, ratio) {
    if (pa && typeof pa === "object") {
      const w = Number(pa.Width || pa.width || 0) || 0;
      const h = Number(pa.Height || pa.height || 0) || 0;
      if (w > 0 && h > 0) return Math.min(w, h);
    }
    if (gear) {
      const m = String(gear).match(/(?:^|_)(\d{3,4})(?:_|$)/);
      if (m) return Number(m[1]) || 0;
    }
    if (ratio) {
      const m = String(ratio).match(/(\d{3,4})/);
      if (m) return Number(m[1]) || 0;
    }
    return 0;
  }

  function scoreTtCandidate(res, gear, bitrate, size, isAvc) {
    const isLowest = /^(?:lowest|adapt_lowest|lower)_/i.test(String(gear || ""));
    return (
      (res || 0) * 1_000_000_000 +
      (isLowest ? 0 : 100_000_000) +
      Math.min(Math.round((bitrate || 0) / 1000), 9_999_999) * 10 +
      (isAvc ? 1 : 0) +
      Math.min(Math.round((size || 0) / 1_000_000), 99) / 100
    );
  }

  function extractTtPlayUrl(video) {
    if (!video || typeof video !== "object") return { url: null, size: 0, quality: "", score: 0 };

    const candidates = [];
    const brList = Array.isArray(video.bitrateInfo)
      ? video.bitrateInfo
      : Array.isArray(video.bit_rate)
        ? video.bit_rate
        : [];

    for (const entry of brList) {
      if (!entry || typeof entry !== "object") continue;
      const pa = entry.PlayAddr || entry.play_addr || null;
      const urls = pa ? (pa.UrlList || pa.url_list || (typeof pa === "string" ? [pa] : [])) : [];
      const picked = pickTtUrlFromList(urls);
      if (!picked) continue;
      const codec = String(entry.CodecType || entry.codec_type || "").toLowerCase();
      const isAvc = codec.includes("h264") || codec.includes("avc");
      const bitrate = Number(entry.Bitrate || entry.bit_rate || 0) || 0;
      const size = Number((pa && (pa.DataSize || pa.data_size)) || 0) || 0;
      const gear = String(entry.GearName || entry.gear_name || "");
      const res = parseTtRes(pa, gear, null);
      const score = scoreTtCandidate(res, gear, bitrate, size, isAvc);
      candidates.push({ url: picked, size, quality: gear, res, score });
    }

    const rawPlay = video.playAddr || video.play_addr || video.PlayAddrStruct || null;
    let fallbackUrl = null;
    let paObj = null;
    if (typeof rawPlay === "string") {
      fallbackUrl = rawPlay;
    } else if (rawPlay && typeof rawPlay === "object") {
      paObj = rawPlay;
      fallbackUrl = pickTtUrlFromList(rawPlay.UrlList || rawPlay.url_list || []);
    }
    if (fallbackUrl && (fallbackUrl.startsWith("https://") || fallbackUrl.startsWith("http://"))) {
      const fSize = Number((paObj && (paObj.DataSize || paObj.data_size)) || video.size || 0) || 0;
      const fRatio = String(video.ratio || "");
      const fRes = parseTtRes(paObj, null, fRatio);
      candidates.push({
        url: fallbackUrl,
        size: fSize,
        quality: fRatio || (fRes ? `${fRes}p` : ""),
        res: fRes,
        score: scoreTtCandidate(fRes, "lowest_", Number(video.bitrate || 0) || 0, fSize, false)
      });
    }

    if (candidates.length > 0) {
      candidates.sort((a, b) => b.score - a.score || b.size - a.size);
      return {
        url: candidates[0].url,
        size: candidates[0].size,
        quality: candidates[0].quality,
        score: candidates[0].score
      };
    }

    return { url: null, size: 0, quality: "", score: 0 };
  }

  function buildTtItemRecord(item) {
    if (!item || typeof item !== "object") return null;
    const id = String(item.id || item.aweme_id || "").trim();
    if (!id || !/^\d{6,24}$/.test(id)) return null;

    let author = "";
    if (typeof item.author === "string") {
      author = item.author;
    } else if (item.author && typeof item.author === "object") {
      author = item.author.uniqueId || item.author.unique_id || item.author.nickname || "";
    }
    author = sanitizeFilename(author).replace(/^@+/, "");

    const rawDesc = String(item.desc || "").replace(/\s+/g, " ").trim();
    const shortDesc = sanitizeFilename(rawDesc).slice(0, 64).trim();

    if (item.video && typeof item.video === "object") {
      const picked = extractTtPlayUrl(item.video);
      if (picked.url) {
        const prefix = author ? `@${author}` : "tiktok";
        const base = shortDesc ? `${prefix} - ${shortDesc} [${id}]` : `${prefix} - ${id}`;
        return {
          id,
          author,
          desc: rawDesc,
          url: picked.url,
          size: picked.size,
          quality: picked.quality,
          score: picked.score || 0,
          isAudioOnly: false,
          filename: `${sanitizeFilename(base) || `tiktok_${id}`}.mp4`
        };
      }
    }

    if (item.imagePost && typeof item.imagePost === "object") {
      const prefix = author ? `@${author}` : "tiktok";
      const base = shortDesc ? `${prefix} - ${shortDesc} [${id}]` : `${prefix} - ${id}`;
      const cleanBase = sanitizeFilename(base) || `tiktok_${id}`;
      const rawImgs = Array.isArray(item.imagePost.images) ? item.imagePost.images : [];
      const images = [];
      for (let idx = 0; idx < rawImgs.length; idx += 1) {
        const entry = rawImgs[idx];
        if (!entry || typeof entry !== "object") continue;
        const imgObj = entry.imageURL || entry.imageUrl || entry.image_url || entry.displayImage || entry;
        const urlList = Array.isArray(imgObj && imgObj.urlList)
          ? imgObj.urlList
          : Array.isArray(imgObj && imgObj.url_list)
            ? imgObj.url_list
            : [];
        const picked =
          urlList.find((u) => typeof u === "string" && u.startsWith("https://") && !u.toLowerCase().includes(".webp")) ||
          urlList.find((u) => typeof u === "string" && u.startsWith("https://")) ||
          urlList.find((u) => typeof u === "string" && u.startsWith("http://"));
        if (!picked) continue;
        const low = picked.split("?")[0].toLowerCase();
        const ext = low.endsWith(".webp") ? "webp" : low.endsWith(".png") ? "png" : "jpg";
        const num = String(images.length + 1).padStart(2, "0");
        images.push({
          url: picked,
          ext,
          filename: `${cleanBase}_slide_${num}.${ext}`
        });
      }
      const musicUrl =
        item.music && typeof item.music.playUrl === "string" && item.music.playUrl.startsWith("http")
          ? item.music.playUrl
          : null;
      if (images.length > 0 || musicUrl) {
        return {
          id,
          author,
          desc: rawDesc,
          url: musicUrl || images[0].url,
          size: 0,
          quality: images.length > 0 ? `${images.length} фото` : "audio",
          score: 0,
          isAudioOnly: !images.length,
          isSlideshow: images.length > 0,
          images,
          audioUrl: musicUrl,
          audioFilename: musicUrl ? `${cleanBase}.mp3` : null,
          filename: musicUrl ? `${cleanBase}.mp3` : images[0].filename
        };
      }
    }

    return null;
  }

  function extractTtItemsFromObject(root) {
    const out = new Map();
    if (!root || typeof root !== "object") return out;
    const seen = new Set();

    function walk(node, depth) {
      if (!node || typeof node !== "object" || depth > 12 || seen.has(node)) return;
      seen.add(node);

      if (Array.isArray(node)) {
        for (const el of node) walk(el, depth + 1);
        return;
      }

      if ((node.id || node.aweme_id) && (node.video || node.imagePost)) {
        const rec = buildTtItemRecord(node);
        if (rec) {
          const prev = out.get(rec.id);
          if (!prev || (rec.score || 0) >= (prev.score || 0)) {
            out.set(rec.id, rec);
          }
        }
      }

      for (const k of Object.keys(node)) {
        const v = node[k];
        if (v && typeof v === "object") {
          walk(v, depth + 1);
        }
      }
    }

    walk(root, 0);
    return out;
  }

  function extractTtItemsFromHtml(html) {
    const out = new Map();
    if (!html || typeof html !== "string") return out;
    const ids = ["__UNIVERSAL_DATA_FOR_REHYDRATION__", "SIGI_STATE"];
    for (const scriptId of ids) {
      const re = new RegExp(
        `<script[^>]*id=["']${scriptId}["'][^>]*>([\\s\\S]*?)<\\/script>`,
        "i"
      );
      const m = html.match(re);
      if (m && m[1]) {
        try {
          const json = JSON.parse(m[1]);
          const found = extractTtItemsFromObject(json);
          for (const [k, v] of found.entries()) {
            const prev = out.get(k);
            if (!prev || (v.score || 0) >= (prev.score || 0)) {
              out.set(k, v);
            }
          }
        } catch (_) {}
      }
    }
    return out;
  }

  function isOpaqueHashName(rawName) {
    const stem = String(rawName || "").replace(/\.[a-z0-9]{1,8}$/i, "").trim();
    if (!stem) return true;
    if (/^[0-9a-f]{16,}(?:[_-].*)?$/i.test(stem)) return true;
    if (/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}(?:[_-].*)?$/i.test(stem)) return true;
    if (!/\s/.test(stem) && stem.length >= 24 && /[0-9]/.test(stem) && /[a-z]/i.test(stem) && !/[_-]{0,1}(?:1080|720|480)[p]$/i.test(stem)) {
      return /^[A-Za-z0-9_-]{24,}$/.test(stem);
    }
    return false;
  }

  function openPlaylistPicker({ title, subtitle, items, qualities, defaultFolderChecked = true, onSubmit }) {
    const MODAL_ID = "warpdl-pl-modal-backdrop";
    const STYLE_ID = "warpdl-pl-modal-style";
    const prev = document.getElementById(MODAL_ID);
    if (prev) prev.remove();

    if (!document.getElementById(STYLE_ID)) {
      const st = document.createElement("style");
      st.id = STYLE_ID;
      st.textContent = `
        #${MODAL_ID} {
          position: fixed;
          inset: 0;
          z-index: 2147483647;
          background: rgba(0, 0, 0, 0.72);
          backdrop-filter: blur(6px);
          display: flex;
          align-items: center;
          justify-content: center;
          padding: 16px;
          font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
        }
        #warpdl-pl-modal {
          width: 100%;
          max-width: 470px;
          max-height: 85vh;
          display: flex;
          flex-direction: column;
          background: #0b0b0f;
          color: #ffffff;
          border: 1px solid rgba(255, 255, 255, 0.22);
          border-radius: 14px;
          padding: 16px;
          box-shadow: 0 20px 60px rgba(0, 0, 0, 0.7);
          box-sizing: border-box;
        }
        #warpdl-pl-modal * { box-sizing: border-box; }
        .wpl-top { display: flex; justify-content: space-between; align-items: flex-start; gap: 10px; margin-bottom: 10px; }
        .wpl-title { font-size: 15px; font-weight: 700; line-height: 1.3; word-break: break-word; }
        .wpl-sub { font-size: 12px; color: #9a9aa6; margin-top: 2px; }
        .wpl-close {
          width: 28px; height: 28px; border-radius: 8px; border: 1px solid rgba(255,255,255,0.16);
          background: #15151b; color: #fff; font-size: 15px; cursor: pointer; flex-shrink: 0;
        }
        .wpl-close:hover { background: #fff; color: #000; }
        .wpl-qlabel { font-size: 11.5px; color: #a4a4b2; margin-bottom: 5px; font-weight: 600; }
        .wpl-quals { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 10px; }
        .wpl-qbtn {
          padding: 5px 10px; border-radius: 999px; font-size: 12px; font-weight: 600; cursor: pointer;
          border: 1px solid rgba(255,255,255,0.18); background: #15151b; color: #d4d4dc;
        }
        .wpl-qbtn.active { background: #ffffff; color: #000000; border-color: #ffffff; }
        .wpl-toolbar {
          display: flex; align-items: center; justify-content: space-between; gap: 8px;
          padding: 6px 0; margin-bottom: 6px; border-bottom: 1px solid rgba(255,255,255,0.10);
          font-size: 12px; color: #c4c4ce;
        }
        .wpl-link { background: none; border: 0; color: #ffffff; font-size: 12px; font-weight: 600; cursor: pointer; padding: 2px 4px; text-decoration: underline; }
        .wpl-list {
          flex: 1; min-height: 120px; max-height: 290px; overflow-y: auto;
          display: flex; flex-direction: column; gap: 4px; padding-right: 4px; margin-bottom: 10px;
        }
        .wpl-row {
          display: flex; align-items: center; gap: 8px; padding: 7px 9px;
          border-radius: 8px; background: #14141a; border: 1px solid rgba(255,255,255,0.08);
          cursor: pointer; font-size: 12.5px;
        }
        .wpl-row:hover { border-color: rgba(255,255,255,0.22); }
        .wpl-row.is-disabled { opacity: 0.48; cursor: not-allowed; }
        .wpl-row.is-disabled:hover { border-color: rgba(255,255,255,0.08); }
        .wpl-row input { width: 15px; height: 15px; accent-color: #ffffff; flex-shrink: 0; }
        .wpl-rtitle { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
        .wpl-rmeta { font-size: 11px; color: #8c8c98; flex-shrink: 0; }
        .wpl-folder { display: flex; align-items: center; gap: 8px; font-size: 12.5px; color: #d4d4dc; margin-bottom: 12px; cursor: pointer; }
        .wpl-folder input { width: 15px; height: 15px; accent-color: #ffffff; }
        .wpl-foot { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
        .wpl-status { font-size: 12px; color: #b4b4c0; flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
        .wpl-go {
          padding: 9px 16px; border-radius: 9px; border: 0; background: #ffffff; color: #000000;
          font-size: 13px; font-weight: 700; cursor: pointer; flex-shrink: 0;
        }
        .wpl-go:disabled { opacity: 0.55; cursor: wait; }
      `;
      (document.head || document.documentElement).appendChild(st);
    }

    const backdrop = document.createElement("div");
    backdrop.id = MODAL_ID;

    const modal = document.createElement("div");
    modal.id = "warpdl-pl-modal";
    backdrop.appendChild(modal);

    const top = document.createElement("div");
    top.className = "wpl-top";
    const titleWrap = document.createElement("div");
    const tEl = document.createElement("div");
    tEl.className = "wpl-title";
    tEl.textContent = title || trPage("wpl_title_default");
    const subEl = document.createElement("div");
    subEl.className = "wpl-sub";
    subEl.textContent = subtitle || trPage("wpl_sub_items", { n: items.length });
    titleWrap.appendChild(tEl);
    titleWrap.appendChild(subEl);

    let cancelled = false;
    const close = () => {
      cancelled = true;
      backdrop.remove();
    };
    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "wpl-close";
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", close);
    top.appendChild(titleWrap);
    top.appendChild(closeBtn);
    modal.appendChild(top);

    let selectedQuality = Array.isArray(qualities) && qualities.length ? qualities[0].id : null;
    if (Array.isArray(qualities) && qualities.length) {
      const qLabel = document.createElement("div");
      qLabel.className = "wpl-qlabel";
      qLabel.textContent = trPage("wpl_qlabel");
      modal.appendChild(qLabel);
      const qBar = document.createElement("div");
      qBar.className = "wpl-quals";
      qualities.forEach((q, idx) => {
        const qb = document.createElement("button");
        qb.type = "button";
        qb.className = idx === 0 ? "wpl-qbtn active" : "wpl-qbtn";
        qb.textContent = q.label;
        qb.addEventListener("click", () => {
          selectedQuality = q.id;
          qBar.querySelectorAll(".wpl-qbtn").forEach((el) => el.classList.remove("active"));
          qb.classList.add("active");
        });
        qBar.appendChild(qb);
      });
      modal.appendChild(qBar);
    }

    const toolbar = document.createElement("div");
    toolbar.className = "wpl-toolbar";
    const countSpan = document.createElement("span");
    const toggleAllBtn = document.createElement("button");
    toggleAllBtn.type = "button";
    toggleAllBtn.className = "wpl-link";
    toolbar.appendChild(countSpan);
    toolbar.appendChild(toggleAllBtn);
    modal.appendChild(toolbar);

    const listEl = document.createElement("div");
    listEl.className = "wpl-list";
    const checkboxes = [];
    for (const item of items) {
      const isDisabled = Boolean(item && item.disabled);
      const row = document.createElement("label");
      row.className = isDisabled ? "wpl-row is-disabled" : "wpl-row";
      const cb = document.createElement("input");
      cb.type = "checkbox";
      cb.checked = !isDisabled;
      cb.disabled = isDisabled;
      cb.dataset.itemId = String(item.id);
      const rTitle = document.createElement("span");
      rTitle.className = "wpl-rtitle";
      rTitle.textContent = item.title || String(item.id);
      rTitle.title = item.title || "";
      const rMeta = document.createElement("span");
      rMeta.className = "wpl-rmeta";
      rMeta.textContent = item.meta || "";
      row.appendChild(cb);
      row.appendChild(rTitle);
      if (item.meta) row.appendChild(rMeta);
      listEl.appendChild(row);
      checkboxes.push(cb);
    }
    modal.appendChild(listEl);

    const folderLbl = document.createElement("label");
    folderLbl.className = "wpl-folder";
    const folderCb = document.createElement("input");
    folderCb.type = "checkbox";
    folderCb.checked = !!defaultFolderChecked;
    const folderSpan = document.createElement("span");
    folderSpan.textContent = trPage("wpl_folder");
    folderLbl.appendChild(folderCb);
    folderLbl.appendChild(folderSpan);
    modal.appendChild(folderLbl);

    const foot = document.createElement("div");
    foot.className = "wpl-foot";
    const statusEl = document.createElement("div");
    statusEl.className = "wpl-status";
    const goBtn = document.createElement("button");
    goBtn.type = "button";
    goBtn.className = "wpl-go";

    const enabledBoxes = checkboxes.filter((c) => !c.disabled);
    const syncCounts = () => {
      const n = enabledBoxes.filter((c) => c.checked).length;
      const total = enabledBoxes.length;
      countSpan.textContent = total < checkboxes.length
        ? trPage("wpl_selected_partial", { n, t: total, all: checkboxes.length })
        : trPage("wpl_selected", { n, t: total });
      toggleAllBtn.textContent = total > 0 && n === total ? trPage("wpl_deselect_all") : trPage("wpl_select_all");
      if (!goBtn.disabled) {
        goBtn.textContent = trPage("wpl_go", { n });
      }
    };
    for (const cb of enabledBoxes) cb.addEventListener("change", syncCounts);
    toggleAllBtn.addEventListener("click", () => {
      const allChecked = enabledBoxes.length > 0 && enabledBoxes.every((c) => c.checked);
      for (const cb of enabledBoxes) cb.checked = !allChecked;
      syncCounts();
    });
    syncCounts();

    goBtn.addEventListener("click", async () => {
      const selectedIds = enabledBoxes.filter((c) => c.checked).map((c) => c.dataset.itemId);
      if (selectedIds.length === 0) {
        statusEl.textContent = trPage("wpl_need_one");
        return;
      }
      goBtn.disabled = true;
      toggleAllBtn.disabled = true;
      await onSubmit({
        selectedIds,
        qualityId: selectedQuality,
        useSubfolder: folderCb.checked,
        isCancelled: () => cancelled,
        setStatus: (txt) => { statusEl.textContent = txt; },
        close
      });
    });

    foot.appendChild(statusEl);
    foot.appendChild(goBtn);
    modal.appendChild(foot);

    backdrop.addEventListener("click", (ev) => {
      if (ev.target === backdrop && !goBtn.disabled) close();
    });
    (document.body || document.documentElement).appendChild(backdrop);
  }

  function extractIgShortcode(raw) {
    if (!raw || typeof raw !== "string") return null;
    try {
      const u = new URL(raw, "https://www.instagram.com");
      if (!u.hostname.toLowerCase().endsWith("instagram.com")) return null;
      const m = u.pathname.match(/^\/(?:[^/]+\/)?(?:p|reel|reels|tv)\/([A-Za-z0-9_-]{5,32})/);
      return m ? m[1] : null;
    } catch (_) {
      return null;
    }
  }

  function normalizeIgUrl(raw) {
    if (!raw || typeof raw !== "string") return null;
    try {
      const u = new URL(raw);
      if (!u.hostname.toLowerCase().endsWith("instagram.com")) return null;
      const m = u.pathname.match(/^\/(?:[^/]+\/)?(p|reel|reels|tv)\/([A-Za-z0-9_-]{5,32})/);
      if (m) {
        const kind = m[1] === "reels" ? "reel" : m[1];
        return `https://www.instagram.com/${kind}/${m[2]}/`;
      }
      return null;
    } catch (_) {
      return null;
    }
  }

  function extractXTweetId(raw) {
    if (!raw || typeof raw !== "string") return null;
    try {
      const u = new URL(raw, "https://x.com");
      const h = u.hostname.toLowerCase();
      if (!(h === "x.com" || h.endsWith(".x.com") || h === "twitter.com" || h.endsWith(".twitter.com"))) {
        return null;
      }
      const m = u.pathname.match(/\/(?:[^/]+|i\/web)\/status\/(\d{6,24})/);
      return m ? m[1] : null;
    } catch (_) {
      return null;
    }
  }

  function normalizeXUrl(raw) {
    if (!raw || typeof raw !== "string") return null;
    try {
      const u = new URL(raw);
      const h = u.hostname.toLowerCase();
      if (!(h === "x.com" || h.endsWith(".x.com") || h === "twitter.com" || h.endsWith(".twitter.com"))) {
        return null;
      }
      const m = u.pathname.match(/^\/([^/]+)\/status\/(\d{6,24})/);
      if (m) return `https://x.com/${m[1]}/status/${m[2]}`;
      const id = extractXTweetId(raw);
      return id ? `https://x.com/i/status/${id}` : null;
    } catch (_) {
      return null;
    }
  }

  globalThis.WarpDLShared = {
    fmtBytes,
    normalizeLang,
    detectDefaultLang,
    getExtLang,
    trPage,
    fmtBytesPage,
    t,
    sanitizeFilename,
    isOpaqueHashName,
    formatDigitsAsTimestamp,
    formatTimestampInputEl,
    parseTimestamp,
    normalizeSfUrl,
    normalizeScUrl,
    normalizeScSetUrl,
    extractTtVideoId,
    normalizeTtUrl,
    extractTtItemsFromObject,
    extractTtItemsFromHtml,
    extractIgShortcode,
    normalizeIgUrl,
    extractXTweetId,
    normalizeXUrl,
    openPlaylistPicker
  };
})();
