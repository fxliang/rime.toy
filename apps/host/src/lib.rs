//! Input host and local Rime engine. UI implementations are test-only dependencies.
#[cfg(not(windows))]
compile_error!("rime.toy is a Windows-only application");

pub mod host;
#[cfg(feature = "librime")]
pub mod rime;
pub use protocol::model::{Candidate, InputContext, InputStatus, Rect, Text, UiModel};
use rime_toy_platform::startup;
#[cfg(feature = "librime")]
use rime_toy_platform::{dpi, icon};
pub use rime_toy_protocol as protocol;
pub use rime_toy_transport as transport;

#[cfg(test)]
use rime_toy_test_support as test_support;
#[cfg(test)]
use rime_toy_ui_core as ui;
