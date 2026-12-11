(() => {
  if (window.__warpdlTtHookInstalled) return;
  window.__warpdlTtHookInstalled = true;

  const itemCache = new Map();

  function cleanText(s) {
    return String(s || "")
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
  }

  function pickUrl(list) {
    if (!Array.isArray(list)) return null;
    const valid = list.filter((u) => typeof u === "string" && (u.startsWith("https://") || u.startsWith("http://")));
    if (!valid.length) return null;
    return (
      valid.find((u) => !u.includes("/aweme/v1/play/") && u.startsWith("https://")) ||
      valid.find((u) => u.startsWith("https://")) ||
      valid[0]
    );
  }

  function parseTtRes(pa, gear, ratio) {
    if (pa && typeof pa === "object") {
      const w = Number(pa.Width || pa.width || 0) || 0;
      const h = Number(pa.Height || pa.height || 0) || 0;
      if (w > 0 && h > 0) return Math.min(w, h);
    }
    if (gear) {
      const m = String(gear).match(/(?:^|_)(\d{3,4})(?:_|$)/);
      if (m) return Number(m[1]) || 0;
    }
    if (ratio) {
      const m = String(ratio).match(/(\d{3,4})/);
      if (m) return Number(m[1]) || 0;
    }
    return 0;
  }

  function scoreTtCandidate(res, gear, bitrate, size, isAvc) {
    const isLowest = /^(?:lowest|adapt_lowest|lower)_/i.test(String(gear || ""));
    return (
      (res || 0) * 1_000_000_000 +
      (isLowest ? 0 : 100_000_000) +
      Math.min(Math.round((bitrate || 0) / 1000), 9_999_999) * 10 +
      (isAvc ? 1 : 0) +
      Math.min(Math.round((size || 0) / 1_000_000), 99) / 100
    );
  }

  function extractItem(item) {
    if (!item || typeof item !== "object") return null;
    const id = String(item.id || item.aweme_id || "").trim();
    if (!id || !/^\d{6,24}$/.test(id)) return null;

    let author = "";
    if (typeof item.author === "string") author = item.author;
    else if (item.author && typeof item.author === "object") {
      author = item.author.uniqueId || item.author.unique_id || item.author.nickname || "";
    }
    author = cleanText(author).replace(/^@+/, "");

    const rawDesc = String(item.desc || "").replace(/\s+/g, " ").trim();
    const shortDesc = cleanText(rawDesc).slice(0, 64).trim();
    const prefix = author ? `@${author}` : "tiktok";
    const base = shortDesc ? `${prefix} - ${shortDesc} [${id}]` : `${prefix} - ${id}`;

    if (item.video && typeof item.video === "object") {
      const brList = Array.isArray(item.video.bitrateInfo)
        ? item.video.bitrateInfo
        : Array.isArray(item.video.bit_rate)
          ? item.video.bit_rate
          : [];
      const cands = [];
      for (const entry of brList) {
        if (!entry || typeof entry !== "object") continue;
        const pa = entry.PlayAddr || entry.play_addr || null;
        const urls = pa ? (pa.UrlList || pa.url_list || (typeof pa === "string" ? [pa] : [])) : [];
        const picked = pickUrl(urls);
        if (!picked) continue;
        const codec = String(entry.CodecType || entry.codec_type || "").toLowerCase();
        const isAvc = codec.includes("h264") || codec.includes("avc");
        const bitrate = Number(entry.Bitrate || entry.bit_rate || 0) || 0;
        const size = Number((pa && (pa.DataSize || pa.data_size)) || 0) || 0;
        const quality = String(entry.GearName || entry.gear_name || "");
        const res = parseTtRes(pa, quality, null);
        cands.push({
          url: picked,
          size,
          quality,
          res,
          score: scoreTtCandidate(res, quality, bitrate, size, isAvc)
        });
      }

      const rawPlay = item.video.playAddr || item.video.play_addr || item.video.PlayAddrStruct || null;
      const fallbackUrl = typeof rawPlay === "string"
        ? rawPlay
        : rawPlay && typeof rawPlay === "object"
          ? pickUrl(rawPlay.UrlList || rawPlay.url_list || [])
          : null;
      if (fallbackUrl && fallbackUrl.startsWith("http")) {
        const paObj = rawPlay && typeof rawPlay === "object" ? rawPlay : null;
        const fSize = Number((paObj && (paObj.DataSize || paObj.data_size)) || item.video.size || 0) || 0;
        const fRatio = String(item.video.ratio || "");
        const fRes = parseTtRes(paObj, null, fRatio);
        cands.push({
          url: fallbackUrl,
          size: fSize,
          quality: fRatio || (fRes ? `${fRes}p` : ""),
          res: fRes,
          score: scoreTtCandidate(fRes, "lowest_", Number(item.video.bitrate || 0) || 0, fSize, false)
        });
      }

      if (cands.length > 0) {
        cands.sort((a, b) => b.score - a.score || b.size - a.size);
        const vCoverRaw = item.video && (item.video.originCover || item.video.cover || item.video.dynamicCover);
        const coverUrl = typeof vCoverRaw === "string"
          ? vCoverRaw
          : (vCoverRaw && Array.isArray(vCoverRaw.urlList) ? vCoverRaw.urlList[0] : null);
        return {
          id,
          author,
          desc: rawDesc,
          url: cands[0].url,
          size: cands[0].size,
          quality: cands[0].quality,
          score: cands[0].score,
          isAudioOnly: false,
          coverUrl: coverUrl || null,
          metaTitle: rawDesc || cleanText(base) || null,
          metaArtist: author ? `@${author}` : null,
          filename: `${cleanText(base) || `tiktok_${id}`}.mp4`
        };
      }
    }

    if (item.imagePost && typeof item.imagePost === "object") {
      const rawImgs = Array.isArray(item.imagePost.images) ? item.imagePost.images : [];
      const cleanBase = cleanText(base) || `tiktok_${id}`;
      const images = [];
      for (let idx = 0; idx < rawImgs.length; idx += 1) {
        const entry = rawImgs[idx];
        if (!entry || typeof entry !== "object") continue;
        const imgObj = entry.imageURL || entry.imageUrl || entry.image_url || entry.displayImage || entry;
        const urlList = Array.isArray(imgObj && imgObj.urlList)
          ? imgObj.urlList
          : Array.isArray(imgObj && imgObj.url_list)
            ? imgObj.url_list
            : [];
        const picked =
          urlList.find((u) => typeof u === "string" && u.startsWith("https://") && !u.toLowerCase().includes(".webp")) ||
          urlList.find((u) => typeof u === "string" && u.startsWith("https://")) ||
          urlList.find((u) => typeof u === "string" && u.startsWith("http://"));
        if (!picked) continue;
        const low = picked.split("?")[0].toLowerCase();
        const ext = low.endsWith(".webp") ? "webp" : low.endsWith(".png") ? "png" : "jpg";
        const num = String(images.length + 1).padStart(2, "0");
        images.push({
          url: picked,
          ext,
          filename: `${cleanBase}_slide_${num}.${ext}`
        });
      }
      const musicUrl =
        item.music && typeof item.music.playUrl === "string" && item.music.playUrl.startsWith("http")
          ? item.music.playUrl
          : null;
      if (images.length > 0 || musicUrl) {
        return {
          id,
          author,
          desc: rawDesc,
          url: musicUrl || images[0].url,
          size: 0,
          quality: images.length > 0 ? `${images.length} фото` : "audio",
          score: 0,
          isAudioOnly: !images.length,
          isSlideshow: images.length > 0,
          images,
          audioUrl: musicUrl,
          audioFilename: musicUrl ? `${cleanBase}.mp3` : null,
          filename: musicUrl ? `${cleanBase}.mp3` : images[0].filename
        };
      }
    }
    return null;
  }

  function scanObject(root) {
    if (!root || typeof root !== "object") return;
    const seen = new Set();
    function walk(node, depth) {
      if (!node || typeof node !== "object" || depth > 12 || seen.has(node)) return;
      seen.add(node);
      if (Array.isArray(node)) {
        for (const el of node) walk(el, depth + 1);
        return;
      }
      if ((node.id || node.aweme_id) && (node.video || node.imagePost)) {
        const rec = extractItem(node);
        if (rec) {
          const prev = itemCache.get(rec.id);
          if (!prev || (rec.score || 0) >= (prev.score || 0)) {
            itemCache.set(rec.id, rec);
          }
        }
      }
      for (const k of Object.keys(node)) {
        const v = node[k];
        if (v && typeof v === "object") walk(v, depth + 1);
      }
    }
    walk(root, 0);
  }

  function scanScriptTags() {
    for (const id of ["__UNIVERSAL_DATA_FOR_REHYDRATION__", "SIGI_STATE"]) {
      const el = document.getElementById(id);
      if (el && el.textContent) {
        try {
          scanObject(JSON.parse(el.textContent));
        } catch (_) {}
      }
    }
  }

  function shouldInspectTikTokUrl(url) {
    if (!url || typeof url !== "string") return false;
    return url.includes("/api/") || url.includes("/tiktok/");
  }

  const origFetch = window.fetch;
  if (typeof origFetch === "function") {
    window.fetch = async function (...args) {
      const resp = await origFetch.apply(this, args);
      try {
        const input = args[0];
        const url = typeof input === "string" ? input : (input && input.url) || "";
        const ct = (resp && resp.headers && resp.headers.get("content-type")) || "";
        if (shouldInspectTikTokUrl(url) && ct.toLowerCase().includes("json")) {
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
      if (shouldInspectTikTokUrl(sUrl)) {
        this.addEventListener("load", function () {
          try {
            if (this.responseType === "json" && this.response && typeof this.response === "object") {
              scanObject(this.response);
            } else if (
              (!this.responseType || this.responseType === "text") &&
              typeof this.responseText === "string" &&
              this.responseText.startsWith("{")
            ) {
              scanObject(JSON.parse(this.responseText));
            }
          } catch (_) {}
        });
      }
    } catch (_) {}
    return origOpen.call(this, method, url, ...rest);
  };

  window.addEventListener("warpdl-tt-req", (ev) => {
    const detail = ev && ev.detail;
    if (!detail || !detail.reqId) return;
    scanScriptTags();
    let item = detail.videoId ? itemCache.get(String(detail.videoId)) || null : null;
    if (!item && detail.srcUrl) {
      for (const cand of itemCache.values()) {
        if (cand.url === detail.srcUrl) {
          item = cand;
          break;
        }
      }
    }
    window.dispatchEvent(
      new CustomEvent("warpdl-tt-res", {
        detail: { reqId: detail.reqId, item }
      })
    );
  });

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", scanScriptTags, { once: true });
  } else {
    scanScriptTags();
  }
})();
