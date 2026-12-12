use crate::{Color, HwpUnit, Margins, Placement};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Equation {
    pub script: String,
    pub font_size: HwpUnit,
    pub color: Color,
    pub baseline: i32,
    pub width: HwpUnit,
    pub height: HwpUnit,
    pub version: String,
    pub font: String,
    pub line_mode: bool,
    pub out_margin: Margins,
    pub place: Placement,
}

impl Equation {
    pub fn new(script: &str, font_size: HwpUnit) -> Self {
        Equation {
            script: script.to_string(),
            font_size,
            color: Color(0),
            baseline: 85,
            width: 0,
            height: 0,
            version: "Equation Version 60".into(),
            font: "HancomEQN".into(),
            line_mode: false,
            out_margin: Margins { left: 56, right: 56, top: 0, bottom: 0 },
            place: Placement::default(),
        }
    }

    pub fn outer(&self) -> (HwpUnit, HwpUnit) {
        let m = self.out_margin;
        (self.width + m.left + m.right, self.height + m.top + m.bottom)
    }

    pub fn ascent(&self) -> HwpUnit {
        self.out_margin.top + (self.height as i64 * self.baseline.clamp(0, 100) as i64 / 100) as HwpUnit
    }
}
