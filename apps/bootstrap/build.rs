fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../desktop/assets/gitflux.ico");
        println!("cargo:rerun-if-changed=../desktop/assets/gitflux.rc");
        println!("cargo:rerun-if-changed=setup.rc");
        println!("cargo:rerun-if-changed=setup.manifest");
        embed_resource::compile(
            "setup.rc",
            embed_resource::ParamsMacrosAndIncludeDirs(
                [
                    concat!("GF_VERSION=", env!("CARGO_PKG_VERSION")),
                    concat!("GF_MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
                    concat!("GF_MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
                    concat!("GF_PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
                ],
                ["../desktop/assets"],
            ),
        )
        .manifest_required()
        .unwrap();
    }
}
