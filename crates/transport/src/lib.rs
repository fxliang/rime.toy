//! UI transport implementations, independent of engine and renderer behavior.

#[cfg(test)]
use protocol::{model::Text, view::UiAction};
use rime_toy_platform::startup;
use rime_toy_protocol as protocol;

pub mod local;
pub mod named_pipe;
mod overlapped;
mod ui_protocol;
