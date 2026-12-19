//! The TI-89, TI-92 Plus and Voyage 200 on TI's SilverLink cable (TI-GRAPH LINK USB, PID
//! e001), and a TI-89 Titanium plugged into the cable rather than into USB.
//!
//! The cable carries the calculators' link-port protocol, DBUS, not the DUSB of the Titanium's
//! own USB port (`link`). Ported from TiLP's tilibs (GPL-2.0-or-later,
//! https://github.com/debrouxl/tilibs, 6dba390): libticables linux/link_usb1.cc (the cable),
//! libticalcs dbus_pkt.cc, cmd68k.cc and calc_9x.cc (the protocol), by way of the probe that
//! checked it on a real TI-89 and Titanium (SP-Link's work/ti89/probe9x, 2026-12-17).
//!
//! A packet is `[machine ID][command][length u16 LE][data][checksum u16 LE]`, or the four bytes
//! `[machine ID][command][status u16 LE]` with no data. Every packet is acknowledged.
//!
//! The cable enumerates the same with or without a calculator on it, so `Link::open` asks
//! whether one is there (RDY) and which (VER) before anything else, and everything here reads
//! before it writes: model, OS version and ID first, and a listing that doesn't add up is an
//! error rather than a guess. The TI-92 Plus and Voyage 200 are built from TiLP's tables and
//! have not been tried on a real calculator.

use std::time::{Duration, Instant};

use rusb::{DeviceHandle, Direction, GlobalContext, TransferType};

use super::link::{Entry, Info, TYPE_FOLDER};

/// The SilverLink's USB product ID (vendor 0451, Texas Instruments): ticables.h PID_TIGLUSB.
pub const PID_SILVERLINK: u16 = 0xE001;

// Machine IDs (dbus_pkt.h). The PC uses 0x00 until it knows the calculator, then 0x08 for all
// four models.
const MID_PC_ANY: u8 = 0x00;
const MID_PC: u8 = 0x08;
const MID_TI89: u8 = 0x98; // TI-89 and TI-89 Titanium
const MID_TI92P: u8 = 0x88; // TI-92 Plus and Voyage 200

// Commands.
const CMD_VAR: u8 = 0x06;
const CMD_CTS: u8 = 0x09;
const CMD_XDP: u8 = 0x15;
const CMD_VER: u8 = 0x2D;
const CMD_SKP: u8 = 0x36;
const CMD_SID: u8 = 0x47;
const CMD_ACK: u8 = 0x56;
const CMD_ERR: u8 = 0x5A;
const CMD_RDY: u8 = 0x68;
const CMD_KEY: u8 = 0x87;
const CMD_DEL: u8 = 0x88;
const CMD_EOT: u8 = 0x92;
const CMD_REQ: u8 = 0xA2;
const CMD_ERR2: u8 = 0xB4;
const CMD_IND: u8 = 0xB7;
const CMD_RTS: u8 = 0xC9;

// Request types (types89.h).
const TYPE_RDIR: u8 = 0x1A;
const TYPE_LDIR: u8 = 0x1B;
const TYPE_IDLIST: u8 = 0x22;
const TYPE_APPL: u8 = 0x24;
/// Sent in place of a variable's type to have it archived (calc_9x.cc send_var).
const TYPE_ARCHIVED: u8 = 0x27;

// Listing attributes (tifiles.h).
const ATTR_LOCKED: u8 = 1;
const ATTR_ARCHIVED: u8 = 3;

/// The largest variable a packet can carry: its length is 16 bits, and the data goes with 4
/// bytes in front.
const MAX_VAR_SIZE: usize = 0xFFFF - 4;

/// A calculator the cable can talk to: VER's hardware byte (calc_9x.cc get_version).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
  Ti89,
  Ti89Titanium,
  Ti92Plus,
  Voyage200,
}

impl Model {
  pub fn name(self) -> &'static str {
    match self {
      Model::Ti89 => "TI-89",
      Model::Ti89Titanium => "TI-89 Titanium",
      Model::Ti92Plus => "TI-92 Plus",
      Model::Voyage200 => "Voyage 200",
    }
  }

  /// Tried with SP-Link on a real calculator.
  pub fn tested(self) -> bool {
    matches!(self, Model::Ti89 | Model::Ti89Titanium)
  }

  /// Its files' endings: "89" (.89p ...), "9x" for the TI-92 Plus, "v2" for the Voyage 200
  /// (TiLP's libtifiles).
  pub fn file_prefix(self) -> &'static str {
    match self {
      Model::Ti89 | Model::Ti89Titanium => "89",
      Model::Ti92Plus => "9x",
      Model::Voyage200 => "v2",
    }
  }

  /// Its files' signature, the first 8 bytes (libtifiles files9x.cc).
  pub fn signature(self) -> &'static [u8; 8] {
    match self {
      Model::Ti89 | Model::Ti89Titanium => b"**TI89**",
      Model::Ti92Plus => b"**TI92P*",
      Model::Voyage200 => b"**V200**",
    }
  }

  /// The calculator's HOME key, for messages: the TI-92 Plus and Voyage 200 have none, and
  /// use ◆ then Q.
  fn home(self) -> &'static str {
    match self {
      Model::Ti89 | Model::Ti89Titanium => "HOME",
      Model::Ti92Plus | Model::Voyage200 => "◆ then Q (HOME)",
    }
  }

  /// The machine ID it answers with.
  fn mid(self) -> u8 {
    match self {
      Model::Ti89 | Model::Ti89Titanium => MID_TI89,
      Model::Ti92Plus | Model::Voyage200 => MID_TI92P,
    }
  }

  /// A listing entry's length: the Voyage 200's are 8 bytes longer (calc_9x.cc get_dirlist).
  fn entry_len(self) -> usize {
    match self {
      Model::Voyage200 => 22,
      _ => 14,
    }
  }
}

