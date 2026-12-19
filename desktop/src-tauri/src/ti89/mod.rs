//! The TI-89 Titanium, over its own USB port (PID e004).
//!
//! Its files are variables in folders (one level), each with a type, in RAM or archived in
//! flash, not a file system like the Nspire's: so it has its own commands, and the window its
//! own view. The link protocol is in `link`, the `.89*` / `.tig` files in `files`.
//!
//! Variable transfers need the calculator on its HOME screen: away from it, it answers "busy"
//! (0x0034), and the message says to press HOME.
//!
//! The same commands serve the SilverLink cable (`dbus`), with a TI-89, TI-92 Plus or Voyage 200
//! (or a Titanium) on it: each command forks on the cable first, and otherwise does exactly what
//! it does for the Titanium on USB.

pub mod dbus;
pub mod files;
pub mod link;

use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{Runtime, Window};

use crate::cmd::DevId;
use crate::{DeviceState, SerializedError, DEVICES};
use link::{Entry, Info, Link};

/// The TI-89 Titanium's USB product ID (vendor 0451, Texas Instruments).
pub const PID_TI89T: u16 = 0xE004;

fn dev_id(bus_number: u8, address: u8) -> DevId {
  DevId {
    bus_number,
    address,
  }
}

/// The open link to this calculator.
fn get_link(dev: DevId) -> Result<Arc<Mutex<Link>>, SerializedError> {
  match DEVICES.read().unwrap().get(&(dev.bus_number, dev.address)) {
    Some(d) => match &d.state {
      DeviceState::Ti89(link, _) => Ok(link.clone()),
      _ => Err("The calculator isn't open.".into()),
    },
    None => Err("The calculator was unplugged.".into()),
  }
}

/// The open cable, if `dev` is a SilverLink with a calculator answering on it.
fn get_cable(dev: DevId) -> Option<Arc<Mutex<dbus::Link>>> {
  match DEVICES.read().unwrap().get(&(dev.bus_number, dev.address)) {
    Some(d) => match &d.state {
      DeviceState::Ti89Cable(link, _) => Some(link.clone()),
      _ => None,
    },
    None => None,
  }
}

