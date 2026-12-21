//! What the setup installs, decided when it is built.
//!
//! `HURA_SETUP_PAYLOAD` is the NSIS installer `tauri build` wrote for the app
//! (`src-tauri/target/release/bundle/nsis/*-setup.exe`). It is compiled into
//! the binary, so the setup is one file to download. Without it the setup
//! still builds and its window still opens, which is what working on the
//! window needs, but it has nothing to install and says so.
//!
//! The app's name, version and executable come from the app's own
//! configuration, which is the one the installer was built from: the release
//! workflow writes the tag's version into it before building either.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=HURA_SETUP_PAYLOAD");
    let payload = match env::var_os("HURA_SETUP_PAYLOAD").filter(|p| !p.is_empty()) {
        Some(given) => {
            let path =
                std::path::absolute(PathBuf::from(&given)).expect("HURA_SETUP_PAYLOAD as a path");
            if !path.is_file() {
                panic!(
                    "HURA_SETUP_PAYLOAD is {}, which is not a file",
                    path.display()
                );
            }
            println!("cargo:rerun-if-changed={}", path.display());
            path
        }
        None => {
            let empty = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("no-installer.exe");
            fs::write(&empty, b"").unwrap();
            empty
        }
    };
    println!("cargo:rustc-env=HURA_SETUP_PAYLOAD={}", payload.display());

    let conf = "../../src-tauri/tauri.conf.json";
    println!("cargo:rerun-if-changed={conf}");
    let conf: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(conf).expect("the app's tauri.conf.json"))
            .expect("valid JSON");
    let text = |key: &str| conf[key].as_str().map(str::to_owned);
    let product = text("productName").expect("productName in the app's tauri.conf.json");
    let version = text("version").expect("version in the app's tauri.conf.json");
    // `mainBinaryName` when the configuration names one, and otherwise the
    // crate's, which is what Tauri names the executable after.
    let binary = text("mainBinaryName").unwrap_or_else(|| {
        let manifest = "../../src-tauri/Cargo.toml";
        println!("cargo:rerun-if-changed={manifest}");
        fs::read_to_string(manifest)
            .expect("the app's Cargo.toml")
            .lines()
            .find_map(|l| {
                l.strip_prefix("name = \"")?
                    .strip_suffix('"')
                    .map(str::to_owned)
            })
            .expect("a package name in the app's Cargo.toml")
    });
    println!("cargo:rustc-env=HURA_PRODUCT={product}");
    println!("cargo:rustc-env=HURA_VERSION={version}");
    println!("cargo:rustc-env=HURA_BINARY={binary}");

    tauri_build::build()
}
