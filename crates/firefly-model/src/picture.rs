use std::sync::Arc;

use crate::{HwpUnit, Margins, Placement};

#[derive(Clone, Debug)]
pub struct BinItem {
    pub id: String,
    pub path: String,
    pub media_type: String,
    pub data: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub bin: String,
    pub width: HwpUnit,
    pub height: HwpUnit,
    pub dim: (HwpUnit, HwpUnit),
    pub clip: [HwpUnit; 4],
    pub out_margin: Margins,
    pub place: Placement,
    pub look: PicLook,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PicEffect {
    #[default]
    Real,
    Gray,
    BlackWhite,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PicLook {
    pub rotation: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub bright: i8,
    pub contrast: i8,
    pub effect: PicEffect,
}

impl PicLook {
    pub fn is_plain(&self) -> bool {
        *self == PicLook::default()
    }
}

impl Picture {
    pub fn new(bin: String, width: HwpUnit, height: HwpUnit, dim: (HwpUnit, HwpUnit)) -> Self {
        Picture {
            bin,
            width,
            height,
            dim,
            clip: [0, 0, dim.0, dim.1],
            out_margin: Margins::default(),
            place: Placement::default(),
            look: PicLook::default(),
        }
    }

    pub fn outer(&self) -> (HwpUnit, HwpUnit) {
        let m = self.out_margin;
        (self.width + m.left + m.right, self.height + m.top + m.bottom)
    }

    pub fn uncrop(&mut self) {
        let [l, t, r, b] = self.valid_clip();
        let (sx, sy) = (self.width as f32 / (r - l), self.height as f32 / (b - t));
        self.width = (self.dim.0 as f32 * sx).round().max(1.0) as HwpUnit;
        self.height = (self.dim.1 as f32 * sy).round().max(1.0) as HwpUnit;
        self.clip = [0, 0, self.dim.0, self.dim.1];
    }

    fn valid_clip(&self) -> [f32; 4] {
        let [l, t, r, b] = self.clip.map(|v| v as f32);
        let (w, h) = (self.dim.0 as f32, self.dim.1 as f32);
        if r > l && b > t && l >= 0.0 && t >= 0.0 && r <= w && b <= h { [l, t, r, b] } else { [0.0, 0.0, w.max(1.0), h.max(1.0)] }
    }

    pub fn crop_by(&mut self, d: [f32; 4]) -> [f32; 4] {
        if self.dim.0 <= 0 || self.dim.1 <= 0 || self.width <= 0 || self.height <= 0 {
            return [0.0; 4];
        }
        const MIN: f32 = 300.0;
        let [l, t, r, b] = self.valid_clip();
        let (sx, sy) = (self.width as f32 / (r - l), self.height as f32 / (b - t));
        let (w, h) = (self.width as f32, self.height as f32);
        let dl = d[0].clamp(-l * sx, (w - MIN).max(0.0));
        let dr = d[2].clamp(-(self.dim.0 as f32 - r) * sx, (w - MIN - dl).max(0.0));
        let dt = d[1].clamp(-t * sy, (h - MIN).max(0.0));
        let db = d[3].clamp(-(self.dim.1 as f32 - b) * sy, (h - MIN - dt).max(0.0));
        self.clip = [
            (l + dl / sx).round() as HwpUnit,
            (t + dt / sy).round() as HwpUnit,
            (r - dr / sx).round() as HwpUnit,
            (b - db / sy).round() as HwpUnit,
        ];
        self.width = (w - dl - dr).round() as HwpUnit;
        self.height = (h - dt - db).round() as HwpUnit;
        if !self.place.inline {
            let pl = &mut self.place;
            let shift = |side: crate::Side, a: f32, z: f32| match side {
                crate::Side::Start => a,
                crate::Side::End => z,
                crate::Side::Center => (a - z) / 2.0,
            };
            pl.horz_offset += shift(pl.horz_align, dl, dr).round() as i32;
            pl.vert_offset += shift(pl.vert_align, dt, db).round() as i32;
        }
        [dl, dt, dr, db]
    }

    pub fn clip_ratio(&self) -> [f32; 4] {
        let (w, h) = (self.dim.0 as f32, self.dim.1 as f32);
        let [l, t, r, b] = self.clip.map(|v| v as f32);
        if w <= 0.0 || h <= 0.0 || r <= l || b <= t {
            return [0.0, 0.0, 1.0, 1.0];
        }
        [(l / w).clamp(0.0, 1.0), (t / h).clamp(0.0, 1.0), (r / w).clamp(0.0, 1.0), (b / h).clamp(0.0, 1.0)]
    }
}

pub fn image_info(data: &[u8]) -> Option<(&'static str, u32, u32, f32)> {
    let be32 = |i: usize| data.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let le32 = |i: usize| data.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let (w, h) = (be32(16)?, be32(20)?);
        let mut dpi = 96.0;
        let mut i = 8;
        while let (Some(len), Some(kind)) = (be32(i), data.get(i + 4..i + 8)) {
            if kind == b"pHYs" && data.get(i + 16) == Some(&1) {
                dpi = be32(i + 8)? as f32 * 0.0254;
                break;
            }
            if kind == b"IDAT" || kind == b"IEND" {
                break;
            }
            i += 12 + len as usize;
        }
        return Some(("image/png", w, h, if dpi > 1.0 { dpi } else { 96.0 }));
    }
    if data.starts_with(b"BM") {
        let w = le32(18)? as i32;
        let h = le32(22)? as i32;
        let ppm = le32(38).unwrap_or(0) as f32;
        let dpi = if ppm > 100.0 { ppm * 0.0254 } else { 96.0 };
        return Some(("image/bmp", w.unsigned_abs(), h.unsigned_abs(), dpi));
    }
    if data.starts_with(b"GIF8") {
        let w = u16::from_le_bytes([*data.get(6)?, *data.get(7)?]) as u32;
        let h = u16::from_le_bytes([*data.get(8)?, *data.get(9)?]) as u32;
        return Some(("image/gif", w, h, 96.0));
    }
    if data.starts_with(&[0xFF, 0xD8]) {
        let mut dpi = 96.0;
        let mut i = 2;
        while i + 4 <= data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            let m = data[i + 1];
            let len = u16::from_be_bytes([*data.get(i + 2)?, *data.get(i + 3)?]) as usize;
            if m == 0xE0 && data.get(i + 4..i + 9) == Some(b"JFIF\0") {
                let unit = *data.get(i + 11)?;
                let x = u16::from_be_bytes([*data.get(i + 12)?, *data.get(i + 13)?]) as f32;
                if x > 0.0 {
                    dpi = match unit {
                        1 => x,
                        2 => x * 2.54,
                        _ => dpi,
                    };
                }
            }
            if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                let h = u16::from_be_bytes([*data.get(i + 5)?, *data.get(i + 6)?]) as u32;
                let w = u16::from_be_bytes([*data.get(i + 7)?, *data.get(i + 8)?]) as u32;
                return Some(("image/jpeg", w, h, dpi));
            }
            if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
                i += 2;
            } else {
                i += 2 + len;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_size_and_resolution() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&300u32.to_be_bytes());
        png.extend_from_slice(&200u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        png.extend_from_slice(&9u32.to_be_bytes());
        png.extend_from_slice(b"pHYs");
        png.extend_from_slice(&5906u32.to_be_bytes());
        png.extend_from_slice(&5906u32.to_be_bytes());
        png.extend_from_slice(&[1, 0, 0, 0, 0]);
        let (kind, w, h, dpi) = image_info(&png).unwrap();
        assert_eq!((kind, w, h), ("image/png", 300, 200));
        assert!((dpi - 150.0).abs() < 0.1);
    }

