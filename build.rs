//! Writes the app the OS runs into the image from `WASABI_APP`, and its
//! arguments from `WASABI_APP_ARGS`.
//!
//! Without `WASABI_APP` the image carries no app and the OS keeps its own
//! serial console.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=WASABI_APP");
    println!("cargo:rerun-if-env-changed=WASABI_APP_ARGS");
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set"));
    let mut generated = match env::var("WASABI_APP") {
        Ok(path) => {
            println!("cargo:rerun-if-changed={path}");
            format!("pub const APP: &[u8] = include_bytes!({path:?});\n")
        }
        Err(_) => String::from("pub const APP: &[u8] = &[];\n"),
    };
    let args = env::var("WASABI_APP_ARGS").unwrap_or_default();
    generated.push_str("pub const APP_ARGS: &[&str] = &[");
    for arg in args.split_whitespace() {
        generated.push_str(&format!("{arg:?}, "));
    }
    generated.push_str("];\n");
    std::fs::write(out.join("app.rs"), generated).expect("writing the app to include");
}
