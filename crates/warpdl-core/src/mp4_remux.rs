use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct Mp4MetadataTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover_bytes: Option<Vec<u8>>,
    pub cover_is_png: bool,
}

impl Mp4MetadataTags {
    pub fn is_empty(&self) -> bool {
        self.title.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.artist.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.album.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.cover_bytes.as_ref().map(|b| b.is_empty()).unwrap_or(true)
    }
}

#[derive(Clone, Copy)]
struct BoxSpan<'a> {
    kind: [u8; 4],
    total: &'a [u8],
    payload: &'a [u8],
}

#[derive(Clone, Copy)]
struct SampleMeta {
    duration: u32,
    size: u32,
    is_sync: bool,
    cto: i32,
}

struct ChunkSpan {
    sample_count: u32,
    file_offset: u64,
    byte_len: u64,
    rel_offset: u64,
}

struct ParsedFmp4Track {
    ftyp: Vec<u8>,
    mvhd: Vec<u8>,
    mvhd_timescale: u64,
    trak_payload: Vec<u8>,
    mdhd_timescale: u64,
    is_video: bool,
    samples: Vec<SampleMeta>,
    chunks: Vec<ChunkSpan>,
    total_mdhd_dur: u64,
    total_mdat_bytes: u64,
}

fn read_u32_be(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i32_be(b: &[u8], off: usize) -> Option<i32> {
    let s = b.get(off..off + 4)?;
    Some(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_be(b: &[u8], off: usize) -> Option<u64> {
    let s = b.get(off..off + 8)?;
    Some(u64::from_be_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn write_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let total_len = 8 + body.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&(total_len as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn write_full_box(kind: &[u8; 4], version: u8, flags: u32, content: &[u8]) -> Vec<u8> {
    let total_len = 12 + content.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&(total_len as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.push(version);
    out.extend_from_slice(&flags.to_be_bytes()[1..4]);
    out.extend_from_slice(content);
    out
}

fn iter_boxes(data: &[u8]) -> Vec<BoxSpan<'_>> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= data.len() {
        let size32 = match read_u32_be(data, off) {
            Some(s) => s,
            None => break,
        };
        let kind: [u8; 4] = [data[off + 4], data[off + 5], data[off + 6], data[off + 7]];
        let (hdr_len, box_len) = if size32 == 1 {
            let size64 = match read_u64_be(data, off + 8).and_then(|s| usize::try_from(s).ok()) {
                Some(s) => s,
                None => break,
            };
            (16usize, size64)
        } else if size32 == 0 {
            (8usize, data.len() - off)
        } else {
            (8usize, size32 as usize)
        };
        let Some(end) = off.checked_add(box_len) else {
            break;
        };
        if box_len < hdr_len || end > data.len() {
            break;
        }
        out.push(BoxSpan {
            kind,
            total: &data[off..end],
            payload: &data[off + hdr_len..end],
        });
        off = end;
    }
    out
}

fn find_box<'a>(boxes: &[BoxSpan<'a>], kind: &[u8; 4]) -> Option<BoxSpan<'a>> {
    boxes.iter().copied().find(|b| &b.kind == kind)
}

fn parse_trex_defaults(moov_payload: &[u8]) -> (u32, u32, u32) {
    let moov_kids = iter_boxes(moov_payload);
    let Some(mvex) = find_box(&moov_kids, b"mvex") else {
        return (0, 0, 0);
    };
    let mvex_kids = iter_boxes(mvex.payload);
    let Some(trex) = find_box(&mvex_kids, b"trex") else {
        return (0, 0, 0);
    };
    let def_dur = read_u32_be(trex.payload, 12).unwrap_or(0);
    let def_size = read_u32_be(trex.payload, 16).unwrap_or(0);
    let def_flags = read_u32_be(trex.payload, 20).unwrap_or(0);
    (def_dur, def_size, def_flags)
}

fn parse_timescale(full_box_payload: &[u8]) -> Option<u32> {
    let ver = *full_box_payload.first()?;
    if ver == 0 {
        read_u32_be(full_box_payload, 12)
    } else if ver == 1 {
        read_u32_be(full_box_payload, 20)
    } else {
        None
    }
}

fn patch_mvhd(mvhd_total: &[u8], new_duration: u64, next_track_id: u32) -> Vec<u8> {
    let mut out = mvhd_total.to_vec();
    if out.len() >= 12 {
        let ver = out[8];
        if ver == 0 && out.len() >= 28 {
            let dur = new_duration.min(u32::MAX as u64) as u32;
            out[24..28].copy_from_slice(&dur.to_be_bytes());
        } else if ver == 1 && out.len() >= 40 {
            out[32..40].copy_from_slice(&new_duration.to_be_bytes());
        }
    }
    if out.len() >= 4 {
        let len = out.len();
        out[len - 4..len].copy_from_slice(&next_track_id.to_be_bytes());
    }
    out
}

fn patch_mdhd_duration(mdhd_total: &[u8], new_duration: u64) -> Vec<u8> {
    let mut out = mdhd_total.to_vec();
    if out.len() >= 12 {
        let ver = out[8];
        if ver == 0 && out.len() >= 28 {
            let dur = new_duration.min(u32::MAX as u64) as u32;
            out[24..28].copy_from_slice(&dur.to_be_bytes());
        } else if ver == 1 && out.len() >= 40 {
            out[32..40].copy_from_slice(&new_duration.to_be_bytes());
        }
    }
    out
}

fn patch_tkhd(tkhd_total: &[u8], track_id: u32, new_duration: u64) -> Vec<u8> {
    let mut out = tkhd_total.to_vec();
    if out.len() >= 12 {
        let ver = out[8];
        if ver == 0 && out.len() >= 32 {
            out[20..24].copy_from_slice(&track_id.to_be_bytes());
            let dur = new_duration.min(u32::MAX as u64) as u32;
            out[28..32].copy_from_slice(&dur.to_be_bytes());
        } else if ver == 1 && out.len() >= 44 {
            out[28..32].copy_from_slice(&track_id.to_be_bytes());
            out[36..44].copy_from_slice(&new_duration.to_be_bytes());
        }
    }
    out
}

fn patch_edts_duration(edts_payload: &[u8], mvhd_duration: u64) -> Option<Vec<u8>> {
    let kids = iter_boxes(edts_payload);
    let elst = find_box(&kids, b"elst")?;
    if elst.payload.len() < 8 {
        return None;
    }
    let ver = elst.payload[0];
    let entry_count = read_u32_be(elst.payload, 4)?;
    if entry_count != 1 {
        return Some(edts_payload.to_vec());
    }
    let mut patched = elst.total.to_vec();
    if ver == 0 && patched.len() >= 28 {
        let dur = mvhd_duration.min(u32::MAX as u64) as u32;
        patched[16..20].copy_from_slice(&dur.to_be_bytes());
    } else if ver == 1 && patched.len() >= 36 {
        patched[16..24].copy_from_slice(&mvhd_duration.to_be_bytes());
    }
    Some(patched)
}

fn parse_moof_samples(
    moof_payload: &[u8],
    trex_dur: u32,
    trex_size: u32,
    trex_flags: u32,
) -> Option<Vec<SampleMeta>> {
    let moof_kids = iter_boxes(moof_payload);
    let traf = find_box(&moof_kids, b"traf")?;
    let traf_kids = iter_boxes(traf.payload);

    let mut def_dur = trex_dur;
    let mut def_size = trex_size;
    let mut def_flags = trex_flags;

    if let Some(tfhd) = find_box(&traf_kids, b"tfhd") {
        if tfhd.payload.len() < 8 {
            return None;
        }
        let flags = read_u32_be(tfhd.payload, 0)? & 0x00FF_FFFF;
        let mut cur = 8usize;
        if flags & 0x0000_0001 != 0 {
            cur += 8; // base_data_offset
        }
        if flags & 0x0000_0002 != 0 {
            cur += 4; // sample_description_index
        }
        if flags & 0x0000_0008 != 0 {
            def_dur = read_u32_be(tfhd.payload, cur)?;
            cur += 4;
        }
        if flags & 0x0000_0010 != 0 {
            def_size = read_u32_be(tfhd.payload, cur)?;
            cur += 4;
        }
        if flags & 0x0000_0020 != 0 {
            def_flags = read_u32_be(tfhd.payload, cur)?;
        }
    }

    let mut samples = Vec::new();
    for b in traf_kids {
        if &b.kind != b"trun" {
            continue;
        }
        if b.payload.len() < 8 {
            return None;
        }
        let ver = b.payload[0];
        let flags = read_u32_be(b.payload, 0)? & 0x00FF_FFFF;
        let count = read_u32_be(b.payload, 4)? as usize;
        let mut cur = 8usize;
        if flags & 0x0000_0001 != 0 {
            cur += 4; // data_offset
        }
        let first_flags = if flags & 0x0000_0004 != 0 {
            let f = read_u32_be(b.payload, cur)?;
            cur += 4;
            Some(f)
        } else {
            None
        };
        let has_dur = flags & 0x0000_0100 != 0;
        let has_size = flags & 0x0000_0200 != 0;
        let has_sflags = flags & 0x0000_0400 != 0;
        let has_cto = flags & 0x0000_0800 != 0;

        for idx in 0..count {
            let duration = if has_dur {
                let d = read_u32_be(b.payload, cur)?;
                cur += 4;
                d
            } else {
                def_dur
            };
            let size = if has_size {
                let s = read_u32_be(b.payload, cur)?;
                cur += 4;
                s
            } else {
                def_size
            };
            let sflags = if has_sflags {
                let f = read_u32_be(b.payload, cur)?;
                cur += 4;
                f
            } else if idx == 0 {
                first_flags.unwrap_or(def_flags)
            } else {
                def_flags
            };
            let cto = if has_cto {
                let c = if ver == 1 {
                    read_i32_be(b.payload, cur)?
                } else {
                    read_u32_be(b.payload, cur)? as i32
                };
                cur += 4;
                c
            } else {
                0
            };
            // ISO 14496-12: bit 16 (0x0001_0000) is sample_is_non_sync_sample
            let is_sync = (sflags & 0x0001_0000) == 0;
            samples.push(SampleMeta {
                duration,
                size,
                is_sync,
                cto,
            });
        }
    }

    Some(samples)
}

fn read_box_hdr_from_reader<R: Read + Seek>(
    r: &mut R,
    pos: u64,
    total_len: u64,
) -> Option<([u8; 4], u64, u64)> {
    if pos + 8 > total_len {
        return None;
    }
    r.seek(SeekFrom::Start(pos)).ok()?;
    let mut hdr = [0u8; 8];
    r.read_exact(&mut hdr).ok()?;
    let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
    let (hdr_len, box_len) = if size32 == 1 {
        if pos + 16 > total_len {
            return None;
        }
        let mut ext = [0u8; 8];
        r.read_exact(&mut ext).ok()?;
        (16u64, u64::from_be_bytes(ext))
    } else if size32 == 0 {
        (8u64, total_len - pos)
    } else {
        (8u64, size32 as u64)
    };
    if box_len < hdr_len || pos + box_len > total_len {
        return None;
    }
    Some((kind, hdr_len, box_len))
}

fn copy_reader_span<R: Read + Seek, W: Write>(
    r: &mut R,
    cur_pos: &mut u64,
    offset: u64,
    len: u64,
    out: &mut W,
    buf: &mut [u8],
) -> Option<()> {
    if *cur_pos != offset {
        r.seek(SeekFrom::Start(offset)).ok()?;
        *cur_pos = offset;
    }
    let mut rem = len;
    while rem > 0 {
        let want = (rem as usize).min(buf.len());
        r.read_exact(&mut buf[..want]).ok()?;
        out.write_all(&buf[..want]).ok()?;
        rem -= want as u64;
        *cur_pos += want as u64;
    }
    Some(())
}

fn parse_fmp4_track_from_reader<R: Read + Seek>(
    r: &mut R,
    total_len: u64,
) -> Option<ParsedFmp4Track> {
    let mut ftyp: Option<Vec<u8>> = None;
    let mut moov: Option<Vec<u8>> = None;
    let mut moof_positions: Vec<(u64, u64, u64)> = Vec::new();
    let mut mdat_positions: Vec<(u64, u64, u64)> = Vec::new();

    let mut pos = 0u64;
    while pos + 8 <= total_len {
        let (kind, hdr_len, box_len) = match read_box_hdr_from_reader(r, pos, total_len) {
            Some(v) => v,
            None => break,
        };
        if &kind == b"ftyp" && box_len <= 1024 * 1024 && ftyp.is_none() {
            let mut buf = vec![0u8; box_len as usize];
            r.seek(SeekFrom::Start(pos)).ok()?;
            r.read_exact(&mut buf).ok()?;
            ftyp = Some(buf);
        } else if &kind == b"moov" && box_len <= 128 * 1024 * 1024 && moov.is_none() {
            let mut buf = vec![0u8; box_len as usize];
            r.seek(SeekFrom::Start(pos)).ok()?;
            r.read_exact(&mut buf).ok()?;
            moov = Some(buf);
        } else if &kind == b"moof" && box_len <= 32 * 1024 * 1024 {
            moof_positions.push((pos, hdr_len, box_len));
        } else if &kind == b"mdat" {
            mdat_positions.push((pos, hdr_len, box_len));
        }
        pos = pos.checked_add(box_len)?;
    }

    let ftyp = ftyp?;
    let moov = moov?;
    let moov_kids = iter_boxes(moov_payload_slice(&moov));
    let mvhd_box = find_box(&moov_kids, b"mvhd")?;
    let mvhd = mvhd_box.total.to_vec();
    let mvhd_timescale = parse_timescale(mvhd_box.payload)?.max(1) as u64;

    let trak = find_box(&moov_kids, b"trak")?;
    let trak_payload = trak.payload.to_vec();
    let trak_kids = iter_boxes(&trak_payload);
    let mdia = find_box(&trak_kids, b"mdia")?;
    let mdia_kids = iter_boxes(mdia.payload);
    let mdhd = find_box(&mdia_kids, b"mdhd")?;
    let mdhd_timescale = parse_timescale(mdhd.payload)?.max(1) as u64;
    let is_video = find_box(&mdia_kids, b"hdlr")
        .and_then(|h| h.payload.get(8..12))
        .map(|t| t == b"vide")
        .unwrap_or(false);

    let (trex_dur, trex_size, trex_flags) = parse_trex_defaults(moov_payload_slice(&moov));

    let mut samples = Vec::new();
    let mut chunks = Vec::new();
    let mut total_mdat_bytes = 0u64;
    let mut moof_buf = Vec::new();

    let mut mdat_idx = 0usize;
    for (idx, &(moof_pos, moof_hdr, moof_len)) in moof_positions.iter().enumerate() {
        let next_moof_pos = moof_positions
            .get(idx + 1)
            .map(|x| x.0)
            .unwrap_or(u64::MAX);
        while mdat_idx < mdat_positions.len() && mdat_positions[mdat_idx].0 < moof_pos {
            mdat_idx += 1;
        }
        let &(mdat_pos, mdat_hdr, mdat_len) = mdat_positions.get(mdat_idx)?;
        if mdat_pos >= next_moof_pos {
            return None;
        }

        let payload_len = (moof_len - moof_hdr) as usize;
        moof_buf.resize(payload_len, 0);
        r.seek(SeekFrom::Start(moof_pos + moof_hdr)).ok()?;
        r.read_exact(&mut moof_buf).ok()?;
        let frag_samples = parse_moof_samples(&moof_buf, trex_dur, trex_size, trex_flags)?;

        let mdat_payload_off = mdat_pos + mdat_hdr;
        let mdat_payload_len = mdat_len - mdat_hdr;
        let expected_bytes: u64 = frag_samples.iter().map(|s| s.size as u64).sum();
        if expected_bytes == 0 || expected_bytes > mdat_payload_len {
            return None;
        }

        chunks.push(ChunkSpan {
            sample_count: frag_samples.len() as u32,
            file_offset: mdat_payload_off,
            byte_len: expected_bytes,
            rel_offset: total_mdat_bytes,
        });
        total_mdat_bytes += expected_bytes;
        samples.extend_from_slice(&frag_samples);
        mdat_idx += 1;
    }

    if samples.is_empty() || total_mdat_bytes == 0 {
        return None;
    }

    let total_mdhd_dur: u64 = samples.iter().map(|s| s.duration as u64).sum();

    Some(ParsedFmp4Track {
        ftyp,
        mvhd,
        mvhd_timescale,
        trak_payload,
        mdhd_timescale,
        is_video,
        samples,
        chunks,
        total_mdhd_dur,
        total_mdat_bytes,
    })
}

fn build_stts(samples: &[SampleMeta]) -> Vec<u8> {
    let mut entries: Vec<(u32, u32)> = Vec::new();
    for s in samples {
        if let Some(last) = entries.last_mut() {
            if last.1 == s.duration {
                last.0 += 1;
                continue;
            }
        }
        entries.push((1, s.duration));
    }

    let mut body = Vec::with_capacity(4 + entries.len() * 8);
    body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (cnt, delta) in entries {
        body.extend_from_slice(&cnt.to_be_bytes());
        body.extend_from_slice(&delta.to_be_bytes());
    }
    write_full_box(b"stts", 0, 0, &body)
}

fn build_ctts(samples: &[SampleMeta]) -> Option<Vec<u8>> {
    if samples.iter().all(|s| s.cto == 0) {
        return None;
    }
    let has_neg = samples.iter().any(|s| s.cto < 0);
    let mut entries: Vec<(u32, i32)> = Vec::new();
    for s in samples {
        if let Some(last) = entries.last_mut() {
            if last.1 == s.cto {
                last.0 += 1;
                continue;
            }
        }
        entries.push((1, s.cto));
    }
    let mut body = Vec::with_capacity(4 + entries.len() * 8);
    body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (cnt, off) in entries {
        body.extend_from_slice(&cnt.to_be_bytes());
        body.extend_from_slice(&off.to_be_bytes());
    }
    Some(write_full_box(b"ctts", if has_neg { 1 } else { 0 }, 0, &body))
}

fn build_stss(samples: &[SampleMeta]) -> Option<Vec<u8>> {
    let all_sync = samples.iter().all(|s| s.is_sync);
    if all_sync {
        return None;
    }
    let sync_nums: Vec<u32> = samples
        .iter()
        .enumerate()
        .filter_map(|(i, s)| if s.is_sync { Some((i + 1) as u32) } else { None })
        .collect();
    if sync_nums.is_empty() {
        return None;
    }
    let mut body = Vec::with_capacity(4 + sync_nums.len() * 4);
    body.extend_from_slice(&(sync_nums.len() as u32).to_be_bytes());
    for n in sync_nums {
        body.extend_from_slice(&n.to_be_bytes());
    }
    Some(write_full_box(b"stss", 0, 0, &body))
}

fn build_stsc(chunks: &[ChunkSpan]) -> Vec<u8> {
    let mut entries: Vec<(u32, u32, u32)> = Vec::new();
    for (idx, c) in chunks.iter().enumerate() {
        let first_chunk = (idx + 1) as u32;
        if let Some(last) = entries.last() {
            if last.1 == c.sample_count {
                continue;
            }
        }
        entries.push((first_chunk, c.sample_count, 1));
    }

    let mut body = Vec::with_capacity(4 + entries.len() * 12);
    body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (fc, spc, sdi) in entries {
        body.extend_from_slice(&fc.to_be_bytes());
        body.extend_from_slice(&spc.to_be_bytes());
        body.extend_from_slice(&sdi.to_be_bytes());
    }
    write_full_box(b"stsc", 0, 0, &body)
}

fn build_stsz(samples: &[SampleMeta]) -> Vec<u8> {
    let first_sz = samples.first().map(|s| s.size).unwrap_or(0);
    let uniform = first_sz > 0 && samples.iter().all(|s| s.size == first_sz);

    if uniform {
        let mut body = Vec::with_capacity(8);
        body.extend_from_slice(&first_sz.to_be_bytes());
        body.extend_from_slice(&(samples.len() as u32).to_be_bytes());
        write_full_box(b"stsz", 0, 0, &body)
    } else {
        let mut body = Vec::with_capacity(8 + samples.len() * 4);
        body.extend_from_slice(&0u32.to_be_bytes());
        body.extend_from_slice(&(samples.len() as u32).to_be_bytes());
        for s in samples {
            body.extend_from_slice(&s.size.to_be_bytes());
        }
        write_full_box(b"stsz", 0, 0, &body)
    }
}

fn build_stco(chunks: &[ChunkSpan], mdat_payload_base_offset: u64) -> Vec<u8> {
    let max_off = chunks
        .last()
        .map(|c| mdat_payload_base_offset + c.rel_offset)
        .unwrap_or(mdat_payload_base_offset);

    if max_off <= u32::MAX as u64 {
        let mut body = Vec::with_capacity(4 + chunks.len() * 4);
        body.extend_from_slice(&(chunks.len() as u32).to_be_bytes());
        for c in chunks {
            let abs = (mdat_payload_base_offset + c.rel_offset) as u32;
            body.extend_from_slice(&abs.to_be_bytes());
        }
        write_full_box(b"stco", 0, 0, &body)
    } else {
        let mut body = Vec::with_capacity(4 + chunks.len() * 8);
        body.extend_from_slice(&(chunks.len() as u32).to_be_bytes());
        for c in chunks {
            let abs = mdat_payload_base_offset + c.rel_offset;
            body.extend_from_slice(&abs.to_be_bytes());
        }
        write_full_box(b"co64", 0, 0, &body)
    }
}

fn rebuild_trak(
    track: &ParsedFmp4Track,
    track_id: u32,
    mvhd_dur: u64,
    track_mdat_base_offset: u64,
    drop_edts: bool,
) -> Option<Vec<u8>> {
    let trak_kids = iter_boxes(&track.trak_payload);
    let mut trak_body = Vec::new();
    for tk in trak_kids {
        match &tk.kind {
            b"tkhd" => trak_body.extend_from_slice(&patch_tkhd(tk.total, track_id, mvhd_dur)),
            b"edts" => {
                if !drop_edts {
                    if let Some(edts_inner) = patch_edts_duration(tk.payload, mvhd_dur) {
                        trak_body.extend_from_slice(&write_box(b"edts", &edts_inner));
                    }
                }
            }
            b"mdia" => {
                let mdia_kids = iter_boxes(tk.payload);
                let mut mdia_body = Vec::new();
                for md in mdia_kids {
                    match &md.kind {
                        b"mdhd" => mdia_body
                            .extend_from_slice(&patch_mdhd_duration(md.total, track.total_mdhd_dur)),
                        b"minf" => {
                            let minf_kids = iter_boxes(md.payload);
                            let mut minf_body = Vec::new();
                            for mn in minf_kids {
                                if &mn.kind == b"stbl" {
                                    let stbl_kids = iter_boxes(mn.payload);
                                    let stsd = find_box(&stbl_kids, b"stsd")?;
                                    let mut stbl_body = Vec::new();
                                    stbl_body.extend_from_slice(stsd.total);
                                    stbl_body.extend_from_slice(&build_stts(&track.samples));
                                    if track.is_video {
                                        if let Some(stss) = build_stss(&track.samples) {
                                            stbl_body.extend_from_slice(&stss);
                                        }
                                        if let Some(ctts) = build_ctts(&track.samples) {
                                            stbl_body.extend_from_slice(&ctts);
                                        }
                                    }
                                    stbl_body.extend_from_slice(&build_stsc(&track.chunks));
                                    stbl_body.extend_from_slice(&build_stsz(&track.samples));
                                    stbl_body.extend_from_slice(&build_stco(
                                        &track.chunks,
                                        track_mdat_base_offset,
                                    ));
                                    minf_body.extend_from_slice(&write_box(b"stbl", &stbl_body));
                                } else {
                                    minf_body.extend_from_slice(mn.total);
                                }
                            }
                            mdia_body.extend_from_slice(&write_box(b"minf", &minf_body));
                        }
                        _ => mdia_body.extend_from_slice(md.total),
                    }
                }
                trak_body.extend_from_slice(&write_box(b"mdia", &mdia_body));
            }
            _ => trak_body.extend_from_slice(tk.total),
        }
    }
    Some(write_box(b"trak", &trak_body))
}

fn find_sample_range_for_secs(
    samples: &[SampleMeta],
    timescale: u64,
    is_video: bool,
    start_secs: f64,
    end_secs: Option<f64>,
) -> Option<(usize, usize, u64)> {
    if samples.is_empty() || timescale == 0 {
        return None;
    }
    let start_ticks = (start_secs.max(0.0) * timescale as f64).round() as u64;
    let end_ticks = end_secs.map(|e| (e.max(0.0) * timescale as f64).round() as u64);

    let mut cum = 0u64;
    let mut start_cand = samples.len();
    for (idx, s) in samples.iter().enumerate() {
        let next = cum.saturating_add(s.duration as u64);
        if next > start_ticks {
            start_cand = idx;
            break;
        }
        cum = next;
    }
    if start_cand >= samples.len() {
        return None;
    }

    let start_idx = if is_video {
        (0..=start_cand)
            .rev()
            .find(|&i| samples[i].is_sync)
            .unwrap_or(start_cand)
    } else {
        start_cand
    };

    let actual_start_ticks: u64 = samples[..start_idx]
        .iter()
        .map(|s| s.duration as u64)
        .sum();

    let end_idx = match end_ticks {
        Some(et) => {
            let mut acc = actual_start_ticks;
            let mut stop = samples.len();
            for (idx, s) in samples.iter().enumerate().skip(start_idx) {
                if acc >= et && idx > start_idx {
                    stop = idx;
                    break;
                }
                acc = acc.saturating_add(s.duration as u64);
            }
            stop
        }
        None => samples.len(),
    };

    if end_idx <= start_idx {
        return None;
    }
    Some((start_idx, end_idx, actual_start_ticks))
}

fn slice_fmp4_track(
    track: ParsedFmp4Track,
    start_idx: usize,
    end_idx: usize,
) -> Option<ParsedFmp4Track> {
    if start_idx >= end_idx || end_idx > track.samples.len() {
        return None;
    }
    let mut new_chunks = Vec::new();
    let mut total_mdat_bytes = 0u64;
    let mut cur_sample = 0usize;

    for chunk in &track.chunks {
        let c_start = cur_sample;
        let c_end = cur_sample + chunk.sample_count as usize;
        cur_sample = c_end;

        let ov_start = start_idx.max(c_start);
        let ov_end = end_idx.min(c_end);
        if ov_start >= ov_end {
            continue;
        }

        let local_s = ov_start - c_start;
        let local_e = ov_end - c_start;
        let head_bytes: u64 = track.samples[c_start..c_start + local_s]
            .iter()
            .map(|s| s.size as u64)
            .sum();
        let keep_bytes: u64 = track.samples[c_start + local_s..c_start + local_e]
            .iter()
            .map(|s| s.size as u64)
            .sum();
        if head_bytes + keep_bytes > chunk.byte_len || keep_bytes == 0 {
            return None;
        }

        new_chunks.push(ChunkSpan {
            sample_count: (ov_end - ov_start) as u32,
            file_offset: chunk.file_offset + head_bytes,
            byte_len: keep_bytes,
            rel_offset: total_mdat_bytes,
        });
        total_mdat_bytes += keep_bytes;
    }

    let sliced_samples = track.samples[start_idx..end_idx].to_vec();
    if sliced_samples.is_empty() || new_chunks.is_empty() || total_mdat_bytes == 0 {
        return None;
    }
    let total_mdhd_dur: u64 = sliced_samples.iter().map(|s| s.duration as u64).sum();

    Some(ParsedFmp4Track {
        ftyp: track.ftyp,
        mvhd: track.mvhd,
        mvhd_timescale: track.mvhd_timescale,
        trak_payload: track.trak_payload,
        mdhd_timescale: track.mdhd_timescale,
        is_video: track.is_video,
        samples: sliced_samples,
        chunks: new_chunks,
        total_mdhd_dur,
        total_mdat_bytes,
    })
}

#[cfg(test)]
pub(crate) fn remux_fmp4_to_seekable_m4a(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut cur = std::io::Cursor::new(bytes);
    let mut out = Vec::new();
    remux_fmp4_single_reader_to_writer(&mut cur, bytes.len() as u64, None, &mut out)?;
    Some(out)
}

#[cfg(test)]
pub(crate) fn trim_fmp4_single_to_bytes(
    bytes: &[u8],
    start_secs: f64,
    end_secs: Option<f64>,
) -> Option<Vec<u8>> {
    let mut cur = std::io::Cursor::new(bytes);
    let mut out = Vec::new();
    remux_fmp4_single_reader_to_writer(
        &mut cur,
        bytes.len() as u64,
        Some((start_secs, end_secs)),
        &mut out,
    )?;
    Some(out)
}

pub(crate) fn remux_fmp4_file_to_path(
    in_path: &Path,
    out_path: &Path,
    trim: Option<(f64, Option<f64>)>,
) -> Option<u64> {
    let out_file = File::create(out_path).ok()?;
    let mut writer = std::io::BufWriter::with_capacity(2 * 1024 * 1024, out_file);
    let file = File::open(in_path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    remux_fmp4_single_reader_to_writer(&mut reader, len, trim, &mut writer)
}

pub(crate) fn remux_fmp4_file_in_place(
    target_path: &Path,
    trim: Option<(f64, Option<f64>)>,
) -> Option<u64> {
    let tmp_path = target_path.with_extension("remux.tmp");
    let written = remux_fmp4_file_to_path(target_path, &tmp_path, trim);
    match written {
        Some(n) if std::fs::rename(&tmp_path, target_path).is_ok() => Some(n),
        _ => {
            let _ = std::fs::remove_file(&tmp_path);
            None
        }
    }
}

fn remux_fmp4_single_reader_to_writer<R: Read + Seek, W: Write>(
    reader: &mut R,
    total_len: u64,
    trim: Option<(f64, Option<f64>)>,
    out: &mut W,
) -> Option<u64> {
    let mut track = parse_fmp4_track_from_reader(reader, total_len)?;
    let drop_edts = if let Some((s, e)) = trim {
        let (si, ei, _) =
            find_sample_range_for_secs(&track.samples, track.mdhd_timescale, track.is_video, s, e)?;
        track = slice_fmp4_track(track, si, ei)?;
        true
    } else {
        false
    };

    let total_mvhd_dur =
        (track.total_mdhd_dur.saturating_mul(track.mvhd_timescale)) / track.mdhd_timescale;

    let mdat_hdr_len = if track.total_mdat_bytes + 8 > u32::MAX as u64 {
        16usize
    } else {
        8usize
    };

    let mut base_offset = 0u64;
    let mut moov_out = Vec::new();
    for _ in 0..4 {
        let mut moov_body = Vec::new();
        moov_body.extend_from_slice(&patch_mvhd(&track.mvhd, total_mvhd_dur, 2));
        moov_body.extend_from_slice(&rebuild_trak(
            &track,
            1,
            total_mvhd_dur,
            base_offset,
            drop_edts,
        )?);
        let moov = write_box(b"moov", &moov_body);
        let new_base = (track.ftyp.len() + moov.len() + mdat_hdr_len) as u64;
        moov_out = moov;
        if new_base == base_offset {
            break;
        }
        base_offset = new_base;
    }

    out.write_all(&track.ftyp).ok()?;
    out.write_all(&moov_out).ok()?;
    if mdat_hdr_len == 8 {
        out.write_all(&((8 + track.total_mdat_bytes) as u32).to_be_bytes())
            .ok()?;
        out.write_all(b"mdat").ok()?;
    } else {
        out.write_all(&1u32.to_be_bytes()).ok()?;
        out.write_all(b"mdat").ok()?;
        out.write_all(&(16 + track.total_mdat_bytes).to_be_bytes())
            .ok()?;
    }
    let mut copy_buf = vec![0u8; 1024 * 1024];
    let mut cur_pos = u64::MAX;
    for c in &track.chunks {
        copy_reader_span(reader, &mut cur_pos, c.file_offset, c.byte_len, out, &mut copy_buf)?;
    }
    out.flush().ok()?;
    Some(track.ftyp.len() as u64 + moov_out.len() as u64 + mdat_hdr_len as u64 + track.total_mdat_bytes)
}

#[cfg(test)]
pub(crate) fn mux_fmp4_video_and_audio_to_writer<W: Write>(
    video_bytes: &[u8],
    audio_bytes: &[u8],
    out: &mut W,
) -> Option<u64> {
    let mut vr = std::io::Cursor::new(video_bytes);
    let mut ar = std::io::Cursor::new(audio_bytes);
    mux_fmp4_readers_trimmed_to_writer(
        &mut vr,
        video_bytes.len() as u64,
        &mut ar,
        audio_bytes.len() as u64,
        None,
        0.0,
        0.0,
        out,
    )
}

pub(crate) fn mux_fmp4_files_trimmed_to_writer<W: Write>(
    video_path: &Path,
    audio_path: &Path,
    trim: Option<(f64, Option<f64>)>,
    v_window_offset_secs: f64,
    a_window_offset_secs: f64,
    out: &mut W,
) -> Option<u64> {
    let vf = File::open(video_path).ok()?;
    let v_len = vf.metadata().ok()?.len();
    let af = File::open(audio_path).ok()?;
    let a_len = af.metadata().ok()?.len();
    let mut vr = BufReader::with_capacity(1024 * 1024, vf);
    let mut ar = BufReader::with_capacity(1024 * 1024, af);
    mux_fmp4_readers_trimmed_to_writer(
        &mut vr,
        v_len,
        &mut ar,
        a_len,
        trim,
        v_window_offset_secs,
        a_window_offset_secs,
        out,
    )
}

#[allow(clippy::too_many_arguments)]
fn mux_fmp4_readers_trimmed_to_writer<RV: Read + Seek, RA: Read + Seek, W: Write>(
    v_reader: &mut RV,
    v_total_len: u64,
    a_reader: &mut RA,
    a_total_len: u64,
    trim: Option<(f64, Option<f64>)>,
    v_window_offset_secs: f64,
    a_window_offset_secs: f64,
    out: &mut W,
) -> Option<u64> {
    let mut vtrack = parse_fmp4_track_from_reader(v_reader, v_total_len)?;
    let mut atrack = parse_fmp4_track_from_reader(a_reader, a_total_len)?;
    let drop_edts = trim.is_some();

    if let Some((abs_start, abs_end)) = trim {
        let rel_v_start = (abs_start - v_window_offset_secs).max(0.0);
        let rel_v_end = abs_end.map(|e| (e - v_window_offset_secs).max(0.0));
        let (v_si, v_ei, v_actual_ticks) = find_sample_range_for_secs(
            &vtrack.samples,
            vtrack.mdhd_timescale,
            true,
            rel_v_start,
            rel_v_end,
        )?;
        let v_actual_rel_start = v_actual_ticks as f64 / vtrack.mdhd_timescale as f64;
        let abs_t0 = v_window_offset_secs + v_actual_rel_start;

        let kept_v_ticks: u64 = vtrack.samples[v_si..v_ei]
            .iter()
            .map(|s| s.duration as u64)
            .sum();
        let abs_t1 = abs_t0 + (kept_v_ticks as f64 / vtrack.mdhd_timescale as f64);

        vtrack = slice_fmp4_track(vtrack, v_si, v_ei)?;

        let rel_a_start = (abs_t0 - a_window_offset_secs).max(0.0);
        let rel_a_end = (abs_t1 - a_window_offset_secs).max(rel_a_start + 0.05);
        let (a_si, a_ei, _) = find_sample_range_for_secs(
            &atrack.samples,
            atrack.mdhd_timescale,
            false,
            rel_a_start,
            Some(rel_a_end),
        )?;
        atrack = slice_fmp4_track(atrack, a_si, a_ei)?;
    }

    let v_dur_mvhd =
        (vtrack.total_mdhd_dur.saturating_mul(vtrack.mvhd_timescale)) / vtrack.mdhd_timescale;
    let a_dur_mvhd =
        (atrack.total_mdhd_dur.saturating_mul(vtrack.mvhd_timescale)) / atrack.mdhd_timescale;
    let total_mvhd_dur = v_dur_mvhd.max(a_dur_mvhd);

    let total_mdat_bytes = vtrack.total_mdat_bytes + atrack.total_mdat_bytes;
    let mdat_hdr_len = if total_mdat_bytes + 8 > u32::MAX as u64 {
        16usize
    } else {
        8usize
    };

    let mut v_base = 0u64;
    let mut a_base = 0u64;
    let mut moov_out = Vec::new();
    for _ in 0..4 {
        let mut moov_body = Vec::new();
        moov_body.extend_from_slice(&patch_mvhd(&vtrack.mvhd, total_mvhd_dur, 3));
        moov_body.extend_from_slice(&rebuild_trak(
            &vtrack,
            1,
            total_mvhd_dur,
            v_base,
            drop_edts,
        )?);
        moov_body.extend_from_slice(&rebuild_trak(
            &atrack,
            2,
            total_mvhd_dur,
            a_base,
            drop_edts,
        )?);
        let moov = write_box(b"moov", &moov_body);
        let new_v_base = (vtrack.ftyp.len() + moov.len() + mdat_hdr_len) as u64;
        let new_a_base = new_v_base + vtrack.total_mdat_bytes;
        moov_out = moov;
        if new_v_base == v_base && new_a_base == a_base {
            break;
        }
        v_base = new_v_base;
        a_base = new_a_base;
    }

    out.write_all(&vtrack.ftyp).ok()?;
    out.write_all(&moov_out).ok()?;
    if mdat_hdr_len == 8 {
        out.write_all(&((8 + total_mdat_bytes) as u32).to_be_bytes())
            .ok()?;
        out.write_all(b"mdat").ok()?;
    } else {
        out.write_all(&1u32.to_be_bytes()).ok()?;
        out.write_all(b"mdat").ok()?;
        out.write_all(&(16 + total_mdat_bytes).to_be_bytes())
            .ok()?;
    }

    let mut copy_buf = vec![0u8; 1024 * 1024];
    let mut v_cur = u64::MAX;
    for c in &vtrack.chunks {
        copy_reader_span(v_reader, &mut v_cur, c.file_offset, c.byte_len, out, &mut copy_buf)?;
    }
    let mut a_cur = u64::MAX;
    for c in &atrack.chunks {
        copy_reader_span(a_reader, &mut a_cur, c.file_offset, c.byte_len, out, &mut copy_buf)?;
    }
    out.flush().ok()?;

    Some(vtrack.ftyp.len() as u64 + moov_out.len() as u64 + mdat_hdr_len as u64 + total_mdat_bytes)
}

#[derive(Debug, Clone)]
pub(crate) struct SidxEntry {
    pub referenced_size: u64,
    pub subsegment_duration: u64,
    pub starts_with_sap: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedSidx {
    pub init_end: u64,
    pub sidx_end: u64,
    pub timescale: u64,
    pub earliest_presentation_time: u64,
    pub first_offset: u64,
    pub entries: Vec<SidxEntry>,
}

#[derive(Debug, Clone)]
pub(crate) struct SidxWindow {
    pub init_end: u64,
    pub byte_start: u64,
    pub byte_end_inclusive: u64,
    pub window_start_secs: f64,
}

pub(crate) fn parse_fmp4_init_and_sidx(prefix: &[u8]) -> Option<ParsedSidx> {
    let top = iter_boxes(prefix);
    let mut ftyp_end = None;
    let mut moov_end = None;
    let mut cur_off = 0u64;
    let mut sidx_span: Option<(BoxSpan<'_>, u64)> = None;

    for b in top {
        let b_end = cur_off + b.total.len() as u64;
        if &b.kind == b"ftyp" {
            ftyp_end = Some(b_end);
        } else if &b.kind == b"moov" {
            moov_end = Some(b_end);
        } else if &b.kind == b"sidx" && sidx_span.is_none() {
            sidx_span = Some((b, b_end));
            break;
        } else if &b.kind == b"moof" {
            break;
        }
        cur_off = b_end;
    }

    let _ = ftyp_end?;
    let init_end = moov_end?;
    let (sidx, sidx_end) = sidx_span?;
    if sidx.payload.len() < 16 {
        return None;
    }
    let ver = sidx.payload[0];
    let timescale = read_u32_be(sidx.payload, 8)?.max(1) as u64;
    let (ept, first_offset, count_off) = if ver == 0 {
        if sidx.payload.len() < 24 {
            return None;
        }
        (
            read_u32_be(sidx.payload, 12)? as u64,
            read_u32_be(sidx.payload, 16)? as u64,
            22usize,
        )
    } else if ver == 1 {
        if sidx.payload.len() < 32 {
            return None;
        }
        (
            read_u64_be(sidx.payload, 12)?,
            read_u64_be(sidx.payload, 20)?,
            30usize,
        )
    } else {
        return None;
    };

    let ref_count = u16::from_be_bytes([sidx.payload[count_off], sidx.payload[count_off + 1]]) as usize;
    let mut cur = count_off + 2;
    let mut entries = Vec::with_capacity(ref_count);
    for _ in 0..ref_count {
        if cur + 12 > sidx.payload.len() {
            return None;
        }
        let w0 = read_u32_be(sidx.payload, cur)?;
        let w1 = read_u32_be(sidx.payload, cur + 4)?;
        let w2 = read_u32_be(sidx.payload, cur + 8)?;
        let ref_type = (w0 >> 31) & 1;
        if ref_type != 0 {
            return None;
        }
        let referenced_size = (w0 & 0x7FFF_FFFF) as u64;
        let subsegment_duration = w1 as u64;
        let starts_with_sap = (w2 >> 31) & 1 == 1;
        entries.push(SidxEntry {
            referenced_size,
            subsegment_duration,
            starts_with_sap,
        });
        cur += 12;
    }
    if entries.is_empty() {
        return None;
    }

    Some(ParsedSidx {
        init_end,
        sidx_end,
        timescale,
        earliest_presentation_time: ept,
        first_offset,
        entries,
    })
}

pub(crate) fn plan_sidx_byte_window(
    sidx: &ParsedSidx,
    start_secs: f64,
    end_secs: Option<f64>,
) -> Option<SidxWindow> {
    let ts = sidx.timescale as f64;
    let mut t_cur = sidx.earliest_presentation_time as f64 / ts;
    let mut byte_cur = sidx.sidx_end.checked_add(sidx.first_offset)?;

    struct SegSpan {
        t_start: f64,
        t_end: f64,
        b_start: u64,
        b_end: u64,
        sap: bool,
    }
    let mut spans = Vec::with_capacity(sidx.entries.len());
    for e in &sidx.entries {
        let dur_s = e.subsegment_duration as f64 / ts;
        let next_b = byte_cur.checked_add(e.referenced_size)?;
        spans.push(SegSpan {
            t_start: t_cur,
            t_end: t_cur + dur_s,
            b_start: byte_cur,
            b_end: next_b,
            sap: e.starts_with_sap,
        });
        t_cur += dur_s;
        byte_cur = next_b;
    }

    let first_overlap = spans.iter().position(|sp| sp.t_end > start_secs)?;
    let start_idx = (0..=first_overlap)
        .rev()
        .find(|&i| spans[i].sap)
        .unwrap_or(first_overlap);

    let end_idx = match end_secs {
        Some(end_s) => {
            let mut last = start_idx;
            for (i, sp) in spans.iter().enumerate().skip(start_idx) {
                last = i;
                if sp.t_end >= end_s {
                    break;
                }
            }
            last
        }
        None => spans.len() - 1,
    };

    let byte_start = spans[start_idx].b_start;
    let byte_end_inclusive = spans[end_idx].b_end.checked_sub(1)?;
    Some(SidxWindow {
        init_end: sidx.init_end,
        byte_start,
        byte_end_inclusive,
        window_start_secs: spans[start_idx].t_start,
    })
}

struct FlatSample {
    file_offset: u64,
    size: u32,
    duration: u32,
    is_sync: bool,
    cto: i32,
}

struct FlatTrack<'a> {
    trak_payload: &'a [u8],
    mdhd_timescale: u64,
    is_video: bool,
    samples: Vec<FlatSample>,
}

struct KeptRun {
    src_offset: u64,
    bytes_len: u64,
    sample_count: u32,
    dst_rel_offset: u64,
}

struct SlicedFlatTrack<'a> {
    trak_payload: &'a [u8],
    mdhd_timescale: u64,
    is_video: bool,
    meta: Vec<SampleMeta>,
    runs: Vec<KeptRun>,
    total_mdhd_dur: u64,
    total_bytes: u64,
}

fn read_box_hdr_at(file: &mut File, pos: u64, file_len: u64) -> Option<([u8; 4], u64, u64)> {
    if pos + 8 > file_len {
        return None;
    }
    file.seek(SeekFrom::Start(pos)).ok()?;
    let mut hdr = [0u8; 8];
    file.read_exact(&mut hdr).ok()?;
    let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
    let (hdr_len, box_len) = if size32 == 1 {
        if pos + 16 > file_len {
            return None;
        }
        let mut ext = [0u8; 8];
        file.read_exact(&mut ext).ok()?;
        (16u64, u64::from_be_bytes(ext))
    } else if size32 == 0 {
        (8u64, file_len - pos)
    } else {
        (8u64, size32 as u64)
    };
    if box_len < hdr_len || pos + box_len > file_len {
        return None;
    }
    Some((kind, hdr_len, box_len))
}

fn scan_mp4_ftyp_and_moov(file: &mut File) -> Option<(Vec<u8>, Vec<u8>)> {
    let file_len = file.metadata().ok()?.len();
    let mut pos = 0u64;
    let mut ftyp_bytes = None;
    let mut moov_bytes = None;

    while pos + 8 <= file_len {
        let (kind, _hdr_len, box_len) = read_box_hdr_at(file, pos, file_len)?;
        if &kind == b"ftyp" && box_len <= 1024 * 1024 {
            let mut buf = vec![0u8; box_len as usize];
            file.seek(SeekFrom::Start(pos)).ok()?;
            file.read_exact(&mut buf).ok()?;
            ftyp_bytes = Some(buf);
        } else if &kind == b"moov" {
            if box_len > 128 * 1024 * 1024 {
                return None;
            }
            let mut buf = vec![0u8; box_len as usize];
            file.seek(SeekFrom::Start(pos)).ok()?;
            file.read_exact(&mut buf).ok()?;
            moov_bytes = Some(buf);
        }
        if ftyp_bytes.is_some() && moov_bytes.is_some() {
            break;
        }
        pos = pos.checked_add(box_len)?;
    }

    Some((ftyp_bytes?, moov_bytes?))
}

fn moov_payload_slice(moov: &[u8]) -> &[u8] {
    if moov.len() >= 16 && u32::from_be_bytes([moov[0], moov[1], moov[2], moov[3]]) == 1 {
        &moov[16..]
    } else if moov.len() >= 8 {
        &moov[8..]
    } else {
        &[]
    }
}

pub(crate) fn probe_mp4_file_duration(path: &Path) -> Option<f64> {
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    let (_ftyp, moov) = scan_mp4_ftyp_and_moov(&mut file)?;
    let moov_kids = iter_boxes(moov_payload_slice(&moov));
    let mvhd = find_box(&moov_kids, b"mvhd")?;
    let ts = parse_timescale(mvhd.payload)?.max(1) as f64;
    let ver = *mvhd.payload.first()?;
    let dur = if ver == 0 {
        read_u32_be(mvhd.payload, 16)? as u64
    } else if ver == 1 {
        read_u64_be(mvhd.payload, 24)?
    } else {
        return None;
    };
    if dur > 0 {
        return Some(dur as f64 / ts);
    }
    if let Some(tr) = parse_fmp4_track_from_reader(&mut file, file_len) {
        return Some(tr.total_mdhd_dur as f64 / tr.mdhd_timescale as f64);
    }
    None
}

fn parse_flat_trak<'a>(trak_payload: &'a [u8]) -> Option<FlatTrack<'a>> {
    let trak_kids = iter_boxes(trak_payload);
    let mdia = find_box(&trak_kids, b"mdia")?;
    let mdia_kids = iter_boxes(mdia.payload);
    let mdhd = find_box(&mdia_kids, b"mdhd")?;
    let mdhd_timescale = parse_timescale(mdhd.payload)?.max(1) as u64;
    let hdlr_type = find_box(&mdia_kids, b"hdlr").and_then(|h| h.payload.get(8..12))?;
    if hdlr_type != b"vide" && hdlr_type != b"soun" {
        return None;
    }
    let is_video = hdlr_type == b"vide";
    let minf = find_box(&mdia_kids, b"minf")?;
    let minf_kids = iter_boxes(minf.payload);
    let stbl = find_box(&minf_kids, b"stbl")?;
    let stbl_kids = iter_boxes(stbl.payload);

    // Must not be fragmented-empty moov (handled by fMP4 path)
    let stsz = find_box(&stbl_kids, b"stsz")?;
    if stsz.payload.len() < 12 {
        return None;
    }
    let uniform_size = read_u32_be(stsz.payload, 4)?;
    let sample_count = read_u32_be(stsz.payload, 8)? as usize;
    if sample_count == 0 {
        return None;
    }
    let mut sizes = Vec::with_capacity(sample_count);
    if uniform_size > 0 {
        sizes.resize(sample_count, uniform_size);
    } else {
        if stsz.payload.len() < 12 + sample_count * 4 {
            return None;
        }
        for i in 0..sample_count {
            sizes.push(read_u32_be(stsz.payload, 12 + i * 4)?);
        }
    }

    let stts = find_box(&stbl_kids, b"stts")?;
    let stts_cnt = read_u32_be(stts.payload, 4)? as usize;
    let mut durations = Vec::with_capacity(sample_count);
    for i in 0..stts_cnt {
        let base = 8 + i * 8;
        if base + 8 > stts.payload.len() {
            break;
        }
        let run = read_u32_be(stts.payload, base)? as usize;
        let delta = read_u32_be(stts.payload, base + 4)?;
        let need = sample_count.saturating_sub(durations.len()).min(run);
        durations.extend(std::iter::repeat_n(delta, need));
        if durations.len() >= sample_count {
            break;
        }
    }
    if durations.len() != sample_count {
        return None;
    }

    let chunk_offsets: Vec<u64> = if let Some(stco) = find_box(&stbl_kids, b"stco") {
        let cnt = read_u32_be(stco.payload, 4)? as usize;
        if stco.payload.len() < 8 + cnt * 4 {
            return None;
        }
        (0..cnt)
            .filter_map(|i| read_u32_be(stco.payload, 8 + i * 4).map(|v| v as u64))
            .collect()
    } else {
        let co64 = find_box(&stbl_kids, b"co64")?;
        let cnt = read_u32_be(co64.payload, 4)? as usize;
        if co64.payload.len() < 8 + cnt * 8 {
            return None;
        }
        (0..cnt)
            .filter_map(|i| read_u64_be(co64.payload, 8 + i * 8))
            .collect()
    };
    if chunk_offsets.is_empty() {
        return None;
    }

    let stsc = find_box(&stbl_kids, b"stsc")?;
    let stsc_cnt = read_u32_be(stsc.payload, 4)? as usize;
    if stsc_cnt == 0 || stsc.payload.len() < 8 + stsc_cnt * 12 {
        return None;
    }
    let mut stsc_entries = Vec::with_capacity(stsc_cnt);
    for i in 0..stsc_cnt {
        let b = 8 + i * 12;
        let first_chunk = read_u32_be(stsc.payload, b)? as usize;
        let spc = read_u32_be(stsc.payload, b + 4)? as usize;
        stsc_entries.push((first_chunk, spc));
    }

    let mut sample_offsets = Vec::with_capacity(sample_count);
    let mut stsc_idx = 0usize;
    for (chunk_idx, &chunk_off) in chunk_offsets.iter().enumerate() {
        let chunk_num = chunk_idx + 1;
        while stsc_idx + 1 < stsc_entries.len() && chunk_num >= stsc_entries[stsc_idx + 1].0 {
            stsc_idx += 1;
        }
        let spc = if chunk_num >= stsc_entries[stsc_idx].0 {
            stsc_entries[stsc_idx].1
        } else {
            0
        };
        let mut off = chunk_off;
        for _ in 0..spc {
            let s_idx = sample_offsets.len();
            if s_idx >= sample_count {
                break;
            }
            sample_offsets.push(off);
            off = off.checked_add(sizes[s_idx] as u64)?;
        }
    }
    if sample_offsets.len() != sample_count {
        return None;
    }

    let mut sync_flags = vec![!is_video || find_box(&stbl_kids, b"stss").is_none(); sample_count];
    if let Some(stss) = find_box(&stbl_kids, b"stss") {
        let cnt = read_u32_be(stss.payload, 4)? as usize;
        for i in 0..cnt {
            if let Some(snum) = read_u32_be(stss.payload, 8 + i * 4) {
                let idx = (snum as usize).saturating_sub(1);
                if idx < sample_count {
                    sync_flags[idx] = true;
                }
            }
        }
    }

    let mut ctos = vec![0i32; sample_count];
    if let Some(ctts) = find_box(&stbl_kids, b"ctts") {
        let ver = *ctts.payload.first()?;
        let cnt = read_u32_be(ctts.payload, 4)? as usize;
        let mut idx = 0usize;
        for i in 0..cnt {
            let base = 8 + i * 8;
            if base + 8 > ctts.payload.len() {
                break;
            }
            let run = read_u32_be(ctts.payload, base)? as usize;
            let off = if ver == 1 {
                read_i32_be(ctts.payload, base + 4)?
            } else {
                read_u32_be(ctts.payload, base + 4)? as i32
            };
            let take = sample_count.saturating_sub(idx).min(run);
            for k in 0..take {
                ctos[idx + k] = off;
            }
            idx += take;
            if idx >= sample_count {
                break;
            }
        }
    }

    let mut samples = Vec::with_capacity(sample_count);
    for i in 0..sample_count {
        samples.push(FlatSample {
            file_offset: sample_offsets[i],
            size: sizes[i],
            duration: durations[i],
            is_sync: sync_flags[i],
            cto: ctos[i],
        });
    }

    Some(FlatTrack {
        trak_payload,
        mdhd_timescale,
        is_video,
        samples,
    })
}

fn slice_flat_track<'a>(
    track: &FlatTrack<'a>,
    start_idx: usize,
    end_idx: usize,
) -> Option<SlicedFlatTrack<'a>> {
    if start_idx >= end_idx || end_idx > track.samples.len() {
        return None;
    }
    let slice = &track.samples[start_idx..end_idx];
    let mut meta = Vec::with_capacity(slice.len());
    let mut runs: Vec<KeptRun> = Vec::new();
    let mut total_mdhd_dur = 0u64;
    let mut total_bytes = 0u64;

    for s in slice {
        meta.push(SampleMeta {
            duration: s.duration,
            size: s.size,
            is_sync: s.is_sync,
            cto: s.cto,
        });
        total_mdhd_dur = total_mdhd_dur.saturating_add(s.duration as u64);

        let can_merge = runs
            .last()
            .map(|r| r.src_offset + r.bytes_len == s.file_offset)
            .unwrap_or(false);
        if can_merge {
            let last = runs.last_mut().unwrap();
            last.bytes_len += s.size as u64;
            last.sample_count += 1;
        } else {
            runs.push(KeptRun {
                src_offset: s.file_offset,
                bytes_len: s.size as u64,
                sample_count: 1,
                dst_rel_offset: total_bytes,
            });
        }
        total_bytes += s.size as u64;
    }

    if meta.is_empty() || runs.is_empty() || total_bytes == 0 {
        return None;
    }

    Some(SlicedFlatTrack {
        trak_payload: track.trak_payload,
        mdhd_timescale: track.mdhd_timescale,
        is_video: track.is_video,
        meta,
        runs,
        total_mdhd_dur,
        total_bytes,
    })
}

