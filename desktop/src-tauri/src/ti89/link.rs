//! The TI-89 Titanium's link protocol over its own USB port: DUSB ("Direct USB"), the protocol
//! of TI's USB calculators, not the DBUS of the SilverLink cable.
//!
//! Ported from TiLP's libticalcs2 (dusb_rpkt.cc, dusb_vpkt.cc, dusb_cmd.cc, calc_89t.cc;
//! GPL-2.0-or-later, https://github.com/debrouxl/tilibs), by way of the probe written to check
//! it on a real Titanium (SP-Link's work/ti89, 2026-12-05).
//!
//! Two layers: raw packets `[size u32 BE][type u8][data]`, each acknowledged, carry virtual
//! packets `[size u32 BE][type u16 BE][data]`, split to the buffer size the calculator grants.

use std::time::{Duration, Instant};

use rusb::{DeviceHandle, Direction, GlobalContext, TransferType};

// raw packet types
const RPKT_BUF_SIZE_REQ: u8 = 1;
const RPKT_BUF_SIZE_ALLOC: u8 = 2;
const RPKT_VIRT_DATA: u8 = 3;
const RPKT_VIRT_DATA_LAST: u8 = 4;
const RPKT_VIRT_DATA_ACK: u8 = 5;

// virtual packet types
const VPKT_PING: u16 = 0x0001;
const VPKT_OS_BEGIN: u16 = 0x0002;
const VPKT_OS_ACK: u16 = 0x0003;
const VPKT_OS_HEADER: u16 = 0x0004;
const VPKT_OS_DATA: u16 = 0x0005;
const VPKT_EOT_ACK: u16 = 0x0006;
const VPKT_PARM_REQ: u16 = 0x0007;
const VPKT_PARM_DATA: u16 = 0x0008;
const VPKT_DIR_REQ: u16 = 0x0009;
const VPKT_VAR_HDR: u16 = 0x000A;
const VPKT_RTS: u16 = 0x000B;
const VPKT_VAR_REQ: u16 = 0x000C;
const VPKT_VAR_CNTS: u16 = 0x000D;
const VPKT_MODIF_VAR: u16 = 0x0010;
const VPKT_MODE_SET: u16 = 0x0012;
const VPKT_DATA_ACK: u16 = 0xAA00;
const VPKT_DELAY_ACK: u16 = 0xBB00;
const VPKT_EOT: u16 = 0xDD00;
const VPKT_ERROR: u16 = 0xEE00;

const DH_SIZE: usize = 6; // virtual packet header: size u32 + type u16
const DFL_BUF_SIZE: u32 = 1024;

// parameter IDs
const PID_PRODUCT_NAME: u16 = 0x0002;
const PID_MAIN_PART_ID: u16 = 0x0003;
const PID_HW_VERSION: u16 = 0x0004;
const PID_BOOT_VERSION: u16 = 0x0009;
const PID_OS_VERSION: u16 = 0x000B;
const PID_PHYS_RAM: u16 = 0x000C;
const PID_FREE_RAM: u16 = 0x000E;
const PID_PHYS_FLASH: u16 = 0x000F;
const PID_FREE_FLASH: u16 = 0x0011;
const PID_BATTERY_ENOUGH: u16 = 0x002D;

// attribute IDs
const AID_VAR_SIZE: u16 = 0x01;
const AID_VAR_TYPE: u16 = 0x02;
const AID_ARCHIVED: u16 = 0x03;
const AID_VAR_VERSION: u16 = 0x08;
const AID_DATATYPE: u16 = 0x11;
const AID_LOCKED: u16 = 0x41;

/// A variable type that is a folder in a listing.
pub const TYPE_FOLDER: u8 = 0x1F;

/// What can go wrong talking to the calculator.
#[derive(Debug)]
pub enum Error {
  /// The calculator answered with an error packet: its code.
  Calc(u16),
  /// USB itself failed.
  Usb(rusb::Error),
  /// The calculator said something SP-Link did not expect.
  Protocol(String),
}

