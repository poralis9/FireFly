use crate::{HwpUnit, StoryId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum CaptionSide {
    Left,
    Right,
    Top,
    #[default]
    Bottom,
}

impl CaptionSide {
    pub fn beside(self) -> bool {
        matches!(self, CaptionSide::Left | CaptionSide::Right)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caption {
    pub story: StoryId,
    pub side: CaptionSide,
    pub full: bool,
    pub width: HwpUnit,
    pub gap: HwpUnit,
    pub last_width: HwpUnit,
}

impl Caption {
    pub fn new(story: StoryId, obj_w: HwpUnit) -> Self {
        Caption { story, side: CaptionSide::Bottom, full: false, width: 8504, gap: 850, last_width: obj_w.max(0) }
    }

    pub fn text_width(&self, obj_w: HwpUnit) -> HwpUnit {
        if self.side.beside() {
            self.width.max(500)
        } else if self.last_width > 0 {
            self.last_width
        } else {
            obj_w.max(500)
        }
    }
}
