fn main() {
    let local = std::path::Path::new("../../extracted/charge_blade.bin");
    println!("cargo:rerun-if-changed={}", local.display());
    println!("cargo:rustc-check-cfg=cfg(local_charge_blade)");
    if local.is_file() {
        println!("cargo:rustc-cfg=local_charge_blade");
    }
}
