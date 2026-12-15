//! The Linux binaries the OS runs, built from `app/` by `build.rs`.

/// The `std` hello from `app/hello.rs`, linked for `x86_64-unknown-linux-musl`.
pub const HELLO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hello"));

/// The two-instruction Linux program from `app/probe.rs`: it writes and exits.
pub const PROBE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/probe"));

// `APP` is what the OS runs: `app/hello.rs` unless `WASABI_APP` named another.
include!(concat!(env!("OUT_DIR"), "/app.rs"));
