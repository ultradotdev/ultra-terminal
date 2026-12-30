# Ultra Terminal vt100 patch ledger

Upstream: `vt100` 0.16.2

Source: crates.io package whose Cargo checksum is recorded in the repository
lockfile before this patch.

License: MIT, preserved verbatim in `LICENSE`.

Ultra Terminal keeps this dependency as a minimal maintained patch because the
same parser is consumed by the legacy egui terminal and the production Iced
terminal. Local changes are intentionally limited to terminal compatibility
state required by Layer 5H:

- independent bold and faint attributes;
- blink, invisible, strikethrough, underline style, and underline color;
- DEC G0/G1 Special Graphics designation with SI/SO selection;
- public cell accessors for the added presentation attributes;
- an embedding-owned bounded hyperlink identity on active attributes and cells;
- exact SGR set and reset behavior for those attributes;
- representative emoji-modifier, regional-indicator, variation-selector, and
  joined-cluster cell occupancy, including promotion of a preceding glyph to a
  wide cell when VS16 or the second regional indicator selects a two-cell
  presentation;
- DEC alternate-screen mode 1047 and origin-relative cursor reporting.

Protocol negotiation, query replies, key and mouse encoding, synchronized
publishing, hyperlink safety, and UI rendering remain outside this vendored
crate and are owned by `ultra-terminal-core`.
