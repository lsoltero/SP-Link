//! The Windows driver for a TI-Nspire that needs one.
//!
//! On Windows an original CX (and a CX II on a PC with TI's software) is bound to TI's own
//! driver, or to none, and libusb cannot use either, so SP-Link cannot open it
//! (cmd::add_device marks it `needs_drivers`).
//!
//! `install_driver` gives the calculator Microsoft's generic WinUSB driver, the "WinUsb Device"
//! of C:\Windows\INF\winusb.inf: part of Windows, signed by Microsoft, so no policy rejects it
//! (SP-Link 1.0.0 used libwdi, whose self-signed driver Windows 11 refused). It is what Device
//! Manager's Update driver > Let me pick > Universal Serial Bus devices > WinUsb Device does,
//! done by winusb.ps1 in Windows' own PowerShell, as administrator (one Windows prompt).
//! TI's driver stays on the PC.
//!
//! While the calculator uses WinUSB, TI's own software cannot see it. `restore_ti_driver`
//! removes the calculator's device entry so that Windows picks its best driver again: TI's, if
//! it is on the PC. If Windows ever moves the calculator back to TI's driver by itself, SP-Link
//! shows "Driver required" again and Install driver switches it again.
//!
//! On macOS and Linux none of this is needed: the commands only say so.

use tauri::{Runtime, Window};

use crate::cmd::DevId;
use crate::SerializedError;

/// Whether Windows itself runs on an ARM processor (false elsewhere). For the log.
pub fn windows_on_arm() -> bool {
  imp::windows_on_arm()
}

/// Whether switching this calculator back to TI's driver means anything: TI's driver for it is
/// on the PC, or SP-Link 1.0.0 left a libwdi package for it.
#[tauri::command(async)]
pub fn driver_installed(bus_number: u8, address: u8) -> bool {
  product_id(bus_number, address)
    .map(imp::can_restore)
    .unwrap_or(false)
}

/// Give this calculator Microsoft's WinUSB driver. Returns once Windows has installed it.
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

