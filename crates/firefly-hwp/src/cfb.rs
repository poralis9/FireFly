const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const FREE: u32 = 0xFFFF_FFFF;
const END: u32 = 0xFFFF_FFFE;
const FAT_SECT: u32 = 0xFFFF_FFFD;
const DIF_SECT: u32 = 0xFFFF_FFFC;
const NO_STREAM: u32 = 0xFFFF_FFFF;
const MINI_CUTOFF: usize = 4096;
const MINI_SECTOR: usize = 64;
const SECTOR: usize = 512;
const MAX_STREAM: u64 = 1 << 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub path: String,
    pub data: Vec<u8>,
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

struct DirEntry {
    name: String,
    kind: u8,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    size: u64,
}

pub fn is_cfb(b: &[u8]) -> bool {
    b.starts_with(&SIGNATURE)
}

pub fn read(b: &[u8]) -> Result<Vec<Stream>, String> {
    let bad = |what: &str| format!("복합 문서 구조가 바르지 않습니다: {what}");
    if !is_cfb(b) {
        return Err("HWP 파일이 아닙니다 (복합 문서 서명이 없음)".into());
    }
    let shift = u16_at(b, 30).ok_or_else(|| bad("머리"))?;
    if !(7..=16).contains(&shift) {
        return Err(bad("섹터 크기"));
    }
    let ss = 1usize << shift;
    let mini_shift = u16_at(b, 32).unwrap_or(6);
    let ms = 1usize << mini_shift.min(12);
    let n_fat = u32_at(b, 44).unwrap_or(0) as usize;
    let dir_start = u32_at(b, 48).ok_or_else(|| bad("머리"))?;
    let cutoff = u32_at(b, 56).unwrap_or(MINI_CUTOFF as u32) as u64;
    let minifat_start = u32_at(b, 60).unwrap_or(END);
    let difat_start = u32_at(b, 68).unwrap_or(END);
    let n_difat = u32_at(b, 72).unwrap_or(0) as usize;
    let sector = |n: u32| -> Option<&[u8]> {
        let off = (n as usize).checked_add(1)?.checked_mul(ss)?;
        b.get(off..off + ss).or_else(|| b.get(off..)).filter(|s| !s.is_empty())
    };

    let mut fat_sectors: Vec<u32> = (0..109).filter_map(|i| u32_at(b, 76 + i * 4)).filter(|&s| s < DIF_SECT).collect();
    let mut d = difat_start;
    for _ in 0..n_difat {
        if d >= DIF_SECT {
            break;
        }
        let s = sector(d).ok_or_else(|| bad("DIFAT"))?;
        let per = ss / 4 - 1;
        fat_sectors.extend((0..per).filter_map(|i| u32_at(s, i * 4)).filter(|&v| v < DIF_SECT));
        d = u32_at(s, per * 4).unwrap_or(END);
    }
    if n_fat > 0 {
        fat_sectors.truncate(n_fat);
    }
    let mut fat = Vec::with_capacity(fat_sectors.len() * ss / 4);
    for &f in &fat_sectors {
        let s = sector(f).ok_or_else(|| bad("FAT"))?;
        fat.extend(s.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())));
    }

    let chain = |start: u32, limit: Option<u64>| -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut n = start;
        let mut steps = 0usize;
        while n < DIF_SECT {
            if limit.is_some_and(|l| out.len() as u64 >= l) {
                break;
            }
            out.extend_from_slice(sector(n).ok_or_else(|| bad("섹터 사슬"))?);
            n = *fat.get(n as usize).ok_or_else(|| bad("FAT 범위"))?;
            steps += 1;
            if steps > fat.len() + 1 {
                return Err(bad("섹터 사슬이 돌고 있음"));
            }
        }
        if let Some(l) = limit {
            out.truncate(l as usize);
        }
        Ok(out)
    };

    let dir = chain(dir_start, None)?;
    let entries: Vec<DirEntry> = dir
        .chunks_exact(128)
        .map(|e| {
            let len = (u16_at(e, 64).unwrap_or(0) as usize).min(64);
            let units: Vec<u16> =
                e[..len.saturating_sub(2)].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            DirEntry {
                name: String::from_utf16_lossy(&units),
                kind: e[66],
                left: u32_at(e, 68).unwrap_or(NO_STREAM),
                right: u32_at(e, 72).unwrap_or(NO_STREAM),
                child: u32_at(e, 76).unwrap_or(NO_STREAM),
                start: u32_at(e, 116).unwrap_or(END),
                size: if shift == 9 { u32_at(e, 120).unwrap_or(0) as u64 } else { u64_at(e, 120).unwrap_or(0) },
            }
        })
        .collect();
    let root = entries.first().filter(|e| e.kind == 5).ok_or_else(|| bad("뿌리 항목"))?;
    let mini_stream = chain(root.start, Some(root.size.min(MAX_STREAM)))?;
    let minifat: Vec<u32> = chain(minifat_start, None)?
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    let mini_chain = |start: u32, size: u64| -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(size as usize);
        let mut n = start;
        let mut steps = 0usize;
        while n < DIF_SECT && (out.len() as u64) < size {
            let off = n as usize * ms;
            out.extend_from_slice(mini_stream.get(off..off + ms).ok_or_else(|| bad("작은 스트림 범위"))?);
            n = *minifat.get(n as usize).ok_or_else(|| bad("작은 FAT 범위"))?;
            steps += 1;
            if steps > minifat.len() + 1 {
                return Err(bad("작은 섹터 사슬이 돌고 있음"));
            }
        }
        out.truncate(size as usize);
        Ok(out)
    };

    let mut out = Vec::new();
    let mut seen = vec![false; entries.len()];
    fn walk(
        entries: &[DirEntry],
        seen: &mut [bool],
        i: u32,
        prefix: &str,
        out: &mut Vec<(String, usize)>,
        depth: usize,
    ) {
        let Some(e) = entries.get(i as usize) else { return };
        if seen[i as usize] || depth > 64 {
            return;
        }
        seen[i as usize] = true;
        walk(entries, seen, e.left, prefix, out, depth + 1);
        let path = if prefix.is_empty() { e.name.clone() } else { format!("{prefix}/{}", e.name) };
        match e.kind {
            2 => out.push((path, i as usize)),
            1 => walk(entries, seen, e.child, &path, out, depth + 1),
            _ => {}
        }
        walk(entries, seen, e.right, prefix, out, depth + 1);
    }
    let mut found = Vec::new();
    walk(&entries, &mut seen, root.child, "", &mut found, 0);
    for (path, i) in found {
        let e = &entries[i];
        let size = e.size.min(MAX_STREAM);
        let data = if size < cutoff { mini_chain(e.start, size)? } else { chain(e.start, Some(size))? };
        out.push(Stream { path, data });
    }
    Ok(out)
}

