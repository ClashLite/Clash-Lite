# Vendored `nsh-platform-windows`

This directory is a standalone copy of the `crates/nsh-platform-windows`
member of [longbridge/nsh](https://github.com/longbridge/nsh) at commit
`a443248337118f2f7171dad7afb7b0b232dccc8e` (version 0.10.0). Its Apache-2.0
license is included in `LICENSE-APACHE`. The root manifest points
`nsh-platform-windows` at this directory with a Cargo `[patch]`; the rest of
nsh still comes from the pinned upstream revision.

The copy is limited to this crate (not the nsh workspace). Its `Cargo.toml`
expands workspace-inherited fields and dependencies so Cargo can build it as a
standalone package.

Local changes are confined to:

- `src/gfx.rs`: keeps the upstream immediate `trim()` and its cache / working
  set cleanup unchanged. Adds a one-shot timer token made from the owning
  window and a monotonic window-event id; after 30 seconds with no paintable
  surface, it drops and invalidates the already-trimmed graphics device, then
  asks the process for its memory back again.
- `src/surface.rs`: arms that timer after the existing immediate trim, cancels
  it when a surface becomes paintable, re-arms it with a surviving hidden
  window if the timer owner closes, and adds Windows UI regression tests for
  immediate trim, quick reopen, stale timer tokens, multiple windows,
  rebuilding the device, and the memory release that follows the idle drop.
- `src/app.rs`: a thread-local, test-only count of `release_process_memory`
  calls for that last test.
- `src/text.rs` and `src/text_input.rs`: adjust two test-only font fixture
  paths for the standalone copy. `examples/gallery/fonts/Pacifico-Regular.ttf`
  is included solely for those existing unit tests; the surrounding test
  fixtures are not copied.

`Cargo.lock` is not part of this copy; use the repository root lockfile for
production builds. Standalone crate tests resolve their own dev dependency
(`nsh-gpu`) and are not part of the root workspace.
