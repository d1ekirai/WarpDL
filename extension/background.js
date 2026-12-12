if (typeof importScripts === "function" && !globalThis.WarpDLShared) {
  importScripts("shared.js");
}
const ext = globalThis.chrome || globalThis.browser;
const {
  fmtBytes: fmtBytesShared,
  normalizeLang,
  detectDefaultLang,
  t: trExt,
  sanitizeFilename: sanitizeScFilename,
  normalizeSfUrl,
  normalizeScUrl,
  normalizeScSetUrl,
  extractTtVideoId,
  normalizeTtUrl,
  extractTtItemsFromHtml,
  extractIgShortcode,
  normalizeIgUrl,
  extractXTweetId,
  normalizeXUrl
} = globalThis.WarpDLShared;

const BRIDGE_BASE = "http://127.0.0.1:48921";
const MENU_ID = "warpdl_download_link";
const ALARM_NAME = "warpdl_status_alarm";
const MEDIA_STORAGE_KEY = "warpdlTabMedia";

const DEFAULT_SETTINGS = {
  enabled: true,
  notifyOnComplete: true,
  minSizeMb: 5,
  destDir: "",
  lang: "",
  notifiedIds: [],
  notifPaths: {},
  pendingQueue: []
};

let pollTimer = null;
let activeDownloadBadge = "";

async function syncExtensionBadge() {
  if (!ext.action || !ext.action.setBadgeText) return;
  try {
    if (activeDownloadBadge) {
      await ext.action.setBadgeText({ text: activeDownloadBadge }).catch(() => {});
      await ext.action.setBadgeBackgroundColor({ color: "#FFFFFF" }).catch(() => {});
      if (typeof ext.action.setBadgeTextColor === "function") {
        await ext.action.setBadgeTextColor({ color: "#000000" }).catch(() => {});
      }
      return;
    }
    await ext.action.setBadgeText({ text: "" }).catch(() => {});
  } catch (_) {}
}

async function getSettings() {
  const res = await chrome.storage.local.get(DEFAULT_SETTINGS);
  return {
    enabled: res.enabled !== false,
    notifyOnComplete: res.notifyOnComplete !== false,
    minSizeMb: typeof res.minSizeMb === "number" ? res.minSizeMb : 5,
    destDir: typeof res.destDir === "string" ? res.destDir : "",
    lang: normalizeLang(res.lang) || detectDefaultLang(),
    notifiedIds: Array.isArray(res.notifiedIds) ? res.notifiedIds : [],
    notifPaths: res.notifPaths && typeof res.notifPaths === "object" ? res.notifPaths : {},
    pendingQueue: Array.isArray(res.pendingQueue) ? res.pendingQueue : []
  };
}

function updateContextMenuLang(lang) {
  const title = trExt(lang, "ctx_menu");
  try {
    chrome.contextMenus.update(MENU_ID, { title }, () => {
      if (chrome.runtime && chrome.runtime.lastError) {
        setupContextMenu(lang);
      }
    });
  } catch (_) {}
}

function setupContextMenu(langOverride = null) {
  const lang = normalizeLang(langOverride) || detectDefaultLang();
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: MENU_ID,
      title: trExt(lang, "ctx_menu"),
      contexts: ["link", "video", "audio", "image"]
    });
  });
}

function setupAlarm() {
  chrome.alarms.create(ALARM_NAME, { periodInMinutes: 1 });
}

chrome.runtime.onInstalled.addListener(async () => {
  const cur = await chrome.storage.local.get(null);
  if (typeof cur.enabled === "undefined") {
    await chrome.storage.local.set({
      enabled: true,
      notifyOnComplete: true,
      minSizeMb: 5
    });
  }
  setupContextMenu();
  setupAlarm();
  pollStatusLoop();
});

chrome.runtime.onStartup.addListener(() => {
  setupContextMenu();
  setupAlarm();
  pollStatusLoop();
});

chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === ALARM_NAME) {
    pollStatusLoop();
  }
});

function fmtBytes(bytes) {
  return fmtBytesShared(bytes, "");
}

async function isBridgeAlive() {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 350);
  try {
    const resp = await fetch(`${BRIDGE_BASE}/ping`, { signal: ctrl.signal });
    return resp.ok;
  } catch (_) {
    return false;
  } finally {
    clearTimeout(timer);
  }
}

async function flushPendingQueue() {
  const settings = await getSettings();
  if (!settings.pendingQueue.length) return;
  const now = Date.now();
  const valid = settings.pendingQueue.filter((it) => it && it.url && now - (it.at || 0) < 120000);
  if (valid.length === 0) {
    await chrome.storage.local.set({ pendingQueue: [] });
    return;
  }
  const remaining = [];
  for (let i = 0; i < valid.length; i++) {
    const item = valid[i];
    try {
      const resp = await fetch(`${BRIDGE_BASE}/add`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(item.payload)
      });
      if (!resp.ok) remaining.push(item);
    } catch (_) {
      remaining.push(...valid.slice(i));
      break;
    }
  }
  await chrome.storage.local.set({ pendingQueue: remaining });
}

async function enqueueOfflinePayload(payload) {
  const settings = await getSettings();
  const q = settings.pendingQueue.filter((it) => it && Date.now() - (it.at || 0) < 120000);
  q.push({ url: payload.url, payload, at: Date.now() });
  await chrome.storage.local.set({ pendingQueue: q.slice(-10) });
}

function triggerProtocolWake() {
  chrome.tabs.create({ url: "warpdl://wake", active: false }, (tab) => {
    if (tab && typeof tab.id === "number") {
      setTimeout(() => {
        chrome.tabs.remove(tab.id).catch(() => {});
      }, 1500);
    }
  });
}

async function pollStatusOnce() {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 700);
  try {
    const resp = await fetch(`${BRIDGE_BASE}/status`, { signal: ctrl.signal });
    if (!resp.ok) return false;
    const data = await resp.json();
    await flushPendingQueue();

    if (data.active_count > 0) {
      let badgeTxt = String(data.active_count);
      if (data.active_count === 1 && Array.isArray(data.items)) {
        const activeItem = data.items.find(
          (it) => it && (it.state === "Downloading" || it.state === "Probing")
        );
        if (activeItem && activeItem.total_size > 0) {
          const pct = Math.min(
            99,
            Math.max(0, Math.floor((activeItem.downloaded_bytes * 100) / activeItem.total_size))
          );
          badgeTxt = `${pct}%`;
        }
      }
      activeDownloadBadge = badgeTxt;
    } else {
      activeDownloadBadge = "";
    }
    await syncExtensionBadge();

    const settings = await getSettings();
    const srvLang = normalizeLang(data.lang);
    const activeLang = srvLang || settings.lang;
    if (srvLang && srvLang !== settings.lang) {
      await chrome.storage.local.set({ lang: srvLang });
      updateContextMenuLang(srvLang);
    }
    let notified = settings.notifiedIds;
    let notifPaths = settings.notifPaths;
    let changed = false;

    if (Array.isArray(data.items) && settings.notifyOnComplete) {
      for (const item of data.items) {
        if (item.state === "Completed" && item.output_path) {
          const notifyKey = `${item.id}|${item.output_path}`;
          if (!notified.includes(notifyKey)) {
            notified.push(notifyKey);
            if (notified.length > 50) notified = notified.slice(-50);
            changed = true;

            const notifId = `warpdl_done_${item.id}_${Date.now()}`;
            notifPaths[notifId] = item.output_path;
            const keys = Object.keys(notifPaths);
            if (keys.length > 25) {
              delete notifPaths[keys[0]];
            }

            const sizeText = fmtBytesShared(item.total_size || item.downloaded_bytes, "", activeLang);
            const notifOpts = {
              type: "basic",
              iconUrl: "icon.png",
              title: trExt(activeLang, "notif_done_title"),
              message: sizeText ? `${item.filename} (${sizeText})` : item.filename,
              priority: 2
            };
            try {
              ext.notifications.create(
                notifId,
                {
                  ...notifOpts,
                  buttons: [
                    { title: trExt(activeLang, "notif_open_folder") },
                    { title: trExt(activeLang, "notif_open_file") }
                  ]
                },
                () => {
                  if (ext.runtime && ext.runtime.lastError) {
                    ext.notifications.create(notifId, notifOpts);
                  }
                }
              );
            } catch (_) {
              ext.notifications.create(notifId, notifOpts);
            }
          }
        }
      }
    }

    if (data.dest_dir && data.dest_dir !== settings.destDir) {
      await chrome.storage.local.set({ destDir: data.dest_dir });
    }

    if (changed) {
      await chrome.storage.local.set({ notifiedIds: notified, notifPaths });
    }

    return data.active_count > 0;
  } catch (_) {
    activeDownloadBadge = "";
    await syncExtensionBadge();
    return false;
  } finally {
    clearTimeout(timer);
  }
}

