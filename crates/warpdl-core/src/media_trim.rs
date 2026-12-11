use crate::mp4_remux;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TrimRange {
    pub start_secs: f64,
    pub end_secs: Option<f64>,
}

impl TrimRange {
    pub fn normalized(self) -> Result<Self, String> {
        if !self.start_secs.is_finite() || self.start_secs < 0.0 {
            return Err("Invalid trim start time".to_string());
        }
        if let Some(end) = self.end_secs {
            if !end.is_finite() || end <= 0.0 {
                return Err("Invalid trim end time".to_string());
            }
            if end <= self.start_secs {
                return Err("'To' time must be greater than 'From'".to_string());
            }
        }
        if self.start_secs <= 0.0 && self.end_secs.is_none() {
            return Err("Specify at least 'From' or 'To' time".to_string());
        }
        Ok(self)
    }

    pub fn suffix_tag(self) -> String {
        match (self.start_secs > 0.0, self.end_secs) {
            (true, Some(e)) => format!(
                "{}-{}",
                format_timestamp_compact(self.start_secs),
                format_timestamp_compact(e)
            ),
            (true, None) => format!("from {}", format_timestamp_compact(self.start_secs)),
            (false, Some(e)) => format!("to {}", format_timestamp_compact(e)),
            (false, None) => "clip".to_string(),
        }
    }
}

pub fn parse_timestamp_str(raw: &str) -> Result<Option<f64>, String> {
    let trimmed = raw.trim().trim_end_matches(['s', 'с']);
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    let secs = match parts.len() {
        1 => parts[0]
            .replace(',', ".")
            .parse::<f64>()
            .map_err(|_| format!("Invalid time format: '{raw}'"))?,
        2 => {
            let m = parts[0]
                .parse::<u64>()
                .map_err(|_| format!("Invalid minutes in '{raw}'"))?;
            let s = parts[1]
                .replace(',', ".")
                .parse::<f64>()
                .map_err(|_| format!("Invalid seconds in '{raw}'"))?;
            if s < 0.0 || s >= 60.0 {
                return Err(format!("Seconds must be 0..59 in '{raw}'"));
            }
            (m as f64) * 60.0 + s
        }
        3 => {
            let h = parts[0]
                .parse::<u64>()
                .map_err(|_| format!("Invalid hours in '{raw}'"))?;
            let m = parts[1]
                .parse::<u64>()
                .map_err(|_| format!("Invalid minutes in '{raw}'"))?;
            let s = parts[2]
                .replace(',', ".")
                .parse::<f64>()
                .map_err(|_| format!("Invalid seconds in '{raw}'"))?;
            if m >= 60 || s < 0.0 || s >= 60.0 {
                return Err(format!("Invalid timecode '{raw}'"));
            }
            (h as f64) * 3600.0 + (m as f64) * 60.0 + s
        }
        _ => return Err(format!("Use HH:MM:SS or MM:SS ('{raw}')")),
    };
    if !secs.is_finite() || secs < 0.0 {
        return Err(format!("Negative time in '{raw}'"));
    }
    Ok(Some(secs))
}

pub fn format_timestamp_clock(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".to_string();
    }
    let total = secs.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn format_timestamp_compact(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0s".to_string();
    }
    let total = secs.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}h{m:02}m{s:02}s")
    } else if m > 0 {
        format!("{m}m{s:02}s")
    } else {
        format!("{s}s")
    }
}

pub fn append_trim_suffix(filename: &str, trim: TrimRange) -> String {
    let tag = format!("[{}]", trim.suffix_tag());
    if let Some(dot) = filename.rfind('.') {
        let stem = &filename[..dot];
        let ext = &filename[dot..];
        if !stem.is_empty() && !ext.is_empty() && ext.len() <= 8 {
            return format!("{stem} {tag}{ext}");
        }
    }
    format!("{filename} {tag}")
}

pub fn is_trimmable_extension(ext: &str) -> bool {
    matches!(
        ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
        "mp4" | "m4a" | "mov" | "m4v" | "mp3" | "wav"
    )
}