/// What the window is told about a calculator: for a Titanium on USB, its Info as before; on the
/// cable, also that it is on the cable, whether SP-Link has been tried on this model, and whether
/// its OS can run StarPilot-89.
#[derive(Serialize)]
#[serde(untagged)]
pub enum Opened {
  Usb(Info),
  Cable(CableInfo),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CableInfo {
  #[serde(flatten)]
  info: Info,
  cable: bool,
  tested: bool,
  ams_ok: bool,
  /// Its files' endings: "89", "9x" or "v2".
  family: &'static str,
}

/// The oldest OS StarPilot-89 runs on: AMS 2.00.
const MIN_AMS: (u8, u8) = (2, 0);

fn cable_info(link: &dbus::Link, info: Info) -> CableInfo {
  CableInfo {
    info,
    cable: true,
    tested: link.model().tested(),
    ams_ok: link.ams() >= MIN_AMS,
    family: link.model().file_prefix(),
  }
}

/// Keep what the cable's calculator said about itself (its ID for registering, its OS) up to
/// date after greeting it again.
fn store_cable_info(dev: DevId, info: &Info) {
  if let Some(d) = DEVICES.write().unwrap().get_mut(&(dev.bus_number, dev.address)) {
    if let DeviceState::Ti89Cable(link, _) = &d.state {
      d.state = DeviceState::Ti89Cable(link.clone(), info.clone());
    }
  }
}

/// Greet the cable's calculator again and keep what it says: Refresh and Register & Install
/// use this, so a calculator pulled off the cable and put back (or another one put on) is
/// found without replugging the cable.
fn reconnect_cable(dev: DevId, link: &mut dbus::Link) -> Result<CableInfo, SerializedError> {
  let info = link.reconnect().map_err(|e| log_no_answer(dev, e))?;
  store_cable_info(dev, &info);
  Ok(cable_info(link, info))
}

/// For the helpdesk: what each try at greeting the cable's calculator got.
fn log_no_answer(dev: DevId, e: dbus::Error) -> dbus::Error {
  if let dbus::Error::NoAnswer(why) = &e {
    crate::applog::line(&format!("cable {}:{}: no answer ({})", dev.bus_number, dev.address, why));
  }
  e
}

/// If the calculator didn't answer the last greeting, greet it again before a transfer or a
/// change: it may have been put back on the cable since.
fn greet_if_lost(link: &mut dbus::Link) -> Result<(), dbus::Error> {
  if link.lost() {
    link.reconnect()?;
  }
  Ok(())
}

/// Open the SilverLink cable: which calculator is on it, its OS and its ID (dbus.rs).
fn open_cable(
  bus_number: u8,
  address: u8,
  device: &rusb::Device<rusb::GlobalContext>,
) -> Result<Opened, SerializedError> {
  let mut link =
    dbus::Link::open(device).map_err(|e| log_no_answer(dev_id(bus_number, address), e))?;
  let info = link.info()?;
  // For the helpdesk: the model and its OS, never the ID.
  crate::applog::line(&format!(
    "cable {}:{}: {} with AMS {}{}",
    bus_number,
    address,
    link.model().name(),
    info.os_version,
    if link.model().tested() { "" } else { " (not tested with SP-Link)" }
  ));
  let opened = cable_info(&link, info.clone());
  let mut devices = DEVICES.write().unwrap();
  let d = devices
    .get_mut(&(bus_number, address))
    .ok_or("The calculator was unplugged.")?;
  d.state = DeviceState::Ti89Cable(Arc::new(Mutex::new(link)), info);
  Ok(Opened::Cable(opened))
}

/// Open the calculator and read its info.
#[tauri::command(async)]
pub fn ti89_open<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<Opened, SerializedError> {
  let dev = dev_id(bus_number, address);
  crate::run_io(&window, dev, "ti89_open", Some(crate::OPEN_TIMEOUT), move || {
    let device = match DEVICES.read().unwrap().get(&(bus_number, address)) {
      Some(d) if matches!(d.state, DeviceState::Closed) => d.device.clone(),
      Some(_) => return Err("Already open".into()),
      None => return Err("The calculator was unplugged.".into()),
    };
    let is_cable = device
      .device_descriptor()
      .map_or(false, |d| d.product_id() == dbus::PID_SILVERLINK);
    if is_cable {
      return open_cable(bus_number, address, &device);
    }
    let mut link = Link::open(&device)?;
    let info = link.info()?;
    let mut devices = DEVICES.write().unwrap();
    let d = devices
      .get_mut(&(bus_number, address))
      .ok_or("The calculator was unplugged.")?;
    d.state = DeviceState::Ti89(Arc::new(Mutex::new(link)), info.clone());
    Ok(Opened::Usb(info))
  })
}

/// Read the calculator's info again (memory free changes with every transfer).
#[tauri::command(async)]
pub fn ti89_info<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<Opened, SerializedError> {
  let dev = dev_id(bus_number, address);
  crate::run_io(&window, dev, "ti89_info", Some(crate::QUICK_TIMEOUT), move || {
    if let Some(cable) = get_cable(dev) {
      return Ok(Opened::Cable(reconnect_cable(dev, &mut cable.lock().unwrap())?));
    }
    let link = get_link(dev)?;
    let info = link.lock().unwrap().info()?;
    Ok(Opened::Usb(info))
  })
}

/// Every folder and variable on the calculator.
#[tauri::command(async)]
pub fn ti89_list<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<Vec<Entry>, SerializedError> {
  let dev = dev_id(bus_number, address);
  crate::run_io(&window, dev, "ti89_list", Some(crate::QUICK_TIMEOUT), move || {
    if let Some(cable) = get_cable(dev) {
      // A listing only reads: if it fails, greet the calculator again and list once more.
      let mut link = cable.lock().unwrap();
      if !link.lost() {
        if let Ok(list) = link.list() {
          return Ok(list);
        }
      }
      reconnect_cable(dev, &mut link)?;
      return Ok(link.list()?);
    }
    let link = get_link(dev)?;
    let list = link.lock().unwrap().list()?;
    Ok(list)
  })
}

/// A transfer's progress, as "ti89Progress" events: what it is (`title`), bytes moved of
/// `total`, and what it is doing (a variable's "folder\name", or a step such as registering).
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress {
  bus_number: u8,
  address: u8,
  title: String,
  done: u64,
  total: u64,
  name: String,
}

/// Sends "ti89Progress" events for one transfer: from the link's byte counts, at most every
/// 100 ms, and whenever the step changes. (The window sits inside the mutex: a Window is Send
/// but not Sync.)
struct Track<R: Runtime> {
  window: Window<R>,
  progress: Progress,
  last: std::time::Instant,
}

impl<R: Runtime> Track<R> {
  fn emit(&mut self) {
    self.last = std::time::Instant::now();
    if let Err(e) = self.window.emit("ti89Progress", self.progress.clone()) {
      eprintln!("{}", e);
    }
  }
}

struct Tracker<R: Runtime> {
  state: Arc<Mutex<Track<R>>>,
}

// By hand: derive(Clone) would want R: Clone.
impl<R: Runtime> Clone for Tracker<R> {
  fn clone(&self) -> Self {
    Tracker {
      state: self.state.clone(),
    }
  }
}

impl<R: Runtime> Tracker<R> {
  fn new(window: &Window<R>, dev: DevId, title: &str, total: u64) -> Self {
    Tracker {
      state: Arc::new(Mutex::new(Track {
        window: window.clone(),
        progress: Progress {
          bus_number: dev.bus_number,
          address: dev.address,
          title: title.to_string(),
          done: 0,
          total,
          name: String::new(),
        },
        last: std::time::Instant::now(),
      })),
    }
  }

