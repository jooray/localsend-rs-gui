# Choosing the GUI toolkit

Decision: **iced 0.14 with its `tiny-skia` software renderer** (MIT).

## Criteria, in order

1. Builds and runs on OpenBSD 8.0 (arm64 here, amd64 in principle) under a
   Wayland compositor with software rendering only, and on macOS.
2. Looks good with little effort: typography, dark and light theme, smooth
   enough on a software renderer.
3. Small dependency tree and binary.
4. Mature.

## What was tried

A window with a list of three devices and a button, in two toolkits, built in
release mode. (`spike/iced-hello`, `spike/egui-hello`; not part of the
workspace.)

| | iced 0.14, `tiny-skia` only | egui/eframe 0.38, `glow` |
|---|---|---|
| Licence | MIT | MIT OR Apache-2.0 |
| Renders with | CPU (tiny-skia into a CPU buffer that is handed to the window system: `wl_shm`, X11, CoreGraphics) | OpenGL (glutin + EGL/GLX/CGL) |
| macOS release binary | 5.0 MB | 7.0 MB |
| Crates in the tree (macOS) | 150 | 143 |
| Release build, macOS (8 cores) | about 30 s, cold | 34 s (built second, so some dependencies were shared) |
| Release build, OpenBSD 8.0 arm64 VM (8 vCPU) | 3 min 51 s, builds clean | 3 min 11 s, builds clean |
| Needs a GL driver at run time | no | yes: on a machine without a GPU that means Mesa llvmpipe has to work through EGL |
| Look | retained-mode widgets, themable, good text (cosmic-text) | immediate mode, "tool" look, harder to make polished |

`wgpu` (iced's default renderer) was not considered: no GPU on the target.

Not built, with the reason:

* **relm4 / GTK4 + libadwaita.** Would look native on a GNOME desktop, and
  OpenBSD has `gtk4` and `libadwaita` packages. But it needs those system
  libraries on every machine (hundreds of MB), macOS would need Homebrew GTK
  and does not look native there either, and it would not look like the dark
  Omarchy/Hyprland desktop without custom CSS. Criterion 1 and 3 lose.
* **Slint.** Has a software renderer and looks good, but is licensed
  GPL-3.0, royalty-free (with attribution) or commercial: not permissive,
  and the royalty-free terms have conditions. Prefers not.

## Why iced

* The only one of the two that needs nothing from the system but a Wayland,
  X11 or macOS window: no OpenGL, no portal, no GTK. That is what "software
  rendering only, no GPU" asks for, and it is the same code path on all three
  systems.
* Everything the app needs is in the box: scrollable, text input, multi-line
  editor, checkbox, progress bar, pick list, canvas (used to draw the icons),
  wrapping rows (the device grid), modal layering, subscriptions for the
  engine's events, system-theme detection.
* Window screenshots can be taken by the app itself
  (`window::screenshot`), which is how the pictures in this repository are made
  on a machine where no screen-recording permission exists.
* Cost: iced 0.14 is pre-1.0 and its API still moves. On Linux and OpenBSD
  `winit` has no drag and drop on Wayland, so the app has its own file
  browser; and on OpenBSD iced does not pass an application id to the
  compositor (see the README, known gaps).

## Screenshots of the spike

`docs/spike-iced.png`, taken on macOS.
