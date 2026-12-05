//! The Windows driver for the original TI-Nspire CX.
//!
//! On Windows an original CX is bound to TI's own driver, which libusb cannot use, so SP-Link
//! cannot open it (cmd::add_device marks it `needs_drivers`). The CX II needs no driver.
//!
//! `install_driver` installs Microsoft's WinUSB driver for the calculator, as Zadig does, with
//! Zadig's own engine: wdi-simple.exe from libwdi (LGPL-3.0, https://github.com/pbatard/libwdi),
//! which the Windows build puts beside SP-Link.exe. libwdi writes a driver package for the
//! calculator's USB ID, signs it with a certificate it makes for that install (and whose private
//! key it then destroys), and asks Windows for an administrator's permission to install it.
//!
//! While WinUSB is installed, TI's own software cannot see the calculator. `restore_ti_driver`
//! removes the package again (pnputil, with an administrator's permission), and Windows goes
//! back to TI's driver if it is installed.
//!
//! On macOS and Linux none of this is needed: the commands only say so.

use tauri::{Runtime, Window};

use crate::cmd::DevId;
use crate::SerializedError;

/// Whether Windows itself runs on an ARM processor (false elsewhere).
pub fn windows_on_arm() -> bool {
  imp::windows_on_arm()
}

/// Whether a libwdi WinUSB driver (SP-Link's or Zadig's) is installed for the original CX.
#[tauri::command(async)]
pub fn driver_installed() -> bool {
  imp::installed_infs().map(|infs| !infs.is_empty()).unwrap_or(false)
}

/// Install the WinUSB driver for this calculator. Returns once Windows has installed it.
#[tauri::command(async)]
pub fn install_driver<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let pid = product_id(bus_number, address)?;
  let res = imp::install(pid);
  crate::applog::line(&format!(
    "install_driver {}:{} PID {:04x}: {}",
    bus_number,
    address,
    pid,
    match &res {
      Ok(()) => "ok".to_string(),
      Err(e) => format!("failed ({})", e.0),
    }
  ));
  res?;
  forget(&window, bus_number, address);
  Ok(())
}

/// Remove the WinUSB driver, so that Windows uses TI's driver for the CX again.
#[tauri::command(async)]
pub fn restore_ti_driver<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let res = imp::restore();
  crate::applog::line(&format!(
    "restore_ti_driver {}:{}: {}",
    bus_number,
    address,
    match &res {
      Ok(()) => "ok".to_string(),
      Err(e) => format!("failed ({})", e.0),
    }
  ));
  res?;
  forget(&window, bus_number, address);
  Ok(())
}

fn product_id(bus_number: u8, address: u8) -> Result<u16, SerializedError> {
  let devices = crate::DEVICES.read().unwrap();
  let dev = devices
    .get(&(bus_number, address))
    .ok_or("The calculator was unplugged.")?;
  Ok(dev.device.device_descriptor()?.product_id())
}

/// The calculator comes back with another driver: drop what SP-Link knew of it, so the next
/// enumerate adds it afresh (perhaps at the same bus and address).
fn forget<R: Runtime>(window: &Window<R>, bus_number: u8, address: u8) {
  crate::DEVICES.write().unwrap().remove(&(bus_number, address));
  if let Err(msg) = window.emit(
    "removeDevice",
    DevId {
      bus_number,
      address,
    },
  ) {
    eprintln!("{}", msg);
  }
}

#[cfg(not(windows))]
mod imp {
  use crate::SerializedError;

  pub fn installed_infs() -> Result<Vec<String>, SerializedError> {
    Ok(Vec::new())
  }

  pub fn windows_on_arm() -> bool {
    false
  }

  pub fn install(_pid: u16) -> Result<(), SerializedError> {
    Err("Only Windows needs a driver for the calculator.".into())
  }

  pub fn restore() -> Result<(), SerializedError> {
    Err("Only Windows needs a driver for the calculator.".into())
  }
}

#[cfg(windows)]
mod imp {
  use std::os::windows::process::CommandExt;
  use std::path::PathBuf;
  use std::process::Command;

  use libnspire::{PID, VID};

