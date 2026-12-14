//! The Linux binaries the OS runs, built from `app/` by `build.rs`.

/// The `std` hello from `app/hello.rs`, linked for `x86_64-unknown-linux-musl`.
pub const HELLO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hello"));
