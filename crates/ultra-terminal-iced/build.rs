use std::fs;
use std::path::PathBuf;

fn metadata_value(manifest: &str, key: &str) -> String {
    let section = manifest
        .split("[package.metadata.ultra-terminal]")
        .nth(1)
        .expect("missing [package.metadata.ultra-terminal]");
    section
        .lines()
        .take_while(|line| !line.trim_start().starts_with('['))
        .find_map(|line| {
            let (candidate, value) = line.split_once('=')?;
            (candidate.trim() == key).then(|| value.trim().trim_matches('"').to_owned())
        })
        .unwrap_or_else(|| panic!("missing package metadata key {key}"))
}

fn main() {
    let manifest_path =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path).expect("read Cargo.toml");
    println!("cargo:rerun-if-changed={}", manifest_path.display());
    let official = std::env::var_os("CARGO_FEATURE_ULTRA_THEMES").is_some();
    for (key, environment) in [
        (
            if official {
                "display-name"
            } else {
                "source-name"
            },
            "ULTRA_PRODUCT_NAME",
        ),
        (
            if official {
                "bundle-identifier"
            } else {
                "source-identifier"
            },
            "ULTRA_PRODUCT_BUNDLE_ID",
        ),
        ("minimum-macos-version", "ULTRA_PRODUCT_MINIMUM_MACOS"),
        ("release-target", "ULTRA_PRODUCT_RELEASE_TARGET"),
        ("release-architecture", "ULTRA_PRODUCT_RELEASE_ARCHITECTURE"),
    ] {
        println!(
            "cargo:rustc-env={environment}={}",
            metadata_value(&manifest, key)
        );
    }
}
