#![cfg_attr(
  all(not(debug_assertions), target_os = "windows"),
  windows_subsystem = "windows"
)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use hashbrown::HashMap;
use libnspire::{PID_CX2, VID};
use rusb::{GlobalContext, Hotplug, UsbContext};
use serde::Serialize;
use tauri::{Runtime, Window};

use crate::cmd::{add_device, AddDevice, DevId, ProgressUpdate};

mod applog;
mod cli;
mod cmd;
mod driver;
mod osupdate;
mod register;
mod save;
mod ti89;

pub enum DeviceState {
  /// An open TI-Nspire.
  Open(
    Arc<Mutex<libnspire::Handle<GlobalContext>>>,
    libnspire::info::Info,
  ),
  /// An open TI-89 Titanium (ti89.rs).
  Ti89(Arc<Mutex<ti89::link::Link>>, ti89::link::Info),
  /// A SilverLink cable with a TI-89, TI-92 Plus or Voyage 200 on it (ti89/dbus.rs).
  Ti89Cable(Arc<Mutex<ti89::dbus::Link>>, ti89::link::Info),
  Closed,
}

pub struct Device {
  name: String,
  device: Arc<rusb::Device<GlobalContext>>,
  state: DeviceState,
  needs_drivers: bool,
}
lazy_static::lazy_static! {
  static ref DEVICES: RwLock<HashMap<(u8, u8), Device>> = RwLock::new(HashMap::new());
}
struct DeviceMon<R: Runtime> {
  window: Window<R>,
}

impl<R: Runtime> Hotplug<GlobalContext> for DeviceMon<R> {
  fn device_arrived(&mut self, device: rusb::Device<GlobalContext>) {
    let handle = self.window.clone();
    let is_cx_ii = device
      .device_descriptor()
      .map(|d| d.product_id() == PID_CX2)
      .unwrap_or(false);
    let is_ti89 = device
      .device_descriptor()
      .map(|d| d.product_id() == ti89::PID_TI89T)
      .unwrap_or(false);
    // The cable is opened as a TI-89 is, by the window; nothing here talks to it.
    let is_cable = device
      .device_descriptor()
      .map(|d| d.product_id() == ti89::dbus::PID_SILVERLINK)
      .unwrap_or(false);
    let device = Arc::new(device);
    std::thread::spawn(move || loop {
      match add_device(device.clone()) {
        Ok(dev) => {
          let name = (dev.1).name.clone();
          let needs_drivers = (dev.1).needs_drivers;
          // A calculator arriving at an address we still hold means the old one was
          // unplugged without a LEFT event (see watch_open_devices): drop it first.
          let replaced = DEVICES.write().unwrap().insert(dev.0, dev.1).is_some();
          if replaced {
            if let Err(msg) = handle.emit(
              "removeDevice",
              DevId {
                bus_number: (dev.0).0,
                address: (dev.0).1,
              },
            ) {
              eprintln!("{}", msg);
            };
          }
          if let Err(msg) = handle.emit(
            "addDevice",
            AddDevice {
              dev: DevId {
                bus_number: (dev.0).0,
                address: (dev.0).1,
              },
              name,
              is_cx_ii,
              is_ti89: is_ti89 || is_cable,
              is_cable,
              needs_drivers,
            },
          ) {
            eprintln!("{}", msg);
          };
          return;
        }
        Err(rusb::Error::Busy) => {
          println!("busy");
        }
        Err(e) => {
          eprintln!("{}", e);
          return;
        }
      }
      std::thread::sleep(Duration::from_millis(250));
    });
  }

  fn device_left(&mut self, device: rusb::Device<GlobalContext>) {
    if let Some((dev, _)) = DEVICES
      .write()
      .unwrap()
      .remove_entry(&(device.bus_number(), device.address()))
    {
      if let Err(msg) = self.window.emit(
        "removeDevice",
        DevId {
          bus_number: dev.0,
          address: dev.1,
        },
      ) {
        eprintln!("{}", msg);
      };
    }
  }
}

fn err_wrap<T, R: Runtime>(
  res: Result<T, libnspire::Error>,
  dev: DevId,
  window: &Window<R>,
) -> Result<T, libnspire::Error> {
  if let Err(libnspire::Error::NoDevice) = res {
    DEVICES
      .write()
      .unwrap()
      .remove(&(dev.bus_number, dev.address));
    if let Err(msg) = window.emit("removeDevice", dev) {
      eprintln!("{}", msg);
    };
  }
  res
}