fn build_stsc_counts(counts: &[u32]) -> Vec<u8> {
    let mut entries: Vec<(u32, u32, u32)> = Vec::new();
    for (idx, &cnt) in counts.iter().enumerate() {
        let fc = (idx + 1) as u32;
        if let Some(last) = entries.last() {
            if last.1 == cnt {
                continue;
            }
        }
        entries.push((fc, cnt, 1));
    }
    let mut body = Vec::with_capacity(4 + entries.len() * 12);
    body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (fc, spc, sdi) in entries {
        body.extend_from_slice(&fc.to_be_bytes());
        body.extend_from_slice(&spc.to_be_bytes());
        body.extend_from_slice(&sdi.to_be_bytes());
    }
    write_full_box(b"stsc", 0, 0, &body)
}

fn build_stco_u64(offsets: &[u64]) -> Vec<u8> {
    let max_off = offsets.iter().copied().max().unwrap_or(0);
    if max_off <= u32::MAX as u64 {
        let mut body = Vec::with_capacity(4 + offsets.len() * 4);
        body.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
        for &o in offsets {
            body.extend_from_slice(&(o as u32).to_be_bytes());
        }
        write_full_box(b"stco", 0, 0, &body)
    } else {
        let mut body = Vec::with_capacity(4 + offsets.len() * 8);
        body.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
        for &o in offsets {
            body.extend_from_slice(&o.to_be_bytes());
        }
        write_full_box(b"co64", 0, 0, &body)
    }
}

