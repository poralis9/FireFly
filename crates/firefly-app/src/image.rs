use std::collections::HashMap;

use firefly_model::{PicEffect, PicLook};
use std::sync::Arc;

use crate::canvas::Canvas;

pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

#[inline]
fn pack(r: u32, g: u32, b: u32, a: u32) -> u32 {
    (a << 24) | (r << 16) | (g << 8) | b
}

#[inline]
fn premul(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let m = |c: u8| (c as u32 * a as u32 + 127) / 255;
    pack(m(r), m(g), m(b), a as u32)
}

pub fn decode(data: &[u8]) -> Option<Image> {
    if data.starts_with(b"\x89PNG") {
        let pm = tiny_skia::Pixmap::decode_png(data).ok()?;
        let px = pm.data().chunks_exact(4).map(|c| pack(c[0] as u32, c[1] as u32, c[2] as u32, c[3] as u32)).collect();
        return Some(Image { w: pm.width() as usize, h: pm.height() as usize, px });
    }
    if data.starts_with(&[0xFF, 0xD8]) {
        let mut d = zune_jpeg::JpegDecoder::new(data);
        let raw = d.decode().ok()?;
        let (w, h) = d.dimensions()?;
        let n = raw.len() / (w * h).max(1);
        let px = match n {
            1 => raw.iter().map(|&v| pack(v as u32, v as u32, v as u32, 255)).collect(),
            3 => raw.chunks_exact(3).map(|c| pack(c[0] as u32, c[1] as u32, c[2] as u32, 255)).collect(),
            4 => raw.chunks_exact(4).map(|c| premul(c[0], c[1], c[2], c[3])).collect(),
            _ => return None,
        };
        return Some(Image { w, h, px });
    }
    if data.starts_with(b"BM") {
        return decode_bmp(data);
    }
    if data.starts_with(b"GIF8") {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut dec = opts.read_info(data).ok()?;
        let (w, h) = (dec.width() as usize, dec.height() as usize);
        let mut px = vec![0u32; w * h];
        let f = dec.read_next_frame().ok()??;
        let (fl, ft, fw) = (f.left as usize, f.top as usize, f.width as usize);
        for (i, c) in f.buffer.chunks_exact(4).enumerate() {
            let (x, y) = (fl + i % fw, ft + i / fw);
            if x < w && y < h {
                px[y * w + x] = premul(c[0], c[1], c[2], c[3]);
            }
        }
        return Some(Image { w, h, px });
    }
    if crate::metafile::is_metafile(data) {
        return crate::metafile::render(data);
    }
    None
}