/// Have Windows pick this calculator's best driver again (TI's, if it is on the PC).
#[tauri::command(async)]
pub fn restore_ti_driver<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let pid = product_id(bus_number, address)?;
  let res = imp::restore(pid);
  crate::applog::line(&format!(
    "restore_ti_driver {}:{} PID {:04x}: {}",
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

/// Restart the calculator's USB connection as unplugging it and plugging it back in would
/// (pnputil /restart-device, as administrator): a calculator still connected to an earlier
/// session then starts a new one (vendor/libnspire-sys/SP-LINK.md).
#[tauri::command(async)]
pub fn restart_device<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let pid = product_id(bus_number, address)?;
  let res = imp::restart(pid);
  crate::applog::line(&format!(
    "restart_device {}:{} PID {:04x}: {}",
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

fn product_id(bus_number: u8, address: u8) -> Result<u16, SerializedError> {
  let devices = crate::DEVICES.read().unwrap();
  let dev = devices
    .get(&(bus_number, address))
    .ok_or("The calculator was unplugged.")?;
  Ok(dev.device.device_descriptor()?.product_id())
}

/// The calculator comes back with another driver: drop what SP-Link knew of it, so the next
/// look adds it afresh (perhaps at the same bus and address).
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

  pub fn windows_on_arm() -> bool {
    false
  }

  pub fn can_restore(_pid: u16) -> bool {
    false
  }

  pub fn install(_pid: u16) -> Result<(), SerializedError> {
    Err("Only Windows needs a driver for the calculator.".into())
  }

  pub fn restore(_pid: u16) -> Result<(), SerializedError> {
    Err("Only Windows needs a driver for the calculator.".into())
  }

  pub fn restart(_pid: u16) -> Result<(), SerializedError> {
    Err("Unplug the calculator and plug it back in.".into())
  }
}

#[cfg(windows)]
mod imp {
  use std::os::windows::process::CommandExt;
  use std::path::PathBuf;
  use std::process::Command;

  use libnspire::VID;

  use crate::SerializedError;

  /// No console window for the helper processes.
  const CREATE_NO_WINDOW: u32 = 0x0800_0000;
  /// What libwdi writes at the top of every driver package (its winusb.inf.in), Zadig's too.
  const LIBWDI_MARK: &str = "PETE@AKEO.IE";
  /// Exit code for "the user said No to Windows' administrator prompt" (ERROR_CANCELLED).
  const CANCELLED: i32 = 1223;
  /// Switches the calculator's driver, as administrator: see the script's own notes.
  const WINUSB_PS1: &str = include_str!("winusb.ps1");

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

  /// The driver packages in Windows' store (C:\Windows\INF\oem<N>.inf) for this calculator's
  /// USB ID, as (TI's or anyone's but libwdi's, libwdi's). Reading them needs no administrator.
  fn packages_for(pid: u16) -> (bool, bool) {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let id = format!("VID_{:04X}&PID_{:04X}", VID, pid);
    let (mut other, mut libwdi) = (false, false);
    let entries = match std::fs::read_dir(PathBuf::from(windir).join("INF")) {
      Ok(entries) => entries,
      Err(_) => return (false, false),
    };
    for entry in entries.flatten() {
      let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
      if !(name.starts_with("oem") && name.ends_with(".inf")) {
        continue;
      }
      let text = match std::fs::read(entry.path()) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_ascii_uppercase(),
        Err(_) => continue,
      };
      if text.contains(&id) {
        if text.contains(LIBWDI_MARK) {
          libwdi = true;
        } else {
          other = true;
        }
      }
    }
    (other, libwdi)
  }

  pub fn can_restore(pid: u16) -> bool {
    let (ti, libwdi) = packages_for(pid);
    ti || libwdi
  }

  fn run_script(mode: &str, pid: u16) -> Result<i32, SerializedError> {
    let script = super::compact_script(WINUSB_PS1)
      .replace("__PID__", &format!("{:04X}", pid))
      .replace("__MODE__", mode);
    run_elevated_powershell(&script)
  }

  pub fn install(pid: u16) -> Result<(), SerializedError> {
    let log = "SP-Link's log has the details (%LOCALAPPDATA%\\SP-Link\\sp-link.log).";
    match run_script("install", pid)? {
      0 => Ok(()),
      CANCELLED => {
        Err("The driver was not installed: Windows' administrator prompt was cancelled.".into())
      }
      2 => Err("Windows doesn't see the calculator. Plug it back in and try again.".into()),
      4 => Err(format!("Windows didn't install the driver. {}", log).into()),
      5 => Err(
        "The driver is installed, but the calculator isn't using it yet. Unplug it and plug it \
         back in."
          .into(),
      ),
      code => Err(format!("The driver could not be installed (code {}). {}", code, log).into()),
    }
  }

  pub fn restore(pid: u16) -> Result<(), SerializedError> {
    match run_script("restore", pid)? {
      0 => Ok(()),
      CANCELLED => Err(
        "The driver was not changed: Windows' administrator prompt was cancelled.".into(),
      ),
      code => Err(
        format!(
          "Windows could not switch the driver (code {}). SP-Link's log has the details \
           (%LOCALAPPDATA%\\SP-Link\\sp-link.log).",
          code
        )
        .into(),
      ),
    }
  }

  pub fn restart(pid: u16) -> Result<(), SerializedError> {
    match run_script("restart", pid)? {
      0 => Ok(()),
      CANCELLED => Err(
        "The connection was not restarted: Windows' administrator prompt was cancelled.".into(),
      ),
      2 => Err("Windows doesn't see the calculator. Plug it back in.".into()),
      code => Err(
        format!(
          "Windows could not restart the connection (code {}). Unplug the calculator and plug it \
           back in.",
          code
        )
        .into(),
      ),
    }
  }

  /// Run a PowerShell script as administrator (one Windows prompt) and return its exit code.
  /// The script goes as -EncodedCommand, so no quoting, and execution policies (which apply to
  /// script files) do not stop it.
  ///
  /// powershell.exe is Windows' own. On an ARM PC it can run natively or as x64, and a process
  /// started from SP-Link (x64, emulated there) ran as x64: its SetupAPI then found no WinUSB
  /// model in winusb.inf, which has ARM64 sections only (seen 2026-12-05). So on ARM the outer
  /// PowerShell is started as native ARM64, and the administrator one it starts follows it.
  fn run_elevated_powershell(script: &str) -> Result<i32, SerializedError> {
    let encoded = super::base64_utf16le(script);
    let outer = format!(
      "try {{ $p = Start-Process -FilePath powershell.exe -Verb RunAs -WindowStyle Hidden -Wait \
       -PassThru -ErrorAction Stop -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{}'; \
       exit $p.ExitCode }} catch {{ exit {} }}",
      encoded, CANCELLED
    );
    if windows_on_arm() {
      match native::run_arm64_powershell(&outer) {
        Ok(code) => return Ok(code),
        Err(e) => crate::applog::line(&format!(
          "could not start PowerShell as native ARM64 ({}): starting it as SP-Link is",
          e
        )),
      }
    }
    let status = Command::new("powershell.exe")
      .args(&["-NoProfile", "-NonInteractive", "-Command", &outer])
      .creation_flags(CREATE_NO_WINDOW)
      .status()?;
    Ok(status.code().unwrap_or(-1))
  }

  /// Starting a process as native ARM64 from x64 SP-Link (Windows 11 on ARM).
  mod native {
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;

    use winapi::shared::minwindef::{DWORD, FALSE};
    use winapi::um::handleapi::CloseHandle;
    use winapi::um::processthreadsapi::{
      CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
      InitializeProcThreadAttributeList, UpdateProcThreadAttribute, LPPROC_THREAD_ATTRIBUTE_LIST,
      PROCESS_INFORMATION,
    };
    use winapi::um::synchapi::WaitForSingleObject;
    use winapi::um::winbase::{
      CREATE_NO_WINDOW, EXTENDED_STARTUPINFO_PRESENT, INFINITE, STARTUPINFOEXW,
    };
    use winapi::um::winnt::IMAGE_FILE_MACHINE_ARM64;

    /// ProcThreadAttributeValue(25, FALSE, TRUE, FALSE): the machine type to run a process as
    /// (Windows 11). Not in winapi 0.3.
    const PROC_THREAD_ATTRIBUTE_MACHINE_TYPE: usize = 0x0002_0019;

    fn wide(s: &str) -> Vec<u16> {
      std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    /// Run Windows' PowerShell as native ARM64 with `-Command <script>`, wait, and return its
    /// exit code. `script` must not contain a double quote.
    pub fn run_arm64_powershell(script: &str) -> Result<i32, String> {
      if script.contains('"') {
        return Err("the script has a double quote".into());
      }
      let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
      let exe = format!("{}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", root);
      let app = wide(&exe);
      let mut cmdline = wide(&format!(
        "\"{}\" -NoProfile -NonInteractive -Command \"{}\"",
        exe, script
      ));
      unsafe {
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
        // usize-aligned, as the list holds pointers.
        let mut list_buf = vec![0usize; (size + size_of::<usize>() - 1) / size_of::<usize>()];
        let list = list_buf.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        if InitializeProcThreadAttributeList(list, 1, 0, &mut size) == FALSE {
          return Err(format!("InitializeProcThreadAttributeList: {}", std::io::Error::last_os_error()));
        }
        let mut machine: u16 = IMAGE_FILE_MACHINE_ARM64;
        let res = (|| {
          if UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_MACHINE_TYPE,
            &mut machine as *mut u16 as *mut _,
            size_of::<u16>(),
            null_mut(),
            null_mut(),
          ) == FALSE
          {
            return Err(format!("UpdateProcThreadAttribute: {}", std::io::Error::last_os_error()));
          }
          let mut si: STARTUPINFOEXW = zeroed();
          si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as DWORD;
          si.lpAttributeList = list;
          let mut pi: PROCESS_INFORMATION = zeroed();
          if CreateProcessW(
            app.as_ptr(),
            cmdline.as_mut_ptr(),
            null_mut(),
            null_mut(),
            FALSE,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            null_mut(),
            null_mut(),
            &mut si.StartupInfo,
            &mut pi,
          ) == FALSE
          {
            return Err(format!("CreateProcessW: {}", std::io::Error::last_os_error()));
          }
          WaitForSingleObject(pi.hProcess, INFINITE);
          let mut code: DWORD = 0;
          GetExitCodeProcess(pi.hProcess, &mut code);
          CloseHandle(pi.hThread);
          CloseHandle(pi.hProcess);
          Ok(code as i32)
        })();
        DeleteProcThreadAttributeList(list);
        res
      }
    }
  }
}

/// A PowerShell script without its comment lines and indentation, to keep -EncodedCommand (the
/// script as UTF-16 base64, on a command line) well inside Windows' 32767-character limit. Only whole
/// comment lines go (PowerShell `#`, C# `//`), so code is unchanged.
#[cfg_attr(not(windows), allow(dead_code))]
fn compact_script(script: &str) -> String {
  script
    .lines()
    .map(str::trim)
    .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//"))
    .collect::<Vec<_>>()
    .join("\n")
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

  #[test]
  fn winusb_script_fits_a_command_line() {
    let script = super::compact_script(include_str!("winusb.ps1"));
    assert!(!script.contains("are filled in first"));
    assert!(script.contains("$mode = '__MODE__'"));
    assert!(script.contains("public static string Install("));
    // Each command line (the outer PowerShell's, and the administrator one Start-Process
    // starts) holds the encoded script once, plus a few hundred characters: Windows allows
    // 32767. Keep well clear of it (20012 when written).
    let encoded = super::base64_utf16le(&script).len();
    assert!(encoded < 24_000, "{} characters encoded", encoded);
  }
}
