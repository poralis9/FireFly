pub struct Canvas<'a> {
    pub width: usize,
    pub height: usize,
    px: &'a mut [u32],
    clip: [i32; 4],
}

#[inline]
pub fn blend(dst: u32, src: u32, a: u8) -> u32 {
    let a = a as u32;
    let ia = 255 - a;
    let ch = |shift: u32| ((((src >> shift) & 255) * a + ((dst >> shift) & 255) * ia + 127) / 255) << shift;
    ch(16) | ch(8) | ch(0)
}

impl<'a> Canvas<'a> {
    pub fn new(px: &'a mut [u32], width: usize, height: usize) -> Self {
        debug_assert!(px.len() >= width * height);
        Canvas { width, height, px, clip: [0, 0, width as i32, height as i32] }
    }

    pub fn set_clip(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.clip = [x0.max(0), y0.max(0), x1.min(self.width as i32), y1.min(self.height as i32)];
    }

    pub fn clip_box(&self) -> [i32; 4] {
        self.clip
    }

    pub fn narrow_clip(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let [a, b, c, d] = self.clip;
        self.clip = [a.max(x0), b.max(y0), c.min(x1), d.min(y1)];
    }

    pub fn restore_clip(&mut self, clip: [i32; 4]) {
        self.clip = clip;
    }

    pub fn reset_clip(&mut self) {
        self.clip = [0, 0, self.width as i32, self.height as i32];
    }

    pub fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: u32) {
        self.fill_alpha(x0, y0, x1, y1, color, 255);
    }

    pub fn fill_alpha(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: u32, alpha: u8) {
        if x1 <= x0 || y1 <= y0 || alpha == 0 {
            return;
        }
        let snap = |a: f32, b: f32| {
            let ia = a.round() as i32;
            (ia, (b.round() as i32).max(ia + 1))
        };
        let (ix0, ix1) = snap(x0, x1);
        let (iy0, iy1) = snap(y0, y1);
        let [cx0, cy0, cx1, cy1] = self.clip;
        let (ix0, iy0, ix1, iy1) = (ix0.max(cx0), iy0.max(cy0), ix1.min(cx1), iy1.min(cy1));
        if ix0 >= ix1 || iy0 >= iy1 {
            return;
        }
        for y in iy0..iy1 {
            let row = &mut self.px[y as usize * self.width + ix0 as usize..y as usize * self.width + ix1 as usize];
            if alpha == 255 {
                row.fill(color);
            } else {
                for p in row {
                    *p = blend(*p, color, alpha);
                }
            }
        }
    }

    pub fn stroke(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, color: u32) {
        self.fill(x0, y0, x1, y0 + t, color);
        self.fill(x0, y1 - t, x1, y1, color);
        self.fill(x0, y0, x0 + t, y1, color);
        self.fill(x1 - t, y0, x1, y1, color);
    }

    pub fn blit_mask(&mut self, x: i32, y: i32, w: usize, h: usize, mask: &[u8], color: u32) {
        let [cx0, cy0, cx1, cy1] = self.clip;
        let (x0, y0) = (x.max(cx0), y.max(cy0));
        let (x1, y1) = ((x + w as i32).min(cx1), (y + h as i32).min(cy1));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for yy in y0..y1 {
            let mrow = &mask[(yy - y) as usize * w..];
            let prow = &mut self.px[yy as usize * self.width..];
            for xx in x0..x1 {
                let a = mrow[(xx - x) as usize];
                if a != 0 {
                    let p = &mut prow[xx as usize];
                    *p = if a == 255 { color } else { blend(*p, color, a) };
                }
            }
        }
    }

    pub fn blit_premul(&mut self, x: i32, y: i32, w: usize, h: usize, src: &[u32]) {
        let [cx0, cy0, cx1, cy1] = self.clip;
        let (x0, y0) = (x.max(cx0), y.max(cy0));
        let (x1, y1) = ((x + w as i32).min(cx1), (y + h as i32).min(cy1));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for yy in y0..y1 {
            let srow = &src[(yy - y) as usize * w..];
            let prow = &mut self.px[yy as usize * self.width..];
            for xx in x0..x1 {
                let s = srow[(xx - x) as usize];
                let a = s >> 24;
                let p = &mut prow[xx as usize];
                *p = if a == 255 {
                    s & 0xFF_FFFF
                } else if a == 0 {
                    *p
                } else {
                    let ia = 255 - a;
                    let ch = |sh: u32| (((s >> sh) & 255) + (((*p >> sh) & 255) * ia + 127) / 255).min(255) << sh;
                    ch(16) | ch(8) | ch(0)
                };
            }
        }
    }

    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.width * self.height * 4);
        for &p in &self.px[..self.width * self.height] {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
        }
        out
    }
}
