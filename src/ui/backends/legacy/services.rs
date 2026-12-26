//! Windows platform services exposed to the legacy layout backend.

use super::LegacyLayoutServices;
use super::primitives::{TextFlow, TextMetrics};
use super::settings::FontFace;
use crate::protocol::model::{Rect, SchemaIcons};
use crate::ui::renderers::DirectCompositionRenderer;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use windows::core::Error;

/// Backend-facing platform services. It may measure text and track the anchor,
/// but it never presents a scene. The shell owns the shared renderer handle.
pub struct WindowsLegacyServices {
    renderer: Weak<RefCell<DirectCompositionRenderer>>,
}

impl WindowsLegacyServices {
    pub fn from_renderer(renderer: Rc<RefCell<DirectCompositionRenderer>>) -> Self {
        Self {
            renderer: Rc::downgrade(&renderer),
        }
    }

    fn renderer(&self) -> windows::core::Result<Rc<RefCell<DirectCompositionRenderer>>> {
        self.renderer.upgrade().ok_or_else(|| {
            windows::core::Error::new(
                windows::core::HRESULT(0x80004003u32 as i32),
                "legacy renderer is no longer owned by the UI shell",
            )
        })
    }
}

impl LegacyLayoutServices for WindowsLegacyServices {
    type Error = Error;

    fn configure_fonts(&mut self, files: &[std::path::PathBuf]) -> std::io::Result<()> {
        let renderer = self
            .renderer()
            .map_err(|error| std::io::Error::other(error.message()))?;
        renderer.borrow_mut().configure_fonts(files)
    }

    fn measure_text(
        &self,
        text: &str,
        faces: &[FontFace],
        size: f32,
        flow: TextFlow,
    ) -> windows::core::Result<TextMetrics> {
        let renderer = self.renderer()?;
        renderer.borrow().measure_text(text, faces, size, flow)
    }

    fn work_area(&self) -> Rect {
        self.renderer()
            .map(|renderer| renderer.borrow().work_area())
            .unwrap_or(Rect {
                x: 0.0,
                y: 0.0,
                width: 900.0,
                height: 600.0,
            })
    }

    fn window_origin(&self) -> (f32, f32) {
        self.renderer()
            .map(|renderer| renderer.borrow().window_origin())
            .unwrap_or_default()
    }

    fn scale(&self) -> f32 {
        self.renderer()
            .map(|renderer| renderer.borrow().scale())
            .unwrap_or(1.0)
    }

    fn set_input_position(&mut self, rect: Rect) {
        if let Ok(renderer) = self.renderer() {
            renderer.borrow_mut().set_input_position(rect);
        }
    }

    fn set_schema_icons(&mut self, icons: &SchemaIcons) {
        if let Ok(renderer) = self.renderer() {
            renderer.borrow_mut().set_schema_icons(icons);
        }
    }

    fn pointer_position(&self) -> Option<(f32, f32)> {
        self.renderer()
            .ok()
            .and_then(|renderer| renderer.borrow().pointer_position())
    }

    fn set_visible(&mut self, visible: bool) -> Result<(), Self::Error> {
        let renderer = self.renderer()?;
        renderer.borrow_mut().set_visible(visible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::{Candidate, InputContext, InputStatus, Text};
    use crate::ui::backends::legacy::{CompositionLayout, CompositionStyle};
    use crate::ui::render::{SceneNode, UiRenderer};

    #[test]
    fn native_renderer_presents_legacy_scene_without_frame() -> windows::core::Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _apartment = Apartment;

        let mut host = DirectCompositionRenderer::new()?;
        let mut style = CompositionStyle {
            layout: CompositionLayout::Horizontal,
            ..Default::default()
        };
        style.layout_settings.shadow_radius = 2.0;
        style.colors.shadow = crate::ui::backends::legacy::Color(10, 20, 30, 120);
        let input = InputContext {
            preedit: Text {
                value: "abc😀".into(),
                cursor: Some("abc😀".len()),
                ..Default::default()
            },
            candidates: vec![Candidate {
                label: "1".into(),
                text: "候选".into(),
                comment: "comment".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let output = super::super::layout::compose_scene_output(
            &input,
            &InputStatus::default(),
            &style,
            |text, faces, size, flow| host.measure_text(text, faces, size, flow),
        )
        .map_err(|error| {
            windows::core::Error::new(
                windows::core::HRESULT(0x80004005u32 as i32),
                format!("scene measurement failed: {error}"),
            )
        })?;
        let scene = output.scene;
        let mut presentation = output.presentation;
        presentation.input_position = Rect {
            x: 100.0,
            y: 100.0,
            height: 20.0,
            ..Default::default()
        };
        scene
            .validate(host.capabilities())
            .expect("legacy scene should validate");
        assert!(
            scene
                .nodes
                .iter()
                .any(|node| matches!(node, SceneNode::Text { .. }))
        );
        assert!(
            scene
                .nodes
                .iter()
                .any(|node| matches!(node, SceneNode::Shadow { .. }))
        );
        host.present(crate::ui::render::SurfaceId::Main, &scene, presentation)?;
        host.set_visible(false)?;
        Ok(())
    }
}
