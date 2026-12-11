const audio = document.getElementById("audio");
const trPage = (globalThis.WarpDLShared && globalThis.WarpDLShared.trPage) || ((k) => k);

const state = {
  id: null,
  title: "",
  streamUrl: "",
  error: null
};

let lastEmit = 0;

function snapshot() {
  return {
    id: state.id,
    title: state.title,
    paused: audio.paused,
    ended: audio.ended,
    currentTime: Number.isFinite(audio.currentTime) ? audio.currentTime : 0,
    duration: Number.isFinite(audio.duration) ? audio.duration : 0,
    volume: Number.isFinite(audio.volume) ? audio.volume : 1,
    muted: !!audio.muted,
    error: state.error
  };
}

function broadcast(force = false) {
  const now = Date.now();
  if (!force && now - lastEmit < 450) return;
  lastEmit = now;
  chrome.runtime.sendMessage({ type: "warpdl_audio_state", state: snapshot() }).catch(() => {});
}

audio.addEventListener("play", () => {
  state.error = null;
  broadcast(true);
});
audio.addEventListener("pause", () => broadcast(true));
audio.addEventListener("ended", () => broadcast(true));
audio.addEventListener("loadedmetadata", () => broadcast(true));
audio.addEventListener("timeupdate", () => broadcast(false));
audio.addEventListener("volumechange", () => broadcast(true));
audio.addEventListener("error", () => {
  state.error = trPage("offscreen_play_err");
  broadcast(true);
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (!msg || msg.target !== "offscreen") return;

  if (msg.type === "offscreen_get_state") {
    sendResponse(snapshot());
    return;
  }

  if (msg.type === "offscreen_play") {
    (async () => {
      try {
        if (state.id === msg.id && state.streamUrl === msg.streamUrl && audio.src) {
          if (audio.paused) {
            await audio.play();
          } else {
            audio.pause();
          }
        } else {
          state.id = msg.id;
          state.title = msg.title || trPage("audio_default");
          state.streamUrl = msg.streamUrl;
          state.error = null;
          if (typeof msg.volume === "number" && Number.isFinite(msg.volume)) {
            audio.volume = Math.max(0, Math.min(1, msg.volume));
            audio.muted = audio.volume === 0;
          }
          audio.src = msg.streamUrl;
          audio.currentTime = 0;
          await audio.play();
        }
      } catch (e) {
        state.error = String(e && e.message ? e.message : trPage("offscreen_err_generic"));
      }
      broadcast(true);
      sendResponse(snapshot());
    })();
    return true;
  }

  if (msg.type === "offscreen_toggle") {
    (async () => {
      try {
        if (audio.src) {
          if (audio.paused) await audio.play();
          else audio.pause();
        }
      } catch (_) {}
      broadcast(true);
      sendResponse(snapshot());
    })();
    return true;
  }

  if (msg.type === "offscreen_seek") {
    if (audio.src && Number.isFinite(msg.time)) {
      const dur = Number.isFinite(audio.duration) ? audio.duration : 0;
      audio.currentTime = Math.max(0, dur > 0 ? Math.min(msg.time, dur) : msg.time);
    }
    broadcast(true);
    sendResponse(snapshot());
    return;
  }

  if (msg.type === "offscreen_set_volume") {
    const v = Math.max(0, Math.min(1, Number(msg.volume)));
    if (Number.isFinite(v)) {
      audio.volume = v;
      audio.muted = v === 0;
    }
    broadcast(true);
    sendResponse(snapshot());
    return;
  }

  if (msg.type === "offscreen_stop") {
    audio.pause();
    audio.removeAttribute("src");
    audio.load();
    state.id = null;
    state.title = "";
    state.streamUrl = "";
    state.error = null;
    broadcast(true);
    sendResponse(snapshot());
  }
});
