# webview2 0.1.1, patched for SP-Link

This is the `webview2` crate 0.1.1 (https://github.com/sopium/webview2, MIT,
see LICENSE), which wry 0.12 (Tauri 1.0.0-beta.8) uses on Windows. Cargo uses
it through `[patch.crates-io]` in ../../Cargo.toml.

**Why:** SP-Link 1.0.0 crashed at start on Windows (seen on Windows 11 on ARM,
WebView2 158) with an access violation in SP-Link.exe. The crate leaves every
out-value of a WebView2 call uninitialized (`MaybeUninit::uninit()`) and, when
the call reports success, uses it as it is. wry asks every request the window
makes for its body (`WebResourceRequest::get_content`, wry's
webview/webview2/mod.rs); a GET request has none, WebView2 reported success
without writing the pointer, and the crate called AddRef on stack garbage.

**What changed** (src/lib.rs only; diff against the crates.io 0.1.1 to see it):

- Every out-value starts zeroed (`MaybeUninit::zeroed()`), so a call that
  reports success without writing leaves null or 0. The interface getters
  already turn null into an error (E_FAIL), which wry handles (no body).
  Every type read this way is a number, a C struct or a `repr(u32)` enum
  whose first value is 0.
- Strings a call returns go through `take_co_task_string`: null reads as "",
  and only a real string is freed.
- `create_web_resource_response` returns an error for a null response.

`Cargo.toml` is crates.io's, without the dev-dependencies (they are for the
crate's examples, which are not here).

Drop this copy when SP-Link moves to Tauri 1.x or later, whose wry uses
Microsoft's webview2-com bindings instead.
