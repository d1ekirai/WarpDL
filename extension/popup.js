const BRIDGE_BASE = "http://127.0.0.1:48921";
const AUDIO_EXT_RE = /\.(mp3|m4a|aac|ogg|opus|flac|wav)$/i;
const VIDEO_M4A_EXT_RE = /\.(mp4|m4v|mov)$/i;

const statusBadge = document.getElementById("statusBadge");
const statusLabel = document.getElementById("statusLabel");
const offlineCard = document.getElementById("offlineCard");
const downloadAppBtn = document.getElementById("downloadAppBtn");
const wakeAppBtn = document.getElementById("wakeAppBtn");
const settingsBtn = document.getElementById("settingsBtn");
const settingsDrawer = document.getElementById("settingsDrawer");
const destDirInput = document.getElementById("destDirInput");
const browseBtn = document.getElementById("browseBtn");
const openFolderBtn = document.getElementById("openFolderBtn");
const folderHint = document.getElementById("folderHint");
const enabledToggle = document.getElementById("enabledToggle");
const autoSortToggle = document.getElementById("autoSortToggle");
const notifyToggle = document.getElementById("notifyToggle");
const sizePills = document.getElementById("sizePills");
const langPills = document.getElementById("langPills");
const recentList = document.getElementById("recentList");
const clearFinishedBtn = document.getElementById("clearFinishedBtn");
const manualUrl = document.getElementById("manualUrl");
const sendBtn = document.getElementById("sendBtn");
const trimToggleBtn = document.getElementById("trimToggleBtn");
const trimBar = document.getElementById("trimBar");
const trimStartInput = document.getElementById("trimStartInput");
const trimEndInput = document.getElementById("trimEndInput");
const trimClearBtn = document.getElementById("trimClearBtn");
const hintText = document.getElementById("hintText");
const ytCard = document.getElementById("ytCard");
const ytListLabel = document.getElementById("ytListLabel");
const ytPlaylistBtn = document.getElementById("ytPlaylistBtn");
const ytHint = document.getElementById("ytHint");
const scCard = document.getElementById("scCard");
const scTrackSlug = document.getElementById("scTrackSlug");
const scDownloadBtn = document.getElementById("scDownloadBtn");
const scHint = document.getElementById("scHint");
const sfCard = document.getElementById("sfCard");
const sfSampleName = document.getElementById("sfSampleName");
const sfDownloadBtn = document.getElementById("sfDownloadBtn");
const sfHint = document.getElementById("sfHint");
const ttCard = document.getElementById("ttCard");
const ttVideoName = document.getElementById("ttVideoName");
const ttDownloadBtn = document.getElementById("ttDownloadBtn");
const ttHint = document.getElementById("ttHint");
const igCard = document.getElementById("igCard");
const igName = document.getElementById("igName");
const igDownloadBtn = document.getElementById("igDownloadBtn");
const igHint = document.getElementById("igHint");
const xCard = document.getElementById("xCard");
const xName = document.getElementById("xName");
const xDownloadBtn = document.getElementById("xDownloadBtn");
const xHint = document.getElementById("xHint");
const mediaCard = document.getElementById("mediaCard");
const mediaCount = document.getElementById("mediaCount");
const mediaList = document.getElementById("mediaList");

const playerBar = document.getElementById("playerBar");
const playerToggleBtn = document.getElementById("playerToggleBtn");
const playerTitle = document.getElementById("playerTitle");
const playerTime = document.getElementById("playerTime");
const playerSeek = document.getElementById("playerSeek");
const playerMuteBtn = document.getElementById("playerMuteBtn");
const playerVol = document.getElementById("playerVol");
const playerStopBtn = document.getElementById("playerStopBtn");

let currentDestDir = "";
let isEditingPath = false;
let isSeeking = false;
let isAdjustingVol = false;
let lastNonZeroVol = 1;
let lastItems = [];
let currentLang = "en";
let lastOnline = null;
let playerState = { id: null, title: "", paused: true, currentTime: 0, duration: 0, volume: 1, muted: false, error: null };
let detectedScTrackUrl = null;
let detectedScSetUrl = null;
let detectedScTabId = -1;
let detectedYtListId = null;
let detectedYtTabId = -1;
let detectedScCtx = { cid: null, auth: null };
let detectedSfSample = null;
let detectedSfTabUrl = null;
let detectedTtItem = null;
let detectedIgItem = null;
let detectedIgTabUrl = null;
let detectedXItem = null;
let detectedXTabUrl = null;

const { fmtBytes: fmtBytesRaw, normalizeLang, detectDefaultLang, t: trRaw, formatTimestampInputEl, parseTimestamp: parsePopupTimestamp, normalizeSfUrl, normalizeScUrl, normalizeScSetUrl, normalizeTtUrl, normalizeIgUrl, normalizeXUrl } = globalThis.WarpDLShared;

const tr = (key, vars) => trRaw(currentLang, key, vars);
const fmtBytes = (bytes, zeroLabel) => fmtBytesRaw(bytes, zeroLabel, currentLang);

function renderLangPills(lang) {
  if (!langPills) return;
  for (const btn of langPills.querySelectorAll(".pill")) {
    btn.classList.toggle("active", btn.dataset.lang === lang);
  }
}

function applyPopupTranslations() {
  document.documentElement.lang = currentLang;
  renderLangPills(currentLang);
  for (const el of document.querySelectorAll("[data-i18n]")) {
    el.textContent = tr(el.dataset.i18n);
  }
  for (const el of document.querySelectorAll("[data-i18n-placeholder]")) {
    el.placeholder = tr(el.dataset.i18nPlaceholder);
  }
  for (const el of document.querySelectorAll("[data-i18n-title]")) {
    el.title = tr(el.dataset.i18nTitle);
  }
  if (lastOnline === true) statusLabel.textContent = tr("connected");
  else if (lastOnline === false) statusLabel.textContent = tr("not_running");
  lastRenderedItemsSig = "";
  renderItems(lastItems);
}

function fmtDuration(secs) {
  if (!Number.isFinite(secs) || secs <= 0) return "";
  if (secs < 60) return tr("dur_s", { n: Math.ceil(secs) });
  const m = Math.floor(secs / 60);
  const s = Math.round(secs % 60);
  return s > 0 ? tr("dur_ms", { m, s }) : tr("dur_m", { m });
}

