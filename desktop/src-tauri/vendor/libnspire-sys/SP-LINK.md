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

**What changed** (libnspire/src/cx2.cpp and init.c):

- `readPacket` takes a timeout, still 60 s by default.
- `assureReady` (the handshake) waits about 18 s in all, 1.5 s a read (up to 20
  reads). The calculator sends its address request when plugged in, when nothing
  is reading yet on Windows, and repeats it about every 15 s until answered (seen
  in SP-Link's log, 2026-12-05): 18 s catches a repeat. A first try of 6 s often
  fell between repeats. When none comes, opening fails and SP-Link says to unplug
  the calculator and plug it back in.

- `nspire_init` (init.c), for the original CX, waits for the calculator's address
  request with two reads of 10 s instead of one, so a request repeated after one
  that went unheard on Windows is still caught.

- `nspire_file_move` and `nspire_file_copy` (services/file.c) return what the
  calculator replied when it refuses, as `-(0x10000 | reply)`, instead of
  `-NSPIRE_ERR_INVALID` for any reply; vendor/libnspire reads it as
  `Error::Refused(reply)`.

Everything else is crates.io's 0.3.4.
