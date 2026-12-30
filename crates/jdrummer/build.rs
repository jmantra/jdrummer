fn main() {
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("libs/minibpm/src");
    println!("cargo:rerun-if-changed={}", root.join("MiniBpm.cpp").display());
    println!("cargo:rerun-if-changed={}", root.join("MiniBpm.h").display());
    println!("cargo:rerun-if-changed={}", root.join("minibpm_c.cpp").display());
    println!("cargo:rerun-if-changed={}", root.join("minibpm_c.h").display());
    cc::Build::new()
        .cpp(true)
        .std("c++14")
        .include(&root)
        .file(root.join("MiniBpm.cpp"))
        .file(root.join("minibpm_c.cpp"))
        .compile("minibpm");
}
