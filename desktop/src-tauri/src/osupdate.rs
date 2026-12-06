//! The TI-Nspire OS that SP-Link installs on each model, and its download from TI.
//!
//! A calculator reports the OS file type it accepts (libnspire's `os_extension`), and that picks
//! the file here: it tells the CX from the CX CAS, which share a USB product ID, and it can never
//! match a CX II OS to a CX.

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;
use tauri::{Runtime, Window};

use crate::SerializedError;

struct OsTarget {
  /// The OS file type the calculator accepts, as libnspire reports it.
  extension: &'static str,
  model: &'static str,
  version: [u16; 4],
  file: &'static str,
  url: &'static str,
  /// TI's page for the file, with its licence.
  page: &'static str,
}

/// The newest OS TI offers for each model (checked 2026-12-04).
const TARGETS: &[OsTarget] = &[
  OsTarget {
    extension: ".tco",
    model: "TI-Nspire CX",
    version: [4, 5, 5, 79],
    file: "TI-NspireCX-4.5.5.79.tco",
    url: "https://education.ti.com/download/en/ed-tech/E7EE7A44207B41069B05C45A8149A7F9/2ACBF77660BB4D4B88B541A91D9E8F85/TI-NspireCX-4.5.5.79.tco",
    page: "https://education.ti.com/software/details/en/E7EE7A44207B41069B05C45A8149A7F9/ti-nspirecx_os",
  },
  OsTarget {
    extension: ".tcc",
    model: "TI-Nspire CX CAS",
    version: [4, 5, 5, 79],
    file: "TI-NspireCXCAS-4.5.5.79.tcc",
    url: "https://education.ti.com/download/en/ed-tech/0607F21D07B14ACB9EE85E57A9C30EDA/78E67A3470ED4AC2B3D5A59028C07BDB/TI-NspireCXCAS-4.5.5.79.tcc",
    page: "https://education.ti.com/software/details/en/0607F21D07B14ACB9EE85E57A9C30EDA/ti-nspirecxcas_os",
  },
  OsTarget {
    extension: ".tco2",
    model: "TI-Nspire CX II",
    version: [6, 4, 0, 74],
    file: "TI-NspireCXII-6.4.0.74.tco2",
    url: "https://education.ti.com/download/en/ed-tech/2726D6FC251C40648FDEE5AFABED3B95/D9DE6B98F10445EAA47524786C012F0A/TI-NspireCXII-6.4.0.74.tco2",
    page: "https://education.ti.com/en/software/details/en/2726D6FC251C40648FDEE5AFABED3B95/TI-NspireCXII_OS",
  },
  OsTarget {
    extension: ".tcc2",
    model: "TI-Nspire CX II CAS",
    version: [6, 4, 0, 74],
    file: "TI-NspireCXIICAS-6.4.0.74.tcc2",
    url: "https://education.ti.com/download/en/ed-tech/8CBC7A5F94D447B39E7C8C7F8178DB28/6BB1D0B0556744EC97489A4D6F3C07A7/TI-NspireCXIICAS-6.4.0.74.tcc2",
    page: "https://education.ti.com/en/software/details/en/8CBC7A5F94D447B39E7C8C7F8178DB28/TI-NspireCXIICAS_OS",
  },
];

fn find(os_extension: &str) -> Option<&'static OsTarget> {
  TARGETS
    .iter()
    .find(|t| t.extension.eq_ignore_ascii_case(os_extension.trim()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsTargetInfo {
  model: &'static str,
  major: u16,
  minor: u16,
  patch: u16,
  build: u16,
  file: &'static str,
  page: &'static str,
  /// Offer it even to a calculator that has it: for testing the update.
  force: bool,
}

/// SP_LINK_FORCE_OS_UPDATE in the environment: offer the OS update to a calculator that is up to
/// date too (TI-Nspire and TI-89), for testing it.
pub(crate) fn force_os_update() -> bool {
  std::env::var_os("SP_LINK_FORCE_OS_UPDATE").is_some()
}

#[derive(Serialize, Clone)]
struct DownloadProgress {
  done: u64,
  total: u64,
}

/// The OS SP-Link installs on a calculator that accepts `os_extension` files, if it has one.
#[tauri::command]
pub fn os_target(os_extension: String) -> Option<OsTargetInfo> {
  find(&os_extension).map(|t| OsTargetInfo {
    model: t.model,
    major: t.version[0],
    minor: t.version[1],
    patch: t.version[2],
    build: t.version[3],
    file: t.file,
    page: t.page,
    force: force_os_update(),
  })
}

/// Download the OS for a calculator that accepts `os_extension` files from TI, reporting
/// progress as "osDownload" events. Resolves to the downloaded file's path.
#[tauri::command(async)]
pub fn download_os<R: Runtime>(
  os_extension: String,
  window: Window<R>,
) -> Result<String, SerializedError> {
  let target = find(&os_extension)
    .ok_or_else(|| SerializedError(format!("SP-Link has no OS for {} calculators", os_extension)))?;
  let dir = std::env::temp_dir().join("SP-Link-OS");
  std::fs::create_dir_all(&dir)?;
  let dest: PathBuf = dir.join(target.file);
  let part = dir.join(format!("{}.part", target.file));
  download(target.url, &part, &window).map_err(|e| {
    let _ = std::fs::remove_file(&part);
    e
  })?;
  std::fs::rename(&part, &dest)?;
  Ok(dest.to_string_lossy().to_string())
}

pub(crate) fn download<R: Runtime>(
  url: &str,
  part: &PathBuf,
  window: &Window<R>,
) -> Result<(), SerializedError> {
  let response = attohttpc::get(url)
    .header("User-Agent", concat!("SP-Link/", env!("CARGO_PKG_VERSION")))
    .connect_timeout(Duration::from_secs(20))
    .read_timeout(Duration::from_secs(60))
    .send()
    .map_err(|e| {
      eprintln!("OS download: {}", e);
      SerializedError("Could not reach TI's download site. Check the internet connection.".into())
    })?;
  if !response.is_success() {
    return Err(SerializedError(format!(
      "TI's download site answered {}",
      response.status()
    )));
  }
  let (_, headers, mut reader) = response.split();
  let is_html = headers
    .get("content-type")
    .and_then(|v| v.to_str().ok())
    .map_or(false, |v| v.starts_with("text/"));
  if is_html {
    return Err("TI's download site sent a web page instead of the OS file".into());
  }
  let total: u64 = headers
    .get("content-length")
    .and_then(|v| v.to_str().ok())
    .and_then(|v| v.parse().ok())
    .unwrap_or(0);
  let mut file = File::create(part)?;
  let mut buf = vec![0u8; 64 * 1024];
  let mut done: u64 = 0;
  let mut reported: u64 = 0;
  let _ = window.emit("osDownload", DownloadProgress { done, total });
  loop {
    let n = reader
      .read(&mut buf)
      .map_err(|e| {
        eprintln!("OS download: {}", e);
        SerializedError("The download stopped. Check the internet connection and try again.".into())
      })?;
    if n == 0 {
      break;
    }
    file.write_all(&buf[..n])?;
    done += n as u64;
    if done - reported >= 256 * 1024 {
      reported = done;
      let _ = window.emit("osDownload", DownloadProgress { done, total });
    }
  }
  file.flush()?;
  let _ = window.emit("osDownload", DownloadProgress { done, total });
  if total != 0 && done != total {
    return Err(SerializedError(format!(
      "The download stopped after {} of {} bytes",
      done, total
    )));
  }
  if done < 1024 * 1024 {
    return Err("The downloaded OS file is too small to be an OS".into());
  }
  Ok(())
}
