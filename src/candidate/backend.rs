//! Concrete Windows backend selection belongs to the UI process.
use super::*;
use crate::protocol::model::{Rect, UiModel};
use crate::protocol::view::NavigationMap;
use crate::protocol::view::{UiControlRequest, UiControlResponse};
use crate::ui::backends::legacy::{LegacyBackend, LegacyLayoutServices, WindowsLegacyServices};
use crate::ui::backends::win10::{Win10Backend, Win10Services};
use crate::ui::config::{BackendConfig, UiConfig};
use crate::ui::render::{RenderPresentation, RenderScene, UiRenderer};
use crate::ui::renderers::{DirectCompositionRenderer, HwndDirect2DRenderer};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

pub(super) enum Backend {
    Legacy {
        view: LegacyBackend<WindowsLegacyServices>,
        renderer: Rc<RefCell<DirectCompositionRenderer>>,
    },
    Win10 {
        view: Win10Backend,
        renderer: Rc<RefCell<HwndDirect2DRenderer>>,
    },
}

impl Backend {
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        Self::create(UiConfig::load_backend(path, false)?)
    }

    fn create(config: BackendConfig) -> Result<Self, Box<dyn std::error::Error>> {
        let thread = unsafe { GetCurrentThreadId() };
        match config {
            BackendConfig::Legacy(config) => {
                let renderer = Rc::new(RefCell::new(DirectCompositionRenderer::new()?));
                let services = WindowsLegacyServices::from_renderer(Rc::clone(&renderer));
                let mut view = LegacyBackend::new(services);
                view.set_config(config)?;
                renderer.borrow().watch_settings(thread, WM_THEME)?;
                view.set_dark_mode(crate::ui::backends::legacy::apps_use_dark_mode());
                Ok(Self::Legacy { view, renderer })
            }
            BackendConfig::Win10(settings) => {
                let renderer = Rc::new(RefCell::new(HwndDirect2DRenderer::new(
                    &settings.font_face,
                    settings.font_point,
                    thread,
                    WM_THEME,
                    WM_REPAINT,
                )?));
                let services = Win10Services::from_renderer(Rc::clone(&renderer));
                let view = Win10Backend::new(settings, services)?;
                Ok(Self::Win10 { view, renderer })
            }
        }
    }

    pub fn reload_config(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let config = UiConfig::load_backend(path, true)?;
        match (&mut *self, config) {
            (Self::Legacy { view, .. }, BackendConfig::Legacy(config)) => {
                view.set_config(config)?
            }
            (Self::Win10 { view, renderer }, BackendConfig::Win10(settings)) => {
                renderer
                    .borrow_mut()
                    .configure(&settings.font_face, settings.font_point)?;
                view.configure(settings)?;
            }
            (_, config) => {
                let replacement = Self::create(config)?;
                *self = replacement;
            }
        }
        Ok(())
    }

    pub fn control(&mut self, request: UiControlRequest, path: &Path) -> UiControlResponse {
        let result = (|| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
            match request.action.as_str() {
                "list_backends" => Ok(serde_json::to_vec(
                    &serde_json::json!({ "backends": ["legacy", "win10"] }),
                )?),
                "get_active_backend" => Ok(serde_json::to_vec(
                    &serde_json::json!({ "backend": self.name() }),
                )?),
                "set_active_backend" => {
                    if !matches!(request.backend.as_str(), "legacy" | "win10") {
                        return Err(format!("unsupported UI backend: {}", request.backend).into());
                    }
                    let old = std::fs::read_to_string(path).unwrap_or_default();
                    crate::ui::config::UiConfig::save_backend_selection(path, &request.backend)?;
                    if let Err(error) = self.reload_config(path) {
                        if old.is_empty() {
                            let _ = std::fs::remove_file(path);
                        } else {
                            let _ = std::fs::write(path, old);
                        }
                        return Err(error);
                    }
                    Ok(Vec::new())
                }
                "get_settings_schema" => {
                    let schema = crate::ui::settings::schema(&request.backend)
                        .ok_or_else(|| format!("unsupported UI backend: {}", request.backend))?;
                    Ok(serde_json::to_vec(&schema)?)
                }
                "get_settings" => Ok(serde_json::to_vec(
                    &crate::ui::config::UiConfig::backend_settings(path, &request.backend)?,
                )?),
                "apply_settings" => {
                    let patch = request
                        .payload
                        .ok_or("apply_settings requires a settings payload")?;
                    let old = std::fs::read_to_string(path).unwrap_or_default();
                    crate::ui::config::UiConfig::apply_backend_settings(
                        path,
                        &request.backend,
                        &patch,
                    )?;
                    if let Err(error) = self.reload_config(path) {
                        if old.is_empty() {
                            let _ = std::fs::remove_file(path);
                        } else {
                            let _ = std::fs::write(path, old);
                        }
                        return Err(error);
                    }
                    Ok(Vec::new())
                }
                "preview_settings" => {
                    let patch = request
                        .payload
                        .ok_or("preview_settings requires a settings payload")?;
                    let current =
                        crate::ui::config::UiConfig::backend_settings(path, &request.backend)?;
                    let mut preview = current;
                    if let (Some(current), Some(patch)) =
                        (preview.as_object_mut(), patch.as_object())
                    {
                        current.extend(patch.clone());
                    }
                    Ok(serde_json::to_vec(&preview)?)
                }
                action => Err(format!("unknown UI control action: {action}").into()),
            }
        })();
        match result {
            Ok(payload) => UiControlResponse {
                request_id: request.request_id,
                success: true,
                backend: self.name().into(),
                error: None,
                payload: if payload.is_empty() {
                    None
                } else {
                    serde_json::from_slice(&payload).ok()
                },
            },
            Err(error) => UiControlResponse {
                request_id: request.request_id,
                success: false,
                backend: self.name().into(),
                error: Some(error.to_string()),
                payload: None,
            },
        }
    }

    pub fn set_dark_mode(&mut self, dark: bool) -> bool {
        match self {
            Self::Legacy { view, .. } => view.set_dark_mode(dark),
            Self::Win10 { view, .. } => view.set_dark_mode(dark),
        }
    }
    pub fn capture_target(&self, x: i32, y: i32) -> Option<Rect> {
        match self {
            Self::Legacy { view, .. } => view.capture_target(x, y),
            Self::Win10 { .. } => None,
        }
    }
    pub fn presentation_id(&self) -> u64 {
        match self {
            Self::Legacy { view, .. } => view.presentation_id(),
            Self::Win10 { .. } => 0,
        }
    }
    pub fn window_origin(&self) -> (f32, f32) {
        match self {
            Self::Legacy { view, .. } => view.host().window_origin(),
            Self::Win10 { view, .. } => view.window_origin(),
        }
    }
    pub fn capture_to_clipboard(&self, rect: Rect) -> windows::core::Result<()> {
        match self {
            Self::Legacy { renderer, .. } => renderer.borrow().capture_to_clipboard(rect),
            Self::Win10 { .. } => Err(windows::core::Error::from_hresult(E_NOTIMPL)),
        }
    }
}

