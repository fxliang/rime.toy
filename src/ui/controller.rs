use super::{PointerEvent, UiAction, UiBackend};
use crate::protocol::model::{InputContext, InputStatus, Rect, UiModel};

/// Owns the active backend and forwards engine updates and caret placement.
pub struct UiController<B: UiBackend> {
    backend: B,
    model: UiModel,
    dirty: bool,
    local_repaint: bool,
}

impl<B: UiBackend> UiController<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            model: UiModel::default(),
            dirty: false,
            local_repaint: false,
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn replace_backend(&mut self, backend: B) {
        self.backend = backend;
        self.dirty = true;
        self.local_repaint = false;
    }

    pub fn render_scene(&self) -> Option<super::render::RenderScene> {
        self.backend.render_scene()
    }

    pub fn model(&self) -> &UiModel {
        &self.model
    }

    /// Accept a host-issued snapshot without changing its action revision.
    pub fn stage_model(&mut self, model: UiModel) {
        self.model = model;
        self.dirty = true;
        self.local_repaint = false;
    }

    pub fn replace_model(&mut self, mut model: UiModel) -> Result<(), B::Error> {
        model.revision = self.model.revision.wrapping_add(1);
        self.model = model;
        self.dirty = true;
        self.local_repaint = false;
        self.flush()
    }

    pub fn update(&mut self, context: InputContext, status: InputStatus) -> Result<(), B::Error> {
        let mut model = self.model.clone();
        model.context = context;
        model.status = status;
        self.replace_model(model)
    }

    pub fn update_input_position(&mut self, rect: Rect) -> Result<(), B::Error> {
        self.stage_input_position(rect);
        self.flush()
    }

    /// Latest snapshot wins; commit is deliberately never stored here.
    pub fn stage_state(&mut self, context: InputContext, status: InputStatus) {
        self.model.context = context;
        self.model.status = status;
        self.model.revision = self.model.revision.wrapping_add(1);
        self.dirty = true;
        self.local_repaint = false;
    }

    pub fn stage_input_position(&mut self, rect: Rect) {
        self.model.input_position = Some(rect);
        self.model.revision = self.model.revision.wrapping_add(1);
        self.dirty = true;
        self.local_repaint = false;
    }

    pub fn needs_refresh(&self) -> bool {
        self.dirty
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.local_repaint = false;
    }

    /// Request a repaint of the current scene without invalidating model
    /// layout or window placement.
    pub fn request_repaint(&mut self) {
        if !self.dirty {
            self.local_repaint = true;
        }
        self.dirty = true;
    }

    /// Local hover/press decoration leaves the presented content identity valid.
    pub(crate) fn accepts_pointer(&self) -> bool {
        !self.dirty || self.local_repaint
    }

    /// Failed presentation retains the latest snapshot for an explicit retry.
    pub fn flush(&mut self) -> Result<(), B::Error> {
        if self.dirty {
            // A failed presentation may have partially changed the surface.
            if self.local_repaint {
                self.backend.repaint()?;
            } else {
                self.backend.update(&self.model)?;
            }
            self.local_repaint = false;
            self.dirty = false;
        }
        Ok(())
    }

    pub fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        self.handle_surface_pointer(super::render::SurfaceId::Main, event)
    }

    pub fn handle_surface_pointer(
        &mut self,
        surface: super::render::SurfaceId,
        event: PointerEvent,
    ) -> Option<UiAction> {
        // Old hit regions may refer to a different page or a hidden window.
        if !self.accepts_pointer() {
            if matches!(
                event,
                PointerEvent::LeftRelease { .. } | PointerEvent::Cancel
            ) {
                // An unpresented model cannot accept actions, but a release must
                // still cancel the backend's old press.
                self.backend
                    .handle_surface_pointer(surface, PointerEvent::Cancel);
                let _ = self.backend.take_repaint_request();
            }
            return None;
        }
        let action = self.backend.handle_surface_pointer(surface, event);
        if self.backend.take_repaint_request() {
            self.dirty = true;
            self.local_repaint = true;
        }
        action
    }
}
