fn main() {
    println!("cargo:rerun-if-changed=assets/astrabar.ico");
    println!("cargo:rerun-if-changed=assets/astrabar.rc");
    println!("cargo:rerun-if-changed=assets/astrabar.manifest");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // 提权 manifest 属安全关键：RC 编译器缺失或失败一律中断构建，
        // 绝不产出「看似成功、实际没提权」的 exe（那样 UIPI 问题会悄悄复现）。
        embed_resource::compile("assets/astrabar.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