  fn step(&self, name: &str) {
    let mut s = self.state.lock().unwrap();
    s.progress.name = name.to_string();
    s.emit();
  }

  fn add(&self, n: usize) {
    let mut s = self.state.lock().unwrap();
    s.progress.done = (s.progress.done + n as u64).min(s.progress.total);
    if s.last.elapsed() >= std::time::Duration::from_millis(100) {
      s.emit();
    }
  }

  fn finish(&self) {
    let mut s = self.state.lock().unwrap();
    s.progress.done = s.progress.total;
    s.emit();
  }
}

/// Run `op` on the link with its byte counts going to `tracker`; the link reports nothing
/// afterwards, whether `op` worked or not.
fn tracked<T, R: Runtime + 'static>(
  link: &mut Link,
  tracker: &Tracker<R>,
  op: impl FnOnce(&mut Link) -> Result<T, SerializedError>,
) -> Result<T, SerializedError> {
  let t = tracker.clone();
  link.set_progress(Some(Box::new(move |n| t.add(n))));
  let res = op(link);
  link.set_progress(None);
  if res.is_ok() {
    tracker.finish();
  }
  res
}

/// `tracked`, on the cable.
fn tracked_cable<T, R: Runtime + 'static>(
  link: &mut dbus::Link,
  tracker: &Tracker<R>,
  op: impl FnOnce(&mut dbus::Link) -> Result<T, SerializedError>,
) -> Result<T, SerializedError> {
  greet_if_lost(link)?;
  let t = tracker.clone();
  link.set_progress(Some(Box::new(move |n| t.add(n))));
  let res = op(link);
  link.set_progress(None);
  if res.is_ok() {
    tracker.finish();
  }
  res
}

/// A variable to download.
#[derive(serde::Deserialize)]
pub struct DownloadVar {
  folder: String,
  name: String,
  typ: u8,
  archived: bool,
  size: u32,
  /// The file to save it as, from `ti89_file_names`: the name the window checked the folder for.
  #[serde(default)]
  file: String,
  /// The user agreed to replace that file.
  #[serde(default)]
  replace: bool,
}

/// The files `vars` are saved as: `name.89p` and so on, or `folder.name.89p` when two have the
/// same name. `ext` gives the ending for a type.
fn file_names(vars: &[DownloadVar], ext: impl Fn(u8) -> String) -> Vec<String> {
  vars
    .iter()
    .map(|v| {
      let twice = vars.iter().filter(|o| o.name.eq_ignore_ascii_case(&v.name)).count() > 1;
      if twice {
        format!("{}.{}.{}", v.folder, v.name, ext(v.typ))
      } else {
        format!("{}.{}", v.name, ext(v.typ))
      }
    })
    .collect()
}

/// The names `ti89_download` will save `vars` under, so that the window can ask before it
/// replaces any. Reads nothing from the calculator.
#[tauri::command(async)]
pub fn ti89_file_names(
  bus_number: u8,
  address: u8,
  vars: Vec<DownloadVar>,
) -> Result<Vec<String>, SerializedError> {
  if let Some(cable) = get_cable(dev_id(bus_number, address)) {
    let model = cable.lock().unwrap().model();
    return Ok(file_names(&vars, |typ| files::ext_for(model.file_prefix(), typ)));
  }
  Ok(file_names(&vars, |typ| files::type_info(typ).1.to_string()))
}

