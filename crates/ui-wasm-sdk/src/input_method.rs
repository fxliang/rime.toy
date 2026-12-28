//! Input-method data and actions, independent of the graphics runtime.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Complete logical UI model; local icon paths are replaced by resource keys.
    pub model: serde_json::Value,
    pub settings: serde_json::Value,
    pub max_width: f32,
    pub max_height: f32,
    pub dark: bool,
    pub environment: crate::graphics::WindowEnvironment,
}

pub type PointerRequest = crate::scene::PointerInput<Request>;
pub type PointerResponse = crate::scene::PointerOutput<Action>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Select(u32),
    Page(bool),
    Move(bool),
    Highlight(u32),
}