    #[test]
    fn cropping_keeps_the_scale_and_the_remaining_content_in_place() {
        let mut p = Picture::new("i".into(), 4000, 2000, (2000, 1000));
        p.place.inline = false;
        let applied = p.crop_by([800.0, 0.0, 0.0, 0.0]);
        assert_eq!(applied, [800.0, 0.0, 0.0, 0.0]);
        assert_eq!((p.width, p.height), (3200, 2000));
        assert_eq!(p.clip, [400, 0, 2000, 1000]);
        assert_eq!(p.place.horz_offset, 800, "시작 정렬: 왼쪽 가장자리가 800 안으로 들어가 남은 내용은 그대로");
        p.place.horz_align = crate::Side::End;
        p.place.horz_offset = 0;
        p.crop_by([0.0, 500.0, 400.0, 100.0]);
        assert_eq!((p.width, p.height), (2800, 1400));
        assert_eq!(p.clip, [400, 250, 1800, 950]);
        assert_eq!(p.place.horz_offset, 400);
        let applied = p.crop_by([-100000.0, 0.0, 0.0, 0.0]);
        assert_eq!(p.clip[0], 0);
        assert_eq!(applied[0], -800.0);
        p.crop_by([1e9, 1e9, 1e9, 1e9]);
        assert!(p.width >= 300 && p.height >= 300, "{}x{}", p.width, p.height);
    }

    #[test]
    fn uncrop_restores_the_whole_image_at_the_same_scale() {
        let mut p = Picture::new("i".into(), 4000, 2000, (2000, 1000));
        p.crop_by([800.0, 400.0, 400.0, 200.0]);
        p.uncrop();
        assert_eq!(p.clip, [0, 0, 2000, 1000]);
        assert_eq!((p.width, p.height), (4000, 2000));
    }

    #[test]
    fn clip_ratio_falls_back_to_whole_image() {
        let mut p = Picture::new("image1".into(), 1000, 500, (2000, 1000));
        assert_eq!(p.clip_ratio(), [0.0, 0.0, 1.0, 1.0]);
        p.clip = [500, 0, 1500, 1000];
        assert_eq!(p.clip_ratio(), [0.25, 0.0, 0.75, 1.0]);
        p.clip = [0, 0, 0, 0];
        assert_eq!(p.clip_ratio(), [0.0, 0.0, 1.0, 1.0]);
    }
}
