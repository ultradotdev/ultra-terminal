# Security Policy

## Supported versions

Ultra Terminal has not published its first generally available release. The
0.5.1 candidate is supported for active review on Apple Silicon Macs running
macOS 13 or newer.

## Reporting a vulnerability

Do not open a public issue for a vulnerability that could expose credentials,
local files, shell input, Agent transcripts, or command execution. Contact the
repository owner privately through your existing review channel. Use GitHub
private vulnerability reporting if enabled. Include a minimal reproduction, affected version,
impact, and whether the issue requires untrusted repository contents.

Do not include real API keys, tokens, credentials, transcripts, or private
source files in the report.

## Security boundaries

- Terminal tabs and Agent CLIs run local processes with the current user’s
  permissions. Ultra Terminal is not a sandbox.
- Opening an untrusted project gives its shell commands and tools access equal
  to the user who launched them.
- Hyperlink activation accepts only absolute `http`, `https`, `mailto`, and
  `file` URIs and requires Command-click while application mouse reporting is
  inactive.
- Preview tabs render HTTP and HTTPS in WebKit. Local Preview reads are limited
  to a canonical project or explicitly selected Inspector root, with symlink
  escapes rejected. Active-content URL schemes and embedded credentials are
  not accepted in-app. Camera and microphone access remains behind WebKit and
  macOS origin permission prompts.
- Product-state migration preserves source data and blocks normal persistence
  after a migration failure until the user retries, starts fresh safely, or
  quits.
- Review packages are locally signed for testing. They are not notarized public
  distribution artifacts.

## Release checks

The package check compares the app's signed entitlements with the reviewed
list. Only camera and microphone access for WebKit are listed. The app does
not request an exception for unsigned executable memory, disabled library
validation or Apple Events automation.

Run `cargo deny --target aarch64-apple-darwin --locked check advisories`
before release. Yanked versions fail this check. The four entries in
[`deny.toml`](deny.toml) cover maintenance notices for bundled syntax data
(`bincode` and `yaml-rust`), the Metal build macro (`paste`) and installed
font parsing (`ttf-parser`). Review those dependencies on every release,
especially before adding support for external grammar files or loading
fonts from projects. No vulnerability or unsoundness advisory is waived.

## Sensitive data

Treat local state as sensitive. Workspace files can contain paths, tab titles
and Preview URLs, including sensitive query parameters. Unsaved edit recovery
is off by default. Enabling it writes unencrypted drafts under `Recovery/`.
Avoid including these files in reports. Provider CLIs and the user’s shell may store
their own data according to their separate configuration and policies.
Preview cookies and other website data live in the app-owned WebKit data store,
not workspace JSON, and can be cleared through a confirmed Preferences action.
