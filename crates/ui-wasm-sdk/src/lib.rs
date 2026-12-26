//! Portable candidate backend ABI v1. No Windows, engine or WASI dependency.
use serde::{Deserialize, Serialize};

pub const ABI_VERSION: u32 = 1;
pub const MAX_MESSAGE: usize = 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub label: String,
    pub text: String,
    pub comment: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub revision: u64,
    pub preedit: String,
    pub auxiliary: String,
    pub candidates: Vec<Candidate>,
    pub highlighted: u32,
    pub page: u32,
    pub total_pages: u32,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub font_face: String,
    pub font_point: f32,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Metrics {
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Measure {
    pub text: String,
    pub style: TextStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PointerKind {
    Press,
    Release,
    Move,
    Leave,
    Cancel,
    Click,
    Wheel(i16),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub model: Model,
    pub settings: serde_json::Value,
    pub max_width: f32,
    pub max_height: f32,
    pub dark: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Select(u32),
    Page(bool),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Rect {
        rect: Rect,
        color: u32,
        radius: f32,
    },
    Text {
        rect: Rect,
        text: String,
        style: TextStyle,
        color: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub rect: Rect,
    pub action: Action,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub background: u32,
    pub nodes: Vec<Node>,
    pub hits: Vec<Hit>,
}

/// Uses the model most recently supplied by ui_call.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PointerRequest {
    pub revision: u64,
    pub kind: PointerKind,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PointerResponse {
    /// None retains the current scene; actions do not implicitly request paint.
    pub frame: Option<Frame>,
    pub action: Option<Action>,
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "rime_ui_v1")]
unsafe extern "C" {
    fn measure_text(input: u32, len: u32, output: u32) -> i32;
}

pub fn measure(text: &str, style: &TextStyle) -> Result<Metrics, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let input = serde_json::to_vec(&Measure {
            text: text.into(),
            style: style.clone(),
        })
        .map_err(|e| e.to_string())?;
        let mut output = [0f32; 3];
        let status = unsafe {
            measure_text(
                input.as_ptr() as u32,
                input.len() as u32,
                output.as_mut_ptr() as u32,
            )
        };
        if status != 0 {
            return Err("native text measurement rejected".into());
        }
        Ok(Metrics {
            width: output[0],
            height: output[1],
            baseline: output[2],
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (text, style);
        Err("text measurement requires the WASM UI host".into())
    }
}

/// The allocation and message ownership rules are shared by every guest.
/// Host copies the reply, then frees it using exactly the returned length.
#[macro_export]
macro_rules! export_backend {
    ($handler:path, $pointer:path) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn ui_pointer(ptr: u32, len: u32) -> u64 {
            let reply: Result<$crate::PointerResponse, String> = (|| {
                if len as usize > $crate::MAX_MESSAGE {
                    return Err("message too large".into());
                }
                let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
                let request = $crate::__serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                $pointer(request)
            })();
            let bytes = $crate::__serde_json::to_vec(&reply).unwrap();
            let len = bytes.len();
            if len > $crate::MAX_MESSAGE {
                return 0;
            }
            let ptr = Box::into_raw(bytes.into_boxed_slice()) as *mut u8 as u32;
            ((len as u64) << 32) | ptr as u64
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn ui_abi_version() -> u32 {
            $crate::ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn ui_alloc(len: u32) -> u32 {
            if len as usize > $crate::MAX_MESSAGE {
                return 0;
            }
            Box::into_raw(vec![0u8; len as usize].into_boxed_slice()) as *mut u8 as u32
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn ui_dealloc(ptr: u32, len: u32) {
            if ptr != 0 {
                unsafe {
                    drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                        ptr as *mut u8,
                        len as usize,
                    )));
                }
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn ui_call(ptr: u32, len: u32) -> u64 {
            let reply: Result<$crate::Frame, String> = (|| {
                if len as usize > $crate::MAX_MESSAGE {
                    return Err("message too large".into());
                }
                let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
                let request = $crate::__serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                $handler(request)
            })();
            let bytes = $crate::__serde_json::to_vec(&reply).unwrap();
            let len = bytes.len();
            if len > $crate::MAX_MESSAGE {
                return 0;
            }
            let ptr = Box::into_raw(bytes.into_boxed_slice()) as *mut u8 as u32;
            ((len as u64) << 32) | ptr as u64
        }
    };
}

#[doc(hidden)]
pub use serde_json as __serde_json;