/// What can go wrong talking to the calculator.
#[derive(Debug)]
pub enum Error {
  /// Nothing answered on the cable (no calculator, off, or not listening), and what each try
  /// got, for the log.
  NoAnswer(String),
  /// The calculator said it is busy (not on its HOME screen).
  Busy(Model),
  /// The calculator turned the request down (SKP): its code (cmd68k.cc dbus_errors).
  Refused(u8),
  /// The calculator didn't have the variable asked for.
  Missing,
  /// A variable too big for the link.
  TooBig(usize),
  /// USB itself failed.
  Usb(rusb::Error),
  /// The calculator said something SP-Link did not expect.
  Protocol(String),
}

impl std::fmt::Display for Error {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Error::NoAnswer(_) => write!(
        f,
        "The calculator doesn't answer. Make sure it is on and showing its HOME screen, and the \
         cable is pushed fully into its link port, then try again. If that doesn't help, unplug \
         the cable from the computer, plug it back in, and try again."
      ),
      Error::Busy(model) => write!(
        f,
        "The calculator is busy. If StarPilot-89 is running, quit it by pressing ON on the \
         calculator. Then press {} so the calculator shows its HOME screen, and try again.",
        model.home()
      ),
      Error::Refused(0x1E) => write!(
        f,
        "The calculator won't overwrite it: the variable is locked or archived."
      ),
      Error::Refused(0x21) => write!(
        f,
        "The calculator won't delete it: the variable is locked or archived."
      ),
      Error::Refused(0x25) => write!(f, "The calculator says the name is not valid."),
      Error::Refused(code) => write!(f, "The calculator refused (error {:#04x}).", code),
      Error::Missing => write!(f, "The calculator doesn't have that variable."),
      Error::TooBig(n) => write!(
        f,
        "The variable is too big to send over the cable ({} bytes; the most is 64 KB).",
        n
      ),
      Error::Usb(rusb::Error::NoDevice) => write!(f, "The cable was unplugged."),
      Error::Usb(rusb::Error::Timeout) => write!(f, "The calculator stopped answering."),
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

/// tifiles_checksum: the bytes' sum, modulo 65536.
fn checksum(d: &[u8]) -> u16 {
  d.iter().fold(0u16, |s, &b| s.wrapping_add(b as u16))
}

/// A NUL-padded name of up to 8 characters.
fn name8(b: &[u8]) -> String {
  let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
  String::from_utf8_lossy(&b[..end]).into_owned()
}

/// A name the calculator could have: 1 to 8 printable characters. (Names come back as the
/// calculator stores them; a listing with anything else in it is read as damaged.)
fn plausible_name(s: &str) -> bool {
  !s.is_empty() && s.len() <= 8 && s.bytes().all(|b| (0x20..0x7F).contains(&b) || b >= 0x80)
}

/// One packet received.
struct Packet {
  mid: u8,
  cmd: u8,
  /// The length word: a short packet's status.
  len: u16,
  data: Vec<u8>,
}

/// An open SilverLink with a calculator on it.
pub struct Link {
  device: rusb::Device<GlobalContext>,
  /// None only while the cable is being opened afresh, or if that failed.
  h: Option<DeviceHandle<GlobalContext>>,
  ep_in: u8,
  ep_out: u8,
  max_ps: usize,
  rbuf: Vec<u8>,
  rpos: usize,
  timeout: Duration,
  model: Model,
  /// The OS ("AMS") version: 2, 9 for 2.09.
  ams: (u8, u8),
  info: Info,
  /// Told the size of each piece of a packet sent or received, for a progress bar.
  progress: Option<Box<dyn FnMut(usize) + Send>>,
  /// The last greeting failed: the calculator was off, or off the cable.
  lost: bool,
}

/// Why one try at greeting the calculator failed.
enum Ask {
  Write(rusb::Error),
  Read(rusb::Error),
  /// Something came that isn't a calculator's ACK.
  Junk(&'static str),
  /// It answered RDY, then something SP-Link did not expect.
  Odd(String),
  /// No use asking again.
  Final(Error),
}

/// After RDY: USB trouble counts as the cable's, silence as silence, anything else is odd.
impl From<Error> for Ask {
  fn from(e: Error) -> Self {
    match e {
      Error::Usb(rusb::Error::Timeout) => Ask::Read(rusb::Error::Timeout),
      Error::Usb(e) => Ask::Write(e),
      Error::Protocol(s) => Ask::Odd(s),
      e => Ask::Odd(e.to_string()),
    }
  }
}

impl std::fmt::Display for Ask {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Ask::Write(e) => write!(f, "write: {:?}", e),
      Ask::Read(rusb::Error::Timeout) => write!(f, "silence"),
      Ask::Read(e) => write!(f, "read: {:?}", e),
      Ask::Junk(s) => write!(f, "{}", s),
      Ask::Odd(s) => write!(f, "odd: {}", s),
      Ask::Final(e) => write!(f, "{}", e),
    }
  }
}

