//! Bounded plugin execution; input-method adaptation belongs to backends.
#[cfg(feature = "lua-ui")]
pub mod lua;
pub mod wasm;