fn rebuild_sliced_flat_trak(
    track: &SlicedFlatTrack<'_>,
    track_id: u32,
    mvhd_dur: u64,
    track_mdat_base_offset: u64,
) -> Option<Vec<u8>> {
    let trak_kids = iter_boxes(track.trak_payload);
    let mut trak_body = Vec::new();
    let chunk_counts: Vec<u32> = track.runs.iter().map(|r| r.sample_count).collect();
    let chunk_offsets: Vec<u64> = track
        .runs
        .iter()
        .map(|r| track_mdat_base_offset + r.dst_rel_offset)
        .collect();

    for tk in trak_kids {
        match &tk.kind {
            b"tkhd" => trak_body.extend_from_slice(&patch_tkhd(tk.total, track_id, mvhd_dur)),
            b"edts" => {} // drop stale edit list on trimmed tracks
            b"mdia" => {
                let mdia_kids = iter_boxes(tk.payload);
                let mut mdia_body = Vec::new();
                for md in mdia_kids {
                    match &md.kind {
                        b"mdhd" => mdia_body
                            .extend_from_slice(&patch_mdhd_duration(md.total, track.total_mdhd_dur)),
                        b"minf" => {
                            let minf_kids = iter_boxes(md.payload);
                            let mut minf_body = Vec::new();
                            for mn in minf_kids {
                                if &mn.kind == b"stbl" {
                                    let stbl_kids = iter_boxes(mn.payload);
                                    let stsd = find_box(&stbl_kids, b"stsd")?;
                                    let mut stbl_body = Vec::new();
                                    stbl_body.extend_from_slice(stsd.total);
                                    stbl_body.extend_from_slice(&build_stts(&track.meta));
                                    if track.is_video {
                                        if let Some(stss) = build_stss(&track.meta) {
                                            stbl_body.extend_from_slice(&stss);
                                        }
                                        if let Some(ctts) = build_ctts(&track.meta) {
                                            stbl_body.extend_from_slice(&ctts);
                                        }
                                    }
                                    stbl_body.extend_from_slice(&build_stsc_counts(&chunk_counts));
                                    stbl_body.extend_from_slice(&build_stsz(&track.meta));
                                    stbl_body.extend_from_slice(&build_stco_u64(&chunk_offsets));
                                    minf_body.extend_from_slice(&write_box(b"stbl", &stbl_body));
                                } else {
                                    minf_body.extend_from_slice(mn.total);
                                }
                            }
                            mdia_body.extend_from_slice(&write_box(b"minf", &minf_body));
                        }
                        _ => mdia_body.extend_from_slice(md.total),
                    }
                }
                trak_body.extend_from_slice(&write_box(b"mdia", &mdia_body));
            }
            _ => trak_body.extend_from_slice(tk.total),
        }
    }
    Some(write_box(b"trak", &trak_body))
}

