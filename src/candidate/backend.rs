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

fn wasm_error(error: Box<dyn std::error::Error>) -> windows::core::Error {
    windows::core::Error::new(
        windows::core::HRESULT(0x80004005u32 as i32),
        error.to_string(),
    )
}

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
    Wasm {
        view: crate::ui::wasm::WasmBackend,
        renderer: Rc<RefCell<HwndDirect2DRenderer>>,
        scale: f32,
    },
    #[cfg(feature = "lua-ui")]
    Lua {
        view: crate::ui::lua::LuaBackend,
        renderer: LuaRenderer,
        scale: f32,
    },
}

#[cfg(feature = "lua-ui")]
pub(super) enum LuaRenderer {
    Hwnd(Rc<RefCell<HwndDirect2DRenderer>>),
    Composition(Rc<RefCell<DirectCompositionRenderer>>),
}

#[cfg(feature = "lua-ui")]
impl LuaRenderer {
    fn environment(
        &self,
        input_position: crate::protocol::model::Rect,
    ) -> Result<(f32, f32, f32), windows::core::Error> {
        match self {
            Self::Hwnd(renderer) => {
                let (dpi, work) = renderer.borrow().environment(input_position)?;
                Ok((
                    dpi,
                    (work.right - work.left) as f32,
                    (work.bottom - work.top) as f32,
                ))
            }
            Self::Composition(renderer) => {
                let work = renderer.borrow().work_area();
                let scale = renderer.borrow().scale();
                Ok((scale, work.width, work.height))
            }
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
        surfaces: Vec<RenderSurface>,
        repaint: bool,
    ) -> Result<(), windows::core::Error> {
        match self {
            Self::Hwnd(renderer) => sync_surfaces(&mut *renderer.borrow_mut(), surfaces, repaint),
            Self::Composition(renderer) => {
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, repaint)
            }
        }
    }

    fn hide_all(&self) {
        for id in SurfaceId::ALL {
            match self {
                Self::Hwnd(renderer) => renderer.borrow_mut().hide_surface(id),
                Self::Composition(renderer) => {
                    let _ = renderer.borrow_mut().hide(id);
                }
            }
        }
    }
}

impl Backend {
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

