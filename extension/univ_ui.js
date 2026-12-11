(() => {
  if (window.__warpdlUniversalUiLoaded) return;
  window.__warpdlUniversalUiLoaded = true;

  const host = (location.hostname || "").toLowerCase();
  const EXCLUDED_HOSTS = [
    "youtube.com",
    "tiktok.com",
    "soundcloud.com",
    "samplefocus.com",
    "127.0.0.1",
    "localhost"
  ];
  if (
    !host ||
    EXCLUDED_HOSTS.some((d) => host === d || host.endsWith(`.${d}`))
  ) {
    return;
  }
  if (window.top !== window.self && (window.innerWidth < 180 || window.innerHeight < 110)) {
    return;
  }

  const ext = globalThis.chrome || globalThis.browser;
  const shared = globalThis.WarpDLShared || {};
  const fmtBytes = shared.fmtBytesPage || shared.fmtBytes || ((b) => `${b} B`);
  const trPage = shared.trPage || ((k) => k);
  const sanitizeFilename = shared.sanitizeFilename || ((s) => String(s || "").replace(/[<>:"/\\|?*\x00-\x1f]/g, " ").trim());
  const isOpaqueHashName = shared.isOpaqueHashName || (() => false);

  const PILL_ID = "warpdl-univ-pill";
  const MENU_ID = "warpdl-univ-menu";
  const TOAST_ID = "warpdl-univ-toast";
  const STYLE_ID = "warpdl-univ-styles";

  const ICON_SVG = `
    <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M12 3v12"></path>
      <path d="M7 10l5 5 5-5"></path>
      <path d="M4 19h16"></path>
    </svg>`;

  let activeVideo = null;
  let pillHovered = false;
  let menuOpen = false;
  let hideTimer = null;
  let toastTimer = null;
  let cachedMedia = [];
  let lastFetchAt = 0;

  function ensureStyles() {
    if (document.getElementById(STYLE_ID)) return;
    const style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = `
      #${PILL_ID} {
        position: fixed;
        z-index: 2147483644;
        display: none;
        align-items: center;
        gap: 6px;
        height: 30px;
        padding: 0 11px;
        border-radius: 999px;
        border: 1px solid rgba(255, 255, 255, 0.22);
        background: rgba(14, 16, 22, 0.84);
        color: #ffffff;
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
        font-size: 12px;
        font-weight: 600;
        line-height: 1;
        cursor: pointer;
        box-shadow: 0 6px 18px rgba(0, 0, 0, 0.38);
        backdrop-filter: blur(8px);
        user-select: none;
        transition: background-color 0.14s ease, border-color 0.14s ease, transform 0.12s ease;
      }
      #${PILL_ID}:hover {
        background: #ffffff;
        color: #000000;
        border-color: #ffffff;
        transform: translateY(-1px);
      }
      #${MENU_ID} {
        position: fixed;
        z-index: 2147483645;
        display: none;
        flex-direction: column;
        gap: 4px;
        min-width: 220px;
        max-width: 310px;
        max-height: 240px;
        overflow-y: auto;
        padding: 6px;
        border-radius: 10px;
        border: 1px solid rgba(255, 255, 255, 0.18);
        background: rgba(14, 16, 22, 0.95);
        color: #ffffff;
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
        box-shadow: 0 12px 30px rgba(0, 0, 0, 0.45);
        backdrop-filter: blur(10px);
      }
      #${MENU_ID} button {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        width: 100%;
        padding: 7px 9px;
        border: none;
        border-radius: 7px;
        background: rgba(255, 255, 255, 0.06);
        color: #ffffff;
        font-size: 12px;
        text-align: left;
        cursor: pointer;
      }
      #${MENU_ID} button:hover {
        background: #ffffff;
        color: #000000;
      }
      #${MENU_ID} .w-name {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        flex: 1;
      }
      #${MENU_ID} .w-tag {
        flex-shrink: 0;
        font-size: 11px;
        opacity: 0.85;
      }
      #${TOAST_ID} {
        position: fixed;
        top: 16px;
        right: 16px;
        z-index: 2147483647;
        max-width: 330px;
        padding: 9px 13px;
        border-radius: 9px;
        border: 1px solid rgba(255, 255, 255, 0.16);
        background: rgba(14, 16, 22, 0.94);
        color: #ffffff;
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
        font-size: 12.5px;
        box-shadow: 0 8px 24px rgba(0, 0, 0, 0.4);
        opacity: 0;
        pointer-events: none;
        transform: translateY(-5px);
        transition: opacity 0.16s ease, transform 0.16s ease;
      }
      #${TOAST_ID}.show {
        opacity: 1;
        transform: translateY(0);
      }
    `;
    (document.head || document.documentElement).appendChild(style);
  }

  function showToast(text, duration = 2600) {
    ensureStyles();
    let toast = document.getElementById(TOAST_ID);
    if (!toast) {
      toast = document.createElement("div");
      toast.id = TOAST_ID;
      (document.body || document.documentElement).appendChild(toast);
    }
    toast.textContent = text;
    toast.classList.add("show");
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove("show"), duration);
  }

  function directVideoUrls(video) {
    if (!video) return [];
    const out = [];
    const push = (u) => {
      if (u && /^https?:\/\//i.test(u) && !out.includes(u)) out.push(u);
    };
    push(video.currentSrc);
    push(video.src);
    push(video.getAttribute("data-src"));
    push(video.getAttribute("data-hls"));
    push(video.getAttribute("data-url"));
    const sources = video.querySelectorAll("source");
    for (const s of sources) push(s.src);
    return out;
  }

  function extractPosterHintId(video) {
    if (!video) return "";
    const candidates = [video.poster || "", video.getAttribute("poster") || ""];
    if (video.parentElement) {
      const imgs = video.parentElement.querySelectorAll("img");
      for (const im of imgs) {
        if (im.src) candidates.push(im.src);
      }
    }
    for (const raw of candidates) {
      const m = String(raw).match(/([0-9a-f]{16,}|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/i);
      if (m && m[1]) return m[1].toLowerCase();
    }
    return "";
  }

  function scanDomAndPerformanceStreams(hintId) {
    const found = [];
    const seen = new Set();
    const addUrl = (rawUrl) => {
      if (!rawUrl || typeof rawUrl !== "string") return;
      const cleaned = rawUrl.replace(/\\u002[fF]/g, "/").replace(/\\\//g, "/").trim();
      if (!/^https?:\/\//i.test(cleaned)) return;
      const pathOnly = cleaned.split("#")[0].split("?")[0].toLowerCase();
      if (
        pathOnly.endsWith(".ts") ||
        pathOnly.endsWith(".m4s") ||
        pathOnly.endsWith(".cmfv") ||
        pathOnly.endsWith(".cmfa") ||
        /(?:_|-)audio(?:_\d+)?\.m3u8$/i.test(pathOnly) ||
        pathOnly.endsWith("/audio.m3u8")
      ) {
        return;
      }
      if (!/\.(?:mp4|webm|mkv|mov|m3u8|mpd)$/i.test(pathOnly)) return;
      if (seen.has(cleaned)) return;
      seen.add(cleaned);
      const extName = inferExtFromUrl(cleaned, "mp4");
      const kind = extName === "m3u8" ? "hls" : extName === "mpd" ? "dash" : "video";
      const urlName = pathOnly.split("/").pop() || "";
      found.push({
        url: cleaned,
        ext: extName,
        kind,
        size: 0,
        urlName,
        referer: location.href,
        _hintMatch: Boolean(hintId && cleaned.toLowerCase().includes(hintId))
      });
    };

    try {
      const perf = performance.getEntriesByType("resource");
      for (let i = perf.length - 1; i >= 0 && found.length < 24; i -= 1) {
        addUrl(perf[i] && perf[i].name);
      }
    } catch (_) {}

    const metas = document.querySelectorAll(
      "meta[property='og:video'], meta[property='og:video:url'], meta[property='og:video:secure_url'], meta[name='twitter:player:stream']"
    );
    for (const m of metas) {
      addUrl(m.getAttribute("content"));
    }

    const urlRe = /https?:\\?\/\\?\/[^\s"'<>`]+?\.(?:mp4|webm|m3u8|mpd)(?:\?[^\s"'<>`]*)?/gi;
    const scripts = document.querySelectorAll("script");
    for (const sc of scripts) {
      const txt = sc.textContent || "";
      if (!txt || txt.length > 350000) continue;
      if (!txt.includes(".mp4") && !txt.includes(".m3u8") && !txt.includes(".mpd")) continue;
      let match;
      urlRe.lastIndex = 0;
      while ((match = urlRe.exec(txt)) !== null) {
        addUrl(match[0]);
        if (found.length >= 40) break;
      }
    }

    if (hintId) {
      found.sort((a, b) => {
        const hm = (b._hintMatch ? 1 : 0) - (a._hintMatch ? 1 : 0);
        if (hm !== 0) return hm;
        const aMp4 = a.ext === "mp4" ? 1 : 0;
        const bMp4 = b.ext === "mp4" ? 1 : 0;
        return bMp4 - aMp4;
      });
    }
    return found;
  }

  function inferExtFromUrl(u, fallback = "mp4") {
    const clean = String(u || "").split("#")[0].split("?")[0].toLowerCase();
    for (const e of ["mp4", "webm", "mkv", "mov", "mp3", "m4a", "ogg", "flac", "wav", "m3u8", "mpd"]) {
      if (clean.endsWith(`.${e}`)) return e;
    }
    return fallback;
  }

  function buildNameForStream(item) {
    const outExt = item.kind === "hls" || item.kind === "dash"
      ? "mp4"
      : (item.ext || inferExtFromUrl(item.url, "mp4"));
    const generic = new Set(["master.m3u8", "index.m3u8", "playlist.m3u8", "manifest.mpd", "video.mp4", "stream.mp4"]);
    let base = "";
    if (item.urlName && !generic.has(item.urlName.toLowerCase()) && !isOpaqueHashName(item.urlName)) {
      base = sanitizeFilename(item.urlName).replace(/\.[a-z0-9]{2,5}$/i, "");
    }
    if (!base) {
      base = sanitizeFilename(document.title || "video").slice(0, 72) || "video";
    }
    if (item.resLabel && !base.includes(item.resLabel)) {
      base = `${base} (${item.resLabel})`;
    }
    return `${base}.${outExt}`;
  }

  async function refreshTabMedia(force = false) {
    const now = Date.now();
    if (!force && now - lastFetchAt < 1200) return cachedMedia;
    lastFetchAt = now;
    try {
      const res = await ext.runtime.sendMessage({ type: "warpdl_get_tab_media" });
      if (res && Array.isArray(res.items)) {
        cachedMedia = res.items;
      }
    } catch (_) {}
    return cachedMedia;
  }

  function collectCandidates(video, tabItems) {
    const list = [];
    const seen = new Set();
    const hintId = extractPosterHintId(video);

    for (const u of directVideoUrls(video)) {
      if (seen.has(u)) continue;
      seen.add(u);
      const extName = inferExtFromUrl(u, "mp4");
      const kind = extName === "m3u8" ? "hls" : extName === "mpd" ? "dash" : "video";
      list.push({
        url: u,
        ext: extName,
        kind,
        size: 0,
        urlName: u.split("#")[0].split("?")[0].split("/").pop() || "",
        referer: location.href,
        _hintMatch: true
      });
    }

    for (const item of tabItems) {
      if (!item || !item.url || seen.has(item.url)) continue;
      seen.add(item.url);
      list.push({
        ...item,
        _hintMatch: Boolean(hintId && item.url.toLowerCase().includes(hintId))
      });
    }

    const domStreams = scanDomAndPerformanceStreams(hintId);
    for (const d of domStreams) {
      if (seen.has(d.url)) continue;
      seen.add(d.url);
      list.push(d);
    }

    if (hintId) {
      const matched = list.filter((it) => it._hintMatch);
      if (matched.length > 0) {
        matched.sort((a, b) => {
          const score = (x) =>
            (x.isMaster ? 4 : 0) +
            (x.ext === "mp4" ? 3 : x.kind === "hls" || x.kind === "dash" ? 2 : 1);
          return score(b) - score(a);
        });
        return matched;
      }
    }
    return list;
  }

  async function sendStream(item) {
    const filename = buildNameForStream(item);
    try {
      const res = await ext.runtime.sendMessage({
        type: "warpdl_download_media",
        url: item.url,
        filename,
        referer: item.referer || location.href
      });
      if (res && res.queuedWake) {
        showToast(trPage("ui_starting_warpdl_name", { name: filename }), 3000);
      } else if (res && res.ok) {
        showToast(trPage("ui_in_warpdl_name", { name: filename }), 2800);
      } else {
        showToast(trPage("univ_stream_fail"), 3000);
      }
    } catch (_) {
      showToast(trPage("univ_conn_err"), 3000);
    }
  }

  function formatTag(item) {
    const base = item.kind === "hls"
      ? "HLS"
      : item.kind === "dash"
        ? "DASH"
        : String(item.ext || "MEDIA").toUpperCase();
    if (item.resLabel) return `${base} ${item.resLabel}`;
    if (item.size > 0) return `${base} · ${fmtBytes(item.size)}`;
    return base;
  }

  function closeMenu() {
    menuOpen = false;
    const menu = document.getElementById(MENU_ID);
    if (menu) menu.style.display = "none";
  }

  function positionOverlayForVideo(video) {
    const pill = document.getElementById(PILL_ID);
    if (!pill || !video || !document.contains(video)) return false;
    const r = video.getBoundingClientRect();
    const vw = window.innerWidth || document.documentElement.clientWidth || 0;
    const vh = window.innerHeight || document.documentElement.clientHeight || 0;
    if (r.width < 180 || r.height < 100 || r.bottom <= 20 || r.top >= vh - 20 || r.right <= 20 || r.left >= vw - 20) {
      return false;
    }
    const top = Math.max(8, Math.min(vh - 40, r.top + 10));
    const right = Math.max(8, vw - r.right + 10);
    pill.style.top = `${Math.round(top)}px`;
    pill.style.right = `${Math.round(right)}px`;
    pill.style.display = "inline-flex";

    const menu = document.getElementById(MENU_ID);
    if (menu && menuOpen) {
      menu.style.top = `${Math.round(top + 36)}px`;
      menu.style.right = `${Math.round(right)}px`;
    }
    return true;
  }

  function hidePill() {
    if (pillHovered || menuOpen) return;
    const pill = document.getElementById(PILL_ID);
    if (pill) pill.style.display = "none";
    activeVideo = null;
  }

  function scheduleHide(delay = 450) {
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(hidePill, delay);
  }

  function ensureControls() {
    ensureStyles();
    let pill = document.getElementById(PILL_ID);
    if (!pill) {
      pill = document.createElement("button");
      pill.id = PILL_ID;
      pill.type = "button";
      pill.title = trPage("univ_pill_title");
      pill.innerHTML = `${ICON_SVG}<span>WarpDL</span>`;
      pill.addEventListener("mouseenter", () => {
        pillHovered = true;
        if (hideTimer) clearTimeout(hideTimer);
      });
      pill.addEventListener("mouseleave", () => {
        pillHovered = false;
        scheduleHide(350);
      });
      pill.addEventListener("click", async (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        const targetVideo = activeVideo || Array.from(document.querySelectorAll("video")).find((v) => isEligibleVideo(v)) || null;
        const items = await refreshTabMedia(true);
        const cands = collectCandidates(targetVideo, items);
        if (cands.length === 0) {
          showToast(trPage("univ_no_stream"), 3200);
          return;
        }
        if (cands.length === 1) {
          closeMenu();
          await sendStream(cands[0]);
          return;
        }
        const menu = document.getElementById(MENU_ID);
        if (!menu) return;
        if (menuOpen) {
          closeMenu();
          return;
        }
        menu.textContent = "";
        for (const cand of cands.slice(0, 8)) {
          const b = document.createElement("button");
          b.type = "button";
          const nameSpan = document.createElement("span");
          nameSpan.className = "w-name";
          nameSpan.textContent = buildNameForStream(cand);
          const tagSpan = document.createElement("span");
          tagSpan.className = "w-tag";
          tagSpan.textContent = formatTag(cand);
          b.appendChild(nameSpan);
          b.appendChild(tagSpan);
          b.addEventListener("click", async (e2) => {
            e2.preventDefault();
            e2.stopPropagation();
            closeMenu();
            await sendStream(cand);
          });
          menu.appendChild(b);
        }
        menuOpen = true;
        menu.style.display = "flex";
        positionOverlayForVideo(activeVideo);
      });
      (document.body || document.documentElement).appendChild(pill);
    }

    if (!document.getElementById(MENU_ID)) {
      const menu = document.createElement("div");
      menu.id = MENU_ID;
      menu.addEventListener("mouseenter", () => {
        pillHovered = true;
        if (hideTimer) clearTimeout(hideTimer);
      });
      menu.addEventListener("mouseleave", () => {
        pillHovered = false;
        scheduleHide(350);
      });
      (document.body || document.documentElement).appendChild(menu);
    }
  }

  function isEligibleVideo(v) {
    if (!v || !(v instanceof HTMLVideoElement)) return false;
    const r = v.getBoundingClientRect();
    if (r.width < 180 || r.height < 100) return false;
    if (Number.isFinite(v.duration) && v.duration > 0 && v.duration < 2.0 && v.loop && !v.controls) {
      return false;
    }
    return true;
  }

  function findVideoAtPoint(x, y) {
    const videos = document.querySelectorAll("video");
    let best = null;
    let bestArea = Infinity;
    for (const v of videos) {
      if (!isEligibleVideo(v)) continue;
      const r = v.getBoundingClientRect();
      if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
        const area = r.width * r.height;
        if (area < bestArea) {
          bestArea = area;
          best = v;
        }
      }
    }
    return best;
  }

  async function activateVideo(video) {
    if (!video || !isEligibleVideo(video)) return;
    ensureControls();
    activeVideo = video;
    if (hideTimer) clearTimeout(hideTimer);
    positionOverlayForVideo(video);
    const items = await refreshTabMedia(false);
    const hasStreams = directVideoUrls(video).length > 0 || items.length > 0;
    if (!hasStreams && !pillHovered && !menuOpen) {
      scheduleHide(1800);
    }
  }

  function init() {
    document.addEventListener("mousemove", (ev) => {
      if (pillHovered || menuOpen) return;
      const hit = findVideoAtPoint(ev.clientX, ev.clientY);
      if (hit) {
        activateVideo(hit);
      } else if (activeVideo) {
        scheduleHide(400);
      }
    }, { passive: true });

    document.addEventListener("play", (ev) => {
      if (ev.target instanceof HTMLVideoElement && isEligibleVideo(ev.target)) {
        activateVideo(ev.target);
        scheduleHide(2600);
      }
    }, true);

    document.addEventListener("click", (ev) => {
      const pill = document.getElementById(PILL_ID);
      const menu = document.getElementById(MENU_ID);
      if (
        menuOpen &&
        menu &&
        !menu.contains(ev.target) &&
        (!pill || !pill.contains(ev.target))
      ) {
        closeMenu();
      }
    }, true);

    window.addEventListener("scroll", () => {
      if (activeVideo && !positionOverlayForVideo(activeVideo)) {
        closeMenu();
        hidePill();
      }
    }, { passive: true });

    window.addEventListener("resize", () => {
      if (activeVideo && !positionOverlayForVideo(activeVideo)) {
        closeMenu();
        hidePill();
      }
    }, { passive: true });
  }

  if (document.body || document.documentElement) {
    init();
  } else {
    document.addEventListener("DOMContentLoaded", init, { once: true });
  }
})();