fn decode_bmp(d: &[u8]) -> Option<Image> {
    let u16_at = |i: usize| d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32);
    let u32_at = |i: usize| d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let off = u32_at(10)? as usize;
    let hsize = u32_at(14)? as usize;
    let (w, h_raw, bpp, comp) = if hsize == 12 {
        (u16_at(18)? as i32, u16_at(20)? as i16 as i32, u16_at(24)?, 0)
    } else {
        (u32_at(18)? as i32, u32_at(22)? as i32, u16_at(28)?, u32_at(30)?)
    };
    let (w, h) = (w.unsigned_abs() as usize, h_raw.unsigned_abs() as usize);
    if w == 0 || h == 0 || w > 30000 || h > 30000 {
        return None;
    }
    let top_down = h_raw < 0;
    let entry = if hsize == 12 { 3 } else { 4 };
    let colors = if bpp <= 8 {
        let n = match u32_at(46).unwrap_or(0) {
            0 => 1usize << bpp,
            n => n as usize,
        };
        let base = 14 + hsize;
        (0..n.min(256))
            .map(|i| d.get(base + i * entry..base + i * entry + 3).map_or(0xFF00_0000, |c| pack(c[2] as u32, c[1] as u32, c[0] as u32, 255)))
            .collect()
    } else {
        Vec::new()
    };
    let mut px = vec![0xFF00_0000u32; w * h];
    let row_of = |y: usize| if top_down { y } else { h - 1 - y };
    let pal = |i: usize| colors.get(i).copied().unwrap_or(0xFF00_0000);
    match (comp, bpp) {
        (1, 8) | (2, 4) => {
            let (mut x, mut y, mut i) = (0usize, 0usize, off);
            while i + 1 < d.len() && y < h {
                let (n, v) = (d[i] as usize, d[i + 1]);
                i += 2;
                if n > 0 {
                    for k in 0..n {
                        let idx = if bpp == 8 { v } else if k % 2 == 0 { v >> 4 } else { v & 15 };
                        if x < w {
                            px[row_of(y) * w + x] = pal(idx as usize);
                        }
                        x += 1;
                    }
                    continue;
                }
                match v {
                    0 => (x, y) = (0, y + 1),
                    1 => break,
                    2 => {
                        x += *d.get(i)? as usize;
                        y += *d.get(i + 1)? as usize;
                        i += 2;
                    }
                    n => {
                        let n = n as usize;
                        for k in 0..n {
                            let b = *d.get(i + if bpp == 8 { k } else { k / 2 })?;
                            let idx = if bpp == 8 { b } else if k % 2 == 0 { b >> 4 } else { b & 15 };
                            if x < w {
                                px[row_of(y) * w + x] = pal(idx as usize);
                            }
                            x += 1;
                        }
                        let used = if bpp == 8 { n } else { n.div_ceil(2) };
                        i += used + used % 2;
                    }
                }
            }
        }
        (0 | 3, 1 | 4 | 8 | 16 | 24 | 32) => {
            let stride = (w * bpp as usize).div_ceil(32) * 4;
            let masks = if comp == 3 {
                let at = if hsize >= 52 { 14 + 40 } else { 14 + hsize };
                [u32_at(at)?, u32_at(at + 4)?, u32_at(at + 8)?, if hsize >= 56 { u32_at(14 + 52)? } else { 0 }]
            } else if bpp == 16 {
                [0x7C00, 0x03E0, 0x001F, 0]
            } else {
                [0xFF_0000, 0xFF00, 0xFF, 0]
            };
            let chan = |v: u32, m: u32| -> u32 {
                if m == 0 {
                    return 255;
                }
                let shift = m.trailing_zeros();
                let max = m >> shift;
                ((v & m) >> shift) * 255 / max.max(1)
            };
            for y in 0..h {
                let row = d.get(off + y * stride..off + (y + 1) * stride)?;
                let out = &mut px[row_of(y) * w..row_of(y) * w + w];
                for (x, p) in out.iter_mut().enumerate() {
                    *p = match bpp {
                        1 => pal(((row[x / 8] >> (7 - x % 8)) & 1) as usize),
                        4 => pal(((row[x / 2] >> if x % 2 == 0 { 4 } else { 0 }) & 15) as usize),
                        8 => pal(row[x] as usize),
                        24 => pack(row[x * 3 + 2] as u32, row[x * 3 + 1] as u32, row[x * 3] as u32, 255),
                        _ => {
                            let v = if bpp == 16 {
                                u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]) as u32
                            } else {
                                u32::from_le_bytes([row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]])
                            };
                            let a = if masks[3] != 0 { chan(v, masks[3]) } else { 255 };
                            premul(chan(v, masks[0]) as u8, chan(v, masks[1]) as u8, chan(v, masks[2]) as u8, a as u8)
                        }
                    };
                }
            }
        }
        _ => return None,
    }
    Some(Image { w, h, px })
}

fn weights(from: f32, len: f32, n_src: usize, n_dst: usize) -> Vec<(usize, Vec<f32>)> {
    let step = len / n_dst as f32;
    let last = n_src.saturating_sub(1) as f32;
    (0..n_dst)
        .map(|i| {
            if step > 1.0 {
                let a = from + i as f32 * step;
                let b = a + step;
                let j0 = (a.floor().max(0.0) as usize).min(n_src - 1);
                let j1 = (b.ceil() as usize).clamp(j0 + 1, n_src);
                let mut w: Vec<f32> = (j0..j1).map(|j| (b.min(j as f32 + 1.0) - a.max(j as f32)).max(0.0)).collect();
                let sum: f32 = w.iter().sum();
                w.iter_mut().for_each(|v| *v /= sum.max(1e-6));
                (j0, w)
            } else {
                let c = (from + (i as f32 + 0.5) * step - 0.5).clamp(0.0, last);
                let j0 = c.floor() as usize;
                let t = c - j0 as f32;
                if j0 + 1 < n_src { (j0, vec![1.0 - t, t]) } else { (j0, vec![1.0]) }
            }
        })
        .collect()
}