/// Save variables as `.89*` files in the folder `dir`, each as its `file`, with a
/// progress bar. A file already there is replaced only where its `replace` says so.
#[tauri::command(async)]
pub fn ti89_download<R: Runtime>(
  bus_number: u8,
  address: u8,
  vars: Vec<DownloadVar>,
  dir: String,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let dev = dev_id(bus_number, address);
  let title = format!("Downloading {} variable{}", vars.len(), if vars.len() == 1 { "" } else { "s" });
  let tracker = Tracker::new(&window, dev, &title, vars.iter().map(|v| v.size as u64 + 64).sum());
  crate::run_io(&window, dev, "ti89_download", None, move || {
    if let Some(cable) = get_cable(dev) {
      let mut link = cable.lock().unwrap();
      // Named and signed for the calculator's family: .89p, .9xp (TI-92 Plus), .v2p (Voyage 200).
      let model = link.model();
      return tracked_cable(&mut link, &tracker, |link| {
        for v in &vars {
          tracker.step(&format!("{}\\{}", v.folder, v.name));
          let data = link.get_var(&v.folder, &v.name, v.typ)?;
          let bytes = files::write_9x(model.signature(), &v.folder, &v.name, v.typ, v.archived, &data);
          crate::save::save(dir.as_ref(), &v.file, &bytes, v.replace)?;
        }
        Ok(())
      });
    }
    let link = get_link(dev)?;
    let mut link = link.lock().unwrap();
    tracked(&mut link, &tracker, |link| {
      for v in &vars {
        tracker.step(&format!("{}\\{}", v.folder, v.name));
        let data = link.get_var(&v.folder, &v.name, v.typ)?;
        let bytes = files::write_89(&v.folder, &v.name, v.typ, v.archived, &data);
        crate::save::save(dir.as_ref(), &v.file, &bytes, v.replace)?;
      }
      Ok(())
    })
  })
}

/// What a send did, for the window to say.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendReport {
  /// "folder\name" of each variable sent.
  pub sent: Vec<String>,
  /// Files (or members of a .tig) that aren't TI-89 variables.
  pub skipped: Vec<String>,
}

/// One variable to send: where to, and archived or not.
struct Outgoing {
  folder: String,
  var: files::FileVar,
  archived: bool,
}

/// Send variables, with a progress bar. A variable already there of the same name is deleted
/// first: the calculator won't overwrite an archived or locked one. A folder that doesn't
/// exist yet is made by the calculator. Resolves to the "folder\name" of each one sent.
fn send_vars<R: Runtime + 'static>(
  link: &mut Link,
  tracker: &Tracker<R>,
  vars: &[Outgoing],
) -> Result<Vec<String>, SerializedError> {
  let existing = link.list()?;
  tracked(link, tracker, |link| {
    let mut sent = Vec::new();
    for o in vars {
      let label = format!("{}\\{}", o.folder, o.var.name);
      tracker.step(&label);
      if let Some(old) = existing.iter().find(|e| {
        e.typ != link::TYPE_FOLDER
          && e.folder.eq_ignore_ascii_case(&o.folder)
          && e.name.eq_ignore_ascii_case(&o.var.name)
      }) {
        link.delete_var(&old.folder, &old.name, old.typ)?;
      }
      link.send_var(&o.folder, &o.var.name, o.var.typ, &o.var.data, o.archived)?;
      sent.push(label);
    }
    Ok(sent)
  })
}

/// `send_vars`, on the cable.
fn send_vars_cable<R: Runtime + 'static>(
  link: &mut dbus::Link,
  tracker: &Tracker<R>,
  vars: &[Outgoing],
) -> Result<Vec<String>, SerializedError> {
  greet_if_lost(link)?;
  let existing = link.list()?;
  tracked_cable(link, tracker, |link| {
    let mut sent = Vec::new();
    for o in vars {
      let label = format!("{}\\{}", o.folder, o.var.name);
      tracker.step(&label);
      if let Some(old) = existing.iter().find(|e| {
        e.typ != link::TYPE_FOLDER
          && e.folder.eq_ignore_ascii_case(&o.folder)
          && e.name.eq_ignore_ascii_case(&o.var.name)
      }) {
        link.delete_var(&old.folder, &old.name, old.typ)?;
      }
      link.send_var(&o.folder, &o.var.name, o.var.typ, &o.var.data, o.archived)?;
      sent.push(label);
    }
    Ok(sent)
  })
}

/// The bytes a send moves, about: each variable's data and its request.
fn send_size(vars: &[Outgoing]) -> u64 {
  vars.iter().map(|o| o.var.data.len() as u64 + 64).sum()
}

