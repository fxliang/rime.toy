#[allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code,
    unused_unsafe,
    clippy::all
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/xaml_bindings.rs"));
}

pub(crate) use generated::*;
