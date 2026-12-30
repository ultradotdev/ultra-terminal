pub const NAME: &str = env!("ULTRA_PRODUCT_NAME");
pub const BUNDLE_IDENTIFIER: &str = env!("ULTRA_PRODUCT_BUNDLE_ID");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MINIMUM_MACOS_VERSION: &str = env!("ULTRA_PRODUCT_MINIMUM_MACOS");
pub const RELEASE_TARGET: &str = env!("ULTRA_PRODUCT_RELEASE_TARGET");
pub const RELEASE_ARCHITECTURE: &str = env!("ULTRA_PRODUCT_RELEASE_ARCHITECTURE");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_product_identity_is_compiled_from_package_metadata() {
        if cfg!(feature = "ultra-themes") {
            assert_eq!(NAME, "Ultra Terminal");
            assert_eq!(BUNDLE_IDENTIFIER, "dev.ultra.terminal");
        } else {
            assert_eq!(NAME, "Terminal Workspace");
            assert_eq!(BUNDLE_IDENTIFIER, "org.community.terminalworkspace");
        }
        assert_eq!(VERSION, "0.5.1");
        assert_eq!(MINIMUM_MACOS_VERSION, "13.0");
        assert_eq!(RELEASE_TARGET, "aarch64-apple-darwin");
        assert_eq!(RELEASE_ARCHITECTURE, "arm64");
    }
}
