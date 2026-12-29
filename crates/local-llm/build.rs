fn main() {
    // Debug builds look for the server that `cargo xtask prepare-binaries`
    // leaves in apps/desktop/src-tauri/binaries/, which carries the triple.
    println!(
        "cargo:rustc-env=LOCAL_LLM_TARGET_TRIPLE={}",
        std::env::var("TARGET").expect("cargo sets TARGET")
    );
}
