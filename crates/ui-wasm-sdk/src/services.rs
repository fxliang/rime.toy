//! Bounded portable service calls. No WASI, handles, files or network.
use crate::graphics::*;
use serde::{Serialize, de::DeserializeOwned};

#[derive(Serialize, serde::Deserialize)]
#[serde(tag = "service", content = "request", rename_all = "snake_case")]
pub enum ServiceRequest {
    Capabilities,
    SurfaceCapabilities,
    MeasureLayout(TextLayoutRequest),
    Environment(Option<Rect>),
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "rime_ui_v2")]
unsafe extern "C" {
    fn service(input: u32, len: u32, output: u32, capacity: u32) -> i32;
}

fn call<T: DeserializeOwned>(request: ServiceRequest) -> Result<T, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let input = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        let mut output = vec![0u8; 65536];
        let len = unsafe {
            service(
                input.as_ptr() as u32,
                input.len() as u32,
                output.as_mut_ptr() as u32,
                output.len() as u32,
            )
        };
        if len < 0 || len as usize > output.len() {
            return Err("UI service rejected request".into());
        }
        serde_json::from_slice::<Result<T, String>>(&output[..len as usize])
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = request;
        Err("UI services require a WASM host".into())
    }
}

pub fn capabilities() -> Result<RendererCapabilities, String> {
    call(ServiceRequest::Capabilities)
}
pub fn surface_capabilities() -> Result<SurfaceCapabilities, String> {
    call(ServiceRequest::SurfaceCapabilities)
}
pub fn measure_layout(request: TextLayoutRequest) -> Result<TextMetrics, String> {
    call(ServiceRequest::MeasureLayout(request))
}
pub fn environment(reference: Option<Rect>) -> Result<WindowEnvironment, String> {
    call(ServiceRequest::Environment(reference))
}