/// What to do to the cable before the next try.
#[derive(Debug, PartialEq)]
enum Mend {
  Nothing,
  /// Clear the receiving side's stall.
  ClearHalt,
  /// Reset the cable and open it afresh.
  Reset,
}

/// The state of one greeting's tries.
struct Tries {
  /// The greeting before this one failed too: the cable itself may be stuck.
  failed_before: bool,
  count: u32,
  halted: bool,
  reset: bool,
}

impl Tries {
  /// The cable is reset at most once in a greeting: when its sending side has stalled (Pipe or
  /// timeout on the write: seen on 17 and 18 Dec), when its receiving side stays stalled after
  /// clearing that, or, when the greeting before failed too, after two tries of any kind. (After
  /// a memory reset a TI-89 was not found again until the cable was replugged: 2026-12-19.) On
  /// a first silence it is left alone: most likely there is no calculator on it.
  fn mend(&mut self, failed: &Ask) -> Mend {
    self.count += 1;
    let stalled = match failed {
      Ask::Write(_) => true,
      Ask::Read(rusb::Error::Timeout) => false,
      Ask::Read(_) if !self.halted => {
        self.halted = true;
        return Mend::ClearHalt;
      }
      Ask::Read(_) => true,
      _ => false,
    };
    if !self.reset && (stalled || (self.failed_before && self.count >= 2)) {
      self.reset = true;
      return Mend::Reset;
    }
    Mend::Nothing
  }
}

/// Call `ask` until it gives an answer or an error, at least `gap` apart, starting no new try
/// once `total` has passed: None then.
fn keep_asking<T>(
  total: Duration,
  gap: Duration,
  mut ask: impl FnMut() -> Result<Option<T>>,
) -> Result<Option<T>> {
  let start = Instant::now();
  loop {
    let asked = Instant::now();
    if let Some(answer) = ask()? {
      return Ok(Some(answer));
    }
    if start.elapsed() >= total {
      return Ok(None);
    }
    if let Some(left) = gap.checked_sub(asked.elapsed()) {
      std::thread::sleep(left);
    }
  }
}

/// How long to wait for a calculator to answer RDY: TiLP's default (DFLT_TIMEOUT, 1.5 s).
const HELLO_TIMEOUT: Duration = Duration::from_millis(1500);
/// How long to go on asking: no new RDY after this, so about 7 s in all.
const HELLO_FOR: Duration = Duration::from_millis(5500);
/// From one RDY to the next, at least.
const HELLO_GAP: Duration = Duration::from_millis(500);
/// How long to wait for any other answer: archiving a variable can take the calculator a few
/// seconds.
const TIMEOUT: Duration = Duration::from_secs(10);
/// How long to wait for the calculator to take a variable, when it may be asking the user
/// whether to garbage-collect its archive first.
const GC_TIMEOUT: Duration = Duration::from_secs(120);

impl Link {
  /// Open the cable, and ask which calculator is on it, its OS version and its ID. Fails with
  /// `Error::NoAnswer` when there is none (or it is off, or not listening).
  pub fn open(device: &rusb::Device<GlobalContext>) -> Result<Link> {
    let cfg = device
      .active_config_descriptor()
      .or_else(|_| device.config_descriptor(0))?;
    let (mut ep_in, mut ep_out, mut max_ps) = (0u8, 0u8, 32usize);
    for iface in cfg.interfaces() {
      for d in iface.descriptors() {
        for ep in d.endpoint_descriptors() {
          if ep.transfer_type() == TransferType::Bulk {
            match ep.direction() {
              Direction::In => {
                ep_in = ep.address();
                // slv_open: reads are whole packets of the IN endpoint's size.
                max_ps = ep.max_packet_size() as usize;
              }
              Direction::Out => ep_out = ep.address(),
            }
          }
        }
      }
    }
    if ep_in == 0 || ep_out == 0 {
      return protocol("the cable has no bulk endpoints".into());
    }
    let mut link = Link {
      device: device.open()?.device(),
      h: None,
      ep_in,
      ep_out,
      max_ps: max_ps.max(1),
      rbuf: Vec::new(),
      rpos: 0,
      timeout: HELLO_TIMEOUT,
      model: Model::Ti89,
      ams: (0, 0),
      info: Info::default(),
      progress: None,
      lost: false,
    };
    link.connect()?;
    link.hello()?;
    Ok(link)
  }

  /// Throw away input waiting on the cable (at most about a second of it).
  fn drain(&mut self) {
    self.rbuf.clear();
    self.rpos = 0;
    let mut buf = vec![0u8; self.max_ps];
    for _ in 0..20 {
      let h = match self.h.as_ref() {
        Some(h) => h,
        None => return,
      };
      match h.read_bulk(self.ep_in, &mut buf, Duration::from_millis(50)) {
        Ok(n) if n > 0 => continue,
        _ => break,
      }
    }
  }

  fn usb(&mut self) -> Result<&mut DeviceHandle<GlobalContext>> {
    self.h.as_mut().ok_or(Error::Usb(rusb::Error::NotFound))
  }

