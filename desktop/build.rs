use std::{env, fs};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let mut native = cc::Build::new();
        native
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .flag("-mmacosx-version-min=13.0");
        // The privileged fan service has its own target and signing path. Never
        // link its entry point into the unprivileged desktop application.
        for dir in ["native", "native/applications", "native/metrics"] {
            println!("cargo:rerun-if-changed={dir}");
            for file in fs::read_dir(dir).unwrap().flatten() {
                if file.path().extension().is_some_and(|s| s == "m") {
                    native.file(file.path());
                }
            }
        }
        native.compile("archive_mac");
        for name in [
            "Foundation",
            "AppKit",
            "IOKit",
            "ServiceManagement",
            "Security",
            "Metal",
        ] {
            println!("cargo:rustc-link-lib=framework={name}");
        }
    }
    tauri_build::build()
}
