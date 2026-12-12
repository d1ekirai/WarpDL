(() => {
  if (window.__warpdlYtHookInstalled) return;
  window.__warpdlYtHookInstalled = true;

  const VISIONOS_UA =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";

  const CLIENTS = [
    {
      ua: VISIONOS_UA,
      headers: {
        "X-Youtube-Client-Name": "101",
        "X-Youtube-Client-Version": "1.02"
      },
      needsPlaybackCtx: true,
      ctx: {
        clientName: "VISIONOS",
        clientVersion: "1.02",
        deviceMake: "Apple",
        deviceModel: "RealityDevice17,1",
        userAgent: VISIONOS_UA,
        osName: "visionOS",
        osVersion: "26.5.23O471",
        hl: "en",
        timeZone: "UTC",
        utcOffsetMinutes: 0
      }
    },
    {
      ua: "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
      ctx: {
        clientName: "ANDROID_VR",
        clientVersion: "1.60.19",
        deviceMake: "Oculus",
        deviceModel: "Quest 3",
        osName: "Android",
        osVersion: "12L"
      }
    },
    {
      ua: "com.google.android.youtube/20.10.38 (Linux; U; Android 11) gzip",
      ctx: {
        clientName: "ANDROID",
        clientVersion: "20.10.38",
        osName: "Android",
        osVersion: "11"
      }
    },
    {
      ua: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X)",
      ctx: {
        clientName: "IOS",
        clientVersion: "20.10.4",
        deviceModel: "iPhone16,2",
        osName: "iPhone",
        osVersion: "18.3.2.22D82"
      }
    }
  ];

  function getSignatureTimestamp() {
    try {
      if (window.ytcfg && typeof window.ytcfg.get === "function") {
        const sts = Number(window.ytcfg.get("STS"));
        if (sts > 0) return sts;
      }
    } catch (_) {}
    return 20793;
  }

  function getActiveAudioTrack() {
    try {
      const p = document.getElementById("movie_player");
      if (p && typeof p.getAudioTrack === "function") {
        const t = p.getAudioTrack();
        if (t) {
          const id = t.id || (t.languageInfo && t.languageInfo.id) || null;
          const name = t.name || t.displayName || (t.languageInfo && t.languageInfo.name) || null;
          if (id || name) return { id: id ? String(id) : null, name: name ? String(name) : null };
        }
      }
    } catch (_) {}
    return null;
  }

  function getPageHl() {
    try {
      if (window.ytcfg && typeof window.ytcfg.get === "function") {
        const hl = window.ytcfg.get("HL");
        if (hl) return String(hl);
      }
    } catch (_) {}
    return "en";
  }

  function getVisitorData() {
    try {
      if (window.ytcfg && typeof window.ytcfg.get === "function") {
        const v = window.ytcfg.get("VISITOR_DATA");
        if (v) return v;
      }
      if (
        window.ytInitialData &&
        window.ytInitialData.responseContext &&
        window.ytInitialData.responseContext.visitorData
      ) {
        return window.ytInitialData.responseContext.visitorData;
      }
    } catch (_) {}
    return null;
  }

  const VISITOR_CACHE_TTL_MS = 15 * 60 * 1000;
  let cachedCleanVisitor = { value: null, at: 0 };

  async function fetchWithTimeout(url, opts, timeoutMs) {
    const ctrl = typeof AbortController === "function" ? new AbortController() : null;
    const timer = ctrl ? setTimeout(() => ctrl.abort(), timeoutMs) : null;
    try {
      const nextOpts = ctrl ? { ...opts, signal: ctrl.signal } : opts;
      return await fetch(url, nextOpts);
    } finally {
      if (timer) clearTimeout(timer);
    }
  }

  async function fetchFreshVisitorData(entry) {
    try {
      const resp = await fetchWithTimeout(
        "/youtubei/v1/visitor_id?prettyPrint=false",
        {
          method: "POST",
          credentials: "omit",
          headers: { "Content-Type": "application/json", ...(entry.headers || {}) },
          body: JSON.stringify({ context: { client: { ...entry.ctx } } })
        },
        2500
      );
      if (!resp.ok) return null;
      const json = await resp.json().catch(() => null);
      const vd = json && json.responseContext && json.responseContext.visitorData;
      return vd ? String(vd) : null;
    } catch (_) {
      return null;
    }
  }

  function pickProbeFormat(sd) {
    if (!sd || typeof sd !== "object") return null;
    const adaptive = Array.isArray(sd.adaptiveFormats) ? sd.adaptiveFormats : [];
    const formats = Array.isArray(sd.formats) ? sd.formats : [];
    const all = [...adaptive, ...formats].filter((f) => f && typeof f.url === "string" && f.url);
    return (
      all.find((f) => String(f.mimeType || "").toLowerCase().startsWith("audio/mp4") && Number(f.contentLength) > 0) ||
      all.find((f) => String(f.mimeType || "").toLowerCase().startsWith("video/mp4") && Number(f.contentLength) > 0) ||
      all[0] ||
      null
    );
  }

  function urlHasBlockedExperiment(urlStr) {
    try {
      const fexp = new URL(urlStr).searchParams.get("fexp") || "";
      return fexp.split(",").includes("52227522");
    } catch (_) {
      return false;
    }
  }

  async function isStreamUrlRestricted(sd) {
    const fmt = pickProbeFormat(sd);
    if (!fmt || !fmt.url) return false;
    if (urlHasBlockedExperiment(fmt.url)) return true;

    const cl = Number(fmt.contentLength || 0);
    const useMidRange = Number.isFinite(cl) && cl > 4096;
    const mid = useMidRange ? Math.floor(cl / 2) : 0;
    try {
      const resp = await fetchWithTimeout(
        fmt.url,
        useMidRange
          ? { method: "GET", credentials: "omit", headers: { Range: `bytes=${mid}-${mid}` } }
          : { method: "HEAD", credentials: "omit" },
        2500
      );
      try {
        if (resp.body && typeof resp.body.cancel === "function") {
          resp.body.cancel().catch(() => {});
        }
      } catch (_) {}
      return resp.status === 403;
    } catch (_) {
      return false;
    }
  }

  async function requestPlayerOnce(videoId, entry, visitorData, sts, pageHl) {
    const clientCtx = visitorData ? { ...entry.ctx, visitorData } : { ...entry.ctx };
    if (entry.needsPlaybackCtx && pageHl) {
      clientCtx.hl = pageHl;
    }
    const headers = { "Content-Type": "application/json", ...(entry.headers || {}) };
    if (visitorData) headers["X-Goog-Visitor-Id"] = visitorData;
    const bodyObj = {
      videoId,
      context: { client: clientCtx },
      contentCheckOk: true,
      racyCheckOk: true
    };
    if (entry.needsPlaybackCtx) {
      bodyObj.playbackContext = {
        contentPlaybackContext: {
          html5Preference: "HTML5_PREF_WANTS",
          signatureTimestamp: sts
        }
      };
    }
    const resp = await fetchWithTimeout(
      "/youtubei/v1/player?prettyPrint=false",
      {
        method: "POST",
        credentials: "omit",
        headers,
        body: JSON.stringify(bodyObj)
      },
      6000
    );
    if (!resp.ok) {
      return { ok: false, error: `yt_http_${resp.status}` };
    }
    const data = await resp.json();
    const status = data && data.playabilityStatus && data.playabilityStatus.status;
    if (status !== "OK") {
      return {
        ok: false,
        error: (data && data.playabilityStatus && data.playabilityStatus.reason) || status || "unplayable"
      };
    }
    return { ok: true, data };
  }

  async function fetchPlayerForVideo(videoId) {
    let lastErr = "player_unavailable";
    let fallbackRes = null;
    const pageVisitorData = getVisitorData();
    const sts = getSignatureTimestamp();
    const pageHl = getPageHl();
    const activeAudioTrack = getActiveAudioTrack();

    for (const entry of CLIENTS) {
      if (entry.ctx.clientName === "VISIONOS") {
        const triedVds = new Set();
        const maxFreshAttempts = 4;
        for (let attempt = 0; attempt < maxFreshAttempts; attempt += 1) {
          try {
            let vd = null;
            if (
              attempt === 0 &&
              cachedCleanVisitor.value &&
              Date.now() - cachedCleanVisitor.at < VISITOR_CACHE_TTL_MS
            ) {
              vd = cachedCleanVisitor.value;
            } else {
              vd = await fetchFreshVisitorData(entry);
            }
            if (!vd || triedVds.has(vd)) {
              cachedCleanVisitor = { value: null, at: 0 };
              continue;
            }
            triedVds.add(vd);

            const res = await requestPlayerOnce(videoId, entry, vd, sts, pageHl);
            if (!res.ok) {
              lastErr = res.error;
              cachedCleanVisitor = { value: null, at: 0 };
              continue;
            }
            const sd = res.data && res.data.streamingData;
            if (!sd) continue;

            const payload = {
              ok: true,
              data: res.data,
              clientUa: entry.ua,
              clientName: entry.ctx.clientName,
              activeAudioTrack
            };
            const restricted = await isStreamUrlRestricted(sd);
            if (!restricted) {
              cachedCleanVisitor = { value: vd, at: Date.now() };
              return payload;
            }
            cachedCleanVisitor = { value: null, at: 0 };
            if (!fallbackRes) fallbackRes = payload;
          } catch (e) {
            lastErr = String(e && e.message ? e.message : e);
            cachedCleanVisitor = { value: null, at: 0 };
          }
        }
      }

      try {
        const res = await requestPlayerOnce(videoId, entry, pageVisitorData, sts, pageHl);
        if (!res.ok) {
          lastErr = res.error;
          continue;
        }
        const sd = res.data && res.data.streamingData;
        if (sd) {
          const payload = {
            ok: true,
            data: res.data,
            clientUa: entry.ua,
            clientName: entry.ctx.clientName,
            activeAudioTrack
          };
          const restricted = await isStreamUrlRestricted(sd);
          if (!restricted) {
            const hasProg = Array.isArray(sd.formats) && sd.formats.some((f) => f && f.url);
            if (
              entry.ctx.clientName === "VISIONOS" ||
              entry.ctx.clientName === "ANDROID_VR" ||
              hasProg ||
              sd.hlsManifestUrl
            ) {
              return payload;
            }
          }
          if (!fallbackRes) {
            fallbackRes = payload;
          }
        }
      } catch (e) {
        lastErr = String(e && e.message ? e.message : e);
      }
    }
    if (fallbackRes) return fallbackRes;
    return { ok: false, error: lastErr };
  }

  function readYtText(obj) {
    if (!obj) return "";
    if (typeof obj === "string") return obj.trim();
    if (typeof obj.simpleText === "string") return obj.simpleText.trim();
    if (Array.isArray(obj.runs)) {
      return obj.runs.map((r) => (r && r.text) || "").join("").trim();
    }
    return "";
  }

  function extractPlaylistData(root) {
    const videos = [];
    const seenIds = new Set();
    let continuation = null;
    let title = "";

    function walk(node, depth) {
      if (!node || typeof node !== "object" || depth > 18) return;
      if (Array.isArray(node)) {
        for (const el of node) walk(el, depth + 1);
        return;
      }
      if (!title && node.playlistHeaderRenderer && node.playlistHeaderRenderer.title) {
        title = readYtText(node.playlistHeaderRenderer.title);
      }
      if (!title && node.playlistMetadataRenderer && node.playlistMetadataRenderer.title) {
        title = readYtText(node.playlistMetadataRenderer.title);
      }
      if (!title && node.playlistPanelRenderer && node.playlistPanelRenderer.title) {
        title = readYtText(node.playlistPanelRenderer.title);
      }
      const pvr = node.playlistVideoRenderer || node.playlistPanelVideoRenderer;
      if (pvr && typeof pvr === "object" && pvr.videoId && !seenIds.has(pvr.videoId)) {
        seenIds.add(pvr.videoId);
        videos.push({
          videoId: String(pvr.videoId),
          title: readYtText(pvr.title) || `Video ${pvr.videoId}`,
          author: readYtText(pvr.shortBylineText || pvr.longBylineText),
          duration: readYtText(pvr.lengthText)
        });
      }
      if (
        !continuation &&
        node.continuationItemRenderer &&
        node.continuationItemRenderer.continuationEndpoint &&
        node.continuationItemRenderer.continuationEndpoint.continuationCommand &&
        node.continuationItemRenderer.continuationEndpoint.continuationCommand.token
      ) {
        continuation = String(
          node.continuationItemRenderer.continuationEndpoint.continuationCommand.token
        );
      }
      for (const k of Object.keys(node)) {
        const v = node[k];
        if (v && typeof v === "object") walk(v, depth + 1);
      }
    }

    walk(root, 0);
    return { title, videos, continuation };
  }

  function getInnertubeCfg() {
    let apiKey = "";
    let ctx = null;
    try {
      if (window.ytcfg && typeof window.ytcfg.get === "function") {
        apiKey = window.ytcfg.get("INNERTUBE_API_KEY") || "";
        ctx = window.ytcfg.get("INNERTUBE_CONTEXT") || null;
      }
    } catch (_) {}
    if (!ctx || !ctx.client) {
      ctx = {
        client: {
          clientName: "WEB",
          clientVersion: "2.20261201.00.00",
          hl: getPageHl()
        }
      };
    }
    return { apiKey, ctx };
  }

  function extractJsonVarFromHtml(html, varName) {
    if (!html || typeof html !== "string") return null;
    const markers = [`var ${varName} = `, `window["${varName}"] = `, `${varName} = `];
    for (const marker of markers) {
      const idx = html.indexOf(marker);
      if (idx === -1) continue;
      const start = html.indexOf("{", idx + marker.length);
      if (start === -1) continue;
      let depth = 0;
      let inStr = false;
      let esc = false;
      for (let i = start; i < html.length && i < start + 4_000_000; i += 1) {
        const ch = html[i];
        if (inStr) {
          if (esc) esc = false;
          else if (ch === "\\") esc = true;
          else if (ch === "\"") inStr = false;
          continue;
        }
        if (ch === "\"") {
          inStr = true;
        } else if (ch === "{") {
          depth += 1;
        } else if (ch === "}") {
          depth -= 1;
          if (depth === 0) {
            try {
              return JSON.parse(html.slice(start, i + 1));
            } catch (_) {
              return null;
            }
          }
        }
      }
    }
    return null;
  }

  function scrapeLiveDomPlaylist(cleanId) {
    const videos = [];
    const seen = new Set();
    let title = "";

    const panel = document.querySelector("ytd-playlist-panel-renderer");
    if (panel) {
      const tNode = panel.querySelector("h3.title, #header-description .title, .header .title");
      if (tNode && tNode.textContent) title = tNode.textContent.trim();
      const rows = panel.querySelectorAll("ytd-playlist-panel-video-renderer");
      for (const row of rows) {
        const a = row.querySelector("a#wc-endpoint, a[href*='v=']");
        if (!a) continue;
        try {
          const u = new URL(a.href || a.getAttribute("href"), location.origin);
          const vid = u.searchParams.get("v");
          if (!vid || seen.has(vid)) continue;
          if (cleanId && u.searchParams.get("list") && u.searchParams.get("list") !== cleanId) continue;
          seen.add(vid);
          const vTitle = (row.querySelector("#video-title") && row.querySelector("#video-title").textContent || "").trim();
          const author = (row.querySelector("#byline") && row.querySelector("#byline").textContent || "").trim();
          const dur = (row.querySelector("ytd-thumbnail-overlay-time-status-renderer, .badge-shape-wiz__text") &&
            row.querySelector("ytd-thumbnail-overlay-time-status-renderer, .badge-shape-wiz__text").textContent || "").trim();
          videos.push({
            videoId: vid,
            title: vTitle || `Video ${vid}`,
            author,
            duration: dur
          });
        } catch (_) {}
      }
    }

    if (videos.length === 0) {
      const hNode = document.querySelector("ytd-playlist-header-renderer h1, ytd-playlist-header-renderer .title");
      if (hNode && hNode.textContent) title = hNode.textContent.trim();
      const rows = document.querySelectorAll("ytd-playlist-video-renderer");
      for (const row of rows) {
        const a = row.querySelector("a#video-title");
        if (!a) continue;
        try {
          const u = new URL(a.href || a.getAttribute("href"), location.origin);
          const vid = u.searchParams.get("v");
          if (!vid || seen.has(vid)) continue;
          seen.add(vid);
          const vTitle = (a.textContent || "").trim();
          const author = (row.querySelector("#channel-name a, #byline-container") &&
            row.querySelector("#channel-name a, #byline-container").textContent || "").trim();
          const dur = (row.querySelector("ytd-thumbnail-overlay-time-status-renderer, .badge-shape-wiz__text") &&
            row.querySelector("ytd-thumbnail-overlay-time-status-renderer, .badge-shape-wiz__text").textContent || "").trim();
          videos.push({
            videoId: vid,
            title: vTitle || `Video ${vid}`,
            author,
            duration: dur
          });
        } catch (_) {}
      }
    }

    return { title, videos, continuation: null };
  }

  async function fetchPlaylistHtml(cleanId) {
    try {
      const resp = await fetch(`/playlist?list=${encodeURIComponent(cleanId)}`, {
        credentials: "include"
      });
      if (!resp.ok) return null;
      const html = await resp.text();
      return extractJsonVarFromHtml(html, "ytInitialData");
    } catch (_) {
      return null;
    }
  }

  async function fetchBrowsePlaylist(bodyObj, apiKey, clientName = "1", clientVersion = "2.20261201.00.00") {
    const qs = apiKey ? `?key=${encodeURIComponent(apiKey)}&prettyPrint=false` : "?prettyPrint=false";
    const headers = {
      "Content-Type": "application/json",
      "X-Youtube-Client-Name": String(clientName),
      "X-Youtube-Client-Version": String(clientVersion)
    };
    const vd = getVisitorData();
    if (vd) headers["X-Goog-Visitor-Id"] = vd;
    const resp = await fetch(`/youtubei/v1/browse${qs}`, {
      method: "POST",
      credentials: "omit",
      headers,
      body: JSON.stringify(bodyObj)
    });
    if (!resp.ok) throw new Error(`yt_browse_${resp.status}`);
    return resp.json();
  }

  async function fetchYouTubePlaylist(listId) {
    try {
      const cleanId = String(listId || "").replace(/^VL/, "").trim();
      if (!cleanId) return { ok: false, error: "empty_list_id" };
      const browseId = `VL${cleanId}`;
      const { apiKey, ctx } = getInnertubeCfg();
      const cName = (ctx && ctx.client && ctx.client.clientName) === "WEB" ? "1" : "1";
      const cVer = (ctx && ctx.client && ctx.client.clientVersion) || "2.20261201.00.00";

      let title = "";
      const allVideos = [];
      const seen = new Set();
      let continuation = null;

      const pushBatch = (batch) => {
        if (!batch) return;
        if (batch.title && !title) title = batch.title;
        for (const v of batch.videos || []) {
          if (!seen.has(v.videoId)) {
            seen.add(v.videoId);
            allVideos.push(v);
          }
        }
        continuation = batch.continuation || null;
      };

      const curParams = new URLSearchParams(location.search || "");
      if (location.pathname === "/playlist" && curParams.get("list") === cleanId && window.ytInitialData) {
        pushBatch(extractPlaylistData(window.ytInitialData));
      }

      if (allVideos.length === 0) {
        const htmlData = await fetchPlaylistHtml(cleanId);
        if (htmlData) {
          pushBatch(extractPlaylistData(htmlData));
        }
      }

      if (allVideos.length === 0) {
        try {
          const anonCtx = {
            client: {
              clientName: "WEB",
              clientVersion: cVer,
              hl: getPageHl(),
              visitorData: getVisitorData() || undefined
            }
          };
          const json = await fetchBrowsePlaylist({ context: anonCtx, browseId }, apiKey, cName, cVer);
          pushBatch(extractPlaylistData(json));
        } catch (_) {}
      }

      if (allVideos.length === 0) {
        pushBatch(scrapeLiveDomPlaylist(cleanId));
      }

      for (let page = 0; page < 2 && continuation && allVideos.length < 300; page += 1) {
        try {
          const anonCtx = {
            client: {
              clientName: "WEB",
              clientVersion: cVer,
              hl: getPageHl(),
              visitorData: getVisitorData() || undefined
            }
          };
          const nextJson = await fetchBrowsePlaylist({ context: anonCtx, continuation }, apiKey, cName, cVer);
          const prevCount = allVideos.length;
          pushBatch(extractPlaylistData(nextJson));
          if (allVideos.length === prevCount) break;
        } catch (_) {
          break;
        }
      }

      if (!title) {
        title = (document.title || "").replace(/\s*-\s*YouTube$/i, "").trim() || `Playlist_${cleanId}`;
      }
      return { ok: allVideos.length > 0, listId: cleanId, title, videos: allVideos };
    } catch (e) {
      const domFallback = scrapeLiveDomPlaylist(String(listId || "").replace(/^VL/, "").trim());
      if (domFallback.videos.length > 0) {
        return {
          ok: true,
          listId: String(listId || ""),
          title: domFallback.title || `Playlist_${listId}`,
          videos: domFallback.videos
        };
      }
      return { ok: false, error: String(e && e.message ? e.message : e) };
    }
  }

  window.addEventListener("warpdl-yt-req", async (ev) => {
    const detail = ev && ev.detail;
    if (!detail || !detail.videoId || !detail.reqId) return;
    const res = await fetchPlayerForVideo(detail.videoId);
    window.dispatchEvent(
      new CustomEvent("warpdl-yt-res", {
        detail: { reqId: detail.reqId, res }
      })
    );
  });

  window.addEventListener("warpdl-yt-playlist-req", async (ev) => {
    const detail = ev && ev.detail;
    if (!detail || !detail.listId || !detail.reqId) return;
    const res = await fetchYouTubePlaylist(detail.listId);
    window.dispatchEvent(
      new CustomEvent("warpdl-yt-playlist-res", {
        detail: { reqId: detail.reqId, res }
      })
    );
  });
})();