  /// Close the cable if it is open, and open it afresh (link_usb1.cc slv_open).
  fn connect(&mut self) -> Result<()> {
    self.h = None;
    self.rbuf.clear();
    self.rpos = 0;
    let mut h = self.device.open()?;
    let _ = h.set_active_configuration(1);
    h.claim_interface(0)?;
    // tigl_reset: clear both endpoints' halt.
    let _ = h.clear_halt(self.ep_out);
    let _ = h.clear_halt(self.ep_in);
    self.h = Some(h);
    Ok(())
  }

  /// link_usb1.cc slv_reset: clear both endpoints' halt, reset the cable on USB, wait 500 ms,
  /// then close it and open it afresh: the old handle may not work after a reset. Only the
  /// cable is reset; nothing reaches the calculator.
  fn reset_cable(&mut self) -> Result<()> {
    let (ep_out, ep_in) = (self.ep_out, self.ep_in);
    if let Some(h) = self.h.as_mut() {
      let _ = h.clear_halt(ep_out);
      let _ = h.clear_halt(ep_in);
      let _ = h.reset();
    }
    std::thread::sleep(Duration::from_millis(500));
    self.connect()
  }

  /// Greet the calculator again (RDY, VER, ID list), as on opening: after it was pulled off the
  /// cable and put back, or another one put on. What it says replaces what was known.
  pub fn reconnect(&mut self) -> Result<Info> {
    self.hello()?;
    Ok(self.info.clone())
  }

  /// The calculator on the cable.
  pub fn model(&self) -> Model {
    self.model
  }

  /// Its OS version: (2, 9) for AMS 2.09.
  pub fn ams(&self) -> (u8, u8) {
    self.ams
  }

  pub fn set_progress(&mut self, f: Option<Box<dyn FnMut(usize) + Send>>) {
    self.progress = f;
  }

  fn report(&mut self, n: usize) {
    if let Some(p) = self.progress.as_mut() {
      p(n);
    }
  }

  fn write(&mut self, data: &[u8]) -> Result<()> {
    let mut off = 0;
    while off < data.len() {
      let (ep, timeout) = (self.ep_out, self.timeout);
      off += self.usb()?.write_bulk(ep, &data[off..], timeout)?;
    }
    Ok(())
  }

  /// One byte, from a buffer filled a whole USB packet at a time (link_usb1.cc: the cable
  /// can't be read a byte at a time). A read that returns no data is retried (the IDLIST
  /// quirk link_usb1.cc names), up to the timeout.
  fn byte(&mut self) -> Result<u8> {
    if self.rpos >= self.rbuf.len() {
      let start = Instant::now();
      let mut buf = vec![0u8; self.max_ps];
      loop {
        let (ep, timeout) = (self.ep_in, self.timeout);
        let n = self.usb()?.read_bulk(ep, &mut buf, timeout)?;
        if n > 0 {
          self.rbuf = buf[..n].to_vec();
          self.rpos = 0;
          break;
        }
        if start.elapsed() > self.timeout {
          return Err(Error::Usb(rusb::Error::Timeout));
        }
      }
    }
    let b = self.rbuf[self.rpos];
    self.rpos += 1;
    Ok(b)
  }

  fn read(&mut self, n: usize) -> Result<Vec<u8>> {
    let mut v = Vec::with_capacity(n);
    let mut since = 0;
    for _ in 0..n {
      v.push(self.byte()?);
      since += 1;
      if since == 1024 {
        self.report(since);
        since = 0;
      }
    }
    if since > 0 && n > 64 {
      self.report(since);
    }
    Ok(v)
  }

  /// dbus_send. Long packets go in pieces of at least 128 bytes (dbus_pkt.cc: the cable
  /// doesn't like pieces under 32), each one reported for the progress bar.
  fn send(&mut self, mid: u8, cmd: u8, data: Option<&[u8]>) -> Result<()> {
    let d = match data {
      None => return self.write(&[mid, cmd, 0, 0]),
      Some(d) => d,
    };
    if d.len() > 0xFFFF {
      return Err(Error::TooBig(d.len()));
    }
    let mut p = Vec::with_capacity(d.len() + 6);
    p.extend_from_slice(&[mid, cmd]);
    p.extend_from_slice(&(d.len() as u16).to_le_bytes());
    p.extend_from_slice(d);
    p.extend_from_slice(&checksum(d).to_le_bytes());
    let piece = (p.len() / 20).max(128);
    for chunk in p.chunks(piece) {
      self.write(chunk)?;
      if p.len() > 64 {
        self.report(chunk.len());
      }
    }
    Ok(())
  }

  /// dbus_recv. A checksum error from the calculator (ERR) or a bad checksum here is an error.
  fn recv(&mut self) -> Result<Packet> {
    let h = self.read(4)?;
    let (mid, cmd, len) = (h[0], h[1], u16::from_le_bytes([h[2], h[3]]));
    if cmd == CMD_ERR || cmd == CMD_ERR2 {
      return protocol("the calculator reports a damaged packet".into());
    }
    let mut data = Vec::new();
    if matches!(
      cmd,
      CMD_VAR | CMD_XDP | CMD_SKP | CMD_SID | CMD_REQ | CMD_IND | CMD_RTS
    ) {
      let n = if len == 0 { 65536 } else { len as usize };
      data = self.read(n)?;
      let s = self.read(2)?;
      if u16::from_le_bytes([s[0], s[1]]) != checksum(&data) {
        return protocol("a packet's checksum doesn't match".into());
      }
    }
    Ok(Packet {
      mid,
      cmd,
      len,
      data,
    })
  }

