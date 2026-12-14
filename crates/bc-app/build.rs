fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/better-code.rc");
        println!("cargo:rerun-if-changed=assets/better-code.ico");
        embed_resource::compile_for(
            "assets/better-code.rc",
            ["better-code", "better-code-launcher"],
            embed_resource::NONE,
        )
        .manifest_required()
        .expect("compile Better Code icon resource");
    }
}
