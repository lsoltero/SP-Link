# libnspire 0.2.3, patched for SP-Link

The `libnspire` crate 0.2.3 (the Rust wrapper of libnspire, GPL-3.0), used
through `[patch.crates-io]` in ../../Cargo.toml.

**Why:** libnspire's C functions return `-NSPIRE_ERR_*`, negative numbers, but
`err()` (src/error.rs) compared them with the positive `NSPIRE_ERR_*` values, so
every one fell through to libusb's error table, which is negative too. A move
the calculator refused (-NSPIRE_ERR_INVALID, -3) read as LIBUSB_ERROR_ACCESS,
"Access denied (insufficient permissions)", and a calculator that didn't start
its connection (-NSPIRE_ERR_BUSY, -8) as LIBUSB_ERROR_OVERFLOW, "LibUSB error"
(seen 2026-12-05).

**What changed:**

- `err()` takes a negative code within `NSPIRE_ERR_*`'s range as
that `NSPIRE_ERR_*`. libnspire turns libusb's own errors into `NSPIRE_ERR_*`
itself (`usb_xfer`), so no libusb code is lost.
- A move or copy the calculator refuses comes back from vendor/libnspire-sys as
  `-(0x10000 | reply)`, and `err()` makes it `Error::Refused(reply)`, so SP-Link
  can say what the calculator answered (it was `Invalid` for any answer).

Everything else is crates.io's 0.2.3; `Cargo.toml` is crates.io's without the
dev-dependencies.
