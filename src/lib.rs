//! Experimental Rust implementation of rime.toy's UI boundary.
//!
//! Input-engine state crosses a backend-neutral UI interface. Backends own
//! style, layout, hit testing and scene construction; the UI shell owns the
//! renderer. Concrete native and WASM UI implementations require `ui-runtime`.

#[cfg(not(windows))]
compile_error!("rime.toy is a Windows-only application");

#[cfg(feature = "ui-runtime")]
pub mod candidate;
mod dpi;
pub mod host;
mod icon;
pub mod protocol;
#[cfg(feature = "librime")]
pub mod rime;
#[cfg(feature = "settings-ui")]
pub mod settings;
mod startup;
pub mod transport;
pub mod ui;

#[cfg(test)]
mod test_support;

pub use protocol::model::{Candidate, InputContext, InputStatus, Rect, Text, UiModel};
pub use ui::{PointerEvent, UiAction, UiBackend, UiController};
