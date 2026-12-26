//! Concrete Windows backend selection belongs to the UI process.
use super::*;
use crate::protocol::model::{Rect, UiModel};
use crate::protocol::view::NavigationMap;
use crate::protocol::view::{UiControlRequest, UiControlResponse};
use crate::ui::backends::abc::{AbcBackend, AbcServices};
use crate::ui::backends::eleven::{ElevenBackend, ElevenServices};
use crate::ui::backends::legacy::{LegacyBackend, LegacyLayoutServices, WindowsLegacyServices};
use crate::ui::backends::win10::{Win10Backend, Win10Services};
use crate::ui::config::{BackendConfig, UiConfig};
use crate::ui::render::{RenderPresentation, RenderScene, RenderSurface, SurfaceId, UiRenderer};
use crate::ui::renderers::{DirectCompositionRenderer, HwndDirect2DRenderer, XamlIslandRenderer};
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
    Abc {
        view: AbcBackend,
        renderer: Rc<RefCell<HwndDirect2DRenderer>>,
    },
    Eleven {
        view: ElevenBackend,
        renderer: Rc<RefCell<XamlIslandRenderer>>,
    },
}

impl Backend {
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        Self::create(UiConfig::load_backend(path, false)?)
    }

    fn create(config: BackendConfig) -> Result<Self, Box<dyn std::error::Error>> {
        crate::ui::requirements::check(config.name())?;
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
            BackendConfig::Eleven(settings) => {
                let renderer = Rc::new(RefCell::new(XamlIslandRenderer::new(
                    thread, WM_THEME, WM_REPAINT,
                )?));
                let services = ElevenServices::from_renderer(Rc::clone(&renderer));
                let view = ElevenBackend::new(settings, services)?;
                Ok(Self::Eleven { view, renderer })
            }
            BackendConfig::Abc(settings) => {
                let renderer = Rc::new(RefCell::new(HwndDirect2DRenderer::new(
                    &settings.font_face,
                    settings.font_point,
                    thread,
                    WM_THEME,
                    WM_REPAINT,
                )?));
                let services = AbcServices::from_renderer(Rc::clone(&renderer));
                let view = AbcBackend::new(settings, services)?;
                Ok(Self::Abc { view, renderer })
            }
        }
    }

    pub fn reload_config(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let config = UiConfig::load_backend(path, true)?;
        crate::ui::requirements::check(config.name())?;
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
            (Self::Abc { view, renderer }, BackendConfig::Abc(settings)) => {
                renderer
                    .borrow_mut()
                    .configure(&settings.font_face, settings.font_point)?;
                view.configure(settings)?;
            }
            (Self::Eleven { view, .. }, BackendConfig::Eleven(settings)) => {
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
                "list_backends" => Ok(serde_json::to_vec(&serde_json::json!({
                    "backends": crate::ui::requirements::BACKENDS,
                    "requirements": crate::ui::requirements::backend_requirement_list(),
                }))?),
                "get_active_backend" => Ok(serde_json::to_vec(
                    &serde_json::json!({ "backend": self.name() }),
                )?),
                "set_active_backend" => {
                    if !crate::ui::requirements::BACKENDS.contains(&request.backend.as_str()) {
                        return Err(format!("unsupported UI backend: {}", request.backend).into());
                    }
                    crate::ui::requirements::check(&request.backend)?;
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
            Self::Abc { .. } => false,
            Self::Eleven { view, .. } => view.set_dark_mode(dark),
        }
    }
    pub fn capture_target(&self, x: i32, y: i32) -> Option<Rect> {
        match self {
            Self::Legacy { view, .. } => view.capture_target(x, y),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } => None,
        }
    }
    pub fn presentation_id(&self) -> u64 {
        match self {
            Self::Legacy { view, .. } => view.presentation_id(),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } => 0,
        }
    }
    pub fn window_origin(&self) -> (f32, f32) {
        match self {
            Self::Legacy { view, .. } => view.host().window_origin(),
            Self::Win10 { view, .. } => view.window_origin(),
            Self::Abc { view, .. } => view.window_origin(),
            Self::Eleven { view, .. } => view.window_origin(),
        }
    }
    pub fn capture_to_clipboard(&self, rect: Rect) -> windows::core::Result<()> {
        match self {
            Self::Legacy { renderer, .. } => renderer.borrow().capture_to_clipboard(rect),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } => {
                Err(windows::core::Error::from_hresult(E_NOTIMPL))
            }
        }
    }
}

