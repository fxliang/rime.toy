//! Concrete Windows backend selection belongs to the UI process.
use super::{WM_REPAINT, WM_THEME};
use crate::backends::abc::{AbcBackend, AbcServices};
use crate::backends::eleven::{ElevenBackend, ElevenServices};
use crate::backends::legacy::{LegacyBackend, LegacyLayoutServices, WindowsLegacyServices};
use crate::backends::win10::{Win10Backend, Win10Services};
use crate::config::{BackendConfig, UiConfig};
use crate::protocol::model::{Rect, UiModel};
use crate::protocol::view::NavigationMap;
use crate::protocol::view::{UiControlRequest, UiControlResponse};
use crate::render::{RenderPresentation, RenderScene, RenderSurface, SurfaceId, UiRenderer};
use crate::renderers::{DirectCompositionRenderer, HwndDirect2DRenderer, XamlIslandRenderer};
use crate::{PointerEvent, UiAction, UiBackend};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use windows::Win32::Foundation::*;
#[cfg(test)]
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::*;

fn wasm_error(error: Box<dyn std::error::Error>) -> windows::core::Error {
    windows::core::Error::new(
        windows::core::HRESULT(0x80004005u32 as i32),
        error.to_string(),
    )
}

pub enum Backend {
    Web {
        view: crate::backends::web::WebBackend,
        presenter: super::webview::WebPresenter,
    },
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
    Wasm {
        view: crate::backends::wasm::WasmBackend,
        renderer: PluginRenderer,
        scale: f32,
    },
    #[cfg(feature = "lua-ui")]
    Lua {
        view: crate::backends::lua::LuaBackend,
        renderer: PluginRenderer,
        scale: f32,
    },
}

pub enum PluginRenderer {
    Hwnd(Rc<RefCell<HwndDirect2DRenderer>>),
    Composition(Rc<RefCell<DirectCompositionRenderer>>),
}

#[cfg(all(test, feature = "lua-ui"))]
type LuaRenderer = PluginRenderer;

fn transient_presentation_error(error: &windows::core::Error) -> bool {
    use windows::Win32::Graphics::Dxgi::{
        DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
    };
    matches!(
        error.code(),
        E_ACCESSDENIED
            | D2DERR_RECREATE_TARGET
            | DXGI_ERROR_DEVICE_REMOVED
            | DXGI_ERROR_DEVICE_RESET
            | DXGI_ERROR_NOT_CURRENTLY_AVAILABLE
    )
}

impl PluginRenderer {
    #[cfg(test)]
    fn suppress_show(&self) {
        match self {
            Self::Hwnd(renderer) => renderer.borrow_mut().set_suppress_show(true),
            Self::Composition(renderer) => renderer.borrow_mut().set_suppress_show(true),
        }
    }
    fn create(settings: &serde_json::Value, thread: u32) -> windows::core::Result<Self> {
        match settings
            .get("renderer")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("hwnd_direct2d")
        {
            "direct_composition" => {
                let mut renderer = DirectCompositionRenderer::new()?;
                renderer.watch_settings(thread, WM_THEME)?;
                renderer.watch_environment(thread, WM_REPAINT)?;
                Ok(Self::Composition(Rc::new(RefCell::new(renderer))))
            }
            "hwnd_direct2d" => Ok(Self::Hwnd(Rc::new(RefCell::new(
                HwndDirect2DRenderer::new(
                    "Microsoft YaHei UI",
                    14.0,
                    thread,
                    WM_THEME,
                    WM_REPAINT,
                )?,
            )))),
            _ => Err(windows::core::Error::new(
                E_INVALIDARG,
                "unsupported plugin renderer",
            )),
        }
    }
    fn resources(&self, resources: std::collections::HashMap<String, crate::render::IconResource>) {
        match self {
            Self::Hwnd(renderer) => renderer.borrow_mut().configure_icon_resources(resources),
            Self::Composition(renderer) => {
                renderer.borrow_mut().configure_icon_resources(resources)
            }
        }
    }
    fn services(&self) -> Rc<dyn crate::render::RendererServices> {
        match self {
            Self::Hwnd(renderer) => Rc::new(crate::render::RendererServiceAdapter::new(renderer)),
            Self::Composition(renderer) => {
                Rc::new(crate::render::RendererServiceAdapter::new(renderer))
            }
        }
    }
    fn surface_scale(&self, surface: SurfaceId) -> Option<f32> {
        match self {
            Self::Hwnd(renderer) => renderer.borrow().surface_scale(surface),
            Self::Composition(renderer) => renderer.borrow().surface_scale(surface),
        }
    }
    fn surface_origin(&self, surface: SurfaceId) -> Option<(i32, i32)> {
        match self {
            Self::Hwnd(renderer) => renderer.borrow().surface_origin(surface),
            Self::Composition(renderer) => renderer.borrow().surface_origin(surface),
        }
    }

    fn window_origin(&self) -> (i32, i32) {
        match self {
            Self::Hwnd(renderer) => {
                let (x, y) = renderer.borrow().window_origin();
                (x, y)
            }
            Self::Composition(renderer) => {
                let (x, y) = renderer.borrow().window_origin();
                (x as i32, y as i32)
            }
        }
    }