  use crate::SerializedError;

  /// No console window for the helper processes.
  const CREATE_NO_WINDOW: u32 = 0x0800_0000;
  /// What libwdi writes at the top of every driver package (its winusb.inf.in), Zadig's too.
  const LIBWDI_MARK: &str = "pete@akeo.ie";
  /// Exit code for "the user said No to Windows' administrator prompt" (ERROR_CANCELLED).
  const CANCELLED: i32 = 1223;

  fn hardware_id(pid: u16) -> String {
    format!("VID_{:04X}&PID_{:04X}", VID, pid)
  }

  /// The installed copies (C:\Windows\INF\oem<N>.inf) of libwdi's driver packages for the
  /// original CX. Reading them needs no administrator.
  pub fn installed_infs() -> Result<Vec<String>, SerializedError> {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let id = hardware_id(PID).to_ascii_uppercase();
    let mut infs = Vec::new();
    for entry in std::fs::read_dir(PathBuf::from(windir).join("INF"))? {
      let entry = entry?;
      let name = entry.file_name().to_string_lossy().to_string();
      let lower = name.to_ascii_lowercase();
      if !(lower.starts_with("oem") && lower.ends_with(".inf")) {
        continue;
      }
      let text = match std::fs::read(entry.path()) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_ascii_uppercase(),
        Err(_) => continue,
      };
      if text.contains(&LIBWDI_MARK.to_ascii_uppercase()) && text.contains(&id) {
        infs.push(name);
      }
    }
    infs.sort();
    Ok(infs)
  }

  /// wdi-simple, beside SP-Link.exe. This Tauri's MSI installs a sidecar under its build name,
  /// with the target triple; later Tauris drop the triple.
  fn wdi_simple() -> Result<PathBuf, SerializedError> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or("SP-Link could not find its own folder.")?;
    ["wdi-simple-x86_64-pc-windows-msvc.exe", "wdi-simple.exe"]
      .iter()
      .map(|name| dir.join(name))
      .find(|path| path.is_file())
      .ok_or_else(|| {
        "This copy of SP-Link has no driver installer (wdi-simple). Install SP-Link again from \
         its installer."
          .into()
      })
  }

  /// Whether Windows itself runs on an ARM processor. SP-Link is an x64 program, which Windows on
  /// ARM runs emulated and tells it is on AMD64, so ask the registry for the machine's own
  /// processor rather than reading this process's environment.
  pub fn windows_on_arm() -> bool {
    Command::new("reg")
      .args(&[
        "query",
        r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        "/v",
        "PROCESSOR_ARCHITECTURE",
      ])
      .creation_flags(CREATE_NO_WINDOW)
      .output()
      .map(|out| String::from_utf8_lossy(&out.stdout).to_ascii_uppercase().contains("ARM64"))
      .unwrap_or(false)
  }

  pub fn install(pid: u16) -> Result<(), SerializedError> {
    // The driver package libwdi makes is signed with its own certificate, which Windows on ARM
    // does not accept (it wants Microsoft's signature), and SP-Link's wdi-simple is built
    // without libwdi's ARM part.
    if windows_on_arm() {
      return Err(
        "SP-Link can't install this driver on Windows on ARM: this PC has an ARM processor. \
         To use this TI-Nspire CX with SP-Link, use a Windows PC with an Intel or AMD \
         processor, or a Mac. (A TI-Nspire CX II needs no driver and works here.)"
          .into(),
      );
    }
    let exe = wdi_simple()?;
    let dir = std::env::temp_dir().join("SP-Link-driver");
    let _ = std::fs::remove_dir_all(&dir);
    let name = if pid == PID { "TI-Nspire CX" } else { "TI-Nspire" };
    let out = Command::new(&exe)
      .args(&["--name", name])
      .args(&["--manufacturer", "Texas Instruments"])
      .arg("--vid")
      .arg(format!("0x{:04X}", VID))
      .arg("--pid")
      .arg(format!("0x{:04X}", pid))
      // WinUSB
      .args(&["--type", "0"])
      .args(&["--inf", "ti_nspire_winusb.inf"])
      .arg("--dest")
      .arg(&dir)
      // Wait up to two minutes for any installation Windows is already doing.
      .args(&["--timeout", "120000"])
      .creation_flags(CREATE_NO_WINDOW)
      .output()?;
    let _ = std::fs::remove_dir_all(&dir);
    let code = out.status.code().unwrap_or(-99);
    if code == 0 {
      return Ok(());
    }
    let log = format!(
      "{}{}",
      String::from_utf8_lossy(&out.stdout),
      String::from_utf8_lossy(&out.stderr)
    );
    let log = log.trim();
    crate::applog::line(&format!("wdi-simple exited with {}:\n{}", code, log));
    // libwdi.h's enum wdi_error.
    let why = match code {
      -14 => "The driver was not installed: Windows' administrator prompt was cancelled.".to_string(),
      -15 => "Windows needs an administrator's permission to install the driver.".to_string(),
      -9 | -7 => "Windows is busy installing another driver. Try again in a minute.".to_string(),
      -4 => "The calculator was unplugged. Plug it back in and try again.".to_string(),
      _ => format!(
        "The driver could not be installed (libwdi error {}).{}{}",
        code,
        if log.is_empty() { "" } else { "\n\n" },
        log
      ),
    };
    Err(why.into())
  }

  pub fn restore() -> Result<(), SerializedError> {
    let infs = installed_infs()?;
    if infs.is_empty() {
      return Err("SP-Link's driver is not installed, so Windows already uses TI's driver.".into());
    }
    // Run elevated: remove each package from the devices using it and from the driver store,
    // then have Windows look for drivers again (and find TI's, if it is installed).
    // pnputil: 0 is success, 3010 success but restart needed.
    let names: Vec<String> = infs.iter().map(|i| format!("'{}'", i)).collect();
    let script = format!(
      "$rc = 0; foreach ($i in @({})) {{ pnputil /delete-driver $i /uninstall /force | Out-Null; \
       if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne 3010) {{ $rc = $LASTEXITCODE }} }}; \
       pnputil /scan-devices | Out-Null; exit $rc",
      names.join(",")
    );
    let code = run_elevated_powershell(&script)?;
    match code {
      0 => Ok(()),
      CANCELLED => Err("The driver was not removed: Windows' administrator prompt was cancelled.".into()),
      _ => Err(format!("Windows could not remove the driver (pnputil error {}).", code).into()),
    }
  }

  /// Run a PowerShell script as administrator (one Windows prompt) and return its exit code.
  /// The script goes as -EncodedCommand, so no quoting, and execution policies (which apply to
  /// script files) do not stop it.
  fn run_elevated_powershell(script: &str) -> Result<i32, SerializedError> {
    let encoded = super::base64_utf16le(script);
    let outer = format!(
      "try {{ $p = Start-Process -FilePath powershell.exe -Verb RunAs -WindowStyle Hidden -Wait \
       -PassThru -ErrorAction Stop -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{}'; \
       exit $p.ExitCode }} catch {{ exit {} }}",
      encoded, CANCELLED
    );
    let status = Command::new("powershell.exe")
      .args(&["-NoProfile", "-NonInteractive", "-Command", &outer])
      .creation_flags(CREATE_NO_WINDOW)
      .status()?;
    Ok(status.code().unwrap_or(-1))
  }
}

/// Base64 of the UTF-16LE text, what powershell -EncodedCommand takes.
#[cfg_attr(not(windows), allow(dead_code))]
fn base64_utf16le(s: &str) -> String {
  const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  let bytes: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
  let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
  for chunk in bytes.chunks(3) {
    let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
    let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
    for i in 0..4 {
      if i <= chunk.len() {
        out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
      } else {
        out.push('=');
      }
    }
  }
  out
}

#[cfg(test)]
mod tests {
  #[test]
  fn base64_utf16le() {
    // PowerShell: [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes('exit 3'))
    assert_eq!(super::base64_utf16le("exit 3"), "ZQB4AGkAdAAgADMA");
    assert_eq!(super::base64_utf16le("a"), "YQA=");
    assert_eq!(super::base64_utf16le("ab"), "YQBiAA==");
  }
}