fn progress_sender<R: Runtime>(
  window: &Window<R>,
  dev: DevId,
  total: usize,
) -> impl FnMut(usize) + '_ {
  let mut i = 0;
  move |remaining| {
    if i > 5 {
      i = 0;
    }
    if i == 0 || remaining == 0 {
      if let Err(msg) = window.emit(
        "progress",
        ProgressUpdate {
          dev,
          remaining,
          total,
        },
      ) {
        eprintln!("{}", msg);
      };
    }
    i += 1;
  }
}

fn get_open_dev(
  dev: &DevId,
) -> Result<Arc<Mutex<libnspire::Handle<GlobalContext>>>, anyhow::Error> {
  if let Some(dev) = DEVICES.read().unwrap().get(&(dev.bus_number, dev.address)) {
    match &dev.state {
      DeviceState::Open(handle, _) => Ok(handle.clone()),
      DeviceState::Ti89(..) => anyhow::bail!("Not a TI-Nspire"),
      DeviceState::Ti89Cable(..) => anyhow::bail!("Not a TI-Nspire"),
      DeviceState::Closed => anyhow::bail!("Device closed"),
    }
  } else {
    anyhow::bail!("Failed to find device");
  }
}

/// How long a quick command (list, delete, rename, info...) may wait for the calculator.
/// Transfers have no limit: they can take minutes and report progress instead.
pub const QUICK_TIMEOUT: Duration = Duration::from_secs(20);
/// How long opening a calculator may take. On Windows a CX II's handshake can take up to about
/// 18 s (vendor/libnspire-sys/SP-LINK.md), which must not count as "not responding".
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
pub const NOT_RESPONDING: &str =
  "The calculator is not responding. Unplug it and plug it back in.";

lazy_static::lazy_static! {
  /// Calculators with a transfer running, and how many.
  static ref BUSY: Mutex<HashMap<DevId, usize>> = Mutex::new(HashMap::new());
}

fn is_busy(dev: DevId) -> bool {
  BUSY.lock().unwrap().get(&dev).map_or(false, |n| *n > 0)
}

/// Marks a calculator busy with a transfer until dropped.
struct BusyGuard(DevId);

impl BusyGuard {
  fn new(dev: DevId) -> Self {
    *BUSY.lock().unwrap().entry(dev).or_insert(0) += 1;
    BusyGuard(dev)
  }
}

impl Drop for BusyGuard {
  fn drop(&mut self) {
    let mut busy = BUSY.lock().unwrap();
    if let Some(n) = busy.get_mut(&self.0) {
      *n -= 1;
      if *n == 0 {
        busy.remove(&self.0);
      }
    }
  }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DeviceError {
  #[serde(flatten)]
  dev: DevId,
  message: String,
}

/// Run calculator I/O on its own thread, so a calculator that stops answering never freezes
/// the window (sync commands run on the window's main thread). libnspire can wait minutes for
/// a CX II that has stopped answering; with a timeout we stop waiting, tell the window
/// ("deviceError"), and leave the I/O thread to finish when the calculator answers or is
/// unplugged. Later commands for that calculator wait on its lock and time out the same way.
pub fn run_io<T: Send + 'static, R: Runtime>(
  window: &Window<R>,
  dev: DevId,
  what: &'static str,
  timeout: Option<Duration>,
  io: impl FnOnce() -> Result<T, SerializedError> + Send + 'static,
) -> Result<T, SerializedError> {
  let (tx, rx) = std::sync::mpsc::channel();
  // A transfer (no timeout) marks the calculator busy while it runs.
  let busy = if timeout.is_none() { Some(BusyGuard::new(dev)) } else { None };
  let start = std::time::Instant::now();
  std::thread::spawn(move || {
    let res = io();
    // Logged when the I/O ends, even after the window stopped waiting for it.
    applog::line(&format!(
      "{} {}:{} {} after {:.1} s",
      what,
      dev.bus_number,
      dev.address,
      match &res {
        Ok(_) => "ok".to_string(),
        Err(e) => format!("failed ({})", e.0),
      },
      start.elapsed().as_secs_f32()
    ));
    let _ = tx.send(res);
  });
  let res = match timeout {
    Some(t) => loop {
      match rx.recv_timeout(t) {
        Ok(r) => break Ok(r),
        // A command queued behind a transfer (an OS install takes minutes) is waiting for the
        // calculator's lock, not for a calculator that stopped answering: keep waiting.
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) if is_busy(dev) => continue,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break Err(true),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break Err(false),
      }
    },
    None => rx.recv().map_err(|_| false),
  };
  drop(busy);
  match res {
    Ok(r) => r,
    Err(timed_out) => {
      applog::line(&format!(
        "{} {}:{} {} after {:.1} s",
        what,
        dev.bus_number,
        dev.address,
        if timed_out { "TIMED OUT, no answer" } else { "I/O thread stopped" },
        start.elapsed().as_secs_f32()
      ));
      let message = if timed_out {
        NOT_RESPONDING.to_string()
      } else {
        "Internal error: the calculator I/O thread stopped".to_string()
      };
      if let Err(msg) = window.emit(
        "deviceError",
        DeviceError {
          dev,
          message: message.clone(),
        },
      ) {
        eprintln!("{}", msg);
      }
      Err(SerializedError(message))
    }
  }
}