function pollStatusLoop() {
  if (pollTimer) clearTimeout(pollTimer);
  pollStatusOnce().then((hasActive) => {
    pollTimer = setTimeout(pollStatusLoop, hasActive ? 1200 : 5000);
  });
}

chrome.notifications.onClicked.addListener(async (notifId) => {
  const s = await getSettings();
  const path = s.notifPaths[notifId];
  if (path) {
    await fetch(`${BRIDGE_BASE}/open`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path, action: "folder" })
    }).catch(() => {});
  }
  chrome.notifications.clear(notifId);
});

chrome.notifications.onButtonClicked.addListener(async (notifId, btnIdx) => {
  const s = await getSettings();
  const path = s.notifPaths[notifId];
  if (path) {
    const action = btnIdx === 1 ? "file" : "folder";
    await fetch(`${BRIDGE_BASE}/open`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path, action })
    }).catch(() => {});
  }
  chrome.notifications.clear(notifId);
});

async function getCookieHeader(url) {
  try {
    const cookies = await chrome.cookies.getAll({ url });
    if (!cookies || cookies.length === 0) return null;
    return cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch (_) {
    return null;
  }
}

async function sendToWarpDL({
  url,
  audioUrl,
  filename,
  referer,
  userAgent,
  subfolder,
  trimStart,
  trimEnd,
  metaTitle,
  metaArtist,
  metaAlbum,
  coverUrl,
  timeoutMs = 1500,
  wakeOnOffline = false
}) {
  const cookie = await getCookieHeader(url);
  const settings = await getSettings();
  const payload = {
    url,
    audio_url: audioUrl || null,
    filename: filename || null,
    referer: referer || null,
    cookie,
    user_agent: userAgent !== undefined ? userAgent : navigator.userAgent || null,
    dest_dir: settings.destDir || null,
    subfolder: subfolder || null,
    trim_start: typeof trimStart === "number" && Number.isFinite(trimStart) ? trimStart : null,
    trim_end: typeof trimEnd === "number" && Number.isFinite(trimEnd) ? trimEnd : null,
    meta_title: metaTitle || null,
    meta_artist: metaArtist || null,
    meta_album: metaAlbum || null,
    cover_url: coverUrl || null
  };
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeoutMs);
  try {
    const resp = await fetch(`${BRIDGE_BASE}/add`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      signal: ctrl.signal,
      body: JSON.stringify(payload)
    });
    pollStatusLoop();
    if (resp.ok) {
      setTimeout(pollStatusLoop, 300);
    }
    return { ok: resp.ok, offline: false, queuedWake: false };
  } catch (_) {
    if (wakeOnOffline) {
      await enqueueOfflinePayload(payload);
      triggerProtocolWake();
      if (pollTimer) clearTimeout(pollTimer);
      pollTimer = setTimeout(pollStatusLoop, 600);
      return { ok: true, offline: true, queuedWake: true };
    }
    return { ok: false, offline: true, queuedWake: false };
  } finally {
    clearTimeout(timer);
  }
}

function shouldSkipUrl(url) {
  if (!url) return true;
  if (!(url.startsWith("http://") || url.startsWith("https://"))) return true;
  const low = url.toLowerCase();
  if (
    low.startsWith(`${BRIDGE_BASE}/`) ||
    low.startsWith("http://localhost:48921/") ||
    low.startsWith("http://[::1]:48921/")
  ) {
    return true;
  }
  const clean = low.split("#")[0].split("?")[0];
  if (clean.endsWith(".torrent")) return true;
  return false;
}

function extractFilenameFromPath(filepath) {
  if (!filepath) return null;
  const parts = filepath.replace(/\\/g, "/").split("/");
  const last = parts[parts.length - 1];
  return last || null;
}

