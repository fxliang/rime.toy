//! Backend-neutral Rime model and interfaces for interchangeable candidate UIs.

#[cfg(feature = "ui-runtime")]
pub mod backends;
#[cfg(feature = "ui-runtime")]
pub mod config;
mod controller;
pub mod environment;
pub mod render;
#[cfg(feature = "ui-runtime")]
pub mod renderers;
#[cfg(feature = "ui-runtime")]
pub mod requirements;
#[cfg(feature = "ui-runtime")]
pub mod runtime;
mod session;
#[cfg(feature = "ui-runtime")]
pub mod shell;
#[cfg(feature = "ui-runtime")]
pub mod theme;

pub use protocol::model::{Candidate, InputContext, InputStatus, Rect, Text, UiModel};
#[cfg(feature = "ui-runtime")]
use rime_toy_platform::icon;
use rime_toy_platform::startup;
use rime_toy_protocol as protocol;
#[cfg(all(test, feature = "ui-runtime"))]
use rime_toy_test_support as test_support;
#[cfg(test)]
use rime_toy_transport as transport;

pub use crate::protocol::view::UiAction;
pub use controller::UiController;
pub use session::{UiSession, UiSessionError};

use serde::{Deserialize, Serialize};

/// A candidate-window behavior implementation. Backends own semantic layout and
/// hit testing; the UI shell owns the renderer and presents the returned scene.
pub trait UiBackend {
    type Error;

    fn name(&self) -> &str;
    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error>;
    fn repaint(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    /// Mapping of the last successfully presented surface. No styles cross IPC.
    fn navigation_map(&self) -> crate::protocol::view::NavigationMap {
        Default::default()
    }
    fn handle_pointer(&mut self, _event: PointerEvent) -> Option<UiAction> {
        None
    }
    fn handle_surface_pointer(
        &mut self,
        _surface: render::SurfaceId,
        event: PointerEvent,
    ) -> Option<UiAction> {
        self.handle_pointer(event)
    }
    /// Local interaction changed presentation without an engine action.
    fn take_repaint_request(&mut self) -> bool {
        false
    }
    /// The platform-neutral scene produced by the backend layout.
    fn render_scene(&self) -> Option<render::RenderScene> {
        None
    }
    fn render_presentation(&self) -> Option<render::RenderPresentation> {
        None
    }
    /// Multi-window backends return every visible surface. Single-window
    /// backends inherit a main surface constructed from the two methods above.
    fn render_surfaces(&self) -> Vec<render::RenderSurface> {
        match (self.render_scene(), self.render_presentation()) {
            (Some(scene), Some(presentation)) => vec![render::RenderSurface {
                id: render::SurfaceId::Main,
                scene,
                presentation,
            }],
            _ => Vec::new(),
        }
    }
}

/// Screen coordinates supplied by the platform; interpretation belongs to the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PointerEvent {
    LeftPress {
        x: i32,
        y: i32,
    },
    LeftRelease {
        x: i32,
        y: i32,
    },
    Cancel,
    /// The pointer left the candidate surface; clears hover, keeps no press.
    Leave,
    Move {
        x: i32,
        y: i32,
    },
    LeftClick {
        x: i32,
        y: i32,
    },
    Wheel {
        x: i32,
        y: i32,
        delta: i16,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::{InputContext, InputStatus, Rect};

    #[derive(Default)]
    struct ModelOnlyBackend {
        updates: Vec<UiModel>,
    }

    impl UiBackend for ModelOnlyBackend {
        type Error = std::convert::Infallible;

        fn name(&self) -> &'static str {
            "model-only-test"
        }

        fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
            self.updates.push(model.clone());
            Ok(())
        }
    }

    #[test]
    fn custom_backend_receives_only_engine_model_and_optional_position() {
        let mut ui = UiController::new(ModelOnlyBackend::default());
        let context = InputContext {
            preedit: crate::protocol::model::Text::new("hello"),
            ..InputContext::default()
        };
        let status = InputStatus {
            schema_id: "test".into(),
            ..InputStatus::default()
        };
        ui.update(context.clone(), status.clone()).unwrap();
        ui.update_input_position(Rect {
            x: 12.0,
            y: 34.0,
            width: 1.0,
            height: 1.0,
        });

        let backend = ui.backend();
        assert_eq!(backend.updates[0].context, context);
        assert_eq!(backend.updates[0].status, status);
        assert_eq!(
            backend.updates.last().unwrap().input_position.unwrap().x,
            12.0
        );
    }
}
