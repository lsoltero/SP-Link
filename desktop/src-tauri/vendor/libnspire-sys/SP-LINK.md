# libnspire-sys 0.3.4, patched for SP-Link

This is the `libnspire-sys` crate 0.3.4 (libnspire, the TI-Nspire link library,
GPL-3.0, see libnspire/COPYING), which the `libnspire` crate uses. Cargo uses it
through `[patch.crates-io]` in ../../Cargo.toml.

**Why:** a CX II starts the link's handshake itself (an address request) when its
USB link comes up. libnspire resets the link when it opens a calculator
(`usb_get_device` in libnspire/src/usb.c). That works on macOS, but on Windows
with Microsoft's WinUSB driver libusb cannot reset a device (libusb 1.0.23's
`winusbx_reset_device` only resets pipes, and libnspire calls it before claiming
the interface). So a CX II still connected to an earlier session, such as an
SP-Link that was quit, never starts the handshake, and libnspire waited for it
with ten 60-second reads. SP-Link said "not responding" after 20 s while
libnspire held the calculator for over a minute (seen 2026-12-05, Windows 11).

**What changed** (libnspire/src/cx2.cpp only):

- `readPacket` takes a timeout, still 60 s by default.
- `assureReady` (the handshake) waits about 6 s in all, 1.5 s a read. When no
  handshake comes, opening fails in seconds and SP-Link says to unplug the
  calculator and plug it back in, which restarts its link.

Everything else is crates.io's 0.3.4.