function extractSfSampleFromHtml(html, sampleUrl) {
  if (!html) return null;
  const slug = sampleUrl.split("/samples/")[1] || "sample";
  const decodeHtml = (s) =>
    s
      .replace(/&quot;/g, '"')
      .replace(/&amp;/g, "&")
      .replace(/&#39;/g, "'")
      .replace(/&lt;/g, "<")
      .replace(/&gt;/g, ">");

  const propMatches = [...html.matchAll(/data-react-props="([^"]+)"/gi)];
  for (const m of propMatches) {
    try {
      const parsed = JSON.parse(decodeHtml(m[1]));
      const list = [];
      if (Array.isArray(parsed.samples)) list.push(...parsed.samples);
      if (parsed.sample) list.push(parsed.sample);
      const match =
        list.find((s) => s && String(s.slug || "").toLowerCase() === slug.toLowerCase()) ||
        list[0];
      if (match) {
        const audio =
          match.sample_wav_url ||
          match.wav_url ||
          match.sample_mp3_url ||
          match.mp3_url ||
          match.preview_url ||
          match.audio_url;
        if (audio && typeof audio === "string") {
          const abs = new URL(audio, sampleUrl).href;
          const extM = abs.split("?")[0].match(/\.(mp3|wav|ogg|m4a|flac)$/i);
          const ext = extM ? extM[1].toLowerCase() : "mp3";
          let name = sanitizeScFilename(match.sample_original_filename || match.name || match.title || slug);
          if (!/\.(mp3|wav|ogg|m4a|flac)$/i.test(name)) name = `${name}.${ext}`;
          return { url: abs, filename: name };
        }
      }
    } catch (_) {}
  }

  const audioMatch = html.match(/https?:\/\/[^"'\s<>\\]+\.(?:mp3|wav|ogg|m4a)(?:\?[^"'\s<>\\]*)?/i);
  if (audioMatch) {
    const abs = audioMatch[0].replace(/\\u0026/g, "&");
    const extM = abs.split("?")[0].match(/\.(mp3|wav|ogg|m4a)$/i);
    const ext = extM ? extM[1].toLowerCase() : "mp3";
    return { url: abs, filename: `${sanitizeScFilename(slug) || "sample"}.${ext}` };
  }
  return null;
}

async function resolveAndDownloadSampleFocus({ sampleUrl, tabId, trimStart = null, trimEnd = null }) {
  let sample = null;

  const tryTab = async (id) => {
    try {
      const res = await chrome.tabs.sendMessage(id, { type: "warpdl_resolve_sf_url", url: sampleUrl });
      return res && res.sample && res.sample.url ? res.sample : null;
    } catch (_) {
      return null;
    }
  };

  if (typeof tabId === "number" && tabId >= 0) {
    sample = await tryTab(tabId);
  }
  if (!sample) {
    const sfTabs = await chrome.tabs.query({ url: "https://samplefocus.com/*" }).catch(() => []);
    for (const t of sfTabs) {
      sample = await tryTab(t.id);
      if (sample) break;
    }
  }
  if (!sample) {
    try {
      const resp = await fetch(sampleUrl, { credentials: "include" });
      if (resp.ok) {
        const html = await resp.text();
        sample = extractSfSampleFromHtml(html, sampleUrl);
      } else {
        return { ok: false, error: `http_${resp.status}` };
      }
    } catch (e) {
      return { ok: false, error: "open_samplefocus_tab" };
    }
  }

  if (!sample || !sample.url) {
    return { ok: false, error: "no_audio_found" };
  }

  const sendRes = await sendToWarpDL({
    url: sample.url,
    filename: sample.filename,
    referer: sampleUrl,
    trimStart,
    trimEnd,
    wakeOnOffline: true
  });
  return {
    ok: !!sendRes.ok,
    queuedWake: !!sendRes.queuedWake,
    filename: sample.filename,
    error: sendRes.ok ? null : (sendRes.offline ? "offline" : "bridge_error")
  };
}

async function queueTikTokItemToWarpDL(item, referer = "https://www.tiktok.com/", trimStart = null, trimEnd = null) {
  if (item && item.isSlideshow && Array.isArray(item.images) && item.images.length > 0) {
    let okCount = 0;
    let anyQueuedWake = false;
    let lastErr = null;
    for (const img of item.images) {
      if (!img || !img.url) continue;
      const r = await sendToWarpDL({
        url: img.url,
        filename: img.filename || null,
        referer,
        timeoutMs: 600,
        wakeOnOffline: true
      });
      if (r.ok) okCount += 1;
      else lastErr = r.offline ? "offline" : "bridge_error";
      if (r.queuedWake) anyQueuedWake = true;
    }
    if (item.audioUrl) {
      const ttCover = item.coverUrl || (item.images && item.images[0] && item.images[0].url) || null;
      const ar = await sendToWarpDL({
        url: item.audioUrl,
        filename: item.audioFilename || item.filename || null,
        referer,
        trimStart,
        trimEnd,
        metaTitle: item.metaTitle || item.desc || null,
        metaArtist: item.metaArtist || (item.author ? `@${item.author}` : null),
        coverUrl: ttCover,
        timeoutMs: 600,
        wakeOnOffline: true
      });
      if (ar.ok) okCount += 1;
      if (ar.queuedWake) anyQueuedWake = true;
    }
    const { lang } = await getSettings();
    return {
      ok: okCount > 0,
      count: okCount,
      imageCount: item.images.length,
      hasAudio: Boolean(item.audioUrl),
      queuedWake: anyQueuedWake,
      filename: item.audioUrl
        ? trExt(lang, "tt_photos_track", { n: item.images.length })
        : trExt(lang, "tt_photos_only", { n: item.images.length }),
      error: okCount > 0 ? null : (lastErr || "bridge_error")
    };
  }

  const sendRes = await sendToWarpDL({
    url: item.url,
    filename: item.filename,
    referer,
    trimStart,
    trimEnd,
    metaTitle: item.metaTitle || item.desc || null,
    metaArtist: item.metaArtist || (item.author ? `@${item.author}` : null),
    coverUrl: item.coverUrl || null,
    wakeOnOffline: true
  });
  return {
    ok: !!sendRes.ok,
    queuedWake: !!sendRes.queuedWake,
    filename: item.filename,
    error: sendRes.ok ? null : (sendRes.offline ? "offline" : "bridge_error")
  };
}

async function resolveAndDownloadTikTok({ videoUrl, tabId = -1, trimStart = null, trimEnd = null }) {
  let item = null;

  const tryTab = async (id) => {
    try {
      const res = await ext.tabs.sendMessage(id, { type: "warpdl_resolve_tt_url", url: videoUrl });
      return res && res.item && res.item.url ? res.item : null;
    } catch (_) {
      return null;
    }
  };

  if (typeof tabId === "number" && tabId >= 0) {
    item = await tryTab(tabId);
  }
  if (!item) {
    const ttTabs = await ext.tabs.query({ url: "https://www.tiktok.com/*" }).catch(() => []);
    for (const t of ttTabs) {
      item = await tryTab(t.id);
      if (item) break;
    }
  }
  if (!item) {
    try {
      const resp = await fetch(videoUrl, { credentials: "include" });
      if (resp.ok) {
        const html = await resp.text();
        const resolvedId = extractTtVideoId(resp.url) || extractTtVideoId(videoUrl);
        const map = extractTtItemsFromHtml(html);
        if (resolvedId && map.has(resolvedId)) item = map.get(resolvedId);
        else if (map.size > 0) item = map.values().next().value;
      } else {
        return { ok: false, error: `http_${resp.status}` };
      }
    } catch (_) {
      return { ok: false, error: "open_tiktok_tab" };
    }
  }

async function queueBatchItemsToWarpDL(items, referer, trimStart = null, trimEnd = null) {
  let okCount = 0;
  let anyQueuedWake = false;
  let lastErr = null;
  for (const entry of items) {
    if (!entry || !entry.url) continue;
    const isVideo = entry.kind === "video" || /\.(mp4|mov|webm|mkv)(\?|$)/i.test(entry.filename || entry.url);
    const r = await sendToWarpDL({
      url: entry.url,
      filename: entry.filename || null,
      referer,
      trimStart: isVideo ? trimStart : null,
      trimEnd: isVideo ? trimEnd : null,
      timeoutMs: 600,
      wakeOnOffline: true
    });
    if (r.ok) okCount += 1;
    else lastErr = r.offline ? "offline" : "bridge_error";
    if (r.queuedWake) anyQueuedWake = true;
  }
  const { lang } = await getSettings();
  return {
    ok: okCount > 0,
    count: okCount,
    queuedWake: anyQueuedWake,
    filename: items.length > 1
      ? trExt(lang, "media_count", { n: items.length })
      : ((items[0] && items[0].filename) || "media"),
    error: okCount > 0 ? null : (lastErr || "bridge_error")
  };
}

async function fetchXSyndicationItem(tweetId) {
  if (!tweetId || !/^\d{6,24}$/.test(String(tweetId))) return null;
  try {
    const token = ((Number(tweetId) / 1e15) * Math.PI).toString(36).replace(/(0+|\.)/g, "");
    const u = `https://cdn.syndication.twimg.com/tweet-result?id=${encodeURIComponent(tweetId)}&lang=en&token=${encodeURIComponent(token || "x")}`;
    const resp = await fetch(u, { credentials: "omit" });
    if (!resp.ok) return null;
    const data = await resp.json().catch(() => null);
    if (!data || !Array.isArray(data.mediaDetails) || data.mediaDetails.length === 0) return null;
    const author = sanitizeScFilename((data.user && data.user.screen_name) || "").replace(/^@+/, "");
    const shortDesc = sanitizeScFilename(String(data.text || "").replace(/https:\/\/t\.co\/\S+/g, "")).slice(0, 56).trim();
    const prefix = author ? `x_@${author}` : "x";
    const baseName = sanitizeScFilename(shortDesc ? `${prefix} - ${shortDesc} [${tweetId}]` : `${prefix} - ${tweetId}`) || `x_${tweetId}`;
    const items = [];
    for (let i = 0; i < data.mediaDetails.length; i += 1) {
      const m = data.mediaDetails[i];
      if (!m || typeof m !== "object") continue;
      const suffix = data.mediaDetails.length > 1 ? `_${String(i + 1).padStart(2, "0")}` : "";
      if ((m.type === "video" || m.type === "animated_gif") && m.video_info && Array.isArray(m.video_info.variants)) {
        const mp4s = m.video_info.variants
          .filter((v) => v && typeof v.url === "string" && v.url.startsWith("http") && String(v.content_type || "").includes("mp4"))
          .slice()
          .sort((a, b) => (Number(b.bitrate) || 0) - (Number(a.bitrate) || 0));
        if (mp4s[0]) {
          items.push({ kind: "video", url: mp4s[0].url, filename: `${baseName}${suffix}.mp4` });
        }
      } else if (m.type === "photo" && typeof m.media_url_https === "string") {
        let orig = m.media_url_https;
        let ext = "jpg";
        try {
          const pu = new URL(orig);
          if (pu.pathname.toLowerCase().endsWith(".png")) ext = "png";
          else if (pu.pathname.toLowerCase().endsWith(".webp")) ext = "webp";
          if (!pu.searchParams.has("format")) pu.searchParams.set("format", ext);
          pu.searchParams.set("name", "orig");
          orig = pu.toString();
        } catch (_) {}
        items.push({ kind: "image", url: orig, filename: `${baseName}${suffix}.${ext}` });
      }
    }
    if (items.length === 0) return null;
    return {
      id: String(tweetId),
      author,
      isCarousel: items.length > 1,
      items,
      kind: items[0].kind,
      url: items[0].url,
      filename: items[0].filename
    };
  } catch (_) {
    return null;
  }
}

async function resolveAndDownloadSiteMedia({ url, tabId = -1, queryPattern, resolveMsgType, defaultReferer, trimStart = null, trimEnd = null, syndicationTweetId = null }) {
  let item = null;
  const tryTab = async (id) => {
    try {
      const res = await ext.tabs.sendMessage(id, { type: resolveMsgType, url });
      return res && res.item && res.item.url ? res.item : null;
    } catch (_) {
      return null;
    }
  };
  if (typeof tabId === "number" && tabId >= 0) {
    item = await tryTab(tabId);
  }
  if (!item && queryPattern) {
    const tabs = await ext.tabs.query({ url: queryPattern }).catch(() => []);
    for (const t of tabs) {
      item = await tryTab(t.id);
      if (item) break;
    }
  }
  if (!item && syndicationTweetId) {
    item = await fetchXSyndicationItem(syndicationTweetId);
  }
  if (!item || !item.url) {
    return { ok: false, error: "not_found" };
  }
  const items = Array.isArray(item.items) && item.items.length > 0
    ? item.items
    : [{ kind: item.kind, url: item.url, filename: item.filename }];
  return queueBatchItemsToWarpDL(items, url || defaultReferer, trimStart, trimEnd);
}

  if (!item || !item.url) {
    return { ok: false, error: "no_video_found" };
  }

  return queueTikTokItemToWarpDL(item, videoUrl || "https://www.tiktok.com/", trimStart, trimEnd);
}

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId !== MENU_ID) return;
  const url = info.linkUrl || info.srcUrl;
  if (!url || !(url.startsWith("http://") || url.startsWith("https://"))) return;

  const sfUrl = normalizeSfUrl(url);
  if (sfUrl) {
    await resolveAndDownloadSampleFocus({
      sampleUrl: sfUrl,
      tabId: tab && typeof tab.id === "number" ? tab.id : -1
    });
    return;
  }

  const scUrl = normalizeScUrl(url);
  if (scUrl) {
    await resolveAndDownloadSoundCloudTrack({ trackUrl: scUrl });
    return;
  }

  const ttUrl = normalizeTtUrl(url);
  if (ttUrl) {
    await resolveAndDownloadTikTok({
      videoUrl: ttUrl,
      tabId: tab && typeof tab.id === "number" ? tab.id : -1
    });
    return;
  }

  const igUrl = normalizeIgUrl(url);
  if (igUrl) {
    await resolveAndDownloadSiteMedia({
      url: igUrl,
      tabId: tab && typeof tab.id === "number" ? tab.id : -1,
      queryPattern: "https://www.instagram.com/*",
      resolveMsgType: "warpdl_resolve_ig_url",
      defaultReferer: "https://www.instagram.com/"
    });
    return;
  }

  const xUrl = normalizeXUrl(url);
  if (xUrl) {
    await resolveAndDownloadSiteMedia({
      url: xUrl,
      tabId: tab && typeof tab.id === "number" ? tab.id : -1,
      queryPattern: ["https://x.com/*", "https://twitter.com/*"],
      resolveMsgType: "warpdl_resolve_x_url",
      defaultReferer: "https://x.com/",
      syndicationTweetId: extractXTweetId(xUrl)
    });
    return;
  }

  await sendToWarpDL({
    url,
    filename: null,
    referer: info.pageUrl || (tab && tab.url) || null,
    wakeOnOffline: true
  });
});

