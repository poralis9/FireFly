mod caption;
mod clip;
mod doc;
mod drawing;
mod edit;
mod equation;
mod find;
mod link;
mod numbering;
mod ole;
mod page;
mod picture;
mod style;
mod table;

pub use caption::*;
pub use clip::*;
pub use doc::*;
pub use drawing::*;
pub use edit::*;
pub use equation::*;
pub use find::*;
pub use link::*;
pub use numbering::*;
pub use ole::*;
pub use page::*;
pub use picture::*;
pub use style::*;
pub use table::*;

pub type HwpUnit = i32;

pub const HU_PER_INCH: f32 = 7200.0;

pub fn mm(v: f32) -> HwpUnit {
    (v * HU_PER_INCH / 25.4).round() as HwpUnit
}
