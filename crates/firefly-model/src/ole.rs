use crate::{Color, HwpUnit, LineShape, Margins, Placement};

#[derive(Clone, Debug, PartialEq)]
pub struct ShapeHead {
    pub offset: (i32, i32),
    pub org: (HwpUnit, HwpUnit),
    pub cur: (HwpUnit, HwpUnit),
    pub flip_h: bool,
    pub flip_v: bool,
    pub angle: i32,
    pub center: (i32, i32),
    pub matrices: Vec<[f64; 6]>,
}

impl ShapeHead {
    pub fn new(w: HwpUnit, h: HwpUnit) -> Self {
        const ID: [f64; 6] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        ShapeHead { offset: (0, 0), org: (w, h), cur: (w, h), flip_h: false, flip_v: false, angle: 0, center: (w / 2, h / 2), matrices: vec![ID; 3] }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OleBorder {
    pub color: Color,
    pub width: HwpUnit,
    pub shape: Option<LineShape>,
    pub rest: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ole {
    pub bin: String,
    pub width: HwpUnit,
    pub height: HwpUnit,
    pub head: ShapeHead,
    pub extent: (HwpUnit, HwpUnit),
    pub aspect: u8,
    pub kind: u8,
    pub moniker: bool,
    pub baseline: u8,
    pub border: OleBorder,
    pub inst: u32,
    pub out_margin: Margins,
    pub place: Placement,
}

pub const OLE_ASPECTS: [(u8, &str); 4] = [(1, "CONTENT"), (2, "THUMB_NAIL"), (4, "ICON"), (8, "DOC_PRINT")];
pub const OLE_KINDS: [&str; 5] = ["UNKNOWN", "EMBEDDED", "LINK", "STATIC", "EQUATION"];

impl Ole {
    pub fn hwp_props(&self) -> u32 {
        u32::from(self.aspect) | u32::from(self.moniker) << 8 | (u32::from(self.baseline) & 0x7F) << 9 | (u32::from(self.kind) & 0x3F) << 16
    }

    pub fn from_hwp_props(p: u32) -> (u8, bool, u8, u8) {
        ((p & 0xFF) as u8, p >> 8 & 1 != 0, (p >> 9 & 0x7F) as u8, (p >> 16 & 0x3F) as u8)
    }

    pub fn aspect_name(&self) -> &'static str {
        OLE_ASPECTS.iter().find(|(v, _)| *v == self.aspect).map_or("CONTENT", |(_, n)| n)
    }

    pub fn aspect_of(name: &str) -> u8 {
        OLE_ASPECTS.iter().find(|(_, n)| *n == name).map_or(1, |(v, _)| *v)
    }

    pub fn kind_name(&self) -> &'static str {
        OLE_KINDS.get(self.kind as usize).copied().unwrap_or("UNKNOWN")
    }

    pub fn kind_of(name: &str) -> u8 {
        OLE_KINDS.iter().position(|n| *n == name).unwrap_or(0) as u8
    }

    pub fn outer(&self) -> (HwpUnit, HwpUnit) {
        let m = self.out_margin;
        (self.width + m.left + m.right, self.height + m.top + m.bottom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hwp_props_round_trip_the_hangul_value() {
        let (aspect, moniker, baseline, kind) = Ole::from_hwp_props(0x0001_0001);
        assert_eq!((aspect, moniker, baseline, kind), (1, false, 0, 1));
        let ole = Ole {
            bin: "1".into(),
            width: 10,
            height: 10,
            head: ShapeHead::new(10, 10),
            extent: (10, 10),
            aspect,
            kind,
            moniker,
            baseline,
            border: OleBorder { color: Color(0), width: 0, shape: None, rest: 0 },
            inst: 512_324_491,
            out_margin: Margins::default(),
            place: Placement::default(),
        };
        assert_eq!(ole.hwp_props(), 0x0001_0001);
        assert_eq!((ole.aspect_name(), ole.kind_name()), ("CONTENT", "EMBEDDED"));
        assert_eq!((Ole::aspect_of("ICON"), Ole::kind_of("LINK")), (4, 2));
    }
}