/// Send the variables in `.89*` and `.tig` files. A .tig's variables go to the folders it
/// names (StarPilot-89's go to main, sparc and spsite); a `.89*` file's to `folder`, or to the
/// folder it names if `folder` is empty. Archived if the file says so or `archive`.
#[tauri::command(async)]
pub fn ti89_send<R: Runtime>(
  bus_number: u8,
  address: u8,
  folder: String,
  paths: Vec<String>,
  archive: bool,
  window: Window<R>,
) -> Result<SendReport, SerializedError> {
  let dev = dev_id(bus_number, address);
  // On the cable, the TI-92 Plus's and Voyage 200's files (.9x?, .v2?) too.
  let on_cable = get_cable(dev).is_some();
  let mut skipped = Vec::new();
  let mut vars = Vec::new();
  for path in &paths {
    let file_name = std::path::Path::new(path)
      .file_name()
      .map(|n| n.to_string_lossy().to_string())
      .unwrap_or_else(|| path.clone());
    let readable = if on_cable {
      files::is_variable_file_any(&file_name)
    } else {
      files::is_variable_file(&file_name)
    };
    if !readable {
      skipped.push(file_name);
      continue;
    }
    let is_group = file_name.to_ascii_lowercase().ends_with(".tig");
    let bytes = std::fs::read(path)?;
    match files::load(&bytes) {
      Ok((v, bad)) => {
        skipped.extend(bad.into_iter().map(|m| format!("{} in {}", m, file_name)));
        vars.extend(v.into_iter().map(|var| Outgoing {
          folder: if is_group || folder.is_empty() { var.folder.clone() } else { folder.clone() },
          archived: var.archived || archive,
          var,
        }));
      }
      Err(_) => skipped.push(file_name),
    }
  }
  let title = format!("Sending {} variable{}", vars.len(), if vars.len() == 1 { "" } else { "s" });
  let tracker = Tracker::new(&window, dev, &title, send_size(&vars));
  crate::run_io(&window, dev, "ti89_send", None, move || {
    if let Some(cable) = get_cable(dev) {
      let sent = send_vars_cable(&mut cable.lock().unwrap(), &tracker, &vars)?;
      return Ok(SendReport { sent, skipped });
    }
    let link = get_link(dev)?;
    let sent = send_vars(&mut link.lock().unwrap(), &tracker, &vars)?;
    Ok(SendReport { sent, skipped })
  })
}

/// StarPilot-89's registration page (SPKeyGen's calc.cgi): a POST of the code, the calculator
/// ID and product=SP89 answers with `splic.89y`, the licence signed for this calculator; a
/// refusal with the page again, its `<p class="reason">` saying why. A GET of `?file=<name>`
/// serves StarPilot-89 itself, the .tig the page links to.
const CALC_URL: &str = "https://www.starpilotllc.com/cgi-bin/spkg/calc.cgi";
/// The .tig if the page doesn't link one (calc.cgi's $SOFTWARE for StarPilot-89 4.02, December 2026).
const SOFTWARE: &str = "StarPilot-89-4.02.tig";

fn http_error(e: attohttpc::Error) -> SerializedError {
  eprintln!("ti89_register: {}", e);
  "Could not reach the StarPilot registration server. Check the internet connection.".into()
}

/// The licence for `code` on the calculator `id`, as a .89y file's bytes.
fn fetch_licence(code: &str, id: &str) -> Result<Vec<u8>, SerializedError> {
  let response = attohttpc::post(CALC_URL)
    .header("User-Agent", concat!("SP-Link/", env!("CARGO_PKG_VERSION")))
    .connect_timeout(std::time::Duration::from_secs(20))
    .read_timeout(std::time::Duration::from_secs(60))
    .form(&[("code", code), ("serno", id), ("product", "SP89")])
    .map_err(|e| SerializedError(format!("Could not prepare the registration: {}", e)))?
    .send()
    .map_err(http_error)?;
  if !response.is_success() {
    return Err(SerializedError(format!(
      "The StarPilot registration server answered {}. Please try again later.",
      response.status()
    )));
  }
  let is_file = response
    .headers()
    .get("content-type")
    .and_then(|v| v.to_str().ok())
    .map_or(false, |v| v.starts_with("application/octet-stream"));
  if !is_file {
    let page = response.text().unwrap_or_default();
    return Err(SerializedError(crate::register::reason_of(&page).unwrap_or_else(|| {
      "The StarPilot registration server gave an answer SP-Link doesn't understand. Please try again later, or contact helpdesk@starpath.com.".into()
    })));
  }
  Ok(response.bytes().map_err(http_error)?)
}

