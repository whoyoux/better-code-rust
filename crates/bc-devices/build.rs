fn main() {
    // Only a Mac has the frameworks, and only a Mac builds for one.
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        for file in [
            "protocol.h",
            "coredevice.h",
            "host.m",
            "input.h",
            "input.m",
            "helper.m",
            "coredevice.m",
        ] {
            println!("cargo:rerun-if-changed=native/{file}");
        }
        let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => "arm64",
            _ => "x86_64",
        };
        // The oldest macOS of the Rust code. Left alone, `cc` takes the one of
        // the SDK, and the program would need functions of the newest system.
        let system = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or("11.0".into());
        println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
        cc::Build::new()
            .files([
                "native/host.m",
                "native/helper.m",
                "native/input.m",
                "native/coredevice.m",
            ])
            .no_default_flags(true)
            .flag(format!("--target={arch}-apple-macosx{system}"))
            .flag("-fobjc-arc")
            .flag("-O2")
            .warnings_into_errors(true)
            .compile("better_code_devices");
        for name in ["CoreVideo", "Foundation", "IOSurface", "Metal"] {
            println!("cargo:rustc-link-lib=framework={name}");
        }
    }
}
