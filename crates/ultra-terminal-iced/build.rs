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
    link_sparkle();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        link_notifications();
    }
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

// Only packaged official builds link Sparkle. Source builds and cargo test
// have no dependency on a framework, network fetch, or signing credentials.
fn link_sparkle() {
    println!("cargo:rustc-check-cfg=cfg(ultra_sparkle)");
    println!("cargo:rerun-if-env-changed=ULTRA_SPARKLE_SDK");
    let Some(sdk) = std::env::var_os("ULTRA_SPARKLE_SDK") else {
        return;
    };
    if std::env::var_os("CARGO_FEATURE_ULTRA_THEMES").is_none() {
        return;
    }
    let sdk = PathBuf::from(sdk).canonicalize().expect("Sparkle SDK");
    let bridge = "../../scripts/sparkle/bridge.m";
    println!("cargo:rerun-if-changed={bridge}");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("updates.o");
    let framework = format!("-F{}", sdk.display());
    assert!(
        std::process::Command::new("clang")
            .args([
                "-arch",
                "arm64",
                "-mmacosx-version-min=13.0",
                "-fobjc-arc",
                "-fblocks",
                "-c",
                bridge,
                "-o"
            ])
            .arg(&out)
            .arg(&framework)
            .status()
            .expect("compile Sparkle bridge")
            .success()
    );
    println!("cargo:rustc-cfg=ultra_sparkle");
    for arg in [
        out.to_str().unwrap(),
        &framework,
        "-framework",
        "Sparkle",
        "-Wl,-rpath,@executable_path/../Frameworks",
    ] {
        println!("cargo:rustc-link-arg-bin=ultra-terminal-iced={arg}");
    }
}

fn link_notifications() {
    println!("cargo:rerun-if-changed=src/notifications.m");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("notifications.o");
    assert!(
        std::process::Command::new("clang")
            .args([
                "-mmacosx-version-min=13.0",
                "-fobjc-arc",
                "-fblocks",
                "-c",
                "src/notifications.m",
                "-o"
            ])
            .arg(&out)
            .status()
            .expect("compile notification bridge")
            .success()
    );
    println!(
        "cargo:rustc-link-arg-bin=ultra-terminal-iced={}",
        out.display()
    );
    println!("cargo:rustc-link-lib=framework=UserNotifications");
}