pub(crate) fn trim_flat_mp4_file(
    in_path: &Path,
    out_path: &Path,
    start_secs: f64,
    end_secs: Option<f64>,
) -> Result<u64, String> {
    let mut in_file =
        File::open(in_path).map_err(|e| format!("Failed to open file: {e}"))?;
    let (ftyp, moov) = scan_mp4_ftyp_and_moov(&mut in_file)
        .ok_or_else(|| "MP4 header (moov) not found".to_string())?;

    let moov_kids = iter_boxes(moov_payload_slice(&moov));
    let mvhd = find_box(&moov_kids, b"mvhd")
        .ok_or_else(|| "MP4 mvhd box is missing".to_string())?;
    let mvhd_timescale = parse_timescale(mvhd.payload)
        .ok_or_else(|| "Invalid MP4 timescale".to_string())?
        .max(1) as u64;

    let flat_tracks: Vec<FlatTrack<'_>> = moov_kids
        .iter()
        .filter(|b| &b.kind == b"trak")
        .filter_map(|t| parse_flat_trak(t.payload))
        .collect();
    if flat_tracks.is_empty() {
        return Err("No video or audio tracks found in MP4".to_string());
    }

    let primary_idx = flat_tracks
        .iter()
        .position(|t| t.is_video)
        .unwrap_or(0);
    let primary = &flat_tracks[primary_idx];
    let primary_meta: Vec<SampleMeta> = primary
        .samples
        .iter()
        .map(|s| SampleMeta {
            duration: s.duration,
            size: s.size,
            is_sync: s.is_sync,
            cto: s.cto,
        })
        .collect();
    let (p_si, p_ei, p_start_ticks) = find_sample_range_for_secs(
        &primary_meta,
        primary.mdhd_timescale,
        primary.is_video,
        start_secs,
        end_secs,
    )
    .ok_or_else(|| "Trim range exceeds file duration".to_string())?;

    let actual_t0 = p_start_ticks as f64 / primary.mdhd_timescale as f64;
    let kept_p_ticks: u64 = primary.samples[p_si..p_ei]
        .iter()
        .map(|s| s.duration as u64)
        .sum();
    let actual_t1 = actual_t0 + (kept_p_ticks as f64 / primary.mdhd_timescale as f64);

    let mut sliced_tracks = Vec::with_capacity(flat_tracks.len());
    for (idx, tr) in flat_tracks.iter().enumerate() {
        if idx == primary_idx {
            if let Some(st) = slice_flat_track(tr, p_si, p_ei) {
                sliced_tracks.push(st);
            }
        } else {
            let meta: Vec<SampleMeta> = tr
                .samples
                .iter()
                .map(|s| SampleMeta {
                    duration: s.duration,
                    size: s.size,
                    is_sync: s.is_sync,
                    cto: s.cto,
                })
                .collect();
            if let Some((si, ei, _)) = find_sample_range_for_secs(
                &meta,
                tr.mdhd_timescale,
                tr.is_video,
                actual_t0,
                Some(actual_t1),
            ) {
                if let Some(st) = slice_flat_track(tr, si, ei) {
                    sliced_tracks.push(st);
                }
            }
        }
    }
    if sliced_tracks.is_empty() {
        return Err("Failed to trim MP4 tracks in the specified range".to_string());
    }

    let total_mvhd_dur = sliced_tracks
        .iter()
        .map(|t| (t.total_mdhd_dur.saturating_mul(mvhd_timescale)) / t.mdhd_timescale)
        .max()
        .unwrap_or(0);
    let existing_udta = find_box(&moov_kids, b"udta").map(|b| b.total.to_vec());
    write_sliced_flat_mp4(
        &ftyp,
        mvhd.total,
        total_mvhd_dur,
        &sliced_tracks,
        existing_udta.as_deref(),
        &mut in_file,
        out_path,
    )
}

