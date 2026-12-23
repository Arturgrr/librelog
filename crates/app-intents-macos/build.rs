fn main() {
    #[cfg(target_os = "macos")]
    {
        swift_rs::SwiftLinker::new("15.0")
            .with_package("app-intents-swift", "./swift-lib/")
            .link();
    }

    #[cfg(not(target_os = "macos"))]
    {
        println!("cargo:warning=Swift linking is only available on macOS");
    }
}
