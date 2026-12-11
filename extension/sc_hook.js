(() => {
  if (window.__warpdlScHookInstalled) return;
  window.__warpdlScHookInstalled = true;

  function saveAuth(auth) {
    if (!auth || typeof auth !== "string") return;
    if (!auth.startsWith("OAuth ")) return;
    if (window.__warpdlScAuth === auth) return;
    window.__warpdlScAuth = auth;
    const apply = () => {
      if (document.documentElement) {
        document.documentElement.dataset.warpdlScAuth = auth;
      }
    };
    if (document.documentElement) apply();
    else document.addEventListener("DOMContentLoaded", apply, { once: true });
  }

  function saveCid(cid) {
    if (!cid || typeof cid !== "string") return;
    if (window.__warpdlScCid === cid) return;
    window.__warpdlScCid = cid;
    const apply = () => {
      if (document.documentElement) {
        document.documentElement.dataset.warpdlScCid = cid;
        window.dispatchEvent(new CustomEvent("warpdl-sc-cid-ready", { detail: cid }));
      }
    };
    if (document.documentElement) {
      apply();
    } else {
      document.addEventListener("DOMContentLoaded", apply, { once: true });
    }
  }

  function extractCidFromUrl(raw) {
    if (!raw || typeof raw !== "string") return null;
    const match = raw.match(/[?&]client_id=([a-zA-Z0-9]{16,64})/);
    return match ? match[1] : null;
  }

  const origFetch = window.fetch;
  if (typeof origFetch === "function") {
    window.fetch = function (...args) {
      try {
        const input = args[0];
        const init = args[1];
        const url = typeof input === "string" ? input : (input && input.url) || "";
        const cid = extractCidFromUrl(url);
        if (cid) saveCid(cid);
        if (url.includes("soundcloud.com")) {
          const h = (init && init.headers) || (input && input.headers);
          if (h) {
            const auth = typeof h.get === "function" ? h.get("Authorization") || h.get("authorization") : h.Authorization || h.authorization;
            if (auth) saveAuth(auth);
          }
        }
      } catch (_) {}
      return origFetch.apply(this, args);
    };
  }

  const origOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    try {
      const sUrl = typeof url === "string" ? url : String(url || "");
      const cid = extractCidFromUrl(sUrl);
      if (cid) saveCid(cid);
      this.__warpdlScReq = sUrl.includes("soundcloud.com");
    } catch (_) {}
    return origOpen.call(this, method, url, ...rest);
  };

  const origSetHeader = XMLHttpRequest.prototype.setRequestHeader;
  XMLHttpRequest.prototype.setRequestHeader = function (name, value) {
    try {
      if (this.__warpdlScReq && typeof name === "string" && name.toLowerCase() === "authorization") {
        saveAuth(value);
      }
    } catch (_) {}
    return origSetHeader.call(this, name, value);
  };

  async function scanForCid() {
    if (window.__warpdlScCid) {
      saveCid(window.__warpdlScCid);
      return;
    }
    try {
      if (Array.isArray(window.__sc_hydration)) {
        for (const entry of window.__sc_hydration) {
          if (entry && entry.hydratable === "apiClient" && entry.data && typeof entry.data.id === "string") {
            saveCid(entry.data.id);
            return;
          }
        }
      }
    } catch (_) {}
    try {
      const entries = performance.getEntriesByType("resource") || [];
      for (let i = entries.length - 1; i >= 0; i--) {
        const cid = extractCidFromUrl(entries[i].name);
        if (cid) {
          saveCid(cid);
          return;
        }
      }
    } catch (_) {}

    try {
      const scripts = Array.from(document.querySelectorAll("script[src]"))
        .map((s) => s.src)
        .filter((src) => src.includes("sndcdn.com/assets/") || src.includes("soundcloud.com"))
        .slice(-8);

      for (const src of scripts.reverse()) {
        try {
          const resp = await origFetch(src);
          if (!resp.ok) continue;
          const text = await resp.text();
          const m =
            text.match(/client_id\s*:\s*["']([a-zA-Z0-9]{32})["']/) ||
            text.match(/["']client_id=([a-zA-Z0-9]{32})["']/);
          if (m && m[1]) {
            saveCid(m[1]);
            return;
          }
        } catch (_) {}
      }
    } catch (_) {}
  }

  window.addEventListener("warpdl-need-sc-cid", () => {
    scanForCid();
  });

  try {
    if (Array.isArray(window.__sc_hydration)) {
      for (const entry of window.__sc_hydration) {
        if (entry && entry.hydratable === "apiClient" && entry.data && typeof entry.data.id === "string") {
          saveCid(entry.data.id);
          break;
        }
      }
    }
  } catch (_) {}
})();
