//! Window-system geometry supplied by the UI shell, independent of rendering.
pub use rime_toy_ui_graphics::{PlatformServices, WindowEnvironment};

#[cfg(feature = "ui-runtime")]
mod windows;
#[cfg(feature = "ui-runtime")]
pub use windows::query;
#[cfg(feature = "ui-runtime")]
pub(crate) use windows::watch;

#[cfg(feature = "ui-runtime")]
pub(crate) fn legacy_environment(
    anchor: crate::protocol::model::Rect,
) -> ::windows::core::Result<(f32, ::windows::Win32::Foundation::RECT)> {
    let environment = query(Some(anchor))?;
    let work = environment.work_area;
    Ok((
        environment.scale,
        ::windows::Win32::Foundation::RECT {
            left: work.x as i32,
            top: work.y as i32,
            right: (work.x + work.width) as i32,
            bottom: (work.y + work.height) as i32,
        },
    ))
}

#[cfg(feature = "ui-runtime")]
pub struct WindowsPlatformServices;

#[cfg(feature = "ui-runtime")]
impl PlatformServices for WindowsPlatformServices {
    fn environment(
        &self,
        reference: Option<crate::protocol::model::Rect>,
    ) -> Result<WindowEnvironment, String> {
        query(reference).map_err(|error| error.to_string())
    }
}
