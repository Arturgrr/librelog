fn main() {
    #[cfg(target_os = "macos")]
    {
        swift_rs::SwiftLinker::new("14.2")
            .with_package("apple-foundation-swift", "./swift-lib/")
            .link();

        println!("cargo:rerun-if-changed=swift-lib/src");
        println!("cargo:rerun-if-changed=swift-lib/Package.swift");
        println!("cargo:rerun-if-changed=swift-lib/Package.resolved");
    }
}
