# localsend-gui

A small desktop app for [LocalSend](https://localsend.org): send files, folders
and text to phones and computers on your own network, and receive them. One
window, no account, no cloud, no telemetry.

It speaks LocalSend protocol v2 and is compatible with the official LocalSend
apps. The engine is the official LocalSend Rust core (the `localsend` crate in
[localsend/localsend](https://github.com/localsend/localsend), `packages/core`,
the library the official `localsend-cli` is built on), used as a pinned git
dependency (`v1.19.1`). This app is the window around it.

Runs on **OpenBSD**, **Linux** and **macOS**. It draws with a software
renderer ([iced](https://iced.rs) + tiny-skia), so it needs no GPU and no
OpenGL, and works on a machine with only Mesa's software rasteriser or none at
all.

![Main window](docs/shot-main.png)

| | |
|---|---|
| ![An incoming request](docs/shot-request.png) | ![Settings](docs/shot-settings.png) |
| ![The file browser](docs/shot-picker.png) | ![Light theme](docs/shot-light.png) |

(The screenshots use made-up devices; `LOCALSEND_GUI_DEMO=main` and friends
produce them, see "Development".)

## Why

The official LocalSend app is written in Flutter, and Flutter does not run on
OpenBSD. This is a small native Rust program on LocalSend's own Rust core
instead, so it runs on OpenBSD, Linux and macOS, draws everything on the CPU
with a software renderer, and needs no GPU. It was made for
[OmakaseBSD](https://omakasebsd.org), an opinionated OpenBSD desktop
distribution, which needed a way to move files to and from phones and other
computers.

Compared with the official LocalSend 1.19.0 on one Mac (Apple M2 Max, macOS
27.2), measured on 15 December 2026:

| | localsend-gui 0.1.0 | official LocalSend 1.19.0 |
|---|---|---|
| Installed size of the app | 17 MB (universal, arm64 and x86_64 in one binary; the arm64 binary alone is 8.3 MB) | 145 MB |
| Memory (RSS) 5 s after the window appeared | 101 to 103 MB | 153 to 155 MB |
| Start until a window is on screen | 0.40 to 0.89 s | 0.57 to 0.75 s |

How: three runs of each, started with `open`, a script polled the window list
for a new window of that application and then read the resident set size
(`ps`) five seconds later. Start-up time is about the same; the difference is
in size and memory. The official app's download size was not measured.
These numbers are from macOS only; nothing was measured on OpenBSD or Linux.

## Install

Download from the [latest release](https://github.com/jooray/localsend-rs-gui/releases/latest).
`SHA256SUMS` lists the checksum of every file.

| System | File |
|---|---|
| macOS 11 or newer, Apple silicon and Intel | `localsend-gui-0.1.2-macos-universal.dmg` |
| Linux x86_64 | `localsend-gui-0.1.2-linux-x86_64.tar.gz` |
| Linux aarch64 | `localsend-gui-0.1.2-linux-aarch64.tar.gz` |
| OpenBSD 8.0 amd64 | `localsend-gui-0.1.2-openbsd-amd64.tar.gz` |
| OpenBSD 8.0 arm64 | `localsend-gui-0.1.1-openbsd-arm64.tar.gz` ([release 0.1.1](https://github.com/jooray/localsend-rs-gui/releases/tag/v0.1.1)) |

**macOS.** Open the dmg and drag the app to Applications. The app is signed
ad hoc but not notarized (there is no paid Apple developer account behind
it), so Gatekeeper refuses the first start: right-click the app, choose Open,
then Open again. Or, from a terminal, `xattr -d com.apple.quarantine
/Applications/localsend-gui.app`. macOS asks once to allow access to the
local network; allow it, or no device will show up.

**Linux and OpenBSD.** Unpack the archive; it holds the binary, a `.desktop`
file, the icon and the licences. Put the binary in your `PATH`, for example:

    tar xzf localsend-gui-0.1.2-linux-x86_64.tar.gz
    cd localsend-gui-0.1.2-linux-x86_64
    install -m 755 localsend-gui ~/.local/bin/
    install -m 644 io.github.jooray.localsend-gui.desktop ~/.local/share/applications/
    install -m 644 localsend-gui.png ~/.local/share/icons/io.github.jooray.localsend-gui.png

It needs a Wayland or X11 session and `libxkbcommon` (on OpenBSD
`pkg_add libxkbcommon`; a desktop usually has it). The Linux builds were
built and started with `--version` by CI; the window itself was run on
macOS and OpenBSD/arm64 only.

## What it does

* **Finds devices** by multicast announcements, by scanning the local /24
  subnets, and by IP address typed in by hand. Phone, computer, browser,
  command-line and server devices get their own icon.
* **Sends** files, folders and text. Choose them in the app's own file
  browser, drop them on the window (macOS, X11), paste the clipboard, or pass
  them on the command line. Then click a device. Progress per transfer, and a
  Cancel button.
* **Receives** all the time while the app runs. An incoming request shows who
  is sending and what, with Accept and Decline. Files are saved to the folder
  you choose (default `~/Downloads`), folders keep their structure, nothing
  is ever overwritten. Text arrives as a message you can copy.
* **Trusted devices**: tick "Always accept from this device" once and that
  device's transfers are accepted without asking. Trust is bound to the
  device's TLS certificate, so it cannot be claimed by a stranger.
* **PIN**: require a PIN from senders; the app also asks for a PIN when the
  device it sends to wants one.
* **Settings**: device name, download folder, port, HTTPS on/off, PIN,
  trusted devices, theme (follows the system when the system says so,
  otherwise dark).

### Command line

    localsend-gui [--receive] [FILES...]

`localsend-gui photo.jpg notes/` opens the window with those items ready; click
a device to send. `localsend-gui --receive` opens in receive mode. Both are
meant for a desktop menu or a file manager's "Open with"
([`packaging/io.github.jooray.localsend-gui.desktop`](packaging/io.github.jooray.localsend-gui.desktop) has an
entry with a "Receive files" action). `--alias`, `--port`, `--download` and
`--config-dir` apply for one run; `--config-dir` lets a second instance run
beside the first.

### Keyboard

| Key | Action |
|---|---|
| `1`..`9` | send to the n-th device (or choose files first) |
| Ctrl/Cmd+O | choose files and folders |
| Ctrl/Cmd+V | use the clipboard text |
| Ctrl/Cmd+R | scan again |
| Ctrl/Cmd+, | settings |
| Enter / Esc | accept / decline an incoming request |
| Esc | close the current screen |

## Build

You need a Rust toolchain (1.88 or newer). Binaries land in `target/release`.

### macOS

    cargo build --release
    target/release/localsend-gui

The first build fetches the LocalSend repository through cargo's git support;
that checkout includes the large Flutter submodule of the upstream repo, so
expect a few hundred MB of downloads once.

### Linux

    cargo build --release

At run time the app loads `libxkbcommon` and talks to Wayland or X11 itself
(no GTK, no GL). Install your distribution's `libxkbcommon` package if it is
not there already.

### OpenBSD

    pkg_add rust
    scripts/openbsd-core.sh      # once: fetches the core, applies a one-line fix
    cargo build --release

The core calls `socket2::TcpKeepalive::with_interval`, which does not exist on
OpenBSD, so the core does not compile there as released. `scripts/openbsd-core.sh`
downloads the release tarball of the core, applies
[`patches/0001-core-openbsd-tcp-keepalive.patch`](patches/0001-core-openbsd-tcp-keepalive.patch)
(gate that single call with `#[cfg(not(target_os = "openbsd"))]`) and points
cargo at the result with a `[patch]` in `.cargo/config.toml`. It is a good
upstream fix; with it released this script goes away. The tarball route also
avoids needing `git` on the machine.

Run it under a Wayland compositor (it needs `libxkbcommon`, which Hyprland
brings along).

## Protocol, network and firewall

LocalSend is a plain LAN protocol: devices announce themselves by UDP
multicast (`224.0.0.167` and `ff02::167`, port **53317**), and talk HTTPS
(self-signed certificates, pinned by SHA-256 fingerprint) on port **53317**
(TCP). The app opens nothing else and contacts nothing outside your local
network: no accounts, no servers, no analytics. (WebRTC "internet" mode of the
official apps is not built in.)

If devices do not see each other, allow **53317/tcp and 53317/udp** in the
firewall. On OpenBSD, in `pf.conf`:

    pass in proto tcp to port 53317
    pass in proto udp to port 53317

Some networks (guest Wi-Fi, certain routers) drop multicast. The app then
finds devices by scanning the /24 of each of your addresses; or add the
device's IP address by hand.

Settings and the device identity (a certificate; its fingerprint is what other
devices pair with) live in `~/.config/localsend-gui/` (or
`~/Library/Application Support/localsend-gui/` on macOS).

## Development

    cargo test                          # unit tests and the two-engine transfer tests
    cargo run --example interop         # manual check against an official app on this machine

`tests/transfer.rs` starts two engines in one process on loopback ports and
transfers a 3 MB file, a folder tree and text over HTTPS and over plain HTTP,
and tests decline, PIN, trusted devices and cancelling; it compares every
received byte. Multicast is off in the tests so nothing touches the LAN.

Screenshots (any platform, no screen-recording permission needed: the app
renders itself):

    LOCALSEND_GUI_DEMO=main LOCALSEND_GUI_SIZE=760x900 \
    LOCALSEND_GUI_SCREENSHOT=docs/shot-main.png cargo run --release

Demo scenarios: `main request settings picker text receive light empty staged`.

Layout: `src/engine.rs` is everything that talks LocalSend (discovery, the
listener, sending, receiving) behind a small API that emits events;
`src/gui/` is the window; `docs/toolkit.md` records why iced.

The window's application id (`io.github.jooray.localsend-gui`, the Wayland app
id and X11 class, matching the `.desktop` file) is set by iced only on Linux.
`third_party/` holds copies of the two iced crates involved, `iced_core` and
`iced_winit`, with that one `cfg` widened to FreeBSD, NetBSD, OpenBSD and
DragonFly, so a compositor on OpenBSD can match window rules and the icon.
Cargo uses them through `[patch.crates-io]`; see `third_party/README.md`. The
change could go upstream to iced, after which the copies can be dropped.

## Known gaps

* Drag and drop onto the window does not work on Wayland (winit has none);
  use the file browser or the command line there.
* The macOS app is not notarized; see Install.
* "Share via link" and the browser upload page of the core are not built in.
* No desktop notification for an incoming request: the request appears in
  the window.
* A device that leaves the network stays in the list until the app restarts.
* Pairing is one-sided trust ("accept without asking"); there is no mutual
  pairing handshake, the protocol has none in v2.

## Support

If it is useful to you, you can
[support the project](https://hackyourself.io/support/s/localsend-gui?ref=web).
The same link is under Settings in the app; it opens in your browser, the app
itself makes no request.

## Licence

MIT OR Apache-2.0, at your option; see `LICENSE-MIT`, `LICENSE-APACHE` and
`NOTICE`. The LocalSend core is Apache-2.0; the Inter typeface is under the SIL
Open Font License. This project is independent of, and not endorsed by, the
LocalSend project.
