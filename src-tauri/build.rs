fn main() {
    // OpenRazer's protocol builders, compiled as-is (GPL-2.0-or-later). The shim provides
    // the handful of Linux kernel definitions they use.
    println!("cargo:rerun-if-changed=csrc");
    println!("cargo:rerun-if-env-changed=RAZERLITE_BUILD");
    cc::Build::new()
        .file("csrc/openrazer/razerchromacommon.c")
        .file("csrc/get_razer_report.c")
        .include("csrc/shim")
        .include("csrc/openrazer")
        .flag_if_supported("-std=c11")
        .warnings(false)
        .compile("openrazer_chroma");
    tauri_build::build();
}