    fn sync(
        &self,
        mut surfaces: Vec<RenderSurface>,
        repaint: bool,
    ) -> Result<(), windows::core::Error> {
        for surface in &mut surfaces {
            if surface.presentation.scale.is_none() {
                surface.presentation.scale = Some(
                    super::environment::query(Some(surface.presentation.input_position))?.scale,
                );
            }
        }
        crate::render::SceneOutput {
            surfaces: surfaces.clone(),
        }
        .validate(
            self.services()
                .capabilities()
                .map_err(|message| windows::core::Error::new(E_FAIL, message))?,
            self.services()
                .surface_capabilities()
                .map_err(|message| windows::core::Error::new(E_FAIL, message))?,
        )
        .map_err(|message| windows::core::Error::new(E_FAIL, message))?;
        let result = match self {
            Self::Hwnd(renderer) => sync_surfaces(&mut *renderer.borrow_mut(), surfaces, repaint),
            Self::Composition(renderer) => {
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, repaint)
            }
        };
        if let Err(error) = &result {
            crate::startup::event(format_args!(
                "UI PLUGIN PRESENTATION ERROR retryable={} error={error}",
                transient_presentation_error(error)
            ));
        }
        result
    }

    fn hide_all(&self) {
        match self {
            Self::Hwnd(renderer) => {
                let _ = renderer.borrow_mut().retain_surfaces(&[]);
            }
            Self::Composition(renderer) => {
                let _ = renderer.borrow_mut().retain_surfaces(&[]);
            }
        }
    }
}