/// Where libusb has no hotplug (on Windows), notice calculators being plugged in and unplugged
/// by reading the USB device list once a second: Windows lists its devices afresh each time, so
/// an unplugged calculator drops out at once. Unplugging a calculator and plugging it back in
/// restarts its link, which a CX II needs on Windows (vendor/libnspire-sys/SP-LINK.md); a
/// replug quicker than a second may be missed, and the calculator then just stays listed.
fn poll_devices<R: Runtime>(window: Window<R>) {
  // Calculators SP-Link could not add (another program may hold one), why, and when it last
  // tried: tried again every 10 s, and logged only when the reason changes.
  let mut failed: HashMap<(u8, u8), (String, std::time::Instant)> = HashMap::new();
  let mut last_recheck = std::time::Instant::now();
  // When each calculator not yet added was first seen: just after it is plugged in, Windows may
  // not have attached its driver yet (WinUSB, for a CX II), so wait up to 4 s for one before
  // calling it driverless.
  let mut first_seen: HashMap<(u8, u8), std::time::Instant> = HashMap::new();
  loop {
    std::thread::sleep(Duration::from_secs(1));
    let list = match rusb::devices() {
      Ok(list) => list,
      Err(e) => {
        applog::line(&format!("poll: no USB device list ({})", e));
        continue;
      }
    };
    let present: Vec<rusb::Device<GlobalContext>> = list
      .iter()
      .filter(|d| {
        d.device_descriptor().map_or(false, |desc| {
          desc.vendor_id() == VID
            && matches!(
              desc.product_id(),
              libnspire::PID | PID_CX2 | ti89::PID_TI89T | ti89::dbus::PID_SILVERLINK
            )
        })
      })
      .collect();
    let keys: Vec<(u8, u8)> = present.iter().map(|d| (d.bus_number(), d.address())).collect();
    failed.retain(|k, _| keys.contains(k));
    first_seen.retain(|k, _| keys.contains(k));

    let gone: Vec<(u8, u8)> = DEVICES
      .read()
      .unwrap()
      .keys()
      .filter(|k| !keys.contains(k))
      .copied()
      .collect();
    for key in gone {
      if DEVICES.write().unwrap().remove(&key).is_some() {
        applog::line(&format!("calculator {}:{} unplugged", key.0, key.1));
        if let Err(msg) = window.emit(
          "removeDevice",
          DevId {
            bus_number: key.0,
            address: key.1,
          },
        ) {
          eprintln!("{}", msg);
        }
      }
    }

    // A calculator that needed a driver is looked at again every 3 s: it may have one now (SP-Link
    // or Device Manager installed it, or Windows had not attached WinUSB yet when it was first
    // seen, just after being plugged in: seen 2026-12-05). If it can be opened
    // now it is replaced, as if plugged in again; otherwise nothing changes, so the window's
    // "Driver required" (and an Install driver running) is left alone.
    if last_recheck.elapsed() >= Duration::from_secs(3) {
      last_recheck = std::time::Instant::now();
      let waiting: Vec<((u8, u8), Arc<rusb::Device<GlobalContext>>)> = DEVICES
        .read()
        .unwrap()
        .iter()
        .filter(|(_, d)| d.needs_drivers)
        .map(|(k, d)| (*k, d.device.clone()))
        .collect();
      for (key, device) in waiting {
        if let Ok((_, dev)) = crate::cmd::probe_device(device, false) {
          if !dev.needs_drivers && DEVICES.write().unwrap().remove(&key).is_some() {
            applog::line(&format!("calculator {}:{} can be used now", key.0, key.1));
            if let Err(msg) = window.emit(
              "removeDevice",
              DevId {
                bus_number: key.0,
                address: key.1,
              },
            ) {
              eprintln!("{}", msg);
            }
            // The loop below adds it afresh.
          }
        }
      }
    }

    for device in present {
      let key = (device.bus_number(), device.address());
      if DEVICES.read().unwrap().contains_key(&key)
        || failed.get(&key).map_or(false, |(_, at)| at.elapsed() < Duration::from_secs(10))
      {
        continue;
      }
      let is_cx_ii = device
        .device_descriptor()
        .map_or(false, |d| d.product_id() == PID_CX2);
      let is_ti89 = device
        .device_descriptor()
        .map_or(false, |d| d.product_id() == ti89::PID_TI89T);
      let is_cable = device
        .device_descriptor()
        .map_or(false, |d| d.product_id() == ti89::dbus::PID_SILVERLINK);
      let seen = *first_seen.entry(key).or_insert_with(std::time::Instant::now);
      let settled = seen.elapsed() >= Duration::from_secs(4);
      match crate::cmd::probe_device(Arc::new(device), settled) {
        // No driver yet, so soon after it appeared: look again next second.
        Ok((_, ref dev)) if dev.needs_drivers && !settled => {}
        Ok((key, dev)) => {
          failed.remove(&key);
          first_seen.remove(&key);
          applog::line(&format!(
            "calculator {}:{} plugged in: {}{}",
            key.0,
            key.1,
            dev.name,
            if dev.needs_drivers { ", needs a driver" } else { "" }
          ));
          let msg = AddDevice {
            dev: DevId {
              bus_number: key.0,
              address: key.1,
            },
            name: dev.name.clone(),
            is_cx_ii,
            is_ti89: is_ti89 || is_cable,
            is_cable,
            needs_drivers: dev.needs_drivers,
          };
          // The frontend's own enumerate may have added it meanwhile: keep that one.
          let added = {
            let mut devices = DEVICES.write().unwrap();
            if devices.contains_key(&key) {
              false
            } else {
              devices.insert(key, dev);
              true
            }
          };
          if added {
            if let Err(msg) = window.emit("addDevice", msg) {
              eprintln!("{}", msg);
            }
          }
        }
        // Busy for a moment: try again on the next look.
        Err(rusb::Error::Busy) => {}
        Err(e) => {
          let why = e.to_string();
          if failed.get(&key).map_or(true, |(was, _)| *was != why) {
            applog::line(&format!("calculator {}:{} could not be added ({})", key.0, key.1, why));
          }
          failed.insert(key, (why, std::time::Instant::now()));
        }
      }
    }
  }
}