fn present_scene<R>(
    renderer: &mut R,
    scene: &RenderScene,
    presentation: RenderPresentation,
) -> Result<(), windows::core::Error>
where
    R: UiRenderer<Error = windows::core::Error>,
{
    scene.validate(renderer.capabilities()).map_err(|message| {
        windows::core::Error::new(windows::core::HRESULT(0x80004005u32 as i32), message)
    })?;
    renderer.present(scene, presentation)
}

fn repaint_scene<R>(
    renderer: &mut R,
    scene: &RenderScene,
    presentation: RenderPresentation,
) -> Result<(), windows::core::Error>
where
    R: UiRenderer<Error = windows::core::Error>,
{
    scene.validate(renderer.capabilities()).map_err(|message| {
        windows::core::Error::new(windows::core::HRESULT(0x80004005u32 as i32), message)
    })?;
    renderer.repaint(scene, presentation)
}

impl UiBackend for Backend {
    type Error = windows::core::Error;
    fn name(&self) -> &'static str {
        match self {
            Self::Legacy { view, .. } => view.name(),
            Self::Win10 { view, .. } => view.name(),
        }
    }
    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        match self {
            Self::Legacy { view, renderer } => {
                view.update(model)?;
                if let (Some(scene), Some(presentation)) =
                    (view.render_scene(), view.render_presentation())
                {
                    present_scene(&mut *renderer.borrow_mut(), &scene, presentation)?;
                }
                Ok(())
            }
            Self::Win10 { view, renderer } => {
                view.update(model)?;
                if let Some(presentation) = view.render_presentation() {
                    let scene = view.render_scene();
                    present_scene(&mut *renderer.borrow_mut(), &scene, presentation)?;
                } else {
                    renderer.borrow_mut().hide();
                }
                Ok(())
            }
        }
    }
    fn repaint(&mut self) -> Result<(), Self::Error> {
        match self {
            Self::Legacy { view, renderer } => {
                view.repaint()?;
                if let (Some(scene), Some(presentation)) =
                    (view.render_scene(), view.render_presentation())
                {
                    repaint_scene(&mut *renderer.borrow_mut(), &scene, presentation)?;
                }
                Ok(())
            }
            Self::Win10 { view, renderer } => {
                view.repaint()?;
                if let Some(presentation) = view.render_presentation() {
                    let scene = view.render_scene();
                    repaint_scene(&mut *renderer.borrow_mut(), &scene, presentation)?;
                }
                Ok(())
            }
        }
    }
    fn navigation_map(&self) -> NavigationMap {
        match self {
            Self::Legacy { view, .. } => view.navigation_map(),
            Self::Win10 { view, .. } => view.navigation_map(),
        }
    }
    fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        match self {
            Self::Legacy { view, .. } => view.handle_pointer(event),
            Self::Win10 { view, .. } => view.handle_pointer(event),
        }
    }
    fn take_repaint_request(&mut self) -> bool {
        match self {
            Self::Legacy { view, .. } => view.take_repaint_request(),
            Self::Win10 { view, .. } => view.take_repaint_request(),
        }
    }
    fn render_scene(&self) -> Option<RenderScene> {
        match self {
            Self::Legacy { view, .. } => view.render_scene(),
            Self::Win10 { view, .. } => Some(view.render_scene()),
        }
    }
    fn render_presentation(&self) -> Option<RenderPresentation> {
        match self {
            Self::Legacy { view, .. } => view.render_presentation(),
            Self::Win10 { view, .. } => view.render_presentation(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_switches_native_backends_and_retains_previous_on_config_or_resource_failure()
    -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe {
                    CoUninitialize();
                }
            }
        }
        let _com = Com;
        let mut msg = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        }
        let file = crate::test_support::SignalFile::new("native-backend-switch");
        std::fs::write(file.path(), "backend='win10'")?;
        let mut view = Backend::load(file.path())?;
        assert_eq!(view.name(), "win10");
        for text in [
            "backend='win10'\n[backends.win10]\nunknown=true",
            "backend='legacy'\n[backends.legacy]\nfont_files=['missing-win10-switch-font.ttf']",
        ] {
            std::fs::write(file.path(), text)?;
            assert!(view.reload_config(file.path()).is_err());
            assert_eq!(view.name(), "win10");
        }
        std::fs::write(file.path(), "backend='legacy'")?;
        view.reload_config(file.path())?;
        assert_eq!(view.name(), "legacy");
        view.update(&UiModel::default())?;
        std::fs::write(
            file.path(),
            "backend='win10'\n[backends.win10]\ntheme='light'",
        )?;
        view.reload_config(file.path())?;
        assert_eq!(view.name(), "win10");
        view.update(&UiModel::default())?;
        Ok(())
    }
}