pub fn is_trimmable_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(is_trimmable_extension)
        .unwrap_or(false)
}

pub fn probe_media_duration(path: &Path) -> Option<f64> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4a" | "mov" | "m4v" => mp4_remux::probe_mp4_file_duration(path),
        "wav" => probe_wav_duration(path),
        "mp3" => probe_mp3_duration(path),
        _ => None,
    }
}

pub fn trim_media_file(in_path: &Path, out_path: &Path, trim: TrimRange) -> Result<u64, String> {
    let trim = trim.normalized()?;
    let ext = in_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "mp4" | "m4a" | "mov" | "m4v" => {
            match mp4_remux::trim_flat_mp4_file(in_path, out_path, trim.start_secs, trim.end_secs) {
                Ok(n) => Ok(n),
                Err(flat_err) => {
                    if let Some(n) = mp4_remux::remux_fmp4_file_to_path(
                        in_path,
                        out_path,
                        Some((trim.start_secs, trim.end_secs)),
                    ) {
                        return Ok(n);
                    }
                    let _ = fs::remove_file(out_path);
                    Err(flat_err)
                }
            }
        }
        "wav" => trim_wav_file(in_path, out_path, trim.start_secs, trim.end_secs),
        "mp3" => trim_mp3_file(in_path, out_path, trim.start_secs, trim.end_secs),
        _ => Err("Trimming is supported for MP4, M4A, MOV, MP3, and WAV".to_string()),
    }
}

struct WavInfo {
    audio_format: u16,
    channels: u16,
    sample_rate: u32,
    byte_rate: u32,
    block_align: u16,
    bits_per_sample: u16,
    fmt_extra: Vec<u8>,
    data_offset: u64,
    data_len: u64,
}

fn parse_wav_info(file: &mut File) -> Result<WavInfo, String> {
    let file_len = file
        .metadata()
        .map_err(|e| format!("WAV metadata error: {e}"))?
        .len();
    if file_len < 44 {
        return Err("Corrupted WAV file".to_string());
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("WAV read error: {e}"))?;
    let mut riff = [0u8; 12];
    file.read_exact(&mut riff)
        .map_err(|e| format!("WAV header read error: {e}"))?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Err("File is not RIFF WAVE".to_string());
    }

    let mut pos = 12u64;
    let mut audio_format = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut byte_rate = 0u32;
    let mut block_align = 0u16;
    let mut bits_per_sample = 0u16;
    let mut fmt_extra = Vec::new();
    let mut got_fmt = false;
    let mut data_offset = 0u64;
    let mut data_len = 0u64;
    let mut got_data = false;

    while pos + 8 <= file_len {
        file.seek(SeekFrom::Start(pos))
            .map_err(|e| format!("WAV seek error: {e}"))?;
        let mut hdr = [0u8; 8];
        file.read_exact(&mut hdr)
            .map_err(|e| format!("WAV chunk read error: {e}"))?;
        let id = [hdr[0], hdr[1], hdr[2], hdr[3]];
        let sz = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as u64;
        let payload_pos = pos + 8;
        let clamped_sz = sz.min(file_len.saturating_sub(payload_pos));

        if &id == b"fmt " && clamped_sz >= 16 {
            let mut fmt_buf = vec![0u8; clamped_sz as usize];
            file.read_exact(&mut fmt_buf)
                .map_err(|e| format!("WAV fmt read error: {e}"))?;
            audio_format = u16::from_le_bytes([fmt_buf[0], fmt_buf[1]]);
            channels = u16::from_le_bytes([fmt_buf[2], fmt_buf[3]]);
            sample_rate = u32::from_le_bytes([fmt_buf[4], fmt_buf[5], fmt_buf[6], fmt_buf[7]]);
            byte_rate = u32::from_le_bytes([fmt_buf[8], fmt_buf[9], fmt_buf[10], fmt_buf[11]]);
            block_align = u16::from_le_bytes([fmt_buf[12], fmt_buf[13]]);
            bits_per_sample = u16::from_le_bytes([fmt_buf[14], fmt_buf[15]]);
            if fmt_buf.len() > 16 {
                fmt_extra = fmt_buf[16..].to_vec();
            }
            got_fmt = true;
        } else if &id == b"data" {
            data_offset = payload_pos;
            data_len = clamped_sz;
            got_data = true;
            break;
        }

        let padded = sz + (sz & 1);
        pos = payload_pos.saturating_add(padded);
    }

    if !got_fmt || !got_data || byte_rate == 0 || block_align == 0 {
        return Err("Missing fmt or data chunks in WAV".to_string());
    }

    Ok(WavInfo {
        audio_format,
        channels,
        sample_rate,
        byte_rate,
        block_align,
        bits_per_sample,
        fmt_extra,
        data_offset,
        data_len,
    })
}