/// Notice when an open calculator is unplugged. On macOS (libusb 1.0.23), once libnspire has
/// reset a device while opening it, its unplug produces no hotplug LEFT event and it stays in
/// libusb's device list. A standard USB GET_STATUS request on endpoint 0 (answered by the
/// calculator's USB hardware, not its software) fails with NoDevice once it is gone, so check
/// each open calculator once a second through a second, idle handle.
fn watch_open_devices<R: Runtime>(window: Window<R>) {
  let mut probes: HashMap<(u8, u8), rusb::DeviceHandle<GlobalContext>> = HashMap::new();
  loop {
    std::thread::sleep(Duration::from_secs(1));
    let open: Vec<((u8, u8), Arc<rusb::Device<GlobalContext>>)> = DEVICES
      .read()
      .unwrap()
      .iter()
      .filter(|(_, d)| {
        matches!(
          d.state,
          DeviceState::Open(..) | DeviceState::Ti89(..) | DeviceState::Ti89Cable(..)
        )
      })
      .map(|(k, d)| (*k, d.device.clone()))
      .collect();
    probes.retain(|k, _| open.iter().any(|(o, _)| o == k));
    for (key, device) in open {
      if !probes.contains_key(&key) {
        match device.open() {
          Ok(h) => {
            probes.insert(key, h);
          }
          Err(rusb::Error::NoDevice) => {}
          Err(_) => continue,
        }
      }
      let gone = match probes.get(&key) {
        Some(h) => {
          let mut status = [0u8; 2];
          matches!(
            h.read_control(0x80, 0x00, 0, 0, &mut status, Duration::from_millis(200)),
            Err(rusb::Error::NoDevice)
          )
        }
        None => true,
      };
      if gone {
        probes.remove(&key);
        let mut devices = DEVICES.write().unwrap();
        // Only if it is still the same device (a new one may have taken the address).
        if devices.get(&key).map_or(false, |d| Arc::ptr_eq(&d.device, &device)) {
          devices.remove(&key);
          drop(devices);
          applog::line(&format!("calculator {}:{} unplugged", key.0, key.1));
          if let Err(msg) = window.emit(
            "removeDevice",
            DevId {
              bus_number: key.0,
              address: key.1,
            },
          ) {
            eprintln!("{}", msg);
          }
        }
      }
    }
  }
}

