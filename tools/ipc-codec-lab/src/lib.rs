pub mod bench;
pub mod codec;
pub mod delivery;
pub mod fork_compare;
pub mod model;
#[cfg(windows)]
pub mod pipe;
pub mod shared;

#[allow(clippy::all)]
pub mod wire_v1_capnp {
    include!("generated/wire_v1_capnp.rs");
}
#[allow(clippy::all)]
pub mod wire_v2_capnp {
    include!("generated/wire_v2_capnp.rs");
}
pub mod pb1 {
    include!("generated/lab.v1.rs");
}
pub mod pb2 {
    include!("generated/lab.v2.rs");
}
pub mod pb_shared {
    include!("generated/shared/lab.v2.rs");
}
pub mod fork_pb {
    include!("generated/fork/weasel.input.v2.rs");
}
pub mod fork_policy_pb {
    include!("generated/fork/lab.fork_policy.rs");
}

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