fn probe_wav_duration(path: &Path) -> Option<f64> {
    let mut f = File::open(path).ok()?;
    let info = parse_wav_info(&mut f).ok()?;
    Some(info.data_len as f64 / info.byte_rate as f64)
}

fn trim_wav_file(
    in_path: &Path,
    out_path: &Path,
    start_secs: f64,
    end_secs: Option<f64>,
) -> Result<u64, String> {
    let mut in_file = File::open(in_path).map_err(|e| format!("Failed to open WAV: {e}"))?;
    let info = parse_wav_info(&mut in_file)?;
    let align = (info.block_align as u64).max(1);

    let raw_start = ((start_secs * info.byte_rate as f64).round() as u64 / align) * align;
    let raw_end = match end_secs {
        Some(e) => (((e * info.byte_rate as f64).round() as u64 / align) * align).min(info.data_len),
        None => info.data_len,
    };
    if raw_start >= info.data_len || raw_end <= raw_start {
        return Err("Trim range exceeds WAV duration".to_string());
    }
    let slice_len = raw_end - raw_start;
    if slice_len > u32::MAX as u64 - 64 {
        return Err("Output WAV exceeds 4 GB limit".to_string());
    }

    let fmt_len = 16usize + info.fmt_extra.len();
    let total_riff = 4u64 + 8 + fmt_len as u64 + 8 + slice_len;
    if total_riff > u32::MAX as u64 {
        return Err("Output WAV exceeds 4 GB limit".to_string());
    }
    let riff_size = total_riff as u32;

    let out_file = File::create(out_path).map_err(|e| format!("Failed to create WAV: {e}"))?;
    let mut writer = BufWriter::with_capacity(512 * 1024, out_file);
    writer.write_all(b"RIFF").map_err(|e| e.to_string())?;
    writer
        .write_all(&riff_size.to_le_bytes())
        .map_err(|e| e.to_string())?;
    writer.write_all(b"WAVE").map_err(|e| e.to_string())?;
    writer.write_all(b"fmt ").map_err(|e| e.to_string())?;
    writer
        .write_all(&(fmt_len as u32).to_le_bytes())
        .map_err(|e| e.to_string())?;
    writer
        .write_all(&info.audio_format.to_le_bytes())
        .map_err(|e| e.to_string())?;
    writer
        .write_all(&info.channels.to_le_bytes())
        .map_err(|e| e.to_string())?;
    writer
        .write_all(&info.sample_rate.to_le_bytes())
        .map_err(|e| e.to_string())?;
    writer
        .write_all(&info.byte_rate.to_le_bytes())
        .map_err(|e| e.to_string())?;
    writer
        .write_all(&info.block_align.to_le_bytes())
        .map_err(|e| e.to_string())?;
    writer
        .write_all(&info.bits_per_sample.to_le_bytes())
        .map_err(|e| e.to_string())?;
    writer
        .write_all(&info.fmt_extra)
        .map_err(|e| e.to_string())?;
    writer.write_all(b"data").map_err(|e| e.to_string())?;
    writer
        .write_all(&(slice_len as u32).to_le_bytes())
        .map_err(|e| e.to_string())?;

    in_file
        .seek(SeekFrom::Start(info.data_offset + raw_start))
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::with_capacity(256 * 1024, in_file);
    let mut buf = vec![0u8; 256 * 1024];
    let mut rem = slice_len;
    while rem > 0 {
        let want = (rem as usize).min(buf.len());
        reader
            .read_exact(&mut buf[..want])
            .map_err(|e| format!("WAV read error: {e}"))?;
        writer
            .write_all(&buf[..want])
            .map_err(|e| format!("WAV write error: {e}"))?;
        rem -= want as u64;
    }
    writer.flush().map_err(|e| e.to_string())?;
    Ok(riff_size as u64 + 8)
}

