(() => {
  if (window.__warpdlIgUiLoaded) return;
  window.__warpdlIgUiLoaded = true;

  const shared = globalThis.WarpDLShared;
  if (!shared) return;

  const ext = globalThis.chrome || globalThis.browser;
  const { sanitizeFilename, normalizeIgUrl, extractIgShortcode, trPage } = shared;

  const BTN_CLASS = "warpdl-ig-btn";
  const WRAP_CLASS = "warpdl-ig-wrap";
  const FLOAT_BTN_ID = "warpdl-ig-float-btn";
  const TOAST_ID = "warpdl-ig-toast";
  const STYLE_ID = "warpdl-ig-styles";

  const ICON_SVG = `
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M12 3v12"></path>
      <path d="M7 10l5 5 5-5"></path>
      <path d="M4 19h16"></path>
    </svg>`;

  const SPINNER_SVG = `
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" aria-hidden="true">
      <circle cx="12" cy="12" r="8" stroke-opacity="0.25"></circle>
      <path d="M12 4a8 8 0 0 1 8 8">
        <animateTransform attributeName="transform" type="rotate" from="0 12 12" to="360 12 12" dur="0.75s" repeatCount="indefinite"/>
      </path>
    </svg>`;

  const DONE_SVG = `
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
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
        display: inline-flex;
        align-items: center;
        justify-content: center;
        vertical-align: middle;
        flex-shrink: 0;
      }
      .${WRAP_CLASS}--col {
        flex-direction: column;
        gap: 3px;
        margin: 8px 0;
      }
      .${BTN_CLASS} {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 34px;
        height: 34px;
        padding: 0;
        border-radius: 999px;
        cursor: pointer;
        border: 1px solid transparent;
        background: transparent;
        transition: transform 0.14s ease, background-color 0.14s ease, color 0.14s ease, border-color 0.14s ease;
        outline: none;
        box-sizing: border-box;
      }
      .${BTN_CLASS}[data-warpdl-theme="dark"] {
        color: #f5f5f5;
      }
      .${BTN_CLASS}[data-warpdl-theme="dark"]:hover {
        background: rgba(255, 255, 255, 0.14);
        border-color: rgba(255, 255, 255, 0.22);
        transform: scale(1.06);
      }
      .${BTN_CLASS}[data-warpdl-theme="light"] {
        color: #1c1e21;
      }
      .${BTN_CLASS}[data-warpdl-theme="light"]:hover {
        background: rgba(0, 0, 0, 0.08);
        border-color: rgba(0, 0, 0, 0.16);
        transform: scale(1.06);
      }
      .${BTN_CLASS}[data-warpdl-state="done"] {
        background: #16a34a !important;
        color: #ffffff !important;
        border-color: #16a34a !important;
      }
      .${BTN_CLASS}[data-warpdl-state="busy"] {
        opacity: 0.75;
        cursor: wait;
      }
      #${FLOAT_BTN_ID} {
        position: fixed;
        right: 20px;
        bottom: 20px;
        z-index: 2147483644;
        display: none;
        align-items: center;
        gap: 8px;
        height: 38px;
        padding: 0 14px;
        border-radius: 999px;
        border: 1px solid rgba(255, 255, 255, 0.18);
        background: rgba(16, 16, 20, 0.92);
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
        background: #ffffff;
        color: #0e0e11;
        transform: translateY(-1px);
      }
      #${FLOAT_BTN_ID}[data-warpdl-state="done"] {
        background: #16a34a;
        color: #ffffff;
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
    toastTimer = setTimeout(() => toast.classList.remove("show"), duration);
  }

  function parseBgBrightness(el) {
    let cur = el;
    while (cur && cur.nodeType === 1) {
      const bg = getComputedStyle(cur).backgroundColor;
      const m = bg && bg.match(/rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)(?:\s*,\s*([\d.]+))?\s*\)/i);
      if (m) {
        const a = m[4] === undefined ? 1 : Number(m[4]);
        if (a > 0.18) {
          return (Number(m[1]) * 299 + Number(m[2]) * 587 + Number(m[3]) * 114) / 1000;
        }
      }
      cur = cur.parentElement;
    }
    return null;
  }

  function detectTheme(el) {
    const b = parseBgBrightness(el) ?? parseBgBrightness(document.body) ?? parseBgBrightness(document.documentElement);
    if (b !== null) return b >= 140 ? "light" : "dark";
    return window.matchMedia && window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
  }

  function isVisible(el) {
    if (!el || !el.isConnected) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && r.bottom >= 0 && r.top <= window.innerHeight;
  }

  function queryHook(payload) {
    return new Promise((resolve) => {
      const reqId = `ig_${Date.now()}_${Math.random().toString(36).slice(2)}`;
      let settled = false;
      const timer = setTimeout(() => {
        if (!settled) {
          settled = true;
          window.removeEventListener("warpdl-ig-res", onRes);
          resolve(null);
        }
      }, 2800);

      function onRes(ev) {
        const d = ev && ev.detail;
        if (!d || d.reqId !== reqId) return;
        settled = true;
        clearTimeout(timer);
        window.removeEventListener("warpdl-ig-res", onRes);
        resolve(d.item || null);
      }

      window.addEventListener("warpdl-ig-res", onRes);
      window.dispatchEvent(new CustomEvent("warpdl-ig-req", { detail: { reqId, ...payload } }));
    });
  }

  function extractContextFromContainer(root) {
    let code = extractIgShortcode(location.href);
    let postUrl = normalizeIgUrl(location.href) || location.href;

    if (root && root.querySelectorAll) {
      const links = root.querySelectorAll("a[href*='/p/'], a[href*='/reel/'], a[href*='/reels/'], a[href*='/tv/']");
      for (const a of links) {
        const c = extractIgShortcode(a.href);
        if (c) {
          code = c;
          postUrl = normalizeIgUrl(a.href) || a.href;
          break;
        }
      }
    }

    let domMedia = null;
    const scope = root || document;
    const vid = scope.querySelector("video");
    if (vid) {
      const src = vid.currentSrc || vid.src;
      if (src && src.startsWith("http") && !src.startsWith("blob:")) {
        domMedia = { kind: "video", url: src, filename: `ig_${code || "video"}.mp4` };
      }
    }
    if (!domMedia && root) {
      const imgs = Array.from(root.querySelectorAll("img[src]"))
        .filter((img) => {
          if (img.closest("header")) return false;
          const r = img.getBoundingClientRect();
          return r.width >= 180 && r.height >= 180 && img.src.startsWith("http");
        });
      if (imgs.length > 0) {
        const items = imgs.map((img, i) => ({
          kind: "image",
          url: img.src,
          filename: sanitizeFilename(`ig_${code || "photo"}${imgs.length > 1 ? `_${String(i + 1).padStart(2, "0")}` : ""}.jpg`)
        }));
        domMedia = {
          isCarousel: items.length > 1,
          items,
          url: items[0].url,
          filename: items[0].filename
        };
      }
    }

    return { code, postUrl, domMedia };
  }

  function findActiveContext() {
    const articles = Array.from(document.querySelectorAll("article"));
    for (const art of articles) {
      if (isVisible(art)) {
        return extractContextFromContainer(art);
      }
    }
    const vids = Array.from(document.querySelectorAll("video"));
    for (const v of vids) {
      if (isVisible(v)) {
        const root = v.closest("section, main, div[role='dialog']") || v.parentElement;
        return extractContextFromContainer(root);
      }
    }
    return extractContextFromContainer(null);
  }

  async function resolveIgMedia(ctx) {
    if (ctx && ctx.code) {
      const item = await queryHook({ code: ctx.code, postUrl: ctx.postUrl });
      if (item && item.url) return item;
    }
    if (ctx && ctx.domMedia && ctx.domMedia.url) {
      return ctx.domMedia;
    }
    return null;
  }

  function setButtonVisual(btn, state) {
    if (!btn) return;
    btn.dataset.warpdlState = state;
    if (btn.id === FLOAT_BTN_ID) {
      const iconEl = btn.querySelector(".warpdl-ig-float-icon");
      const textEl = btn.querySelector(".warpdl-ig-float-text");
      if (state === "busy") {
        if (iconEl) iconEl.innerHTML = SPINNER_SVG;
        if (textEl) textEl.textContent = trPage("ig_searching");
      } else if (state === "done") {
        if (iconEl) iconEl.innerHTML = DONE_SVG;
        if (textEl) textEl.textContent = trPage("ui_sent_state");
      } else {
        if (iconEl) iconEl.innerHTML = ICON_SVG;
        if (textEl) textEl.textContent = trPage("dl_btn");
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
      const item = await resolveIgMedia(ctx);
      if (!item || !item.url) {
        showToast(trPage("ig_not_found"), 3400);
        setButtonVisual(btn, "idle");
        return;
      }

      const items = Array.isArray(item.items) && item.items.length > 0
        ? item.items
        : [{ url: item.url, filename: item.filename }];

      const res = items.length > 1
        ? await ext.runtime.sendMessage({
            type: "warpdl_download_batch",
            items,
            referer: ctx.postUrl || "https://www.instagram.com/"
          })
        : await ext.runtime.sendMessage({
            type: "warpdl_download_media",
            url: items[0].url,
            filename: items[0].filename,
            referer: ctx.postUrl || "https://www.instagram.com/"
          });

      const label = items.length > 1 ? `${items.length} ${trPage("media_word")}` : items[0].filename;
      if (res && res.queuedWake) {
        showToast(trPage("ui_starting_warpdl_name", { name: label }), 3000);
        setButtonVisual(btn, "done");
      } else if (res && res.ok) {
        showToast(trPage("ui_in_warpdl_name", { name: label }), 2800);
        setButtonVisual(btn, "done");
      } else {
        showToast((res && res.error) || trPage("ui_send_failed"), 3200);
        setButtonVisual(btn, "idle");
        return;
      }
      setTimeout(() => setButtonVisual(btn, "idle"), 2000);
    } catch (err) {
      showToast((err && err.message) || trPage("ui_send_err"), 3200);
      setButtonVisual(btn, "idle");
    }
  }

  function createBarButton(rootEl, isCol, theme) {
    const wrap = document.createElement("div");
    wrap.className = isCol ? `${WRAP_CLASS} ${WRAP_CLASS}--col` : WRAP_CLASS;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = BTN_CLASS;
    btn.dataset.warpdlTheme = theme;
    btn.dataset.warpdlState = "idle";
    btn.title = trPage("ui_dl_via_warpdl");
    btn.setAttribute("aria-label", trPage("ui_dl_via_warpdl"));
    btn.innerHTML = ICON_SVG;
    btn.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      const ctx = rootEl ? extractContextFromContainer(rootEl) : findActiveContext();
      triggerDownload(btn, ctx);
    });
    wrap.appendChild(btn);
    return wrap;
  }

  function findActionRowInScope(scope) {
    if (!scope) return null;
    const saveSvg = scope.querySelector(
      'svg[aria-label="Save"], svg[aria-label="Remove"], svg[aria-label="Сохранить"], svg[aria-label="Удалить"]'
    );
    if (saveSvg) {
      const btn = saveSvg.closest("button, [role='button']");
      if (btn && btn.parentElement) {
        return { host: btn.parentElement, before: btn, isCol: false };
      }
    }
    const likeSvg = scope.querySelector(
      'svg[aria-label="Like"], svg[aria-label="Unlike"], svg[aria-label="Нравится"], svg[aria-label="Не нравится"]'
    );
    if (likeSvg) {
      const btn = likeSvg.closest("button, [role='button']");
      const row = btn && btn.closest("section, div");
      if (row && row.parentElement) {
        const bar = row.parentElement;
        const cs = getComputedStyle(bar);
        if (cs.display.includes("flex") && cs.flexDirection === "column") {
          return { host: bar, before: null, isCol: true };
        }
        return { host: bar, before: null, isCol: false };
      }
    }
    return null;
  }

  function syncFloatingButton() {
    ensureStyles();
    let floatBtn = document.getElementById(FLOAT_BTN_ID);
    if (!floatBtn) {
      floatBtn = document.createElement("button");
      floatBtn.id = FLOAT_BTN_ID;
      floatBtn.type = "button";
      floatBtn.dataset.warpdlState = "idle";
      floatBtn.title = trPage("ui_dl_via_warpdl");
      floatBtn.innerHTML = `
        <span class="warpdl-ig-float-icon">${ICON_SVG}</span>
        <span class="warpdl-ig-float-text">${trPage("dl_btn")}</span>
      `;
      floatBtn.addEventListener("click", (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        triggerDownload(floatBtn, findActiveContext());
      });
      (document.body || document.documentElement).appendChild(floatBtn);
    }

    let anyBarVisible = false;
    for (const b of document.querySelectorAll(`.${BTN_CLASS}`)) {
      if (isVisible(b)) {
        anyBarVisible = true;
        break;
      }
    }

    const isPostPage = Boolean(extractIgShortcode(location.href));
    floatBtn.style.display = isPostPage && !anyBarVisible ? "inline-flex" : "none";
  }

  function enhancePage() {
    ensureStyles();
    const scopes = Array.from(document.querySelectorAll("article, div[role='dialog']"));
    for (const scope of scopes) {
      if (scope.querySelector(`.${WRAP_CLASS}`)) continue;
      const target = findActionRowInScope(scope);
      if (!target || !target.host) continue;
      if (target.host.querySelector(`.${WRAP_CLASS}`)) continue;
      const theme = detectTheme(target.host);
      const wrap = createBarButton(scope, target.isCol, theme);
      if (target.before && target.before.parentElement === target.host) {
        target.host.insertBefore(wrap, target.before);
      } else {
        target.host.appendChild(wrap);
      }
    }

    if (location.pathname.startsWith("/reels")) {
      const reelsBars = document.querySelectorAll(
        'svg[aria-label="Audio"], svg[aria-label="Аудио"], svg[aria-label="Share"], svg[aria-label="Поделиться"]'
      );
      for (const svg of reelsBars) {
        const container = svg.closest("article, section, main") || svg.closest("div[style]") || svg.parentElement?.parentElement?.parentElement;
        if (!container || container.querySelector(`.${WRAP_CLASS}`)) continue;
        const btn = svg.closest("button, [role='button']");
        const col = btn && btn.parentElement && btn.parentElement.parentElement;
        if (!col) continue;
        const cs = getComputedStyle(col);
        if (cs.flexDirection !== "column") continue;
        const theme = detectTheme(col);
        col.appendChild(createBarButton(container, true, theme));
      }
    }

    syncFloatingButton();
  }

  function scheduleEnhance(delay = 200) {
    if (enhanceTimer) clearTimeout(enhanceTimer);
    enhanceTimer = setTimeout(() => {
      enhanceTimer = null;
      enhancePage();
    }, delay);
  }

  ext.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (!msg || !msg.type) return;
    if (msg.type === "warpdl_get_ig_ctx") {
      (async () => {
        const ctx = findActiveContext();
        const item = await resolveIgMedia(ctx);
        sendResponse({ item, code: ctx.code, postUrl: ctx.postUrl });
      })();
      return true;
    }
    if (msg.type === "warpdl_resolve_ig_url" && msg.url) {
      (async () => {
        const norm = normalizeIgUrl(msg.url) || msg.url;
        const code = extractIgShortcode(norm);
        const item = await queryHook({ code, postUrl: norm });
        sendResponse({ item, code, postUrl: norm });
      })();
      return true;
    }
  });

  const observer = new MutationObserver(() => {
    if (location.href !== lastHref) {
      lastHref = location.href;
      scheduleEnhance(120);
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
    window.addEventListener("scroll", () => scheduleEnhance(240), { passive: true });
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
    }, 900);
  }

  start();
})();