fn sync_surfaces<R>(
    renderer: &mut R,
    surfaces: Vec<RenderSurface>,
    repaint: bool,
) -> Result<(), windows::core::Error>
where
    R: UiRenderer<Error = windows::core::Error>,
{
    let mut shown = Vec::new();
    for surface in &surfaces {
        surface
            .scene
            .validate(renderer.capabilities())
            .map_err(|message| {
                windows::core::Error::new(windows::core::HRESULT(0x80004005u32 as i32), message)
            })?;
        if repaint {
            renderer.repaint(surface.id, &surface.scene, surface.presentation)?;
        } else {
            renderer.present(surface.id, &surface.scene, surface.presentation)?;
        }
        shown.push(surface.id);
    }
    for id in SurfaceId::ALL {
        if !shown.contains(&id) {
            renderer.hide(id)?;
        }
    }
    Ok(())
}

impl UiBackend for Backend {
    type Error = windows::core::Error;
    fn name(&self) -> &'static str {
        match self {
            Self::Legacy { view, .. } => view.name(),
            Self::Win10 { view, .. } => view.name(),
            Self::Abc { view, .. } => view.name(),
            Self::Eleven { view, .. } => view.name(),
        }
    }
    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        match self {
            Self::Eleven { view, renderer } => {
                view.update(model)?;
                // Scene construction can query renderer-backed environment
                // services; finish it before taking the exclusive render borrow.
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, false)
            }
            Self::Legacy { view, renderer } => {
                view.update(model)?;
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, false)?;
                Ok(())
            }
            Self::Win10 { view, renderer } => {
                view.update(model)?;
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, false)?;
                Ok(())
            }
            Self::Abc { view, renderer } => {
                view.update(model)?;
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, false)?;
                Ok(())
            }
        }
    }
    fn repaint(&mut self) -> Result<(), Self::Error> {
        match self {
            Self::Eleven { view, renderer } => {
                view.repaint()?;
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, true)
            }
            Self::Legacy { view, renderer } => {
                view.repaint()?;
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, true)?;
                Ok(())
            }
            Self::Win10 { view, renderer } => {
                view.repaint()?;
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, true)?;
                Ok(())
            }
            Self::Abc { view, renderer } => {
                view.repaint()?;
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, true)?;
                Ok(())
            }
        }
    }
    fn navigation_map(&self) -> NavigationMap {
        match self {
            Self::Legacy { view, .. } => view.navigation_map(),
            Self::Win10 { view, .. } => view.navigation_map(),
            Self::Abc { view, .. } => view.navigation_map(),
            Self::Eleven { view, .. } => view.navigation_map(),
        }
    }
    fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        match self {
            Self::Legacy { view, .. } => view.handle_pointer(event),
            Self::Win10 { view, .. } => view.handle_pointer(event),
            Self::Abc { view, .. } => view.handle_pointer(event),
            Self::Eleven { view, .. } => view.handle_pointer(event),
        }
    }
    fn take_repaint_request(&mut self) -> bool {
        match self {
            Self::Legacy { view, .. } => view.take_repaint_request(),
            Self::Win10 { view, .. } => view.take_repaint_request(),
            Self::Abc { view, .. } => view.take_repaint_request(),
            Self::Eleven { view, .. } => view.take_repaint_request(),
        }
    }
    fn render_scene(&self) -> Option<RenderScene> {
        match self {
            Self::Legacy { view, .. } => view.render_scene(),
            Self::Win10 { view, .. } => Some(view.render_scene()),
            Self::Eleven { view, .. } => UiBackend::render_scene(view),
            Self::Abc { .. } => self.render_surfaces().into_iter().next().map(|s| s.scene),
        }
    }
    fn render_presentation(&self) -> Option<RenderPresentation> {
        match self {
            Self::Legacy { view, .. } => view.render_presentation(),
            Self::Win10 { view, .. } => view.render_presentation(),
            Self::Eleven { view, .. } => view.render_presentation(),
            Self::Abc { .. } => self
                .render_surfaces()
                .into_iter()
                .next()
                .map(|s| s.presentation),
        }
    }
    fn render_surfaces(&self) -> Vec<RenderSurface> {
        match self {
            Self::Legacy { view, .. } => view.render_surfaces(),
            Self::Win10 { view, .. } => view.render_surfaces(),
            Self::Abc { view, .. } => view.render_surfaces(),
            Self::Eleven { view, .. } => view.render_surfaces(),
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
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                crate::ui::renderers::shutdown_xaml_thread();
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
        std::fs::write(
            file.path(),
            "backend='abc'\n[backends.abc]\nfont_face='Microsoft YaHei'\nfont_point=16\nantialiasing=false\nhighlight_color='#123456'",
        )?;
        view.reload_config(file.path())?;
        assert_eq!(view.name(), "abc");
        view.update(&UiModel::default())?;
        for text in [
            "backend='abc'\n[backends.abc]\nunknown=true",
            "backend='abc'\n[backends.abc]\nantialiasing='no'",
            "backend='abc'\n[backends.abc]\nhighlight_color='blue'",
            "backend='abc'\n[backends.abc]\nfont_face=''",
            "backend='abc'\n[backends.abc]\nfont_point=0",
        ] {
            std::fs::write(file.path(), text)?;
            assert!(view.reload_config(file.path()).is_err());
            assert_eq!(view.name(), "abc");
        }
        let mut model = UiModel {
            revision: 1,
            input_position: Some(Rect {
                x: 10.0,
                y: 10.0,
                width: 1.0,
                height: 20.0,
            }),
            ..Default::default()
        };
        model.context.preedit = crate::protocol::model::Text::new("a");
        view.update(&model)?;
        let surfaces = UiBackend::render_surfaces(&view);
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0].id, SurfaceId::Preedit);
        if crate::ui::requirements::check("eleven").is_ok() {
            std::fs::write(file.path(), "backend='eleven'")?;
            view.reload_config(file.path())?;
            assert_eq!(view.name(), "eleven");
            // Empty snapshots exercise lifecycle without showing a desktop UI.
            view.update(&UiModel::default())?;
            model.context.candidates = vec![crate::protocol::model::Candidate {
                label: "1".into(),
                text: "候选".into(),
                comment: "candidate".into(),
            }];
            // Nonempty content exercises scene creation through the renderer
            // services, including the outer corner radius environment query.
            view.update(&model)?;
            assert_eq!(view.render_surfaces().len(), 1);
            view.repaint()?;
            view.update(&UiModel::default())?;
            let response = view.control(
                UiControlRequest {
                    request_id: 19,
                    action: "list_backends".into(),
                    backend: String::new(),
                    payload: None,
                },
                file.path(),
            );
            assert!(response.success);
            assert_eq!(
                response.payload.unwrap()["requirements"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
            let old = std::fs::read_to_string(file.path())?;
            let response = view.control(
                UiControlRequest {
                    request_id: 20,
                    action: "apply_settings".into(),
                    backend: "eleven".into(),
                    payload: Some(serde_json::json!({"font_point":0})),
                },
                file.path(),
            );
            assert!(!response.success);
            assert_eq!(view.name(), "eleven");
            view.update(&model)?;
            view.repaint()?;
            view.update(&UiModel::default())?;
            assert_eq!(std::fs::read_to_string(file.path())?, old);
            std::fs::write(file.path(), "backend='win10'")?;
            view.reload_config(file.path())?;
            std::fs::write(file.path(), "backend='eleven'")?;
            view.reload_config(file.path())?;
            assert_eq!(view.name(), "eleven");
            view.update(&model)?;
            view.repaint()?;
            let mut indicator = UiModel {
                input_position: model.input_position,
                ..Default::default()
            };
            indicator.context.auxiliary = crate::protocol::model::Text::new("中");
            indicator.context.auxiliary_kind =
                Some(crate::protocol::model::AuxiliaryKind::AsciiMode);
            view.update(&indicator)?;
            view.repaint()?;
            view.update(&UiModel::default())?;
        }
        Ok(())
    }
}