  /// The next packet, which must be `want`. SKP (refused) is `Error::Refused` with its code
  /// (cmd68k.cc err_code: the code is the third byte).
  fn expect(&mut self, want: u8) -> Result<Packet> {
    let p = self.recv()?;
    if p.cmd == CMD_SKP {
      // Acknowledged like any packet: unacknowledged, the calculator doesn't answer the
      // next RDY (seen on the TI-89, 2026-12-18).
      let _ = self.ack();
      return Err(Error::Refused(p.data.get(2).copied().unwrap_or(0)));
    }
    if p.cmd != want {
      return protocol(format!(
        "expected command {:#04x}, got {:#04x}",
        want, p.cmd
      ));
    }
    Ok(p)
  }

  /// An ACK with status 0.
  fn expect_ack(&mut self) -> Result<()> {
    let p = self.expect(CMD_ACK)?;
    if p.len != 0 {
      return protocol(format!("ACK with status {:#06x}", p.len));
    }
    Ok(())
  }

  fn ack(&mut self) -> Result<()> {
    self.send(MID_PC, CMD_ACK, None)
  }

  /// Whether the last greeting failed, so that the calculator must be greeted again (reconnect)
  /// before anything else is asked of it.
  pub fn lost(&self) -> bool {
    self.lost
  }

  /// One RDY, and its ACK from a TI-89 or TI-92 Plus family calculator. Input left over is
  /// thrown away first.
  fn ask_ready(&mut self) -> std::result::Result<Packet, Ask> {
    self.drain();
    self.send(MID_PC_ANY, CMD_RDY, None).map_err(|e| match e {
      Error::Usb(e) => Ask::Write(e),
      _ => Ask::Write(rusb::Error::Other),
    })?;
    match self.recv() {
      Ok(p) if p.cmd == CMD_ACK && (p.mid == MID_TI89 || p.mid == MID_TI92P) => Ok(p),
      Ok(_) => Err(Ask::Junk("another answer")),
      Err(Error::Usb(e)) => Err(Ask::Read(e)),
      Err(_) => Err(Ask::Junk("a damaged answer")),
    }
  }

  /// RDY (are you there, and which family), then VER (which model, OS, boot, battery), then
  /// the ID list, tried again for about 6 s. Nothing here changes the calculator.
  ///
  /// A TI-89 that has just refused something (SKP) ignores RDY for a few seconds, then may send
  /// a stray byte (seen 2026-12-18). Going by the clock, not by a number of tries: while a
  /// calculator is being put on the cable, or is waking up, the cable can fail or give junk at
  /// once, and four tries were over in no time (seen 2026-12-19: "doesn't answer" after 0.0 s
  /// with a calculator there).
  fn hello(&mut self) -> Result<()> {
    let mut tries = Tries {
      failed_before: std::mem::replace(&mut self.lost, true),
      count: 0,
      halted: false,
      reset: false,
    };
    self.timeout = HELLO_TIMEOUT;
    let mut why: Vec<String> = Vec::new();
    let mut odd = None;
    let found = keep_asking(HELLO_FOR, HELLO_GAP, || {
      let failed = match self.greet() {
        Ok(()) => return Ok(Some(())),
        Err(Ask::Final(e)) => return Err(e),
        Err(Ask::Write(rusb::Error::NoDevice)) | Err(Ask::Read(rusb::Error::NoDevice)) => {
          return Err(Error::Usb(rusb::Error::NoDevice))
        }
        Err(f) => f,
      };
      why.push(failed.to_string());
      let mended = match tries.mend(&failed) {
        Mend::Nothing => Ok(()),
        Mend::ClearHalt => {
          let ep = self.ep_in;
          self.usb().map(|h| drop(h.clear_halt(ep)))
        }
        Mend::Reset => {
          why.push("cable reset".into());
          self.reset_cable()
        }
      };
      match mended {
        Err(Error::Usb(rusb::Error::NoDevice)) => return Err(Error::Usb(rusb::Error::NoDevice)),
        Err(e) => why.push(format!("cable: {}", e)),
        Ok(()) => {}
      }
      odd = match failed {
        Ask::Odd(s) => Some(s),
        _ => None,
      };
      Ok(None)
    })?;
    if found.is_none() {
      return Err(match odd {
        Some(s) => Error::Protocol(s),
        None => Error::NoAnswer(why.join(", ")),
      });
    }
    self.timeout = TIMEOUT;
    self.lost = false;
    Ok(())
  }

