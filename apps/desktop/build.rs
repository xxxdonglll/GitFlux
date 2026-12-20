fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/gitflux.rc");
        println!("cargo:rerun-if-changed=../bootstrap/setup.rc");
        println!("cargo:rerun-if-changed=assets/gitflux.ico");
        embed_resource::compile(
            "../bootstrap/setup.rc",
            embed_resource::ParamsMacrosAndIncludeDirs(
                [
                    "GF_DESKTOP=1",
                    concat!("GF_VERSION=", env!("CARGO_PKG_VERSION")),
                    concat!("GF_MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
                    concat!("GF_MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
                    concat!("GF_PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
                ],
                ["assets"],
            ),
        )
        .manifest_required()
        .expect("failed to embed the GitFlux application icon");
    }
}