async function handleBrowserDownload(item, safeSuggest) {
  try {
    if (item.byExtensionId && item.byExtensionId === ext.runtime.id) {
      if (safeSuggest) safeSuggest();
      return;
    }

    const settings = await getSettings();
    if (!settings.enabled) {
      if (safeSuggest) safeSuggest();
      return;
    }

    const targetUrl = item.finalUrl || item.url;
    if (shouldSkipUrl(targetUrl)) {
      if (safeSuggest) safeSuggest();
      return;
    }

    const minBytes = settings.minSizeMb * 1024 * 1024;
    if (minBytes > 0 && item.fileSize > 0 && item.fileSize < minBytes) {
      if (safeSuggest) safeSuggest();
      return;
    }

    const alive = await isBridgeAlive();
    if (!alive) {
      if (safeSuggest) safeSuggest();
      return;
    }

    try {
      await ext.downloads.cancel(item.id);
      await ext.downloads.erase({ id: item.id });
    } catch (_) {}

    if (safeSuggest) safeSuggest();
    let referer = item.referrer || null;
    if (!referer && typeof item.tabId === "number" && item.tabId >= 0) {
      const srcTab = await ext.tabs.get(item.tabId).catch(() => null);
      if (srcTab && srcTab.url && (srcTab.url.startsWith("http://") || srcTab.url.startsWith("https://"))) {
        referer = srcTab.url;
      }
    }

    const rawFilename = extractFilenameFromPath(item.filename);
    const cleanFilename =
      rawFilename && !/^(download(\.bin)?)$/i.test(rawFilename.trim()) ? rawFilename : null;

    await sendToWarpDL({
      url: targetUrl,
      filename: cleanFilename,
      referer
    }).catch(() => {});
  } catch (_) {
    if (safeSuggest) safeSuggest();
  }
}

if (ext.downloads && ext.downloads.onDeterminingFilename) {
  ext.downloads.onDeterminingFilename.addListener((item, suggest) => {
    let suggested = false;
    const safeSuggest = () => {
      if (!suggested) {
        suggested = true;
        try {
          suggest();
        } catch (_) {}
      }
    };
    handleBrowserDownload(item, safeSuggest);
    return true;
  });
} else if (ext.downloads && ext.downloads.onCreated) {
  ext.downloads.onCreated.addListener((item) => {
    handleBrowserDownload(item, null);
  });
}

let tabMediaCache = null;
let tabMediaInitPromise = null;
let tabMediaSaveTimer = null;

async function loadTabMediaMap() {
  if (tabMediaCache) return tabMediaCache;
  if (!tabMediaInitPromise) {
    tabMediaInitPromise = (async () => {
      try {
        if (ext.storage && ext.storage.session) {
          const res = await ext.storage.session.get({ [MEDIA_STORAGE_KEY]: {} });
          tabMediaCache = res[MEDIA_STORAGE_KEY] && typeof res[MEDIA_STORAGE_KEY] === "object"
            ? res[MEDIA_STORAGE_KEY]
            : {};
        } else {
          tabMediaCache = {};
        }
      } catch (_) {
        tabMediaCache = {};
      }
      return tabMediaCache;
    })();
  }
  return tabMediaInitPromise;
}

function saveTabMediaMap(map) {
  tabMediaCache = map;
  const keys = Object.keys(map);
  if (keys.length > 32) {
    for (const oldKey of keys.slice(0, keys.length - 32)) {
      delete map[oldKey];
    }
  }
  if (tabMediaSaveTimer) return;
  tabMediaSaveTimer = setTimeout(() => {
    tabMediaSaveTimer = null;
    if (tabMediaCache && ext.storage && ext.storage.session) {
      ext.storage.session.set({ [MEDIA_STORAGE_KEY]: tabMediaCache }).catch(() => {});
    }
  }, 250);
}

function getHeaderValue(headers, name) {
  if (!Array.isArray(headers)) return "";
  const lower = name.toLowerCase();
  for (const h of headers) {
    if (h && typeof h.name === "string" && h.name.toLowerCase() === lower) {
      return h.value || "";
    }
  }
  return "";
}

function isSpecializedSiteHost(urlStr) {
  if (!urlStr || typeof urlStr !== "string") return false;
  try {
    const h = new URL(urlStr).hostname.toLowerCase();
    return (
      h === "youtube.com" || h.endsWith(".youtube.com") ||
      h === "tiktok.com" || h.endsWith(".tiktok.com") ||
      h === "soundcloud.com" || h.endsWith(".soundcloud.com") ||
      h === "samplefocus.com" || h.endsWith(".samplefocus.com") ||
      h === "instagram.com" || h.endsWith(".instagram.com") ||
      h === "x.com" || h.endsWith(".x.com") ||
      h === "twitter.com" || h.endsWith(".twitter.com")
    );
  } catch (_) {
    return false;
  }
}

const manifestEnrichSeen = new Set();
const subManifestUrls = new Set();

function collectHlsSubUrls(masterUrl, text) {
  const subs = [];
  if (!text || !text.includes("#EXT-X-STREAM-INF:")) return subs;
  const lines = text.split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i].trim();
    if (!line) continue;
    if (line.startsWith("#EXT-X-MEDIA:")) {
      const m = line.match(/URI="([^"]+)"/i);
      if (m && m[1]) {
        try {
          subs.push(new URL(m[1], masterUrl).toString());
        } catch (_) {}
      }
    } else if (line.startsWith("#EXT-X-STREAM-INF:")) {
      for (let j = i + 1; j < lines.length; j += 1) {
        const next = lines[j].trim();
        if (!next || next.startsWith("#")) continue;
        try {
          subs.push(new URL(next, masterUrl).toString());
        } catch (_) {}
        break;
      }
    }
  }
  return subs;
}

