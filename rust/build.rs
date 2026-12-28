//! Compiles the search of `training/`, which the Master bot plays with.

fn main() {
    let sources = ["rules.c", "network.c", "search.c"].map(|f| format!("../training/src/{f}"));
    println!("cargo:rerun-if-changed=../training/src");
    println!("cargo:rerun-if-changed=src/search.c");
    let mut build = cc::Build::new();
    build
        .include("../training/src")
        .std("gnu11")
        .opt_level(3)
        .flag("-ffast-math");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        // Every server of the last ten years has these. `search.rs` looks before it uses them.
        build.flag("-mavx2").flag("-mfma");
    }
    // What only `tests/native.rs` calls stays out of the server.
    let mut only_tests = build.clone();
    only_tests
        .cargo_metadata(false)
        .file("../training/src/api.c")
        .compile("api");
    let out = std::env::var("OUT_DIR").expect("cargo sets it");
    println!("cargo:rustc-link-arg-tests={out}/libapi.a");
    build.files(&sources).file("src/search.c").compile("search");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-lib=framework=Accelerate");
    }
}