fn write_sliced_flat_mp4(
    ftyp: &[u8],
    mvhd_total: &[u8],
    total_mvhd_dur: u64,
    sliced_tracks: &[SlicedFlatTrack<'_>],
    extra_udta: Option<&[u8]>,
    in_file: &mut File,
    out_path: &Path,
) -> Result<u64, String> {
    let total_mdat_bytes: u64 = sliced_tracks.iter().map(|t| t.total_bytes).sum();
    let mdat_hdr_len = if total_mdat_bytes + 8 > u32::MAX as u64 {
        16usize
    } else {
        8usize
    };

    let mut track_bases = vec![0u64; sliced_tracks.len()];
    let mut moov_out = Vec::new();
    for _ in 0..4 {
        let mut moov_body = Vec::new();
        moov_body.extend_from_slice(&patch_mvhd(
            mvhd_total,
            total_mvhd_dur,
            (sliced_tracks.len() + 1) as u32,
        ));
        for (i, st) in sliced_tracks.iter().enumerate() {
            let built = rebuild_sliced_flat_trak(st, (i + 1) as u32, total_mvhd_dur, track_bases[i])
                .ok_or_else(|| "Failed to rebuild MP4 track".to_string())?;
            moov_body.extend_from_slice(&built);
        }
        if let Some(udta) = extra_udta {
            moov_body.extend_from_slice(udta);
        }
        let moov_new = write_box(b"moov", &moov_body);
        let mut cur_base = (ftyp.len() + moov_new.len() + mdat_hdr_len) as u64;
        let mut new_bases = Vec::with_capacity(sliced_tracks.len());
        for st in sliced_tracks {
            new_bases.push(cur_base);
            cur_base += st.total_bytes;
        }
        moov_out = moov_new;
        if new_bases == track_bases {
            break;
        }
        track_bases = new_bases;
    }

    let out_file = File::create(out_path)
        .map_err(|e| format!("Failed to create output file: {e}"))?;
    let mut writer = std::io::BufWriter::with_capacity(2 * 1024 * 1024, out_file);
    writer
        .write_all(ftyp)
        .and_then(|_| writer.write_all(&moov_out))
        .map_err(|e| format!("MP4 header write error: {e}"))?;

    if mdat_hdr_len == 8 {
        writer
            .write_all(&((8 + total_mdat_bytes) as u32).to_be_bytes())
            .and_then(|_| writer.write_all(b"mdat"))
            .map_err(|e| format!("MP4 mdat write error: {e}"))?;
    } else {
        writer
            .write_all(&1u32.to_be_bytes())
            .and_then(|_| writer.write_all(b"mdat"))
            .and_then(|_| writer.write_all(&(16 + total_mdat_bytes).to_be_bytes()))
            .map_err(|e| format!("MP4 mdat64 write error: {e}"))?;
    }

    let mut reader = BufReader::with_capacity(1024 * 1024, in_file);
    let mut copy_buf = vec![0u8; 1024 * 1024];
    let mut cur_pos = u64::MAX;
    for st in sliced_tracks {
        for run in &st.runs {
            copy_reader_span(
                &mut reader,
                &mut cur_pos,
                run.src_offset,
                run.bytes_len,
                &mut writer,
                &mut copy_buf,
            )
            .ok_or_else(|| "MP4 media data copy error".to_string())?;
        }
    }
    writer
        .flush()
        .map_err(|e| format!("MP4 flush error: {e}"))?;

    Ok(ftyp.len() as u64 + moov_out.len() as u64 + mdat_hdr_len as u64 + total_mdat_bytes)
}

pub fn extract_audio_m4a(src_path: &Path, dst_path: &Path) -> Result<u64, String> {
    let mut in_file =
        File::open(src_path).map_err(|e| format!("Failed to open file: {e}"))?;
    let (ftyp, moov) = scan_mp4_ftyp_and_moov(&mut in_file)
        .ok_or_else(|| "MP4 header (moov) not found".to_string())?;
    let moov_kids = iter_boxes(moov_payload_slice(&moov));
    let mvhd = find_box(&moov_kids, b"mvhd")
        .ok_or_else(|| "MP4 mvhd box is missing".to_string())?;
    let mvhd_timescale = parse_timescale(mvhd.payload)
        .ok_or_else(|| "Invalid MP4 timescale".to_string())?
        .max(1) as u64;

    let audio_track = moov_kids
        .iter()
        .filter(|b| &b.kind == b"trak")
        .filter_map(|t| parse_flat_trak(t.payload))
        .find(|t| !t.is_video)
        .ok_or_else(|| "No separate audio track found in MP4".to_string())?;

    let sliced = slice_flat_track(&audio_track, 0, audio_track.samples.len())
        .ok_or_else(|| "Audio track is empty".to_string())?;
    let total_mvhd_dur =
        (sliced.total_mdhd_dur.saturating_mul(mvhd_timescale)) / sliced.mdhd_timescale;
    let m4a_ftyp = if ftyp.len() >= 12 {
        write_box(b"ftyp", b"M4A \x00\x00\x00\x00M4A mp42isom")
    } else {
        ftyp
    };
    let existing_udta = find_box(&moov_kids, b"udta").map(|b| b.total.to_vec());

    write_sliced_flat_mp4(
        &m4a_ftyp,
        mvhd.total,
        total_mvhd_dur,
        &[sliced],
        existing_udta.as_deref(),
        &mut in_file,
        dst_path,
    )
}

fn build_ilst_data_atom(atom: &[u8; 4], type_code: u32, payload: &[u8]) -> Vec<u8> {
    let mut data_body = Vec::with_capacity(4 + payload.len());
    data_body.extend_from_slice(&0u32.to_be_bytes());
    data_body.extend_from_slice(payload);
    let data_box = write_full_box(b"data", 0, type_code, &data_body);
    write_box(atom, &data_box)
}

fn build_itunes_udta(tags: &Mp4MetadataTags) -> Option<Vec<u8>> {
    let mut ilst_body = Vec::new();
    if let Some(title) = tags.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        ilst_body.extend_from_slice(&build_ilst_data_atom(b"\xA9nam", 1, title.as_bytes()));
    }
    if let Some(artist) = tags.artist.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        ilst_body.extend_from_slice(&build_ilst_data_atom(b"\xA9ART", 1, artist.as_bytes()));
    }
    if let Some(album) = tags.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        ilst_body.extend_from_slice(&build_ilst_data_atom(b"\xA9alb", 1, album.as_bytes()));
    }
    if let Some(cover) = tags.cover_bytes.as_deref().filter(|b| !b.is_empty()) {
        let code = if tags.cover_is_png { 14 } else { 13 };
        ilst_body.extend_from_slice(&build_ilst_data_atom(b"covr", code, cover));
    }
    if ilst_body.is_empty() {
        return None;
    }

    let mut hdlr_body = [0u8; 25];
    hdlr_body[4..8].copy_from_slice(b"mdir");
    hdlr_body[8..12].copy_from_slice(b"appl");
    let hdlr = write_full_box(b"hdlr", 0, 0, &hdlr_body);
    let ilst = write_box(b"ilst", &ilst_body);
    let mut meta_content = Vec::with_capacity(hdlr.len() + ilst.len());
    meta_content.extend_from_slice(&hdlr);
    meta_content.extend_from_slice(&ilst);
    let meta = write_full_box(b"meta", 0, 0, &meta_content);
    Some(write_box(b"udta", &meta))
}

