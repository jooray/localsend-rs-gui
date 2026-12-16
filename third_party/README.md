# Patched iced crates

`iced_core` 0.14.0 and `iced_winit` 0.14.1, unmodified copies from crates.io
(MIT, see the `Cargo.toml` of each) except for one thing: iced sets the
window's application id (the Wayland app id, the X11 class) only
`#[cfg(target_os = "linux")]`. Here that cfg is widened to Linux, FreeBSD,
NetBSD, OpenBSD and DragonFly, the systems winit's Wayland and X11 backends
run on, so a compositor on OpenBSD can match the window to its `.desktop` file
and icon. The changes are in `iced_core/src/window/settings.rs` and
`iced_winit/src/conversion.rs`; compare with the crates.io sources to see them.
`Cargo.toml` uses them through `[patch.crates-io]`.

The change could go upstream to iced; when it has, delete this directory and
the `[patch.crates-io]` section.