#[derive(Serialize)]
pub struct SerializedError(String);

impl<T: std::fmt::Display> From<T> for SerializedError {
  fn from(f: T) -> Self {
    SerializedError(f.to_string())
  }
}

mod invoked {
  use std::fs::File;
  use std::io::Read;
  use std::path::PathBuf;
  use std::sync::{Arc, Mutex};

  use libnspire::dir::EntryType;
  use serde::Serialize;
  use tauri::{Runtime, Window};

  use crate::cmd::{DevId, FileInfo};
  use crate::{err_wrap, get_open_dev, progress_sender, DeviceState, SerializedError};

  use super::DEVICES;

  #[tauri::command(async)]
  pub fn open_device<R: Runtime>(
    bus_number: u8,
    address: u8,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    crate::run_io(&window, dev, "open_device", Some(crate::OPEN_TIMEOUT), move || {
      open_device_io(bus_number, address)
    })
  }

  fn open_device_io(
    bus_number: u8,
    address: u8,
  ) -> Result<libnspire::info::Info, SerializedError> {
    let device = if let Some(dev) = DEVICES.read().unwrap().get(&(bus_number, address)) {
      if !matches!(dev.state, DeviceState::Closed) {
        return Err("Already open".into());
      };
      dev.device.clone()
    } else {
      return Err("Failed to find device".into());
    };
    let usb = match device.open() {
      Ok(usb) => usb,
      // WinUSB lets one handle hold a device: another program has it, or SP-Link's last try
      // still does for a few seconds more.
      Err(rusb::Error::Access) => {
        return Err(
          "Another program, or SP-Link's last try, is still using the calculator. Wait a few \
           seconds and try again. If that doesn't help, unplug it and plug it back in."
            .into(),
        )
      }
      Err(e) => return Err(e.into()),
    };
    let is_cx_ii = device
      .device_descriptor()
      .map_or(false, |d| d.product_id() == libnspire::PID_CX2);
    let started = libnspire::Handle::new(usb).and_then(|handle| Ok((handle.info()?, handle)));
    let (info, handle) = match started {
      Ok(started) => started,
      // A calculator starts the link itself when its USB connection comes up. On Windows
      // SP-Link cannot restart that connection, so one still connected to an earlier session
      // (an SP-Link that was quit) never starts it: vendor/libnspire-sys/SP-LINK.md. A CX II
      // then fails as Busy, an original CX as Timeout.
      Err(e) if is_cx_ii || matches!(e, libnspire::Error::Timeout) => {
        return Err(
          format!(
            "The calculator didn't start the connection. Unplug it and plug it back in. ({})",
            e
          )
          .into(),
        )
      }
      Err(e) => return Err(e.into()),
    };
    {
      let mut guard = DEVICES.write().unwrap();
      let device = guard
        .get_mut(&(bus_number, address))
        .ok_or_else(|| anyhow::anyhow!("Device lost"))?;
      device.state = DeviceState::Open(Arc::new(Mutex::new(handle)), info.clone());
    }
    Ok(info)
  }

  #[tauri::command]
  pub fn close_device(bus_number: u8, address: u8) -> Result<impl Serialize, SerializedError> {
    let mut guard = DEVICES.write().unwrap();
    let device = guard
      .get_mut(&(bus_number, address))
      .ok_or_else(|| anyhow::anyhow!("Device lost"))?;
    device.state = DeviceState::Closed;
    Ok(())
  }

