//! Builds SVT-AV1 as a static library, and the few C functions around it.
//! Needs cmake, a C and C++ compiler, and nasm on x86.

fn main() {
    let source = hwcodec_svt_av1_src::source_dir();
    let built = cmake::Config::new(&source)
        // Slow beyond use without optimizations, even in dev builds.
        .profile("Release")
        .define("BUILD_SHARED_LIBS", "OFF")
        .define("BUILD_APPS", "OFF")
        .define("BUILD_TESTING", "OFF")
        .define("SVT_AV1_LTO", "OFF")
        // Or it asks git for a version, and git is asked about our own repository.
        .define("EXCLUDE_HASH", "ON")
        .define("CMAKE_INSTALL_LIBDIR", "lib")
        .build();
    cc::Build::new().file("src/av1.c").include(source.join("Source/API")).warnings(true).compile("cs2_av1");
    println!("cargo:rustc-link-search=native={}", built.join("lib").display());
    println!("cargo:rustc-link-lib=static=SvtAv1Enc");
    let unix = std::env::var("CARGO_CFG_UNIX").is_ok();
    if unix {
        println!("cargo:rustc-link-lib=m");
        println!("cargo:rustc-link-lib=pthread");
    }
    println!("cargo:rerun-if-changed=src/av1.c");
    println!("cargo:rerun-if-changed=build.rs");
}