function fmtClock(secs) {
  if (!Number.isFinite(secs) || secs < 0) return "0:00";
  const total = Math.floor(secs);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function getPopupTrim() {
  const s = parsePopupTimestamp(trimStartInput.value);
  const e = parsePopupTimestamp(trimEndInput.value);
  if (Number.isNaN(s) || Number.isNaN(e)) {
    return { error: tr("trim_fmt_err") };
  }
  const has = (s !== null && s > 0) || (e !== null && e > 0);
  if (!has) return { trimStart: null, trimEnd: null, error: null };
  if (e !== null && (s || 0) >= e) {
    return { error: tr("trim_order_err") };
  }
  return { trimStart: s || 0, trimEnd: e, error: null };
}

function isAudioItem(item) {
  if (!item || item.state !== "Completed" || !item.output_path) return false;
  return AUDIO_EXT_RE.test(item.output_path) || AUDIO_EXT_RE.test(item.filename || "");
}

function renderPlayerBar() {
  if (!playerState || playerState.id === null) {
    playerBar.style.display = "none";
    return;
  }
  playerBar.style.display = "block";
  playerToggleBtn.textContent = playerState.paused ? "▶" : "⏸";
  playerToggleBtn.classList.toggle("playing", !playerState.paused);
  playerTitle.textContent = playerState.error ? `${playerState.title} (${playerState.error})` : playerState.title;

  const cur = playerState.currentTime || 0;
  const dur = playerState.duration || 0;
  playerTime.textContent = dur > 0 ? `${fmtClock(cur)} / ${fmtClock(dur)}` : fmtClock(cur);
  if (!isSeeking) {
    playerSeek.max = dur > 0 ? String(dur) : "100";
    playerSeek.value = dur > 0 ? String(Math.min(cur, dur)) : "0";
  }
  const vol = typeof playerState.volume === "number" ? playerState.volume : 1;
  const effVol = playerState.muted ? 0 : vol;
  if (effVol > 0) lastNonZeroVol = effVol;
  if (!isAdjustingVol) {
    playerVol.value = String(Math.round(effVol * 100));
  }
  playerMuteBtn.textContent = effVol === 0 ? "🔇" : effVol < 0.45 ? "🔉" : "🔊";
}

function renderSizePills(minMb) {
  for (const btn of sizePills.querySelectorAll(".pill")) {
    const val = Number(btn.dataset.mb);
    btn.classList.toggle("active", val === minMb);
  }
}

let lastRenderedItemsSig = "";
const expandedSubfolders = new Set();

function renderSingleDownloadRow(item) {
  const row = document.createElement("div");
  row.className = "dl-item";

  const pctNum = item.total_size && item.total_size > 0
    ? Math.min(100, (item.downloaded_bytes / item.total_size) * 100)
    : null;
  const pct = pctNum !== null ? pctNum.toFixed(1) : null;

  let statusText = item.state;
  if (item.state === "Downloading") {
    let etaPart = "";
    if (item.total_size && item.total_size > item.downloaded_bytes && item.speed_mbs > 0.02) {
      const etaSec = (item.total_size - item.downloaded_bytes) / (item.speed_mbs * 1048576);
      const d = fmtDuration(etaSec);
      if (d) etaPart = ` · ~${d}`;
    }
    statusText = tr("speed_mbs", { n: item.speed_mbs.toFixed(1) }) + (pct ? ` · ${pct}%` : "") + etaPart;
  } else if (item.state === "Completed") {
    statusText = tr("st_done", { s: fmtBytes(item.total_size || item.downloaded_bytes) });
  } else if (item.state === "Paused") {
    statusText = tr("st_paused") + (pct ? ` · ${pct}%` : "");
  } else if (item.state === "Queued") {
    statusText = tr("st_queued");
  } else if (item.state === "Probing") {
    statusText = tr("st_probing");
  } else if (item.state === "Cancelled") {
    statusText = tr("st_cancelled");
  } else if (item.state === "Failed") {
    statusText = item.error ? tr("st_failed_err", { e: item.error }) : tr("st_failed");
  }

  const top = document.createElement("div");
  top.className = "dl-top";
  const nameEl = document.createElement("div");
  nameEl.className = "dl-name";
  nameEl.title = item.filename;
  nameEl.textContent = item.filename;
  top.appendChild(nameEl);

  if (isAudioItem(item)) {
    const isPlayingThis = playerState.id === item.id && !playerState.paused;
    const playBtn = document.createElement("button");
    playBtn.className = isPlayingThis ? "mini-btn play playing" : "mini-btn play";
    playBtn.textContent = isPlayingThis ? "⏸" : "▶";
    playBtn.title = isPlayingThis ? tr("pause") : tr("play_title");
    playBtn.addEventListener("click", async () => {
      const st = await chrome.runtime.sendMessage({
        type: "warpdl_player_play",
        id: item.id,
        title: item.filename.replace(AUDIO_EXT_RE, "")
      }).catch(() => null);
      if (st) {
        playerState = st;
        renderPlayerBar();
        renderItems(lastItems);
      }
    });
    top.appendChild(playBtn);
  }

  const meta = document.createElement("div");
  meta.className = "dl-meta";
  const stSpan = document.createElement("span");
  stSpan.className = "dl-status-txt";
  stSpan.textContent = statusText;
  if (item.error) stSpan.title = item.error;
  meta.appendChild(stSpan);

  const actions = document.createElement("div");
  actions.className = "dl-actions";

  if (item.state === "Downloading" || item.state === "Probing" || item.state === "Queued") {
    if (item.supports_ranges) {
      const pauseBtn = document.createElement("button");
      pauseBtn.className = "mini-btn";
      pauseBtn.textContent = tr("pause");
      pauseBtn.addEventListener("click", () => sendItemAction("/pause", item.id));
      actions.appendChild(pauseBtn);
    }
    const cancelBtn = document.createElement("button");
    cancelBtn.className = "mini-btn danger";
    cancelBtn.textContent = tr("cancel");
    cancelBtn.addEventListener("click", () => sendItemAction("/cancel", item.id));
    actions.appendChild(cancelBtn);
  } else if (item.state === "Paused" || item.state === "Failed") {
    const resumeBtn = document.createElement("button");
    resumeBtn.className = "mini-btn";
    resumeBtn.textContent = item.state === "Paused" ? tr("resume") : tr("retry");
    resumeBtn.addEventListener("click", () => sendItemAction("/resume", item.id));
    actions.appendChild(resumeBtn);

    const remBtn = document.createElement("button");
    remBtn.className = "mini-btn";
    remBtn.textContent = "✕";
    remBtn.title = tr("remove_title");
    remBtn.addEventListener("click", () => sendItemAction("/remove", item.id));
    actions.appendChild(remBtn);
  } else if (item.state === "Cancelled") {
    const remBtn = document.createElement("button");
    remBtn.className = "mini-btn";
    remBtn.textContent = "✕";
    remBtn.title = tr("remove_title");
    remBtn.addEventListener("click", () => sendItemAction("/remove", item.id));
    actions.appendChild(remBtn);
  } else if (item.state === "Completed") {
    if (item.output_path) {
      const folderBtn = document.createElement("button");
      folderBtn.className = "mini-btn";
      folderBtn.textContent = tr("folder_btn");
      folderBtn.addEventListener("click", () => openPath(item.output_path, "folder"));
      actions.appendChild(folderBtn);

      if (!isAudioItem(item) && VIDEO_M4A_EXT_RE.test(item.output_path)) {
        const m4aBtn = document.createElement("button");
        m4aBtn.className = "mini-btn";
        m4aBtn.textContent = "♪ M4A";
        m4aBtn.title = tr("m4a_title");
        m4aBtn.addEventListener("click", () => sendItemAction("/extract_audio", item.id));
        actions.appendChild(m4aBtn);
      }

      if (!isAudioItem(item)) {
        const fileBtn = document.createElement("button");
        fileBtn.className = "mini-btn";
        fileBtn.textContent = tr("open_file");
        fileBtn.addEventListener("click", () => openPath(item.output_path, "file"));
        actions.appendChild(fileBtn);
      }
    }
    const remBtn = document.createElement("button");
    remBtn.className = "mini-btn";
    remBtn.textContent = "✕";
    remBtn.title = tr("remove_title");
    remBtn.addEventListener("click", () => sendItemAction("/remove", item.id));
    actions.appendChild(remBtn);
  }

  if (actions.childElementCount > 0) {
    meta.appendChild(actions);
  }

  row.appendChild(top);
  row.appendChild(meta);

  if (pctNum !== null && (item.state === "Downloading" || item.state === "Paused")) {
    const bar = document.createElement("div");
    bar.className = "dl-bar";
    bar.style.width = `${pctNum}%`;
    row.appendChild(bar);
  }

  return row;
}

function buildDisplayEntries(items) {
  const entries = [];
  const groupBySub = new Map();
  for (const item of items) {
    const sub = item && typeof item.subfolder === "string" ? item.subfolder.trim() : "";
    if (sub) {
      let grp = groupBySub.get(sub);
      if (!grp) {
        if (entries.length >= 8) continue;
        grp = { kind: "group", subfolder: sub, items: [] };
        groupBySub.set(sub, grp);
        entries.push(grp);
      }
      grp.items.push(item);
    } else if (entries.length < 8) {
      entries.push({ kind: "single", item });
    }
  }
  return entries;
}

function toggleGroupExpanded(subfolder) {
  if (expandedSubfolders.has(subfolder)) {
    expandedSubfolders.delete(subfolder);
  } else {
    expandedSubfolders.add(subfolder);
  }
  renderItems(lastItems);
}

function renderGroupDownloadCard(group) {
  const card = document.createElement("div");
  card.className = "dl-group";

  const isExpanded = expandedSubfolders.has(group.subfolder);
  const total = group.items.length;
  let done = 0;
  let active = 0;
  let failed = 0;
  let speedSum = 0;
  let progressSum = 0;
  let firstWithOut = null;

  for (const it of group.items) {
    if (it.state === "Completed") {
      done += 1;
      progressSum += 1;
      if (!firstWithOut && it.output_path) firstWithOut = it;
    } else if (it.state === "Downloading" || it.state === "Probing" || it.state === "Queued") {
      active += 1;
      if (it.state === "Downloading") speedSum += it.speed_mbs || 0;
      if (it.total_size && it.total_size > 0) {
        progressSum += Math.min(1, it.downloaded_bytes / it.total_size);
      }
    } else if (it.state === "Paused") {
      if (it.total_size && it.total_size > 0) {
        progressSum += Math.min(1, it.downloaded_bytes / it.total_size);
      }
    } else if (it.state === "Failed") {
      failed += 1;
    }
  }

  const pctNum = total > 0 ? Math.min(100, (progressSum / total) * 100) : 0;

  const hdr = document.createElement("div");
  hdr.className = "dl-group-hdr";
  hdr.addEventListener("click", (e) => {
    if (e.target && e.target.closest("button")) return;
    toggleGroupExpanded(group.subfolder);
  });

  const top = document.createElement("div");
  top.className = "dl-top";
  const nameEl = document.createElement("div");
  nameEl.className = "dl-name";
  nameEl.title = group.subfolder;
  nameEl.textContent = `📁 ${group.subfolder}`;
  top.appendChild(nameEl);

  const expandBtn = document.createElement("button");
  expandBtn.className = "mini-btn";
  expandBtn.textContent = isExpanded ? "▲" : "▼";
  expandBtn.title = isExpanded ? tr("collapse") : tr("expand_files");
  expandBtn.addEventListener("click", () => toggleGroupExpanded(group.subfolder));
  top.appendChild(expandBtn);

  const meta = document.createElement("div");
  meta.className = "dl-meta";
  const stSpan = document.createElement("span");
  stSpan.className = "dl-status-txt";
  const parts = [tr("grp_done", { d: done, t: total })];
  if (active > 0) {
    parts.push(speedSum > 0.05 ? tr("speed_mbs", { n: speedSum.toFixed(1) }) : tr("grp_active", { n: active }));
  }
  if (failed > 0) parts.push(tr("grp_failed", { n: failed }));
  stSpan.textContent = parts.join(" · ");
  meta.appendChild(stSpan);

  const actions = document.createElement("div");
  actions.className = "dl-actions";
  if (firstWithOut && firstWithOut.output_path) {
    const folderBtn = document.createElement("button");
    folderBtn.className = "mini-btn";
    folderBtn.textContent = tr("folder_btn");
    folderBtn.addEventListener("click", () => openPath(firstWithOut.output_path, "folder"));
    actions.appendChild(folderBtn);
  }
  if (actions.childElementCount > 0) {
    meta.appendChild(actions);
  }

  hdr.appendChild(top);
  hdr.appendChild(meta);
  card.appendChild(hdr);

  if (active > 0 && pctNum > 0 && pctNum < 100) {
    const bar = document.createElement("div");
    bar.className = "dl-bar";
    bar.style.width = `${pctNum.toFixed(1)}%`;
    card.appendChild(bar);
  }

  if (isExpanded) {
    const listEl = document.createElement("div");
    listEl.className = "dl-group-children";
    for (const child of group.items) {
      listEl.appendChild(renderSingleDownloadRow(child));
    }
    card.appendChild(listEl);
  }

  return card;
}

function renderItems(items) {
  lastItems = Array.isArray(items) ? items : [];
  const hasFinished = lastItems.some(
    (it) => it.state === "Completed" || it.state === "Cancelled" || it.state === "Failed"
  );
  clearFinishedBtn.style.display = hasFinished ? "inline-block" : "none";

  const entries = buildDisplayEntries(lastItems);
  const sig = JSON.stringify([
    playerState ? playerState.id : null,
    playerState ? !!playerState.paused : true,
    playerState ? playerState.error || null : null,
    Array.from(expandedSubfolders).sort(),
    entries.map((entry) => {
      const arr = entry.kind === "group" ? entry.items : [entry.item];
      return [
        entry.kind,
        entry.subfolder || null,
        arr.map((it) => [
          it.id,
          it.state,
          it.downloaded_bytes,
          it.total_size,
          it.speed_mbs ? Number(it.speed_mbs).toFixed(2) : "0",
          !!it.supports_ranges,
          it.filename,
          it.output_path,
          it.subfolder || null,
          it.error
        ])
      ];
    })
  ]);
  if (sig === lastRenderedItemsSig) {
    return;
  }
  lastRenderedItemsSig = sig;

  if (lastItems.length === 0) {
    recentList.innerHTML = `<div class="hint" style="margin-top:0;">${tr("empty_list")}</div>`;
    return;
  }

  recentList.textContent = "";
  for (const entry of entries) {
    if (entry.kind === "group" && entry.items.length > 1) {
      recentList.appendChild(renderGroupDownloadCard(entry));
    } else {
      const singleItem = entry.kind === "group" ? entry.items[0] : entry.item;
      recentList.appendChild(renderSingleDownloadRow(singleItem));
    }
  }
}

async function sendItemAction(endpoint, id) {
  await fetch(`${BRIDGE_BASE}${endpoint}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id })
  }).catch(() => {});
  await fetchStatus();
}

async function openPath(path, action) {
  await fetch(`${BRIDGE_BASE}/open`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path, action })
  }).catch(() => {});
}

async function fetchStatus() {
  const ctrl = new AbortController();
  const t = setTimeout(() => ctrl.abort(), 500);
  try {
    const r = await fetch(`${BRIDGE_BASE}/status`, { signal: ctrl.signal });
    if (!r.ok) throw new Error("not ok");
    const data = await r.json();
    lastOnline = true;
    statusLabel.textContent = tr("connected");
    statusBadge.classList.add("online");
    if (offlineCard) offlineCard.style.display = "none";

    const srvLang = normalizeLang(data.lang);
    if (srvLang && srvLang !== currentLang) {
      currentLang = srvLang;
      await chrome.storage.local.set({ lang: srvLang });
      applyPopupTranslations();
    }
    if (data.dest_dir && !isEditingPath) {
      currentDestDir = data.dest_dir;
      destDirInput.value = data.dest_dir;
      await chrome.storage.local.set({ destDir: data.dest_dir });
    }
    if (typeof data.auto_sort === "boolean" && autoSortToggle) {
      autoSortToggle.checked = data.auto_sort;
      await chrome.storage.local.set({ autoSort: data.auto_sort });
    }
    renderItems(data.items);
    return true;
  } catch (_) {
    lastOnline = false;
    statusLabel.textContent = tr("not_running");
    statusBadge.classList.remove("online");
    if (offlineCard) offlineCard.style.display = "block";
    return false;
  } finally {
    clearTimeout(t);
  }
}

async function fetchPlayerState() {
  const st = await chrome.runtime.sendMessage({ type: "warpdl_player_state" }).catch(() => null);
  if (st) {
    const changedIdOrPause = st.id !== playerState.id || st.paused !== playerState.paused;
    playerState = st;
    renderPlayerBar();
    if (changedIdOrPause && lastItems.length > 0) {
      renderItems(lastItems);
    }
  }
}

async function pushDestDir(newDir) {
  const clean = newDir.trim();
  if (!clean) return;
  currentDestDir = clean;
  await chrome.storage.local.set({ destDir: clean });
  try {
    const r = await fetch(`${BRIDGE_BASE}/config`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ dest_dir: clean })
    });
    folderHint.textContent = r.ok ? tr("folder_saved") : tr("saved_ext_offline");
  } catch (_) {
    folderHint.textContent = tr("saved_ext_run");
  }
}

function showInlineHint(text) {
  hintText.textContent = text;
  hintText.style.display = text ? "block" : "none";
}

async function init() {
  const s = await chrome.storage.local.get({
    enabled: true,
    autoSort: true,
    notifyOnComplete: true,
    minSizeMb: 5,
    destDir: "",
    playerVolume: 1,
    lang: ""
  });
  currentLang = normalizeLang(s.lang) || detectDefaultLang();
  applyPopupTranslations();
  enabledToggle.checked = s.enabled !== false;
  if (autoSortToggle) autoSortToggle.checked = s.autoSort !== false;
  notifyToggle.checked = s.notifyOnComplete !== false;
  if (typeof s.playerVolume === "number") {
    playerState.volume = s.playerVolume;
    if (s.playerVolume > 0) lastNonZeroVol = s.playerVolume;
    playerVol.value = String(Math.round(s.playerVolume * 100));
  }
  renderSizePills(typeof s.minSizeMb === "number" ? s.minSizeMb : 5);
  if (s.destDir) {
    currentDestDir = s.destDir;
    destDirInput.value = s.destDir;
  }

  await fetchPlayerState();
  await fetchStatus();
  await detectYouTubeTab();
  await detectSoundCloudTab();
  await detectSampleFocusTab();
  await detectTikTokTab();
  await detectInstagramTab();
  await detectXTab();
  await detectPageMediaTab();
  setInterval(fetchStatus, 1200);
  setInterval(() => {
    if (playerState.id !== null && !playerState.paused) {
      fetchPlayerState();
    }
  }, 500);
}

chrome.runtime.onMessage.addListener((msg) => {
  if (msg && msg.type === "warpdl_audio_state" && msg.state) {
    const prevId = playerState.id;
    const prevPaused = playerState.paused;
    playerState = msg.state;
    renderPlayerBar();
    if (playerState.id !== prevId || playerState.paused !== prevPaused) {
      renderItems(lastItems);
    }
  }
});

settingsBtn.addEventListener("click", () => {
  const open = settingsDrawer.style.display !== "none";
  settingsDrawer.style.display = open ? "none" : "block";
  settingsBtn.classList.toggle("active", !open);
});

playerToggleBtn.addEventListener("click", async () => {
  const st = await chrome.runtime.sendMessage({ type: "warpdl_player_toggle" }).catch(() => null);
  if (st) {
    playerState = st;
    renderPlayerBar();
    renderItems(lastItems);
  }
});

playerStopBtn.addEventListener("click", async () => {
  const st = await chrome.runtime.sendMessage({ type: "warpdl_player_stop" }).catch(() => null);
  playerState = st || { id: null, title: "", paused: true, currentTime: 0, duration: 0 };
  renderPlayerBar();
  renderItems(lastItems);
});

playerSeek.addEventListener("input", () => {
  isSeeking = true;
  playerTime.textContent = `${fmtClock(Number(playerSeek.value))} / ${fmtClock(playerState.duration || 0)}`;
});

playerSeek.addEventListener("change", async () => {
  const t = Number(playerSeek.value);
  isSeeking = false;
  const st = await chrome.runtime.sendMessage({ type: "warpdl_player_seek", time: t }).catch(() => null);
  if (st) {
    playerState = st;
    renderPlayerBar();
  }
});

async function applyVolume(vol) {
  const clamped = Math.max(0, Math.min(1, vol));
  if (clamped > 0) lastNonZeroVol = clamped;
  playerState.volume = clamped;
  playerState.muted = clamped === 0;
  renderPlayerBar();
  await chrome.runtime.sendMessage({ type: "warpdl_player_volume", volume: clamped }).catch(() => {});
}

playerVol.addEventListener("input", async () => {
  isAdjustingVol = true;
  await applyVolume(Number(playerVol.value) / 100);
});

playerVol.addEventListener("change", async () => {
  isAdjustingVol = false;
  await applyVolume(Number(playerVol.value) / 100);
});

playerMuteBtn.addEventListener("click", async () => {
  const curEff = playerState.muted || playerState.volume === 0 ? 0 : playerState.volume;
  const next = curEff > 0 ? 0 : (lastNonZeroVol > 0 ? lastNonZeroVol : 1);
  await applyVolume(next);
});

function formatScError(code) {
  if (code === "offline") return tr("sc_offline");
  if (code === "no_client_id") return tr("sc_no_cid");
  if (code === "not_a_track") return tr("sc_not_track");
  if (code === "blocked_region") return tr("sc_region");
  if (code === "encrypted_stream") return tr("sc_drm");
  if (code === "no_stream") return tr("sc_no_stream");
  return tr("st_failed_err", { e: code || "unknown" });
}

async function detectYouTubeTab() {
  try {
    const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
    const tab = tabs && tabs[0];
    if (!tab || !tab.url || typeof tab.id !== "number") return;
    const u = new URL(tab.url);
    if (!u.hostname.endsWith("youtube.com")) return;
    const listId = u.searchParams.get("list");
    if (!listId) return;
    detectedYtListId = listId;
    detectedYtTabId = tab.id;
    if (ytCard) ytCard.style.display = "block";
    if (ytListLabel) ytListLabel.textContent = listId;
  } catch (_) {}
}

async function detectSoundCloudTab() {
  try {
    const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
    const tab = tabs && tabs[0];
    if (!tab || !tab.url) return;
    const u = new URL(tab.url);
    if (!u.hostname.endsWith("soundcloud.com")) return;

    detectedScTabId = typeof tab.id === "number" ? tab.id : -1;
    scCard.style.display = "block";
    let ctx = null;
    try {
      ctx = await chrome.tabs.sendMessage(tab.id, { type: "warpdl_get_sc_ctx" });
    } catch (_) {}

    if (ctx) {
      detectedScCtx = { cid: ctx.cid || null, auth: ctx.auth || null };
    }

    const pageSet = normalizeScSetUrl(tab.url) || (ctx && ctx.setUrl) || null;
    if (pageSet) {
      detectedScSetUrl = pageSet;
      detectedScTrackUrl = null;
      const cleanName = decodeURIComponent(pageSet.replace("https://soundcloud.com/", ""));
      scTrackSlug.textContent = cleanName;
      scDownloadBtn.textContent = tr("sc_dl_playlist");
      scDownloadBtn.disabled = false;
      scHint.textContent = tr("sc_hint_playlist");
      return;
    }

    detectedScSetUrl = null;
    const pageTrack = normalizeScUrl(tab.url);
    const chosen = pageTrack || (ctx && ctx.playingUrl) || null;
    detectedScTrackUrl = chosen;

    if (chosen) {
      const cleanName = decodeURIComponent(chosen.replace("https://soundcloud.com/", ""));
      scTrackSlug.textContent = cleanName;
      scDownloadBtn.textContent = tr("sc_dl_track");
      scDownloadBtn.disabled = false;
      scHint.textContent = pageTrack ? tr("sc_hint_track_ready") : tr("sc_hint_playing");
    } else {
      scTrackSlug.textContent = tr("sc_not_selected");
      scDownloadBtn.textContent = tr("sc_dl_track");
      scDownloadBtn.disabled = true;
      scHint.textContent = tr("sc_hint_none");
    }
  } catch (_) {}
}

async function detectSampleFocusTab() {
  try {
    const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
    const tab = tabs && tabs[0];
    if (!tab || !tab.url) return;
    const u = new URL(tab.url);
    if (!u.hostname.endsWith("samplefocus.com")) return;

    detectedSfTabUrl = tab.url;
    sfCard.style.display = "block";
    const ctx = await chrome.tabs.sendMessage(tab.id, { type: "warpdl_get_sf_ctx" }).catch(() => null);
    if (ctx && ctx.sample && ctx.sample.url) {
      detectedSfSample = ctx.sample;
      sfSampleName.textContent = ctx.sample.filename;
      sfDownloadBtn.disabled = false;
      sfHint.textContent = tr("sf_ready");
    } else {
      sfSampleName.textContent = tr("sf_none");
      sfDownloadBtn.disabled = true;
      sfHint.textContent = tr("sf_hint_none");
    }
  } catch (_) {}
}

async function detectTikTokTab() {
  try {
    const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
    const tab = tabs && tabs[0];
    if (!tab || !tab.url) return;
    const u = new URL(tab.url);
    if (!u.hostname.endsWith("tiktok.com")) return;

    ttCard.style.display = "block";
    const ctx = await chrome.tabs.sendMessage(tab.id, { type: "warpdl_get_tt_ctx" }).catch(() => null);
    if (ctx && ctx.item && ctx.item.url) {
      detectedTtItem = ctx.item;
      const label = ctx.item.author ? `@${ctx.item.author}` : ctx.item.filename;
      if (ctx.item.isSlideshow && Array.isArray(ctx.item.images) && ctx.item.images.length > 0) {
        ttVideoName.textContent = `${label} · ${tr("photo_count", { n: ctx.item.images.length })}`;
        ttDownloadBtn.textContent = tr("dl_slideshow", { n: ctx.item.images.length });
        ttDownloadBtn.disabled = false;
        ttHint.textContent = ctx.item.audioUrl
          ? tr("tt_slide_audio")
          : tr("tt_slide_no_audio");
      } else {
        const sizeStr = ctx.item.size > 0 ? ` · ${fmtBytes(ctx.item.size)}` : "";
        ttVideoName.textContent = `${label}${sizeStr}`;
        ttDownloadBtn.textContent = tr("tt_btn");
        ttDownloadBtn.disabled = false;
        ttHint.textContent = ctx.item.isAudioOnly ? tr("tt_audio_only") : tr("tt_video_ready");
      }
    } else {
      ttVideoName.textContent = tr("tt_none");
      ttDownloadBtn.textContent = tr("tt_btn");
      ttDownloadBtn.disabled = true;
      ttHint.textContent = tr("tt_hint_none");
    }
  } catch (_) {}
}

function describeBatchItem(item, emptyMsg) {
  if (!item || !item.url) return null;
  const items = Array.isArray(item.items) && item.items.length > 0
    ? item.items
    : [{ kind: item.kind, url: item.url, filename: item.filename }];
  const label = item.author ? `@${item.author}` : (item.filename || tr("media_word"));
  if (items.length > 1) {
    return {
      items,
      name: `${label} · ${tr("media_count", { n: items.length })}`,
      btnText: tr("dl_all", { n: items.length }),
      hint: tr("carousel_ready", { n: items.length })
    };
  }
  return {
    items,
    name: label,
    btnText: items[0].kind === "video" ? tr("dl_video") : tr("dl_photo"),
    hint: emptyMsg
  };
}

async function detectInstagramTab() {
  try {
    const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
    const tab = tabs && tabs[0];
    if (!tab || !tab.url) return;
    const u = new URL(tab.url);
    if (!u.hostname.endsWith("instagram.com")) return;

    detectedIgTabUrl = tab.url;
    if (igCard) igCard.style.display = "block";
    const ctx = await chrome.tabs.sendMessage(tab.id, { type: "warpdl_get_ig_ctx" }).catch(() => null);
    const info = describeBatchItem(ctx && ctx.item, tr("sc_hint_ready"));
    if (info) {
      detectedIgItem = { item: ctx.item, referer: ctx.postUrl || tab.url };
      igName.textContent = info.name;
      igDownloadBtn.textContent = info.btnText;
      igDownloadBtn.disabled = false;
      igHint.textContent = info.hint;
    } else {
      igName.textContent = tr("ig_none");
      igDownloadBtn.textContent = tr("ig_btn");
      igDownloadBtn.disabled = true;
      igHint.textContent = tr("ig_hint_none");
    }
  } catch (_) {}
}

async function detectXTab() {
  try {
    const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
    const tab = tabs && tabs[0];
    if (!tab || !tab.url) return;
    const u = new URL(tab.url);
    if (!(u.hostname.endsWith("x.com") || u.hostname.endsWith("twitter.com"))) return;

    detectedXTabUrl = tab.url;
    if (xCard) xCard.style.display = "block";
    const ctx = await chrome.tabs.sendMessage(tab.id, { type: "warpdl_get_x_ctx" }).catch(() => null);
    const info = describeBatchItem(ctx && ctx.item, tr("sc_hint_ready"));
    if (info) {
      detectedXItem = { item: ctx.item, referer: ctx.tweetUrl || tab.url };
      xName.textContent = info.name;
      xDownloadBtn.textContent = info.btnText;
      xDownloadBtn.disabled = false;
      xHint.textContent = info.hint;
    } else {
      xName.textContent = tr("x_none");
      xDownloadBtn.textContent = tr("x_btn");
      xDownloadBtn.disabled = true;
      xHint.textContent = tr("x_hint_none");
    }
  } catch (_) {}
}

function buildDetectedFilename(item, tabTitle) {
  const isStream = item.kind === "hls" || item.kind === "dash";
  const ext = isStream ? "mp4" : (item.ext || "bin");
  const genericNames = new Set([
    "master.m3u8", "index.m3u8", "playlist.m3u8", "stream.m3u8",
    "manifest.mpd", "master.mpd", "index.mpd",
    "videoplayback", "stream", "media", "video", "audio", "play",
    "download", "file", "get", ""
  ]);
  const urlName = String(item.urlName || "").trim();
  const isOpaque = typeof WarpDLShared !== "undefined" && typeof WarpDLShared.isOpaqueHashName === "function"
    ? WarpDLShared.isOpaqueHashName(urlName)
    : false;
  const cleanTitle = String(tabTitle || "")
    .replace(/[<>:"/\\|?*\x00-\x1f]/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 90);
  if (urlName && !genericNames.has(urlName.toLowerCase()) && !isOpaque && /\.[a-z0-9]{1,8}$/i.test(urlName)) {
    return isStream ? urlName.replace(/\.(m3u8|mpd)$/i, ".mp4") : urlName;
  }
  if (cleanTitle) {
    const suffix = item.resLabel ? ` (${item.resLabel})` : "";
    return `${cleanTitle}${suffix}.${ext}`;
  }
  if (urlName && !genericNames.has(urlName.toLowerCase()) && !isOpaque) {
    return `${urlName}.${ext}`;
  }
  return item.kind === "audio" ? `audio.${ext}` : `video.${ext}`;
}

async function detectPageMediaTab() {
  try {
    const tabs = await chrome.tabs.query({ active: true, currentWindow: true });
    const tab = tabs && tabs[0];
    if (!tab || typeof tab.id !== "number" || !tab.url) return;
    if (!(tab.url.startsWith("http://") || tab.url.startsWith("https://"))) return;
    const u = new URL(tab.url);
    if (u.hostname.endsWith("youtube.com") || u.hostname.endsWith("soundcloud.com") || u.hostname.endsWith("samplefocus.com") || u.hostname.endsWith("tiktok.com") || u.hostname.endsWith("instagram.com") || u.hostname.endsWith("x.com") || u.hostname.endsWith("twitter.com")) return;

    const res = await chrome.runtime.sendMessage({
      type: "warpdl_get_tab_media",
      tabId: tab.id
    }).catch(() => null);
    const items = (res && Array.isArray(res.items)) ? res.items : [];
    if (items.length === 0) return;

    mediaCard.style.display = "block";
    mediaCount.textContent = `${items.length}`;
    mediaList.textContent = "";

    for (const item of items.slice(0, 6)) {
      const row = document.createElement("div");
      row.className = "dl-item";

      const name = buildDetectedFilename(item, tab.title);
      const top = document.createElement("div");
      top.className = "dl-top";
      const nameEl = document.createElement("div");
      nameEl.className = "dl-name";
      nameEl.title = `${name}\n${item.url}`;
      nameEl.textContent = name;
      top.appendChild(nameEl);

      const meta = document.createElement("div");
      meta.className = "dl-meta";
      const infoEl = document.createElement("span");
      infoEl.className = "dl-status-txt";
      const isManifest = item.kind === "hls" || item.kind === "dash";
      const typeWord = item.kind === "audio" ? tr("audio_word") : tr("video_word");
      const baseTag = item.kind === "hls" ? "HLS" : item.kind === "dash" ? "DASH" : (item.ext || "MP4").toUpperCase();
      const tag = item.resLabel ? `${typeWord} · ${baseTag} ${item.resLabel}` : `${typeWord} · ${baseTag}`;
      infoEl.textContent = (!isManifest && item.size > 0) ? `${tag} · ${fmtBytes(item.size)}` : tag;
      meta.appendChild(infoEl);

      const dlBtn = document.createElement("button");
      dlBtn.className = "mini-btn";
      dlBtn.textContent = tr("dl_btn");
      dlBtn.addEventListener("click", async () => {
        const trim = getPopupTrim();
        if (trim.error) {
          showInlineHint(trim.error);
          return;
        }
        dlBtn.disabled = true;
        dlBtn.textContent = "...";
        const r = await chrome.runtime.sendMessage({
          type: "warpdl_download_media",
          url: item.url,
          filename: name,
          referer: item.referer || tab.url,
          trimStart: trim.trimStart,
          trimEnd: trim.trimEnd
        }).catch(() => null);
        if (r && r.ok) {
          dlBtn.textContent = "✓";
          await fetchStatus();
        } else {
          dlBtn.disabled = false;
          dlBtn.textContent = tr("dl_err");
        }
      });
      meta.appendChild(dlBtn);

      row.appendChild(top);
      row.appendChild(meta);
      mediaList.appendChild(row);
    }
  } catch (_) {}
}

sfDownloadBtn.addEventListener("click", async () => {
  if (!detectedSfSample || !detectedSfSample.url) return;
  const trim = getPopupTrim();
  if (trim.error) {
    sfHint.textContent = trim.error;
    return;
  }
  sfDownloadBtn.disabled = true;
  const prevText = sfDownloadBtn.textContent;
  sfDownloadBtn.textContent = tr("sending");
  try {
    const res = await chrome.runtime.sendMessage({
      type: "warpdl_download_media",
      url: detectedSfSample.url,
      filename: detectedSfSample.filename,
      referer: detectedSfTabUrl || "https://samplefocus.com/",
      trimStart: trim.trimStart,
      trimEnd: trim.trimEnd
    });
    if (res && res.ok) {
      sfHint.textContent = tr("sent_ok", { name: detectedSfSample.filename });
      await fetchStatus();
    } else {
      sfHint.textContent = tr("run_pc");
    }
  } catch (_) {
    sfHint.textContent = tr("send_fail");
  } finally {
    sfDownloadBtn.disabled = false;
    sfDownloadBtn.textContent = prevText;
  }
});

ttDownloadBtn.addEventListener("click", async () => {
  if (!detectedTtItem || !detectedTtItem.url) return;
  const trim = getPopupTrim();
  if (trim.error) {
    ttHint.textContent = trim.error;
    return;
  }
  ttDownloadBtn.disabled = true;
  const prevText = ttDownloadBtn.textContent;
  ttDownloadBtn.textContent = tr("sending");
  try {
    const isSlide = detectedTtItem.isSlideshow && Array.isArray(detectedTtItem.images) && detectedTtItem.images.length > 0;
    const res = await chrome.runtime.sendMessage(
      isSlide
        ? {
            type: "warpdl_download_tt_slideshow",
            item: detectedTtItem,
            referer: "https://www.tiktok.com/",
            trimStart: trim.trimStart,
            trimEnd: trim.trimEnd
          }
        : {
            type: "warpdl_download_media",
            url: detectedTtItem.url,
            filename: detectedTtItem.filename,
            referer: "https://www.tiktok.com/",
            trimStart: trim.trimStart,
            trimEnd: trim.trimEnd
          }
    );
    if (res && res.ok) {
      ttHint.textContent = tr("sent_ok", { name: res.filename || detectedTtItem.filename });
      await fetchStatus();
    } else {
      ttHint.textContent = tr("run_pc");
    }
  } catch (_) {
    ttHint.textContent = tr("send_fail");
  } finally {
    ttDownloadBtn.disabled = false;
    ttDownloadBtn.textContent = prevText;
  }
});

async function sendDetectedBatchOrSingle(entry, defaultReferer, btn, hintEl) {
  if (!entry || !entry.item || !entry.item.url) return;
  const trim = getPopupTrim();
  if (trim.error) {
    hintEl.textContent = trim.error;
    return;
  }
  btn.disabled = true;
  const prevText = btn.textContent;
  btn.textContent = tr("sending");
  try {
    const item = entry.item;
    const items = Array.isArray(item.items) && item.items.length > 0
      ? item.items
      : [{ kind: item.kind, url: item.url, filename: item.filename }];
    const res = items.length > 1
      ? await chrome.runtime.sendMessage({
          type: "warpdl_download_batch",
          items,
          referer: entry.referer || defaultReferer,
          trimStart: trim.trimStart,
          trimEnd: trim.trimEnd
        })
      : await chrome.runtime.sendMessage({
          type: "warpdl_download_media",
          url: items[0].url,
          filename: items[0].filename,
          referer: entry.referer || defaultReferer,
          trimStart: items[0].kind === "video" ? trim.trimStart : null,
          trimEnd: items[0].kind === "video" ? trim.trimEnd : null
        });
    if (res && res.ok) {
      hintEl.textContent = tr("sent_ok", {
        name: res.filename || (items.length > 1 ? tr("media_count", { n: items.length }) : items[0].filename)
      });
      await fetchStatus();
    } else {
      hintEl.textContent = tr("run_pc");
    }
  } catch (_) {
    hintEl.textContent = tr("send_fail");
  } finally {
    btn.disabled = false;
    btn.textContent = prevText;
  }
}

if (igDownloadBtn) {
  igDownloadBtn.addEventListener("click", () => {
    sendDetectedBatchOrSingle(detectedIgItem, detectedIgTabUrl || "https://www.instagram.com/", igDownloadBtn, igHint);
  });
}

if (xDownloadBtn) {
  xDownloadBtn.addEventListener("click", () => {
    sendDetectedBatchOrSingle(detectedXItem, detectedXTabUrl || "https://x.com/", xDownloadBtn, xHint);
  });
}

if (ytPlaylistBtn) {
  ytPlaylistBtn.addEventListener("click", async () => {
    if (!detectedYtListId || detectedYtTabId < 0) return;
    const res = await chrome.tabs.sendMessage(detectedYtTabId, {
      type: "warpdl_open_yt_playlist",
      listId: detectedYtListId
    }).catch(() => null);
    if (res && res.ok) {
      window.close();
    } else if (ytHint) {
      ytHint.textContent = tr("yt_refresh");
    }
  });
}

scDownloadBtn.addEventListener("click", async () => {
  if (detectedScSetUrl) {
    if (detectedScTabId >= 0) {
      const r = await chrome.tabs.sendMessage(detectedScTabId, {
        type: "warpdl_open_sc_playlist",
        setUrl: detectedScSetUrl
      }).catch(() => null);
      if (r && r.ok) {
        window.close();
        return;
      }
    }
    scDownloadBtn.disabled = true;
    scDownloadBtn.textContent = tr("pl_loading");
    const res = await chrome.runtime.sendMessage({
      type: "warpdl_download_sc_track",
      trackUrl: detectedScSetUrl,
      cid: detectedScCtx.cid,
      auth: detectedScCtx.auth
    }).catch(() => null);
    scDownloadBtn.disabled = false;
    scDownloadBtn.textContent = tr("sc_dl_playlist");
    scHint.textContent = res && res.ok ? tr("sent_ok", { name: res.filename }) : formatScError(res && res.error);
    return;
  }
  if (!detectedScTrackUrl) return;
  const trim = getPopupTrim();
  if (trim.error) {
    scHint.textContent = trim.error;
    return;
  }
  scDownloadBtn.disabled = true;
  const prevText = scDownloadBtn.textContent;
  scDownloadBtn.textContent = tr("getting_stream");
  scHint.textContent = tr("searching_audio");

  try {
    const res = await chrome.runtime.sendMessage({
      type: "warpdl_download_sc_track",
      trackUrl: detectedScTrackUrl,
      cid: detectedScCtx.cid,
      auth: detectedScCtx.auth,
      trimStart: trim.trimStart,
      trimEnd: trim.trimEnd
    });
    if (res && res.ok) {
      scHint.textContent = tr("sent_ok", { name: res.filename });
      await fetchStatus();
    } else {
      scHint.textContent = formatScError(res && res.error);
    }
  } catch (_) {
    scHint.textContent = tr("bg_err");
  } finally {
    scDownloadBtn.disabled = false;
    scDownloadBtn.textContent = prevText;
  }
});

destDirInput.addEventListener("focus", () => { isEditingPath = true; });
destDirInput.addEventListener("blur", async () => {
  isEditingPath = false;
  if (destDirInput.value.trim() && destDirInput.value.trim() !== currentDestDir) {
    await pushDestDir(destDirInput.value);
  }
});
destDirInput.addEventListener("keydown", async (e) => {
  if (e.key === "Enter") {
    isEditingPath = false;
    await pushDestDir(destDirInput.value);
    destDirInput.blur();
  }
});

browseBtn.addEventListener("click", async () => {
  folderHint.textContent = tr("pick_opening");
  try {
    const r = await fetch(`${BRIDGE_BASE}/pick_folder`, { method: "POST" });
    if (r.ok) {
      const res = await r.json();
      if (res.ok && res.dest_dir) {
        currentDestDir = res.dest_dir;
        destDirInput.value = res.dest_dir;
        await chrome.storage.local.set({ destDir: res.dest_dir });
        folderHint.textContent = tr("pick_updated");
      } else if (res.started) {
        folderHint.textContent = tr("pick_choose_win");
      } else {
        folderHint.textContent = tr("pick_cancelled");
      }
    } else {
      folderHint.textContent = tr("pick_resp_err");
    }
  } catch (_) {
    folderHint.textContent = tr("pick_need_app");
  }
});

openFolderBtn.addEventListener("click", async () => {
  const dir = destDirInput.value.trim() || currentDestDir;
  if (dir) {
    let target = dir;
    if (autoSortToggle && autoSortToggle.checked && !/[\\/]WarpDL[\\/]?$/i.test(dir)) {
      const sep = dir.includes("/") && !dir.includes("\\") ? "/" : "\\";
      target = dir.replace(/[\\/]+$/, "") + sep + "WarpDL";
    }
    await openPath(target, "folder");
  }
});

enabledToggle.addEventListener("change", async () => {
  await chrome.storage.local.set({ enabled: enabledToggle.checked });
});

if (autoSortToggle) {
  autoSortToggle.addEventListener("change", async () => {
    const val = autoSortToggle.checked;
    await chrome.storage.local.set({ autoSort: val });
    try {
      const r = await fetch(`${BRIDGE_BASE}/config`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ auto_sort: val })
      });
      folderHint.textContent = r.ok ? tr("sort_saved") : tr("saved_ext_offline");
    } catch (_) {
      folderHint.textContent = tr("saved_ext_run");
    }
  });
}

if (langPills) {
  langPills.addEventListener("click", async (e) => {
    const btn = e.target.closest(".pill");
    if (!btn) return;
    const nextLang = normalizeLang(btn.dataset.lang);
    if (!nextLang || nextLang === currentLang) return;
    currentLang = nextLang;
    await chrome.storage.local.set({ lang: nextLang });
    applyPopupTranslations();
    chrome.runtime.sendMessage({ type: "warpdl_set_lang", lang: nextLang }).catch(() => {});
    try {
      const r = await fetch(`${BRIDGE_BASE}/config`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ lang: nextLang })
      });
      folderHint.textContent = r.ok ? tr("lang_saved") : tr("saved_ext_offline");
    } catch (_) {
      folderHint.textContent = tr("saved_ext_run");
    }
  });
}

notifyToggle.addEventListener("change", async () => {
  await chrome.storage.local.set({ notifyOnComplete: notifyToggle.checked });
});

sizePills.addEventListener("click", async (e) => {
  const btn = e.target.closest(".pill");
  if (!btn) return;
  const minSizeMb = Number(btn.dataset.mb);
  await chrome.storage.local.set({ minSizeMb });
  renderSizePills(minSizeMb);
});

trimToggleBtn.addEventListener("click", () => {
  const open = trimBar.style.display === "none";
  trimBar.style.display = open ? "flex" : "none";
  trimToggleBtn.classList.toggle("active", open || !!trimStartInput.value.trim() || !!trimEndInput.value.trim());
});

const syncTrimBtnActive = () => {
  const hasVal = !!trimStartInput.value.trim() || !!trimEndInput.value.trim();
  const open = trimBar.style.display !== "none";
  trimToggleBtn.classList.toggle("active", open || hasVal);
};
trimStartInput.addEventListener("input", (ev) => {
  formatTimestampInputEl(trimStartInput, ev);
  syncTrimBtnActive();
});
trimEndInput.addEventListener("input", (ev) => {
  formatTimestampInputEl(trimEndInput, ev);
  syncTrimBtnActive();
});
trimClearBtn.addEventListener("click", () => {
  delete trimStartInput.dataset.manualColon;
  delete trimEndInput.dataset.manualColon;
  trimStartInput.value = "";
  trimEndInput.value = "";
  syncTrimBtnActive();
});

sendBtn.addEventListener("click", async () => {
  const trim = getPopupTrim();
  if (trim.error) {
    showInlineHint(trim.error);
    return;
  }
  const url = manualUrl.value.trim();
  if (!(url.startsWith("http://") || url.startsWith("https://"))) {
    showInlineHint(tr("invalid_url"));
    return;
  }
  const sfUrl = normalizeSfUrl(url);
  if (sfUrl) {
    showInlineHint(tr("sf_fetching"));
    const res = await chrome.runtime.sendMessage({
      type: "warpdl_download_sf_sample",
      sampleUrl: sfUrl,
      trimStart: trim.trimStart,
      trimEnd: trim.trimEnd
    }).catch(() => null);
    if (res && res.ok) {
      manualUrl.value = "";
      showInlineHint(tr("added_name", { name: res.filename }));
      await fetchStatus();
    } else if (res && res.error === "http_403") {
      showInlineHint(tr("sf_open_hint"));
    } else {
      showInlineHint(tr("sf_err", { e: (res && res.error) || tr("no_stream") }));
    }
    return;
  }
  const scUrl = normalizeScUrl(url) || normalizeScSetUrl(url);
  if (scUrl) {
    showInlineHint(tr("sc_fetching"));
    const res = await chrome.runtime.sendMessage({
      type: "warpdl_download_sc_track",
      trackUrl: scUrl,
      cid: detectedScCtx.cid,
      auth: detectedScCtx.auth,
      trimStart: trim.trimStart,
      trimEnd: trim.trimEnd
    }).catch(() => null);
    if (res && res.ok) {
      manualUrl.value = "";
      showInlineHint(tr("added_name", { name: res.filename }));
      await fetchStatus();
    } else {
      showInlineHint(formatScError(res && res.error));
    }
    return;
  }
  const ttUrl = normalizeTtUrl(url);
  if (ttUrl) {
    showInlineHint(tr("tt_fetching"));
    const res = await chrome.runtime.sendMessage({
      type: "warpdl_download_tt",
      videoUrl: ttUrl,
      trimStart: trim.trimStart,
      trimEnd: trim.trimEnd
    }).catch(() => null);
    if (res && res.ok) {
      manualUrl.value = "";
      showInlineHint(tr("added_name", { name: res.filename }));
      await fetchStatus();
    } else if (res && (res.error === "open_tiktok_tab" || res.error === "no_video_found")) {
      showInlineHint(tr("tt_open_hint"));
    } else {
      showInlineHint(tr("tt_err", { e: (res && res.error) || tr("no_video") }));
    }
    return;
  }
  const igUrl = normalizeIgUrl(url);
  if (igUrl) {
    showInlineHint(tr("ig_fetching"));
    const res = await chrome.runtime.sendMessage({
      type: "warpdl_download_ig",
      postUrl: igUrl,
      trimStart: trim.trimStart,
      trimEnd: trim.trimEnd
    }).catch(() => null);
    if (res && res.ok) {
      manualUrl.value = "";
      showInlineHint(tr("added_name", { name: res.filename }));
      await fetchStatus();
    } else {
      showInlineHint(tr("ig_open_hint"));
    }
    return;
  }
  const xUrl = normalizeXUrl(url);
  if (xUrl) {
    showInlineHint(tr("x_fetching"));
    const res = await chrome.runtime.sendMessage({
      type: "warpdl_download_x",
      tweetUrl: xUrl,
      trimStart: trim.trimStart,
      trimEnd: trim.trimEnd
    }).catch(() => null);
    if (res && res.ok) {
      manualUrl.value = "";
      showInlineHint(tr("added_name", { name: res.filename }));
      await fetchStatus();
    } else {
      showInlineHint(tr("x_open_hint"));
    }
    return;
  }
  const online = await fetchStatus();
  if (online) {
    try {
      const cookies = await chrome.cookies.getAll({ url }).catch(() => []);
      const cookie = cookies.length ? cookies.map((c) => `${c.name}=${c.value}`).join("; ") : null;
      const resp = await fetch(`${BRIDGE_BASE}/add`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          url,
          filename: null,
          referer: null,
          cookie,
          user_agent: navigator.userAgent || null,
          dest_dir: destDirInput.value.trim() || null,
          trim_start: trim.trimStart,
          trim_end: trim.trimEnd
        })
      });
      if (!resp.ok) {
        showInlineHint(tr("add_err"));
        return;
      }
      manualUrl.value = "";
      showInlineHint(tr("sent_short"));
      chrome.runtime.sendMessage({ type: "warpdl_refresh_poll" }).catch(() => {});
      await fetchStatus();
    } catch (_) {
      showInlineHint(tr("send_fail"));
    }
  } else {
    let protoUrl = `warpdl://add?url=${encodeURIComponent(url)}`;
    if (typeof trim.trimStart === "number" && trim.trimStart > 0) {
      protoUrl += `&trim_start=${encodeURIComponent(String(trim.trimStart))}`;
    }
    if (typeof trim.trimEnd === "number" && trim.trimEnd > 0) {
      protoUrl += `&trim_end=${encodeURIComponent(String(trim.trimEnd))}`;
    }
    chrome.tabs.create({ url: protoUrl });
  }
});

manualUrl.addEventListener("keydown", (e) => {
  if (e.key === "Enter") sendBtn.click();
});

if (downloadAppBtn) {
  downloadAppBtn.addEventListener("click", () => {
    chrome.tabs.create({ url: "https://github.com/d1ekirai/WarpDL/releases/latest" });
  });
}

if (wakeAppBtn) {
  wakeAppBtn.addEventListener("click", () => {
    chrome.runtime.sendMessage({ type: "warpdl_wake_app" }).catch(() => {});
    setTimeout(fetchStatus, 800);
  });
}

clearFinishedBtn.addEventListener("click", async () => {
  await fetch(`${BRIDGE_BASE}/clear`, { method: "POST" }).catch(() => {});
  await fetchStatus();
});

init();
