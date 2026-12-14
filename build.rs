fn main() {
    println!("cargo:rerun-if-changed=assets/astrabar.ico");
    println!("cargo:rerun-if-changed=assets/astrabar.rc");
    println!("cargo:rerun-if-changed=assets/astrabar.manifest");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // DPI manifest 必须嵌入（PerMonitorV2 等声明）：RC 编译器缺失或失败一律中断，
        // 绝不产出「看似成功、实际没 manifest」的 exe。提权不靠 manifest（那会让
        // CreateProcess 返回 740 闪退），而由程序入口的 self_elevate() 完成。
        embed_resource::compile("assets/astrabar.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