function parseManifestResLabel(kind, text) {
  if (!text || typeof text !== "string") return "";
  let best = 0;
  if (kind === "hls") {
    const re = /RESOLUTION\s*=\s*(\d+)\s*x\s*(\d+)/gi;
    let m;
    while ((m = re.exec(text)) !== null) {
      const dim = Math.min(Number(m[1]) || 0, Number(m[2]) || 0);
      if (dim > best) best = dim;
    }
  } else if (kind === "dash") {
    const re = /<(?:[a-z0-9]+:)?Representation\b[^>]*>/gi;
    let m;
    while ((m = re.exec(text)) !== null) {
      const tag = m[0];
      const hm = tag.match(/\bheight\s*=\s*["'](\d+)["']/i);
      const wm = tag.match(/\bwidth\s*=\s*["'](\d+)["']/i);
      const h = hm ? Number(hm[1]) : 0;
      const w = wm ? Number(wm[1]) : 0;
      const dim = h && w ? Math.min(w, h) : (h || w);
      if (dim > best) best = dim;
    }
  }
  return best > 0 ? `${best}p` : "";
}

function updateTabBadge(_tabId, _count) {
  syncExtensionBadge();
}

async function enrichManifestMetadata(tabId, itemUrl, kind) {
  if (manifestEnrichSeen.has(itemUrl)) return;
  manifestEnrichSeen.add(itemUrl);
  if (manifestEnrichSeen.size > 200) manifestEnrichSeen.clear();
  try {
    const resp = await fetch(itemUrl, { credentials: "include" });
    if (!resp.ok) return;
    const text = (await resp.text()).slice(0, 262144);
    const resLabel = parseManifestResLabel(kind, text);
    const subUrls = kind === "hls" ? collectHlsSubUrls(itemUrl, text) : [];
    for (const su of subUrls) {
      subManifestUrls.add(su);
    }
    if (subManifestUrls.size > 500) subManifestUrls.clear();

    const map = await loadTabMediaMap();
    const key = String(tabId);
    let list = Array.isArray(map[key]) ? map[key] : [];
    let dirty = false;

    if (subUrls.length > 0) {
      const subSet = new Set(subUrls);
      const filtered = list.filter((it) => !subSet.has(it.url));
      if (filtered.length !== list.length) {
        list = filtered;
        dirty = true;
      }
    }

    const target = list.find((it) => it.url === itemUrl);
    if (target) {
      if (resLabel && !target.resLabel) {
        target.resLabel = resLabel;
        dirty = true;
      }
      if (subUrls.length > 0 && !target.isMaster) {
        target.isMaster = true;
        dirty = true;
      }
    }

    if (dirty) {
      list.sort((a, b) => (b.isMaster ? 1 : 0) - (a.isMaster ? 1 : 0) || (b.at || 0) - (a.at || 0));
      map[key] = list;
      await saveTabMediaMap(map);
    }
  } catch (_) {}
}

function classifySniffedResource(url, contentType, contentLength, contentRange, initiator = "") {
  if (!url || !(url.startsWith("http://") || url.startsWith("https://"))) return null;
  if (subManifestUrls.has(url)) return null;
  const lowUrl = url.toLowerCase();
  if (lowUrl.startsWith("http://127.0.0.1:") || lowUrl.includes("googlevideo.com/videoplayback")) {
    return null;
  }
  if (isSpecializedSiteHost(initiator) || isSpecializedSiteHost(url)) {
    return null;
  }

  if (contentRange) {
    const m = contentRange.match(/bytes\s+(\d+)-/i);
    if (m && Number(m[1]) > 0) return null;
  }

  const cleanPath = url.split("#")[0].split("?")[0].toLowerCase();
  if (/(?:_|-)audio(?:_\d+)?\.m3u8$/i.test(cleanPath) || cleanPath.endsWith("/audio.m3u8")) {
    return null;
  }
  if (
    cleanPath.endsWith(".ts") ||
    cleanPath.endsWith(".m4s") ||
    cleanPath.endsWith(".cmfv") ||
    cleanPath.endsWith(".cmfa") ||
    cleanPath.endsWith(".vtt") ||
    cleanPath.endsWith(".srt") ||
    cleanPath.endsWith(".js") ||
    cleanPath.endsWith(".css")
  ) {
    return null;
  }

  const ct = (contentType || "").split(";")[0].trim().toLowerCase();
  const isHls =
    cleanPath.endsWith(".m3u8") ||
    ct.includes("mpegurl");
  const isDash =
    !isHls &&
    (cleanPath.endsWith(".mpd") || ct.includes("dash+xml"));

  let ext = null;
  let kind = "media";
  if (isHls) {
    ext = "m3u8";
    kind = "hls";
  } else if (isDash) {
    ext = "mpd";
    kind = "dash";
  } else if (cleanPath.endsWith(".mp4") || ct === "video/mp4") {
    ext = "mp4";
    kind = "video";
  } else if (cleanPath.endsWith(".webm") || ct === "video/webm") {
    ext = "webm";
    kind = "video";
  } else if (cleanPath.endsWith(".mkv") || ct === "video/x-matroska") {
    ext = "mkv";
    kind = "video";
  } else if (cleanPath.endsWith(".mov") || ct === "video/quicktime") {
    ext = "mov";
    kind = "video";
  } else if (cleanPath.endsWith(".mp3") || ct === "audio/mpeg") {
    ext = "mp3";
    kind = "audio";
  } else if (cleanPath.endsWith(".m4a") || ct === "audio/mp4" || ct === "audio/x-m4a") {
    ext = "m4a";
    kind = "audio";
  } else if (cleanPath.endsWith(".ogg") || cleanPath.endsWith(".opus") || ct === "audio/ogg") {
    ext = cleanPath.endsWith(".opus") ? "opus" : "ogg";
    kind = "audio";
  } else if (cleanPath.endsWith(".flac") || ct === "audio/flac") {
    ext = "flac";
    kind = "audio";
  } else if (cleanPath.endsWith(".wav") || ct === "audio/wav" || ct === "audio/x-wav") {
    ext = "wav";
    kind = "audio";
  } else if (ct.startsWith("video/")) {
    ext = ct.slice(6).replace(/[^a-z0-9]/g, "") || "mp4";
    kind = "video";
  } else if (ct.startsWith("audio/")) {
    ext = ct.slice(6).replace(/[^a-z0-9]/g, "") || "mp3";
    kind = "audio";
  } else {
    return null;
  }

  let size = (isHls || isDash) ? 0 : (contentLength || 0);
  if (!isHls && !isDash && contentRange) {
    const rm = contentRange.match(/\/(\d+)$/);
    if (rm) size = Number(rm[1]) || size;
  }

  const minBytes = 150 * 1024;
  if (!isHls && !isDash && size > 0 && size < minBytes) {
    return null;
  }

  const rawSeg = cleanPath.split("/").pop() || "";
  let urlName = rawSeg;
  try {
    urlName = decodeURIComponent(rawSeg);
  } catch (_) {}
  return {
    url,
    ext,
    kind,
    size,
    urlName
  };
}

chrome.webRequest.onHeadersReceived.addListener(
  (details) => {
    if (typeof details.tabId !== "number" || details.tabId < 0) return;
    if (details.statusCode < 200 || details.statusCode >= 300) return;

    const ct = getHeaderValue(details.responseHeaders, "content-type");
    const cl = Number(getHeaderValue(details.responseHeaders, "content-length") || "0") || 0;
    const cr = getHeaderValue(details.responseHeaders, "content-range");
    const reqReferer = details.documentUrl || details.initiator || "";
    const info = classifySniffedResource(
      details.url,
      ct,
      cl,
      cr,
      reqReferer
    );
    if (!info) return;

    (async () => {
      try {
        const tab = await ext.tabs.get(details.tabId).catch(() => null);
        if (tab && tab.url && isSpecializedSiteHost(tab.url)) return;
      } catch (_) {}

      const map = await loadTabMediaMap();
      const key = String(details.tabId);
      const list = Array.isArray(map[key]) ? map[key] : [];
      const existing = list.find((it) => it.url === info.url);
      if (existing) {
        let dirty = false;
        if (info.size > (existing.size || 0)) {
          existing.size = info.size;
          dirty = true;
        }
        if (!existing.referer && reqReferer) {
          existing.referer = reqReferer;
          dirty = true;
        }
        if (dirty) await saveTabMediaMap(map);
        return;
      }
      list.unshift({
        url: info.url,
        ext: info.ext,
        kind: info.kind,
        size: info.size,
        urlName: info.urlName,
        referer: reqReferer,
        resLabel: "",
        at: Date.now()
      });
      map[key] = list.slice(0, 16);
      await saveTabMediaMap(map);
      updateTabBadge(details.tabId, map[key].length);
      if (info.kind === "hls" || info.kind === "dash") {
        enrichManifestMetadata(details.tabId, info.url, info.kind);
      }
    })();
  },
  { urls: ["http://*/*", "https://*/*"], types: ["media", "xmlhttprequest", "other", "object"] },
  ["responseHeaders"]
);

const tabOriginPathMap = new Map();

chrome.tabs.onRemoved.addListener(async (tabId) => {
  tabOriginPathMap.delete(tabId);
  updateTabBadge(tabId, 0);
  const map = await loadTabMediaMap();
  const key = String(tabId);
  if (key in map) {
    delete map[key];
    await saveTabMediaMap(map);
  }
});

chrome.tabs.onUpdated.addListener(async (tabId, changeInfo) => {
  if (!changeInfo.url) return;
  let nextOrigin = "";
  let nextPath = "";
  try {
    const u = new URL(changeInfo.url);
    nextOrigin = u.origin;
    nextPath = u.pathname;
  } catch (_) {}

  const prev = tabOriginPathMap.get(tabId);
  tabOriginPathMap.set(tabId, { origin: nextOrigin, pathname: nextPath });
  if (prev && prev.origin === nextOrigin && prev.pathname === nextPath) {
    return;
  }

  const map = await loadTabMediaMap();
  const key = String(tabId);
  const list = Array.isArray(map[key]) ? map[key] : null;
  if (list) {
    if (prev && prev.origin === nextOrigin) {
      // Keep streams captured within the last 3s across SPA pushState transitions
      const now = Date.now();
      const recent = list.filter((it) => now - (it.at || 0) < 3000);
      if (recent.length > 0) {
        map[key] = recent;
      } else {
        delete map[key];
      }
    } else {
      delete map[key];
    }
    await saveTabMediaMap(map);
  }
  syncExtensionBadge();
});

if (ext.tabs && ext.tabs.onActivated) {
  ext.tabs.onActivated.addListener(() => {
    syncExtensionBadge();
  });
}

if (ext.windows && ext.windows.onFocusChanged) {
  ext.windows.onFocusChanged.addListener(() => {
    syncExtensionBadge();
  });
}

pollStatusLoop();

async function extractScClientIdFromScripts(scriptUrls, forceRefresh) {
  if (!forceRefresh) {
    const cached = await chrome.storage.local.get({ scClientId: "" });
    if (cached.scClientId) return cached.scClientId;
  }

  const urls = Array.isArray(scriptUrls)
    ? scriptUrls.filter(
        (u) =>
          typeof u === "string" &&
          (u.startsWith("https://a-v2.sndcdn.com/") ||
            u.startsWith("https://sndcdn.com/") ||
            u.startsWith("https://soundcloud.com/"))
      )
    : [];

  for (const src of urls.slice(-10).reverse()) {
    try {
      const resp = await fetchWithTimeout(src, undefined, 6000);
      if (!resp.ok) continue;
      const text = await resp.text();
      const m =
        text.match(/client_id\s*:\s*["']([a-zA-Z0-9]{32})["']/) ||
        text.match(/["']client_id=([a-zA-Z0-9]{32})["']/);
      if (m && m[1]) {
        await chrome.storage.local.set({ scClientId: m[1] });
        return m[1];
      }
    } catch (_) {}
  }

  try {
    const pageResp = await fetchWithTimeout("https://soundcloud.com/discover", undefined, 6000);
    if (pageResp.ok) {
      const html = await pageResp.text();
      const matches = [...html.matchAll(/https:\/\/a-v2\.sndcdn\.com\/assets\/[^"'\s]+\.js/g)].map((m) => m[0]);
      for (const src of matches.slice(-6).reverse()) {
        try {
          const resp = await fetchWithTimeout(src, undefined, 6000);
          if (!resp.ok) continue;
          const text = await resp.text();
          const m =
            text.match(/client_id\s*:\s*["']([a-zA-Z0-9]{32})["']/) ||
            text.match(/["']client_id=([a-zA-Z0-9]{32})["']/);
          if (m && m[1]) {
            await chrome.storage.local.set({ scClientId: m[1] });
            return m[1];
          }
        } catch (_) {}
      }
    }
  } catch (_) {}

  return null;
}

function rankScTranscodings(transcodings) {
  if (!Array.isArray(transcodings) || transcodings.length === 0) {
    return { items: [], encryptedOnly: false };
  }
  const nonEncrypted = transcodings.filter((t) => {
    const proto = String((t && t.format && t.format.protocol) || "").toLowerCase();
    return !proto.includes("encrypted") && t && t.url;
  });
  if (nonEncrypted.length === 0) {
    return { items: [], encryptedOnly: true };
  }

  const score = (t) => {
    const proto = String((t.format && t.format.protocol) || "").toLowerCase();
    const mime = String((t.format && t.format.mime_type) || "").toLowerCase();
    const preset = String(t.preset || "").toLowerCase();

    if (mime.includes("mpegurl") || preset.includes("abr")) return -100;

    let s = 0;
    if (proto === "progressive") s += 1000;
    else if (proto === "hls") s += 500;

    if (mime.startsWith("audio/mpeg")) s += 300;
    else if (mime.includes("mp4") || mime.includes("aac")) s += 200;
    else if (mime.includes("ogg") || mime.includes("opus")) s += 100;

    if (preset.includes("320")) s += 50;
    else if (preset.includes("256")) s += 40;
    else if (preset.includes("160")) s += 30;
    else if (preset.includes("128")) s += 20;
    else if (preset.includes("96")) s += 10;
    return s;
  };

  return {
    items: [...nonEncrypted].sort((a, b) => score(b) - score(a)),
    encryptedOnly: false
  };
}

function extFromScTranscoding(t) {
  const mime = String((t && t.format && t.format.mime_type) || "").toLowerCase();
  if (mime.includes("mp4") || mime.includes("aac")) return "m4a";
  if (mime.includes("ogg") || mime.includes("opus")) return "ogg";
  return "mp3";
}

async function fetchWithTimeout(url, opts, timeoutMs = 10000) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeoutMs);
  try {
    const nextOpts = opts ? { ...opts, signal: ctrl.signal } : { signal: ctrl.signal };
    return await fetch(url, nextOpts);
  } finally {
    clearTimeout(timer);
  }
}

async function fetchScApiJson(buildUrl, cidHint, authHint) {
  let cid = cidHint || (await extractScClientIdFromScripts([], false));
  if (!cid) {
    return { ok: false, error: "no_client_id" };
  }
  let fetchOpts = authHint ? { headers: { Authorization: authHint } } : undefined;
  let url = buildUrl(cid);
  let resp = await fetchWithTimeout(url, fetchOpts, 10000).catch(() => null);
  if ((!resp || resp.status === 401 || resp.status === 403) && fetchOpts) {
    const plain = await fetchWithTimeout(url, undefined, 10000).catch(() => null);
    if (plain && plain.ok) {
      fetchOpts = undefined;
      resp = plain;
    }
  }
  if (!resp || resp.status === 401 || resp.status === 403) {
    cid = await extractScClientIdFromScripts([], true);
    if (!cid) return { ok: false, error: "unauthorized" };
    url = buildUrl(cid);
    resp = await fetchWithTimeout(url, fetchOpts, 10000).catch(() => null);
    if ((!resp || !resp.ok) && fetchOpts) {
      const plain = await fetchWithTimeout(url, undefined, 10000).catch(() => null);
      if (plain && plain.ok) {
        fetchOpts = undefined;
        resp = plain;
      }
    }
  }
  if (!resp) {
    return { ok: false, error: "network_error" };
  }
  if (!resp.ok) {
    return { ok: false, error: `resolve_http_${resp.status}` };
  }
  const data = await resp.json().catch(() => null);
  if (!data) return { ok: false, error: "invalid_json" };
  return { ok: true, cid, fetchOpts, data };
}

async function downloadSoundCloudTrackObj({
  track,
  cid,
  fetchOpts,
  referer,
  subfolder = null,
  metaAlbum = null,
  trimStart = null,
  trimEnd = null
}) {
  if (!track || track.kind !== "track") {
    return { ok: false, error: "not_a_track" };
  }
  if (track.policy === "BLOCK") {
    return { ok: false, error: "blocked_region" };
  }

  const ranked = rankScTranscodings(track.media && track.media.transcodings);
  if (ranked.encryptedOnly) {
    return { ok: false, error: "encrypted_stream" };
  }
  if (ranked.items.length === 0) {
    return { ok: false, error: "no_stream" };
  }

  let chosenTranscoding = null;
  let streamUrl = null;
  let lastStreamStatus = null;

  for (const cand of ranked.items) {
    const sep = cand.url.includes("?") ? "&" : "?";
    let streamApiUrl = `${cand.url}${sep}client_id=${encodeURIComponent(cid)}`;
    if (track.track_authorization) {
      streamApiUrl += `&track_authorization=${encodeURIComponent(track.track_authorization)}`;
    }

    try {
      const streamResp = await fetch(streamApiUrl, fetchOpts).catch(() => fetch(streamApiUrl));
      if (!streamResp.ok) {
        lastStreamStatus = streamResp.status;
        continue;
      }
      const streamJson = await streamResp.json();
      if (streamJson && streamJson.url) {
        chosenTranscoding = cand;
        streamUrl = streamJson.url;
        break;
      }
    } catch (_) {}
  }

  if (!streamUrl || !chosenTranscoding) {
    return { ok: false, error: lastStreamStatus ? `stream_http_${lastStreamStatus}` : "empty_stream_url" };
  }

  const rawArtist =
    (track.publisher_metadata && track.publisher_metadata.artist) ||
    (track.user && track.user.username) ||
    "";
  const rawTitle = track.title || "SoundCloud Track";
  let baseName = rawTitle;
  if (rawArtist && !rawTitle.toLowerCase().startsWith(rawArtist.toLowerCase() + " -")) {
    baseName = `${rawArtist} - ${rawTitle}`;
  }
  const cleanBase = sanitizeScFilename(baseName) || "soundcloud-track";
  const filename = `${cleanBase}.${extFromScTranscoding(chosenTranscoding)}`;

  const coverUrl = (
    track.artwork_url ||
    (track.user && track.user.avatar_url) ||
    ""
  ).replace(/-large\b/i, "-t500x500") || null;

  const sendRes = await sendToWarpDL({
    url: streamUrl,
    filename,
    referer: referer || track.permalink_url || "https://soundcloud.com/",
    subfolder,
    trimStart,
    trimEnd,
    metaTitle: rawTitle || null,
    metaArtist: rawArtist || null,
    metaAlbum: metaAlbum || (track.publisher_metadata && track.publisher_metadata.album_title) || subfolder || null,
    coverUrl,
    wakeOnOffline: true
  });
  return {
    ok: !!sendRes.ok,
    queuedWake: !!sendRes.queuedWake,
    filename,
    error: sendRes.ok ? null : (sendRes.offline ? "offline" : "bridge_error")
  };
}

async function resolveSoundCloudSet({ setUrl, cidHint, authHint }) {
  const apiRes = await fetchScApiJson(
    (id) => `https://api-v2.soundcloud.com/resolve?url=${encodeURIComponent(setUrl)}&client_id=${encodeURIComponent(id)}`,
    cidHint,
    authHint
  );
  if (!apiRes.ok) return apiRes;

  const { cid, fetchOpts, data } = apiRes;
  if (!data || data.kind !== "playlist" || !Array.isArray(data.tracks)) {
    return { ok: false, error: "not_a_playlist" };
  }

  const hydratedMap = new Map();
  const missingIds = [];
  for (const t of data.tracks) {
    if (!t || !t.id) continue;
    if (t.title && t.media && Array.isArray(t.media.transcodings)) {
      hydratedMap.set(t.id, t);
    } else {
      missingIds.push(t.id);
    }
  }

  const batchPromises = [];
  for (let i = 0; i < missingIds.length; i += 50) {
    const batch = missingIds.slice(i, i + 50);
    const batchUrl = `https://api-v2.soundcloud.com/tracks?ids=${batch.join(",")}&client_id=${encodeURIComponent(cid)}`;
    batchPromises.push((async () => {
      try {
        let r = await fetchWithTimeout(batchUrl, fetchOpts, 10000).catch(() => null);
        if ((!r || !r.ok) && fetchOpts) {
          r = await fetchWithTimeout(batchUrl, undefined, 10000).catch(() => null);
        }
        if (r && r.ok) {
          const arr = await r.json().catch(() => null);
          if (Array.isArray(arr)) {
            for (const tr of arr) {
              if (tr && tr.id) hydratedMap.set(tr.id, tr);
            }
          }
        }
      } catch (_) {}
    })());
  }
  await Promise.all(batchPromises);

  const { lang } = await getSettings();
  const tracks = [];
  for (const raw of data.tracks) {
    const tr = (raw && raw.id && hydratedMap.get(raw.id)) || raw;
    if (!tr || !tr.id) continue;
    const artist = (tr.user && tr.user.username) || "";
    const durSec = tr.duration ? Math.round(tr.duration / 1000) : 0;
    const m = Math.floor(durSec / 60);
    const s = durSec % 60;
    const durText = durSec > 0 ? `${m}:${String(s).padStart(2, "0")}` : "";
    const isBlocked = tr.policy === "BLOCK";
    const ranked = tr.media && Array.isArray(tr.media.transcodings)
      ? rankScTranscodings(tr.media.transcodings)
      : null;
    const isUnplayable = Boolean(isBlocked || (ranked && ranked.items.length === 0));
    const metaText = isBlocked
      ? trExt(lang, "sc_region_short")
      : (ranked && ranked.encryptedOnly ? "DRM" : durText);
    tracks.push({
      id: String(tr.id),
      title: artist && tr.title ? `${artist} - ${tr.title}` : (tr.title || `Track ${tr.id}`),
      meta: metaText,
      disabled: isUnplayable,
      permalinkUrl: tr.permalink_url || null
    });
  }

  return {
    ok: tracks.length > 0,
    id: data.id,
    title: data.title || "SoundCloud Playlist",
    tracks,
    rawMap: hydratedMap,
    cid,
    fetchOpts
  };
}

async function resolveAndDownloadSoundCloudTrack({
  trackUrl,
  cidHint,
  authHint,
  subfolder = null,
  metaAlbum = null,
  trimStart = null,
  trimEnd = null
}) {
  const apiRes = await fetchScApiJson(
    (id) => `https://api-v2.soundcloud.com/resolve?url=${encodeURIComponent(trackUrl)}&client_id=${encodeURIComponent(id)}`,
    cidHint,
    authHint
  );
  if (!apiRes.ok) return apiRes;

  const { cid, fetchOpts, data } = apiRes;
  if (data && data.kind === "playlist") {
    const setRes = await resolveSoundCloudSet({ setUrl: trackUrl, cidHint: cid, authHint });
    if (!setRes.ok) return setRes;
    let queued = 0;
    for (const item of setRes.tracks) {
      const fullObj = setRes.rawMap.get(Number(item.id));
      if (fullObj && fullObj.media) {
        const dr = await downloadSoundCloudTrackObj({
          track: fullObj,
          cid: setRes.cid,
          fetchOpts: setRes.fetchOpts,
          referer: trackUrl,
          subfolder: setRes.title,
          metaAlbum: metaAlbum || setRes.title
        });
        if (dr.ok) queued += 1;
      } else if (item.permalinkUrl) {
        const dr = await resolveAndDownloadSoundCloudTrack({
          trackUrl: item.permalinkUrl,
          cidHint: setRes.cid,
          authHint,
          subfolder: setRes.title,
          metaAlbum: metaAlbum || setRes.title
        });
        if (dr.ok) queued += 1;
      }
    }
    const { lang } = await getSettings();
    return {
      ok: queued > 0,
      count: queued,
      filename: trExt(lang, "sc_pl_tracks_summary", { title: setRes.title, n: queued }),
      error: queued > 0 ? null : "no_tracks_queued"
    };
  }

  return downloadSoundCloudTrackObj({
    track: data,
    cid,
    fetchOpts,
    referer: trackUrl,
    subfolder,
    metaAlbum,
    trimStart,
    trimEnd
  });
}

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (!msg || !msg.type) return;

  if (msg.type === "warpdl_refresh_poll") {
    pollStatusLoop();
    return;
  }

  if (msg.type === "warpdl_wake_app") {
    triggerProtocolWake();
    if (pollTimer) clearTimeout(pollTimer);
    pollTimer = setTimeout(pollStatusLoop, 600);
    return;
  }

  if (msg.type === "warpdl_fetch_sc_cid") {
    (async () => {
      try {
        const cid = await extractScClientIdFromScripts(msg.scriptUrls, !!msg.refresh);
        sendResponse({ cid: cid || null });
      } catch (_) {
        sendResponse({ cid: null });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_sf_sample" && msg.sampleUrl) {
    (async () => {
      try {
        const tabs = await chrome.tabs.query({ active: true, currentWindow: true }).catch(() => []);
        const tabId = tabs && tabs[0] && typeof tabs[0].id === "number" ? tabs[0].id : -1;
        const result = await resolveAndDownloadSampleFocus({
          sampleUrl: normalizeSfUrl(msg.sampleUrl) || msg.sampleUrl,
          tabId,
          trimStart: msg.trimStart ?? null,
          trimEnd: msg.trimEnd ?? null
        });
        sendResponse(result);
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_tt" && msg.videoUrl) {
    (async () => {
      try {
        const tabs = await ext.tabs.query({ active: true, currentWindow: true }).catch(() => []);
        const tabId = tabs && tabs[0] && typeof tabs[0].id === "number" ? tabs[0].id : -1;
        const result = await resolveAndDownloadTikTok({
          videoUrl: normalizeTtUrl(msg.videoUrl) || msg.videoUrl,
          tabId,
          trimStart: msg.trimStart ?? null,
          trimEnd: msg.trimEnd ?? null
        });
        sendResponse(result);
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_ig" && msg.postUrl) {
    (async () => {
      try {
        const tabs = await ext.tabs.query({ active: true, currentWindow: true }).catch(() => []);
        const tabId = tabs && tabs[0] && typeof tabs[0].id === "number" ? tabs[0].id : -1;
        const result = await resolveAndDownloadSiteMedia({
          url: normalizeIgUrl(msg.postUrl) || msg.postUrl,
          tabId,
          queryPattern: "https://www.instagram.com/*",
          resolveMsgType: "warpdl_resolve_ig_url",
          defaultReferer: "https://www.instagram.com/",
          trimStart: msg.trimStart ?? null,
          trimEnd: msg.trimEnd ?? null
        });
        sendResponse(result);
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_x" && msg.tweetUrl) {
    (async () => {
      try {
        const tabs = await ext.tabs.query({ active: true, currentWindow: true }).catch(() => []);
        const tabId = tabs && tabs[0] && typeof tabs[0].id === "number" ? tabs[0].id : -1;
        const norm = normalizeXUrl(msg.tweetUrl) || msg.tweetUrl;
        const result = await resolveAndDownloadSiteMedia({
          url: norm,
          tabId,
          queryPattern: ["https://x.com/*", "https://twitter.com/*"],
          resolveMsgType: "warpdl_resolve_x_url",
          defaultReferer: "https://x.com/",
          trimStart: msg.trimStart ?? null,
          trimEnd: msg.trimEnd ?? null,
          syndicationTweetId: extractXTweetId(norm)
        });
        sendResponse(result);
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_resolve_x_syndication" && msg.tweetId) {
    (async () => {
      try {
        const item = await fetchXSyndicationItem(msg.tweetId);
        sendResponse({ item });
      } catch (_) {
        sendResponse({ item: null });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_batch" && Array.isArray(msg.items)) {
    (async () => {
      try {
        const res = await queueBatchItemsToWarpDL(
          msg.items,
          msg.referer || null,
          msg.trimStart ?? null,
          msg.trimEnd ?? null
        );
        sendResponse(res);
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_sc_track" && msg.trackUrl) {
    (async () => {
      try {
        const result = await resolveAndDownloadSoundCloudTrack({
          trackUrl: msg.trackUrl,
          cidHint: msg.cid || null,
          authHint: msg.auth || null,
          subfolder: msg.subfolder || null,
          metaAlbum: msg.metaAlbum || null,
          trimStart: msg.trimStart ?? null,
          trimEnd: msg.trimEnd ?? null
        });
        sendResponse(result);
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_get_sc_playlist" && msg.setUrl) {
    (async () => {
      try {
        const res = await resolveSoundCloudSet({
          setUrl: msg.setUrl,
          cidHint: msg.cid || null,
          authHint: msg.auth || null
        });
        if (!res.ok) {
          sendResponse({ ok: false, error: res.error || "set_error" });
          return;
        }
        sendResponse({
          ok: true,
          title: res.title,
          tracks: res.tracks
        });
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_yt" && msg.videoUrl) {
    (async () => {
      try {
        const res = await sendToWarpDL({
          url: msg.videoUrl,
          audioUrl: msg.audioUrl || null,
          filename: msg.filename || null,
          referer: msg.referer || null,
          userAgent: msg.userAgent || null,
          subfolder: msg.subfolder || null,
          trimStart: msg.trimStart ?? null,
          trimEnd: msg.trimEnd ?? null,
          metaTitle: msg.metaTitle || null,
          metaArtist: msg.metaArtist || null,
          metaAlbum: msg.metaAlbum || null,
          coverUrl: msg.coverUrl || null,
          timeoutMs: 600,
          wakeOnOffline: true
        });
        sendResponse({
          ok: !!res.ok,
          queuedWake: !!res.queuedWake,
          error: res.ok ? null : (res.offline ? "offline" : "bridge_error")
        });
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_get_tab_media") {
    const targetTabId = typeof msg.tabId === "number"
      ? msg.tabId
      : (sender && sender.tab && typeof sender.tab.id === "number" ? sender.tab.id : -1);
    (async () => {
      try {
        if (targetTabId < 0) {
          sendResponse({ items: [] });
          return;
        }
        const map = await loadTabMediaMap();
        const items = Array.isArray(map[String(targetTabId)]) ? map[String(targetTabId)] : [];
        sendResponse({ items });
      } catch (_) {
        sendResponse({ items: [] });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_tt_slideshow" && msg.item) {
    (async () => {
      try {
        const res = await queueTikTokItemToWarpDL(
          msg.item,
          msg.referer || "https://www.tiktok.com/",
          msg.trimStart ?? null,
          msg.trimEnd ?? null
        );
        sendResponse(res);
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_download_media" && msg.url) {
    (async () => {
      try {
        let resolvedReferer = msg.referer || "";
        if (!resolvedReferer && sender && sender.tab && typeof sender.tab.id === "number") {
          const map = await loadTabMediaMap();
          const list = Array.isArray(map[String(sender.tab.id)]) ? map[String(sender.tab.id)] : [];
          const hit = list.find((it) => it.url === msg.url);
          resolvedReferer = (hit && hit.referer) || sender.tab.url || "";
        }
        const res = await sendToWarpDL({
          url: msg.url,
          filename: msg.filename || null,
          referer: resolvedReferer || null,
          trimStart: msg.trimStart ?? null,
          trimEnd: msg.trimEnd ?? null,
          timeoutMs: 600,
          wakeOnOffline: true
        });
        sendResponse({
          ok: !!res.ok,
          queuedWake: !!res.queuedWake,
          error: res.ok ? null : (res.offline ? "offline" : "bridge_error")
        });
      } catch (e) {
        sendResponse({ ok: false, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_set_lang") {
    const lang = normalizeLang(msg.lang);
    if (lang) updateContextMenuLang(lang);
    sendResponse({ ok: true });
    return false;
  }

  if (msg.type === "warpdl_player_play" && typeof msg.id === "number") {
    (async () => {
      try {
        const stored = await chrome.storage.local.get({ playerVolume: 1, lang: "" });
        const activeLang = normalizeLang(stored.lang) || detectDefaultLang();
        const vol = typeof stored.playerVolume === "number" ? stored.playerVolume : 1;
        const ready = await ensureOffscreenPlayer();
        if (!ready) {
          sendResponse({ id: null, paused: true, volume: vol, error: trExt(activeLang, "player_unsupported") });
          return;
        }
        const st = await chrome.runtime.sendMessage({
          target: "offscreen",
          type: "offscreen_play",
          id: msg.id,
          title: msg.title || trExt(activeLang, "audio_default"),
          volume: vol,
          streamUrl: `${BRIDGE_BASE}/stream?id=${msg.id}`
        });
        sendResponse(st || { id: null, paused: true, volume: vol });
      } catch (e) {
        sendResponse({ id: null, paused: true, error: String(e && e.message ? e.message : e) });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_player_volume") {
    (async () => {
      const vol = Math.max(0, Math.min(1, Number(msg.volume)));
      if (Number.isFinite(vol)) {
        await chrome.storage.local.set({ playerVolume: vol });
      }
      try {
        if (!(await hasOffscreenPlayer())) {
          sendResponse({ id: null, paused: true, volume: Number.isFinite(vol) ? vol : 1 });
          return;
        }
        const st = await chrome.runtime.sendMessage({
          target: "offscreen",
          type: "offscreen_set_volume",
          volume: vol
        });
        sendResponse(st || { id: null, paused: true, volume: vol });
      } catch (_) {
        sendResponse({ id: null, paused: true, volume: vol });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_player_toggle") {
    (async () => {
      try {
        if (!(await hasOffscreenPlayer())) {
          sendResponse({ id: null, paused: true });
          return;
        }
        const st = await chrome.runtime.sendMessage({ target: "offscreen", type: "offscreen_toggle" });
        sendResponse(st || { id: null, paused: true });
      } catch (_) {
        sendResponse({ id: null, paused: true });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_player_seek") {
    (async () => {
      try {
        if (!(await hasOffscreenPlayer())) {
          sendResponse({ id: null, paused: true });
          return;
        }
        const st = await chrome.runtime.sendMessage({
          target: "offscreen",
          type: "offscreen_seek",
          time: Number(msg.time || 0)
        });
        sendResponse(st || { id: null, paused: true });
      } catch (_) {
        sendResponse({ id: null, paused: true });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_player_stop") {
    (async () => {
      try {
        if (!(await hasOffscreenPlayer())) {
          sendResponse({ id: null, paused: true });
          return;
        }
        const st = await chrome.runtime.sendMessage({ target: "offscreen", type: "offscreen_stop" });
        sendResponse(st || { id: null, paused: true });
      } catch (_) {
        sendResponse({ id: null, paused: true });
      }
    })();
    return true;
  }

  if (msg.type === "warpdl_player_state") {
    (async () => {
      const stored = await chrome.storage.local.get({ playerVolume: 1 }).catch(() => ({ playerVolume: 1 }));
      const vol = typeof stored.playerVolume === "number" ? stored.playerVolume : 1;
      try {
        if (!(await hasOffscreenPlayer())) {
          sendResponse({ id: null, paused: true, volume: vol });
          return;
        }
        const st = await chrome.runtime.sendMessage({ target: "offscreen", type: "offscreen_get_state" });
        sendResponse(st || { id: null, paused: true, volume: vol });
      } catch (_) {
        sendResponse({ id: null, paused: true, volume: vol });
      }
    })();
    return true;
  }
});

async function hasOffscreenPlayer() {
  if (chrome.runtime && typeof chrome.runtime.getContexts === "function") {
    const contexts = await chrome.runtime.getContexts({
      contextTypes: ["OFFSCREEN_DOCUMENT"],
      documentUrls: [chrome.runtime.getURL("offscreen.html")]
    });
    return contexts.length > 0;
  }
  return false;
}

let creatingOffscreen = null;
async function ensureOffscreenPlayer() {
  if (!ext.offscreen || typeof ext.offscreen.createDocument !== "function") {
    return false;
  }
  if (await hasOffscreenPlayer()) return true;
  if (creatingOffscreen) {
    await creatingOffscreen;
    return true;
  }
  creatingOffscreen = ext.offscreen.createDocument({
    url: "offscreen.html",
    reasons: ["AUDIO_PLAYBACK"],
    justification: "Фоновое воспроизведение скачанной музыки WarpDL"
  });
  try {
    await creatingOffscreen;
    return true;
  } catch (_) {
    return false;
  } finally {
    creatingOffscreen = null;
  }
}
