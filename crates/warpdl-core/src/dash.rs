//! Lightweight MPEG-DASH (`.mpd`) manifest parser for VOD streams.

use reqwest::Url;

#[derive(Debug, Clone)]
pub(crate) struct StreamSegment {
    pub url: String,
    pub byte_range: Option<(u64, u64)>,
    pub duration_secs: f64,
    pub is_init: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct DashPlan {
    pub video: Vec<StreamSegment>,
    pub audio: Vec<StreamSegment>,
    pub has_init_segments: bool,
}

#[derive(Debug, Clone)]
struct XmlNode {
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<XmlNode>,
}

impl XmlNode {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
        self.children
            .iter()
            .filter(move |c| c.tag.eq_ignore_ascii_case(name))
    }

    fn first_child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.tag.eq_ignore_ascii_case(name))
    }
}

fn decode_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after.find(';') {
            let entity = &after[1..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn parse_attrs(raw: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let k_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let key = raw[k_start..i].trim();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        let val = if quote == b'"' || quote == b'\'' {
            i += 1;
            let v_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let s = &raw[v_start..i];
            if i < bytes.len() {
                i += 1;
            }
            s
        } else {
            let v_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            &raw[v_start..i]
        };
        if !key.is_empty() {
            let local_key = key.rsplit(':').next().unwrap_or(key).to_string();
            attrs.push((local_key, decode_xml_entities(val)));
        }
    }
    attrs
}

fn parse_xml_nodes(xml_raw: &str) -> Vec<XmlNode> {
    let cleaned = strip_xml_comments(xml_raw);
    let mut stack: Vec<XmlNode> = vec![XmlNode {
        tag: "__root".to_string(),
        attrs: Vec::new(),
        text: String::new(),
        children: Vec::new(),
    }];

    let mut rest = cleaned.as_str();
    while let Some(lt) = rest.find('<') {
        let text_chunk = &rest[..lt];
        if !text_chunk.trim().is_empty() {
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&decode_xml_entities(text_chunk.trim()));
            }
        }
        let after_lt = &rest[lt + 1..];
        if let Some(cdata_rest) = after_lt.strip_prefix("![CDATA[") {
            if let Some(end) = cdata_rest.find("]]>") {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(cdata_rest[..end].trim());
                }
                rest = &cdata_rest[end + 3..];
                continue;
            }
        }
        let Some(gt) = after_lt.find('>') else {
            break;
        };
        let inside = after_lt[..gt].trim();
        rest = &after_lt[gt + 1..];

        if inside.is_empty() || inside.starts_with('?') || inside.starts_with('!') {
            continue;
        }
        if let Some(close_name) = inside.strip_prefix('/') {
            let local = close_name.trim().rsplit(':').next().unwrap_or("").trim();
            if stack.len() > 1
                && stack
                    .last()
                    .map(|n| n.tag.eq_ignore_ascii_case(local))
                    .unwrap_or(false)
            {
                let finished = stack.pop().unwrap();
                stack.last_mut().unwrap().children.push(finished);
            }
            continue;
        }

        let self_closing = inside.ends_with('/');
        let body = if self_closing {
            inside[..inside.len() - 1].trim()
        } else {
            inside
        };
        let mut split_idx = body.len();
        for (idx, ch) in body.char_indices() {
            if ch.is_whitespace() {
                split_idx = idx;
                break;
            }
        }
        let raw_tag = &body[..split_idx];
        let tag = raw_tag.rsplit(':').next().unwrap_or(raw_tag).to_string();
        let attrs = if split_idx < body.len() {
            parse_attrs(&body[split_idx..])
        } else {
            Vec::new()
        };
        let node = XmlNode {
            tag,
            attrs,
            text: String::new(),
            children: Vec::new(),
        };
        if self_closing {
            stack.last_mut().unwrap().children.push(node);
        } else {
            stack.push(node);
        }
    }

    while stack.len() > 1 {
        let finished = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(finished);
    }
    stack.pop().map(|n| n.children).unwrap_or_default()
}

pub(crate) fn parse_iso_duration_secs(spec: &str) -> Option<f64> {
    let s = spec.trim();
    let rest = s.strip_prefix('P')?;
    let time_part = rest.split_once('T').map(|(_, t)| t).unwrap_or("");
    let date_part = rest.split_once('T').map(|(d, _)| d).unwrap_or(rest);

    let mut total = 0.0f64;
    let mut num = String::new();
    for ch in date_part.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            num.push(ch);
        } else {
            let v: f64 = num.parse().unwrap_or(0.0);
            num.clear();
            if ch == 'D' {
                total += v * 86400.0;
            }
        }
    }
    num.clear();
    for ch in time_part.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            num.push(ch);
        } else {
            let v: f64 = num.parse().unwrap_or(0.0);
            num.clear();
            match ch {
                'H' => total += v * 3600.0,
                'M' => total += v * 60.0,
                'S' => total += v,
                _ => {}
            }
        }
    }
    if total > 0.0 && total.is_finite() {
        Some(total)
    } else {
        None
    }
}

