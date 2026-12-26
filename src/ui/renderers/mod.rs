pub(crate) mod capture;
pub mod input;
pub(crate) mod placement;
pub mod text;

mod direct_composition;
mod hwnd_direct2d;
mod xaml_island;

pub(crate) use direct_composition::DirectCompositionRenderer;
pub(crate) use hwnd_direct2d::HwndDirect2DRenderer;
pub(crate) use xaml_island::XamlIslandRenderer;
pub(crate) use xaml_island::shutdown_thread as shutdown_xaml_thread;
