//! Concrete Windows backend selection belongs to the UI process.
use super::*;
use crate::protocol::model::{Rect, UiModel};
use crate::protocol::view::NavigationMap;
use crate::ui::backends::win10::Win10Backend;
use crate::ui::config::{BackendConfig, UiConfig};
use std::path::Path;

pub(super) enum Backend {
    Legacy(LegacyBackend<WindowsCompositionHost>),
    Win10(Win10Backend),
}

impl Backend {
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        Self::create(UiConfig::load_backend(path, false)?)
    }

    fn create(config: BackendConfig) -> Result<Self, Box<dyn std::error::Error>> {
        let thread = unsafe { GetCurrentThreadId() };
        match config {
            BackendConfig::Legacy(config) => {
                let mut view = LegacyBackend::new(WindowsCompositionHost::new()?);
                view.set_config(config)?;
                view.host().watch_settings(thread, WM_THEME)?;
                view.set_dark_mode(crate::ui::backends::legacy::apps_use_dark_mode());
                Ok(Self::Legacy(view))
            }
            BackendConfig::Win10(settings) => Ok(Self::Win10(Win10Backend::new(
                settings, thread, WM_THEME, WM_REPAINT,
            )?)),
        }
    }

    pub fn reload_config(&mut self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let config = UiConfig::load_backend(path, true)?;
        match (&mut *self, config) {
            (Self::Legacy(view), BackendConfig::Legacy(config)) => view.set_config(config)?,
            (Self::Win10(view), BackendConfig::Win10(settings)) => view.configure(settings)?,
            (_, config) => {
                let replacement = Self::create(config)?;
                *self = replacement;
            }
        }
        Ok(())
    }

    pub fn set_dark_mode(&mut self, dark: bool) -> bool {
        match self {
            Self::Legacy(view) => view.set_dark_mode(dark),
            Self::Win10(view) => view.set_dark_mode(dark),
        }
    }
    pub fn capture_target(&self, x: i32, y: i32) -> Option<Rect> {
        match self {
            Self::Legacy(view) => view.capture_target(x, y),
            Self::Win10(_) => None,
        }
    }
    pub fn presentation_id(&self) -> u64 {
        match self {
            Self::Legacy(view) => view.presentation_id(),
            Self::Win10(_) => 0,
        }
    }
    pub fn window_origin(&self) -> (f32, f32) {
        match self {
            Self::Legacy(view) => view.host().window_origin(),
            Self::Win10(_) => (0.0, 0.0),
        }
    }
    pub fn capture_to_clipboard(&self, rect: Rect) -> windows::core::Result<()> {
        match self {
            Self::Legacy(view) => view.host().capture_to_clipboard(rect),
            Self::Win10(_) => Err(windows::core::Error::from_hresult(E_NOTIMPL)),
        }
    }
}

impl UiBackend for Backend {
    type Error = windows::core::Error;
    fn name(&self) -> &'static str {
        match self {
            Self::Legacy(view) => view.name(),
            Self::Win10(view) => view.name(),
        }
    }
    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        match self {
            Self::Legacy(view) => view.update(model),
            Self::Win10(view) => view.update(model),
        }
    }
    fn navigation_map(&self) -> NavigationMap {
        match self {
            Self::Legacy(view) => view.navigation_map(),
            Self::Win10(view) => view.navigation_map(),
        }
    }
    fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        match self {
            Self::Legacy(view) => view.handle_pointer(event),
            Self::Win10(view) => view.handle_pointer(event),
        }
    }
    fn take_repaint_request(&mut self) -> bool {
        match self {
            Self::Legacy(view) => view.take_repaint_request(),
            Self::Win10(view) => view.take_repaint_request(),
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