    fn create(config: BackendConfig) -> Result<Self, Box<dyn std::error::Error>> {
        if !matches!(config.name(), "wasm" | "lua") {
            crate::ui::requirements::check(config.name())?;
        }
        let thread = unsafe { GetCurrentThreadId() };
        match config {
            BackendConfig::Wasm { plugin, settings } => {
                let renderer = Rc::new(RefCell::new(HwndDirect2DRenderer::new(
                    "Microsoft YaHei UI",
                    14.0,
                    thread,
                    WM_THEME,
                    WM_REPAINT,
                )?));
                let weak = Rc::downgrade(&renderer);
                let measure = Rc::new(move |request: &crate::ui::render::TextMeasure| {
                    let renderer = weak.upgrade().ok_or("WASM renderer unavailable")?;
                    let renderer = renderer.try_borrow().map_err(|_| "WASM renderer is busy")?;
                    renderer.measure_text(request).map_err(|e| e.to_string())
                });
                let mut view = crate::ui::wasm::WasmBackend::new(plugin, settings, measure)?;
                view.dark = crate::ui::theme::apps_use_dark_mode();
                Ok(Self::Wasm {
                    view,
                    renderer,
                    scale: 1.0,
                })
            }
            #[cfg(feature = "lua-ui")]
            BackendConfig::Lua { plugin, settings } => {
                let renderer = if settings.get("renderer").and_then(serde_json::Value::as_str)
                    == Some("direct_composition")
                {
                    LuaRenderer::Composition(Rc::new(RefCell::new(
                        DirectCompositionRenderer::new()?
                    )))
                } else {
                    LuaRenderer::Hwnd(Rc::new(RefCell::new(HwndDirect2DRenderer::new(
                        "Microsoft YaHei UI",
                        14.0,
                        thread,
                        WM_THEME,
                        WM_REPAINT,
                    )?)))
                };
                let measure: crate::ui::lua::MeasureFn = match &renderer {
                    LuaRenderer::Hwnd(renderer) => {
                        let renderer = Rc::downgrade(renderer);
                        Rc::new(move |request: &crate::ui::render::TextMeasure| {
                            let renderer = renderer.upgrade().ok_or("Lua renderer unavailable")?;
                            let renderer =
                                renderer.try_borrow().map_err(|_| "Lua renderer is busy")?;
                            UiRenderer::measure_text(&*renderer, request).map_err(|e| e.to_string())
                        })
                    }
                    LuaRenderer::Composition(renderer) => {
                        let renderer = Rc::downgrade(renderer);
                        Rc::new(move |request: &crate::ui::render::TextMeasure| {
                            let renderer = renderer.upgrade().ok_or("Lua renderer unavailable")?;
                            let renderer =
                                renderer.try_borrow().map_err(|_| "Lua renderer is busy")?;
                            UiRenderer::measure_text(&*renderer, request).map_err(|e| e.to_string())
                        })
                    }
                };
                let mut view = crate::ui::lua::LuaBackend::new(plugin, settings, measure)?;
                view.dark = crate::ui::theme::apps_use_dark_mode();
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
        if !matches!(config.name(), "wasm" | "lua") {
            crate::ui::requirements::check(config.name())?;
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
                    let registry = crate::ui::registry::Registry::discover(path)?;
                    Ok(serde_json::to_vec(&serde_json::json!({
                        "backends": registry.entries.iter().map(|entry| &entry.id).collect::<Vec<_>>(),
                        "entries": registry.entries,
                        "requirements": crate::ui::requirements::backend_requirement_list(),
                    }))?)
                }
                "get_active_backend" => Ok(serde_json::to_vec(
                    &serde_json::json!({ "backend": self.name() }),
                )?),
                "set_active_backend" => {
                    crate::ui::registry::Registry::discover(path)?.check(&request.backend)?;
                    let old = std::fs::read_to_string(path).unwrap_or_default();
                    crate::ui::config::UiConfig::save_backend_selection(path, &request.backend)?;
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
                        || request.backend.starts_with("lua:")
                    {
                        crate::ui::registry::Registry::discover(path)?
                            .plugin(&request.backend)?
                            .schema()
                    } else {
                        crate::ui::settings::schema(&request.backend)
                            .ok_or_else(|| format!("unsupported UI backend: {}", request.backend))?
                    };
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
            Self::Legacy { view, .. } => view.capture_target(x, y),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } | Self::Wasm { .. } => None,
            #[cfg(feature = "lua-ui")]
            Self::Lua { .. } => None,
        }
    }
    pub fn presentation_id(&self) -> u64 {
        match self {
            Self::Legacy { view, .. } => view.presentation_id(),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } | Self::Wasm { .. } => 0,
            #[cfg(feature = "lua-ui")]
            Self::Lua { .. } => 0,
        }
    }
    pub fn window_origin(&self) -> (f32, f32) {
        match self {
            Self::Legacy { view, .. } => view.host().window_origin(),
            Self::Win10 { view, .. } => view.window_origin(),
            Self::Abc { view, .. } => view.window_origin(),
            Self::Eleven { view, .. } => view.window_origin(),
            Self::Wasm { renderer, .. } => {
                let (x, y) = renderer.borrow().window_origin();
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
            Self::Legacy { renderer, .. } => renderer.borrow().capture_to_clipboard(rect),
            Self::Win10 { .. } | Self::Abc { .. } | Self::Eleven { .. } | Self::Wasm { .. } => {
                Err(windows::core::Error::from_hresult(E_NOTIMPL))
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua { .. } => Err(windows::core::Error::from_hresult(E_NOTIMPL)),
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
    fn name(&self) -> &str {
        match self {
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
            Self::Wasm {
                view,
                renderer,
                scale,
            } => {
                let (dpi_scale, work) = renderer
                    .borrow()
                    .environment(model.input_position.unwrap_or_default())?;
                *scale = dpi_scale;
                view.environment(
                    (work.right - work.left) as f32 / dpi_scale,
                    (work.bottom - work.top) as f32 / dpi_scale,
                    view.dark,
                );
                if let Err(error) = view.update(model) {
                    for id in SurfaceId::ALL {
                        renderer.borrow_mut().hide_surface(id);
                    }
                    return Err(wasm_error(error));
                }
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, false)
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua {
                view,
                renderer,
                scale,
            } => {
                let (dpi_scale, work_width, work_height) =
                    renderer.environment(model.input_position.unwrap_or_default())?;
                *scale = dpi_scale;
                view.environment(work_width / dpi_scale, work_height / dpi_scale, view.dark);
                if let Err(error) = view.update(model) {
                    renderer.hide_all();
                    return Err(wasm_error(error));
                }
                let surfaces = view.render_surfaces();
                renderer.sync(surfaces, false)
            }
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
            Self::Wasm { view, renderer, .. } => {
                let surfaces = view.render_surfaces();
                sync_surfaces(&mut *renderer.borrow_mut(), surfaces, true)
            }
            #[cfg(feature = "lua-ui")]
            Self::Lua { view, renderer, .. } => {
                let surfaces = view.render_surfaces();
                renderer.sync(surfaces, true)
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
        match self {
            Self::Wasm {
                view,
                renderer,
                scale,
            } => {
                let origin = renderer.borrow().window_origin();
                match view.pointer(event, origin, *scale) {
                    Ok(action) => action,
                    Err(error) => {
                        crate::startup::event(format_args!("WASM POINTER ERROR {error}"));
                        for id in SurfaceId::ALL {
                            renderer.borrow_mut().hide_surface(id);
                        }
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
                let origin = renderer.window_origin();
                match view.pointer(event, origin, *scale) {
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
        let fixture = crate::ui::registry::Fixture::new();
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
            &include_str!("../../examples/wasm-backends/horizontal/backend.toml")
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
        for id in [
            "wasm:thirdparty.custom",
            "wasm:example.horizontal",
            "wasm:example.vertical",
            "wasm:example.horizontal",
        ] {
            let response = control(&mut backend, "set_active_backend", id, None);
            assert!(response.success, "{:?}", response.error);
            assert_eq!(backend.name(), id);
            let Backend::Wasm { renderer, .. } = &backend else {
                panic!("expected WASM");
            };
            renderer.borrow_mut().set_suppress_show(true);
            backend.update(&model)?;
            backend.repaint()?;
            let scene = backend.render_scene().unwrap();
            assert!(scene.nodes.iter().any(|n| matches!(n, crate::ui::render::SceneNode::Text { text, .. } if text.contains("你好"))));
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
            let origin = renderer.borrow().window_origin();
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
        let manifest = include_str!("../../examples/wasm-backends/horizontal/backend.toml")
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