fn cfb_order(a: &str, b: &str) -> std::cmp::Ordering {
    let (ua, ub): (Vec<u16>, Vec<u16>) = (a.encode_utf16().collect(), b.encode_utf16().collect());
    let up = |c: u16| if (b'a' as u16..=b'z' as u16).contains(&c) { c - 32 } else { c };
    ua.len().cmp(&ub.len()).then_with(|| ua.iter().map(|&c| up(c)).cmp(ub.iter().map(|&c| up(c))))
}

struct Node {
    name: String,
    stream: Option<usize>,
    children: Vec<usize>,
    left: u32,
    right: u32,
    child: u32,
}

pub fn write(streams: &[Stream]) -> Vec<u8> {
    let mut nodes = vec![Node {
        name: "Root Entry".into(),
        stream: None,
        children: Vec::new(),
        left: NO_STREAM,
        right: NO_STREAM,
        child: NO_STREAM,
    }];
    for (si, s) in streams.iter().enumerate() {
        let parts: Vec<&str> = s.path.split('/').collect();
        let mut cur = 0usize;
        for (k, part) in parts.iter().enumerate() {
            let last = k + 1 == parts.len();
            let found = nodes[cur].children.iter().copied().find(|&c| nodes[c].name == *part);
            cur = match found {
                Some(c) if !last => c,
                _ => {
                    nodes.push(Node {
                        name: part.to_string(),
                        stream: last.then_some(si),
                        children: Vec::new(),
                        left: NO_STREAM,
                        right: NO_STREAM,
                        child: NO_STREAM,
                    });
                    let n = nodes.len() - 1;
                    nodes[cur].children.push(n);
                    n
                }
            };
        }
    }
    fn balance(nodes: &mut [Node], items: &[usize]) -> u32 {
        if items.is_empty() {
            return NO_STREAM;
        }
        let mid = items.len() / 2;
        let left = balance(nodes, &items[..mid]);
        let right = balance(nodes, &items[mid + 1..]);
        nodes[items[mid]].left = left;
        nodes[items[mid]].right = right;
        items[mid] as u32
    }
    for i in 0..nodes.len() {
        let mut kids = nodes[i].children.clone();
        kids.sort_by(|&a, &b| cfb_order(&nodes[a].name, &nodes[b].name));
        let root = balance(&mut nodes, &kids);
        nodes[i].child = root;
    }

    let mut mini = Vec::new();
    let mut minifat: Vec<u32> = Vec::new();
    let mut starts = vec![END; streams.len()];
    for (i, s) in streams.iter().enumerate() {
        if s.data.len() < MINI_CUTOFF && !s.data.is_empty() {
            let first = minifat.len() as u32;
            let n = s.data.len().div_ceil(MINI_SECTOR);
            for k in 0..n {
                minifat.push(if k + 1 == n { END } else { first + k as u32 + 1 });
            }
            starts[i] = first;
            mini.extend_from_slice(&s.data);
            mini.resize(minifat.len() * MINI_SECTOR, 0);
        }
    }
    let per = SECTOR / 4;
    let dir_sectors = nodes.len().div_ceil(4);
    let minifat_sectors = minifat.len().div_ceil(per);
    let mini_sectors = mini.len().div_ceil(SECTOR);
    let big: usize = streams.iter().filter(|s| s.data.len() >= MINI_CUTOFF).map(|s| s.data.len().div_ceil(SECTOR)).sum();
    let content = dir_sectors + minifat_sectors + mini_sectors + big;
    let (mut n_fat, mut n_difat) = (1usize, 0usize);
    loop {
        let total = content + n_fat + n_difat;
        let need_fat = total.div_ceil(per);
        let need_difat = need_fat.saturating_sub(109).div_ceil(per - 1);
        if need_fat <= n_fat && need_difat <= n_difat {
            break;
        }
        n_fat = need_fat.max(n_fat);
        n_difat = need_difat.max(n_difat);
    }
    let total = content + n_fat + n_difat;
    let mut fat = vec![FREE; n_fat * per];
    let mut next = 0usize;
    let fat_first = next;
    for k in 0..n_fat {
        fat[fat_first + k] = FAT_SECT;
    }
    next += n_fat;
    let difat_first = next;
    for k in 0..n_difat {
        fat[difat_first + k] = DIF_SECT;
    }
    next += n_difat;
    let alloc = |count: usize, fat: &mut Vec<u32>, next: &mut usize| -> u32 {
        if count == 0 {
            return END;
        }
        let first = *next;
        for k in 0..count {
            fat[first + k] = if k + 1 == count { END } else { (first + k + 1) as u32 };
        }
        *next += count;
        first as u32
    };
    let dir_start = alloc(dir_sectors, &mut fat, &mut next);
    let minifat_start = alloc(minifat_sectors, &mut fat, &mut next);
    let mini_start = alloc(mini_sectors, &mut fat, &mut next);
    for (i, s) in streams.iter().enumerate() {
        if s.data.len() >= MINI_CUTOFF {
            starts[i] = alloc(s.data.len().div_ceil(SECTOR), &mut fat, &mut next);
        }
    }
    debug_assert_eq!(next, total);

    let mut out = vec![0u8; SECTOR * (total + 1)];
    let h = &mut out[..SECTOR];
    h[..8].copy_from_slice(&SIGNATURE);
    h[24..26].copy_from_slice(&0x3Eu16.to_le_bytes());
    h[26..28].copy_from_slice(&3u16.to_le_bytes());
    h[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
    h[30..32].copy_from_slice(&9u16.to_le_bytes());
    h[32..34].copy_from_slice(&6u16.to_le_bytes());
    h[44..48].copy_from_slice(&(n_fat as u32).to_le_bytes());
    h[48..52].copy_from_slice(&dir_start.to_le_bytes());
    h[56..60].copy_from_slice(&(MINI_CUTOFF as u32).to_le_bytes());
    h[60..64].copy_from_slice(&minifat_start.to_le_bytes());
    h[64..68].copy_from_slice(&(minifat_sectors as u32).to_le_bytes());
    h[68..72].copy_from_slice(&(if n_difat > 0 { difat_first as u32 } else { END }).to_le_bytes());
    h[72..76].copy_from_slice(&(n_difat as u32).to_le_bytes());
    for i in 0..109 {
        let v = if i < n_fat { (fat_first + i) as u32 } else { FREE };
        h[76 + i * 4..80 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    let sec = |n: usize| (n + 1) * SECTOR..(n + 2) * SECTOR;
    let put = |out: &mut Vec<u8>, first: u32, data: &[u8]| {
        if first == END {
            return;
        }
        let off = (first as usize + 1) * SECTOR;
        out[off..off + data.len()].copy_from_slice(data);
    };
    for k in 0..n_difat {
        let r = sec(difat_first + k);
        let s = &mut out[r];
        for j in 0..per - 1 {
            let idx = 109 + k * (per - 1) + j;
            let v = if idx < n_fat { (fat_first + idx) as u32 } else { FREE };
            s[j * 4..j * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        let nxt = if k + 1 < n_difat { (difat_first + k + 1) as u32 } else { END };
        s[(per - 1) * 4..per * 4].copy_from_slice(&nxt.to_le_bytes());
    }
    let fat_bytes: Vec<u8> = fat.iter().flat_map(|v| v.to_le_bytes()).collect();
    put(&mut out, fat_first as u32, &fat_bytes);
    let mut dir = vec![0u8; dir_sectors * SECTOR];
    for (i, n) in nodes.iter().enumerate() {
        let e = &mut dir[i * 128..(i + 1) * 128];
        let units: Vec<u16> = n.name.encode_utf16().take(31).collect();
        for (k, u) in units.iter().enumerate() {
            e[k * 2..k * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        e[64..66].copy_from_slice(&((units.len() as u16 + 1) * 2).to_le_bytes());
        e[66] = if i == 0 {
            5
        } else if n.stream.is_some() {
            2
        } else {
            1
        };
        e[67] = 1;
        e[68..72].copy_from_slice(&n.left.to_le_bytes());
        e[72..76].copy_from_slice(&n.right.to_le_bytes());
        e[76..80].copy_from_slice(&n.child.to_le_bytes());
        let (start, size) = match (i, n.stream) {
            (0, _) => (if mini.is_empty() { END } else { mini_start }, mini.len() as u64),
            (_, Some(s)) => (starts[s], streams[s].data.len() as u64),
            _ => (0, 0),
        };
        e[116..120].copy_from_slice(&start.to_le_bytes());
        e[120..128].copy_from_slice(&size.to_le_bytes());
    }
    for i in nodes.len()..dir_sectors * 4 {
        let e = &mut dir[i * 128..(i + 1) * 128];
        e[68..80].fill(0xFF);
    }
    put(&mut out, dir_start, &dir);
    let mut mf: Vec<u8> = minifat.iter().flat_map(|v| v.to_le_bytes()).collect();
    mf.resize(minifat_sectors * SECTOR, 0xFF);
    put(&mut out, minifat_start, &mf);
    put(&mut out, mini_start, &mini);
    for (i, s) in streams.iter().enumerate() {
        if s.data.len() >= MINI_CUTOFF {
            put(&mut out, starts[i], &s.data);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_small_and_large_streams() {
        let streams = vec![
            Stream { path: "FileHeader".into(), data: vec![1; 256] },
            Stream { path: "BodyText/Section0".into(), data: (0..10000u32).map(|i| i as u8).collect() },
            Stream { path: "BodyText/Section1".into(), data: vec![7; 4095] },
            Stream { path: "\u{5}HwpSummaryInformation".into(), data: vec![3; 100] },
            Stream { path: "Empty".into(), data: Vec::new() },
            Stream { path: "BinData/BIN0001.png".into(), data: vec![9; 70000] },
        ];
        let bytes = write(&streams);
        let mut back = read(&bytes).unwrap();
        back.sort_by(|a, b| a.path.cmp(&b.path));
        let mut want = streams.clone();
        want.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(back, want);
    }

    #[test]
    fn many_streams_need_difat() {
        let streams = vec![Stream { path: "Big".into(), data: vec![5; 8 * 1024 * 1024] }];
        let back = read(&write(&streams)).unwrap();
        assert_eq!(back, streams);
    }
}