fn parse_byte_range(spec: &str) -> Option<(u64, u64)> {
    let (a, b) = spec.trim().split_once('-')?;
    let start = a.trim().parse::<u64>().ok()?;
    let end = b.trim().parse::<u64>().ok()?;
    if end >= start {
        Some((start, end))
    } else {
        None
    }
}

fn resolve_base_url(parent: &Url, node: &XmlNode) -> Url {
    if let Some(base_node) = node.first_child("BaseURL") {
        let raw = base_node.text.trim();
        if !raw.is_empty() {
            if let Ok(joined) = parent.join(raw) {
                return joined;
            }
        }
    }
    parent.clone()
}

fn expand_dash_template(
    template: &str,
    rep_id: &str,
    bandwidth: u64,
    number: u64,
    time: u64,
) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(dollar) = rest.find('$') {
        out.push_str(&rest[..dollar]);
        let after = &rest[dollar + 1..];
        let Some(end_dollar) = after.find('$') else {
            out.push('$');
            rest = after;
            break;
        };
        let token = &after[..end_dollar];
        if token.is_empty() {
            out.push('$');
        } else if token == "RepresentationID" {
            out.push_str(rep_id);
        } else if token == "Bandwidth" {
            out.push_str(&bandwidth.to_string());
        } else if let Some(val) = format_dash_numeric_token(token, "Number", number)
            .or_else(|| format_dash_numeric_token(token, "Time", time))
        {
            out.push_str(&val);
        } else {
            out.push('$');
            out.push_str(token);
            out.push('$');
        }
        rest = &after[end_dollar + 1..];
    }
    out.push_str(rest);
    out
}

