(() => {
  if (window.__warpdlSfUiLoaded) return;
  window.__warpdlSfUiLoaded = true;

  const { sanitizeFilename, trPage } = globalThis.WarpDLShared;
  const STYLE_ID = "warpdl-sf-style";
  const BTN_CLASS = "warpdl-sf-btn";
  const PAGE_BTN_ID = "warpdl-sf-page-btn";
  const TOAST_ID = "warpdl-sf-toast";

  let toastTimer = null;
  let lastActiveSample = null; // { url, filename, slug }

  function injectStyles() {
    if (document.getElementById(STYLE_ID)) return;
    const style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = `
      .${BTN_CLASS} {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 5px;
        height: 28px;
        padding: 0 11px;
        border-radius: 999px;
        border: 1px solid rgba(255, 255, 255, 0.28);
        background: #0e0e11;
        color: #ffffff;
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
        font-size: 11.5px;
        font-weight: 600;
        cursor: pointer;
        white-space: nowrap;
        margin-left: 6px;
        transition: background-color 0.14s ease, color 0.14s ease;
      }
      .${BTN_CLASS}:hover {
        background: #ffffff;
        color: #0e0e11;
        border-color: #ffffff;
      }
      #${TOAST_ID} {
        position: fixed;
        right: 20px;
        bottom: 24px;
        z-index: 2147483647;
        display: none;
        align-items: center;
        padding: 9px 14px;
        border-radius: 10px;
        border: 1px solid rgba(255, 255, 255, 0.22);
        background: rgba(14, 14, 17, 0.95);
        backdrop-filter: blur(12px);
        color: #ffffff;
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
        font-size: 12.5px;
        font-weight: 600;
        box-shadow: 0 8px 24px rgba(0, 0, 0, 0.55);
        pointer-events: none;
      }
      #${TOAST_ID}[data-visible="1"] {
        display: inline-flex;
      }
    `;
    (document.head || document.documentElement).appendChild(style);
  }

  function showToast(text, ms = 3000) {
    injectStyles();
    let toast = document.getElementById(TOAST_ID);
    if (!toast) {
      toast = document.createElement("div");
      toast.id = TOAST_ID;
      document.body.appendChild(toast);
    }
    toast.textContent = text;
    toast.dataset.visible = "1";
    if (toastTimer) clearTimeout(toastTimer);
    if (ms > 0) {
      toastTimer = setTimeout(() => {
        delete toast.dataset.visible;
      }, ms);
    }
  }

  function inferExt(url, fallback = "mp3") {
    const clean = String(url || "").split("#")[0].split("?")[0].toLowerCase();
    const m = clean.match(/\.(mp3|wav|ogg|m4a|flac|aac)$/);
    return m ? m[1] : fallback;
  }

  function buildFilename(sample, streamUrl) {
    const ext = inferExt(streamUrl, "mp3");
    let base = sanitizeFilename(
      (sample && (sample.sample_original_filename || sample.name || sample.title || sample.slug)) ||
        document.title.replace(/\s*[-|].*$/, "") ||
        "sample"
    );
    if (!base) base = "sample";
    if (!/\.(mp3|wav|ogg|m4a|flac|aac)$/i.test(base)) {
      base = `${base}.${ext}`;
    }
    return base;
  }

  function isAudioStreamUrl(u) {
    if (!u || typeof u !== "string") return false;
    const clean = u.split("#")[0].split("?")[0].toLowerCase();
    if (clean.includes("samplefocus.com/samples/")) return false;
    return /\.(mp3|wav|ogg|m4a|flac|aac)$/.test(clean) || u.includes("/audio/");
  }

  function pickUrlFromSampleObj(s) {
    if (!s || typeof s !== "object") return null;
    const candidates = [
      s.sample_wav_url,
      s.wav_url,
      s.sample_mp3_url,
      s.mp3_url,
      s.preview_url,
      s.audio_url,
      s.file_url
    ];
    for (const c of candidates) {
      if (typeof c === "string" && (c.startsWith("http://") || c.startsWith("https://") || c.startsWith("/"))) {
        try {
          const abs = new URL(c, window.location.origin).href;
          if (isAudioStreamUrl(abs)) return abs;
        } catch (_) {}
      }
    }
    return null;
  }

  function collectSamplesFromDom(doc = document) {
    const mapBySlug = new Map();
    const list = [];
    const wrappers = doc.querySelectorAll("[data-react-props]");
    for (const el of wrappers) {
      const raw = el.getAttribute("data-react-props");
      if (!raw) continue;
      let parsed = null;
      try {
        parsed = JSON.parse(raw);
      } catch (_) {
        continue;
      }
      if (!parsed || typeof parsed !== "object") continue;

      const arr = [];
      if (Array.isArray(parsed.samples)) arr.push(...parsed.samples);
      if (parsed.sample && typeof parsed.sample === "object") arr.push(parsed.sample);
      if (parsed.sample_mp3_url || parsed.mp3_url) arr.push(parsed);

      for (const s of arr) {
        const streamUrl = pickUrlFromSampleObj(s);
        if (!streamUrl) continue;
        const slug = String(s.slug || (s.href ? s.href.split("/").pop() : "") || "").toLowerCase();
        const item = {
          slug,
          url: streamUrl,
          filename: buildFilename(s, streamUrl)
        };
        list.push(item);
        if (slug) mapBySlug.set(slug, item);
        if (s.id) mapBySlug.set(String(s.id), item);
      }
    }

    const audios = doc.querySelectorAll("audio, audio source, [data-audio-url], [data-mp3], [data-src]");
    for (const a of audios) {
      const src =
        a.currentSrc ||
        a.src ||
        a.getAttribute("src") ||
        a.getAttribute("data-audio-url") ||
        a.getAttribute("data-mp3") ||
        a.getAttribute("data-src");
      if (!src) continue;
      try {
        const abs = new URL(src, window.location.origin).href;
        if (isAudioStreamUrl(abs)) {
          list.push({
            slug: "",
            url: abs,
            filename: buildFilename(null, abs)
          });
        }
      } catch (_) {}
    }

    if (list.length === 0 && doc.documentElement) {
      const rawHtml = doc.documentElement.innerHTML || "";
      const re = /https?:\/\/[^"'\s<>\\]+\.(?:mp3|wav|ogg|m4a)(?:\?[^"'\s<>\\]*)?/gi;
      const titleEl = doc.querySelector("h1");
      const titleHint = titleEl ? { name: titleEl.textContent } : null;
      let m;
      while ((m = re.exec(rawHtml)) !== null) {
        const candidate = m[0].replace(/\\u0026/g, "&");
        if (isAudioStreamUrl(candidate)) {
          list.push({
            slug: "",
            url: candidate,
            filename: buildFilename(titleHint, candidate)
          });
          break;
        }
      }
    }

    return { mapBySlug, list };
  }

  function getSlugFromHref(href) {
    if (!href) return "";
    try {
      const u = new URL(href, window.location.origin);
      const parts = u.pathname.split("/").filter(Boolean);
      if (parts.length >= 2 && parts[0] === "samples") {
        return parts[1].toLowerCase();
      }
    } catch (_) {}
    return "";
  }

  async function resolveSampleForHref(href) {
    const slug = getSlugFromHref(href);
    const { mapBySlug, list } = collectSamplesFromDom(document);
    if (slug && mapBySlug.has(slug)) {
      return mapBySlug.get(slug);
    }
    if (href) {
      try {
        const resp = await fetch(href, { credentials: "include" });
        if (resp.ok) {
          const html = await resp.text();
          const doc = new DOMParser().parseFromString(html, "text/html");
          const fetched = collectSamplesFromDom(doc);
          if (slug && fetched.mapBySlug.has(slug)) return fetched.mapBySlug.get(slug);
          if (fetched.list.length > 0) return fetched.list[0];
        }
      } catch (_) {}
    }
    if (!slug && list.length > 0) return list[0];
    return null;
  }

  async function triggerSampleDownload(sample) {
    if (!sample || !sample.url) {
      showToast(trPage("sf_no_audio"), 2800);
      return;
    }
    lastActiveSample = sample;
    showToast(trPage("ui_starting_name", { name: sample.filename }), 2200);
    try {
      const res = await chrome.runtime.sendMessage({
        type: "warpdl_download_media",
        url: sample.url,
        filename: sample.filename,
        referer: window.location.href
      });
      if (res && res.queuedWake) {
        showToast(trPage("ui_starting_warpdl_for", { name: sample.filename }), 3200);
      } else if (res && res.ok) {
        showToast(trPage("sent_ok", { name: sample.filename }), 3000);
      } else {
        showToast(trPage("run_pc"), 3200);
      }
    } catch (_) {
      showToast(trPage("sf_refresh"), 3400);
    }
  }

  function enhancePage() {
    injectStyles();
    const { mapBySlug, list } = collectSamplesFromDom(document);
    const pageSlug = getSlugFromHref(window.location.href);

    if (pageSlug && (mapBySlug.has(pageSlug) || list.length > 0)) {
      lastActiveSample = mapBySlug.get(pageSlug) || list[0];
    } else if (!lastActiveSample && list.length > 0) {
      lastActiveSample = list[0];
    }

    if (pageSlug && !document.getElementById(PAGE_BTN_ID)) {
      const anchor =
        document.querySelector('a[href*="/download"], button.download-button, .sample-actions, .sample-info-actions') ||
        document.querySelector("h1");
      if (anchor && anchor.parentElement) {
        const btn = document.createElement("button");
        btn.id = PAGE_BTN_ID;
        btn.type = "button";
        btn.className = BTN_CLASS;
        btn.textContent = "↓ WarpDL";
        btn.addEventListener("click", async (ev) => {
          ev.preventDefault();
          ev.stopPropagation();
          const s = await resolveSampleForHref(window.location.href);
          await triggerSampleDownload(s);
        });
        anchor.insertAdjacentElement("afterend", btn);
      }
    }

    const links = document.querySelectorAll('a[href^="/samples/"], a[href*="samplefocus.com/samples/"]');
    for (const a of links) {
      const slug = getSlugFromHref(a.href);
      if (!slug || !mapBySlug.has(slug)) continue;
      const card = a.closest(".sample-card, .sample-item, article, li, [class*='sample']") || a.parentElement;
      if (!card || card.dataset.warpdlSfInjected) continue;
      if (card.querySelector(`.${BTN_CLASS}`)) {
        card.dataset.warpdlSfInjected = "1";
        continue;
      }
      card.dataset.warpdlSfInjected = "1";

      const sampleData = mapBySlug.get(slug);
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = BTN_CLASS;
      btn.textContent = "↓";
      btn.title = trPage("sf_dl_sample_title", { name: sampleData.filename });
      btn.addEventListener("click", async (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        await triggerSampleDownload(sampleData);
      });
      a.insertAdjacentElement("afterend", btn);
    }
  }

  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (!msg || !msg.type) return;
    if (msg.type === "warpdl_get_sf_ctx") {
      (async () => {
        const sample = await resolveSampleForHref(window.location.href);
        sendResponse({ sample: sample || lastActiveSample || null });
      })();
      return true;
    }
    if (msg.type === "warpdl_resolve_sf_url" && msg.url) {
      (async () => {
        const sample = await resolveSampleForHref(msg.url);
        sendResponse({ sample: sample || null });
      })();
      return true;
    }
  });

  document.addEventListener(
    "play",
    (ev) => {
      const el = ev.target;
      if (el && el.tagName === "AUDIO") {
        const src = el.currentSrc || el.src;
        if (src) {
          lastActiveSample = {
            slug: getSlugFromHref(window.location.href),
            url: src,
            filename: buildFilename(null, src)
          };
        }
      }
    },
    true
  );

  let timer = null;
  const schedule = () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(enhancePage, 320);
  };

  enhancePage();
  const obs = new MutationObserver((mutations) => {
    for (const m of mutations) {
      for (const n of m.addedNodes) {
        if (n.nodeType === Node.ELEMENT_NODE) {
          schedule();
          return;
        }
      }
    }
  });
  obs.observe(document.documentElement || document.body, { childList: true, subtree: true });
})();
