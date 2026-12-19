fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/gitflux.rc");
        println!("cargo:rerun-if-changed=assets/gitflux.ico");
        embed_resource::compile(
            "assets/gitflux.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("failed to embed the GitFlux application icon");
    }
}