impl Backend {
    pub fn recover_runtime(
        &mut self,
        path: &Path,
        model: &UiModel,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let pending = match self {
            Self::Web { presenter, .. } => presenter.take_recovery_request(),
            Self::Wasm { view, .. } => view.take_recovery_request(),
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, .. } => view.take_recovery_request(),
            _ => false,
        };
        if !pending {
            return Ok(false);
        }
        let failed = self.name().to_owned();
        let mut replacement = Self::create(UiConfig::load_legacy_backend(path)?)?;
        replacement.update(model)?;
        *self = replacement;
        crate::startup::event(format_args!(
            "UI RUNTIME FALLBACK backend={failed} replacement=legacy"
        ));
        Ok(true)
    }
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let requested = UiConfig::load_backend(path, false);
        match requested {
            Ok(config) => match Self::create(config) {
                Ok(backend) => Ok(backend),
                Err(error) => {
                    crate::startup::event(format_args!("UI BACKEND FALLBACK error={error}"));
                    Self::create(UiConfig::load_legacy_backend(path)?)
                }
            },
            Err(error) => {
                crate::startup::event(format_args!("UI BACKEND FALLBACK config_error={error}"));
                Self::create(UiConfig::load_legacy_backend(path)?)
            }
        }
    }

    #[cfg(feature = "settings-ui")]
    pub async fn create_preview(config: BackendConfig) -> Result<Self, Box<dyn std::error::Error>> {
        if let BackendConfig::Web { plugin, settings } = config {
            let presenter = super::webview::WebPresenter::new_preview(&plugin.module).await?;
            let view = crate::backends::web::WebBackend::new(plugin.id(), settings);
            Ok(Self::Web { view, presenter })
        } else {
            Self::create(config)
        }
    }

    pub fn create(config: BackendConfig) -> Result<Self, Box<dyn std::error::Error>> {
        if !matches!(config.name(), "wasm" | "lua" | "web") {
            crate::requirements::check(config.name())?;
        }
        let thread = unsafe { GetCurrentThreadId() };
        match config {
            BackendConfig::Web { plugin, settings } => {
                let presenter = super::webview::WebPresenter::new(&plugin.module)?;
                let view = crate::backends::web::WebBackend::new(plugin.id(), settings);
                Ok(Self::Web { view, presenter })
            }
            BackendConfig::Wasm { plugin, settings } => {
                let renderer = PluginRenderer::create(&settings, thread)?;
                renderer.resources(plugin.resources()?);
                let mut view = crate::backends::wasm::WasmBackend::new(
                    plugin,
                    settings,
                    renderer.services(),
                    Rc::new(crate::environment::WindowsPlatformServices),
                )?;
                view.dark = crate::theme::apps_use_dark_mode();
                Ok(Self::Wasm {
                    view,
                    renderer,
                    scale: 1.0,
                })
            }
            #[cfg(feature = "lua-ui")]
            BackendConfig::Lua { plugin, settings } => {
                let renderer = PluginRenderer::create(&settings, thread)?;
                renderer.resources(plugin.resources()?);
                let services = renderer.services();
                let mut view = crate::backends::lua::LuaBackend::new(
                    plugin,
                    settings,
                    services,
                    Rc::new(|reference| {
                        super::environment::query(reference).map_err(|error| error.to_string())
                    }),
                )?;
                view.dark = crate::theme::apps_use_dark_mode();
                Ok(Self::Lua {
                    view,
                    renderer,
                    scale: 1.0,
                })
            }
            BackendConfig::Legacy(config) => {
                let renderer = Rc::new(RefCell::new(DirectCompositionRenderer::new()?));
                let services = WindowsLegacyServices::from_renderer(Rc::clone(&renderer));
                let mut view = LegacyBackend::new(services);
                view.set_config(config)?;
                renderer.borrow().watch_settings(thread, WM_THEME)?;
                renderer
                    .borrow_mut()
                    .watch_environment(thread, WM_REPAINT)?;
                view.set_dark_mode(crate::backends::legacy::apps_use_dark_mode());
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

    #[cfg(test)]
    pub fn reload_config(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        self.reload_with_model(path, None)
    }

    pub fn reload_with_model(
        &mut self,
        path: &Path,
        model: Option<&UiModel>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let config = UiConfig::load_backend(path, true)?;
        if !matches!(config.name(), "wasm" | "lua" | "web") {
            crate::requirements::check(config.name())?;
        }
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
                let mut replacement = Self::create(config)?;
                if let Some(model) = model {
                    replacement.update(model)?;
                }
                *self = replacement;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn control(&mut self, request: UiControlRequest, path: &Path) -> UiControlResponse {
        self.control_with_model(request, path, None)
    }

    pub fn control_with_model(
        &mut self,
        request: UiControlRequest,
        path: &Path,
        model: Option<&UiModel>,
    ) -> UiControlResponse {
        let result = (|| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
            match request.action.as_str() {
                "list_backends" | "refresh_backends" => {
                    let registry = crate::config::registry::Registry::discover(path)?;
                    Ok(serde_json::to_vec(&serde_json::json!({
                        "backends": registry.entries.iter().map(|entry| &entry.id).collect::<Vec<_>>(),
                        "entries": registry.entries,
                        "requirements": crate::requirements::backend_requirement_list(),
                    }))?)
                }
                "get_active_backend" => Ok(serde_json::to_vec(
                    &serde_json::json!({ "backend": self.name() }),
                )?),
                "set_active_backend" => {
                    crate::config::registry::Registry::discover(path)?.check(&request.backend)?;
                    let old = std::fs::read_to_string(path).unwrap_or_default();
                    crate::config::UiConfig::save_backend_selection(path, &request.backend)?;
                    if let Err(error) = self.reload_with_model(path, model) {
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
                    let schema = if request.backend.starts_with("wasm:")
                        || request.backend.starts_with("web:")
                        || request.backend.starts_with("lua:")
                    {
                        crate::config::registry::Registry::discover(path)?
                            .plugin(&request.backend)?
                            .schema()
                    } else {
                        crate::config::schema::schema(&request.backend)
                            .ok_or_else(|| format!("unsupported UI backend: {}", request.backend))?
                    };
                    Ok(serde_json::to_vec(&schema)?)
                }
                "get_settings" => Ok(serde_json::to_vec(
                    &crate::config::UiConfig::backend_settings(path, &request.backend)?,
                )?),
                "apply_settings" => {
                    let patch = request
                        .payload
                        .ok_or("apply_settings requires a settings payload")?;
                    let old = std::fs::read_to_string(path).unwrap_or_default();
                    crate::config::UiConfig::apply_backend_settings(
                        path,
                        &request.backend,
                        &patch,
                    )?;
                    if let Err(error) = self.reload_with_model(path, model) {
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
                        crate::config::UiConfig::backend_settings(path, &request.backend)?;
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
            Self::Web { view, .. } => {
                let changed = view.dark != dark;
                view.dark = dark;
                changed
            }
            Self::Legacy { view, .. } => view.set_dark_mode(dark),
            Self::Win10 { view, .. } => view.set_dark_mode(dark),
            Self::Abc { .. } => false,
            Self::Eleven { view, .. } => view.set_dark_mode(dark),
            Self::Wasm { view, .. } => {
                let changed = view.dark != dark;
                view.dark = dark;
                changed
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, .. } => {
                let changed = view.dark != dark;
                view.dark = dark;
                changed
            }
        }
    }
    pub fn capture_target(&self, x: i32, y: i32) -> Option<Rect> {
        match self {
            Self::Web { .. } => None,
            Self::Legacy { view, .. } => view.capture_target(x, y),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } | Self::Wasm { .. } => None,
            #[cfg(feature = "lua-ui")]
            Self::Lua { .. } => None,
        }
    }
    pub fn presentation_id(&self) -> u64 {
        match self {
            Self::Web { .. } => 0,
            Self::Legacy { view, .. } => view.presentation_id(),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } | Self::Wasm { .. } => 0,
            #[cfg(feature = "lua-ui")]
            Self::Lua { .. } => 0,
        }
    }
    pub fn window_origin(&self) -> (f32, f32) {
        match self {
            Self::Web { presenter, .. } => presenter.origin(),
            Self::Legacy { view, .. } => view.host().window_origin(),
            Self::Win10 { view, .. } => view.window_origin(),
            Self::Abc { view, .. } => view.window_origin(),
            Self::Eleven { view, .. } => view.window_origin(),
            Self::Wasm { renderer, .. } => {
                let (x, y) = renderer.window_origin();
                (x as f32, y as f32)
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua { renderer, .. } => {
                let (x, y) = renderer.window_origin();
                (x as f32, y as f32)
            }
        }
    }
    pub fn capture_to_clipboard(&self, rect: Rect) -> windows::core::Result<()> {
        match self {
            Self::Web { .. } => Err(windows::core::Error::from_hresult(E_NOTIMPL)),
            Self::Legacy { renderer, .. } => renderer.borrow().capture_to_clipboard(rect),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } | Self::Wasm { .. } => {
                Err(windows::core::Error::from_hresult(E_NOTIMPL))
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua { .. } => Err(windows::core::Error::from_hresult(E_NOTIMPL)),
        }
    }
    /// Browser callbacks are drained only by the outer candidate event loop.
    pub fn drain_web_actions(&mut self) -> windows::core::Result<Vec<UiAction>> {
        match self {
            Self::Web { view, presenter } => presenter.drain(view).map_err(wasm_error),
            _ => Ok(Vec::new()),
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
    crate::render::validate_surfaces(
        &surfaces,
        renderer.capabilities(),
        renderer.surface_capabilities(),
    )
    .map_err(|message| windows::core::Error::new(E_FAIL, message))?;
    #[cfg(feature = "settings-ui")]
    let surfaces = crate::renderers::preview::project(surfaces)?;
    let visible: Vec<_> = surfaces.iter().map(|surface| surface.id).collect();
    renderer.retain_surfaces(&visible)?;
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
    }
    Ok(())
}

impl UiBackend for Backend {
    type Error = windows::core::Error;
    fn name(&self) -> &str {
        match self {
            Self::Web { view, .. } => &view.id,
            Self::Legacy { view, .. } => view.name(),
            Self::Win10 { view, .. } => view.name(),
            Self::Abc { view, .. } => view.name(),
            Self::Eleven { view, .. } => view.name(),
            Self::Wasm { view, .. } => view.name(),
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, .. } => view.name(),
        }
    }
    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        match self {
            Self::Web { view, presenter } => {
                view.model = model.clone();
                presenter.update(view).map_err(wasm_error)
            }
            Self::Wasm {
                view,
                renderer,
                scale,
            } => {
                let environment = super::environment::query(model.input_position)?;
                *scale = environment.scale;
                view.set_environment(environment);
                let mut resources = view.resources.clone();
                resources.extend(crate::backends::legacy::services::icon_resources(
                    &model.schema_icons,
                ));
                renderer.resources(resources);
                if let Err(error) = view.update(model) {
                    renderer.hide_all();
                    return Err(wasm_error(error));
                }
                let surfaces = view.render_surfaces();
                let result = renderer.sync(surfaces, false);
                if let Err(error) = &result {
                    if !transient_presentation_error(error) {
                        view.presentation_failed();
                    }
                    renderer.hide_all();
                }
                result
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua {
                view,
                renderer,
                scale,
            } => {
                let mut resources = view.resources.clone();
                resources.extend(crate::backends::legacy::services::icon_resources(
                    &model.schema_icons,
                ));
                renderer.resources(resources);
                if let Err(error) = view.update(model) {
                    renderer.hide_all();
                    return Err(wasm_error(error));
                }
                *scale = view.environment_scale();
                let surfaces = view.render_surfaces();
                let result = renderer.sync(surfaces, false);
                if let Err(error) = &result {
                    if !transient_presentation_error(error) {
                        view.presentation_failed();
                    }
                    renderer.hide_all();
                }
                result
            }
            Self::Eleven { view, renderer } => {
                view.update(model)?;
                // Scene construction can query renderer-backed environment
                // services; finish it before taking the exclusive render borrow.
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, false)
            }
            Self::Legacy { view, renderer } => {
                renderer.borrow_mut().configure_icon_resources(
                    crate::backends::legacy::services::icon_resources(&model.schema_icons),
                );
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
            Self::Web { view, presenter } => presenter.update(view).map_err(wasm_error),
            Self::Wasm { view, renderer, .. } => {
                let surfaces = view.render_surfaces();
                let result = renderer.sync(surfaces, true);
                if let Err(error) = &result {
                    if !transient_presentation_error(error) {
                        view.presentation_failed();
                    }
                    renderer.hide_all();
                }
                result
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, renderer, .. } => {
                let surfaces = view.render_surfaces();
                let result = renderer.sync(surfaces, true);
                if let Err(error) = &result {
                    if !transient_presentation_error(error) {
                        view.presentation_failed();
                    }
                    renderer.hide_all();
                }
                result
            }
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
            Self::Web { .. } => NavigationMap::default(),
            Self::Legacy { view, .. } => view.navigation_map(),
            Self::Win10 { view, .. } => view.navigation_map(),
            Self::Abc { view, .. } => view.navigation_map(),
            Self::Eleven { view, .. } => view.navigation_map(),
            Self::Wasm { view, .. } => view.navigation_map(),
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, .. } => view.navigation_map(),
        }
    }
    fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        self.handle_surface_pointer(SurfaceId::Main, event)
    }
    fn handle_surface_pointer(
        &mut self,
        surface: SurfaceId,
        event: PointerEvent,
    ) -> Option<UiAction> {
        match self {
            Self::Web { .. } => None,
            Self::Wasm {
                view,
                renderer,
                scale,
            } => {
                let origin = renderer.surface_origin(surface)?;
                let dpi = renderer.surface_scale(surface).unwrap_or(*scale);
                match view.pointer_surface(surface, event, origin, dpi) {
                    Ok(action) => action,
                    Err(error) => {
                        crate::startup::event(format_args!("WASM POINTER ERROR {error}"));
                        renderer.hide_all();
                        None
                    }
                }
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua {
                view,
                renderer,
                scale,
            } => {
                let origin = renderer.surface_origin(surface)?;
                let dpi = renderer.surface_scale(surface).unwrap_or(*scale);
                match view.pointer_surface(surface, event, origin, dpi) {
                    Ok(action) => action,
                    Err(error) => {
                        crate::startup::event(format_args!("LUA POINTER ERROR {error}"));
                        renderer.hide_all();
                        None
                    }
                }
            }
            Self::Legacy { view, .. } => view.handle_pointer(event),
            Self::Win10 { view, .. } => view.handle_pointer(event),
            Self::Abc { view, .. } => view.handle_pointer(event),
            Self::Eleven { view, .. } => view.handle_pointer(event),
        }
    }
    fn take_repaint_request(&mut self) -> bool {
        match self {
            Self::Web { .. } => false,
            Self::Legacy { view, .. } => view.take_repaint_request(),
            Self::Win10 { view, .. } => view.take_repaint_request(),
            Self::Abc { view, .. } => view.take_repaint_request(),
            Self::Eleven { view, .. } => view.take_repaint_request(),
            Self::Wasm { view, .. } => view.take_repaint_request(),
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, .. } => view.take_repaint_request(),
        }
    }
    fn render_scene(&self) -> Option<RenderScene> {
        match self {
            Self::Web { .. } => None,
            Self::Legacy { view, .. } => view.render_scene(),
            Self::Win10 { view, .. } => Some(view.render_scene()),
            Self::Eleven { view, .. } => UiBackend::render_scene(view),
            Self::Wasm { view, .. } => view.render_scene(),
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, .. } => view.render_scene(),
            Self::Abc { .. } => self.render_surfaces().into_iter().next().map(|s| s.scene),
        }
    }
    fn render_presentation(&self) -> Option<RenderPresentation> {
        match self {
            Self::Web { .. } => None,
            Self::Legacy { view, .. } => view.render_presentation(),
            Self::Win10 { view, .. } => view.render_presentation(),
            Self::Eleven { view, .. } => view.render_presentation(),
            Self::Wasm { view, .. } => view.render_presentation(),
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, .. } => view.render_presentation(),
            Self::Abc { .. } => self
                .render_surfaces()
                .into_iter()
                .next()
                .map(|s| s.presentation),
        }
    }
    fn render_surfaces(&self) -> Vec<RenderSurface> {
        match self {
            Self::Web { .. } => Vec::new(),
            Self::Legacy { view, .. } => view.render_surfaces(),
            Self::Win10 { view, .. } => view.render_surfaces(),
            Self::Abc { view, .. } => view.render_surfaces(),
            Self::Eleven { view, .. } => view.render_surfaces(),
            Self::Wasm { view, .. } => view.render_surfaces(),
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, .. } => view.render_surfaces(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_renderers_measure_the_same_point_units_and_layout()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::render::*;
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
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
        let thread = unsafe { GetCurrentThreadId() };
        let first =
            PluginRenderer::create(&serde_json::json!({"renderer":"hwnd_direct2d"}), thread)?;
        let second = PluginRenderer::create(
            &serde_json::json!({"renderer":"direct_composition"}),
            thread,
        )?;
        let request = TextLayoutRequest {
            text: "ABC hello".into(),
            font: FontSpec {
                family: "Arial".into(),
                point_size: 12.0,
                weight: 700,
                italic: true,
                faces: vec![FontFaceSpec {
                    family: "Arial".into(),
                    first: 65,
                    last: 90,
                    weight: Some(400),
                    italic: false,
                    oblique: false,
                    stretch: None,
                }],
                ..Default::default()
            },
            line_spacing: Some(TextLineSpacing {
                height: 30.0,
                baseline: 20.0,
            }),
            ..Default::default()
        };
        let a = first.services().measure_layout(&request)?;
        let b = second.services().measure_layout(&request)?;
        assert!((a.width - b.width).abs() < 1.0, "{a:?} {b:?}");
        assert!((a.height - b.height).abs() < 1.0, "{a:?} {b:?}");
        assert!((a.baseline - b.baseline).abs() < 1.0, "{a:?} {b:?}");
        Ok(())
    }

    #[cfg(feature = "lua-ui")]
    #[test]
    fn transient_presentation_failure_retries_selected_plugin_without_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _com = Com;
        let plugin = crate::config::registry::Plugin {
            manifest: toml::from_str(include_str!(
                "../../../../examples/lua-backends/abc.lua/backend.toml"
            ))?,
            module: std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
                .join("examples/lua-backends/abc.lua/backend.lua"),
        };
        let settings = plugin.settings(&serde_json::json!({}))?;
        let backend = Backend::create(BackendConfig::Lua { plugin, settings })?;
        if let Backend::Lua { renderer, .. } = &backend {
            renderer.suppress_show();
        }
        let mut controller = crate::UiController::new(backend);
        let mut model = UiModel {
            revision: 1,
            input_position: Some(Rect {
                x: 100.0,
                y: 100.0,
                width: 1.0,
                height: 20.0,
            }),
            ..Default::default()
        };
        model.context.preedit.value = "ni".into();
        model
            .context
            .candidates
            .push(crate::protocol::model::Candidate {
                text: "你".into(),
                ..Default::default()
            });
        controller.stage_model(model.clone());
        controller.flush()?;
        use windows::Win32::Graphics::Dxgi::{
            DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
        };
        for code in [
            E_ACCESSDENIED,
            D2DERR_RECREATE_TARGET,
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_DEVICE_RESET,
            DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
        ] {
            for repaint in [false, true] {
                if let Backend::Lua {
                    renderer: PluginRenderer::Hwnd(renderer),
                    ..
                } = controller.backend_mut()
                {
                    renderer.borrow_mut().fail_next_present(code);
                } else {
                    unreachable!();
                }
                if repaint {
                    controller.request_repaint();
                } else {
                    controller.mark_dirty();
                }
                assert_eq!(controller.flush().unwrap_err().code(), code);
                assert!(controller.needs_refresh());
                if let Backend::Lua { view, .. } = controller.backend_mut() {
                    assert!(!view.take_recovery_request(), "{code:?}");
                }
                controller.flush()?;
                assert!(!controller.needs_refresh());
                assert_eq!(controller.backend().name(), "lua:abc.lua");
                assert_eq!(controller.backend().render_surfaces().len(), 2);
                assert_eq!(controller.model().revision, model.revision);
            }
        }
        // Non-transient presentation errors still request the existing fallback.
        if let Backend::Lua {
            renderer: PluginRenderer::Hwnd(renderer),
            ..
        } = controller.backend_mut()
        {
            renderer.borrow_mut().fail_next_present(E_INVALIDARG);
        }
        controller.mark_dirty();
        assert!(controller.flush().is_err());
        if let Backend::Lua { view, .. } = controller.backend_mut() {
            assert!(view.take_recovery_request());
            assert!(!view.take_recovery_request());
        }
        Ok(())
    }

    #[cfg(feature = "lua-ui")]
    #[test]
    fn runtime_fault_is_replaced_by_legacy_without_changing_saved_selection()
    -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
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
        let fixture = crate::config::registry::Fixture::new();
        let path = fixture.package(
            "fault",
            include_str!("../../../../examples/lua-backends/abc.lua/backend.toml"),
            b"",
        );
        std::fs::write(
            path.join("backend.lua"),
            r#"
            function render(model)
                if model.revision > 0 then error("runtime fixture") end
                return {surfaces={}}
            end
            function pointer() return {} end
        "#,
        )?;
        let plugin = crate::config::registry::Registry::discover(&fixture.config())?
            .plugin("lua:abc.lua")?;
        let settings = plugin.settings(&serde_json::json!({}))?;
        let saved = "backend = \"lua:abc.lua\"\n";
        std::fs::write(fixture.config(), saved)?;
        let mut backend = Backend::create(BackendConfig::Lua { plugin, settings })?;
        let model = UiModel {
            revision: 1,
            ..Default::default()
        };
        assert!(backend.update(&model).is_err());
        assert!(backend.recover_runtime(&fixture.config(), &model)?);
        assert_eq!(backend.name(), "legacy");
        assert_eq!(std::fs::read_to_string(fixture.config())?, saved);
        assert!(!backend.recover_runtime(&fixture.config(), &model)?);
        Ok(())
    }

    #[cfg(feature = "lua-ui")]
    #[test]
    fn lua_multi_surfaces_use_both_native_renderers_and_route_window_input()
    -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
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
        let mut message = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        }
        while crate::renderers::input::take_with_surface().is_some() {}
        for name in ["hwnd_direct2d", "direct_composition"] {
            let plugin = crate::config::registry::Plugin {
                manifest: toml::from_str(include_str!(
                    "../../../../examples/lua-backends/abc.lua/backend.toml"
                ))?,
                module: std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
                    .join("examples/lua-backends/abc.lua/backend.lua"),
            };
            let settings = plugin.settings(&serde_json::json!({"renderer": name}))?;
            let mut backend = Backend::create(BackendConfig::Lua { plugin, settings })?;
            if let Backend::Lua { renderer, .. } = &mut backend {
                match renderer {
                    LuaRenderer::Hwnd(renderer) => renderer.borrow_mut().set_suppress_show(true),
                    LuaRenderer::Composition(renderer) => {
                        renderer.borrow_mut().set_suppress_show(true)
                    }
                }
            }
            let mut model = UiModel {
                revision: 1,
                input_position: Some(Rect {
                    x: 100.0,
                    y: 100.0,
                    width: 1.0,
                    height: 20.0,
                }),
                ..Default::default()
            };
            model.context.preedit.value = "ni".into();
            model
                .context
                .candidates
                .push(crate::protocol::model::Candidate {
                    text: "你".into(),
                    comment: "ni".into(),
                    ..Default::default()
                });
            backend.update(&model)?;
            let surfaces = backend.render_surfaces();
            assert_eq!(surfaces.len(), 2, "{name}");
            let candidate = surfaces
                .iter()
                .find(|surface| surface.id == SurfaceId::Custom(2))
                .unwrap();
            let input = surfaces
                .iter()
                .find(|surface| surface.id == SurfaceId::Custom(1))
                .unwrap();
            let (hwnd, input_hwnd, scale) = match &backend {
                Backend::Lua {
                    renderer, scale, ..
                } => {
                    let (hwnd, input_hwnd) = match renderer {
                        LuaRenderer::Hwnd(renderer) => (
                            renderer.borrow().surface_hwnd(candidate.id),
                            renderer.borrow().surface_hwnd(input.id),
                        ),
                        LuaRenderer::Composition(renderer) => (
                            renderer.borrow().surface_hwnd(candidate.id),
                            renderer.borrow().surface_hwnd(input.id),
                        ),
                    };
                    assert_eq!(
                        renderer.surface_origin(candidate.id),
                        candidate.presentation.explicit_origin
                    );
                    assert_eq!(
                        renderer.surface_origin(input.id),
                        input.presentation.explicit_origin
                    );
                    (hwnd.unwrap(), input_hwnd.unwrap(), *scale)
                }
                _ => unreachable!(),
            };
            assert_eq!(
                candidate.presentation.explicit_origin.unwrap().0,
                input.presentation.explicit_origin.unwrap().0
                    + (input.scene.size.width * scale).ceil() as i32
                    + (8.0 * scale).ceil() as i32
            );
            let bounds = candidate
                .scene
                .hit_regions
                .iter()
                .find(|hit| hit.id == "candidate:0")
                .unwrap()
                .rect;
            let x = ((bounds.x + 1.0) * scale).ceil() as i32;
            let y = ((bounds.y + 1.0) * scale).ceil() as i32;
            let lp = LPARAM(((y as u32) << 16 | (x as u32 & 0xffff)) as isize);
            unsafe {
                SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(lp));
            }
            let event = crate::renderers::input::take_with_surface().unwrap();
            assert_eq!(event.surface, SurfaceId::Custom(2));
            assert_eq!(
                backend.handle_surface_pointer(event.surface, event.event),
                None
            );
            backend.repaint()?;
            unsafe {
                SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(lp));
            }
            let event = crate::renderers::input::take_with_surface().unwrap();
            assert_eq!(event.surface, SurfaceId::Custom(2));
            assert_eq!(
                backend.handle_surface_pointer(event.surface, event.event),
                Some(UiAction::SelectCandidate(0))
            );
            while crate::renderers::input::take_with_surface().is_some() {}
            model.revision += 1;
            model.context = Default::default();
            model.context.auxiliary.value = "英文".into();
            model.context.auxiliary_kind = Some(crate::protocol::model::AuxiliaryKind::AsciiMode);
            model.status.ascii_mode = true;
            backend.update(&model)?;
            assert_eq!(backend.render_surfaces()[0].id, SurfaceId::Custom(3));
            assert!(
                !unsafe { IsWindow(Some(hwnd)) }.as_bool(),
                "{name}: stale candidate window"
            );
            assert!(
                !unsafe { IsWindow(Some(input_hwnd)) }.as_bool(),
                "{name}: stale input window"
            );
            model.revision += 1;
            model.context = Default::default();
            backend.update(&model)?;
            assert!(backend.render_surfaces().is_empty());
            if let Backend::Lua { renderer, .. } = &backend {
                assert!(renderer.surface_origin(SurfaceId::Custom(3)).is_none());
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires compiled Rust examples; run scripts/test-wasm.ps1"]
    fn wasm_plugins_switch_render_click_reload_and_reject_faulty_modules()
    -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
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
        let fixture = crate::config::registry::Fixture::new();
        let source = std::path::PathBuf::from(
            std::env::var_os("RIME_TEST_WASM_DIR").ok_or("RIME_TEST_WASM_DIR")?,
        );
        for name in ["horizontal", "vertical"] {
            let package = source.join(format!("example.{name}"));
            fixture.package(
                name,
                &std::fs::read_to_string(package.join("backend.toml"))?,
                &std::fs::read(package.join("ui.wasm"))?,
            );
        }
        fixture.package(
            "thirdparty",
            &include_str!("../../../../examples/wasm-backends/horizontal/backend.toml")
                .replace("example.horizontal", "thirdparty.custom"),
            &std::fs::read(source.join("example.horizontal/ui.wasm"))?,
        );
        let config = fixture.config();
        std::fs::write(&config, "backend='win10'")?;
        let mut backend = Backend::load(&config)?;
        let mut model = UiModel {
            revision: 7,
            input_position: Some(Rect {
                x: 10.0,
                y: 10.0,
                width: 1.0,
                height: 20.0,
            }),
            ..Default::default()
        };
        model.context.preedit = crate::protocol::model::Text::new("ni");
        model.context.candidates = ["你好", "你", "拟"]
            .into_iter()
            .map(|text| crate::protocol::model::Candidate {
                text: text.into(),
                comment: "test".into(),
                ..Default::default()
            })
            .collect();
        model.context.total_pages = 2;
        let control = |backend: &mut Backend, action: &str, id: &str, payload| {
            backend.control_with_model(
                UiControlRequest {
                    request_id: 1,
                    action: action.into(),
                    backend: id.into(),
                    payload,
                },
                &config,
                Some(&model),
            )
        };
        for (id, renderer_name) in [
            ("wasm:thirdparty.custom", "hwnd_direct2d"),
            ("wasm:example.horizontal", "hwnd_direct2d"),
            ("wasm:example.vertical", "hwnd_direct2d"),
            ("wasm:example.horizontal", "direct_composition"),
            ("wasm:example.vertical", "direct_composition"),
            ("wasm:example.horizontal", "direct_composition"),
        ] {
            let response = control(&mut backend, "set_active_backend", id, None);
            assert!(response.success, "{:?}", response.error);
            assert_eq!(backend.name(), id);
            let response = control(
                &mut backend,
                "apply_settings",
                id,
                Some(serde_json::json!({"renderer":renderer_name})),
            );
            assert!(response.success, "{:?}", response.error);
            let Backend::Wasm { renderer, .. } = &backend else {
                panic!("expected WASM");
            };
            renderer.suppress_show();
            backend.update(&model)?;
            backend.repaint()?;
            let scene = backend.render_scene().unwrap();
            fn has_text(nodes: &[crate::render::SceneNode]) -> bool {
                nodes.iter().any(|node| match node {
                    crate::render::SceneNode::Text { text, .. } => text.contains("你好"),
                    crate::render::SceneNode::Clip { children, .. } => has_text(children),
                    _ => false,
                })
            }
            assert!(has_text(&scene.nodes));
            assert!(scene.hit_regions.len() >= 4);
            if id == "wasm:example.vertical" {
                let compact_width = scene.size.width;
                assert!(compact_width < 480.0);
                assert!(
                    scene
                        .hit_regions
                        .iter()
                        .all(|hit| hit.rect.width == compact_width)
                );
                let mut longer = model.clone();
                longer.context.candidates[0].comment = "很长的候选注释".repeat(30);
                backend.update(&longer)?;
                let expanded_width = backend.render_scene().unwrap().size.width;
                assert!(expanded_width > compact_width);
                assert!(expanded_width <= 480.0);
                backend.update(&model)?;
                assert_eq!(backend.render_scene().unwrap().size.width, compact_width);
            }
            let Backend::Wasm {
                renderer, scale, ..
            } = &backend
            else {
                unreachable!()
            };
            let origin = renderer.window_origin();
            let scale = *scale;
            let click = |rect: Rect| {
                (
                    origin.0 + ((rect.x + rect.width / 2.0) * scale) as i32,
                    origin.1 + ((rect.y + rect.height / 2.0) * scale) as i32,
                )
            };
            let (x, y) = click(scene.hit_regions[0].rect);
            let _ = backend.take_repaint_request();
            for _ in 0..10 {
                assert_eq!(backend.handle_pointer(PointerEvent::Move { x, y }), None);
                assert!(
                    !backend.take_repaint_request(),
                    "unchanged move requested paint: {id}"
                );
            }
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftPress { x, y }),
                None
            );
            assert!(backend.take_repaint_request());
            backend.handle_pointer(PointerEvent::LeftPress { x, y });
            assert!(!backend.take_repaint_request());
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
                Some(UiAction::SelectCandidate(0))
            );
            assert!(backend.take_repaint_request());
            backend.handle_pointer(PointerEvent::LeftPress { x, y });
            backend.handle_pointer(PointerEvent::Leave);
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
                None
            );
            backend.handle_pointer(PointerEvent::LeftPress { x, y });
            backend.handle_pointer(PointerEvent::Move { x: -1000, y: -1000 });
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
                None
            );
            backend.handle_pointer(PointerEvent::LeftPress { x, y });
            let mut newer = model.clone();
            newer.revision += 1;
            backend.update(&newer)?;
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
                None
            );
            let mut last_page = newer;
            last_page.context.page = 1;
            backend.update(&last_page)?;
            let _ = backend.take_repaint_request();
            assert_eq!(
                backend.handle_pointer(PointerEvent::Wheel { x, y, delta: -120 }),
                None
            );
            assert!(!backend.take_repaint_request());
            backend.update(&model)?;
            let (x, y) = click(scene.hit_regions.last().unwrap().rect);
            backend.handle_pointer(PointerEvent::LeftPress { x, y });
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
                Some(UiAction::ScrollCandidates { down: true })
            );
            let response = control(
                &mut backend,
                "apply_settings",
                id,
                Some(serde_json::json!({"font_point": 18})),
            );
            assert!(response.success, "{:?}", response.error);
            let old = std::fs::read_to_string(&config)?;
            assert!(
                !control(
                    &mut backend,
                    "apply_settings",
                    id,
                    Some(serde_json::json!({"unknown": 1}))
                )
                .success
            );
            assert_eq!(std::fs::read_to_string(&config)?, old);
        }
        let manifest = include_str!("../../../../examples/wasm-backends/horizontal/backend.toml")
            .replace("example.horizontal", "broken");
        let directory = fixture.package("broken", &manifest, b"invalid module");
        for bytes in [
            b"invalid module".to_vec(),
            wat::parse_str(
                r#"(module
            (memory (export "memory") 1)
            (func (export "ui_abi_version") (result i32) i32.const 1)
            (func (export "ui_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "ui_dealloc") (param i32 i32))
            (func (export "ui_call") (param i32 i32) (result i64) (loop $l br $l) i64.const 0)
        )"#,
            )?,
        ] {
            std::fs::write(directory.join("ui.wasm"), bytes)?;
            let old = std::fs::read_to_string(&config)?;
            let response = control(&mut backend, "set_active_backend", "wasm:broken", None);
            assert!(!response.success);
            assert_eq!(backend.name(), "wasm:example.horizontal");
            assert_eq!(std::fs::read_to_string(&config)?, old);
            backend.update(&model)?;
        }
        assert!(control(&mut backend, "set_active_backend", "win10", None).success);
        backend.update(&UiModel::default())?;
        Ok(())
    }

    #[test]
    fn reload_switches_native_backends_and_retains_previous_on_config_or_resource_failure()
    -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                crate::renderers::shutdown_xaml_thread();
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
        assert_eq!(surfaces[0].id, SurfaceId::Custom(1));
        if crate::requirements::check("eleven").is_ok() {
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
