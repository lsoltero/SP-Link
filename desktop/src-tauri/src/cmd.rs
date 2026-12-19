use std::sync::Arc;
use std::time::Duration;

use libnspire::{PID, PID_CX2, VID};
use rusb::GlobalContext;
use serde::{Deserialize, Serialize};
use tauri::{Runtime, Window};

use crate::{Device, DeviceState, SerializedError};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Copy, Clone, Eq, PartialEq, Debug, Hash)]
pub struct DevId {
  pub bus_number: u8,
  pub address: u8,
}

/// A device's bus number and address, by which SP-Link's list knows it: for the SilverLink cable
/// the address plus 128, above any USB address. Resetting the cable (ti89/dbus.rs) can change its
/// address on the Mac, but libusb goes on reporting the old one, which the next calculator
/// plugged in can get: it must not take the cable's place in the list (seen 2026-12-19).
pub fn dev_key(dev: &rusb::Device<GlobalContext>) -> (u8, u8) {
  let is_cable = dev
    .device_descriptor()
    .map_or(false, |d| d.vendor_id() == VID && d.product_id() == crate::ti89::dbus::PID_SILVERLINK);
  (dev.bus_number(), list_address(dev.address(), is_cable))
}

fn list_address(address: u8, is_cable: bool) -> u8 {
  if is_cable {
    address | 0x80
  } else {
    address
  }
}

pub fn add_device(dev: Arc<rusb::Device<GlobalContext>>) -> rusb::Result<((u8, u8), Device)> {
  probe_device(dev, true)
}

/// add_device, saying in the log why a calculator can't be read if `log`.
pub fn probe_device(
  dev: Arc<rusb::Device<GlobalContext>>,
  log: bool,
) -> rusb::Result<((u8, u8), Device)> {
  let descriptor = dev.device_descriptor()?;
  if !(descriptor.vendor_id() == VID
    && matches!(
      descriptor.product_id(),
      PID | PID_CX2 | crate::ti89::PID_TI89T | crate::ti89::dbus::PID_SILVERLINK
    ))
  {
    return Err(rusb::Error::Other);
  }

  let opened = dev.open().and_then(|handle| {
    handle.read_product_string(
      handle.read_languages(Duration::from_millis(100))?[0],
      &descriptor,
      Duration::from_millis(100),
    )
  });
  let (name, needs_drivers) = match opened {
    Ok(name) => (name, false),
    // NotSupported: the calculator has a driver libusb cannot use (on Windows, TI's, or none).
    // Access: on Linux, no udev rule lets SP-Link use it, which the window explains. Elsewhere
    // something has it open for the moment (another program, or SP-Link itself while it
    // starts): no driver is missing, and opening it later says so if it is still busy.
    Err(e @ rusb::Error::NotSupported) | Err(e @ rusb::Error::Access) => {
      let needs_drivers = e == rusb::Error::NotSupported || cfg!(target_os = "linux");
      if log {
        crate::applog::line(&format!(
          "calculator {}:{} PID {:04x}: can't read it ({}){}",
          dev_key(&dev).0,
          dev_key(&dev).1,
          descriptor.product_id(),
          e,
          if needs_drivers { ", needs a driver" } else { ", busy" }
        ));
      }
      (
        match descriptor.product_id() {
          PID_CX2 => "TI-Nspire CX II",
          crate::ti89::PID_TI89T => "TI-89 Titanium",
          crate::ti89::dbus::PID_SILVERLINK => "SilverLink cable",
          _ => "TI-Nspire",
        }
        .to_string(),
        needs_drivers,
      )
    }
    Err(other) => {
      // Busy: device_arrived tries again every 250 ms, so not each time.
      if log && other != rusb::Error::Busy {
        crate::applog::line(&format!(
          "calculator {}:{} PID {:04x}: can't read it ({})",
          dev_key(&dev).0,
          dev_key(&dev).1,
          descriptor.product_id(),
          other
        ));
      }
      return Err(other);
    }
  };
  // The cable calls itself "TI-GRAPH LINK USB": name it as SP-Link's window and manual do.
  let name = if descriptor.product_id() == crate::ti89::dbus::PID_SILVERLINK {
    "SilverLink cable".to_string()
  } else {
    name
  };

  Ok((
    dev_key(&dev),
    Device {
      name,
      device: dev,
      state: DeviceState::Closed,
      needs_drivers,
    },
  ))
}

