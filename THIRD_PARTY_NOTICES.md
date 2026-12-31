# Third-Party Notices

Ultra Terminal depends on open-source Rust crates recorded in `Cargo.lock`.
Their package manifests remain the authority for individual license terms.
This file calls out source code vendored or patched in this repository.

## Iced and iced_widget

Copyright 2019 Héctor Ramón and Iced contributors.

Licensed under the MIT License. Ultra Terminal vendors `iced_widget` 0.14.2
with maintained scrollbar and controlled-text-input callback patches. The upstream license is included at
`crates/ultra-terminal-iced/vendor/iced_widget/LICENSE`, and local changes are
documented in `ULTRA_TERMINAL_PATCH.md` beside it.

Project: https://github.com/iced-rs/iced

## iced-code-editor

Copyright iced-code-editor contributors.

Licensed under the MIT License. The license is included at
`crates/ultra-terminal-iced/vendor/iced-code-editor/LICENSE`.

## vt100

Copyright 2016 Jesse Luehrs.

Licensed under the MIT License. Ultra Terminal vendors a pinned parser with
documented local compatibility changes. The license is included at
`vendor/vt100/LICENSE`.

## Wry and objc2

Preview tabs use the Wry webview library and the objc2 bindings to embed and
control Apple WebKit through public macOS APIs. Wry is dual-licensed under MIT
or Apache-2.0. The objc2 project is licensed under MIT. Exact versions and
transitive dependencies are recorded in `Cargo.lock`.

Projects: https://github.com/tauri-apps/wry and
https://github.com/madsmtm/objc2

## Theme credits

[Theme notices](docs/Theme-Notices.md) cover the third-party palettes and the
default Syntect syntax themes. Release builds include that file, LICENSE
and NOTICE in the application’s Contents/Resources directory.

## Ultra design tokens

The [Ultra Theme License](docs/Ultra-Theme-License.md) covers Ultra Dusk,
Ultra Vivid and Ultra Broadcast in official Ultra Terminal builds.
Keith Posehn retains ownership of the underlying Ultra Design System.
The pinned 1.0.0 package predates this separate grant. The Apache license
does not cover the private submodule or its exports.

## Other dependencies

The release dependency graph includes Iced/WGPU, portable-pty, serde, tokio,
rusqlite, syntect, font and Unicode libraries, filesystem notification crates,
and their transitive dependencies. Before public distribution,
generate and archive a dependency-license report from the exact locked release
graph and confirm that the bundled notices satisfy every applicable license.


## Sparkle

Official update-enabled packages include [Sparkle 2.11.2](https://github.com/sparkle-project/Sparkle/releases/tag/2.11.2). The framework license and bundled third-party notices are included in `Contents/Resources/Sparkle-LICENSE`.