pub fn resample(src: &Image, clip: [f32; 4], tw: usize, th: usize) -> Image {
    let [l, t, r, b] = clip;
    let (sw, sh) = (src.w as f32, src.h as f32);
    let wx = weights(l * sw, (r - l) * sw, src.w, tw);
    let wy = weights(t * sh, (b - t) * sh, src.h, th);
    let rows: std::ops::Range<usize> = match (wy.first(), wy.last()) {
        (Some(f), Some(e)) => f.0..(e.0 + e.1.len()).min(src.h),
        _ => 0..0,
    };
    let ch = |p: u32, s: u32| ((p >> s) & 255) as f32;
    let mut mid = vec![[0f32; 4]; tw * rows.len()];
    for (ry, y) in rows.clone().enumerate() {
        let line = &src.px[y * src.w..(y + 1) * src.w];
        for (x, (j0, ws)) in wx.iter().enumerate() {
            let mut acc = [0f32; 4];
            for (k, &wt) in ws.iter().enumerate() {
                let p = line[j0 + k];
                for (c, s) in [24, 16, 8, 0].into_iter().enumerate() {
                    acc[c] += ch(p, s) * wt;
                }
            }
            mid[ry * tw + x] = acc;
        }
    }
    let mut px = vec![0u32; tw * th];
    for (y, (j0, ws)) in wy.iter().enumerate() {
        for x in 0..tw {
            let mut acc = [0f32; 4];
            for (k, &wt) in ws.iter().enumerate() {
                let m = mid[(j0 + k - rows.start) * tw + x];
                for c in 0..4 {
                    acc[c] += m[c] * wt;
                }
            }
            let v = |c: usize| (acc[c] + 0.5).clamp(0.0, 255.0) as u32;
            let a = v(0);
            px[y * tw + x] = pack(v(1).min(a), v(2).min(a), v(3).min(a), a);
        }
    }
    Image { w: tw, h: th, px }
}

pub fn blit(cv: &mut Canvas, img: &Image, x: i32, y: i32) {
    cv.blit_premul(x, y, img.w, img.h, &img.px);
}

#[derive(Default)]
pub struct ImageCache {
    decoded: HashMap<usize, (Option<Arc<Image>>, u64, Arc<[u8]>)>,
    scaled: HashMap<(usize, usize, usize, [u32; 4], PicLook), (Arc<Image>, u64)>,
    frame: u64,
}

impl ImageCache {
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        let f = self.frame;
        self.scaled.retain(|_, (_, used)| f - *used < 30);
        self.decoded.retain(|_, (_, used, _)| f - *used < 600);
    }

    pub fn get_look(&mut self, data: &Arc<[u8]>, clip: [f32; 4], tw: usize, th: usize, look: PicLook) -> Option<Arc<Image>> {
        let key = Arc::as_ptr(data) as *const u8 as usize;
        let f = self.frame;
        let entry = self.decoded.entry(key).or_insert_with(|| (decode(data).map(Arc::new), f, data.clone()));
        entry.1 = f;
        let src = entry.0.clone()?;
        if tw == 0 || th == 0 || tw > 16384 || th > 16384 {
            return None;
        }
        let ck = clip.map(|v| (v * 10000.0) as u32);
        let e = self.scaled.entry((key, tw, th, ck, look)).or_insert_with(|| {
            let quarter = look.rotation.rem_euclid(180) == 90;
            let (rw, rh) = if quarter { (th, tw) } else { (tw, th) };
            let mut img = resample(&src, clip, rw, rh);
            apply_look(&mut img, &look);
            if look.rotation.rem_euclid(360) != 0 {
                img = rotate(&img, look.rotation as f32);
            }
            (Arc::new(img), f)
        });
        e.1 = f;
        Some(e.0.clone())
    }
}