  #[tauri::command(async)]
  pub fn update_device<R: Runtime>(
    bus_number: u8,
    address: u8,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "update_device", Some(crate::QUICK_TIMEOUT), move || -> Result<_, SerializedError> {
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      let info = err_wrap(handle.info(), dev, &window)?;
      Ok(info)
    })
  }

  #[tauri::command(async)]
  pub fn list_dir<R: Runtime>(
    bus_number: u8,
    address: u8,
    path: String,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "list_dir", Some(crate::QUICK_TIMEOUT), move || -> Result<_, SerializedError> {
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      let dir = err_wrap(handle.list_dir(&path), dev, &window)?;

      Ok(
        dir
          .iter()
          .map(|file| FileInfo {
            path: file.name().to_string_lossy().to_string(),
            is_dir: file.entry_type() == EntryType::Directory,
            date: file.date(),
            size: file.size(),
          })
          .collect::<Vec<_>>(),
      )
    })
  }

  #[tauri::command(async)]
  pub fn download_file<R: Runtime>(
    bus_number: u8,
    address: u8,
    path: (String, u64),
    dest: String,
    // The user agreed to replace a file of this name in `dest`.
    replace: bool,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "download_file", None, move || -> Result<_, SerializedError> {
      let (file, size) = path;
      let dest = PathBuf::from(dest);
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      let mut buf = vec![0; size as usize];
      err_wrap(
        handle.read_file(
          &file,
          &mut buf,
          &mut progress_sender(&window, dev, size as usize),
        ),
        dev,
        &window,
      )?;
      if let Some(name) = file.split('/').last() {
        crate::save::save(&dest, name, &buf, replace)?;
      }
      Ok(())
    })
  }

  #[tauri::command(async)]
  pub fn upload_file<R: Runtime>(
    bus_number: u8,
    address: u8,
    path: String,
    src: String,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "upload_file", None, move || -> Result<_, SerializedError> {
      let file = PathBuf::from(src);
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      let mut buf = vec![];
      File::open(&file)?.read_to_end(&mut buf)?;
      let name = file
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("Failed to get file name"))?
        .to_string_lossy()
        .to_string();
      err_wrap(
        handle.write_file(
          &format!("{}/{}", path, name),
          &buf,
          &mut progress_sender(&window, dev, buf.len()),
        ),
        dev,
        &window,
      )?;
      Ok(())
    })
  }

  #[tauri::command(async)]
  pub fn upload_os<R: Runtime>(
    bus_number: u8,
    address: u8,
    src: String,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "upload_os", None, move || -> Result<_, SerializedError> {
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      let mut buf = vec![];
      File::open(&src)?.read_to_end(&mut buf)?;
      err_wrap(
        handle.send_os(&buf, &mut progress_sender(&window, dev, buf.len())),
        dev,
        &window,
      )?;
      Ok(())
    })
  }

  #[tauri::command(async)]
  pub fn delete_file<R: Runtime>(
    bus_number: u8,
    address: u8,
    path: String,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "delete_file", Some(crate::QUICK_TIMEOUT), move || -> Result<_, SerializedError> {
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      err_wrap(handle.delete_file(&path), dev, &window)?;
      Ok(())
    })
  }

  #[tauri::command(async)]
  pub fn delete_dir<R: Runtime>(
    bus_number: u8,
    address: u8,
    path: String,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "delete_dir", Some(crate::QUICK_TIMEOUT), move || -> Result<_, SerializedError> {
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      err_wrap(handle.delete_dir(&path), dev, &window)?;
      Ok(())
    })
  }

  #[tauri::command(async)]
  pub fn create_nspire_dir<R: Runtime>(
    bus_number: u8,
    address: u8,
    path: String,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "create_nspire_dir", Some(crate::QUICK_TIMEOUT), move || -> Result<_, SerializedError> {
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      err_wrap(handle.create_dir(&path), dev, &window)?;
      Ok(())
    })
  }

  #[tauri::command(async)]
  pub fn move_file<R: Runtime>(
    bus_number: u8,
    address: u8,
    src: String,
    dest: String,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    // No time limit: on an original CX a move into another folder is a read and a write.
    crate::run_io(&win, dev, "move_file", None, move || -> Result<_, SerializedError> {
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      match handle.move_file(&src, &dest) {
        // An original CX (OS 4.5) renames within a folder, but refuses to move a file into
        // another (reply 0xff07, "packet too large" in TiLP's list) and has no copy (reply
        // 0x060b), seen 2026-12-05. Move it the long way: read it, write it into the other
        // folder, then delete the original once written. As slow as an upload.
        Err(libnspire::Error::Refused(reply)) => {
          crate::applog::line(&format!(
            "move_file {}:{}: the calculator refused the move (reply {:#06x}); reading and writing it instead",
            dev.bus_number, dev.address, reply
          ));
          let attr = err_wrap(handle.file_attr(&src), dev, &window)?;
          if matches!(attr.entry_type(), libnspire::dir::EntryType::Directory) {
            return Err("This calculator can't move a folder into another folder.".into());
          }
          let size = attr.size() as usize;
          let mut buf = vec![0; size];
          err_wrap(
            handle.read_file(&src, &mut buf, &mut progress_sender(&window, dev, size)),
            dev,
            &window,
          )?;
          err_wrap(
            handle.write_file(&dest, &buf, &mut progress_sender(&window, dev, size)),
            dev,
            &window,
          )?;
          err_wrap(handle.delete_file(&src), dev, &window)?;
          Ok(())
        }
        res => {
          err_wrap(res, dev, &window)?;
          Ok(())
        }
      }
    })
  }

  #[tauri::command(async)]
  pub fn copy<R: Runtime>(
    bus_number: u8,
    address: u8,
    src: String,
    dest: String,
    window: Window<R>,
  ) -> Result<impl Serialize, SerializedError> {
    let dev = DevId {
      bus_number,
      address,
    };
    let win = window.clone();
    crate::run_io(&win, dev, "copy", Some(crate::QUICK_TIMEOUT), move || -> Result<_, SerializedError> {
      let handle = get_open_dev(&dev)?;
      let handle = handle.lock().unwrap();
      err_wrap(handle.copy_file(&src, &dest), dev, &window)?;
      Ok(())
    })
  }
}