impl std::fmt::Display for Error {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      // TiLP's dusb_cmd.cc error codes.
      Error::Calc(0x0034) => write!(
        f,
        "The calculator is busy. If StarPilot-89 is running, quit it by pressing ON on the \
         calculator. Then make sure the calculator shows its HOME screen, and try again."
      ),
      Error::Calc(0x0012) => write!(f, "The calculator won't overwrite it: the variable is locked or archived."),
      Error::Calc(0x0004) => write!(f, "The calculator doesn't have that variable."),
      Error::Calc(code) => write!(f, "The calculator refused (error {:#06x}).", code),
      Error::Usb(rusb::Error::NoDevice) => write!(f, "The calculator was unplugged."),
      Error::Usb(rusb::Error::Timeout) => write!(f, "The calculator is not answering."),
      Error::Usb(e) => write!(f, "USB error: {}", e),
      Error::Protocol(s) => write!(f, "Unexpected answer from the calculator: {}", s),
    }
  }
}

impl std::error::Error for Error {}

impl From<rusb::Error> for Error {
  fn from(e: rusb::Error) -> Self {
    Error::Usb(e)
  }
}

pub type Result<T> = std::result::Result<T, Error>;

fn protocol<T>(s: String) -> Result<T> {
  Err(Error::Protocol(s))
}

/// What the calculator says about itself.
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
  pub name: String,
  /// "3.10"
  pub os_version: String,
  /// "2.01b24"
  pub boot_version: String,
  pub hw_version: u64,
  /// The calculator's ID: 14 hex digits. The copy-protection secret: never log it.
  pub id: String,
  pub ram_total: u64,
  pub ram_free: u64,
  pub flash_total: u64,
  pub flash_free: u64,
  pub battery_ok: bool,
}

/// One entry of a listing: a folder (`typ` TYPE_FOLDER, `folder` empty) or a variable.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
  pub folder: String,
  pub name: String,
  pub typ: u8,
  pub size: u32,
  pub archived: bool,
  pub locked: bool,
}

/// An open link to a TI-89 Titanium.
pub struct Link {
  h: DeviceHandle<GlobalContext>,
  ep_in: u8,
  ep_out: u8,
  max_ps: usize,
  /// The raw packet payload size the calculator granted.
  maxlen: usize,
  rbuf: Vec<u8>,
  rpos: usize,
  timeout: Duration,
  /// Told the size of each raw packet of a virtual packet sent or received, for a progress bar.
  progress: Option<Box<dyn FnMut(usize) + Send>>,
}

impl Link {
  /// Open the calculator, claim its interface, and greet it (mode set).
  pub fn open(device: &rusb::Device<GlobalContext>) -> Result<Link> {
    let cfg = device
      .active_config_descriptor()
      .or_else(|_| device.config_descriptor(0))?;
    let (mut ep_in, mut ep_out, mut max_ps) = (0u8, 0u8, 64usize);
    for iface in cfg.interfaces() {
      for d in iface.descriptors() {
        for ep in d.endpoint_descriptors() {
          if ep.transfer_type() == TransferType::Bulk {
            match ep.direction() {
              Direction::In => ep_in = ep.address(),
              Direction::Out => {
                ep_out = ep.address();
                max_ps = ep.max_packet_size() as usize;
              }
            }
          }
        }
      }
    }
    if ep_in == 0 || ep_out == 0 {
      return protocol("no bulk endpoints".into());
    }
    let mut h = device.open()?;
    let _ = h.set_active_configuration(1);
    h.claim_interface(0)?;
    let _ = h.clear_halt(ep_out);
    let _ = h.clear_halt(ep_in);
    let mut link = Link {
      h,
      ep_in,
      ep_out,
      max_ps,
      maxlen: 0,
      rbuf: Vec::new(),
      rpos: 0,
      timeout: Duration::from_secs(5),
      progress: None,
    };
    link.mode_set_normal()?;
    Ok(link)
  }

  /// Report the bytes moved from now on to `f`, or stop with None.
  pub fn set_progress(&mut self, f: Option<Box<dyn FnMut(usize) + Send>>) {
    self.progress = f;
  }

  fn report(&mut self, n: usize) {
    if let Some(f) = self.progress.as_mut() {
      f(n);
    }
  }

  // ---- bytes ----

  fn write(&mut self, data: &[u8]) -> Result<()> {
    let n = self.h.write_bulk(self.ep_out, data, self.timeout)?;
    if n != data.len() {
      return protocol(format!("short write {}/{}", n, data.len()));
    }
    Ok(())
  }