#[tauri::command(async)]
pub fn enumerate<R: Runtime>(handle: Window<R>) -> Result<Vec<AddDevice>, SerializedError> {
  let devices: Vec<_> = rusb::devices()?.iter().collect();
  let mut map = crate::DEVICES.write().unwrap();
  map
    .drain_filter(|k, _v| {
      devices
        .iter()
        .all(|d| dev_key(d) != *k)
    })
    .for_each(|d| {
      crate::applog::line(&format!("calculator {}:{} gone", (d.0).0, (d.0).1));
      if let Err(msg) = handle.emit(
        "removeDevice",
        DevId {
          bus_number: (d.0).0,
          address: (d.0).1,
        },
      ) {
        eprintln!("{}", msg);
      }
    });
  // A calculator that needed a driver is looked at afresh each time: it may have one now (SP-Link
  // installed it, or Zadig did), or no longer (TI's driver is back). It is sent again either way.
  map.retain(|_, d| !d.needs_drivers);
  let filtered: Vec<_> = devices
    .into_iter()
    .filter(|d| !map.contains_key(&dev_key(d)))
    .collect();
  Ok(
    filtered
      .into_iter()
      .filter_map(|dev| add_device(Arc::new(dev)).ok())
      .map(|dev| {
        crate::applog::line(&format!(
          "calculator {}:{} found: PID {:04x}, {}{}",
          (dev.0).0,
          (dev.0).1,
          (dev.1).device.device_descriptor().map(|d| d.product_id()).unwrap_or(0),
          (dev.1).name,
          if (dev.1).needs_drivers { ", needs a driver" } else { "" }
        ));
        let msg = AddDevice {
          dev: DevId {
            bus_number: (dev.0).0,
            address: (dev.0).1,
          },
          name: (dev.1).name.clone(),
          is_cx_ii: (dev.1)
            .device
            .device_descriptor()
            .map(|d| d.product_id() == PID_CX2)
            .unwrap_or(false),
          is_ti89: (dev.1)
            .device
            .device_descriptor()
            .map(|d| {
              d.product_id() == crate::ti89::PID_TI89T
                || d.product_id() == crate::ti89::dbus::PID_SILVERLINK
            })
            .unwrap_or(false),
          is_cable: (dev.1)
            .device
            .device_descriptor()
            .map(|d| d.product_id() == crate::ti89::dbus::PID_SILVERLINK)
            .unwrap_or(false),
          needs_drivers: (dev.1).needs_drivers,
        };
        map.insert(dev.0, dev.1);
        msg
      })
      .collect(),
  )
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddDevice {
  #[serde(flatten)]
  pub dev: DevId,
  pub name: String,
  pub is_cx_ii: bool,
  pub is_ti89: bool,
  /// The SilverLink cable (opened as a TI-89 is, but with no calculator known until then).
  pub is_cable: bool,
  pub needs_drivers: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressUpdate {
  #[serde(flatten)]
  pub dev: DevId,
  pub remaining: usize,
  pub total: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
  pub path: String,
  pub is_dir: bool,
  pub date: u64,
  pub size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropUpload {
  /// File on the computer.
  src: String,
  /// Folder to create in the folder shown and upload into, for files from a dropped folder.
  folder: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropPlan {
  uploads: Vec<DropUpload>,
  /// What was dropped but will not be sent: files that are not .tns, folders with none.
  skipped: Vec<String>,
}

fn is_tns(path: &std::path::Path) -> bool {
  path
    .extension()
    .map_or(false, |e| e.eq_ignore_ascii_case("tns"))
}

fn is_hidden(path: &std::path::Path) -> bool {
  path
    .file_name()
    .map_or(false, |n| n.to_string_lossy().starts_with('.'))
}

/// The .tns files under `dir` (subfolders included, at most a few levels down), sorted; other
/// visible files go to `skipped` as paths relative to the dropped folder's parent.
fn collect_tns(
  dir: &std::path::Path,
  base: &std::path::Path,
  depth: u32,
  out: &mut Vec<std::path::PathBuf>,
  skipped: &mut Vec<String>,
) -> std::io::Result<()> {
  let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
  entries.sort_by_key(|e| e.file_name());
  for entry in entries {
    let path = entry.path();
    if is_hidden(&path) {
      continue;
    }
    let rel = path.strip_prefix(base).unwrap_or(&path).to_string_lossy().to_string();
    match std::fs::metadata(&path) {
      Ok(m) if m.is_dir() => {
        if depth < 8 {
          collect_tns(&path, base, depth + 1, out, skipped)?;
        } else {
          skipped.push(rel);
        }
      }
      Ok(_) if is_tns(&path) => out.push(path),
      Ok(_) => skipped.push(rel),
      Err(_) => skipped.push(rel),
    }
  }
  Ok(())
}

/// Decide what a drop of files and folders from the computer sends to the calculator: .tns
/// files as they are; a folder becomes a folder of the same name holding every .tns file found
/// in it (subfolders flattened); everything else is skipped and reported.
#[tauri::command(async)]
pub fn plan_drop(paths: Vec<String>) -> Result<DropPlan, SerializedError> {
  let mut uploads = vec![];
  let mut skipped = vec![];
  for p in paths {
    let path = std::path::PathBuf::from(&p);
    let name = path
      .file_name()
      .map(|n| n.to_string_lossy().to_string())
      .unwrap_or_else(|| p.clone());
    let meta = match std::fs::metadata(&path) {
      Ok(m) => m,
      Err(_) => {
        skipped.push(name);
        continue;
      }
    };
    if meta.is_dir() {
      let base = path.parent().unwrap_or(&path).to_path_buf();
      let mut found = vec![];
      collect_tns(&path, &base, 0, &mut found, &mut skipped)?;
      if found.is_empty() {
        skipped.push(format!("{} (no .tns files)", name));
      }
      for f in found {
        uploads.push(DropUpload {
          src: f.to_string_lossy().to_string(),
          folder: Some(name.clone()),
        });
      }
    } else if is_tns(&path) {
      uploads.push(DropUpload { src: p, folder: None });
    } else {
      skipped.push(name);
    }
  }
  Ok(DropPlan { uploads, skipped })
}

#[cfg(test)]
mod tests {
  #[test]
  fn cable_has_its_own_addresses() {
    for a in 1..=127u8 {
      assert_eq!(super::list_address(a, false), a);
      assert!(super::list_address(a, true) > 127);
    }
    assert_eq!(super::list_address(8, true), 136);
  }
}