/// StarPilot in the Starpath store.
pub const BUY_URL: &str = "https://store.starpath.com/products/starpilot-multi-platform-navigation-app";
/// StarPilot's manuals on the web: these names always point at the latest edition.
pub const NSPIRE_MANUAL_URL: &str = "https://www.starpilotllc.com/downloads/StarPilot-Nspire-Manual.pdf";
pub const TI89_MANUAL_URL: &str = "https://www.starpilotllc.com/downloads/StarPilot-89-Manual.pdf";

/// Windows (and Linux): a small menu bar, File and Help. The About box and the log folder are
/// SP-Link's own items: this Tauri's native About works on macOS only.
#[cfg(not(target_os = "macos"))]
fn app_menu() -> tauri::Menu {
  use tauri::{CustomMenuItem, Menu, MenuItem, Submenu};
  let file = Menu::new().add_item(CustomMenuItem::new("quit", "Quit"));
  let help = Menu::new()
    .add_item(CustomMenuItem::new("about", "About SP-Link"))
    .add_native_item(MenuItem::Separator)
    .add_item(CustomMenuItem::new("manual_nspire", "StarPilot Manual (TI-Nspire)"))
    .add_item(CustomMenuItem::new("manual_ti89", "StarPilot-89 Manual (TI-89 Titanium)"))
    .add_native_item(MenuItem::Separator)
    .add_item(CustomMenuItem::new("buy", "Buy StarPilot…"))
    .add_item(CustomMenuItem::new("log", "Open the log folder"));
  Menu::new()
    .add_submenu(Submenu::new("File", file))
    .add_submenu(Submenu::new("Help", help))
}

/// What About SP-Link says (Windows, Linux).
#[cfg(not(target_os = "macos"))]
fn about_text() -> String {
  format!(
    "SP-Link {}\n\n\
     Connects a TI-Nspire CX or CX II, a TI-89 Titanium, or an original TI-89 on TI's SilverLink cable \
     to this computer: installs and registers StarPilot, updates the calculator's OS and manages its files.\n\n\
     Starpath School of Navigation, www.starpath.com\n\
     Based on N-Link by Ben Schattinger.\n\
     Free software under the GNU General Public License, version 3: \
     https://github.com/lsoltero/SP-Link",
    env!("CARGO_PKG_VERSION")
  )
}

/// The macOS menu bar: the app menu (About, Buy, Open the Log Folder, Hide, Quit), Edit (so copy
/// and paste work in text fields), Window and Help (StarPilot's manuals).
#[cfg(target_os = "macos")]
fn app_menu() -> tauri::Menu {
  use tauri::{CustomMenuItem, Menu, MenuItem, Submenu};
  let app = Menu::new()
    .add_native_item(MenuItem::About("SP-Link".into()))
    .add_native_item(MenuItem::Separator)
    .add_item(CustomMenuItem::new("buy", "Buy StarPilot…"))
    .add_item(CustomMenuItem::new("log", "Open the Log Folder"))
    .add_native_item(MenuItem::Separator)
    .add_native_item(MenuItem::Services)
    .add_native_item(MenuItem::Separator)
    .add_native_item(MenuItem::Hide)
    .add_native_item(MenuItem::HideOthers)
    .add_native_item(MenuItem::ShowAll)
    .add_native_item(MenuItem::Separator)
    .add_native_item(MenuItem::Quit);
  let edit = Menu::new()
    .add_native_item(MenuItem::Undo)
    .add_native_item(MenuItem::Redo)
    .add_native_item(MenuItem::Separator)
    .add_native_item(MenuItem::Cut)
    .add_native_item(MenuItem::Copy)
    .add_native_item(MenuItem::Paste)
    .add_native_item(MenuItem::SelectAll);
  let window = Menu::new()
    .add_native_item(MenuItem::Minimize)
    .add_native_item(MenuItem::Zoom)
    .add_native_item(MenuItem::Separator)
    .add_native_item(MenuItem::CloseWindow);
  let help = Menu::new()
    .add_item(CustomMenuItem::new("manual_nspire", "StarPilot Manual (TI-Nspire)"))
    .add_item(CustomMenuItem::new("manual_ti89", "StarPilot-89 Manual (TI-89 Titanium)"));
  Menu::new()
    .add_submenu(Submenu::new("SP-Link", app))
    .add_submenu(Submenu::new("Edit", edit))
    .add_submenu(Submenu::new("Window", window))
    .add_submenu(Submenu::new("Help", help))
}