  /// One try at the greeting. probe.cc ticalcs_probe_calc_1: RDY to any calculator; the ACK's
  /// machine ID says which family.
  fn greet(&mut self) -> std::result::Result<(), Ask> {
    if self.h.is_none() {
      self.connect()?;
    }
    let rdy = self.ask_ready()?;
    // RDY's status: bit 0 of its high byte is "not ready" (calc_9x.cc is_ready).
    if (rdy.len >> 8) & 1 != 0 {
      return Err(Ask::Final(Error::Busy(if rdy.mid == MID_TI92P {
        Model::Ti92Plus
      } else {
        Model::Ti89
      })));
    }

    let v = self.version()?;
    self.model = match v[13] {
      1 => Model::Ti92Plus,
      3 => Model::Ti89,
      8 => Model::Voyage200,
      9 => Model::Ti89Titanium,
      other => {
        return Err(Ask::Final(Error::Protocol(format!(
          "an unknown calculator (hardware {})",
          other
        ))))
      }
    };
    if self.model.mid() != rdy.mid {
      return Err(Ask::Odd(format!(
        "the calculator says it is a {} but answered as machine {:#04x}",
        self.model.name(),
        rdy.mid
      )));
    }
    self.ams = (v[0], v[1]);
    self.info = Info {
      name: self.model.name().to_string(),
      os_version: format!("{}.{:02}", v[0], v[1]),
      boot_version: format!("{}.{:02}", v[2], v[3]),
      hw_version: match self.model {
        Model::Voyage200 => v[5] as u64,
        _ => v[5] as u64 + 1,
      },
      battery_ok: v[4] != 1,
      ..Info::default()
    };
    self.info.id = self.id_list()?;
    Ok(())
  }

  /// calc_9x.cc get_version: VER, ACK, CTS, ACK, XDP, ACK. At least 14 bytes.
  fn version(&mut self) -> Result<Vec<u8>> {
    self.send(MID_PC, CMD_VER, None)?;
    self.expect_ack()?;
    self.send(MID_PC, CMD_CTS, None)?;
    self.expect_ack()?;
    let v = self.expect(CMD_XDP)?.data;
    self.ack()?;
    if v.len() < 14 {
      return protocol(format!("a version answer of {} bytes", v.len()));
    }
    Ok(v)
  }

  /// calc_9x.cc's request: REQ, ACK, VAR, ACK, CTS, ACK, XDP, ACK, EOT, ACK. The VAR's data
  /// and the XDP's.
  fn request(&mut self, size: u32, typ: u8, name: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut req = Vec::with_capacity(6 + name.len());
    req.extend_from_slice(&size.to_le_bytes());
    req.push(typ);
    req.push(name.len() as u8);
    req.extend_from_slice(name);
    self.send(MID_PC, CMD_REQ, Some(&req))?;
    // A status other than 0 means there is no such variable (calc_9x.cc recv_var).
    let p = self.expect(CMD_ACK)?;
    if p.len != 0 {
      return Err(Error::Missing);
    }
    let var = self.expect(CMD_VAR)?.data;
    self.ack()?;
    self.send(MID_PC, CMD_CTS, None)?;
    self.expect_ack()?;
    let xdp = self.expect(CMD_XDP)?.data;
    self.ack()?;
    self.expect(CMD_EOT)?;
    self.ack()?;
    Ok((var, xdp))
  }

  /// The calculator's ID: the ID list's first 14 characters, which must be hex digits
  /// (calc_9x.cc recv_idlist skips the XDP's first 8 bytes). The same 14 digits the Titanium
  /// gives over its own USB port (checked on a real one, 2026-12-17). The copy-protection
  /// secret: never log it.
  fn id_list(&mut self) -> Result<String> {
    let (_, xdp) = self.request(0, TYPE_IDLIST, &[])?;
    let body = xdp.get(8..).unwrap_or(&[]);
    let text = &body[..body.iter().position(|&b| b == 0).unwrap_or(body.len())];
    if text.len() < 14 || !text[..14].iter().all(|b| b.is_ascii_hexdigit()) {
      return protocol("the calculator's ID list is not in the form SP-Link knows".into());
    }
    Ok(String::from_utf8_lossy(&text[..14]).into_owned())
  }

  /// What the calculator said about itself when the cable was opened, with the battery read
  /// again. (DBUS has no free-memory request: `ram_*` and `flash_*` stay 0.)
  pub fn info(&mut self) -> Result<Info> {
    let v = self.version()?;
    self.info.battery_ok = v[4] != 1;
    Ok(self.info.clone())
  }

  /// A listing's entries, from `start`: each `[name 8][type][attribute][size u24 LE][1]`, 8
  /// bytes longer on the Voyage 200. A listing whose length doesn't divide into whole entries,
  /// or with a name the calculator couldn't have, is an error.
  fn entries(&self, xdp: &[u8], start: usize) -> Result<Vec<(String, u8, u8, u32)>> {
    let n = self.model.entry_len();
    if xdp.len() < start || (xdp.len() - start) % n != 0 {
      return protocol(format!(
        "a listing of {} bytes doesn't divide into entries",
        xdp.len()
      ));
    }
    let mut out = Vec::new();
    for e in xdp[start..].chunks(n) {
      let name = name8(&e[..8]);
      if !plausible_name(&name) {
        return protocol("a listing with a damaged name".into());
      }
      let size = e[10] as u32 | (e[11] as u32) << 8 | (e[12] as u32) << 16;
      out.push((name, e[8], e[9], size));
    }
    Ok(out)
  }

