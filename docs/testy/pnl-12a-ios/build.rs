fn main() {
    println!("cargo:rerun-if-changed=Capture.m");
    cc::Build::new()
        .file("Capture.m")
        .flag("-fobjc-arc")
        .warnings_into_errors(true)
        .compile("capture");
    for name in [
        "CoreImage",
        "Metal",
        "CoreMedia",
        "CoreVideo",
        "VideoToolbox",
        "IOSurface",
        "Foundation",
    ] {
        println!("cargo:rustc-link-lib=framework={name}");
    }
}
