(() => {
  if (window.__warpdlXUiLoaded) return;
  window.__warpdlXUiLoaded = true;

  const shared = globalThis.WarpDLShared;
  if (!shared) return;

  const ext = globalThis.chrome || globalThis.browser;
  const { sanitizeFilename, normalizeXUrl, extractXTweetId, trPage } = shared;

  const BTN_CLASS = "warpdl-x-btn";
  const WRAP_CLASS = "warpdl-x-wrap";
  const TOAST_ID = "warpdl-x-toast";
  const STYLE_ID = "warpdl-x-styles";

  const ICON_SVG = `
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M12 3v12"></path>
      <path d="M7 10l5 5 5-5"></path>
      <path d="M4 19h16"></path>
    </svg>`;

  const SPINNER_SVG = `
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
      <circle cx="12" cy="12" r="8" stroke-opacity="0.25"></circle>
      <path d="M12 4a8 8 0 0 1 8 8">
        <animateTransform attributeName="transform" type="rotate" from="0 12 12" to="360 12 12" dur="0.75s" repeatCount="indefinite"/>
      </path>
    </svg>`;

  const DONE_SVG = `
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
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
        margin-left: 2px;
        flex-shrink: 0;
      }
      .${BTN_CLASS} {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 34px;
        height: 34px;
        padding: 0;
        border-radius: 999px;
        border: none;
        background: transparent;
        cursor: pointer;
        transition: background-color 0.14s ease, color 0.14s ease, transform 0.14s ease;
        outline: none;
      }
      .${BTN_CLASS}[data-warpdl-theme="dark"] {
        color: rgb(113, 118, 123);
      }
      .${BTN_CLASS}[data-warpdl-theme="dark"]:hover {
        background: rgba(255, 255, 255, 0.12);
        color: #ffffff;
      }
      .${BTN_CLASS}[data-warpdl-theme="light"] {
        color: rgb(83, 100, 113);
      }
      .${BTN_CLASS}[data-warpdl-theme="light"]:hover {
        background: rgba(15, 20, 25, 0.08);
        color: #0f1419;
      }
      .${BTN_CLASS}[data-warpdl-state="done"] {
        color: #16a34a !important;
        background: rgba(22, 163, 74, 0.14) !important;
      }
      .${BTN_CLASS}[data-warpdl-state="busy"] {
        opacity: 0.75;
        cursor: wait;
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

  function queryHook(tweetId) {
    return new Promise((resolve) => {
      if (!tweetId) {
        resolve(null);
        return;
      }
      const reqId = `x_${Date.now()}_${Math.random().toString(36).slice(2)}`;
      let settled = false;
      const timer = setTimeout(() => {
        if (!settled) {
          settled = true;
          window.removeEventListener("warpdl-x-res", onRes);
          resolve(null);
        }
      }, 1500);

      function onRes(ev) {
        const d = ev && ev.detail;
        if (!d || d.reqId !== reqId) return;
        settled = true;
        clearTimeout(timer);
        window.removeEventListener("warpdl-x-res", onRes);
        resolve(d.item || null);
      }

      window.addEventListener("warpdl-x-res", onRes);
      window.dispatchEvent(new CustomEvent("warpdl-x-req", { detail: { reqId, tweetId } }));
    });
  }

  function extractTweetContext(scope) {
    let tweetId = extractXTweetId(location.href);
    let tweetUrl = normalizeXUrl(location.href) || location.href;

    if (scope && scope.querySelectorAll) {
      const links = scope.querySelectorAll("a[href*='/status/']");
      for (const a of links) {
        const id = extractXTweetId(a.href);
        if (id) {
          tweetId = id;
          tweetUrl = normalizeXUrl(a.href) || a.href;
          break;
        }
      }
    }

    const domItems = [];
    if (scope && scope.querySelectorAll) {
      const imgs = scope.querySelectorAll("img[src*='pbs.twimg.com/media/']");
      for (let i = 0; i < imgs.length; i += 1) {
        const raw = imgs[i].src;
        if (!raw) continue;
        let orig = raw;
        let ext = "jpg";
        try {
          const u = new URL(raw);
          const fmt = (u.searchParams.get("format") || "").toLowerCase();
          if (fmt === "png" || u.pathname.toLowerCase().endsWith(".png")) ext = "png";
          else if (fmt === "webp" || u.pathname.toLowerCase().endsWith(".webp")) ext = "webp";
          if (!u.searchParams.has("format")) u.searchParams.set("format", ext);
          u.searchParams.set("name", "orig");
          orig = u.toString();
        } catch (_) {}
        const suffix = imgs.length > 1 ? `_${String(i + 1).padStart(2, "0")}` : "";
        domItems.push({
          kind: "image",
          url: orig,
          filename: sanitizeFilename(`x_${tweetId || "photo"}${suffix}.${ext}`)
        });
      }
      const vids = scope.querySelectorAll("video");
      for (const v of vids) {
        const src = v.currentSrc || v.src;
        if (src && src.startsWith("http") && !src.startsWith("blob:")) {
          domItems.push({
            kind: "video",
            url: src,
            filename: sanitizeFilename(`x_${tweetId || "video"}.mp4`)
          });
          break;
        }
      }
    }

    return { tweetId, tweetUrl, domItems };
  }

  function hasMediaDom(article) {
    if (!article) return false;
    return Boolean(
      article.querySelector(
        "video, [data-testid='videoComponent'], [data-testid='videoPlayer'], [data-testid='tweetPhoto']"
      )
    );
  }

  function findActiveTweetContext() {
    const modal = document.querySelector("div[aria-modal='true']");
    if (modal && isVisible(modal) && hasMediaDom(modal)) {
      return extractTweetContext(modal);
    }
    const tweets = Array.from(document.querySelectorAll("article[data-testid='tweet']"));
    for (const tw of tweets) {
      if (isVisible(tw) && hasMediaDom(tw)) {
        return extractTweetContext(tw);
      }
    }
    if (extractXTweetId(location.href)) {
      return extractTweetContext(document);
    }
    return { tweetId: null, tweetUrl: location.href, domItems: [] };
  }

  async function resolveTweetMedia(ctx) {
    if (ctx && ctx.tweetId) {
      const cached = await queryHook(ctx.tweetId);
      if (cached && cached.url) return cached;
    }
    if (ctx && ctx.tweetId) {
      const bgRes = await ext.runtime.sendMessage({
        type: "warpdl_resolve_x_syndication",
        tweetId: ctx.tweetId,
        tweetUrl: ctx.tweetUrl
      }).catch(() => null);
      if (bgRes && bgRes.item && bgRes.item.url) return bgRes.item;
    }
    if (ctx && Array.isArray(ctx.domItems) && ctx.domItems.length > 0) {
      return {
        id: ctx.tweetId || "media",
        isCarousel: ctx.domItems.length > 1,
        items: ctx.domItems,
        url: ctx.domItems[0].url,
        filename: ctx.domItems[0].filename
      };
    }
    return null;
  }

  function setButtonVisual(btn, state) {
    if (!btn) return;
    btn.dataset.warpdlState = state;
    if (state === "busy") btn.innerHTML = SPINNER_SVG;
    else if (state === "done") btn.innerHTML = DONE_SVG;
    else btn.innerHTML = ICON_SVG;
  }

  async function triggerDownload(btn, ctx) {
    if (!btn || btn.dataset.warpdlState === "busy") return;
    setButtonVisual(btn, "busy");
    try {
      const item = await resolveTweetMedia(ctx);
      if (!item || !item.url) {
        showToast(trPage("x_not_found"), 3200);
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
            referer: ctx.tweetUrl || "https://x.com/"
          })
        : await ext.runtime.sendMessage({
            type: "warpdl_download_media",
            url: items[0].url,
            filename: items[0].filename,
            referer: ctx.tweetUrl || "https://x.com/"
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

  function createActionButton(scopeEl, theme) {
    const wrap = document.createElement("div");
    wrap.className = WRAP_CLASS;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = BTN_CLASS;
    btn.dataset.warpdlTheme = theme;
    btn.dataset.warpdlState = "idle";
    btn.title = trPage("x_btn_title");
    btn.setAttribute("aria-label", trPage("x_btn_title"));
    btn.innerHTML = ICON_SVG;
    btn.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      const ctx = scopeEl ? extractTweetContext(scopeEl) : findActiveTweetContext();
      triggerDownload(btn, ctx);
    });
    wrap.appendChild(btn);
    return wrap;
  }

  function enhanceScope(scope) {
    if (!scope || !hasMediaDom(scope)) return;
    const groups = scope.querySelectorAll("[role='group']");
    for (const grp of groups) {
      if (!grp.querySelector("[data-testid='like'], [data-testid='unlike'], [data-testid='bookmark'], [data-testid='removeBookmark']")) {
        continue;
      }
      if (grp.querySelector(`.${WRAP_CLASS}`)) continue;
      const theme = detectTheme(grp);
      grp.appendChild(createActionButton(scope, theme));
      break;
    }
  }

  function enhancePage() {
    ensureStyles();
    for (const tw of document.querySelectorAll("article[data-testid='tweet']")) {
      enhanceScope(tw);
    }
    const modal = document.querySelector("div[aria-modal='true']");
    if (modal) enhanceScope(modal);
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
    if (msg.type === "warpdl_get_x_ctx") {
      (async () => {
        const ctx = findActiveTweetContext();
        const item = await resolveTweetMedia(ctx);
        sendResponse({ item, tweetId: ctx.tweetId, tweetUrl: ctx.tweetUrl });
      })();
      return true;
    }
    if (msg.type === "warpdl_resolve_x_url" && msg.url) {
      (async () => {
        const norm = normalizeXUrl(msg.url) || msg.url;
        const tweetId = extractXTweetId(norm);
        const item = await resolveTweetMedia({ tweetId, tweetUrl: norm, domItems: [] });
        sendResponse({ item, tweetId, tweetUrl: norm });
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
    scheduleEnhance(240);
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
  }

  start();
})();
