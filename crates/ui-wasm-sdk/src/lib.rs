//! Portable scene protocol. Update the host, SDK and plugins together.
use serde::{Deserialize, Serialize};

pub const ABI_VERSION: u32 = 2;
pub const MAX_MESSAGE: usize = 1024 * 1024;

pub mod input_method;
pub mod scene;
pub mod services;
pub use rime_toy_ui_graphics as graphics;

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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerEvent {
    pub revision: u64,
    pub kind: PointerKind,
    pub x: f32,
    pub y: f32,
}

/// Shared allocator and opaque message transport; no input-method semantics.
#[macro_export]
macro_rules! export_backend {
    ($handler:path, $pointer:path) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn ui_pointer(ptr: u32, len: u32) -> u64 {
            let reply: Result<_, String> = (|| {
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
            let reply: Result<_, String> = (|| {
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
