# Ultra Terminal iced_widget Patch

This directory vendors `iced_widget` 0.14.2 from crates.io under its upstream MIT license.

Ultra Terminal changes `src/scrollable.rs`:

- enforce a 24 px minimum vertical and horizontal scroller length;
- map the scroller position across the remaining track when the minimum applies;
- cover proportional sizing and top, middle, and bottom positioning with regression tests.

Ultra Terminal also adds narrowly scoped focus and cursor callbacks to
`src/text_input.rs`. Iced 0.14 exposes programmatic focus and selection
operations but does not report which controlled text input gained focus or how
its caret changed. The callbacks let the application arbitrate native macOS
Edit-menu commands without redirecting them to an embedded `WKWebView`.

The patch exists because upstream 0.14.2 hardcodes a 2 px minimum, which becomes unusable for very large virtualized file lists. Reassess this patch when upgrading Iced.