  fn read_exact(&mut self, out: &mut [u8]) -> Result<()> {
    let mut got = 0;
    let start = Instant::now();
    while got < out.len() {
      if self.rpos >= self.rbuf.len() {
        // The 89T sends zero-length packets after some transfers: read again.
        let mut tmp = vec![0u8; self.max_ps.max(64) * 16];
        match self.h.read_bulk(self.ep_in, &mut tmp, self.timeout)? {
          0 => {
            if start.elapsed() > self.timeout * 2 {
              return Err(Error::Usb(rusb::Error::Timeout));
            }
            continue;
          }
          n => {
            tmp.truncate(n);
            self.rbuf = tmp;
            self.rpos = 0;
          }
        }
      }
      let take = (self.rbuf.len() - self.rpos).min(out.len() - got);
      out[got..got + take].copy_from_slice(&self.rbuf[self.rpos..self.rpos + take]);
      self.rpos += take;
      got += take;
    }
    Ok(())
  }

  // ---- raw packets ----

  fn send_raw(&mut self, typ: u8, data: &[u8]) -> Result<()> {
    let mut b = Vec::with_capacity(5 + data.len());
    b.extend_from_slice(&(data.len() as u32).to_be_bytes());
    b.push(typ);
    b.extend_from_slice(data);
    self.write(&b)
  }

  fn recv_raw(&mut self) -> Result<(u8, Vec<u8>)> {
    let mut hdr = [0u8; 5];
    self.read_exact(&mut hdr)?;
    let size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
    if size > 0x10000 {
      return protocol(format!("raw packet of {} bytes", size));
    }
    let mut data = vec![0u8; size];
    self.read_exact(&mut data)?;
    Ok((hdr[4], data))
  }

  fn negotiate(&mut self, size: u32) -> Result<()> {
    self.send_raw(RPKT_BUF_SIZE_REQ, &size.to_be_bytes())?;
    let (t, d) = self.recv_raw()?;
    if t != RPKT_BUF_SIZE_ALLOC || d.len() != 4 {
      return protocol(format!("buffer size: raw type {}, {} bytes", t, d.len()));
    }
    self.maxlen = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as usize;
    Ok(())
  }

  fn send_ack(&mut self) -> Result<()> {
    self.send_raw(RPKT_VIRT_DATA_ACK, &[0xE0, 0x00])
  }

  fn recv_ack(&mut self) -> Result<()> {
    let (mut t, mut d) = self.recv_raw()?;
    if t == RPKT_BUF_SIZE_REQ && d.len() == 4 {
      // The calculator asks for a buffer size: grant it.
      let sz = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
      self.send_raw(RPKT_BUF_SIZE_ALLOC, &sz.to_be_bytes())?;
      self.maxlen = sz as usize;
      let r = self.recv_raw()?;
      t = r.0;
      d = r.1;
    }
    if t != RPKT_VIRT_DATA_ACK || d.len() != 2 {
      return protocol(format!("ack: raw type {}, {} bytes", t, d.len()));
    }
    Ok(())
  }

  // ---- virtual packets ----

  fn send_vpkt(&mut self, typ: u16, data: &[u8]) -> Result<()> {
    let mut whole = Vec::with_capacity(DH_SIZE + data.len());
    whole.extend_from_slice(&(data.len() as u32).to_be_bytes());
    whole.extend_from_slice(&typ.to_be_bytes());
    whole.extend_from_slice(data);
    let chunks: Vec<Vec<u8>> = whole.chunks(self.maxlen.max(1)).map(|c| c.to_vec()).collect();
    let n = chunks.len();
    for (i, c) in chunks.into_iter().enumerate() {
      let last = i + 1 == n;
      self.send_raw(if last { RPKT_VIRT_DATA_LAST } else { RPKT_VIRT_DATA }, &c)?;
      // libticalcs' workaround_send for the 89T: a zero-length write after a last raw packet
      // whose total length is a multiple of 64, for virtual packets over 1076 bytes.
      if last && data.len() > 1076 && (c.len() + 5) % 64 == 0 {
        self.write(&[])?;
      }
      self.recv_ack()?;
      self.report(c.len());
    }
    Ok(())
  }