  /// Every folder and variable, as `link::Link::list` gives them: a folder is an entry of
  /// type TYPE_FOLDER with no folder; then its variables. Flash apps (listed among the
  /// folders by AMS before 2.08) are left out.
  pub fn list(&mut self) -> Result<Vec<Entry>> {
    // calc_9x.cc get_dirlist: the listing asked for goes in the size word's top byte.
    let (_, xdp) = self.request((TYPE_FOLDER as u32) << 24, TYPE_RDIR, &[])?;
    let folders: Vec<String> = self
      .entries(&xdp, 4)?
      .into_iter()
      .filter(|e| e.1 == TYPE_FOLDER)
      .map(|e| e.0)
      .collect();
    let mut out = Vec::new();
    for folder in folders {
      out.push(Entry {
        folder: String::new(),
        name: folder.clone(),
        typ: TYPE_FOLDER,
        size: 0,
        archived: false,
        locked: false,
      });
      let (_, xdp) = self.request((TYPE_LDIR as u32) << 24, TYPE_RDIR, folder.as_bytes())?;
      // The first entry is the folder itself.
      let skip = 4 + self.model.entry_len();
      if xdp.len() < skip {
        return protocol(format!("{}: a listing of {} bytes", folder, xdp.len()));
      }
      for (name, typ, attr, size) in self.entries(&xdp, skip)? {
        if typ == TYPE_APPL {
          continue;
        }
        out.push(Entry {
          folder: folder.clone(),
          name,
          typ,
          size,
          archived: attr == ATTR_ARCHIVED,
          locked: attr == ATTR_LOCKED,
        });
      }
    }
    Ok(out)
  }

  /// "folder\name", as DBUS names a variable.
  fn full_name(folder: &str, name: &str) -> Result<Vec<u8>> {
    let full = if folder.is_empty() {
      name.to_string()
    } else {
      format!("{}\\{}", folder, name)
    };
    if full.len() > 17 || !plausible_name(name) || (!folder.is_empty() && !plausible_name(folder)) {
      return Err(Error::Refused(0x25));
    }
    Ok(full.into_bytes())
  }

  /// One variable's contents, as stored (`[size u16 BE][...]`, the same bytes as in a `.89*`
  /// file). Needs the HOME screen.
  pub fn get_var(&mut self, folder: &str, name: &str, typ: u8) -> Result<Vec<u8>> {
    let full = Link::full_name(folder, name)?;
    let (var, xdp) = self.request(0, typ, &full)?;
    if var.len() < 6 {
      return protocol(format!("a variable header of {} bytes", var.len()));
    }
    let size = u32::from_le_bytes([var[0], var[1], var[2], var[3]]) as usize;
    if xdp.len() != size + 4 {
      return protocol(format!(
        "{} bytes of data for a variable of {}",
        xdp.len(),
        size
      ));
    }
    // calc_9x.cc recv_var waits 250 ms before the next exchange.
    std::thread::sleep(Duration::from_millis(250));
    Ok(xdp[4..].to_vec())
  }

  /// Send one variable (`data` as stored), archived if asked. The calculator refuses to
  /// overwrite an archived or locked one (Refused 0x1E): delete it first. Needs HOME.
  pub fn send_var(
    &mut self,
    folder: &str,
    name: &str,
    typ: u8,
    data: &[u8],
    archived: bool,
  ) -> Result<()> {
    if data.len() > MAX_VAR_SIZE {
      return Err(Error::TooBig(data.len()));
    }
    let full = Link::full_name(folder, name)?;
    let mut rts = Vec::with_capacity(7 + full.len());
    rts.extend_from_slice(&(data.len() as u32).to_le_bytes());
    rts.push(if archived { TYPE_ARCHIVED } else { typ });
    rts.push(full.len() as u8);
    rts.extend_from_slice(&full);
    rts.push(0);
    self.send(MID_PC, CMD_RTS, Some(&rts))?;
    // While it archives the variable, the calculator may ask on its screen whether to
    // garbage-collect its archive, and acknowledges the data only once the user has answered
    // (seen on the TI-89, 2026-12-18, reinstalling StarPilot-89 over itself): wait for that.
    let saved = self.timeout;
    self.timeout = GC_TIMEOUT;
    let res = self.send_var_body(data);
    self.timeout = saved;
    res
  }

  fn send_var_body(&mut self, data: &[u8]) -> Result<()> {
    self.expect_ack()?;
    self.expect(CMD_CTS)?;
    self.ack()?;
    let mut xdp = vec![0u8; 4];
    xdp.extend_from_slice(data);
    self.send(MID_PC, CMD_XDP, Some(&xdp))?;
    self.expect(CMD_ACK)?;
    self.send(MID_PC, CMD_EOT, None)?;
    self.expect(CMD_ACK)?;
    Ok(())
  }

  /// Delete one variable (calc_9x.cc del_var: DEL, ACK, ACK). Needs HOME.
  pub fn delete_var(&mut self, folder: &str, name: &str, typ: u8) -> Result<()> {
    let full = Link::full_name(folder, name)?;
    let mut del = vec![0u8; 4];
    del.push(typ);
    del.push(full.len() as u8);
    del.extend_from_slice(&full);
    self.send(MID_PC, CMD_DEL, Some(&del))?;
    self.expect(CMD_ACK)?;
    self.expect(CMD_ACK)?;
    Ok(())
  }

  /// Delete an empty folder. Asked to delete one with variables in it, a TI-89 keeps it, but
  /// the cable stalls: look first. Needs HOME.
  pub fn delete_folder(&mut self, folder: &str) -> Result<()> {
    self.delete_var("", folder, TYPE_FOLDER)
  }

