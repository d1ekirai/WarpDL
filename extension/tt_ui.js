(() => {
  if (window.__warpdlTikTokUiLoaded) return;
  window.__warpdlTikTokUiLoaded = true;

  const shared = globalThis.WarpDLShared;
  if (!shared) return;

  const ext = globalThis.chrome || globalThis.browser;
  const {
    sanitizeFilename,
    extractTtVideoId,
    normalizeTtUrl,
    extractTtItemsFromObject,
    extractTtItemsFromHtml,
    trPage
  } = shared;

  const BTN_CLASS = "warpdl-tt-btn";
  const WRAP_CLASS = "warpdl-tt-wrap";
  const FLOAT_BTN_ID = "warpdl-tt-float-btn";
  const TOAST_ID = "warpdl-tt-toast";
  const STYLE_ID = "warpdl-tt-styles";

  const ICON_SVG = `
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M12 3v12"></path>
      <path d="M7 10l5 5 5-5"></path>
      <path d="M4 19h16"></path>
    </svg>`;

  const SPINNER_SVG = `
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true">
      <circle cx="12" cy="12" r="8" stroke-opacity="0.25"></circle>
      <path d="M12 4a8 8 0 0 1 8 8">
        <animateTransform attributeName="transform" type="rotate" from="0 12 12" to="360 12 12" dur="0.75s" repeatCount="indefinite"/>
      </path>
    </svg>`;

  const DONE_SVG = `
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M5 13l4 4L19 7"></path>
    </svg>`;

  let toastTimer = null;
  let enhanceTimer = null;
  let lastHref = location.href;

  function ensureStyles() {
    if (document.getElementById(STYLE_ID)) return;
    const style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = `
      .${WRAP_CLASS} {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 4px;
        margin: 6px 0;
        flex-shrink: 0;
      }
      .${WRAP_CLASS}--row {
        flex-direction: row;
        margin: 0 4px;
        gap: 0;
      }
      .${BTN_CLASS} {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        padding: 0;
        border-radius: 999px;
        cursor: pointer;
        transition: transform 0.14s ease, background-color 0.14s ease, border-color 0.14s ease, color 0.14s ease;
        outline: none;
        box-sizing: border-box;
      }
      .${WRAP_CLASS}--row .${BTN_CLASS} {
        width: 34px;
        height: 34px;
      }
      .${WRAP_CLASS}--row .${BTN_CLASS} svg {
        width: 17px;
        height: 17px;
      }
      .${BTN_CLASS}[data-warpdl-theme="dark"] {
        background: rgba(255, 255, 255, 0.12);
        color: #ffffff;
        border: 1px solid rgba(255, 255, 255, 0.16);
      }
      .${BTN_CLASS}[data-warpdl-theme="dark"]:hover {
        background: rgba(254, 44, 85, 0.92);
        border-color: rgba(254, 44, 85, 1);
        transform: scale(1.05);
      }
      .${BTN_CLASS}[data-warpdl-theme="light"] {
        background: rgba(22, 24, 35, 0.06);
        color: #161823;
        border: 1px solid rgba(22, 24, 35, 0.12);
      }
      .${BTN_CLASS}[data-warpdl-theme="light"]:hover {
        background: rgba(254, 44, 85, 0.94);
        color: #ffffff;
        border-color: rgba(254, 44, 85, 1);
        transform: scale(1.05);
      }
      .${BTN_CLASS}[data-warpdl-state="done"] {
        background: #16a34a !important;
        color: #ffffff !important;
        border-color: #16a34a !important;
      }
      .${BTN_CLASS}[data-warpdl-state="busy"] {
        opacity: 0.85;
        cursor: wait;
      }
      .${WRAP_CLASS}-label {
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
        font-size: 11px;
        font-weight: 600;
        line-height: 1.1;
        user-select: none;
        pointer-events: none;
      }
      .${WRAP_CLASS}[data-warpdl-theme="dark"] .${WRAP_CLASS}-label {
        color: rgba(255, 255, 255, 0.78);
      }
      .${WRAP_CLASS}[data-warpdl-theme="light"] .${WRAP_CLASS}-label {
        color: rgba(22, 24, 35, 0.75);
      }
      #${FLOAT_BTN_ID} {
        position: fixed;
        right: 20px;
        bottom: 20px;
        z-index: 2147483644;
        display: none;
        align-items: center;
        gap: 8px;
        height: 40px;
        padding: 0 14px;
        border-radius: 999px;
        border: 1px solid rgba(255, 255, 255, 0.16);
        background: rgba(22, 24, 35, 0.92);
        color: #ffffff;
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
        font-size: 13px;
        font-weight: 600;
        cursor: pointer;
        box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
        backdrop-filter: blur(8px);
        transition: transform 0.14s ease, background-color 0.14s ease;
      }
      #${FLOAT_BTN_ID}:hover {
        background: #fe2c55;
        border-color: #fe2c55;
        transform: translateY(-1px);
      }
      #${FLOAT_BTN_ID}[data-warpdl-state="done"] {
        background: #16a34a;
        border-color: #16a34a;
      }
      #${TOAST_ID} {
        position: fixed;
        top: 18px;
        right: 18px;
        z-index: 2147483647;
        max-width: 340px;
        padding: 10px 14px;
        border-radius: 10px;
        background: rgba(18, 20, 28, 0.95);
        color: #ffffff;
        border: 1px solid rgba(255, 255, 255, 0.14);
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
        font-size: 13px;
        line-height: 1.35;
        box-shadow: 0 10px 28px rgba(0, 0, 0, 0.38);
        opacity: 0;
        pointer-events: none;
        transform: translateY(-6px);
        transition: opacity 0.18s ease, transform 0.18s ease;
      }
      #${TOAST_ID}.show {
        opacity: 1;
        transform: translateY(0);
      }
    `;
    (document.head || document.documentElement).appendChild(style);
  }

  function showToast(text, duration = 2800) {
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
    toastTimer = setTimeout(() => {
      toast.classList.remove("show");
    }, duration);
  }

  function detectTheme(el) {
    const probes = [el, document.body, document.documentElement];
    for (const node of probes) {
      if (!node || !(node instanceof Element)) continue;
      const bg = getComputedStyle(node).backgroundColor;
      const m = bg && bg.match(/rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)(?:\s*,\s*([\d.]+))?\s*\)/i);
      if (!m) continue;
      const alpha = m[4] !== undefined ? Number(m[4]) : 1;
      if (alpha === 0) continue;
      const lum = 0.299 * Number(m[1]) + 0.587 * Number(m[2]) + 0.114 * Number(m[3]);
      return lum > 140 ? "light" : "dark";
    }
    return "dark";
  }

  function buildFilename(item, fallbackAuthor = "") {
    if (item && item.filename) return item.filename;
    const rawAuthor = ((item && item.author) || fallbackAuthor || "tiktok").replace(/^@+/, "");
    const rawId = (item && item.id) || "";
    const base = rawId ? `tiktok_${rawAuthor}_${rawId}` : `tiktok_${rawAuthor}_${Date.now()}`;
    const clean = typeof sanitizeFilename === "function"
      ? sanitizeFilename(base)
      : base.replace(/[<>:"/\\|?*\x00-\x1f]+/g, "_");
    return clean.toLowerCase().endsWith(".mp4") ? clean : `${clean}.mp4`;
  }

  function queryHook(videoId, srcUrl) {
    return new Promise((resolve) => {
      const reqId = `tt_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
      let settled = false;
      const onRes = (ev) => {
        const d = ev && ev.detail;
        if (!d || d.reqId !== reqId) return;
        settled = true;
        window.removeEventListener("warpdl-tt-res", onRes);
        resolve(d.item && d.item.url ? d.item : null);
      };
      window.addEventListener("warpdl-tt-res", onRes);
      window.dispatchEvent(new CustomEvent("warpdl-tt-req", {
        detail: { reqId, videoId: videoId || "", srcUrl: srcUrl || "" }
      }));
      setTimeout(() => {
        if (!settled) {
          window.removeEventListener("warpdl-tt-res", onRes);
          resolve(null);
        }
      }, 600);
    });
  }

  function pickItemFromCollection(items, videoId, srcUrl) {
    if (!items) return null;
    if (items instanceof Map) {
      if (videoId && items.has(String(videoId))) {
        const exact = items.get(String(videoId));
        if (exact && exact.url) return exact;
      }
      if (srcUrl) {
        for (const cand of items.values()) {
          if (cand && cand.url === srcUrl) return cand;
        }
      }
      if (!videoId) {
        for (const cand of items.values()) {
          if (cand && cand.url) return cand;
        }
      }
      return null;
    }
    if (Array.isArray(items)) {
      if (videoId) {
        const exact = items.find((it) => it && it.id === videoId && it.url);
        if (exact) return exact;
      }
      if (srcUrl) {
        const bySrc = items.find((it) => it && it.url === srcUrl);
        if (bySrc) return bySrc;
      }
      if (!videoId) {
        return items.find((it) => it && it.url) || null;
      }
    }
    return null;
  }

  function scanLocalScripts(videoId, srcUrl) {
    for (const id of ["__UNIVERSAL_DATA_FOR_REHYDRATION__", "SIGI_STATE"]) {
      const el = document.getElementById(id);
      if (!el || !el.textContent) continue;
      try {
        const found = extractTtItemsFromObject(JSON.parse(el.textContent));
        const match = pickItemFromCollection(found, videoId, srcUrl);
        if (match) return match;
      } catch (_) {}
    }
    return null;
  }

  function extractAuthorHandle(root) {
    if (!root || !root.querySelectorAll) return "";
    const links = root.querySelectorAll("a[href*='/@']");
    for (const a of links) {
      const href = a.getAttribute("href") || "";
      const m = href.match(/\/@([A-Za-z0-9_.]+)/);
      if (m && m[1]) return m[1];
    }
    return "";
  }

  function extractVideoSrc(root) {
    if (!root || !root.querySelector) return "";
    const videos = root.querySelectorAll("video");
    for (const v of videos) {
      const candidates = [v.currentSrc, v.src];
      const source = v.querySelector("source");
      if (source) candidates.push(source.src);
      for (const c of candidates) {
        if (c && /^https?:\/\//i.test(c)) return c;
      }
    }
    return "";
  }

  function isElementVisibleInViewport(el) {
    if (!el || !el.getBoundingClientRect) return false;
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return false;
    const vw = window.innerWidth || document.documentElement.clientWidth || 0;
    const vh = window.innerHeight || document.documentElement.clientHeight || 0;
    return r.bottom > 0 && r.right > 0 && r.top < vh && r.left < vw;
  }

  function hasPlayableVideo(el) {
    if (!el || !el.querySelector) return false;
    if (el.querySelector("[id^='xgwrapper-'], [data-e2e='browse-photo-carousel'], [data-e2e='feed-photo']")) return true;
    const videos = el.querySelectorAll("video");
    for (const v of videos) {
      const r = v.getBoundingClientRect();
      if (r.width > 40 && r.height > 40) return true;
    }
    return false;
  }

  function findPostRootFromElement(el) {
    let cur = el instanceof Element ? el : null;
    while (cur && cur !== document.body && cur !== document.documentElement) {
      if (hasPlayableVideo(cur)) {
        return cur;
      }
      cur = cur.parentElement;
    }
    const hrefId = extractTtVideoId(location.href);
    if (hrefId || document.querySelector("video, [data-e2e='browse-photo-carousel'], [data-e2e='feed-photo']")) {
      return document.body || document.documentElement;
    }
    return null;
  }

  function findActionBarFromIcon(icon) {
    let cur = icon instanceof Element ? icon.parentElement : null;
    for (let depth = 0; cur && depth < 6 && cur !== document.body; depth += 1) {
      const hasShare = cur.querySelector("[data-e2e='share-icon'], [data-e2e='browse-share']");
      const hasPeer = cur.querySelector(
        "[data-e2e='like-icon'], [data-e2e='browse-like-icon'], [data-e2e='comment-icon'], [data-e2e='browse-comment-icon']"
      );
      if (hasShare && hasPeer && cur.children.length >= 2 && cur.children.length <= 12) {
        return cur;
      }
      cur = cur.parentElement;
    }
    return null;
  }

  function extractPostContext(postRoot) {
    const scope = postRoot || document.body || document.documentElement;
    let videoId = "";
    let postUrl = "";
    const author = extractAuthorHandle(scope);
    const srcUrl = extractVideoSrc(scope);

    if (scope && scope.querySelector) {
      const xg = scope.querySelector("[id^='xgwrapper-']");
      if (xg && xg.id) {
        const m = xg.id.match(/(\d{15,22})$/);
        if (m) videoId = m[1];
      }

      if (!videoId) {
        const idHolder = scope.querySelector("[data-item-id], [data-video-id]");
        if (idHolder) {
          const rawId = idHolder.getAttribute("data-item-id") || idHolder.getAttribute("data-video-id") || "";
          if (/^\d{15,22}$/.test(rawId)) videoId = rawId;
        }
      }

      const links = scope.querySelectorAll("a[href*='/video/'], a[href*='/photo/']");
      for (const a of links) {
        const norm = normalizeTtUrl(a.href || a.getAttribute("href") || "");
        const linkId = extractTtVideoId(norm);
        if (!linkId) continue;
        if (!videoId) videoId = linkId;
        if (!postUrl || linkId === videoId) {
          postUrl = norm;
          if (linkId === videoId) break;
        }
      }
    }

    const pageNorm = normalizeTtUrl(location.href);
    const pageId = extractTtVideoId(pageNorm || location.href);
    if (!videoId && pageId) {
      videoId = pageId;
      postUrl = pageNorm || location.href;
    }

    if (videoId && !postUrl) {
      if (pageId === videoId && pageNorm) {
        postUrl = pageNorm;
      } else if (author) {
        postUrl = `https://www.tiktok.com/@${author}/video/${videoId}`;
      } else {
        postUrl = `https://www.tiktok.com/@tiktok/video/${videoId}`;
      }
    }

    return {
      videoId,
      postUrl,
      pageUrl: location.href,
      author,
      srcUrl
    };
  }

  function findActiveVideoContext() {
    const videos = Array.from(document.querySelectorAll("video"));
    const vw = window.innerWidth || document.documentElement.clientWidth || 0;
    const vh = window.innerHeight || document.documentElement.clientHeight || 0;
    let bestVideo = null;
    let bestArea = 0;

    for (const v of videos) {
      const r = v.getBoundingClientRect();
      if (r.width <= 40 || r.height <= 40) continue;
      const w = Math.max(0, Math.min(r.right, vw) - Math.max(r.left, 0));
      const h = Math.max(0, Math.min(r.bottom, vh) - Math.max(r.top, 0));
      const area = w * h;
      if (area > bestArea) {
        bestArea = area;
        bestVideo = v;
      }
    }

    const postRoot = bestVideo ? findPostRootFromElement(bestVideo) : (document.body || document.documentElement);
    return extractPostContext(postRoot);
  }

  async function resolveTikTokVideo(ctx) {
    const targetUrl = (ctx && ctx.postUrl) || normalizeTtUrl(ctx && ctx.pageUrl) || "";
    const id = (ctx && ctx.videoId) || extractTtVideoId(targetUrl) || "";
    const fallbackAuthor = (ctx && ctx.author) || "";

    const srcUrl = (ctx && ctx.srcUrl) || "";
    const fromHook = await queryHook(id, srcUrl);
    if (fromHook && fromHook.url) {
      return { ...fromHook, filename: buildFilename(fromHook, fallbackAuthor) };
    }

    const fromScripts = scanLocalScripts(id, srcUrl);
    if (fromScripts && fromScripts.url) {
      return { ...fromScripts, filename: buildFilename(fromScripts, fallbackAuthor) };
    }

    if (!id && ctx && ctx.srcUrl && /^https?:\/\//i.test(ctx.srcUrl)) {
      return {
        id: "",
        author: fallbackAuthor,
        url: ctx.srcUrl,
        filename: buildFilename({ id: "", author: fallbackAuthor })
      };
    }

    if (targetUrl && extractTtVideoId(targetUrl)) {
      try {
        const resp = await fetch(targetUrl, { credentials: "include" });
        if (resp.ok) {
          const html = await resp.text();
          const items = extractTtItemsFromHtml(html);
          const match = pickItemFromCollection(items, id, srcUrl)
            || (items instanceof Map ? Array.from(items.values()).find((it) => it && it.url) : null);
          if (match) {
            return { ...match, filename: buildFilename(match, fallbackAuthor) };
          }
        }
      } catch (_) {}
    }

    if (ctx && ctx.srcUrl && /^https?:\/\//i.test(ctx.srcUrl)) {
      return {
        id,
        author: fallbackAuthor,
        url: ctx.srcUrl,
        filename: buildFilename({ id, author: fallbackAuthor })
      };
    }

    return null;
  }

  function setButtonVisual(btn, state) {
    if (!btn) return;
    btn.dataset.warpdlState = state;
    if (btn.id === FLOAT_BTN_ID) {
      const iconEl = btn.querySelector(".warpdl-tt-float-icon");
      const textEl = btn.querySelector(".warpdl-tt-float-text");
      if (state === "busy") {
        if (iconEl) iconEl.innerHTML = SPINNER_SVG;
        if (textEl) textEl.textContent = trPage("tt_searching_video");
      } else if (state === "done") {
        if (iconEl) iconEl.innerHTML = DONE_SVG;
        if (textEl) textEl.textContent = trPage("ui_sent_state");
      } else {
        if (iconEl) iconEl.innerHTML = ICON_SVG;
        if (textEl) textEl.textContent = trPage("tt_dl_video_label");
      }
      return;
    }
    if (state === "busy") btn.innerHTML = SPINNER_SVG;
    else if (state === "done") btn.innerHTML = DONE_SVG;
    else btn.innerHTML = ICON_SVG;
  }

  async function triggerDownload(btn, ctx) {
    if (!btn || btn.dataset.warpdlState === "busy") return;
    setButtonVisual(btn, "busy");
    try {
      const item = await resolveTikTokVideo(ctx);
      if (!item || !item.url) {
        showToast(trPage("tt_no_wm_err"), 3600);
        setButtonVisual(btn, "idle");
        return;
      }
      if (item.isSlideshow && Array.isArray(item.images) && item.images.length > 0) {
        const res = await ext.runtime.sendMessage({
          type: "warpdl_download_tt_slideshow",
          item,
          referer: item.postUrl || ctx.postUrl || "https://www.tiktok.com/"
        });
        const slideLabel = item.audioUrl
          ? trPage("tt_photos_track", { n: item.images.length })
          : trPage("tt_photos_only", { n: item.images.length });
        if (res && res.queuedWake) {
          showToast(trPage("ui_starting_warpdl_name", { name: slideLabel }), 3200);
          setButtonVisual(btn, "done");
        } else if (res && res.ok) {
          showToast(trPage("ui_in_warpdl_name", { name: slideLabel }), 3000);
          setButtonVisual(btn, "done");
        } else {
          showToast((res && res.error) || trPage("tt_slideshow_fail"), 3400);
          setButtonVisual(btn, "idle");
          return;
        }
        setTimeout(() => setButtonVisual(btn, "idle"), 2000);
        return;
      }

      const res = await ext.runtime.sendMessage({
        type: "warpdl_download_media",
        url: item.url,
        filename: item.filename,
        referer: item.postUrl || ctx.postUrl || "https://www.tiktok.com/"
      });
      if (res && res.queuedWake) {
        showToast(trPage("ui_starting_warpdl_name", { name: item.filename }), 3200);
        setButtonVisual(btn, "done");
      } else if (res && res.ok) {
        showToast(trPage("ui_in_warpdl_name", { name: item.filename }), 3000);
        setButtonVisual(btn, "done");
      } else {
        showToast((res && res.error) || trPage("ui_send_failed"), 3400);
        setButtonVisual(btn, "idle");
        return;
      }
      setTimeout(() => setButtonVisual(btn, "idle"), 2000);
    } catch (err) {
      showToast((err && err.message) || trPage("ui_send_err"), 3400);
      setButtonVisual(btn, "idle");
    }
  }

  function createBarButton(isRow, theme) {
    const wrap = document.createElement("div");
    wrap.className = isRow ? `${WRAP_CLASS} ${WRAP_CLASS}--row` : `${WRAP_CLASS} ${WRAP_CLASS}--col`;
    wrap.dataset.warpdlTheme = theme;

    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = BTN_CLASS;
    btn.dataset.warpdlTheme = theme;
    btn.dataset.warpdlState = "idle";
    btn.title = trPage("tt_btn_title");
    btn.setAttribute("aria-label", trPage("tt_btn_title"));
    btn.innerHTML = ICON_SVG;

    btn.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      const postRoot = findPostRootFromElement(btn);
      const ctx = postRoot ? extractPostContext(postRoot) : findActiveVideoContext();
      triggerDownload(btn, ctx);
    });

    wrap.appendChild(btn);
    if (!isRow) {
      const label = document.createElement("span");
      label.className = `${WRAP_CLASS}-label`;
      label.textContent = "WarpDL";
      wrap.appendChild(label);
    }
    return wrap;
  }

  function syncFloatingButton() {
    ensureStyles();
    let floatBtn = document.getElementById(FLOAT_BTN_ID);
    if (!floatBtn) {
      floatBtn = document.createElement("button");
      floatBtn.id = FLOAT_BTN_ID;
      floatBtn.type = "button";
      floatBtn.dataset.warpdlState = "idle";
      floatBtn.title = trPage("tt_float_title");
      floatBtn.innerHTML = `
        <span class="warpdl-tt-float-icon">${ICON_SVG}</span>
        <span class="warpdl-tt-float-text">${trPage("tt_dl_video_label")}</span>
      `;
      floatBtn.addEventListener("click", (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        triggerDownload(floatBtn, findActiveVideoContext());
      });
      (document.body || document.documentElement).appendChild(floatBtn);
    }

    const barButtons = document.querySelectorAll(`.${BTN_CLASS}`);
    let anyBarButtonVisible = false;
    for (const b of barButtons) {
      if (isElementVisibleInViewport(b)) {
        anyBarButtonVisible = true;
        break;
      }
    }

    const hasVideo = Boolean(
      document.querySelector("video, [data-e2e='browse-photo-carousel'], [data-e2e='feed-photo']") ||
      extractTtVideoId(location.href)
    );
    floatBtn.style.display = hasVideo && !anyBarButtonVisible ? "inline-flex" : "none";
  }

  function enhancePage() {
    ensureStyles();

    const shareIcons = document.querySelectorAll("[data-e2e='share-icon'], [data-e2e='browse-share']");
    for (const icon of shareIcons) {
      const bar = findActionBarFromIcon(icon);
      if (!bar) continue;
      const theme = detectTheme(bar);
      const existing = bar.querySelector(`.${WRAP_CLASS}`);
      if (existing) {
        existing.dataset.warpdlTheme = theme;
        const btn = existing.querySelector(`.${BTN_CLASS}`);
        if (btn) btn.dataset.warpdlTheme = theme;
        continue;
      }
      const isRow = getComputedStyle(bar).flexDirection === "row";
      bar.appendChild(createBarButton(isRow, theme));
    }

    syncFloatingButton();
  }

  function scheduleEnhance(delay = 180) {
    if (enhanceTimer) clearTimeout(enhanceTimer);
    enhanceTimer = setTimeout(() => {
      enhanceTimer = null;
      enhancePage();
    }, delay);
  }

  ext.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (!msg || !msg.type) return;
    if (msg.type === "warpdl_get_tt_ctx") {
      (async () => {
        const ctx = findActiveVideoContext();
        const item = await resolveTikTokVideo(ctx);
        sendResponse({ item, videoId: ctx.videoId, pageUrl: ctx.pageUrl });
      })();
      return true;
    }
    if (msg.type === "warpdl_resolve_tt_url" && msg.url) {
      (async () => {
        const norm = normalizeTtUrl(msg.url) || msg.url;
        const id = extractTtVideoId(norm);
        const item = await resolveTikTokVideo({ videoId: id, postUrl: norm, pageUrl: norm });
        sendResponse({ item });
      })();
      return true;
    }
  });

  const observer = new MutationObserver(() => {
    if (location.href !== lastHref) {
      lastHref = location.href;
      scheduleEnhance(100);
      return;
    }
    scheduleEnhance(250);
  });

  function start() {
    const target = document.body || document.documentElement;
    if (!target) {
      setTimeout(start, 100);
      return;
    }
    enhancePage();
    observer.observe(target, { childList: true, subtree: true });
    window.addEventListener("scroll", () => scheduleEnhance(220), { passive: true });
    window.addEventListener("resize", () => scheduleEnhance(220), { passive: true });
    window.addEventListener("popstate", () => {
      lastHref = location.href;
      scheduleEnhance(150);
    });
    setInterval(() => {
      if (location.href !== lastHref) {
        lastHref = location.href;
        scheduleEnhance(120);
      } else {
        syncFloatingButton();
      }
    }, 800);
  }

  start();
})();