fn format_dash_numeric_token(token: &str, name: &str, value: u64) -> Option<String> {
    if token == name {
        return Some(value.to_string());
    }
    let spec = token.strip_prefix(name)?;
    let fmt = spec.strip_prefix('%')?;
    let digits = fmt.strip_suffix('d')?.trim_start_matches('0');
    let width = digits.parse::<usize>().unwrap_or(0);
    if width > 0 {
        Some(format!("{value:0width$}"))
    } else {
        Some(value.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackKind {
    Video,
    Audio,
    Other,
}

fn classify_adaptation(aset: &XmlNode) -> TrackKind {
    let mut hints = String::new();
    for k in ["contentType", "mimeType", "codecs"] {
        if let Some(v) = aset.attr(k) {
            hints.push(' ');
            hints.push_str(v);
        }
    }
    for rep in aset.children_named("Representation") {
        for k in ["mimeType", "codecs"] {
            if let Some(v) = rep.attr(k) {
                hints.push(' ');
                hints.push_str(v);
            }
        }
    }
    let low = hints.to_ascii_lowercase();
    if low.contains("video")
        || low.contains("avc1")
        || low.contains("hev1")
        || low.contains("hvc1")
        || low.contains("vp09")
        || low.contains("av01")
    {
        TrackKind::Video
    } else if low.contains("audio") || low.contains("mp4a") || low.contains("opus") || low.contains("ec-3") {
        TrackKind::Audio
    } else {
        TrackKind::Other
    }
}

fn has_drm_protection(node: &XmlNode) -> bool {
    for cp in node.children_named("ContentProtection") {
        let scheme = cp.attr("schemeIdUri").unwrap_or("").to_ascii_lowercase();
        if scheme.contains("edef8ba9-79d6-4ace-a3c8-27dcd51d21ed")
            || scheme.contains("9a04f079-9840-4286-ab92-e65be0885f95")
            || scheme.contains("94ce86fb-07ff-4f43-adb8-93d2fa968ca2")
            || (scheme.contains("mp4protection") && cp.attr("value").map(|v| !v.eq_ignore_ascii_case("none")).unwrap_or(true))
        {
            return true;
        }
    }
    false
}

fn merge_segment_template<'a>(aset: Option<&'a XmlNode>, rep: Option<&'a XmlNode>) -> Option<XmlNode> {
    if aset.is_none() && rep.is_none() {
        return None;
    }
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut timeline: Option<XmlNode> = None;
    for src in [aset, rep].into_iter().flatten() {
        for (k, v) in &src.attrs {
            if let Some(existing) = attrs.iter_mut().find(|(ek, _)| ek.eq_ignore_ascii_case(k)) {
                existing.1 = v.clone();
            } else {
                attrs.push((k.clone(), v.clone()));
            }
        }
        if let Some(tl) = src.first_child("SegmentTimeline") {
            timeline = Some(tl.clone());
        }
    }
    Some(XmlNode {
        tag: "SegmentTemplate".to_string(),
        attrs,
        text: String::new(),
        children: timeline.into_iter().collect(),
    })
}

fn build_representation_segments(
    aset: &XmlNode,
    rep: &XmlNode,
    rep_base: &Url,
    period_dur_secs: Option<f64>,
) -> Result<(Vec<StreamSegment>, bool), String> {
    let rep_id = rep.attr("id").unwrap_or("");
    let bandwidth = rep.attr("bandwidth").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let mut segs = Vec::new();
    let mut has_init = false;

    if let Some(tmpl) = merge_segment_template(aset.first_child("SegmentTemplate"), rep.first_child("SegmentTemplate")) {
        let timescale = tmpl
            .attr("timescale")
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(1);
        let start_number = tmpl
            .attr("startNumber")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(1);

        if let Some(init_tmpl) = tmpl.attr("initialization") {
            let expanded = expand_dash_template(init_tmpl, rep_id, bandwidth, start_number, 0);
            if let Ok(joined) = rep_base.join(&expanded) {
                segs.push(StreamSegment {
                    url: joined.to_string(),
                    byte_range: None,
                    duration_secs: 0.0,
                    is_init: true,
                });
                has_init = true;
            }
        }

        let Some(media_tmpl) = tmpl.attr("media") else {
            return Err("DASH SegmentTemplate is missing the media attribute".to_string());
        };

        if let Some(timeline) = tmpl.first_child("SegmentTimeline") {
            let mut cur_time: u64 = 0;
            let mut cur_num: u64 = start_number;
            for s_node in timeline.children_named("S") {
                if let Some(t) = s_node.attr("t").and_then(|v| v.parse::<u64>().ok()) {
                    cur_time = t;
                }
                let Some(d) = s_node.attr("d").and_then(|v| v.parse::<u64>().ok()) else {
                    continue;
                };
                if d == 0 {
                    continue;
                }
                let repeat_raw = s_node
                    .attr("r")
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(0);
                let repeat = if repeat_raw < 0 {
                    // Open-ended VOD timeline entry: derive repeat count from presentation duration if known
                    if let Some(total_secs) = period_dur_secs {
                        let total_ticks = (total_secs * timescale as f64) as u64;
                        let rem_ticks = total_ticks.saturating_sub(cur_time);
                        (rem_ticks / d).saturating_sub(1).min(20_000) as usize
                    } else {
                        0
                    }
                } else {
                    (repeat_raw as usize).min(20_000)
                };
                let dur_secs = d as f64 / timescale as f64;
                for _ in 0..=repeat {
                    let expanded = expand_dash_template(media_tmpl, rep_id, bandwidth, cur_num, cur_time);
                    if let Ok(joined) = rep_base.join(&expanded) {
                        segs.push(StreamSegment {
                            url: joined.to_string(),
                            byte_range: None,
                            duration_secs: dur_secs,
                            is_init: false,
                        });
                    }
                    cur_time = cur_time.saturating_add(d);
                    cur_num = cur_num.saturating_add(1);
                }
            }
        } else if let Some(dur_ticks) = tmpl.attr("duration").and_then(|s| s.parse::<u64>().ok()).filter(|&d| d > 0) {
            let Some(total_secs) = period_dur_secs else {
                return Err("DASH stream duration is missing for SegmentTemplate".to_string());
            };
            let dur_secs = dur_ticks as f64 / timescale as f64;
            let count = ((total_secs / dur_secs).ceil().max(1.0) as usize).min(30_000);
            for idx in 0..count {
                let num = start_number + idx as u64;
                let time = (idx as u64).saturating_mul(dur_ticks);
                let expanded = expand_dash_template(media_tmpl, rep_id, bandwidth, num, time);
                if let Ok(joined) = rep_base.join(&expanded) {
                    segs.push(StreamSegment {
                        url: joined.to_string(),
                        byte_range: None,
                        duration_secs: dur_secs,
                        is_init: false,
                    });
                }
            }
        }
    } else if let Some(seg_list) = rep.first_child("SegmentList").or_else(|| aset.first_child("SegmentList")) {
        let timescale = seg_list
            .attr("timescale")
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(1);
        let seg_dur_secs = seg_list
            .attr("duration")
            .and_then(|s| s.parse::<u64>().ok())
            .map(|d| d as f64 / timescale as f64)
            .unwrap_or(0.0);

        if let Some(init) = seg_list.first_child("Initialization") {
            let init_url = init
                .attr("sourceURL")
                .and_then(|u| rep_base.join(u).ok())
                .unwrap_or_else(|| rep_base.clone());
            let br = init.attr("range").and_then(parse_byte_range);
            segs.push(StreamSegment {
                url: init_url.to_string(),
                byte_range: br,
                duration_secs: 0.0,
                is_init: true,
            });
            has_init = true;
        }

        for su in seg_list.children_named("SegmentURL") {
            let seg_url = su
                .attr("media")
                .and_then(|u| rep_base.join(u).ok())
                .unwrap_or_else(|| rep_base.clone());
            let br = su.attr("mediaRange").and_then(parse_byte_range);
            segs.push(StreamSegment {
                url: seg_url.to_string(),
                byte_range: br,
                duration_secs: seg_dur_secs,
                is_init: false,
            });
        }
    } else if rep.first_child("BaseURL").is_some() || aset.first_child("BaseURL").is_some() {
        segs.push(StreamSegment {
            url: rep_base.to_string(),
            byte_range: None,
            duration_secs: period_dur_secs.unwrap_or(0.0),
            is_init: false,
        });
        has_init = true;
    }

    if segs.is_empty() {
        return Err("Failed to extract segments from DASH manifest".to_string());
    }
    Ok((segs, has_init))
}

pub(crate) fn parse_dash_mpd(base_url: &Url, xml_text: &str) -> Result<DashPlan, String> {
    let nodes = parse_xml_nodes(xml_text);
    let mpd = nodes
        .iter()
        .find(|n| n.tag.eq_ignore_ascii_case("MPD"))
        .ok_or_else(|| "Invalid DASH manifest (.mpd): MPD tag not found".to_string())?;

    if mpd
        .attr("type")
        .map(|t| t.eq_ignore_ascii_case("dynamic"))
        .unwrap_or(false)
        && mpd.attr("mediaPresentationDuration").is_none()
    {
        return Err("Live DASH streams (type=dynamic) are not supported".to_string());
    }

    let mpd_base = resolve_base_url(base_url, mpd);
    let mpd_dur = mpd
        .attr("mediaPresentationDuration")
        .and_then(parse_iso_duration_secs);

    let period = mpd
        .first_child("Period")
        .ok_or_else(|| "DASH manifest is missing a Period element".to_string())?;
    let period_base = resolve_base_url(&mpd_base, period);
    let period_dur = period
        .attr("duration")
        .and_then(parse_iso_duration_secs)
        .or(mpd_dur);

    let mut best_video: Option<(u64, &XmlNode, &XmlNode, Url)> = None;
    let mut best_audio: Option<(u64, &XmlNode, &XmlNode, Url)> = None;
    let mut saw_drm_video = false;
    let mut saw_drm_audio = false;

    for aset in period.children_named("AdaptationSet") {
        let kind = classify_adaptation(aset);
        if kind == TrackKind::Other {
            continue;
        }
        let aset_drm = has_drm_protection(aset);
        let aset_base = resolve_base_url(&period_base, aset);

        for rep in aset.children_named("Representation") {
            if aset_drm || has_drm_protection(rep) {
                match kind {
                    TrackKind::Video => saw_drm_video = true,
                    TrackKind::Audio => saw_drm_audio = true,
                    TrackKind::Other => {}
                }
                continue;
            }
            let rep_base = resolve_base_url(&aset_base, rep);
            let bw = rep.attr("bandwidth").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let h = rep.attr("height").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let w = rep.attr("width").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let res_dim = w.min(h);

            match kind {
                TrackKind::Video => {
                    let score = res_dim.saturating_mul(1_000_000_000).saturating_add(bw);
                    if best_video.as_ref().map(|(s, ..)| score >= *s).unwrap_or(true) {
                        best_video = Some((score, aset, rep, rep_base));
                    }
                }
                TrackKind::Audio => {
                    let codecs = rep
                        .attr("codecs")
                        .or_else(|| aset.attr("codecs"))
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let aac_bonus: u64 = if codecs.contains("mp4a") { 1_000_000_000 } else { 0 };
                    let score = aac_bonus.saturating_add(bw);
                    if best_audio.as_ref().map(|(s, ..)| score >= *s).unwrap_or(true) {
                        best_audio = Some((score, aset, rep, rep_base));
                    }
                }
                TrackKind::Other => {}
            }
        }
    }

    if best_video.is_none() && best_audio.is_none() {
        if saw_drm_video || saw_drm_audio {
            return Err("DASH stream is DRM-protected and cannot be downloaded".to_string());
        }
        return Err("No video or audio streams found in DASH manifest".to_string());
    }

    let mut has_init_segments = false;
    let video = if let Some((_, aset, rep, rep_base)) = best_video {
        let (segs, has_init) = build_representation_segments(aset, rep, &rep_base, period_dur)?;
        has_init_segments |= has_init;
        segs
    } else {
        Vec::new()
    };

    let audio = if let Some((_, aset, rep, rep_base)) = best_audio {
        let (segs, has_init) = build_representation_segments(aset, rep, &rep_base, period_dur)?;
        has_init_segments |= has_init;
        segs
    } else {
        Vec::new()
    };

    Ok(DashPlan {
        video,
        audio,
        has_init_segments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_segment_template_timeline_and_picks_highest_video() {
        let mpd = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD type="static" mediaPresentationDuration="PT12.0S">
  <Period>
    <AdaptationSet mimeType="video/mp4">
      <SegmentTemplate timescale="1000" initialization="init_$RepresentationID$.mp4" media="seg_$RepresentationID$_$Time$.m4s">
        <SegmentTimeline>
          <S t="0" d="4000" r="2"/>
        </SegmentTimeline>
      </SegmentTemplate>
      <Representation id="480" width="854" height="480" bandwidth="800000"/>
      <Representation id="1080" width="1920" height="1080" bandwidth="3200000"/>
    </AdaptationSet>
    <AdaptationSet mimeType="audio/mp4">
      <SegmentTemplate timescale="1000" initialization="a_init.mp4" media="a_$Number%03d$.m4s" startNumber="1" duration="4000"/>
      <Representation id="a1" codecs="mp4a.40.2" bandwidth="128000"/>
    </AdaptationSet>
  </Period>
</MPD>"#;
        let base = Url::parse("https://cdn.example.com/vod/manifest.mpd").unwrap();
        let plan = parse_dash_mpd(&base, mpd).unwrap();
        assert_eq!(plan.video.len(), 4);
        assert_eq!(plan.video[0].url, "https://cdn.example.com/vod/init_1080.mp4");
        assert!(plan.video[0].is_init);
        assert_eq!(plan.video[1].url, "https://cdn.example.com/vod/seg_1080_0.m4s");
        assert_eq!(plan.video[3].url, "https://cdn.example.com/vod/seg_1080_8000.m4s");

        assert_eq!(plan.audio.len(), 4);
        assert_eq!(plan.audio[0].url, "https://cdn.example.com/vod/a_init.mp4");
        assert_eq!(plan.audio[1].url, "https://cdn.example.com/vod/a_001.m4s");
        assert_eq!(plan.audio[3].url, "https://cdn.example.com/vod/a_003.m4s");
    }

    #[test]
    fn parses_segment_list_with_entities_and_byteranges() {
        let mpd = r#"<MPD mediaPresentationDuration="PT8S">
  <Period>
    <AdaptationSet contentType="video" mimeType="video/mp4">
      <Representation id="v1" width="1280" height="720" bandwidth="1500000">
        <BaseURL>stream.mp4?a=1&amp;b=2</BaseURL>
        <SegmentList duration="4" timescale="1">
          <Initialization range="0-799"/>
          <SegmentURL mediaRange="800-1999"/>
          <SegmentURL mediaRange="2000-3199"/>
        </SegmentList>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
        let base = Url::parse("https://cdn.example.com/path/video.mpd").unwrap();
        let plan = parse_dash_mpd(&base, mpd).unwrap();
        assert_eq!(plan.video.len(), 3);
        assert_eq!(plan.video[0].url, "https://cdn.example.com/path/stream.mp4?a=1&b=2");
        assert_eq!(plan.video[0].byte_range, Some((0, 799)));
        assert_eq!(plan.video[1].byte_range, Some((800, 1999)));
        assert_eq!(plan.video[2].byte_range, Some((2000, 3199)));
        assert!(plan.audio.is_empty());
    }

    #[test]
    fn rejects_drm_only_dash_manifest() {
        let mpd = r#"<MPD mediaPresentationDuration="PT10S">
  <Period>
    <AdaptationSet mimeType="video/mp4">
      <ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/>
      <Representation id="1" bandwidth="1000000"/>
    </AdaptationSet>
  </Period>
</MPD>"#;
        let base = Url::parse("https://cdn.example.com/drm.mpd").unwrap();
        let err = parse_dash_mpd(&base, mpd).unwrap_err();
        assert!(err.contains("DRM"));
    }
}
