use std::time::{SystemTime, UNIX_EPOCH};

pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
    pub stored: bool,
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

const EOCD: u32 = 0x0605_4b50;
const EOCD64_LOCATOR: u32 = 0x0706_4b50;
const EOCD64: u32 = 0x0606_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;
const MAX_ENTRY: usize = 1 << 30;

pub fn read(b: &[u8]) -> Result<Vec<Entry>, String> {
    let bad = |what: &str| format!("zip 구조가 올바르지 않습니다: {what}");
    let search_from = b.len().saturating_sub(22 + 0xFFFF);
    let eocd = (search_from..=b.len().saturating_sub(22))
        .rev()
        .find(|&i| u32_at(b, i) == Some(EOCD))
        .ok_or_else(|| bad("끝 레코드 없음"))?;
    let mut count = u16_at(b, eocd + 10).ok_or_else(|| bad("끝 레코드"))? as u64;
    let mut cd_off = u32_at(b, eocd + 16).ok_or_else(|| bad("끝 레코드"))? as u64;
    if (count == 0xFFFF || cd_off == 0xFFFF_FFFF) && eocd >= 20 && u32_at(b, eocd - 20) == Some(EOCD64_LOCATOR) {
        let z = u64_at(b, eocd - 12).ok_or_else(|| bad("zip64"))? as usize;
        if u32_at(b, z) != Some(EOCD64) {
            return Err(bad("zip64 끝 레코드"));
        }
        count = u64_at(b, z + 32).ok_or_else(|| bad("zip64"))?;
        cd_off = u64_at(b, z + 48).ok_or_else(|| bad("zip64"))?;
    }

    let mut out = Vec::with_capacity(count as usize);
    let mut p = cd_off as usize;
    for _ in 0..count {
        if u32_at(b, p) != Some(CENTRAL) {
            return Err(bad("중앙 디렉터리"));
        }
        let field = |o: usize| u32_at(b, p + o).ok_or_else(|| bad("중앙 디렉터리"));
        let half = |o: usize| u16_at(b, p + o).map(usize::from).ok_or_else(|| bad("중앙 디렉터리"));
        let flags = half(8)?;
        let method = half(10)?;
        let crc = field(16)?;
        let mut csize = field(20)? as u64;
        let mut usize_ = field(24)? as u64;
        let (nlen, xlen, clen) = (half(28)?, half(30)?, half(32)?);
        let mut local = field(42)? as u64;
        let name_bytes = b.get(p + 46..p + 46 + nlen).ok_or_else(|| bad("이름"))?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        let mut x = p + 46 + nlen;
        let xend = x + xlen;
        while x + 4 <= xend {
            let id = u16_at(b, x).unwrap_or(0);
            let sz = u16_at(b, x + 2).unwrap_or(0) as usize;
            if id == 1 {
                let mut q = x + 4;
                for v in [&mut usize_, &mut csize, &mut local] {
                    if *v == 0xFFFF_FFFF {
                        *v = u64_at(b, q).ok_or_else(|| bad("zip64 필드"))?;
                        q += 8;
                    }
                }
            }
            x += 4 + sz;
        }
        p = xend + clen;

        if flags & 1 != 0 {
            return Err(format!("암호가 걸린 항목은 열 수 없습니다: {name}"));
        }
        let lh = local as usize;
        if u32_at(b, lh) != Some(LOCAL) {
            return Err(bad("항목 머리"));
        }
        let data_at = lh + 30 + u16_at(b, lh + 26).unwrap_or(0) as usize + u16_at(b, lh + 28).unwrap_or(0) as usize;
        let raw = b.get(data_at..data_at + csize as usize).ok_or_else(|| bad("항목 데이터"))?;
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let limit = (usize_ as usize).min(MAX_ENTRY);
                miniz_oxide::inflate::decompress_to_vec_with_limit(raw, limit)
                    .map_err(|e| format!("압축을 풀 수 없습니다 ({name}): {e:?}"))?
            }
            m => return Err(format!("지원하지 않는 압축 방식 {m}: {name}")),
        };
        if crc32fast::hash(&data) != crc {
            return Err(format!("데이터가 손상되었습니다 (CRC 불일치): {name}"));
        }
        out.push(Entry { name, data, stored: method == 0 });
    }
    Ok(out)
}

pub(crate) fn utc_now() -> [i64; 6] {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    [year, month, day, rem / 3600, rem % 3600 / 60, rem % 60]
}

fn dos_time() -> (u16, u16) {
    let [y, mo, d, h, mi, s] = utc_now();
    ((h << 11 | mi << 5 | s / 2) as u16, (((y - 1980).max(0)) << 9 | mo << 5 | d) as u16)
}

pub fn write(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let (time, date) = dos_time();
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data, compress) in entries {
        let crc = crc32fast::hash(data);
        let deflated = if compress { Some(miniz_oxide::deflate::compress_to_vec(data, 6)) } else { None };
        let (method, body): (u16, &[u8]) = match &deflated {
            Some(d) if d.len() < data.len() => (8, d),
            _ => (0, data),
        };
        let flags: u16 = if name.is_ascii() { 0 } else { 0x0800 };
        let offset = out.len() as u32;
        let header = |buf: &mut Vec<u8>, sig: u32, central: bool| {
            buf.extend_from_slice(&sig.to_le_bytes());
            if central {
                buf.extend_from_slice(&20u16.to_le_bytes());
            }
            buf.extend_from_slice(&20u16.to_le_bytes());
            buf.extend_from_slice(&flags.to_le_bytes());
            buf.extend_from_slice(&method.to_le_bytes());
            buf.extend_from_slice(&time.to_le_bytes());
            buf.extend_from_slice(&date.to_le_bytes());
            buf.extend_from_slice(&crc.to_le_bytes());
            buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            if central {
                buf.extend_from_slice(&0u16.to_le_bytes());
                buf.extend_from_slice(&0u16.to_le_bytes());
                buf.extend_from_slice(&0u16.to_le_bytes());
                buf.extend_from_slice(&0u32.to_le_bytes());
                buf.extend_from_slice(&offset.to_le_bytes());
            }
            buf.extend_from_slice(name.as_bytes());
        };
        header(&mut out, LOCAL, false);
        out.extend_from_slice(body);
        header(&mut central, CENTRAL, true);
    }
    let cd_off = out.len() as u32;
    let cd_len = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&EOCD.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let big = "Firefly 편집기 ".repeat(500);
        let zipped = write(&[("mimetype", b"application/hwp+zip", false), ("a/큰.txt", big.as_bytes(), true)]);
        let entries = read(&zipped).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "mimetype");
        assert!(entries[0].stored);
        assert_eq!(entries[1].name, "a/큰.txt");
        assert!(!entries[1].stored);
        assert_eq!(entries[1].data, big.as_bytes());
        assert_eq!(&zipped[30..38], b"mimetype");
        assert_eq!(&zipped[38..57], b"application/hwp+zip");
    }
}