fn shift_chunk_offsets_in_box(box_bytes: &mut [u8], min_old_off: u64, delta: i64) -> bool {
    if delta == 0 || box_bytes.len() < 8 {
        return true;
    }
    let size32 = u32::from_be_bytes([box_bytes[0], box_bytes[1], box_bytes[2], box_bytes[3]]);
    let hdr_len = if size32 == 1 { 16usize } else { 8usize };
    if box_bytes.len() < hdr_len {
        return false;
    }
    let kind: [u8; 4] = [box_bytes[4], box_bytes[5], box_bytes[6], box_bytes[7]];
    let payload = &mut box_bytes[hdr_len..];
    match &kind {
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => {
            let mut off = 0usize;
            while off + 8 <= payload.len() {
                let s32 = u32::from_be_bytes([
                    payload[off],
                    payload[off + 1],
                    payload[off + 2],
                    payload[off + 3],
                ]);
                let blen = if s32 == 1 {
                    let Some(s64) = read_u64_be(payload, off + 8).and_then(|v| usize::try_from(v).ok()) else {
                        return false;
                    };
                    s64
                } else if s32 == 0 {
                    payload.len() - off
                } else {
                    s32 as usize
                };
                if blen < 8 || off + blen > payload.len() {
                    return false;
                }
                if !shift_chunk_offsets_in_box(&mut payload[off..off + blen], min_old_off, delta) {
                    return false;
                }
                off += blen;
            }
            true
        }
        b"stco" => {
            let Some(cnt) = read_u32_be(payload, 4).map(|v| v as usize) else {
                return false;
            };
            if payload.len() < 8 + cnt * 4 {
                return false;
            }
            for i in 0..cnt {
                let pos = 8 + i * 4;
                let old_val = read_u32_be(payload, pos).unwrap_or(0) as u64;
                if old_val >= min_old_off {
                    let shifted = (old_val as i128) + (delta as i128);
                    if shifted < 0 || shifted > u32::MAX as i128 {
                        return false;
                    }
                    payload[pos..pos + 4].copy_from_slice(&(shifted as u32).to_be_bytes());
                }
            }
            true
        }
        b"co64" => {
            let Some(cnt) = read_u32_be(payload, 4).map(|v| v as usize) else {
                return false;
            };
            if payload.len() < 8 + cnt * 8 {
                return false;
            }
            for i in 0..cnt {
                let pos = 8 + i * 8;
                let old_val = read_u64_be(payload, pos).unwrap_or(0);
                if old_val >= min_old_off {
                    let shifted = (old_val as i128) + (delta as i128);
                    if shifted < 0 {
                        return false;
                    }
                    payload[pos..pos + 8].copy_from_slice(&(shifted as u64).to_be_bytes());
                }
            }
            true
        }
        _ => true,
    }
}