fn main() {
  if cli::run() {
    return;
  }
  applog::line(&format!(
    "SP-Link {} started on {} {}{}",
    env!("CARGO_PKG_VERSION"),
    std::env::consts::OS,
    std::env::consts::ARCH,
    if driver::windows_on_arm() { " (Windows on ARM)" } else { "" }
  ));
  let has_registered_callback = AtomicBool::new(false);
  let builder = tauri::Builder::default().menu(app_menu());
  builder
    .on_menu_event(|event| match event.menu_item_id() {
      id @ ("buy" | "manual_nspire" | "manual_ti89") => {
        let url = match id {
          "manual_nspire" => NSPIRE_MANUAL_URL,
          "manual_ti89" => TI89_MANUAL_URL,
          _ => BUY_URL,
        };
        if let Err(e) = tauri::api::shell::open(url.to_string(), None) {
          eprintln!("{}", e);
        }
      }
      // The folder holding SP-Link's log (applog.rs), in Explorer or Finder: the file to send
      // when something goes wrong.
      "log" => {
        if let Some(dir) = applog::path().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
          if let Err(e) = tauri::api::shell::open(dir.to_string_lossy().to_string(), None) {
            eprintln!("{}", e);
          }
        }
      }
      #[cfg(not(target_os = "macos"))]
      "about" => {
        tauri::api::dialog::message(Some(event.window()), "About SP-Link", about_text());
      }
      #[cfg(not(target_os = "macos"))]
      "quit" => {
        if let Err(e) = event.window().close() {
          eprintln!("{}", e);
        }
      }
      _ => {}
    })
    .on_page_load(move |window, _p| {
      // The version in the title, so it shows on Windows (no menu bar there) and in screenshots.
      if let Err(e) = window.set_title(&format!("SP-Link {}", env!("CARGO_PKG_VERSION"))) {
        eprintln!("{}", e);
      }
      if !has_registered_callback.swap(true, Ordering::SeqCst) {
        let watcher_window = window.clone();
        std::thread::spawn(move || watch_open_devices(watcher_window));
        if rusb::has_hotplug() {
          if let Err(msg) = GlobalContext::default().register_callback(
            Some(VID),
            None,
            None,
            Box::new(DeviceMon { window }),
          ) {
            eprintln!("{}", msg);
          };
          std::thread::spawn(|| loop {
            GlobalContext::default().handle_events(None).unwrap();
          });
        } else {
          let poll_window = window.clone();
          std::thread::spawn(move || poll_devices(poll_window));
        }
      }
    })
    .invoke_handler(tauri::generate_handler![
      cmd::enumerate,
      cmd::plan_drop,
      driver::driver_installed,
      driver::install_driver,
      driver::restore_ti_driver,
      driver::restart_device,
      ti89::ti89_open,
      ti89::ti89_info,
      ti89::ti89_list,
      ti89::ti89_file_names,
      ti89::ti89_download,
      ti89::ti89_send,
      ti89::ti89_delete,
      ti89::ti89_new_folder,
      ti89::ti89_delete_folder,
      ti89::ti89_register,
      ti89::ti89_os_target,
      ti89::ti89_download_os,
      ti89::ti89_send_os,
      ti89::ti89_os_file_version,
      osupdate::os_target,
      osupdate::download_os,
      register::register_starpilot,
      save::files_exist,
      invoked::open_device,
      invoked::close_device,
      invoked::update_device,
      invoked::list_dir,
      invoked::download_file,
      invoked::upload_file,
      invoked::upload_os,
      invoked::delete_file,
      invoked::delete_dir,
      invoked::create_nspire_dir,
      invoked::move_file,
      invoked::copy,
    ])
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}
