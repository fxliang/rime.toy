//! Standalone settings application and its local preview.
pub mod settings;
use rime_toy_platform::dpi;
use rime_toy_protocol::model::{Candidate, InputContext, InputStatus, Rect, Text, UiModel};
#[cfg(test)]
use rime_toy_test_support as test_support;
use rime_toy_ui_core as ui;
use ui::UiBackend;
