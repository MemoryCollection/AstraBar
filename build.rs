fn main() {
    println!("cargo:rerun-if-changed=assets/astrabar.ico");
    println!("cargo:rerun-if-changed=assets/astrabar.rc");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/astrabar.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