pub fn embed_mp4_metadata(path: &Path, tags: &Mp4MetadataTags) -> Result<(), String> {
    if tags.is_empty() {
        return Ok(());
    }
    let Some(udta_box) = build_itunes_udta(tags) else {
        return Ok(());
    };

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("Failed to open MP4 for metadata: {e}"))?;
    let file_len = file
        .metadata()
        .map_err(|e| format!("Failed to read MP4 size: {e}"))?
        .len();

    let mut pos = 0u64;
    let mut moov_loc: Option<(u64, u64, u64)> = None; // (pos, hdr_len, box_len)
    let mut mdat_pos: Option<u64> = None;
    while pos + 8 <= file_len {
        let Some((kind, hdr_len, box_len)) = read_box_hdr_at(&mut file, pos, file_len) else {
            break;
        };
        if &kind == b"moov" && moov_loc.is_none() {
            moov_loc = Some((pos, hdr_len, box_len));
        } else if &kind == b"mdat" && mdat_pos.is_none() {
            mdat_pos = Some(pos);
        }
        pos = pos.saturating_add(box_len);
    }

    let (moov_pos, moov_hdr_len, moov_len) =
        moov_loc.ok_or_else(|| "MP4 moov box is missing".to_string())?;
    if moov_len > 128 * 1024 * 1024 {
        return Err("MP4 moov box is too large".to_string());
    }
    let mut old_moov = vec![0u8; moov_len as usize];
    file.seek(SeekFrom::Start(moov_pos))
        .and_then(|_| file.read_exact(&mut old_moov))
        .map_err(|e| format!("MP4 moov read error: {e}"))?;

    let mut new_moov_body = Vec::with_capacity(old_moov.len() + udta_box.len());
    for b in iter_boxes(&old_moov[moov_hdr_len as usize..]) {
        if &b.kind != b"udta" {
            new_moov_body.extend_from_slice(b.total);
        }
    }
    new_moov_body.extend_from_slice(&udta_box);
    let mut new_moov = write_box(b"moov", &new_moov_body);

    let moov_end = moov_pos + moov_len;
    let mdat_after_moov = mdat_pos.map(|mp| mp >= moov_end).unwrap_or(false);

    if !mdat_after_moov && moov_end == file_len {
        file.seek(SeekFrom::Start(moov_pos))
            .and_then(|_| file.write_all(&new_moov))
            .and_then(|_| file.set_len(moov_pos + new_moov.len() as u64))
            .and_then(|_| file.flush())
            .map_err(|e| format!("MP4 metadata write error: {e}"))?;
        return Ok(());
    }

    let delta = new_moov.len() as i64 - moov_len as i64;
    if file_len <= 192 * 1024 * 1024 && shift_chunk_offsets_in_box(&mut new_moov, moov_end, delta) {
        drop(file);
        let tmp_path = path.with_extension("meta.tmp");
        let copy_res: Result<(), String> = (|| {
            let mut src = File::open(path).map_err(|e| e.to_string())?;
            let out_f = File::create(&tmp_path).map_err(|e| e.to_string())?;
            let mut w = std::io::BufWriter::with_capacity(1024 * 1024, out_f);
            let mut buf = vec![0u8; 1024 * 1024];
            let mut cur = 0u64;
            if moov_pos > 0 {
                copy_reader_span(&mut src, &mut cur, 0, moov_pos, &mut w, &mut buf)
                    .ok_or_else(|| "MP4 header copy error".to_string())?;
            }
            w.write_all(&new_moov).map_err(|e| e.to_string())?;
            if moov_end < file_len {
                copy_reader_span(
                    &mut src,
                    &mut cur,
                    moov_end,
                    file_len - moov_end,
                    &mut w,
                    &mut buf,
                )
                .ok_or_else(|| "MP4 body copy error".to_string())?;
            }
            w.flush().map_err(|e| e.to_string())?;
            Ok(())
        })();
        if copy_res.is_ok() && std::fs::rename(&tmp_path, path).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&tmp_path);
        file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("Failed to reopen MP4 for metadata: {e}"))?;
    }

    // Large file / fallback: replace old moov tag with 'free' and append new moov at EOF
    if moov_len >= 8 {
        file.seek(SeekFrom::Start(moov_pos + 4))
            .and_then(|_| file.write_all(b"free"))
            .and_then(|_| file.seek(SeekFrom::End(0)))
            .and_then(|_| file.write_all(&new_moov))
            .and_then(|_| file.flush())
            .map_err(|e| format!("MP4 metadata append error: {e}"))?;
        return Ok(());
    }

    Err("Failed to write MP4 metadata".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_mvhd(timescale: u32, duration: u32) -> Vec<u8> {
        let mut c = vec![0u8; 96];
        c[8..12].copy_from_slice(&timescale.to_be_bytes());
        c[12..16].copy_from_slice(&duration.to_be_bytes());
        write_full_box(b"mvhd", 0, 0, &c)
    }

    fn make_tkhd(track_id: u32, duration: u32) -> Vec<u8> {
        let mut c = vec![0u8; 80];
        c[8..12].copy_from_slice(&track_id.to_be_bytes());
        c[16..20].copy_from_slice(&duration.to_be_bytes());
        write_full_box(b"tkhd", 0, 3, &c)
    }

    fn make_mdhd(timescale: u32, duration: u32) -> Vec<u8> {
        let mut c = vec![0u8; 20];
        c[8..12].copy_from_slice(&timescale.to_be_bytes());
        c[12..16].copy_from_slice(&duration.to_be_bytes());
        write_full_box(b"mdhd", 0, 0, &c)
    }

    fn make_hdlr(kind: &[u8; 4]) -> Vec<u8> {
        let mut c = vec![0u8; 24];
        c[4..8].copy_from_slice(kind);
        write_full_box(b"hdlr", 0, 0, &c)
    }

    fn make_empty_stbl(codec: &[u8; 4]) -> Vec<u8> {
        let mut sd = vec![0u8; 12];
        sd[3] = 1;
        sd[4..8].copy_from_slice(&8u32.to_be_bytes());
        sd[8..12].copy_from_slice(codec);
        let stsd = write_full_box(b"stsd", 0, 0, &sd);
        let empty_stts = write_full_box(b"stts", 0, 0, &[0, 0, 0, 0]);
        let empty_stsc = write_full_box(b"stsc", 0, 0, &[0, 0, 0, 0]);
        let empty_stsz = write_full_box(b"stsz", 0, 0, &[0; 8]);
        let empty_stco = write_full_box(b"stco", 0, 0, &[0, 0, 0, 0]);
        write_box(
            b"stbl",
            &[stsd, empty_stts, empty_stsc, empty_stsz, empty_stco].concat(),
        )
    }

    fn build_synthetic_audio_fmp4() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let ftyp = write_box(b"ftyp", b"isom\x00\x00\x02\x00isommp42");
        let stbl = make_empty_stbl(b"mp4a");
        let smhd = write_full_box(b"smhd", 0, 0, &[0; 4]);
        let dinf = write_box(b"dinf", &write_full_box(b"dref", 0, 0, &[0; 4]));
        let minf = write_box(b"minf", &[smhd, dinf, stbl].concat());
        let mdia = write_box(b"mdia", &[make_mdhd(44100, 0), make_hdlr(b"soun"), minf].concat());
        let trak = write_box(b"trak", &[make_tkhd(1, 0), mdia].concat());
        let trex = write_full_box(
            b"trex",
            0,
            0,
            &[0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        );
        let mvex = write_box(b"mvex", &trex);
        let moov = write_box(b"moov", &[make_mvhd(1000, 0), trak, mvex].concat());

        let tfhd1 = write_full_box(b"tfhd", 0, 0x020008, &[0, 0, 0, 1, 0, 0, 4, 0]);
        let mut trun1_body = Vec::new();
        trun1_body.extend_from_slice(&2u32.to_be_bytes());
        trun1_body.extend_from_slice(&100u32.to_be_bytes());
        trun1_body.extend_from_slice(&120u32.to_be_bytes());
        let trun1 = write_full_box(b"trun", 0, 0x000200, &trun1_body);
        let moof1 = write_box(b"moof", &write_box(b"traf", &[tfhd1, trun1].concat()));
        let mut audio1 = vec![0xAAu8; 100];
        audio1.extend_from_slice(&[0xBBu8; 120]);
        let mdat1 = write_box(b"mdat", &audio1);

        let tfhd2 = write_full_box(b"tfhd", 0, 0x020008, &[0, 0, 0, 1, 0, 0, 4, 0]);
        let mut trun2_body = Vec::new();
        trun2_body.extend_from_slice(&1u32.to_be_bytes());
        trun2_body.extend_from_slice(&80u32.to_be_bytes());
        let trun2 = write_full_box(b"trun", 0, 0x000200, &trun2_body);
        let moof2 = write_box(b"moof", &write_box(b"traf", &[tfhd2, trun2].concat()));
        let audio2 = vec![0xCCu8; 80];
        let mdat2 = write_box(b"mdat", &audio2);

        let mut fmp4 = Vec::new();
        fmp4.extend_from_slice(&ftyp);
        fmp4.extend_from_slice(&moov);
        fmp4.extend_from_slice(&write_box(b"styp", b"msdh"));
        fmp4.extend_from_slice(&moof1);
        fmp4.extend_from_slice(&mdat1);
        fmp4.extend_from_slice(&write_box(b"styp", b"msdh"));
        fmp4.extend_from_slice(&moof2);
        fmp4.extend_from_slice(&mdat2);
        (fmp4, audio1, audio2)
    }

    #[test]
    fn fmp4_remux_produces_seekable_m4a_with_duration_and_offsets() {
        let (fmp4, audio1, audio2) = build_synthetic_audio_fmp4();
        let out = remux_fmp4_to_seekable_m4a(&fmp4).expect("should remux fmp4");
        let top = iter_boxes(&out);
        assert!(find_box(&top, b"moof").is_none());
        assert!(find_box(&top, b"styp").is_none());

        let out_moov = find_box(&top, b"moov").unwrap();
        let moov_kids = iter_boxes(out_moov.payload);
        assert!(find_box(&moov_kids, b"mvex").is_none());

        let out_mvhd = find_box(&moov_kids, b"mvhd").unwrap();
        let mvhd_dur = read_u32_be(out_mvhd.payload, 16).unwrap();
        assert_eq!(mvhd_dur, (3 * 1024 * 1000) / 44100);

        let out_trak = find_box(&moov_kids, b"trak").unwrap();
        let trak_kids = iter_boxes(out_trak.payload);
        let out_mdia = find_box(&trak_kids, b"mdia").unwrap();
        let mdia_kids = iter_boxes(out_mdia.payload);
        let out_mdhd = find_box(&mdia_kids, b"mdhd").unwrap();
        assert_eq!(read_u32_be(out_mdhd.payload, 16).unwrap(), 3 * 1024);

        let out_minf = find_box(&mdia_kids, b"minf").unwrap();
        let minf_kids = iter_boxes(out_minf.payload);
        let out_stbl = find_box(&minf_kids, b"stbl").unwrap();
        let stbl_kids = iter_boxes(out_stbl.payload);
        let out_stco = find_box(&stbl_kids, b"stco").unwrap();
        let chunk0_off = read_u32_be(out_stco.payload, 8).unwrap() as usize;
        let chunk1_off = read_u32_be(out_stco.payload, 12).unwrap() as usize;
        assert_eq!(&out[chunk0_off..chunk0_off + 220], &audio1[..]);
        assert_eq!(&out[chunk1_off..chunk1_off + 80], &audio2[..]);
    }

    #[test]
    fn fmp4_mux_video_and_audio_produces_two_track_mp4() {
        let (audio_fmp4, audio1, audio2) = build_synthetic_audio_fmp4();

        let ftyp = write_box(b"ftyp", b"dash\x00\x00\x00\x00iso6avc1mp41");
        let stbl = make_empty_stbl(b"avc1");
        let vmhd = write_full_box(b"vmhd", 0, 1, &[0; 8]);
        let dinf = write_box(b"dinf", &write_full_box(b"dref", 0, 0, &[0; 4]));
        let minf = write_box(b"minf", &[vmhd, dinf, stbl].concat());
        let mdia = write_box(b"mdia", &[make_mdhd(12800, 0), make_hdlr(b"vide"), minf].concat());
        let trak = write_box(b"trak", &[make_tkhd(1, 0), mdia].concat());
        let mvex = write_box(b"mvex", &write_full_box(b"trex", 0, 0, &[0; 20]));
        let moov = write_box(b"moov", &[make_mvhd(12800, 0), trak, mvex].concat());

        // 2 frames: frame 0 keyframe (flags=0, cto=512), frame 1 delta (flags=0x10000, cto=0)
        let tfhd = write_full_box(b"tfhd", 0, 0x020008, &[0, 0, 0, 1, 0, 0, 2, 0]);
        let mut trun_body = Vec::new();
        trun_body.extend_from_slice(&2u32.to_be_bytes());
        trun_body.extend_from_slice(&200u32.to_be_bytes());
        trun_body.extend_from_slice(&0u32.to_be_bytes()); // sync
        trun_body.extend_from_slice(&512u32.to_be_bytes()); // cto
        trun_body.extend_from_slice(&150u32.to_be_bytes());
        trun_body.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // non-sync
        trun_body.extend_from_slice(&0u32.to_be_bytes());
        let trun = write_full_box(b"trun", 0, 0x000E00, &trun_body);
        let moof = write_box(b"moof", &write_box(b"traf", &[tfhd, trun].concat()));
        let mut video_bytes = vec![0x11u8; 200];
        video_bytes.extend_from_slice(&[0x22u8; 150]);
        let mdat = write_box(b"mdat", &video_bytes);

        let video_fmp4 = [ftyp, moov, moof, mdat].concat();

        let mut muxed = Vec::new();
        let written = mux_fmp4_video_and_audio_to_writer(&video_fmp4, &audio_fmp4, &mut muxed)
            .expect("mux should succeed");
        assert_eq!(written as usize, muxed.len());

        let find_path = |root: &[u8], kinds: &[&[u8; 4]]| -> Vec<u8> {
            let mut cur = root;
            for k in kinds {
                let kids = iter_boxes(cur);
                let b = find_box(&kids, k).unwrap();
                cur = b.payload;
            }
            cur.to_vec()
        };

        let top = iter_boxes(&muxed);
        let out_moov = find_box(&top, b"moov").unwrap();
        let traks: Vec<_> = iter_boxes(out_moov.payload)
            .into_iter()
            .filter(|b| &b.kind == b"trak")
            .collect();
        assert_eq!(traks.len(), 2);

        // Verify track 1 (video) has stss + ctts + valid stco pointing to video_bytes
        let v_stbl_payload = find_path(traks[0].payload, &[b"mdia", b"minf", b"stbl"]);
        let v_stbl_kids = iter_boxes(&v_stbl_payload);
        assert!(find_box(&v_stbl_kids, b"stss").is_some());
        assert!(find_box(&v_stbl_kids, b"ctts").is_some());
        let v_stco = find_box(&v_stbl_kids, b"stco").unwrap();
        let v_off = read_u32_be(v_stco.payload, 8).unwrap() as usize;
        assert_eq!(&muxed[v_off..v_off + 350], &video_bytes[..]);

        // Verify track 2 (audio) tkhd.track_id == 2 and stco points to audio chunks
        let t1_kids = iter_boxes(traks[1].payload);
        let a_tkhd = find_box(&t1_kids, b"tkhd").unwrap();
        assert_eq!(read_u32_be(a_tkhd.payload, 12).unwrap(), 2);
        let a_stbl_payload = find_path(traks[1].payload, &[b"mdia", b"minf", b"stbl"]);
        let a_stbl_kids = iter_boxes(&a_stbl_payload);
        let a_stco = find_box(&a_stbl_kids, b"stco").unwrap();
        let a0 = read_u32_be(a_stco.payload, 8).unwrap() as usize;
        let a1 = read_u32_be(a_stco.payload, 12).unwrap() as usize;
        assert_eq!(&muxed[a0..a0 + 220], &audio1[..]);
        assert_eq!(&muxed[a1..a1 + 80], &audio2[..]);
    }

    #[test]
    fn fmp4_trim_single_and_mux_and_sidx_work() {
        // 4 samples @ 1000 timescale, 1000 ticks (1s) each -> 4s total
        // ftyp + moov + sidx + 2 moof/mdat pairs (2s each)
        let ftyp = write_box(b"ftyp", b"dash\x00\x00\x00\x00iso6avc1mp41");
        let stbl = make_empty_stbl(b"avc1");
        let vmhd = write_full_box(b"vmhd", 0, 1, &[0; 8]);
        let dinf = write_box(b"dinf", &write_full_box(b"dref", 0, 0, &[0; 4]));
        let minf = write_box(b"minf", &[vmhd, dinf, stbl].concat());
        let mdia = write_box(b"mdia", &[make_mdhd(1000, 0), make_hdlr(b"vide"), minf].concat());
        let trak = write_box(b"trak", &[make_tkhd(1, 0), mdia].concat());
        let mvex = write_box(b"mvex", &write_full_box(b"trex", 0, 0, &[0; 20]));
        let moov = write_box(b"moov", &[make_mvhd(1000, 0), trak, mvex].concat());

        let build_v_frag = |b0: u8, b1: u8| -> Vec<u8> {
            let tfhd = write_full_box(b"tfhd", 0, 0x020008, &[0, 0, 0, 1, 0, 0, 3, 232]); // def_dur=1000
            let mut trun_body = Vec::new();
            trun_body.extend_from_slice(&2u32.to_be_bytes());
            trun_body.extend_from_slice(&50u32.to_be_bytes());
            trun_body.extend_from_slice(&0u32.to_be_bytes()); // keyframe
            trun_body.extend_from_slice(&40u32.to_be_bytes());
            trun_body.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // delta frame
            let trun = write_full_box(b"trun", 0, 0x000600, &trun_body);
            let moof = write_box(b"moof", &write_box(b"traf", &[tfhd, trun].concat()));
            let mut v = vec![b0; 50];
            v.extend_from_slice(&[b1; 40]);
            let mdat = write_box(b"mdat", &v);
            [moof, mdat].concat()
        };
        let frag1 = build_v_frag(0x11, 0x12);
        let frag2 = build_v_frag(0x21, 0x22);

        let mut sidx_body = Vec::new();
        sidx_body.extend_from_slice(&1u32.to_be_bytes()); // ref_id
        sidx_body.extend_from_slice(&1000u32.to_be_bytes()); // timescale
        sidx_body.extend_from_slice(&0u32.to_be_bytes()); // ept
        sidx_body.extend_from_slice(&0u32.to_be_bytes()); // first_offset
        sidx_body.extend_from_slice(&0u16.to_be_bytes()); // reserved
        sidx_body.extend_from_slice(&2u16.to_be_bytes()); // count = 2
        for flen in [frag1.len() as u32, frag2.len() as u32] {
            sidx_body.extend_from_slice(&(flen & 0x7FFF_FFFF).to_be_bytes());
            sidx_body.extend_from_slice(&2000u32.to_be_bytes()); // 2s
            sidx_body.extend_from_slice(&(1u32 << 31).to_be_bytes()); // starts_with_sap
        }
        let sidx = write_full_box(b"sidx", 0, 0, &sidx_body);

        let prefix = [&ftyp[..], &moov[..], &sidx[..], &frag1[..]].concat();
        let parsed_sidx = parse_fmp4_init_and_sidx(&prefix).expect("should parse sidx");
        assert_eq!(parsed_sidx.entries.len(), 2);
        let win = plan_sidx_byte_window(&parsed_sidx, 2.2, Some(3.8)).expect("should plan window");
        assert_eq!(win.window_start_secs, 2.0);
        assert_eq!(win.byte_start, (ftyp.len() + moov.len() + sidx.len() + frag1.len()) as u64);
        assert_eq!(
            win.byte_end_inclusive,
            (ftyp.len() + moov.len() + sidx.len() + frag1.len() + frag2.len() - 1) as u64
        );

        let single_full = [&ftyp[..], &moov[..], &frag1[..], &frag2[..]].concat();
        let trimmed = trim_fmp4_single_to_bytes(&single_full, 2.5, Some(3.5)).expect("trim works");
        let tmp_dir = std::env::temp_dir().join("warpdl_mp4_trim_test");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let flat_in = tmp_dir.join("flat_in.mp4");
        let flat_out = tmp_dir.join("flat_out.mp4");
        let full_flat = remux_fmp4_to_seekable_m4a(&single_full).unwrap();
        std::fs::write(&flat_in, &full_flat).unwrap();
        let dur_in = probe_mp4_file_duration(&flat_in).unwrap();
        assert!((dur_in - 4.0).abs() < 0.05);

        let written = trim_flat_mp4_file(&flat_in, &flat_out, 2.5, Some(3.5)).unwrap();
        assert!(written > 0);
        let dur_out = probe_mp4_file_duration(&flat_out).unwrap();
        assert!((dur_out - 2.0).abs() < 0.05);
        assert_eq!(trimmed, std::fs::read(&flat_out).unwrap());

        // Also test streaming file-based fMP4 in-place remux and probe without full read
        let fmp4_in = tmp_dir.join("stream.m4a");
        std::fs::write(&fmp4_in, &single_full).unwrap();
        assert!((probe_mp4_file_duration(&fmp4_in).unwrap() - 4.0).abs() < 0.05);
        let remuxed_len = remux_fmp4_file_in_place(&fmp4_in, None).unwrap();
        assert_eq!(remuxed_len as usize, full_flat.len());
        assert_eq!(std::fs::read(&fmp4_in).unwrap(), full_flat);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn extract_audio_m4a_and_embed_metadata_preserve_playback_offsets() {
        let (audio_fmp4, audio1, audio2) = build_synthetic_audio_fmp4();
        let ftyp = write_box(b"ftyp", b"dash\x00\x00\x00\x00iso6avc1mp41");
        let stbl = make_empty_stbl(b"avc1");
        let vmhd = write_full_box(b"vmhd", 0, 1, &[0; 8]);
        let dinf = write_box(b"dinf", &write_full_box(b"dref", 0, 0, &[0; 4]));
        let minf = write_box(b"minf", &[vmhd, dinf, stbl].concat());
        let mdia = write_box(b"mdia", &[make_mdhd(12800, 0), make_hdlr(b"vide"), minf].concat());
        let trak = write_box(b"trak", &[make_tkhd(1, 0), mdia].concat());
        let mvex = write_box(b"mvex", &write_full_box(b"trex", 0, 0, &[0; 20]));
        let moov = write_box(b"moov", &[make_mvhd(12800, 0), trak, mvex].concat());
        let tfhd = write_full_box(b"tfhd", 0, 0x020008, &[0, 0, 0, 1, 0, 0, 2, 0]);
        let mut trun_body = Vec::new();
        trun_body.extend_from_slice(&1u32.to_be_bytes());
        trun_body.extend_from_slice(&120u32.to_be_bytes());
        trun_body.extend_from_slice(&0u32.to_be_bytes());
        trun_body.extend_from_slice(&0u32.to_be_bytes());
        let trun = write_full_box(b"trun", 0, 0x000E00, &trun_body);
        let moof = write_box(b"moof", &write_box(b"traf", &[tfhd, trun].concat()));
        let mdat = write_box(b"mdat", &[0x55u8; 120]);
        let video_fmp4 = [ftyp, moov, moof, mdat].concat();

        let mut muxed = Vec::new();
        mux_fmp4_video_and_audio_to_writer(&video_fmp4, &audio_fmp4, &mut muxed).unwrap();

        let tmp_dir = std::env::temp_dir().join("warpdl_mp4_meta_extract_test");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let mp4_path = tmp_dir.join("muxed.mp4");
        let m4a_path = tmp_dir.join("extracted.m4a");
        std::fs::write(&mp4_path, &muxed).unwrap();

        let extracted_len = extract_audio_m4a(&mp4_path, &m4a_path).unwrap();
        assert!(extracted_len > 0);
        embed_mp4_metadata(
            &m4a_path,
            &Mp4MetadataTags {
                title: Some("Make My Kill".to_string()),
                artist: Some("$WERVE".to_string()),
                album: Some("Best Phonk".to_string()),
                cover_bytes: Some(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4]),
                cover_is_png: false,
            },
        )
        .unwrap();

        let out = std::fs::read(&m4a_path).unwrap();
        let top = iter_boxes(&out);
        let out_moov = find_box(&top, b"moov").unwrap();
        let moov_kids = iter_boxes(out_moov.payload);
        let traks: Vec<_> = moov_kids.iter().filter(|b| &b.kind == b"trak").collect();
        assert_eq!(traks.len(), 1);
        let udta = find_box(&moov_kids, b"udta").expect("udta added");
        let meta = find_box(&iter_boxes(udta.payload), b"meta").expect("meta added");
        let ilst = find_box(&iter_boxes(&meta.payload[4..]), b"ilst").expect("ilst added");
        let ilst_kids = iter_boxes(ilst.payload);
        assert!(find_box(&ilst_kids, b"\xA9nam").is_some());
        assert!(find_box(&ilst_kids, b"\xA9ART").is_some());
        assert!(find_box(&ilst_kids, b"covr").is_some());

        // Chunk offsets must still point to exact audio1 and audio2 bytes after moov grew
        let mdia = find_box(&iter_boxes(traks[0].payload), b"mdia").unwrap();
        let minf = find_box(&iter_boxes(mdia.payload), b"minf").unwrap();
        let stbl = find_box(&iter_boxes(minf.payload), b"stbl").unwrap();
        let stco = find_box(&iter_boxes(stbl.payload), b"stco").unwrap();
        let a0 = read_u32_be(stco.payload, 8).unwrap() as usize;
        assert_eq!(&out[a0..a0 + 220], &audio1[..]);
        assert_eq!(&out[a0 + 220..a0 + 300], &audio2[..]);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