#[derive(Clone, Copy)]
struct Mp3FrameMeta {
    offset: usize,
    len: usize,
    dur_secs: f64,
    is_info_tag: bool,
}

fn mp3_header_info(bytes: &[u8], off: usize) -> Option<(usize, f64, bool)> {
    let hdr = bytes.get(off..off + 4)?;
    if hdr[0] != 0xFF || (hdr[1] & 0xE0) != 0xE0 {
        return None;
    }
    let version_id = (hdr[1] >> 3) & 0x03; // 0=2.5, 1=reserved, 2=2, 3=1
    let layer = (hdr[1] >> 1) & 0x03; // 1=Layer III, 2=Layer II, 3=Layer I
    if version_id == 1 || layer == 0 {
        return None;
    }
    let br_idx = ((hdr[2] >> 4) & 0x0F) as usize;
    let sr_idx = ((hdr[2] >> 2) & 0x03) as usize;
    let padding = ((hdr[2] >> 1) & 0x01) as usize;
    if br_idx == 0 || br_idx == 15 || sr_idx == 3 {
        return None;
    }

    const SR_V1: [u32; 3] = [44100, 48000, 32000];
    const SR_V2: [u32; 3] = [22050, 24000, 16000];
    const SR_V25: [u32; 3] = [11025, 12000, 8000];
    let sample_rate = match version_id {
        3 => SR_V1[sr_idx],
        2 => SR_V2[sr_idx],
        0 => SR_V25[sr_idx],
        _ => return None,
    };

    const BR_V1_L1: [u32; 15] = [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448];
    const BR_V1_L2: [u32; 15] = [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384];
    const BR_V1_L3: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const BR_V2_L1: [u32; 15] = [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256];
    const BR_V2_L23: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

    let bitrate_kbps = match (version_id == 3, layer) {
        (true, 3) => BR_V1_L1[br_idx],
        (true, 2) => BR_V1_L2[br_idx],
        (true, 1) => BR_V1_L3[br_idx],
        (false, 3) => BR_V2_L1[br_idx],
        (false, 2 | 1) => BR_V2_L23[br_idx],
        _ => return None,
    };
    let bitrate = bitrate_kbps * 1000;

    let samples_per_frame = match (version_id == 3, layer) {
        (_, 3) => 384u32,
        (true, _) => 1152u32,
        (false, 2) => 1152u32,
        (false, 1) => 576u32,
        _ => return None,
    };

    let frame_len = if layer == 3 {
        ((12 * bitrate / sample_rate) + padding as u32) * 4
    } else if version_id == 3 || layer == 2 {
        (144 * bitrate / sample_rate) + padding as u32
    } else {
        (72 * bitrate / sample_rate) + padding as u32
    } as usize;

    if frame_len < 24 || off + frame_len > bytes.len() {
        return None;
    }

    let channel_mode = (hdr[3] >> 6) & 0x03;
    let side_info = if version_id == 3 {
        if channel_mode == 3 { 17 } else { 32 }
    } else if channel_mode == 3 {
        9
    } else {
        17
    };
    let tag_off = off + 4 + side_info;
    let is_xing = bytes
        .get(tag_off..tag_off + 4)
        .map(|s| s == b"Xing" || s == b"Info")
        .unwrap_or(false);
    let is_vbri = bytes
        .get(off + 36..off + 40)
        .map(|s| s == b"VBRI")
        .unwrap_or(false);

    let dur = samples_per_frame as f64 / sample_rate as f64;
    Some((frame_len, dur, is_xing || is_vbri))
}

