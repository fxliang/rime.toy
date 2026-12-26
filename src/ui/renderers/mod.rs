pub(crate) mod capture;
pub mod input;
pub(crate) mod placement;
pub mod text;

mod direct_composition;
mod hwnd_direct2d;

pub(crate) use direct_composition::DirectCompositionRenderer;
pub(crate) use hwnd_direct2d::HwndDirect2DRenderer;
