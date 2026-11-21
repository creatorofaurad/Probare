//! Build script for `probare-solver`.
//!
//! Links the optional native Zig Omni-Consensus static library ONLY when the
//! `pantheon-ffi` Cargo feature is enabled, reading the library directory from
//! `PROBARE_OMNI_LIB` without any hardcoded paths.

fn main() {
    println!("cargo:rerun-if-env-changed=PROBARE_OMNI_LIB");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_PANTHEON_FFI");

    if std::env::var_os("CARGO_FEATURE_PANTHEON_FFI").is_some() {
        let omni_dir = std::env::var("PROBARE_OMNI_LIB").unwrap_or_else(|_| {
            panic!(
                "PROBARE_OMNI_LIB environment variable is unset! \
                 When building `probare-solver` with `--features pantheon-ffi`, \
                 set PROBARE_OMNI_LIB to the directory containing `libomni_consensus.a`."
            );
        });
        let lib_path = std::path::Path::new(&omni_dir).join("libomni_consensus.a");
        if !lib_path.exists() {
            panic!(
                "PROBARE_OMNI_LIB='{}' does not contain '{}'",
                omni_dir,
                lib_path.display()
            );
        }
        println!("cargo:rustc-link-search=native={omni_dir}");
        println!("cargo:rustc-link-lib=static=omni_consensus");
        println!("cargo:rustc-link-lib=dylib=c");
        println!("cargo:rerun-if-changed={}", lib_path.display());
    }
}