  fn recv_vpkt(&mut self) -> Result<(u16, Vec<u8>)> {
    loop {
      let mut buf = Vec::new();
      let mut typ = 0u16;
      let mut first = true;
      loop {
        let (t, d) = self.recv_raw()?;
        if t != RPKT_VIRT_DATA && t != RPKT_VIRT_DATA_LAST {
          return protocol(format!("raw packet type {}", t));
        }
        self.report(d.len());
        if first {
          if d.len() < DH_SIZE {
            return protocol("short first raw packet".into());
          }
          typ = u16::from_be_bytes([d[4], d[5]]);
          buf.extend_from_slice(&d[DH_SIZE..]);
          first = false;
        } else {
          buf.extend_from_slice(&d);
        }
        self.send_ack()?;
        if t == RPKT_VIRT_DATA_LAST {
          break;
        }
      }
      if typ == VPKT_DELAY_ACK && buf.len() >= 4 {
        let us = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]).min(400_000);
        std::thread::sleep(Duration::from_micros(us as u64));
        continue;
      }
      if typ == VPKT_ERROR {
        let code = if buf.len() >= 2 { u16::from_be_bytes([buf[0], buf[1]]) } else { 0 };
        return Err(Error::Calc(code));
      }
      return Ok((typ, buf));
    }
  }

  fn expect(&mut self, want: u16) -> Result<Vec<u8>> {
    let (t, b) = self.recv_vpkt()?;
    if t != want {
      return protocol(format!("{:#06x} instead of {:#06x}", t, want));
    }
    Ok(b)
  }

  // ---- commands ----

  fn mode_set_normal(&mut self) -> Result<()> {
    self.mode_set([3, 1, 0, 0, 0x07d0]) // DUSB_MODE_NORMAL
  }

  fn mode_set(&mut self, mode: [u16; 5]) -> Result<()> {
    self.negotiate(DFL_BUF_SIZE)?;
    let mut d = Vec::new();
    for m in mode.iter() {
      d.extend_from_slice(&m.to_be_bytes());
    }
    self.send_vpkt(VPKT_PING, &d)?;
    self.expect(VPKT_MODE_SET)?;
    Ok(())
  }

  /// Install an OS: `data` is a `.89u` file's data part (`files::os_data`). TiLP's
  /// calc_89t.cc send_os: mode BASIC, OS begin, the header (from offset 6 to 6 bytes before
  /// the first CC CC CC CC), the data in 8 KB blocks, EOT. Afterwards the calculator writes
  /// the flash on its own (a minute or two), restarts, and comes back on USB as a new device.
  /// RAM variables are erased; archived ones survive.
  pub fn send_os(&mut self, data: &[u8]) -> Result<()> {
    let cc = (6..data.len().saturating_sub(4))
      .find(|&i| data[i..i + 4] == [0xCC; 4])
      .filter(|&i| i >= 12)
      .ok_or_else(|| Error::Protocol("no CC CC CC CC marker in the OS".into()))?;
    let header = &data[6..cc - 6];
    self.mode_set([2, 1, 0, 0, 0x0fa0])?; // DUSB_MODE_BASIC
    let mut begin = vec![0u8; 11];
    begin[7..11].copy_from_slice(&(data.len() as u32).to_be_bytes());
    self.send_vpkt(VPKT_OS_BEGIN, &begin)?;
    self.expect(VPKT_OS_ACK)?;
    self.send_vpkt(VPKT_OS_HEADER, header)?;
    self.expect(VPKT_OS_ACK)?;
    for block in data.chunks(0x2000) {
      self.send_vpkt(VPKT_OS_DATA, block)?;
      self.expect(VPKT_DATA_ACK)?;
    }
    self.send_vpkt(VPKT_EOT, &[])?;
    std::thread::sleep(Duration::from_millis(500));
    self.expect(VPKT_EOT_ACK)?;
    Ok(())
  }

  fn params(&mut self, pids: &[u16]) -> Result<Vec<(u16, Option<Vec<u8>>)>> {
    let mut d = Vec::new();
    d.extend_from_slice(&(pids.len() as u16).to_be_bytes());
    for p in pids {
      d.extend_from_slice(&p.to_be_bytes());
    }
    self.send_vpkt(VPKT_PARM_REQ, &d)?;
    let b = self.expect(VPKT_PARM_DATA)?;
    let get = |j: usize, n: usize| -> Result<&[u8]> {
      b.get(j..j + n)
        .ok_or_else(|| Error::Protocol("short parameter data".into()))
    };
    let n = u16::from_be_bytes(get(0, 2)?.try_into_2()) as usize;
    let mut j = 2;
    let mut out = Vec::new();
    for _ in 0..n {
      let h = get(j, 3)?;
      let id = u16::from_be_bytes([h[0], h[1]]);
      let ok = h[2] == 0;
      j += 3;
      if ok {
        let sz = u16::from_be_bytes(get(j, 2)?.try_into_2()) as usize;
        j += 2;
        out.push((id, Some(get(j, sz)?.to_vec())));
        j += sz;
      } else {
        out.push((id, None));
      }
    }
    Ok(out)
  }

  /// The calculator's name, versions, ID, memory and battery.
  pub fn info(&mut self) -> Result<Info> {
    let mut info = Info::default();
    let be = |v: &[u8]| v.iter().fold(0u64, |a, &x| (a << 8) | x as u64);
    for (id, v) in self.params(&[
      PID_PRODUCT_NAME,
      PID_MAIN_PART_ID,
      PID_HW_VERSION,
      PID_BOOT_VERSION,
      PID_OS_VERSION,
      PID_PHYS_RAM,
      PID_FREE_RAM,
      PID_PHYS_FLASH,
      PID_FREE_FLASH,
      PID_BATTERY_ENOUGH,
    ])? {
      let v = match v {
        Some(v) => v,
        None => continue,
      };
      match id {
        PID_PRODUCT_NAME => {
          info.name = String::from_utf8_lossy(&v).trim_end_matches('\0').to_string()
        }
        // libticalcs: 5 characters at 1, 5 at 7, 4 at 13.
        PID_MAIN_PART_ID if v.len() >= 18 => {
          let s = |a: usize, n: usize| String::from_utf8_lossy(&v[a..a + n]).into_owned();
          info.id = format!("{}{}{}", s(1, 5), s(7, 5), s(13, 4));
        }
        PID_HW_VERSION if v.len() == 2 => info.hw_version = be(&v) + 1,
        PID_BOOT_VERSION if v.len() == 4 => {
          info.boot_version = format!("{}.{:02}b{}", v[1], v[2], v[3])
        }
        PID_OS_VERSION if v.len() == 4 => info.os_version = format!("{}.{:02}", v[1], v[2]),
        PID_PHYS_RAM => info.ram_total = be(&v),
        PID_FREE_RAM => info.ram_free = be(&v),
        PID_PHYS_FLASH => info.flash_total = be(&v),
        PID_FREE_FLASH => info.flash_free = be(&v),
        PID_BATTERY_ENOUGH => info.battery_ok = v.get(0) == Some(&1),
        _ => {}
      }
    }
    Ok(info)
  }

  /// Every folder and variable.
  pub fn list(&mut self) -> Result<Vec<Entry>> {
    let aids = [AID_VAR_TYPE, AID_ARCHIVED, AID_VAR_SIZE, AID_LOCKED];
    let mut d = Vec::new();
    d.extend_from_slice(&(aids.len() as u32).to_be_bytes());
    for a in aids.iter() {
      d.extend_from_slice(&a.to_be_bytes());
    }
    d.extend_from_slice(&[0, 1, 0, 1, 0, 1, 1]);
    self.send_vpkt(VPKT_DIR_REQ, &d)?;
    let mut out = Vec::new();
    loop {
      let (t, b) = self.recv_vpkt()?;
      if t == VPKT_EOT {
        break;
      }
      if t != VPKT_VAR_HDR {
        return protocol(format!("{:#06x} in a listing", t));
      }
      let e = parse_entry(&b).ok_or_else(|| Error::Protocol("bad listing entry".into()))?;
      if !e.name.is_empty() {
        out.push(e);
      }
    }
    Ok(out)
  }

  /// One variable's contents, as stored (`[size u16 BE][...]`). Needs the HOME screen.
  pub fn get_var(&mut self, folder: &str, name: &str, typ: u8) -> Result<Vec<u8>> {
    let mut d = Vec::new();
    push_name(&mut d, folder);
    push_name(&mut d, name);
    d.extend_from_slice(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF]);
    let aids = [AID_ARCHIVED, AID_VAR_VERSION, AID_LOCKED];
    d.extend_from_slice(&(aids.len() as u16).to_be_bytes());
    for a in aids.iter() {
      d.extend_from_slice(&a.to_be_bytes());
    }
    d.extend_from_slice(&1u16.to_be_bytes()); // one attribute: the data type
    d.extend_from_slice(&AID_DATATYPE.to_be_bytes());
    d.extend_from_slice(&4u16.to_be_bytes());
    d.extend_from_slice(&[0xF0, 0x0C, 0x00, typ]);
    d.extend_from_slice(&[0, 0]);
    self.send_vpkt(VPKT_VAR_REQ, &d)?;
    self.expect(VPKT_VAR_HDR)?;
    self.expect(VPKT_VAR_CNTS)
  }

  /// Send one variable (`data` as stored). An existing one must be deleted first: the
  /// calculator refuses to overwrite an archived or locked copy (error 0x0012). Needs HOME.
  pub fn send_var(
    &mut self,
    folder: &str,
    name: &str,
    typ: u8,
    data: &[u8],
    archived: bool,
  ) -> Result<()> {
    let size = data.len() as u32;
    if size & 1 == 0 {
      self.mode_set_normal()?;
    }
    let mut d = Vec::new();
    push_name(&mut d, folder);
    push_name(&mut d, name);
    d.extend_from_slice(&size.to_be_bytes());
    d.push(0x01);
    let attrs: [(u16, Vec<u8>); 4] = [
      (AID_VAR_TYPE, vec![0xF0, 0x0C, 0x00, typ]),
      (AID_ARCHIVED, vec![archived as u8]),
      (AID_VAR_VERSION, vec![0, 0, 0, 0]),
      (AID_LOCKED, vec![0]),
    ];
    d.extend_from_slice(&(attrs.len() as u16).to_be_bytes());
    for (id, v) in attrs.iter() {
      d.extend_from_slice(&id.to_be_bytes());
      d.extend_from_slice(&(v.len() as u16).to_be_bytes());
      d.extend_from_slice(v);
    }
    self.send_vpkt(VPKT_RTS, &d)?;
    self.expect(VPKT_DATA_ACK)?;
    if size & 1 == 1 {
      // Odd size: negotiate an even, smaller buffer first (TiLP's heuristic).
      let ps = ((size / 10) & !1).max(0x3a);
      self.negotiate(ps)?;
    }
    self.send_vpkt(VPKT_VAR_CNTS, data)?;
    self.expect(VPKT_DATA_ACK)?;
    self.send_vpkt(VPKT_EOT, &[])
  }

  /// Delete one variable, archived or locked too ("ignore protection"). Needs HOME.
  pub fn delete_var(&mut self, folder: &str, name: &str, typ: u8) -> Result<()> {
    let mut d = Vec::new();
    push_name(&mut d, folder);
    push_name(&mut d, name);
    d.extend_from_slice(&1u16.to_be_bytes());
    d.extend_from_slice(&AID_DATATYPE.to_be_bytes());
    d.extend_from_slice(&4u16.to_be_bytes());
    d.extend_from_slice(&[0xF0, 0x0C, 0x00, typ]);
    d.push(0x01); // ignore protection
    d.push(0); // no destination folder
    d.push(0); // no destination name
    d.extend_from_slice(&0u16.to_be_bytes());
    self.send_vpkt(VPKT_MODIF_VAR, &d)?;
    self.expect(VPKT_DATA_ACK)?;
    Ok(())
  }

  /// Delete a folder. The calculator refuses one with variables in it (error 0x0011). Needs HOME.
  pub fn delete_folder(&mut self, folder: &str) -> Result<()> {
    self.delete_var(folder, "", TYPE_FOLDER)
  }

  /// A new folder: the calculator makes one when a variable is sent into it, so send TiLP's
  /// throwaway expression `a1234567` into it and delete it again (calc_89t.cc new_folder).
  /// Needs HOME.
  pub fn new_folder(&mut self, folder: &str) -> Result<()> {
    const NAME: &str = "a1234567";
    const DATA: [u8; 16] = [
      0x00, 0x00, 0x00, 0x00, 0x00, 0x0A, 0x40, 0x00, 0x21, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
      0x23,
    ];
    self.send_var(folder, NAME, 0x00, &DATA, false)?;
    self.delete_var(folder, NAME, 0x00)
  }
}