/// StarPilot-89's .tig, as the registration page links it.
fn fetch_software() -> Result<Vec<u8>, SerializedError> {
  let get = |url: &str| {
    attohttpc::get(url)
      .header("User-Agent", concat!("SP-Link/", env!("CARGO_PKG_VERSION")))
      .connect_timeout(std::time::Duration::from_secs(20))
      .read_timeout(std::time::Duration::from_secs(60))
      .send()
      .map_err(http_error)
  };
  let page = get(CALC_URL)?.text().unwrap_or_default();
  let name = page
    .split("calc.cgi?file=")
    .skip(1)
    .filter_map(|rest| rest.split('"').next())
    .find(|n| n.to_ascii_lowercase().ends_with(".tig"))
    .unwrap_or(SOFTWARE)
    .to_string();
  let response = get(&format!("{}?file={}", CALC_URL, name))?;
  let is_file = response
    .headers()
    .get("content-type")
    .and_then(|v| v.to_str().ok())
    .map_or(false, |v| v.starts_with("application/octet-stream"));
  if !response.is_success() || !is_file {
    let page = response.text().unwrap_or_default();
    return Err(SerializedError(crate::register::reason_of(&page).unwrap_or_else(|| {
      "Could not download StarPilot-89. Please try again later, or contact helpdesk@starpath.com.".into()
    })));
  }
  Ok(response.bytes().map_err(http_error)?)
}

/// Register StarPilot-89 with `code` to this calculator and install it: fetch its licence
/// (`main\splic`) and StarPilot-89 from the registration server, then send StarPilot-89's
/// variables to their folders and the licence to main, archived. Needs the HOME screen.
/// `legacy`: the user has an original StarPilot-89 code, which they type into the calculator
/// themselves; there is no licence to fetch, so `code` is ignored and only StarPilot-89 is
/// sent.
#[tauri::command(async)]
pub fn ti89_register<R: Runtime>(
  bus_number: u8,
  address: u8,
  code: String,
  legacy: bool,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let dev = dev_id(bus_number, address);
  // On the cable, greet the calculator again first, so the model, OS and ID used below are
  // those of the calculator on the cable now (it may have been swapped since it was opened).
  if let Some(cable) = get_cable(dev) {
    crate::run_io(&window, dev, "ti89_reconnect", Some(crate::QUICK_TIMEOUT), move || {
      reconnect_cable(dev, &mut cable.lock().unwrap()).map(|_| ())
    })?;
  }
  // On the cable, a calculator whose OS can't run StarPilot-89 stops here, before anything is
  // registered or sent.
  if let Some(os) = cable_os_too_old(dev) {
    return Err(SerializedError(format!(
      "StarPilot-89 needs OS 2.00 or later, and this calculator has OS {}. Update its OS \
       with TI's software first.",
      os
    )));
  }
  let title = if legacy {
    "Installing StarPilot-89"
  } else {
    "Registering and installing StarPilot-89"
  };
  // Steps before the transfer, whose size isn't known yet.
  let steps = Tracker::new(&window, dev, title, 0);
  let licence = if legacy {
    None
  } else {
    let code = crate::register::normalize_code(&code).ok_or_else(|| {
      SerializedError(
        "That registration code is not in the right form. It has 16 letters and digits, like ABCD-EFGH-JKLM-NPQR."
          .into(),
      )
    })?;
    // The ID read when the calculator was opened. The copy-protection secret: it goes only
    // to the registration server, and is never logged.
    let id = match DEVICES.read().unwrap().get(&(bus_number, address)) {
      Some(d) => match &d.state {
        DeviceState::Ti89(_, info) => info.id.clone(),
        DeviceState::Ti89Cable(_, info) => info.id.clone(),
        _ => return Err("The calculator isn't open.".into()),
      },
      None => return Err("The calculator was unplugged.".into()),
    };
    if id.len() != 14 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
      return Err("SP-Link could not read this calculator's ID.".into());
    }
    steps.step("Registering…");
    Some(
      files::load(&fetch_licence(&code, &id)?)
        .ok()
        .and_then(|(mut v, _)| if v.len() == 1 { v.pop() } else { None })
        .ok_or("The license from the registration server is not a TI-89 file. Please try again later, or contact helpdesk@starpath.com.")?,
    )
  };
  steps.step("Downloading StarPilot-89…");
  let (software, _) = files::load(&fetch_software()?)
    .map_err(|_| SerializedError("The StarPilot-89 download is damaged. Please try again.".into()))?;
  let mut vars: Vec<Outgoing> = software
    .into_iter()
    .map(|var| Outgoing { folder: var.folder.clone(), archived: var.archived, var })
    .collect();
  if let Some(licence) = licence {
    vars.push(Outgoing { folder: "main".into(), archived: true, var: licence });
  }
  let tracker = Tracker::new(&window, dev, title, send_size(&vars));
  let op = if legacy { "ti89_install" } else { "ti89_register" };
  crate::run_io(&window, dev, op, None, move || {
    if let Some(cable) = get_cable(dev) {
      send_vars_cable(&mut cable.lock().unwrap(), &tracker, &vars)?;
      return Ok(());
    }
    let link = get_link(dev)?;
    send_vars(&mut link.lock().unwrap(), &tracker, &vars)?;
    Ok(())
  })
}

