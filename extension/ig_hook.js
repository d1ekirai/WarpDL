(() => {
  if (window.__warpdlIgHookInstalled) return;
  window.__warpdlIgHookInstalled = true;

  const itemByCode = new Map();
  const itemById = new Map();

  function cleanText(s) {
    return String(s || "")
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
  }

  function inferImageExt(url) {
    const low = String(url || "").split("?")[0].toLowerCase();
    if (low.endsWith(".png")) return "png";
    if (low.endsWith(".webp")) return "webp";
    return "jpg";
  }

  function pickBestVideoUrl(node) {
    if (!node || typeof node !== "object") return null;
    if (Array.isArray(node.video_versions) && node.video_versions.length > 0) {
      const sorted = node.video_versions
        .filter((v) => v && typeof v.url === "string" && v.url.startsWith("http"))
        .slice()
        .sort((a, b) => {
          const areaA = (Number(a.width) || 0) * (Number(a.height) || 0);
          const areaB = (Number(b.width) || 0) * (Number(b.height) || 0);
          return areaB - areaA || (Number(b.type) || 0) - (Number(a.type) || 0);
        });
      if (sorted.length > 0) {
        return {
          url: sorted[0].url,
          width: Number(sorted[0].width) || 0,
          height: Number(sorted[0].height) || 0
        };
      }
    }
    if (typeof node.video_url === "string" && node.video_url.startsWith("http")) {
      const dims = node.dimensions || {};
      return {
        url: node.video_url,
        width: Number(dims.width) || 0,
        height: Number(dims.height) || 0
      };
    }
    return null;
  }

  function pickBestImageUrl(node) {
    if (!node || typeof node !== "object") return null;
    const candidates =
      node.image_versions2 && Array.isArray(node.image_versions2.candidates)
        ? node.image_versions2.candidates
        : null;
    if (candidates && candidates.length > 0) {
      const sorted = candidates
        .filter((c) => c && typeof c.url === "string" && c.url.startsWith("http"))
        .slice()
        .sort((a, b) => {
          const areaA = (Number(a.width) || 0) * (Number(a.height) || 0);
          const areaB = (Number(b.width) || 0) * (Number(b.height) || 0);
          return areaB - areaA;
        });
      if (sorted.length > 0) {
        return {
          url: sorted[0].url,
          width: Number(sorted[0].width) || 0,
          height: Number(sorted[0].height) || 0
        };
      }
    }
    if (Array.isArray(node.display_resources) && node.display_resources.length > 0) {
      const sorted = node.display_resources
        .filter((r) => r && typeof r.src === "string" && r.src.startsWith("http"))
        .slice()
        .sort((a, b) => (Number(b.config_width) || 0) - (Number(a.config_width) || 0));
      if (sorted.length > 0) {
        return {
          url: sorted[0].src,
          width: Number(sorted[0].config_width) || 0,
          height: Number(sorted[0].config_height) || 0
        };
      }
    }
    if (typeof node.display_url === "string" && node.display_url.startsWith("http")) {
      const dims = node.dimensions || {};
      return {
        url: node.display_url,
        width: Number(dims.width) || 0,
        height: Number(dims.height) || 0
      };
    }
    return null;
  }

  function extractSingleSlide(slide, baseName, index) {
    if (!slide || typeof slide !== "object") return null;
    const suffix = index !== null ? `_${String(index + 1).padStart(2, "0")}` : "";
    const vid = pickBestVideoUrl(slide);
    if (vid) {
      return {
        kind: "video",
        url: vid.url,
        width: vid.width,
        height: vid.height,
        ext: "mp4",
        filename: `${baseName}${suffix}.mp4`
      };
    }
    const img = pickBestImageUrl(slide);
    if (img) {
      const ext = inferImageExt(img.url);
      return {
        kind: "image",
        url: img.url,
        width: img.width,
        height: img.height,
        ext,
        filename: `${baseName}${suffix}.${ext}`
      };
    }
    return null;
  }

  function extractIgMedia(node) {
    if (!node || typeof node !== "object") return null;
    const code = typeof node.code === "string"
      ? node.code.trim()
      : typeof node.shortcode === "string"
        ? node.shortcode.trim()
        : "";
    const rawId = node.pk != null ? String(node.pk) : node.id != null ? String(node.id) : "";
    const id = rawId.split("_")[0];
    if (!code && !/^\d{6,}$/.test(id)) return null;

    const hasMediaFields = Boolean(
      node.video_versions ||
      node.video_url ||
      node.image_versions2 ||
      node.display_url ||
      node.carousel_media ||
      node.edge_sidecar_to_children
    );
    if (!hasMediaFields) return null;

    const author = cleanText(
      (node.user && node.user.username) ||
      (node.owner && node.owner.username) ||
      ""
    ).replace(/^@+/, "");

    const rawCap =
      (node.caption && typeof node.caption.text === "string" && node.caption.text) ||
      (node.edge_media_to_caption &&
        Array.isArray(node.edge_media_to_caption.edges) &&
        node.edge_media_to_caption.edges[0] &&
        node.edge_media_to_caption.edges[0].node &&
        node.edge_media_to_caption.edges[0].node.text) ||
      "";
    const shortDesc = cleanText(rawCap).slice(0, 56).trim();
    const tag = code || id;
    const prefix = author ? `ig_@${author}` : "ig";
    const baseName = cleanText(shortDesc ? `${prefix} - ${shortDesc} [${tag}]` : `${prefix} - ${tag}`) || `ig_${tag}`;

    const rawCarousel = Array.isArray(node.carousel_media)
      ? node.carousel_media
      : node.edge_sidecar_to_children && Array.isArray(node.edge_sidecar_to_children.edges)
        ? node.edge_sidecar_to_children.edges.map((e) => e && e.node).filter(Boolean)
        : null;

    const items = [];
    if (rawCarousel && rawCarousel.length > 0) {
      for (let i = 0; i < rawCarousel.length; i += 1) {
        const entry = extractSingleSlide(rawCarousel[i], baseName, i);
        if (entry) items.push(entry);
      }
    } else {
      const single = extractSingleSlide(node, baseName, null);
      if (single) items.push(single);
    }

    if (items.length === 0) return null;

    const score =
      items.length * 10_000_000 +
      (items[0].kind === "video" ? 1_000_000 : 0) +
      (items[0].width || 0) * (items[0].height || 0);

    return {
      id: id || code,
      code,
      author,
      desc: String(rawCap || "").replace(/\s+/g, " ").trim(),
      isCarousel: items.length > 1,
      items,
      kind: items[0].kind,
      url: items[0].url,
      filename: items[0].filename,
      score
    };
  }

  function cacheRecord(rec) {
    if (!rec) return;
    if (rec.code) {
      const prev = itemByCode.get(rec.code);
      if (!prev || rec.score >= prev.score) itemByCode.set(rec.code, rec);
    }
    if (rec.id) {
      const prev = itemById.get(rec.id);
      if (!prev || rec.score >= prev.score) itemById.set(rec.id, rec);
    }
  }

  function scanObject(root) {
    if (!root || typeof root !== "object") return;
    const seen = new Set();
    function walk(node, depth) {
      if (!node || typeof node !== "object" || depth > 16 || seen.has(node)) return;
      seen.add(node);
      if (Array.isArray(node)) {
        for (const el of node) walk(el, depth + 1);
        return;
      }
      if (
        (typeof node.code === "string" || typeof node.shortcode === "string" || node.pk != null || node.id != null) &&
        (node.video_versions || node.video_url || node.carousel_media || node.edge_sidecar_to_children || node.image_versions2 || node.display_url)
      ) {
        cacheRecord(extractIgMedia(node));
      }
      for (const k of Object.keys(node)) {
        const v = node[k];
        if (v && typeof v === "object") walk(v, depth + 1);
      }
    }
    walk(root, 0);
  }

  function scanScriptTags() {
    const scripts = document.querySelectorAll('script[type="application/json"], script[data-sjs]');
    for (const s of scripts) {
      const txt = s.textContent;
      if (!txt || txt.length < 40) continue;
      if (!txt.includes("video_versions") && !txt.includes("image_versions2") && !txt.includes("shortcode_media") && !txt.includes("carousel_media")) {
        continue;
      }
      try {
        scanObject(JSON.parse(txt));
      } catch (_) {}
    }
  }

  function scanHtmlForJson(html) {
    if (!html || typeof html !== "string") return;
    const re = /<script[^>]+type=["']application\/json["'][^>]*>([\s\S]*?)<\/script>/gi;
    let m;
    while ((m = re.exec(html)) !== null) {
      const body = m[1];
      if (!body || (!body.includes("video_versions") && !body.includes("image_versions2") && !body.includes("shortcode_media"))) {
        continue;
      }
      try {
        scanObject(JSON.parse(body));
      } catch (_) {}
    }
  }

  function shouldInspectIgUrl(url) {
    if (!url || typeof url !== "string") return false;
    return (
      url.includes("/graphql") ||
      url.includes("/api/v1/") ||
      url.includes("__a=1")
    );
  }

  const origFetch = window.fetch;
  if (typeof origFetch === "function") {
    window.fetch = async function (...args) {
      const resp = await origFetch.apply(this, args);
      try {
        const input = args[0];
        const url = typeof input === "string" ? input : (input && input.url) || "";
        const ct = (resp && resp.headers && resp.headers.get("content-type")) || "";
        if (shouldInspectIgUrl(url) && ct.toLowerCase().includes("json")) {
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
      if (shouldInspectIgUrl(sUrl)) {
        this.addEventListener("load", function () {
          try {
            if (this.responseType === "json" && this.response && typeof this.response === "object") {
              scanObject(this.response);
            } else if (
              (!this.responseType || this.responseType === "text") &&
              typeof this.responseText === "string" &&
              this.responseText.trimStart().startsWith("{")
            ) {
              scanObject(JSON.parse(this.responseText));
            }
          } catch (_) {}
        });
      }
    } catch (_) {}
    return origOpen.call(this, method, url, ...rest);
  };

  async function resolveOnDemand(code, postUrl) {
    if (code && itemByCode.has(code)) return itemByCode.get(code);
    scanScriptTags();
    if (code && itemByCode.has(code)) return itemByCode.get(code);

    if (code) {
      try {
        const r = await origFetch.call(window, `https://www.instagram.com/p/${code}/?__a=1&__d=dis`, {
          credentials: "include",
          headers: { "x-ig-app-id": "936619743392459" }
        });
        if (r && r.ok) {
          const j = await r.json();
          scanObject(j);
          if (itemByCode.has(code)) return itemByCode.get(code);
        }
      } catch (_) {}

      try {
        const target = postUrl || `https://www.instagram.com/p/${code}/`;
        const r2 = await origFetch.call(window, target, { credentials: "include" });
        if (r2 && r2.ok) {
          const html = await r2.text();
          scanHtmlForJson(html);
          if (itemByCode.has(code)) return itemByCode.get(code);
        }
      } catch (_) {}
    }

    return null;
  }

  window.addEventListener("warpdl-ig-req", async (ev) => {
    const detail = ev && ev.detail;
    if (!detail || !detail.reqId) return;
    scanScriptTags();

    let item = null;
    if (detail.code && itemByCode.has(detail.code)) {
      item = itemByCode.get(detail.code);
    } else if (detail.mediaId && itemById.has(String(detail.mediaId))) {
      item = itemById.get(String(detail.mediaId));
    } else if (detail.code) {
      item = await resolveOnDemand(detail.code, detail.postUrl);
    }

    window.dispatchEvent(
      new CustomEvent("warpdl-ig-res", {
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