fn id3v2_tag_len(bytes: &[u8]) -> usize {
    if bytes.len() >= 10 && &bytes[0..3] == b"ID3" {
        let s0 = (bytes[6] & 0x7F) as usize;
        let s1 = (bytes[7] & 0x7F) as usize;
        let s2 = (bytes[8] & 0x7F) as usize;
        let s3 = (bytes[9] & 0x7F) as usize;
        let body = (s0 << 21) | (s1 << 14) | (s2 << 7) | s3;
        return (10 + body).min(bytes.len());
    }
    0
}

fn scan_mp3_frames(bytes: &[u8]) -> (usize, Vec<Mp3FrameMeta>) {
    let id3_end = id3v2_tag_len(bytes);
    let audio_end = if bytes.len() >= 128 && &bytes[bytes.len() - 128..bytes.len() - 125] == b"TAG" {
        bytes.len() - 128
    } else {
        bytes.len()
    };

    let mut pos = id3_end;
    let mut frames = Vec::new();
    while pos + 4 <= audio_end {
        if bytes[pos] == 0xFF && (bytes[pos + 1] & 0xE0) == 0xE0 {
            if let Some((len, dur, is_info)) = mp3_header_info(&bytes[..audio_end], pos) {
                let next_ok = pos + len == audio_end
                    || (pos + len + 4 <= audio_end
                        && mp3_header_info(&bytes[..audio_end], pos + len).is_some())
                    || !frames.is_empty();
                if next_ok {
                    frames.push(Mp3FrameMeta {
                        offset: pos,
                        len,
                        dur_secs: dur,
                        is_info_tag: is_info,
                    });
                    pos += len;
                    continue;
                }
            }
        }
        pos += 1;
    }
    (id3_end, frames)
}

fn probe_mp3_duration(path: &Path) -> Option<f64> {
    let len = fs::metadata(path).ok()?.len();
    if len > 512 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let (_id3, frames) = scan_mp3_frames(&bytes);
    let dur: f64 = frames
        .iter()
        .filter(|f| !f.is_info_tag)
        .map(|f| f.dur_secs)
        .sum();
    if dur > 0.0 {
        Some(dur)
    } else {
        None
    }
}

