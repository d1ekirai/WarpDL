(() => {
  if (window.__warpdlXHookInstalled) return;
  window.__warpdlXHookInstalled = true;

  const tweetCache = new Map();

  function cleanText(s) {
    return String(s || "")
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
  }

  function extractTweetMedia(tweetObj) {
    if (!tweetObj || typeof tweetObj !== "object") return null;
    const core = tweetObj.tweet && typeof tweetObj.tweet === "object" ? tweetObj.tweet : tweetObj;
    const legacy = core.legacy;
    if (!legacy || typeof legacy !== "object") return null;

    const id = String(core.rest_id || legacy.id_str || "").trim();
    if (!id || !/^\d{6,24}$/.test(id)) return null;

    const extMedia =
      (legacy.extended_entities && Array.isArray(legacy.extended_entities.media) && legacy.extended_entities.media) ||
      (legacy.entities && Array.isArray(legacy.entities.media) && legacy.entities.media) ||
      [];
    if (extMedia.length === 0) return null;

    const userRes = core.core && core.core.user_results && core.core.user_results.result;
    const screenName = cleanText(
      (userRes && userRes.core && userRes.core.screen_name) ||
      (userRes && userRes.legacy && userRes.legacy.screen_name) ||
      ""
    ).replace(/^@+/, "");

    const rawText = String(
      (core.note_tweet &&
        core.note_tweet.note_tweet_results &&
        core.note_tweet.note_tweet_results.result &&
        core.note_tweet.note_tweet_results.result.text) ||
      legacy.full_text ||
      ""
    )
      .replace(/https:\/\/t\.co\/\S+/g, "")
      .replace(/\s+/g, " ")
      .trim();

    const shortDesc = cleanText(rawText).slice(0, 56).trim();
    const prefix = screenName ? `x_@${screenName}` : "x";
    const baseName = cleanText(shortDesc ? `${prefix} - ${shortDesc} [${id}]` : `${prefix} - ${id}`) || `x_${id}`;

    const items = [];
    for (let i = 0; i < extMedia.length; i += 1) {
      const m = extMedia[i];
      if (!m || typeof m !== "object") continue;
      const suffix = extMedia.length > 1 ? `_${String(i + 1).padStart(2, "0")}` : "";

      if (m.type === "video" || m.type === "animated_gif") {
        const variants = m.video_info && Array.isArray(m.video_info.variants) ? m.video_info.variants : [];
        const mp4s = variants
          .filter((v) => v && typeof v.url === "string" && v.url.startsWith("http") && String(v.content_type || "").includes("mp4"))
          .slice()
          .sort((a, b) => (Number(b.bitrate) || 0) - (Number(a.bitrate) || 0));
        const picked =
          (mp4s[0] && mp4s[0].url) ||
          (variants.find((v) => v && typeof v.url === "string" && v.url.startsWith("http")) || {}).url;
        if (picked) {
          const ext = picked.split("?")[0].toLowerCase().endsWith(".m3u8") ? "mp4" : "mp4";
          items.push({
            kind: "video",
            url: picked,
            bitrate: mp4s[0] ? Number(mp4s[0].bitrate) || 0 : 0,
            ext,
            filename: `${baseName}${suffix}.${ext}`
          });
        }
      } else if (m.type === "photo" && typeof m.media_url_https === "string" && m.media_url_https.startsWith("http")) {
        const rawPhoto = m.media_url_https;
        let origUrl = rawPhoto;
        let ext = "jpg";
        try {
          const u = new URL(rawPhoto);
          const cleanPath = u.pathname.toLowerCase();
          if (cleanPath.endsWith(".png")) ext = "png";
          else if (cleanPath.endsWith(".webp")) ext = "webp";
          if (!u.searchParams.has("format")) u.searchParams.set("format", ext);
          u.searchParams.set("name", "orig");
          origUrl = u.toString();
        } catch (_) {}
        items.push({
          kind: "image",
          url: origUrl,
          ext,
          filename: `${baseName}${suffix}.${ext}`
        });
      }
    }

    if (items.length === 0) return null;

    return {
      id,
      author: screenName,
      desc: rawText,
      isCarousel: items.length > 1,
      items,
      kind: items[0].kind,
      url: items[0].url,
      filename: items[0].filename
    };
  }

  function scanObject(root) {
    if (!root || typeof root !== "object") return;
    const seen = new Set();
    function walk(node, depth) {
      if (!node || typeof node !== "object" || depth > 20 || seen.has(node)) return;
      seen.add(node);
      if (Array.isArray(node)) {
        for (const el of node) walk(el, depth + 1);
        return;
      }
      if ((node.rest_id || (node.tweet && node.tweet.rest_id)) && (node.legacy || (node.tweet && node.tweet.legacy))) {
        const rec = extractTweetMedia(node);
        if (rec) tweetCache.set(rec.id, rec);
      }
      for (const k of Object.keys(node)) {
        const v = node[k];
        if (v && typeof v === "object") walk(v, depth + 1);
      }
    }
    walk(root, 0);
  }

  function shouldInspectXUrl(url) {
    if (!url || typeof url !== "string") return false;
    return url.includes("/i/api/") || url.includes("/graphql/") || url.includes("api.x.com") || url.includes("api.twitter.com");
  }

  const origFetch = window.fetch;
  if (typeof origFetch === "function") {
    window.fetch = async function (...args) {
      const resp = await origFetch.apply(this, args);
      try {
        const input = args[0];
        const url = typeof input === "string" ? input : (input && input.url) || "";
        const ct = (resp && resp.headers && resp.headers.get("content-type")) || "";
        if (shouldInspectXUrl(url) && ct.toLowerCase().includes("json")) {
          const clone = resp.clone();
          clone.json().then((json) => scanObject(json)).catch(() => {});
        }
      } catch (_) {}
      return resp;
    };
  }

  const origOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    try {
      const sUrl = typeof url === "string" ? url : String(url || "");
      if (shouldInspectXUrl(sUrl)) {
        this.addEventListener("load", function () {
          try {
            if (this.responseType === "json" && this.response && typeof this.response === "object") {
              scanObject(this.response);
            } else if (
              (!this.responseType || this.responseType === "text") &&
              typeof this.responseText === "string" &&
              (this.responseText.trimStart().startsWith("{") || this.responseText.trimStart().startsWith("["))
            ) {
              scanObject(JSON.parse(this.responseText));
            }
          } catch (_) {}
        });
      }
    } catch (_) {}
    return origOpen.call(this, method, url, ...rest);
  };

  window.addEventListener("warpdl-x-req", (ev) => {
    const detail = ev && ev.detail;
    if (!detail || !detail.reqId) return;
    const item = detail.tweetId ? tweetCache.get(String(detail.tweetId)) || null : null;
    window.dispatchEvent(
      new CustomEvent("warpdl-x-res", {
        detail: { reqId: detail.reqId, item }
      })
    );
  });
})();
