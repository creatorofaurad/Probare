fn main() {
    println!("cargo:rustc-link-search=native=/home/charles/omni-consensus");
    println!("cargo:rustc-link-lib=static=omni_consensus");
    println!("cargo:rustc-link-lib=dylib=c");
    println!("cargo:rerun-if-changed=/home/charles/omni-consensus/libomni_consensus.a");
}
