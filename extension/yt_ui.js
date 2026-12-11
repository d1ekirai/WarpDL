(() => {
  if (window.__warpdlYtUiLoaded) return;
  window.__warpdlYtUiLoaded = true;

  const { fmtBytesPage: fmtBytes, sanitizeFilename, formatTimestampInputEl, parseTimestamp: parseYtTimestamp, openPlaylistPicker, trPage } = globalThis.WarpDLShared;
  const STYLE_ID = "warpdl-yt-style";
  const BTN_ID = "warpdl-yt-btn";
  const PL_BTN_ID = "warpdl-yt-pl-btn";
  const POPUP_ID = "warpdl-yt-menu";
  const TOAST_ID = "warpdl-yt-toast";

  let toastTimer = null;

  function extractYtMeta(playerRes, albumTitle = null) {
    const details = (playerRes && playerRes.data && playerRes.data.videoDetails) || {};
    const thumbs = (details.thumbnail && Array.isArray(details.thumbnail.thumbnails))
      ? details.thumbnail.thumbnails
      : [];
    let coverUrl = null;
    let bestW = -1;
    for (const t of thumbs) {
      if (t && t.url && (Number(t.width) || 0) >= bestW) {
        bestW = Number(t.width) || 0;
        coverUrl = t.url;
      }
    }
    if (!coverUrl && details.videoId) {
      coverUrl = `https://i.ytimg.com/vi/${details.videoId}/hqdefault.jpg`;
    }
    return {
      metaTitle: details.title || null,
      metaArtist: details.author || null,
      metaAlbum: albumTitle || null,
      coverUrl
    };
  }

  function injectStyles() {
    if (document.getElementById(STYLE_ID)) return;
    const style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = `
      #${BTN_ID} {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 6px;
        height: 36px;
        padding: 0 14px;
        margin-left: 8px;
        border-radius: 18px;
        border: 1px solid rgba(255, 255, 255, 0.28);
        background: #0b0b0b;
        color: #ffffff;
        font-family: "YouTube Sans", "Roboto", -apple-system, BlinkMacSystemFont, sans-serif;
        font-size: 14px;
        font-weight: 600;
        line-height: 1;
        cursor: pointer;
        white-space: nowrap;
        flex-shrink: 0;
        transition: background-color 0.14s ease, color 0.14s ease, transform 0.1s ease;
      }
      #${BTN_ID}:hover {
        background: #ffffff;
        color: #000000;
        border-color: #ffffff;
      }
      #${BTN_ID}:active {
        transform: scale(0.97);
      }
      #${BTN_ID} svg, #${PL_BTN_ID} svg {
        width: 16px;
        height: 16px;
        flex-shrink: 0;
      }
      #${PL_BTN_ID} {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 6px;
        height: 36px;
        padding: 0 14px;
        margin-left: 8px;
        border-radius: 18px;
        border: 1px solid rgba(255, 255, 255, 0.28);
        background: #0b0b0b;
        color: #ffffff;
        font-family: "YouTube Sans", "Roboto", -apple-system, BlinkMacSystemFont, sans-serif;
        font-size: 13.5px;
        font-weight: 600;
        cursor: pointer;
        white-space: nowrap;
        flex-shrink: 0;
        transition: background-color 0.14s ease, color 0.14s ease;
      }
      #${PL_BTN_ID}:hover {
        background: #ffffff;
        color: #000000;
        border-color: #ffffff;
      }
      #${POPUP_ID} {
        position: fixed;
        z-index: 2147483646;
        min-width: 240px;
        max-width: 330px;
        background: rgba(10, 10, 10, 0.96);
        backdrop-filter: blur(14px);
        border: 1px solid rgba(255, 255, 255, 0.28);
        border-radius: 12px;
        padding: 6px;
        box-shadow: 0 12px 32px rgba(0, 0, 0, 0.65);
        color: #ffffff;
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      }
      #${POPUP_ID} .warpdl-yt-hdr {
        font-size: 11.5px;
        font-weight: 600;
        color: #a8a8a8;
        padding: 6px 10px 4px;
        border-bottom: 1px solid rgba(255, 255, 255, 0.12);
        margin-bottom: 4px;
      }
      #${POPUP_ID} .warpdl-yt-audio-row {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 4px 8px 6px;
        border-bottom: 1px solid rgba(255, 255, 255, 0.10);
        margin-bottom: 4px;
        font-size: 11.5px;
        color: #b4b4b4;
      }
      #${POPUP_ID} .warpdl-yt-audio-sel {
        flex: 1;
        min-width: 0;
        background: #17171c;
        color: #ffffff;
        border: 1px solid rgba(255, 255, 255, 0.18);
        border-radius: 6px;
        padding: 3px 6px;
        font-size: 11.5px;
        outline: none;
        cursor: pointer;
      }
      #${POPUP_ID} .warpdl-yt-trim-row {
        display: flex;
        align-items: center;
        gap: 4px;
        padding: 4px 8px 6px;
        border-bottom: 1px solid rgba(255, 255, 255, 0.10);
        margin-bottom: 4px;
        font-size: 11.5px;
        color: #b4b4b4;
      }
      #${POPUP_ID} .warpdl-yt-trim-inp {
        width: 62px;
        background: #17171c;
        color: #ffffff;
        border: 1px solid rgba(255, 255, 255, 0.18);
        border-radius: 6px;
        padding: 3px 5px;
        font-size: 11.5px;
        font-variant-numeric: tabular-nums;
        text-align: center;
        outline: none;
      }
      #${POPUP_ID} .warpdl-yt-trim-inp:focus {
        border-color: rgba(255, 255, 255, 0.55);
      }
      #${POPUP_ID} .warpdl-yt-trim-btn {
        background: #1d1d24;
        color: #d4d4dc;
        border: 1px solid rgba(255, 255, 255, 0.14);
        border-radius: 6px;
        padding: 2px 5px;
        font-size: 11px;
        cursor: pointer;
        line-height: 1.25;
      }
      #${POPUP_ID} .warpdl-yt-trim-btn:hover {
        background: #ffffff;
        color: #000000;
      }
      #${POPUP_ID} .warpdl-yt-opt {
        display: flex;
        align-items: center;
        justify-content: space-between;
        width: 100%;
        padding: 8px 10px;
        border: 0;
        border-radius: 8px;
        background: transparent;
        color: #ffffff;
        font-size: 13px;
        font-weight: 500;
        text-align: left;
        cursor: pointer;
      }
      #${POPUP_ID} .warpdl-yt-opt:hover {
        background: #ffffff;
        color: #000000;
      }
      #${POPUP_ID} .warpdl-yt-msg {
        padding: 10px;
        font-size: 12.5px;
        color: #d0d0d0;
      }
      #${TOAST_ID} {
        position: fixed;
        right: 20px;
        bottom: 24px;
        z-index: 2147483647;
        display: none;
        align-items: center;
        padding: 10px 14px;
        border-radius: 10px;
        border: 1px solid rgba(255, 255, 255, 0.28);
        background: rgba(10, 10, 10, 0.94);
        backdrop-filter: blur(12px);
        color: #ffffff;
        font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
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

  function showToast(text, autoHideMs = 3000) {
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
    if (autoHideMs > 0) {
      toastTimer = setTimeout(() => {
        delete toast.dataset.visible;
      }, autoHideMs);
    }
  }

  let activeRepositionFn = null;

  function closeQualityPopup() {
    if (activeRepositionFn) {
      window.removeEventListener("scroll", activeRepositionFn, true);
      window.removeEventListener("resize", activeRepositionFn);
      activeRepositionFn = null;
    }
    const existing = document.getElementById(POPUP_ID);
    if (existing) existing.remove();
  }

  function getCurrentVideoId() {
    try {
      const u = new URL(window.location.href);
      const v = u.searchParams.get("v");
      if (v) return v;
      const parts = u.pathname.split("/").filter(Boolean);
      if (parts.length >= 2 && (parts[0] === "shorts" || parts[0] === "live")) {
        return parts[1];
      }
    } catch (_) {}
    return null;
  }

  function getCurrentListId() {
    try {
      const u = new URL(window.location.href);
      return u.searchParams.get("list") || null;
    } catch (_) {}
    return null;
  }

  function fetchPlaylistViaMainWorld(listId) {
    return new Promise((resolve) => {
      const reqId = `ytpl_${Date.now()}_${Math.random().toString(36).slice(2)}`;
      let finished = false;
      const timer = setTimeout(() => {
        if (finished) return;
        finished = true;
        window.removeEventListener("warpdl-yt-playlist-res", onRes);
        resolve({ ok: false, error: "timeout" });
      }, 14000);

      const onRes = (ev) => {
        const d = ev && ev.detail;
        if (!d || d.reqId !== reqId) return;
        finished = true;
        clearTimeout(timer);
        window.removeEventListener("warpdl-yt-playlist-res", onRes);
        resolve(d.res || { ok: false, error: "empty_response" });
      };

      window.addEventListener("warpdl-yt-playlist-res", onRes);
      window.dispatchEvent(new CustomEvent("warpdl-yt-playlist-req", { detail: { reqId, listId } }));
    });
  }

  function pickOptionByQuality(options, qualityId) {
    if (!Array.isArray(options) || options.length === 0) return null;
    if (qualityId === "audio") {
      return options.find((o) => o.label === "audio") || options[options.length - 1];
    }
    const videoOpts = options.filter((o) => o.label !== "audio");
    if (videoOpts.length === 0) return options[0];
    const targetH = Number(qualityId);
    if (Number.isFinite(targetH) && targetH > 0) {
      return videoOpts.find((o) => (o.height || 0) <= targetH) || videoOpts[videoOpts.length - 1];
    }
    return videoOpts[0];
  }

  function scrapePlaylistFromDomFallback(listId) {
    const videos = [];
    const seen = new Set();
    const selectors = [
      "ytd-playlist-panel-video-renderer",
      "ytd-playlist-video-renderer"
    ];
    for (const sel of selectors) {
      for (const row of document.querySelectorAll(sel)) {
        const a = row.querySelector("a#wc-endpoint, a#video-title, a[href*='v=']");
        if (!a) continue;
        try {
          const u = new URL(a.href || a.getAttribute("href"), location.origin);
          const vid = u.searchParams.get("v");
          if (!vid || seen.has(vid)) continue;
          seen.add(vid);
          const titleEl = row.querySelector("#video-title");
          const bylineEl = row.querySelector("#byline, #channel-name a");
          const durEl = row.querySelector("ytd-thumbnail-overlay-time-status-renderer, .badge-shape-wiz__text");
          videos.push({
            videoId: vid,
            title: (titleEl && titleEl.textContent || "").trim() || `Video ${vid}`,
            author: (bylineEl && bylineEl.textContent || "").trim(),
            duration: (durEl && durEl.textContent || "").trim()
          });
        } catch (_) {}
      }
      if (videos.length > 0) break;
    }
    const hdrTitle = document.querySelector(
      "ytd-playlist-panel-renderer h3.title, ytd-playlist-header-renderer h1, #header-description .title"
    );
    return {
      ok: videos.length > 0,
      listId,
      title: (hdrTitle && hdrTitle.textContent || "").trim() || `Playlist_${listId}`,
      videos
    };
  }

  async function openPlaylistModal(listId) {
    if (!listId) {
      showToast(trPage("yt_pl_not_found"), 2800);
      return;
    }
    showToast(trPage("yt_pl_loading"), 2500);
    let pl = await fetchPlaylistViaMainWorld(listId);
    if (!pl || !pl.ok || !Array.isArray(pl.videos) || pl.videos.length === 0) {
      pl = scrapePlaylistFromDomFallback(listId);
    }
    if (!pl || !pl.ok || !Array.isArray(pl.videos) || pl.videos.length === 0) {
      showToast(trPage("yt_pl_fail"), 3400);
      return;
    }

    openPlaylistPicker({
      title: pl.title || trPage("yt_playlist"),
      subtitle: trPage("yt_pl_sub", { n: pl.videos.length }),
      items: pl.videos.map((v) => ({
        id: v.videoId,
        title: v.title,
        meta: v.duration || v.author || ""
      })),
      qualities: [
        { id: "max", label: trPage("yt_q_max") },
        { id: "2160", label: "4K (2160p)" },
        { id: "1440", label: "2K (1440p)" },
        { id: "1080", label: "1080p" },
        { id: "720", label: "720p" },
        { id: "480", label: "480p" },
        { id: "360", label: "360p" },
        { id: "audio", label: trPage("yt_q_audio") }
      ],
      defaultFolderChecked: true,
      onSubmit: async ({ selectedIds, qualityId, useSubfolder, isCancelled, setStatus, close }) => {
        const subFolder = useSubfolder ? (pl.title || `Playlist_${listId}`) : null;
        let queued = 0;
        let failed = 0;
        for (let i = 0; i < selectedIds.length; i += 1) {
          if (isCancelled()) return;
          const vid = selectedIds[i];
          setStatus(trPage("yt_pl_prog", { i: i + 1, t: selectedIds.length }));
          try {
            const playerRes = await fetchPlayerViaMainWorld(vid);
            if (!playerRes || !playerRes.ok || !playerRes.data) {
              failed += 1;
              continue;
            }
            const audioTracks = extractAudioTracks(playerRes.data, playerRes.activeAudioTrack);
            const chosenAudio = audioTracks[0] ? audioTracks[0].format : null;
            const opts = parsePlayerOptions(vid, playerRes.data, playerRes.clientName, chosenAudio);
            const opt = pickOptionByQuality(opts, qualityId);
            if (!opt) {
              failed += 1;
              continue;
            }
            const dlRes = await chrome.runtime.sendMessage({
              type: "warpdl_download_yt",
              videoUrl: opt.videoUrl,
              audioUrl: opt.audioUrl,
              filename: opt.filename,
              userAgent: playerRes.clientUa || null,
              subfolder: subFolder,
              ...extractYtMeta(playerRes, subFolder || null)
            });
            if (dlRes && dlRes.ok) queued += 1;
            else failed += 1;
          } catch (_) {
            failed += 1;
          }
          if (i + 1 < selectedIds.length) {
            await new Promise((r) => setTimeout(r, 220));
          }
        }
        close();
        if (queued > 0) {
          const tail = failed > 0 ? trPage("sc_pl_skipped", { n: failed }) : "";
          showToast(trPage("yt_pl_added", { n: queued, tail }), 3800);
        } else {
          showToast(trPage("yt_pl_add_fail"), 3600);
        }
      }
    });
  }

  function fetchPlayerViaMainWorld(videoId) {
    return new Promise((resolve) => {
      const reqId = `yt_${Date.now()}_${Math.random().toString(36).slice(2)}`;
      let finished = false;
      const timer = setTimeout(() => {
        if (finished) return;
        finished = true;
        window.removeEventListener("warpdl-yt-res", onRes);
        resolve({ ok: false, error: "timeout" });
      }, 10000);

      const onRes = (ev) => {
        const d = ev && ev.detail;
        if (!d || d.reqId !== reqId) return;
        finished = true;
        clearTimeout(timer);
        window.removeEventListener("warpdl-yt-res", onRes);
        resolve(d.res || { ok: false, error: "empty_response" });
      };

      window.addEventListener("warpdl-yt-res", onRes);
      window.dispatchEvent(new CustomEvent("warpdl-yt-req", { detail: { reqId, videoId } }));
    });
  }

  function isBetterAudioCandidate(cur, prev) {
    if (!prev) return true;
    const curDrc = !!cur.isDrc;
    const prevDrc = !!prev.isDrc;
    if (curDrc !== prevDrc) return !curDrc;
    if (cur.itag === 140 && prev.itag !== 140) return true;
    if (prev.itag === 140 && cur.itag !== 140) return false;
    return (cur.bitrate || 0) > (prev.bitrate || 0);
  }

  function extractAudioTracks(data, activeAudioTrack) {
    const streaming = (data && data.streamingData) || {};
    const adaptive = Array.isArray(streaming.adaptiveFormats) ? streaming.adaptiveFormats : [];
    const byTrack = new Map();

    for (const f of adaptive) {
      if (!f || !f.url) continue;
      const mime = String(f.mimeType || "").toLowerCase();
      if (!mime.startsWith("audio/mp4")) continue;
      const at = f.audioTrack || null;
      const id = at && at.id ? String(at.id) : "";
      const name = at && at.displayName ? String(at.displayName) : "";
      const key = id || name || "default";
      const existing = byTrack.get(key);
      if (!existing || isBetterAudioCandidate(f, existing.format)) {
        byTrack.set(key, {
          key,
          id,
          label: name || (id ? id : trPage("yt_track_orig")),
          isDefault: !!(at && at.audioIsDefault),
          isAutoDubbed: !!(at && at.isAutoDubbed),
          format: f
        });
      }
    }

    const activeId = activeAudioTrack && activeAudioTrack.id ? String(activeAudioTrack.id) : "";
    const activeBase = activeId.split(".")[0].toLowerCase();
    const activeName = activeAudioTrack && activeAudioTrack.name ? String(activeAudioTrack.name).toLowerCase() : "";

    const scoreTrack = (t) => {
      let s = 0;
      const tId = (t.id || "").toLowerCase();
      const tBase = tId.split(".")[0];
      const tLabel = (t.label || "").toLowerCase();
      if (activeId && t.id === activeId) s += 2000;
      else if (activeBase && tBase && tBase === activeBase && activeName && tLabel.includes("original") === activeName.includes("original")) s += 1500;
      else if (activeName && tLabel === activeName) s += 1400;

      if (t.isDefault) s += 500;
      if (tLabel.includes("original") || tLabel.includes("оригинал") || tLabel.includes("оригінал")) s += 250;
      if (!t.isAutoDubbed) s += 100;
      return s;
    };

    return Array.from(byTrack.values()).sort((a, b) => scoreTrack(b) - scoreTrack(a));
  }

  function parsePlayerOptions(videoId, data, clientName, chosenAudioFormat) {
    const title =
      sanitizeFilename((data.videoDetails && data.videoDetails.title) || "") || `YouTube_${videoId}`;
    const streaming = data.streamingData || {};
    const progressive = Array.isArray(streaming.formats) ? streaming.formats : [];
    const adaptive = Array.isArray(streaming.adaptiveFormats) ? streaming.adaptiveFormats : [];

    const bestAudio = chosenAudioFormat || null;

    const byLabel = new Map();
    const isAvc = (mime) => String(mime || "").toLowerCase().includes("avc1");

    for (const f of adaptive) {
      if (!f || !f.url) continue;
      const mime = String(f.mimeType || "").toLowerCase();
      if (!mime.startsWith("video/mp4") || !bestAudio) continue;
      const label = f.qualityLabel || `${f.height || 0}p`;
      const prev = byLabel.get(label);
      if (!prev) {
        byLabel.set(label, { format: f, progressive: false });
      } else {
        const prevAvc = isAvc(prev.format.mimeType);
        const curAvc = isAvc(mime);
        if ((curAvc && !prevAvc) || (curAvc === prevAvc && (f.bitrate || 0) > (prev.format.bitrate || 0))) {
          byLabel.set(label, { format: f, progressive: false });
        }
      }
    }

    for (const f of progressive) {
      if (!f || !f.url) continue;
      const mime = String(f.mimeType || "").toLowerCase();
      if (!mime.startsWith("video/mp4")) continue;
      const label = f.qualityLabel || `${f.height || 360}p`;
      byLabel.set(label, { format: f, progressive: true });
    }

    const audioBytes = bestAudio && bestAudio.contentLength ? Number(bestAudio.contentLength) : 0;
    const options = [];

    for (const [label, entry] of byLabel.entries()) {
      const f = entry.format;
      const vBytes = f.contentLength ? Number(f.contentLength) : 0;
      const totalBytes = entry.progressive ? vBytes : vBytes > 0 && audioBytes > 0 ? vBytes + audioBytes : vBytes;
      const codecTag = isAvc(f.mimeType) ? "MP4" : "MP4 AV1";
      const isUnrestrictedClient = clientName === "VISIONOS" || clientName === "ANDROID_VR";
      const stableTag = entry.progressive && clientName && !isUnrestrictedClient ? trPage("yt_stable_tag") : "";
      const sizeStr = totalBytes > 0 ? fmtBytes(totalBytes) : "";
      options.push({
        label,
        height: f.height || 0,
        fps: f.fps || 30,
        display: sizeStr ? `${label} (${codecTag}${stableTag}) · ${sizeStr}` : `${label} (${codecTag}${stableTag})`,
        videoUrl: f.url,
        audioUrl: entry.progressive ? null : bestAudio.url,
        filename: `${title} [${label}].mp4`
      });
    }

    options.sort((a, b) => (b.height - a.height) || (b.fps - a.fps));

    if (bestAudio) {
      const sizeStr = audioBytes > 0 ? fmtBytes(audioBytes) : "";
      options.push({
        label: "audio",
        height: -1,
        fps: 0,
        display: sizeStr ? `${trPage("yt_audio_only")} · ${sizeStr}` : trPage("yt_audio_only"),
        videoUrl: bestAudio.url,
        audioUrl: null,
        filename: `${title}.m4a`
      });
    }

    return options;
  }

  async function openQualityPopup(anchorBtn) {
    closeQualityPopup();
    if (typeof chrome === "undefined" || !chrome.runtime || !chrome.runtime.id) {
      showToast(trPage("yt_refresh"), 3600);
      return;
    }

    const videoId = getCurrentVideoId();
    if (!videoId) {
      showToast(trPage("yt_open_video"), 2800);
      return;
    }

    injectStyles();
    const menu = document.createElement("div");
    menu.id = POPUP_ID;
    menu.innerHTML = `<div class="warpdl-yt-hdr">${trPage("yt_hdr_loading")}</div><div class="warpdl-yt-msg">${trPage("yt_fmt_loading")}</div>`;
    document.body.appendChild(menu);

    const positionMenu = () => {
      if (!document.body.contains(menu) || !document.body.contains(anchorBtn)) {
        closeQualityPopup();
        return;
      }
      const rect = anchorBtn.getBoundingClientRect();
      if (rect.bottom < 0 || rect.top > window.innerHeight) {
        closeQualityPopup();
        return;
      }
      const menuH = menu.offsetHeight || 160;
      const menuW = menu.offsetWidth || 250;
      const top =
        rect.bottom + 6 + menuH <= window.innerHeight - 10
          ? rect.bottom + 6
          : Math.max(10, rect.top - menuH - 6);
      const left = Math.max(12, Math.min(window.innerWidth - menuW - 12, rect.left));
      menu.style.top = `${top}px`;
      menu.style.left = `${left}px`;
    };

    activeRepositionFn = positionMenu;
    window.addEventListener("scroll", positionMenu, { passive: true, capture: true });
    window.addEventListener("resize", positionMenu, { passive: true });
    positionMenu();

    try {
      const playerRes = await fetchPlayerViaMainWorld(videoId);
      if (!document.body.contains(menu)) return;

      if (!playerRes || !playerRes.ok || !playerRes.data) {
        menu.textContent = "";
        const hdr = document.createElement("div");
        hdr.className = "warpdl-yt-hdr";
        hdr.textContent = "WarpDL";
        const msg = document.createElement("div");
        msg.className = "warpdl-yt-msg";
        msg.textContent = trPage("yt_fmt_fail", { e: (playerRes && playerRes.error) || trPage("yt_err_word") });
        menu.appendChild(hdr);
        menu.appendChild(msg);
        positionMenu();
        return;
      }

      const audioTracks = extractAudioTracks(playerRes.data, playerRes.activeAudioTrack);
      let selectedTrackIdx = 0;
      let trimStartStr = "";
      let trimEndStr = "";

      const getPlayerTimeStr = () => {
        const v = document.querySelector("video.html5-main-video") || document.querySelector("video");
        if (!v || !Number.isFinite(v.currentTime)) return "0:00";
        const tot = Math.floor(v.currentTime);
        const h = Math.floor(tot / 3600);
        const m = Math.floor((tot % 3600) / 60);
        const s = tot % 60;
        return h > 0
          ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`
          : `${m}:${String(s).padStart(2, "0")}`;
      };

      const renderMenuOptions = () => {
        menu.textContent = "";
        const hdr = document.createElement("div");
        hdr.className = "warpdl-yt-hdr";
        hdr.textContent = trPage("yt_hdr_pick");
        menu.appendChild(hdr);

        const listId = getCurrentListId();
        if (listId) {
          const plRow = document.createElement("button");
          plRow.type = "button";
          plRow.className = "warpdl-yt-opt";
          plRow.style.fontWeight = "700";
          plRow.style.borderBottom = "1px solid rgba(255,255,255,0.10)";
          plRow.style.marginBottom = "4px";
          plRow.textContent = trPage("yt_dl_full_pl");
          plRow.addEventListener("click", (ev) => {
            ev.preventDefault();
            ev.stopPropagation();
            closeQualityPopup();
            openPlaylistModal(listId);
          });
          menu.appendChild(plRow);
        }

        const trimRow = document.createElement("div");
        trimRow.className = "warpdl-yt-trim-row";
        const tLbl = document.createElement("span");
        tLbl.textContent = "✂";
        tLbl.title = trPage("yt_trim_opt_title");

        const startInp = document.createElement("input");
        startInp.type = "text";
        startInp.className = "warpdl-yt-trim-inp";
        startInp.placeholder = "0:00";
        startInp.title = trPage("yt_trim_start_title");
        startInp.value = trimStartStr;
        startInp.addEventListener("input", (ev) => {
          trimStartStr = formatTimestampInputEl(startInp, ev);
        });
        startInp.addEventListener("click", (ev) => ev.stopPropagation());

        const snapStart = document.createElement("button");
        snapStart.type = "button";
        snapStart.className = "warpdl-yt-trim-btn";
        snapStart.textContent = "⏱";
        snapStart.title = trPage("yt_snap_start_title");
        snapStart.addEventListener("click", (ev) => {
          ev.stopPropagation();
          delete startInp.dataset.manualColon;
          trimStartStr = getPlayerTimeStr();
          startInp.value = trimStartStr;
        });

        const dash = document.createElement("span");
        dash.textContent = "–";

        const endInp = document.createElement("input");
        endInp.type = "text";
        endInp.className = "warpdl-yt-trim-inp";
        endInp.placeholder = trPage("trim_end_ph");
        endInp.title = trPage("yt_trim_end_title");
        endInp.value = trimEndStr;
        endInp.addEventListener("input", (ev) => {
          trimEndStr = formatTimestampInputEl(endInp, ev);
        });
        endInp.addEventListener("click", (ev) => ev.stopPropagation());

        const snapEnd = document.createElement("button");
        snapEnd.type = "button";
        snapEnd.className = "warpdl-yt-trim-btn";
        snapEnd.textContent = "⏱";
        snapEnd.title = trPage("yt_snap_end_title");
        snapEnd.addEventListener("click", (ev) => {
          ev.stopPropagation();
          delete endInp.dataset.manualColon;
          trimEndStr = getPlayerTimeStr();
          endInp.value = trimEndStr;
        });

        const clrBtn = document.createElement("button");
        clrBtn.type = "button";
        clrBtn.className = "warpdl-yt-trim-btn";
        clrBtn.textContent = "✕";
        clrBtn.title = trPage("yt_trim_reset_title");
        clrBtn.addEventListener("click", (ev) => {
          ev.stopPropagation();
          delete startInp.dataset.manualColon;
          delete endInp.dataset.manualColon;
          trimStartStr = "";
          trimEndStr = "";
          startInp.value = "";
          endInp.value = "";
        });

        trimRow.appendChild(tLbl);
        trimRow.appendChild(startInp);
        trimRow.appendChild(snapStart);
        trimRow.appendChild(dash);
        trimRow.appendChild(endInp);
        trimRow.appendChild(snapEnd);
        trimRow.appendChild(clrBtn);
        menu.appendChild(trimRow);

        if (audioTracks.length > 1) {
          const aRow = document.createElement("div");
          aRow.className = "warpdl-yt-audio-row";
          const aLbl = document.createElement("span");
          aLbl.textContent = trPage("yt_audio_track");
          const sel = document.createElement("select");
          sel.className = "warpdl-yt-audio-sel";
          audioTracks.forEach((tr, i) => {
            const optEl = document.createElement("option");
            optEl.value = String(i);
            optEl.textContent = tr.label;
            if (i === selectedTrackIdx) optEl.selected = true;
            sel.appendChild(optEl);
          });
          sel.addEventListener("change", (ev) => {
            ev.stopPropagation();
            selectedTrackIdx = Number(sel.value) || 0;
            renderMenuOptions();
          });
          aRow.appendChild(aLbl);
          aRow.appendChild(sel);
          menu.appendChild(aRow);
        }

        const chosenAudio = audioTracks[selectedTrackIdx] ? audioTracks[selectedTrackIdx].format : null;
        const options = parsePlayerOptions(videoId, playerRes.data, playerRes.clientName, chosenAudio);
        if (options.length === 0) {
          const msg = document.createElement("div");
          msg.className = "warpdl-yt-msg";
          msg.textContent = trPage("yt_no_mp4");
          menu.appendChild(msg);
          positionMenu();
          return;
        }

        for (const opt of options) {
          const b = document.createElement("button");
          b.type = "button";
          b.className = "warpdl-yt-opt";
          b.textContent = opt.display;
          b.addEventListener("click", async (ev) => {
            ev.preventDefault();
            ev.stopPropagation();
            const ts = parseYtTimestamp(trimStartStr);
            const te = parseYtTimestamp(trimEndStr);
            if (Number.isNaN(ts) || Number.isNaN(te)) {
              showToast(trPage("yt_trim_fmt_err"), 3000);
              return;
            }
            const hasTrim = (ts !== null && ts > 0) || (te !== null && te > 0);
            if (hasTrim && te !== null && (ts || 0) >= te) {
              showToast(trPage("trim_order_err"), 3000);
              return;
            }
            closeQualityPopup();
            showToast(trPage("ui_starting_name", { name: opt.filename }), 2500);
            try {
              const dlRes = await chrome.runtime.sendMessage({
                type: "warpdl_download_yt",
                videoUrl: opt.videoUrl,
                audioUrl: opt.audioUrl,
                filename: opt.filename,
                userAgent: playerRes.clientUa || null,
                trimStart: hasTrim ? (ts || 0) : null,
                trimEnd: hasTrim ? te : null,
                ...extractYtMeta(playerRes)
              });
              if (dlRes && dlRes.queuedWake) {
                showToast(trPage("ui_starting_warpdl_for", { name: opt.filename }), 3400);
              } else if (dlRes && dlRes.ok) {
                showToast(trPage("sent_ok", { name: opt.filename }), 3200);
              } else if (dlRes && dlRes.error === "offline") {
                showToast(trPage("run_pc"), 3400);
              } else {
                showToast(trPage("yt_start_err", { e: (dlRes && dlRes.error) || "unknown" }), 3200);
              }
            } catch (_) {
              showToast(trPage("yt_refresh"), 3600);
            }
          });
          menu.appendChild(b);
        }
        positionMenu();
      };

      renderMenuOptions();
    } catch (_) {
      if (document.body.contains(menu)) {
        menu.innerHTML = `<div class="warpdl-yt-hdr">WarpDL</div><div class="warpdl-yt-msg">${trPage("yt_refresh")}</div>`;
        positionMenu();
      }
    }
  }

  document.addEventListener(
    "click",
    (ev) => {
      const menu = document.getElementById(POPUP_ID);
      if (!menu) return;
      if (menu.contains(ev.target)) return;
      if (ev.target && ev.target.closest && ev.target.closest(`#${BTN_ID}`)) return;
      closeQualityPopup();
    },
    true
  );

  function findActiveTarget() {
    const watchTarget =
      document.querySelector("ytd-watch-metadata #actions #actions-inner #top-level-buttons-computed") ||
      document.querySelector("ytd-watch-metadata #actions #top-level-buttons-computed") ||
      document.querySelector("#above-the-fold #actions #top-level-buttons-computed") ||
      document.querySelector("#actions-inner #top-level-buttons-computed");
    if (watchTarget && watchTarget.getBoundingClientRect().width > 0) {
      return watchTarget;
    }

    const activeReel =
      document.querySelector("ytd-reel-video-renderer[is-active] ytd-reel-player-overlay-renderer #actions") ||
      Array.from(document.querySelectorAll("ytd-reel-player-overlay-renderer #actions")).find((el) => {
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && r.top >= 0 && r.bottom <= window.innerHeight + 40;
      });
    return activeReel || null;
  }

  function findPlaylistButtonTarget() {
    if (!location.pathname.startsWith("/playlist")) return null;
    const candidates = [
      "ytd-playlist-header-renderer .metadata-action-bar",
      "ytd-playlist-header-renderer yt-flexible-actions-view-model",
      "ytd-playlist-header-renderer #top-level-buttons-computed",
      "ytd-playlist-header-renderer .play-menu"
    ];
    for (const sel of candidates) {
      const el = document.querySelector(sel);
      if (el && el.getBoundingClientRect().width > 0) return el;
    }
    return null;
  }

  function ensurePlaylistButton() {
    const listId = getCurrentListId();
    const onPlaylistPage = location.pathname.startsWith("/playlist") && !!listId;
    const oldPl = document.getElementById(PL_BTN_ID);
    if (!onPlaylistPage) {
      if (oldPl) oldPl.remove();
      return;
    }
    injectStyles();
    const plTarget = findPlaylistButtonTarget();
    if (!plTarget) return;
    if (oldPl && plTarget.contains(oldPl) && oldPl.getBoundingClientRect().width > 0) {
      return;
    }
    if (oldPl) oldPl.remove();

    const plBtn = document.createElement("button");
    plBtn.id = PL_BTN_ID;
    plBtn.type = "button";
    plBtn.title = trPage("yt_pl_btn_title");
    plBtn.innerHTML = `
      <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <path d="M8 2.25v7.5m0 0L4.75 6.5M8 9.75l3.25-3.25M3 13.25h10" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>
      </svg>
      <span>${trPage("yt_pl_btn_label")}</span>
    `;
    plBtn.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      openPlaylistModal(getCurrentListId());
    });
    plTarget.appendChild(plBtn);
  }

  function ensureButton() {
    ensurePlaylistButton();
    if (!getCurrentVideoId()) {
      const old = document.getElementById(BTN_ID);
      if (old) old.remove();
      closeQualityPopup();
      return;
    }

    injectStyles();
    const target = findActiveTarget();
    const existing = document.getElementById(BTN_ID);
    if (existing) {
      if (target && target.contains(existing) && existing.getBoundingClientRect().width > 0) {
        return;
      }
      existing.remove();
    }

    if (!target || target.getBoundingClientRect().width === 0) return;

    const btn = document.createElement("button");
    btn.id = BTN_ID;
    btn.type = "button";
    btn.title = trPage("yt_btn_title");
    btn.innerHTML = `
      <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <path d="M8 2.25v7.5m0 0L4.75 6.5M8 9.75l3.25-3.25M3 13.25h10" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>
      </svg>
      <span>WarpDL</span>
    `;
    btn.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      if (document.getElementById(POPUP_ID)) {
        closeQualityPopup();
      } else {
        openQualityPopup(btn);
      }
    });

    target.appendChild(btn);
  }

  let scheduled = false;
  function scheduleEnsure() {
    if (scheduled) return;
    scheduled = true;
    requestAnimationFrame(() => {
      scheduled = false;
      ensureButton();
    });
  }

  window.addEventListener("yt-navigate-finish", () => {
    closeQualityPopup();
    setTimeout(ensureButton, 150);
    setTimeout(ensureButton, 600);
  });

  const observer = new MutationObserver((mutations) => {
    const existing = document.getElementById(BTN_ID);
    const existingPl = document.getElementById(PL_BTN_ID);
    if (
      (existing && document.body && document.body.contains(existing) && getCurrentVideoId()) ||
      (existingPl && document.body && document.body.contains(existingPl) && location.pathname.startsWith("/playlist"))
    ) {
      return;
    }
    for (const m of mutations) {
      for (const n of m.addedNodes) {
        if (n.nodeType === Node.ELEMENT_NODE) {
          scheduleEnsure();
          return;
        }
      }
    }
  });

  if (typeof chrome !== "undefined" && chrome.runtime && chrome.runtime.onMessage) {
    chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
      if (!msg || !msg.type) return;
      if (msg.type === "warpdl_open_yt_playlist") {
        const lid = msg.listId || getCurrentListId();
        if (lid) openPlaylistModal(lid);
        sendResponse({ ok: !!lid });
      }
    });
  }

  if (document.body) {
    observer.observe(document.body, { childList: true, subtree: true });
    ensureButton();
  } else {
    document.addEventListener("DOMContentLoaded", () => {
      observer.observe(document.body, { childList: true, subtree: true });
      ensureButton();
    });
  }
})();