trait TryInto2 {
  fn try_into_2(&self) -> [u8; 2];
}

impl TryInto2 for [u8] {
  fn try_into_2(&self) -> [u8; 2] {
    [self[0], self[1]]
  }
}

fn push_name(d: &mut Vec<u8>, s: &str) {
  d.push(s.len() as u8);
  if !s.is_empty() {
    d.extend_from_slice(s.as_bytes());
    d.push(0);
  }
}

/// A listing entry: `[len][name\0]` for the folder and the name, then the attributes.
fn parse_entry(b: &[u8]) -> Option<Entry> {
  let mut j = 0;
  let cstr = |j: &mut usize| -> Option<String> {
    let len = *b.get(*j)? as usize;
    *j += 1;
    if len == 0 {
      return Some(String::new());
    }
    let s = String::from_utf8_lossy(b.get(*j..*j + len)?).into_owned();
    *j += len + 1;
    Some(s)
  };
  let folder = cstr(&mut j)?;
  let name = cstr(&mut j)?;
  let nattr = u16::from_be_bytes([*b.get(j)?, *b.get(j + 1)?]) as usize;
  j += 2;
  let mut e = Entry {
    folder,
    name,
    typ: 0,
    size: 0,
    archived: false,
    locked: false,
  };
  for _ in 0..nattr {
    let id = u16::from_be_bytes([*b.get(j)?, *b.get(j + 1)?]);
    let ok = *b.get(j + 2)? == 0;
    j += 3;
    if !ok {
      continue;
    }
    let sz = u16::from_be_bytes([*b.get(j)?, *b.get(j + 1)?]) as usize;
    j += 2;
    let v = b.get(j..j + sz)?;
    j += sz;
    match id {
      AID_VAR_TYPE if sz == 4 => e.typ = v[3],
      AID_VAR_SIZE if sz == 4 => e.size = u32::from_be_bytes([v[0], v[1], v[2], v[3]]),
      AID_ARCHIVED if sz >= 1 => e.archived = v[0] != 0,
      AID_LOCKED if sz >= 1 => e.locked = v[0] != 0,
      _ => {}
    }
  }
  // A folder comes as its name and an empty variable name (calc_89t.cc get_dirlist).
  if e.typ == TYPE_FOLDER {
    e.name = std::mem::take(&mut e.folder);
  }
  Some(e)
}