/// On the cable, the OS version ("1.05") of a calculator too old for StarPilot-89; None for any
/// other calculator, or one new enough.
fn cable_os_too_old(dev: DevId) -> Option<String> {
  let os = match DEVICES.read().unwrap().get(&(dev.bus_number, dev.address)) {
    Some(d) => match &d.state {
      DeviceState::Ti89Cable(_, info) => info.os_version.clone(),
      _ => return None,
    },
    None => return None,
  };
  let mut parts = os.split('.').map(|p| p.parse::<u8>().ok());
  let version = (parts.next().flatten(), parts.next().flatten());
  match version {
    (Some(major), Some(minor)) if (major, minor) >= MIN_AMS => None,
    _ => Some(os),
  }
}

/// Delete one variable (archived or locked too).
#[tauri::command(async)]
pub fn ti89_delete<R: Runtime>(
  bus_number: u8,
  address: u8,
  folder: String,
  name: String,
  typ: u8,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let dev = dev_id(bus_number, address);
  crate::run_io(&window, dev, "ti89_delete", Some(crate::QUICK_TIMEOUT), move || {
    if let Some(cable) = get_cable(dev) {
      let mut link = cable.lock().unwrap();
      greet_if_lost(&mut link)?;
      link.delete_var(&folder, &name, typ)?;
      return Ok(());
    }
    let link = get_link(dev)?;
    link.lock().unwrap().delete_var(&folder, &name, typ)?;
    Ok(())
  })
}

/// Make a new folder.
#[tauri::command(async)]
pub fn ti89_new_folder<R: Runtime>(
  bus_number: u8,
  address: u8,
  name: String,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let dev = dev_id(bus_number, address);
  crate::run_io(&window, dev, "ti89_new_folder", Some(crate::QUICK_TIMEOUT), move || {
    let ok = !name.is_empty()
      && name.len() <= 8
      && name.chars().next().map_or(false, |c| c.is_ascii_alphabetic())
      && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
      return Err(
        "A folder name is 1 to 8 letters, digits or _, starting with a letter.".into(),
      );
    }
    if let Some(cable) = get_cable(dev) {
      let mut link = cable.lock().unwrap();
      greet_if_lost(&mut link)?;
      link.new_folder(&name)?;
      return Ok(());
    }
    let link = get_link(dev)?;
    link.lock().unwrap().new_folder(&name)?;
    Ok(())
  })
}

/// Why the folder `name` can't be deleted, going by the calculator's listing: main, a folder
/// that isn't there, or one with variables in it.
fn check_folder_empty(list: &[Entry], name: &str) -> Result<(), String> {
  if name.eq_ignore_ascii_case("main") {
    return Err("The calculator needs its main folder: it can't be deleted.".into());
  }
  if !list.iter().any(|e| e.typ == link::TYPE_FOLDER && e.name == name) {
    return Err(format!("There is no folder {} on the calculator.", name));
  }
  if list.iter().any(|e| e.typ != link::TYPE_FOLDER && e.folder == name) {
    return Err(format!(
      "The folder {} isn't empty. Delete its variables first.",
      name
    ));
  }
  Ok(())
}

/// Delete a folder, if the calculator's own listing, read now, says it is empty.
#[tauri::command(async)]
pub fn ti89_delete_folder<R: Runtime>(
  bus_number: u8,
  address: u8,
  name: String,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let dev = dev_id(bus_number, address);
  crate::run_io(&window, dev, "ti89_delete_folder", Some(crate::QUICK_TIMEOUT), move || {
    if let Some(cable) = get_cable(dev) {
      let mut link = cable.lock().unwrap();
      greet_if_lost(&mut link)?;
      check_folder_empty(&link.list()?, &name)?;
      link.delete_folder(&name)?;
      return Ok(());
    }
    let link = get_link(dev)?;
    let mut link = link.lock().unwrap();
    check_folder_empty(&link.list()?, &name)?;
    link.delete_folder(&name)?;
    Ok(())
  })
}

/// The OS SP-Link installs on a TI-89 Titanium: AMS 3.10 (2005), TI's last.
const OS_VERSION: &str = "3.10";
const OS_FILE: &str = "TI89Titanium_OS.89u";
const OS_URL: &str = "https://education.ti.com/-/media/TI89Titanium_OS.89u";
/// TI's page for it, with its licence.
const OS_PAGE: &str = "https://education.ti.com/en/software/details/en/6633925F6176419197BF6CA051F5F7B4/89ti89tioperatingsystem.html";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsTarget {
  version: &'static str,
  file: &'static str,
  page: &'static str,
  /// Offer it even to a calculator that has it: for testing the update, with
  /// SP_LINK_FORCE_OS_UPDATE=1 in the environment.
  force: bool,
}