  /// A new folder: the calculator makes one when a variable is sent into it, so send TiLP's
  /// throwaway expression `a1234567` into it and delete it again (calc_9x.cc new_folder, whose
  /// 16 bytes include the 4 in front of a variable's data). Needs HOME.
  pub fn new_folder(&mut self, folder: &str) -> Result<()> {
    const NAME: &str = "a1234567";
    const DATA: [u8; 16] = [
      0x00, 0x00, 0x00, 0x00, 0x00, 0x0A, 0x40, 0x00, 0x21, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
      0x23,
    ];
    let full = Link::full_name(folder, NAME)?;
    let mut rts = Vec::with_capacity(7 + full.len());
    rts.extend_from_slice(&(DATA.len() as u32).to_le_bytes());
    rts.push(0x00);
    rts.push(full.len() as u8);
    rts.extend_from_slice(&full);
    rts.push(0);
    self.send(MID_PC, CMD_RTS, Some(&rts))?;
    self.expect_ack()?;
    self.expect(CMD_CTS)?;
    self.ack()?;
    self.send(MID_PC, CMD_XDP, Some(&DATA))?;
    self.expect(CMD_ACK)?;
    self.send(MID_PC, CMD_EOT, None)?;
    self.expect(CMD_ACK)?;
    std::thread::sleep(Duration::from_millis(250));
    self.delete_var(folder, NAME, 0x00)
  }

  /// Press a key on the calculator (cmd68k.cc ti68k_send_KEY): a keycode from keys89.h /
  /// keys92p.h. Answered with an ACK.
  #[allow(dead_code)]
  pub fn send_key(&mut self, key: u16) -> Result<()> {
    let k = key.to_le_bytes();
    self.write(&[MID_PC, CMD_KEY, k[0], k[1]])?;
    self.expect(CMD_ACK)?;
    std::thread::sleep(Duration::from_millis(50));
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn keeps_asking() {
    let ms = Duration::from_millis;
    // Tries that fail at once don't use up the time: it goes on asking, `gap` apart.
    let (start, mut tries) = (Instant::now(), 0);
    let none: Option<()> = keep_asking(ms(200), ms(40), || {
      tries += 1;
      Ok(None)
    })
    .unwrap();
    assert!(none.is_none() && start.elapsed() >= ms(200));
    assert!((3..=7).contains(&tries), "{} tries", tries);

    // A calculator that answers late is found, and nothing is asked after that.
    let mut tries = 0;
    let found = keep_asking(ms(5000), ms(1), || {
      tries += 1;
      Ok(if tries == 5 { Some(tries) } else { None })
    });
    assert_eq!((found.unwrap(), tries), (Some(5), 5));

    // The cable gone: no more tries.
    let mut tries = 0;
    let gone = keep_asking(ms(5000), ms(1), || -> Result<Option<()>> {
      tries += 1;
      Err(Error::Usb(rusb::Error::NoDevice))
    });
    assert!(gone.is_err() && tries == 1);
  }

  #[test]
  fn mends_the_cable() {
    use rusb::Error::{Pipe, Timeout};
    let tries = |failed_before| Tries {
      failed_before,
      count: 0,
      halted: false,
      reset: false,
    };
    // Silence on the first greeting: the cable is left alone however long it lasts.
    let mut t = tries(false);
    assert!((0..20).all(|_| t.mend(&Ask::Read(Timeout)) == Mend::Nothing));
    // A stalled sending side: reset at once, and only once.
    let mut t = tries(false);
    assert_eq!(t.mend(&Ask::Write(Pipe)), Mend::Reset);
    assert_eq!(t.mend(&Ask::Write(Pipe)), Mend::Nothing);
    // A stalled receiving side: cleared, then reset if that didn't help.
    let mut t = tries(false);
    assert_eq!(t.mend(&Ask::Read(Pipe)), Mend::ClearHalt);
    assert_eq!(t.mend(&Ask::Read(Pipe)), Mend::Reset);
    assert_eq!(t.mend(&Ask::Read(Pipe)), Mend::Nothing);
    // The greeting before failed too: a second silence or junk resets the cable.
    let mut t = tries(true);
    assert_eq!(t.mend(&Ask::Read(Timeout)), Mend::Nothing);
    assert_eq!(t.mend(&Ask::Junk("another answer")), Mend::Reset);
    assert_eq!(t.mend(&Ask::Read(Timeout)), Mend::Nothing);
    // USB trouble after RDY is the cable's: reset.
    assert_eq!(tries(false).mend(&Error::Usb(Pipe).into()), Mend::Reset);
  }

  #[test]
  fn checksums_and_names() {
    assert_eq!(checksum(&[0xFF, 0xFF, 0x02]), 0x0200);
    assert_eq!(name8(b"main\0\0\0\0"), "main");
    assert_eq!(name8(b"spsite12"), "spsite12");
    assert!(plausible_name("main"));
    assert!(!plausible_name(""));
    assert!(!plausible_name("a\u{1}b"));
    assert_eq!(Link::full_name("main", "x").unwrap(), b"main\\x".to_vec());
    assert!(Link::full_name("main", "").is_err());
    assert!(Link::full_name("abcdefghi", "x").is_err());
  }

  #[test]
  fn models() {
    assert_eq!(Model::Voyage200.entry_len(), 22);
    assert_eq!(Model::Ti89.mid(), 0x98);
    assert_eq!(Model::Ti92Plus.mid(), 0x88);
    assert!(Model::Ti89.tested() && !Model::Voyage200.tested());
  }
}
