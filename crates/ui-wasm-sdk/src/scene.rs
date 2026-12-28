//! Full scene protocol. Payload and action types remain caller-owned.
use crate::{PointerEvent, graphics::SceneOutput};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerInput<I = serde_json::Value> {
    pub event: PointerEvent,
    pub surface: crate::graphics::SurfaceId,
    pub context: I,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerOutput<A = serde_json::Value> {
    pub graphics: Option<SceneOutput>,
    pub action: Option<A>,
}
impl<A> Default for PointerOutput<A> {
    fn default() -> Self {
        Self {
            graphics: None,
            action: None,
        }
    }
}