/// The OS SP-Link offers for the TI-89 Titanium.
#[tauri::command]
pub fn ti89_os_target() -> OsTarget {
  OsTarget {
    version: OS_VERSION,
    file: OS_FILE,
    page: OS_PAGE,
    force: crate::osupdate::force_os_update(),
  }
}

/// Download the TI-89 Titanium OS from TI, with "osDownload" progress events (as the
/// Nspire's). Resolves to the file's path.
#[tauri::command(async)]
pub fn ti89_download_os<R: Runtime>(window: Window<R>) -> Result<String, SerializedError> {
  let dir = std::env::temp_dir().join("SP-Link-OS");
  std::fs::create_dir_all(&dir)?;
  let dest = dir.join(OS_FILE);
  let part = dir.join(format!("{}.part", OS_FILE));
  crate::osupdate::download(OS_URL, &part, &window).map_err(|e| {
    let _ = std::fs::remove_file(&part);
    e
  })?;
  let bytes = std::fs::read(&part)?;
  if let Err(e) = files::os_data(&bytes) {
    let _ = std::fs::remove_file(&part);
    return Err(SerializedError(format!("TI's download is not the OS SP-Link expected. {}", e)));
  }
  std::fs::rename(&part, &dest)?;
  Ok(dest.to_string_lossy().to_string())
}

/// The version of the TI-89 Titanium OS in the `.89u` file at `path`, or why it isn't one.
#[tauri::command]
pub fn ti89_os_file_version(path: String) -> Result<String, SerializedError> {
  let (version, _) = files::os_data(&std::fs::read(&path)?).map_err(SerializedError)?;
  Ok(version)
}

/// Install the OS in the `.89u` file at `path`, with a progress bar. Only a TI-89 Titanium OS,
/// and only with the batteries OK. Afterwards the calculator writes the flash on its own,
/// restarts and comes back on USB by itself; RAM variables are erased, archived ones kept.
#[tauri::command(async)]
pub fn ti89_send_os<R: Runtime>(
  bus_number: u8,
  address: u8,
  path: String,
  window: Window<R>,
) -> Result<(), SerializedError> {
  let dev = dev_id(bus_number, address);
  let (version, data) = files::os_data(&std::fs::read(&path)?).map_err(SerializedError)?;
  let title = format!("Installing OS {}", version);
  let tracker = Tracker::new(&window, dev, &title, data.len() as u64 + 1024);
  crate::run_io(&window, dev, "ti89_send_os", None, move || {
    let link = get_link(dev)?;
    let mut link = link.lock().unwrap();
    if !link.info()?.battery_ok {
      return Err(
        "The calculator's batteries are low. Replace them before updating the OS: if they run out during the update, the calculator can be left without an OS."
          .into(),
      );
    }
    tracker.step(&format!("OS {}", version));
    tracked(&mut link, &tracker, |link| Ok(link.send_os(&data)?))
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn deletes_only_empty_folders() {
    let entry = |folder: &str, name: &str, typ| Entry {
      folder: folder.into(),
      name: name.into(),
      typ,
      size: 0,
      archived: false,
      locked: false,
    };
    let list = [
      entry("", "main", link::TYPE_FOLDER),
      entry("", "full", link::TYPE_FOLDER),
      entry("full", "x", 0x0C),
      entry("", "empty", link::TYPE_FOLDER),
    ];
    assert!(check_folder_empty(&list, "empty").is_ok());
    for name in ["main", "full", "gone", "x", ""].iter() {
      assert!(check_folder_empty(&list, name).is_err(), "{}", name);
    }
  }

  #[test]
  fn download_names() {
    let var = |folder: &str, name: &str, typ| DownloadVar {
      folder: folder.into(),
      name: name.into(),
      typ,
      archived: false,
      size: 0,
      file: String::new(),
      replace: false,
    };
    let vars = [var("main", "x", 0x0C), var("sun", "X", 0x12), var("main", "y", 0x21)];
    assert_eq!(
      file_names(&vars, |t| files::type_info(t).1.to_string()),
      ["main.x.89s", "sun.X.89p", "y.89z"]
    );
    assert_eq!(file_names(&vars[2..], |t| files::ext_for("v2", t)), ["y.v2z"]);
  }
}
