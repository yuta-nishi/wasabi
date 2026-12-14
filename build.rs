//! Builds the Linux binaries under `app/` that the OS loads.
//!
//! They are compiled for `x86_64-unknown-linux-musl` so that `std` links
//! statically against musl: no dynamic loader, no libc to port, one file to
//! put in memory. The result is a static PIE: it relocates itself from
//! wherever the loader puts it, so the OS can place it in any free memory.
//!
//! Needs `rustup target add x86_64-unknown-linux-musl`.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app/hello.rs");
    println!("cargo:rerun-if-changed=app/probe.rs");
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set"));
    let rustc = env::var("RUSTC").unwrap_or_else(|_| String::from("rustc"));
    let status = Command::new(&rustc)
        .args([
            "-O",
            "--edition=2021",
            "--target=x86_64-unknown-linux-musl",
            "-C",
            "linker=rust-lld",
            "-C",
            "strip=symbols",
            "-C",
            "panic=abort",
        ])
        .arg("-o")
        .arg(out.join("hello"))
        .arg("app/hello.rs")
        .status()
        .expect("running rustc for app/hello.rs");
    assert!(status.success(), "building app/hello.rs failed");

    let status = Command::new(rustc)
        .args([
            "-O",
            "--edition=2021",
            "--target=x86_64-unknown-none",
            "-C",
            "panic=abort",
        ])
        .arg("-o")
        .arg(out.join("probe"))
        .arg("app/probe.rs")
        .status()
        .expect("running rustc for app/probe.rs");
    assert!(status.success(), "building app/probe.rs failed");

    // `WASABI_APP` names the binary to run instead of the hello, so another
    // project's app can be tried without copying it in here.
    println!("cargo:rerun-if-env-changed=WASABI_APP");
    let app = match env::var("WASABI_APP") {
        Ok(path) => {
            println!("cargo:rerun-if-changed={path}");
            path
        }
        Err(_) => out.join("hello").display().to_string(),
    };
    let generated = format!("pub const APP: &[u8] = include_bytes!({app:?});\n");
    std::fs::write(out.join("app.rs"), generated).expect("writing the app to include");
}
