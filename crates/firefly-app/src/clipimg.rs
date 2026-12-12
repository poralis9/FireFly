use crate::image::Image;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

pub fn encode_png(img: &Image) -> Option<Vec<u8>> {
    let mut data = Vec::with_capacity(img.px.len() * 4);
    for &p in &img.px {
        data.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
    }
    let size = tiny_skia::IntSize::from_wh(img.w as u32, img.h as u32)?;
    tiny_skia::Pixmap::from_vec(data, size)?.encode_png().ok()
}

pub fn dib_bytes(img: &Image) -> Vec<u8> {
    let mut out = Vec::with_capacity(40 + img.px.len() * 4);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(img.w as i32).to_le_bytes());
    out.extend_from_slice(&(img.h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((img.w * img.h * 4) as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for row in img.px.chunks_exact(img.w.max(1)).rev() {
        for &p in row {
            let (a, r, g, b) = ((p >> 24) as u8, (p >> 16) as u8, (p >> 8) as u8, p as u8);
            let white = 255 - a;
            out.extend_from_slice(&[b.saturating_add(white), g.saturating_add(white), r.saturating_add(white), 255]);
        }
    }
    out
}

pub fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |i: usize| dib.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let head = u32_at(0)? as usize;
    if head < 12 || head > dib.len() {
        return None;
    }
    let (bpp, compression, used) = if head == 12 {
        (u16::from_le_bytes([*dib.get(10)?, *dib.get(11)?]) as u32, 0, 0)
    } else {
        (u16::from_le_bytes([*dib.get(14)?, *dib.get(15)?]) as u32, u32_at(16)?, u32_at(32)?)
    };
    let colors = (if bpp <= 8 && used == 0 { 1u32 << bpp } else { used }) as usize;
    let entry = if head == 12 { 3 } else { 4 };
    let masks = if head == 40 && compression == 3 { 12 } else { 0 };
    let off = 14 + head + masks + colors * entry;
    let total = 14 + dib.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(off as u32).to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

pub fn read() -> Option<Vec<u8>> {
    imp::read()
}

pub fn write(png: &[u8], dib: &[u8]) -> bool {
    imp::write(png, dib)
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

    use super::{PNG_SIGNATURE, dib_to_bmp};

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;

    fn png_format() -> u32 {
        let name: Vec<u16> = "PNG\0".encode_utf16().collect();
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }

    unsafe fn bytes(format: u32) -> Option<Vec<u8>> {
        unsafe {
            let h = GetClipboardData(format);
            if h.is_null() {
                return None;
            }
            let p = GlobalLock(h);
            if p.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(p as *const u8, GlobalSize(h)).to_vec();
            GlobalUnlock(h);
            Some(v)
        }
    }

    pub fn read() -> Option<Vec<u8>> {
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let png = png_format();
            let mut out = None;
            if png != 0 && IsClipboardFormatAvailable(png) != 0 {
                out = bytes(png).filter(|b| b.starts_with(PNG_SIGNATURE));
            }
            if out.is_none() {
                for f in [CF_DIBV5, CF_DIB] {
                    if IsClipboardFormatAvailable(f) != 0 {
                        out = bytes(f).and_then(|d| dib_to_bmp(&d));
                        if out.is_some() {
                            break;
                        }
                    }
                }
            }
            CloseClipboard();
            out
        }
    }

    unsafe fn put(format: u32, data: &[u8]) -> bool {
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, data.len());
            if h.is_null() {
                return false;
            }
            let p = GlobalLock(h);
            if p.is_null() {
                GlobalFree(h);
                return false;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
            GlobalUnlock(h);
            if SetClipboardData(format, h).is_null() {
                GlobalFree(h);
                return false;
            }
            true
        }
    }

    pub fn write(png: &[u8], dib: &[u8]) -> bool {
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return false;
            }
            EmptyClipboard();
            let f = png_format();
            let ok_png = f != 0 && put(f, png);
            let ok_dib = put(CF_DIB, dib);
            CloseClipboard();
            ok_png || ok_dib
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn read() -> Option<Vec<u8>> {
        None
    }

    pub fn write(_png: &[u8], _dib: &[u8]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient() -> Image {
        let px = vec![0xFFFF0000, 0xFF00FF00, 0xFF0000FF, 0x80808080, 0xFFFF0000, 0xFF00FF00, 0xFF0000FF, 0x80808080];
        Image { w: 4, h: 2, px }
    }

    #[test]
    fn png_round_trips_through_the_image_decoder() {
        let img = gradient();
        let png = encode_png(&img).unwrap();
        assert!(png.starts_with(PNG_SIGNATURE));
        let back = crate::image::decode(&png).unwrap();
        assert_eq!((back.w, back.h), (4, 2));
        for (a, b) in img.px.iter().zip(&back.px) {
            for shift in [0, 8, 16, 24] {
                let (x, y) = ((a >> shift) & 0xFF, (b >> shift) & 0xFF);
                assert!(x.abs_diff(y) <= 2, "{a:#x} {b:#x}");
            }
        }
    }

    #[test]
    fn dib_converted_to_bmp_decodes_to_the_same_pixels() {
        let img = gradient();
        let bmp = dib_to_bmp(&dib_bytes(&img)).unwrap();
        let back = crate::image::decode(&bmp).unwrap();
        assert_eq!((back.w, back.h), (4, 2));
        assert_eq!(back.px[0] & 0xFFFFFF, 0xFF0000);
        assert_eq!(back.px[2] & 0xFFFFFF, 0x0000FF);
        assert_eq!(back.px[3] & 0xFFFFFF, 0xFFFFFF);
    }

    #[test]
    fn dib_header_with_bitfields_and_palette_gets_the_right_offset() {
        let mut dib = vec![0u8; 40 + 12 + 4];
        dib[0] = 40;
        dib[14] = 32;
        dib[16] = 3;
        let bmp = dib_to_bmp(&dib).unwrap();
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 14 + 40 + 12);
        let mut dib = vec![0u8; 40];
        dib[0] = 40;
        dib[14] = 8;
        let bmp = dib_to_bmp(&dib).unwrap();
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 14 + 40 + 256 * 4);
        assert!(dib_to_bmp(&[1, 2, 3]).is_none());
    }
}
