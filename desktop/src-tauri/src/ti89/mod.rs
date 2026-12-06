//! The TI-89 Titanium, over its own USB port (PID e004).
//!
//! Its files are variables in folders (one level), each with a type, in RAM or archived in
//! flash, not a file system like the Nspire's: so it has its own commands, and the window its
//! own view. The link protocol is in `link`, the `.89*` / `.tig` files in `files`.
//!
//! Variable transfers need the calculator on its HOME screen: away from it, it answers "busy"
//! (0x0034), and the message says to press HOME.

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

/// Open the calculator and read its info.
#[tauri::command(async)]
pub fn ti89_open<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<Info, SerializedError> {
  let dev = dev_id(bus_number, address);
  crate::run_io(&window, dev, "ti89_open", Some(crate::OPEN_TIMEOUT), move || {
    let device = match DEVICES.read().unwrap().get(&(bus_number, address)) {
      Some(d) if matches!(d.state, DeviceState::Closed) => d.device.clone(),
      Some(_) => return Err("Already open".into()),
      None => return Err("The calculator was unplugged.".into()),
    };
    let mut link = Link::open(&device)?;
    let info = link.info()?;
    let mut devices = DEVICES.write().unwrap();
    let d = devices
      .get_mut(&(bus_number, address))
      .ok_or("The calculator was unplugged.")?;
    d.state = DeviceState::Ti89(Arc::new(Mutex::new(link)), info.clone());
    Ok(info)
  })
}

/// Read the calculator's info again (memory free changes with every transfer).
#[tauri::command(async)]
pub fn ti89_info<R: Runtime>(
  bus_number: u8,
  address: u8,
  window: Window<R>,
) -> Result<Info, SerializedError> {
  let dev = dev_id(bus_number, address);
  crate::run_io(&window, dev, "ti89_info", Some(crate::QUICK_TIMEOUT), move || {
    let link = get_link(dev)?;
    let info = link.lock().unwrap().info()?;
    Ok(info)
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

/// A variable to download.
#[derive(serde::Deserialize)]
pub struct DownloadVar {
  folder: String,
  name: String,
  typ: u8,
  archived: bool,
  size: u32,
}

/// Save variables as `.89*` files in the folder `dir`, named `name.89p` and so on (or
/// `folder.name.89p` when two have the same name), with a progress bar.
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
    let link = get_link(dev)?;
    let mut link = link.lock().unwrap();
    tracked(&mut link, &tracker, |link| {
      for v in &vars {
        tracker.step(&format!("{}\\{}", v.folder, v.name));
        let data = link.get_var(&v.folder, &v.name, v.typ)?;
        let ext = files::type_info(v.typ).1;
        let twice = vars.iter().filter(|o| o.name.eq_ignore_ascii_case(&v.name)).count() > 1;
        let file = if twice {
          format!("{}.{}.{}", v.folder, v.name, ext)
        } else {
          format!("{}.{}", v.name, ext)
        };
        let dest = std::path::Path::new(&dir).join(file);
        std::fs::write(&dest, files::write_89(&v.folder, &v.name, v.typ, v.archived, &data))?;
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
  let mut skipped = Vec::new();
  let mut vars = Vec::new();
  for path in &paths {
    let file_name = std::path::Path::new(path)
      .file_name()
      .map(|n| n.to_string_lossy().to_string())
      .unwrap_or_else(|| path.clone());
    if !files::is_variable_file(&file_name) {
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
/// The .tig if the page doesn't link one (calc.cgi's $SOFTWARE in December 2026).
const SOFTWARE: &str = "StarPilot-89-4.01.tig";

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
        .ok_or("The licence from the registration server is not a TI-89 file. Please try again later, or contact helpdesk@starpath.com.")?,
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
    let link = get_link(dev)?;
    send_vars(&mut link.lock().unwrap(), &tracker, &vars)?;
    Ok(())
  })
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
    let link = get_link(dev)?;
    link.lock().unwrap().new_folder(&name)?;
    Ok(())
  })
}

/// The OS SP-Link installs on a TI-89 Titanium: AMS 3.10 (2005), TI's last.
const OS_VERSION: &str = "3.10";
const OS_FILE: &str = "TI89Titanium_OS.89u";
const OS_URL: &str = "https://education.ti.com/download/en/ed-tech/6633925F6176419197BF6CA051F5F7B4/1220AE887C2944FB824D351577A13021/TI89Titanium_OS.89u";
/// TI's page for it, with its licence.
const OS_PAGE: &str = "https://education.ti.com/en/software/details/en/6633925f6176419197bf6ca051f5f7b4/89ti89tioperatingsystem";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsTarget {
  version: &'static str,
  file: &'static str,
  page: &'static str,
  /// Offer it even to a calculator that has it: for testing the update, with
  /// SP_LINK_FORCE_TI89_OS_UPDATE=1 in the environment.
  force: bool,
}

/// The OS SP-Link offers for the TI-89 Titanium.
#[tauri::command]
pub fn ti89_os_target() -> OsTarget {
  OsTarget {
    version: OS_VERSION,
    file: OS_FILE,
    page: OS_PAGE,
    force: std::env::var_os("SP_LINK_FORCE_TI89_OS_UPDATE").is_some(),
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
