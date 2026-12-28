pub(crate) mod capture;
pub mod input;
pub(crate) mod placement;
#[cfg(feature = "settings-ui")]
pub(crate) mod preview;
pub mod text;

mod direct_composition;
mod hwnd_direct2d;
mod xaml_island;

pub(crate) use direct_composition::DirectCompositionRenderer;
pub(crate) use hwnd_direct2d::HwndDirect2DRenderer;
pub(crate) use xaml_island::XamlIslandRenderer;
#[cfg(feature = "settings-ui")]
pub(crate) use xaml_island::hide_detached_windows as hide_detached_xaml_windows;
pub(crate) use xaml_island::shutdown_thread as shutdown_xaml_thread;