pub fn apply_look(img: &mut Image, look: &PicLook) {
    let (w, h) = (img.w, img.h);
    if look.flip_h {
        for row in img.px.chunks_exact_mut(w) {
            row.reverse();
        }
    }
    if look.flip_v {
        for y in 0..h / 2 {
            let (a, b) = img.px.split_at_mut((h - 1 - y) * w);
            a[y * w..y * w + w].swap_with_slice(&mut b[..w]);
        }
    }
    if look.bright == 0 && look.contrast == 0 && look.effect == PicEffect::Real {
        return;
    }
    let bright = look.bright as f32 * 2.55;
    let k = 1.0 + look.contrast as f32 / 100.0;
    for p in img.px.iter_mut() {
        let a = *p >> 24;
        if a == 0 {
            continue;
        }
        let un = |v: u32| if a == 255 { v as f32 } else { v as f32 * 255.0 / a as f32 };
        let mut c = [un(*p >> 16 & 0xFF), un(*p >> 8 & 0xFF), un(*p & 0xFF)];
        match look.effect {
            PicEffect::Real => {}
            PicEffect::Gray | PicEffect::BlackWhite => {
                let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                let l = if look.effect == PicEffect::BlackWhite { if l >= 128.0 { 255.0 } else { 0.0 } } else { l };
                c = [l; 3];
            }
        }
        for v in &mut c {
            *v = ((*v - 128.0) * k + 128.0 + bright).clamp(0.0, 255.0);
        }
        let pm = |v: f32| (v * a as f32 / 255.0).round() as u32;
        *p = a << 24 | pm(c[0]) << 16 | pm(c[1]) << 8 | pm(c[2]);
    }
}

pub fn rotate(src: &Image, deg: f32) -> Image {
    let r = deg.to_radians();
    let (s, c) = r.sin_cos();
    let (sw, sh) = (src.w as f32, src.h as f32);
    let w = (sw * c.abs() + sh * s.abs()).ceil().max(1.0) as usize;
    let h = (sw * s.abs() + sh * c.abs()).ceil().max(1.0) as usize;
    let mut px = vec![0u32; w * h];
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let (scx, scy) = (sw / 2.0, sh / 2.0);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let sx = dx * c + dy * s + scx;
            let sy = -dx * s + dy * c + scy;
            if sx >= 0.0 && sy >= 0.0 && sx < sw && sy < sh {
                px[y * w + x] = src.px[sy as usize * src.w + sx as usize];
            }
        }
    }
    Image { w, h, px }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bmp_2x2() -> Vec<u8> {
        let mut d = b"BM".to_vec();
        let pixels: [u8; 16] = [0, 0, 255, 0, 255, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0];
        d.extend_from_slice(&(54 + 16u32).to_le_bytes());
        d.extend_from_slice(&[0; 4]);
        d.extend_from_slice(&54u32.to_le_bytes());
        d.extend_from_slice(&40u32.to_le_bytes());
        d.extend_from_slice(&2i32.to_le_bytes());
        d.extend_from_slice(&2i32.to_le_bytes());
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&24u16.to_le_bytes());
        d.extend_from_slice(&[0; 24]);
        d.extend_from_slice(&pixels);
        d
    }

    #[test]
    fn bmp_rows_are_bottom_up() {
        let img = decode(&bmp_2x2()).unwrap();
        assert_eq!((img.w, img.h), (2, 2));
        assert_eq!(img.px[2], 0xFFFF0000);
        assert_eq!(img.px[3], 0xFF00FF00);
        assert_eq!(img.px[0], 0xFFFFFFFF);
        assert_eq!(img.px[1], 0xFF000000);
    }

    #[test]
    fn sample_images_decode() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
        let mut n = 0;
        for name in ["official_plan.hwpx", "tabs_team.hwpx"] {
            let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
            let doc = firefly_hwpx::read(&bytes).unwrap();
            for b in &doc.bin_data {
                let img = decode(&b.data).unwrap_or_else(|| panic!("{name} {} 풀기 실패", b.path));
                let (_, w, h, _) = firefly_model::image_info(&b.data).unwrap();
                assert_eq!((img.w, img.h), (w as usize, h as usize), "{}", b.path);
                n += 1;
            }
        }
        assert!(n == 0 || n == 4, "그림 {n}개");
    }

    #[test]
    fn downscale_averages_area() {
        let img = Image { w: 4, h: 1, px: vec![0xFF000000, 0xFF000000, 0xFFFFFFFF, 0xFFFFFFFF] };
        let s = resample(&img, [0.0, 0.0, 1.0, 1.0], 2, 1);
        assert_eq!(s.px, vec![0xFF000000, 0xFFFFFFFF]);
        let s = resample(&img, [0.0, 0.0, 1.0, 1.0], 1, 1);
        assert_eq!(s.px[0] & 0xFF, 128);
        let s = resample(&img, [0.5, 0.0, 1.0, 1.0], 1, 1);
        assert_eq!(s.px[0], 0xFFFFFFFF);
    }
}
