//! Fails early, with instructions, when the Ultra design-token submodule has
//! not been checked out. The themes themselves are embedded with
//! `include_str!` in `src/ultra.rs`.

use std::path::Path;

const TOKENS_DIR: &str = "../../vendor/ultra-design-tokens";
const PALETTES: [&str; 3] = ["dusk", "vivid", "broadcast"];

fn main() {
    if std::env::var_os("CARGO_FEATURE_ULTRA_THEMES").is_none() {
        return;
    }
    let root = Path::new(TOKENS_DIR);
    println!("cargo:rerun-if-changed={TOKENS_DIR}/package.json");
    for palette in PALETTES {
        let path = root.join("themes").join(format!("{palette}.json"));
        println!("cargo:rerun-if-changed={}", path.display());
        if !path.is_file() {
            panic!(
                "\n\nUltra design tokens are missing ({}).\n\
                 Use the default build for source builds. In the private checkout run:\n\n    \
                 git submodule update --init vendor/ultra-design-tokens\n\n",
                path.display()
            );
        }
    }
}