#[cfg(test)]
mod tests {
  #[test]
  fn parse_entry() {
    // folder "main", name "x", one attribute: type 0x0C (STR), size 4.
    let mut b = vec![4];
    b.extend_from_slice(b"main\0");
    b.push(1);
    b.extend_from_slice(b"x\0");
    b.extend_from_slice(&[0, 2]);
    b.extend_from_slice(&[0, 0x02, 0, 0, 4, 0xF0, 0x0C, 0x00, 0x0C]);
    b.extend_from_slice(&[0, 0x01, 0, 0, 4, 0, 0, 0, 24]);
    let e = super::parse_entry(&b).unwrap();
    assert_eq!((e.folder.as_str(), e.name.as_str(), e.typ, e.size), ("main", "x", 0x0C, 24));
    assert!(super::parse_entry(&b[..5]).is_none());
  }

  #[test]
  fn parse_folder_entry() {
    // As a Titanium sends the folder "main", empty or not: no variable name, type 0x1F.
    let mut b = vec![4];
    b.extend_from_slice(b"main\0");
    b.push(0);
    b.extend_from_slice(&[0, 4]);
    b.extend_from_slice(&[0, 0x02, 0, 0, 4, 0xF0, 0x04, 0x00, 0x1F]);
    b.extend_from_slice(&[0, 0x03, 0, 0, 1, 0]);
    b.extend_from_slice(&[0, 0x01, 0, 0, 4, 0, 0, 0, 12]);
    b.extend_from_slice(&[0, 0x41, 0, 0, 1, 0]);
    let e = super::parse_entry(&b).unwrap();
    assert_eq!((e.folder.as_str(), e.name.as_str(), e.typ), ("", "main", super::TYPE_FOLDER));
  }
}
