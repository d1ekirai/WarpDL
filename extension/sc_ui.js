(() => {
  if (window.__warpdlScUiLoaded) return;
  window.__warpdlScUiLoaded = true;

  const { normalizeScUrl, normalizeScSetUrl, openPlaylistPicker, trPage } = globalThis.WarpDLShared;
  const STYLE_ID = "warpdl-sc-style";
  const MENU_ITEM_CLASS = "warpdl-sc-menu-item";
  const PL_BTN_ID = "warpdl-sc-pl-btn";
  const TOAST_ID = "warpdl-sc-toast";

  function normalizeTrackUrl(href) {
    return normalizeScUrl(href, window.location.origin);
  }

  const MENU_LABEL_HINTS = new Set([
    "add to next up",
    "add to playlist",
    "go to station",
    "station",
    "play next",
    "добавить в плейлист",
    "добавить в очередь",
    "к станции",
    "перейти к станции",
    "следующим",
    "воспроизвести далее",
    "станция"
  ]);

  let lastClickedTrack = null; // { url, at }
  let lastClickScanAt = 0;
  let toastTimer = null;

  const MENU_CSS = `
    .${MENU_ITEM_CLASS} {
      display: flex;
      align-items: center;
      gap: 10px;
      width: 100%;
      border: 0;
      background: transparent;
      color: #ffffff;
      text-align: left;
      cursor: pointer;
      box-sizing: border-box;
      transition: background-color 0.12s ease, opacity 0.12s ease;
    }
    .${MENU_ITEM_CLASS}:hover {
      background: rgba(255, 255, 255, 0.10);
    }
    .${MENU_ITEM_CLASS} svg {
      flex-shrink: 0;
      width: 16px;
      height: 16px;
    }
    #${TOAST_ID} {
      position: fixed;
      right: 20px;
      bottom: 62px;
      z-index: 2147483647;
      display: none;
      align-items: center;
      gap: 8px;
      padding: 9px 14px;
      border-radius: 10px;
      border: 1px solid rgba(255, 255, 255, 0.28);
      background: rgba(10, 10, 10, 0.94);
      backdrop-filter: blur(12px);
      color: #ffffff;
      font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", sans-serif;
      font-size: 12.5px;
      font-weight: 600;
      line-height: 1.3;
      box-shadow: 0 8px 24px rgba(0, 0, 0, 0.55);
      pointer-events: none;
    }
    #${TOAST_ID}[data-visible="1"] {
      display: inline-flex;
    }
    #${PL_BTN_ID} {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      height: 26px;
      padding: 0 11px;
      border-radius: 5px;
      border: 1px solid rgba(255, 255, 255, 0.28);
      background: #0b0b0e;
      color: #ffffff;
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
      font-size: 12px;
      font-weight: 600;
      cursor: pointer;
      margin-left: 6px;
      vertical-align: middle;
    }
    #${PL_BTN_ID}:hover {
      background: #ffffff;
      color: #000000;
      border-color: #ffffff;
    }
  `;

  function injectStyles(targetRoot) {
    const root = targetRoot || document;
    if (root.getElementById && root.getElementById(STYLE_ID)) return;
    if (root.querySelector && root.querySelector(`#${STYLE_ID}`)) return;
    const style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = MENU_CSS;
    if (root === document) {
      (document.head || document.documentElement).appendChild(style);
    } else {
      root.appendChild(style);
    }
  }

  function showToast(text, autoHideMs = 0) {
    injectStyles();
    let toast = document.getElementById(TOAST_ID);
    if (!toast) {
      toast = document.createElement("div");
      toast.id = TOAST_ID;
      document.body.appendChild(toast);
    }
    toast.textContent = text;
    toast.dataset.visible = "1";
    if (toastTimer) {
      clearTimeout(toastTimer);
      toastTimer = null;
    }
    if (autoHideMs > 0) {
      toastTimer = setTimeout(() => {
        if (toast) delete toast.dataset.visible;
      }, autoHideMs);
    }
  }

  function isSingleTrackPage() {
    return !!normalizeTrackUrl(window.location.href);
  }

  function findTrackUrlFromElement(target) {
    if (!target || !(target instanceof Element)) return null;

    const container = target.closest(
      ".trackItem, .sound, .soundList__item, .searchItem, .trackList__item, .chartTrack, .collectionSection__item, li, [role='listitem'], article"
    );

    if (container) {
      const explicit = container.querySelector(
        "a.trackItem__trackTitle, a.soundTitle__title, a.chartTrack__title, a.trackList__itemTitle"
      );
      if (explicit) {
        const u = normalizeTrackUrl(explicit.href || explicit.getAttribute("href"));
        if (u) return u;
      }

      const links = container.querySelectorAll("a[href]");
      let hasSetLink = false;
      for (const a of links) {
        const rawHref = a.getAttribute("href");
        if (!rawHref) continue;
        try {
          const parsed = new URL(a.href || rawHref, window.location.origin);
          if (parsed.pathname.includes("/sets/")) {
            hasSetLink = true;
            continue;
          }
          const u = normalizeTrackUrl(parsed.href);
          if (u) return u;
        } catch (_) {}
      }

      if (hasSetLink) return null;
    }

    if (target.closest(".playControls, .playbackSoundBadge")) {
      const badgeLink = document.querySelector("a.playbackSoundBadge__titleLink");
      if (badgeLink) {
        const u = normalizeTrackUrl(badgeLink.href || badgeLink.getAttribute("href"));
        if (u) return u;
      }
    }

    if (target.closest(".listenEngagement, .fullListenHero, .soundActions") || isSingleTrackPage()) {
      return normalizeTrackUrl(window.location.href);
    }

    return null;
  }

  function captureClickContext(ev) {
    const clickable = ev.target && ev.target.closest ? ev.target.closest("button, [role='button']") : null;
    if (!clickable) return;
    if (clickable.classList.contains(MENU_ITEM_CLASS)) return;

    if (clickable.closest(".moreActions, [role='menu']")) return;

    const url = findTrackUrlFromElement(clickable);
    lastClickScanAt = Date.now();
    if (url) {
      lastClickedTrack = { url, at: Date.now() };
    } else if (isSingleTrackPage()) {
      lastClickedTrack = { url: normalizeTrackUrl(window.location.href), at: Date.now() };
    } else if (ev.type === "pointerdown" || ev.type === "mousedown") {
      lastClickedTrack = null;
    }

    setTimeout(scanOpenMenus, 15);
    setTimeout(scanOpenMenus, 80);
    setTimeout(scanOpenMenus, 220);
  }

  document.addEventListener("pointerdown", captureClickContext, true);
  document.addEventListener("mousedown", captureClickContext, true);
  document.addEventListener("mouseup", captureClickContext, true);
  document.addEventListener("click", captureClickContext, true);

  function extractCidFromPerf() {
    try {
      const entries = performance.getEntriesByType("resource") || [];
      for (let i = entries.length - 1; i >= 0; i--) {
        const m = entries[i].name.match(/[?&]client_id=([a-zA-Z0-9]{16,64})/);
        if (m) return m[1];
      }
    } catch (_) {}
    return null;
  }

  async function getClientId(forceRefresh = false) {
    if (!forceRefresh) {
      const ds = document.documentElement && document.documentElement.dataset.warpdlScCid;
      if (ds) return ds;
      const perfCid = extractCidFromPerf();
      if (perfCid) {
        if (document.documentElement) {
          document.documentElement.dataset.warpdlScCid = perfCid;
        }
        return perfCid;
      }
    } else if (document.documentElement) {
      delete document.documentElement.dataset.warpdlScCid;
    }

    const cid = await new Promise((resolve) => {
      let done = false;
      const finish = (id) => {
        if (done) return;
        done = true;
        window.removeEventListener("warpdl-sc-cid-ready", onReady);
        resolve(id || extractCidFromPerf() || null);
      };
      const onReady = (ev) => {
        if (ev && ev.detail) finish(ev.detail);
      };
      window.addEventListener("warpdl-sc-cid-ready", onReady);
      window.dispatchEvent(new CustomEvent("warpdl-need-sc-cid"));
      setTimeout(() => {
        const ds = document.documentElement && document.documentElement.dataset.warpdlScCid;
        finish(ds || null);
      }, 650);
    });

    if (cid) return cid;

    if (typeof chrome !== "undefined" && chrome.runtime && chrome.runtime.id) {
      try {
        const scriptUrls = Array.from(document.querySelectorAll("script[src]"))
          .map((s) => s.src)
          .filter((s) => s.includes("sndcdn.com") || s.includes("soundcloud.com"));
        const bgRes = await chrome.runtime.sendMessage({
          type: "warpdl_fetch_sc_cid",
          scriptUrls,
          refresh: forceRefresh
        });
        if (bgRes && bgRes.cid) {
          if (document.documentElement) {
            document.documentElement.dataset.warpdlScCid = bgRes.cid;
          }
          return bgRes.cid;
        }
      } catch (_) {}
    }

    return null;
  }

  function dismissOpenMenus() {
    try {
      document.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Escape",
          code: "Escape",
          keyCode: 27,
          which: 27,
          bubbles: true,
          cancelable: true
        })
      );
    } catch (_) {}
  }

  async function triggerDownload(trackUrl) {
    if (typeof chrome === "undefined" || !chrome.runtime || !chrome.runtime.id) {
      showToast(trPage("sc_refresh"), 3800);
      return;
    }

    if (!trackUrl) {
      showToast(trPage("sc_no_track_det"), 2500);
      return;
    }

    showToast(trPage("searching_audio"), 0);
    try {
      const cid = await getClientId(false);
      const auth = (document.documentElement && document.documentElement.dataset.warpdlScAuth) || null;
      const res = await chrome.runtime.sendMessage({
        type: "warpdl_download_sc_track",
        trackUrl,
        cid,
        auth
      });

      if (res && res.ok) {
        showToast(trPage("sent_ok", { name: res.filename }), 3000);
      } else if (res && res.error === "offline") {
        showToast(trPage("sc_offline"), 3200);
      } else if (res && res.error === "not_a_track") {
        showToast(trPage("sc_not_track"), 2800);
      } else if (res && res.error === "no_client_id") {
        showToast(trPage("sc_no_cid"), 3400);
      } else if (res && res.error === "blocked_region") {
        showToast(trPage("sc_region"), 3200);
      } else if (res && res.error === "encrypted_stream") {
        showToast(trPage("sc_drm"), 3800);
      } else if (res && res.error === "no_stream") {
        showToast(trPage("sc_no_stream"), 3200);
      } else {
        showToast(trPage("sc_stream_err", { e: (res && res.error) || "unknown" }), 3400);
      }
    } catch (err) {
      const code = err && err.message ? err.message : "";
      if (code.includes("context invalidated")) {
        showToast(trPage("sc_refresh"), 3800);
      } else {
        showToast(trPage("sc_stream_err", { e: code || "unknown" }), 3400);
      }
    }
  }

  function createMenuItem(sampleRow, sampleTextEl, trackUrl) {
    const csRow = window.getComputedStyle(sampleRow);
    const csText = window.getComputedStyle(sampleTextEl || sampleRow);
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = MENU_ITEM_CLASS;
    btn.setAttribute("role", "menuitem");

    btn.style.fontFamily = csText.fontFamily;
    btn.style.fontSize = parseFloat(csText.fontSize) >= 11 ? csText.fontSize : "13px";
    btn.style.fontWeight = csText.fontWeight && csText.fontWeight !== "400" ? csText.fontWeight : "600";
    btn.style.lineHeight = csText.lineHeight;
    btn.style.letterSpacing = csText.letterSpacing;
    btn.style.gap = csRow.gap && csRow.gap !== "normal" ? csRow.gap : "10px";
    btn.style.paddingTop = parseFloat(csRow.paddingTop) > 0 ? csRow.paddingTop : "8px";
    btn.style.paddingBottom = parseFloat(csRow.paddingBottom) > 0 ? csRow.paddingBottom : "8px";
    btn.style.paddingLeft = parseFloat(csRow.paddingLeft) > 0 ? csRow.paddingLeft : "14px";
    btn.style.paddingRight = parseFloat(csRow.paddingRight) > 0 ? csRow.paddingRight : "14px";
    btn.style.minHeight = csRow.height && parseFloat(csRow.height) >= 28 ? csRow.height : "36px";
    btn.style.whiteSpace = "nowrap";
    btn.style.color = csText.color && csText.color !== "rgba(0, 0, 0, 0)" ? csText.color : "#ffffff";

    btn.innerHTML = `
      <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <path d="M8 2.25v7.5m0 0L4.75 6.5M8 9.75l3.25-3.25M3 13.25h10" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>
      </svg>
      <span>${trPage("sc_menu_dl")}</span>
    `;

    btn.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      dismissOpenMenus();
      triggerDownload(trackUrl);
    });

    return btn;
  }

  function getActiveMenuTrackUrl() {
    if (lastClickedTrack && Date.now() - lastClickedTrack.at < 8000) {
      return lastClickedTrack.url;
    }
    if (isSingleTrackPage()) {
      return normalizeTrackUrl(window.location.href);
    }
    return null;
  }

  function measureElementRect(el) {
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) return r;
    const inner = el.querySelector("button, a, [role='menuitem'], [role='button'], span, div");
    return inner ? inner.getBoundingClientRect() : r;
  }

  const observedShadowRoots = new WeakSet();

  function collectMatchingTextNodes(root, out) {
    if (!root) return;
    if (root instanceof ShadowRoot && !observedShadowRoots.has(root)) {
      observedShadowRoots.add(root);
      observer.observe(root, {
        childList: true,
        subtree: true
      });
    }

    const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      if (node.nodeType === Node.ELEMENT_NODE) {
        if (node.shadowRoot) {
          collectMatchingTextNodes(node.shadowRoot, out);
        }
        continue;
      }
      const label = (node.nodeValue || "")
        .replace(/[\u200B-\u200D\uFEFF]/g, "")
        .replace(/\s+/g, " ")
        .trim()
        .toLowerCase();
      if (label && MENU_LABEL_HINTS.has(label)) {
        out.push({ node, label });
      }
    }
  }

  function scanOpenMenus() {
    injectStyles(document);
    if (!document.body) return;
    if (Date.now() - lastClickScanAt > 3000) return;

    const visitedContainers = new Set();
    const matches = [];
    collectMatchingTextNodes(document.body, matches);

    for (const { node, label } of matches) {
      const textEl = node.parentElement;
      if (!textEl || textEl.closest(`.${MENU_ITEM_CLASS}`)) continue;

      const textRect = textEl.getBoundingClientRect();
      if (textRect.width <= 0 || textRect.height <= 0) continue;

      let itemRow = textEl.closest(
        "button, a, [role='menuitem'], [role='button'], [tabindex]:not([role='menu']):not([role='dialog'])"
      );
      if (itemRow && itemRow.getBoundingClientRect().height > 72) {
        itemRow = null;
      }
      if (!itemRow) {
        itemRow = textEl;
        while (itemRow.parentElement && itemRow.parentElement !== document.body) {
          const parentText = (itemRow.parentElement.textContent || "")
            .replace(/[\u200B-\u200D\uFEFF]/g, "")
            .replace(/\s+/g, " ")
            .trim()
            .toLowerCase();
          if (parentText === label) {
            itemRow = itemRow.parentElement;
          } else {
            break;
          }
        }
      } else {
        while (
          itemRow.parentElement &&
          itemRow.parentElement !== document.body &&
          itemRow.parentElement.getBoundingClientRect().height <= 72 &&
          itemRow.parentElement.querySelectorAll("button, a, [role='menuitem']").length <= 1
        ) {
          itemRow = itemRow.parentElement;
        }
      }

      const menu = itemRow.parentElement;
      if (!menu || menu === document.body) continue;
      if (visitedContainers.has(menu)) continue;
      visitedContainers.add(menu);

      if (menu.querySelector(`.${MENU_ITEM_CLASS}`)) continue;
      if (menu.children.length < 2 || menu.children.length > 20) continue;

      const menuRect = measureElementRect(menu);
      if (menuRect.width < 95 || menuRect.width > 450 || menuRect.height < 40) continue;

      const visibleChildren = Array.from(menu.children).filter((c) => {
        const r = measureElementRect(c);
        return r.width > 0 && r.height >= 16;
      });
      if (visibleChildren.length < 2) continue;
      const rFirst = measureElementRect(visibleChildren[0]);
      const rLast = measureElementRect(visibleChildren[visibleChildren.length - 1]);
      if (Math.abs(rLast.top - rFirst.top) < 14) continue;

      const trackUrl = getActiveMenuTrackUrl();
      if (!trackUrl) continue;

      const rootNode = menu.getRootNode();
      if (rootNode instanceof ShadowRoot) {
        injectStyles(rootNode);
      }

      const interactiveRow =
        itemRow.matches("button, a, [role='menuitem'], [role='button'], [tabindex]:not([role='menu'])")
          ? itemRow
          : itemRow.querySelector("button, a, [role='menuitem'], [role='button']") || itemRow;
      const itemBtn = createMenuItem(interactiveRow, textEl, trackUrl);

      if (itemRow.tagName === "LI") {
        const li = document.createElement("li");
        if (itemRow.className) li.className = itemRow.className;
        li.appendChild(itemBtn);
        menu.appendChild(li);
      } else {
        menu.appendChild(itemBtn);
      }
    }
  }

  let scanScheduled = false;
  function scheduleScan() {
    if (scanScheduled) return;
    scanScheduled = true;
    requestAnimationFrame(() => {
      scanScheduled = false;
      scanOpenMenus();
    });
  }

  const observer = new MutationObserver((mutations) => {
    if (Date.now() - lastClickScanAt > 3000) return;
    for (const m of mutations) {
      for (const n of m.addedNodes) {
        if (n.nodeType === Node.ELEMENT_NODE) {
          scheduleScan();
          return;
        }
      }
    }
  });

  const OBS_OPTS = {
    childList: true,
    subtree: true
  };

  function getScAuthHint() {
    return (document.documentElement && document.documentElement.dataset.warpdlScAuth) || null;
  }

  function getScCidHint() {
    return (
      (document.documentElement && document.documentElement.dataset.warpdlScCid) ||
      extractCidFromPerf() ||
      null
    );
  }

  async function openScPlaylistModal(setUrl) {
    if (typeof chrome === "undefined" || !chrome.runtime || !chrome.runtime.id) {
      showToast(trPage("sc_refresh"), 3800);
      return;
    }
    const normSet = normalizeScSetUrl(setUrl, window.location.origin);
    if (!normSet) {
      showToast(trPage("sc_open_pl"), 2800);
      return;
    }
    showToast(trPage("sc_pl_loading"), 0);
    let pl = null;
    let cid = null;
    const auth = getScAuthHint();
    try {
      cid = await getClientId(false);
      pl = await chrome.runtime.sendMessage({
        type: "warpdl_get_sc_playlist",
        setUrl: normSet,
        cid,
        auth
      });
    } catch (err) {
      const msg = err && err.message ? err.message : "";
      if (msg.includes("context invalidated")) {
        showToast(trPage("sc_refresh"), 3800);
        return;
      }
      pl = null;
    }

    if (!pl || !pl.ok || !Array.isArray(pl.tracks) || pl.tracks.length === 0) {
      const errCode = pl && pl.error;
      if (errCode === "no_client_id" || errCode === "unauthorized") {
        showToast(trPage("sc_pl_no_key"), 3600);
      } else {
        showToast(trPage("sc_pl_fail"), 3600);
      }
      return;
    }

    const toastEl = document.getElementById(TOAST_ID);
    if (toastEl) delete toastEl.dataset.visible;

    const byId = new Map(pl.tracks.map((t) => [String(t.id), t]));
    const playableCount = pl.tracks.filter((t) => !t.disabled).length;
    openPlaylistPicker({
      title: pl.title || trPage("sc_pl_title_def"),
      subtitle: playableCount < pl.tracks.length
        ? trPage("sc_pl_sub_avail", { p: playableCount, t: pl.tracks.length })
        : trPage("sc_pl_sub_all", { t: pl.tracks.length }),
      items: pl.tracks,
      qualities: null,
      defaultFolderChecked: true,
      onSubmit: async ({ selectedIds, useSubfolder, isCancelled, setStatus, close }) => {
        const subfolder = useSubfolder ? (pl.title || "SoundCloud Playlist") : null;
        let queued = 0;
        let failed = 0;
        for (let i = 0; i < selectedIds.length; i += 1) {
          if (isCancelled()) return;
          const t = byId.get(String(selectedIds[i]));
          if (!t || t.disabled || !t.permalinkUrl) {
            failed += 1;
            continue;
          }
          setStatus(trPage("sc_pl_dl_prog", { i: i + 1, t: selectedIds.length }));
          const res = await chrome.runtime.sendMessage({
            type: "warpdl_download_sc_track",
            trackUrl: t.permalinkUrl,
            cid,
            auth,
            subfolder,
            metaAlbum: pl.title || null
          }).catch(() => null);
          if (res && res.ok) queued += 1;
          else failed += 1;
          if (i + 1 < selectedIds.length) {
            await new Promise((r) => setTimeout(r, 140));
          }
        }
        close();
        if (queued > 0) {
          const tail = failed > 0 ? trPage("sc_pl_skipped", { n: failed }) : "";
          showToast(trPage("sc_pl_added", { n: queued, tail }), 3800);
        } else {
          showToast(trPage("sc_pl_add_fail"), 3400);
        }
      }
    });
  }

  function ensurePlaylistSetButton() {
    const normSet = normalizeScSetUrl(window.location.href, window.location.origin);
    const oldBtn = document.getElementById(PL_BTN_ID);
    if (!normSet) {
      if (oldBtn) oldBtn.remove();
      return;
    }
    injectStyles();
    const target =
      document.querySelector(".listenEngagement__actions .sc-button-group") ||
      document.querySelector(".listenEngagement__footer .sc-button-group") ||
      document.querySelector(".soundActions .sc-button-group");
    if (!target) return;
    if (oldBtn && target.contains(oldBtn)) return;
    if (oldBtn) oldBtn.remove();

    const btn = document.createElement("button");
    btn.id = PL_BTN_ID;
    btn.type = "button";
    btn.textContent = trPage("sc_dl_playlist");
    btn.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      openScPlaylistModal(window.location.href);
    });
    target.appendChild(btn);
  }

  if (typeof chrome !== "undefined" && chrome.runtime && chrome.runtime.onMessage) {
    chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
      if (msg && msg.type === "warpdl_open_sc_playlist") {
        openScPlaylistModal(msg.setUrl || window.location.href);
        sendResponse({ ok: true });
        return;
      }
      if (msg && msg.type === "warpdl_get_sc_ctx") {
        const cid = getScCidHint();
        const auth = getScAuthHint();
        let playingUrl = null;
        const badgeLink = document.querySelector("a.playbackSoundBadge__titleLink");
        if (badgeLink) {
          playingUrl = normalizeTrackUrl(badgeLink.href || badgeLink.getAttribute("href"));
        } else {
          const footerLinks = document.querySelectorAll("footer a[href], [class*='playControls' i] a[href]");
          for (const a of footerLinks) {
            const u = normalizeTrackUrl(a.href || a.getAttribute("href"));
            if (u) {
              playingUrl = u;
              break;
            }
          }
        }
        sendResponse({
          cid,
          auth,
          playingUrl,
          setUrl: normalizeScSetUrl(window.location.href, window.location.origin)
        });
      }
    });
  }

  let lastScHref = window.location.href;
  setInterval(() => {
    if (window.location.href !== lastScHref) {
      lastScHref = window.location.href;
    }
    ensurePlaylistSetButton();
  }, 900);

  if (document.body) {
    observer.observe(document.body, OBS_OPTS);
    scanOpenMenus();
    ensurePlaylistSetButton();
  } else {
    document.addEventListener("DOMContentLoaded", () => {
      observer.observe(document.body, OBS_OPTS);
      scanOpenMenus();
      ensurePlaylistSetButton();
    });
  }
})();
