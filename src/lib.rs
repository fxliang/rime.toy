//! Experimental Rust implementation of rime.toy's UI boundary.
//!
//! Input-engine state crosses a backend-neutral UI interface. Each backend owns
//! its own style, layout, and renderer. The current legacy backend uses
//! DirectComposition; Rune/WASM are possible avenues, with no committed direction.

#[cfg(not(windows))]
compile_error!("rime.toy is a Windows-only application");

pub mod candidate;
pub mod host;
mod icon;
pub mod protocol;
#[cfg(feature = "librime")]
pub mod rime;
mod startup;
pub mod transport;
pub mod ui;

#[cfg(test)]
mod test_support;

pub use protocol::model::{Candidate, InputContext, InputStatus, Rect, Text, UiModel};
pub use ui::{PointerEvent, UiAction, UiBackend, UiController};