fn trim_mp3_file(
    in_path: &Path,
    out_path: &Path,
    start_secs: f64,
    end_secs: Option<f64>,
) -> Result<u64, String> {
    let bytes = fs::read(in_path).map_err(|e| format!("MP3 read error: {e}"))?;
    let (id3_end, frames) = scan_mp3_frames(&bytes);
    let audio_frames: Vec<Mp3FrameMeta> =
        frames.into_iter().filter(|f| !f.is_info_tag).collect();
    if audio_frames.is_empty() {
        return Err("No MP3 frames found in file".to_string());
    }

    let mut acc = 0.0f64;
    let mut kept: Vec<Mp3FrameMeta> = Vec::new();
    for f in audio_frames {
        let f_start = acc;
        let f_end = acc + f.dur_secs;
        acc = f_end;
        if f_end <= start_secs {
            continue;
        }
        if let Some(e) = end_secs {
            if f_start >= e && !kept.is_empty() {
                break;
            }
        }
        kept.push(f);
    }

    if kept.is_empty() {
        return Err("Trim range exceeds MP3 duration".to_string());
    }

    let out_file = File::create(out_path).map_err(|e| format!("Failed to create MP3: {e}"))?;
    let mut writer = BufWriter::with_capacity(512 * 1024, out_file);
    let mut total_written = 0u64;
    if id3_end > 0 {
        writer
            .write_all(&bytes[..id3_end])
            .map_err(|e| format!("MP3 tag write error: {e}"))?;
        total_written += id3_end as u64;
    }
    for f in kept {
        let slice = &bytes[f.offset..f.offset + f.len];
        writer
            .write_all(slice)
            .map_err(|e| format!("MP3 write error: {e}"))?;
        total_written += slice.len() as u64;
    }
    writer.flush().map_err(|e| e.to_string())?;
    Ok(total_written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_timestamps_and_filename() {
        assert_eq!(parse_timestamp_str("").unwrap(), None);
        assert_eq!(parse_timestamp_str("75").unwrap(), Some(75.0));
        assert_eq!(parse_timestamp_str("1:30").unwrap(), Some(90.0));
        assert_eq!(parse_timestamp_str("1:02:03.5").unwrap(), Some(3723.5));
        assert!(parse_timestamp_str("1:75").is_err());

        let tr = TrimRange {
            start_secs: 80.0,
            end_secs: Some(165.0),
        }
        .normalized()
        .unwrap();
        assert_eq!(
            append_trim_suffix("movie.mp4", tr),
            "movie [1m20s-2m45s].mp4"
        );
    }

    #[test]
    fn wav_probe_and_trim_works() {
        let tmp = std::env::temp_dir().join("warpdl_wav_trim_test");
        let _ = fs::create_dir_all(&tmp);
        let in_p = tmp.join("in.wav");
        let out_p = tmp.join("out.wav");

        // 4 seconds @ 1000 Hz, 1ch, 8-bit => 1000 bytes/sec => 4000 bytes PCM
        let sr = 1000u32;
        let data_len = 4000u32;
        let mut wav = Vec::with_capacity(44 + data_len as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes()); // byte_rate
        wav.extend_from_slice(&1u16.to_le_bytes()); // block_align
        wav.extend_from_slice(&8u16.to_le_bytes()); // bits
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        for sec in 0u8..4 {
            wav.extend(std::iter::repeat_n(sec + 10, 1000));
        }
        fs::write(&in_p, &wav).unwrap();

        assert!((probe_media_duration(&in_p).unwrap() - 4.0).abs() < 0.01);
        let written = trim_media_file(
            &in_p,
            &out_p,
            TrimRange {
                start_secs: 1.0,
                end_secs: Some(3.0),
            },
        )
        .unwrap();
        assert_eq!(written, 44 + 2000);
        assert!((probe_media_duration(&out_p).unwrap() - 2.0).abs() < 0.01);
        let out_bytes = fs::read(&out_p).unwrap();
        assert!(out_bytes[44..44 + 1000].iter().all(|&b| b == 11));
        assert!(out_bytes[44 + 1000..44 + 2000].iter().all(|&b| b == 12));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mp3_probe_and_trim_works() {
        let tmp = std::env::temp_dir().join("warpdl_mp3_trim_test");
        let _ = fs::create_dir_all(&tmp);
        let in_p = tmp.join("in.mp3");
        let out_p = tmp.join("out.mp3");

        // MPEG1 Layer III, 128kbps (idx=9), 44100Hz (idx=0), no padding => frame_len = 144*128000/44100 = 417 bytes, ~0.02612245s
        let mut mp3 = Vec::new();
        for i in 0..80u8 {
            let mut frame = vec![i; 417];
            frame[0] = 0xFF;
            frame[1] = 0xFB; // MPEG1, Layer III, no CRC
            frame[2] = 0x90; // 128kbps, 44100Hz, no padding
            frame[3] = 0x00;
            mp3.extend_from_slice(&frame);
        }
        fs::write(&in_p, &mp3).unwrap();

        let dur = probe_media_duration(&in_p).unwrap();
        assert!(dur > 2.0 && dur < 2.2);

        let written = trim_media_file(
            &in_p,
            &out_p,
            TrimRange {
                start_secs: 0.5,
                end_secs: Some(1.5),
            },
        )
        .unwrap();
        assert!(written > 10_000 && written < mp3.len() as u64);
        let trimmed_dur = probe_media_duration(&out_p).unwrap();
        assert!((trimmed_dur - 1.0).abs() < 0.08);
        let _ = fs::remove_dir_all(&tmp);
    }
}
