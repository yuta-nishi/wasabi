//! Writes the app the OS runs into the image from `WASABI_APP`.
//!
//! Without `WASABI_APP` the image carries no app and the OS keeps its own
//! serial console.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=WASABI_APP");
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set"));
    let generated = match env::var("WASABI_APP") {
        Ok(path) => {
            println!("cargo:rerun-if-changed={path}");
            format!("pub const APP: &[u8] = include_bytes!({path:?});\n")
        }
        Err(_) => String::from("pub const APP: &[u8] = &[];\n"),
    };
    std::fs::write(out.join("app.rs"), generated).expect("writing the app to include");
}
