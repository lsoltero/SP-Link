//! TI-89 variable files: `.89*` (TI-68k variable files) and `.tig` groups (a zip of them).
//! After TiLP's libtifiles (files9x.cc, types68k.cc; GPL-2.0-or-later).

use std::io::Read;

/// A variable read from a file, ready to send.
#[derive(Debug)]
pub struct FileVar {
  /// The folder the file names (often "main").
  pub folder: String,
  pub name: String,
  pub typ: u8,
  /// The file asks for the variable to be archived (flash) rather than in RAM.
  pub archived: bool,
  /// The variable as the calculator stores it.
  pub data: Vec<u8>,
}

/// A variable type's short name and file extension (types68k.cc, TI-89 column).
pub fn type_info(typ: u8) -> (&'static str, &'static str) {
  match typ {
    0x00 => ("EXPR", "89e"),
    0x04 => ("LIST", "89l"),
    0x06 => ("MAT", "89m"),
    0x0A => ("DATA", "89c"),
    0x0B => ("TEXT", "89t"),
    0x0C => ("STR", "89s"),
    0x0D => ("GDB", "89d"),
    0x0E => ("FIG", "89a"),
    0x10 => ("PIC", "89i"),
    0x12 => ("PRGM", "89p"),
    0x13 => ("FUNC", "89f"),
    0x14 => ("MAC", "89x"),
    0x1C => ("OTH", "89y"),
    0x1D => ("BKUP", "89g"),
    0x1F => ("DIR", ""),
    0x21 => ("ASM", "89z"),
    0x23 => ("AMS", "89u"),
    0x24 => ("APPL", "89k"),
    _ => ("?", "89?"),
  }
}

/// Whether a file name looks like something `load` reads.
pub fn is_variable_file(name: &str) -> bool {
  let lower = name.to_ascii_lowercase();
  match lower.rsplit_once('.') {
    Some((_, ext)) => ext == "tig" || (ext.len() == 3 && ext.starts_with("89") && ext != "89u" && ext != "89k"),
    None => false,
  }
}

fn cstr8(b: &[u8]) -> String {
  let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
  String::from_utf8_lossy(&b[..n]).into_owned()
}

/// A TI-68k variable file (`**TI89**` and its relatives): libtifiles ti9x_file_read_regular.
pub fn parse_89(f: &[u8]) -> Result<Vec<FileVar>, String> {
  let signed = [&b"**TI89**"[..], b"**TI92P*", b"**TI92**", b"**V200**"];
  if f.len() < 0x52 || !signed.iter().any(|s| f.starts_with(s)) {
    return Err("not a TI-89 variable file".into());
  }
  let le32 = |o: usize| -> Option<usize> {
    Some(u32::from_le_bytes([*f.get(o)?, *f.get(o + 1)?, *f.get(o + 2)?, *f.get(o + 3)?]) as usize)
  };
  let mut folder = cstr8(&f[0x0A..0x12]);
  let n = u16::from_le_bytes([f[0x3A], f[0x3B]]) as usize;
  let mut out = Vec::new();
  for i in 0..n {
    let e = 0x3C + 16 * i;
    let bad = || format!("entry {}: the file is cut short or damaged", i + 1);
    let off = le32(e).ok_or_else(bad)?;
    let name = cstr8(f.get(e + 4..e + 12).ok_or_else(bad)?);
    let typ = *f.get(e + 12).ok_or_else(bad)?;
    let attr = *f.get(e + 13).ok_or_else(bad)?;
    if typ == 0x1F {
      folder = name;
      continue;
    }
    let next = le32(e + 16).ok_or_else(bad)?;
    if next > f.len() || off + 4 > next || next < 2 {
      return Err(bad());
    }
    let data = f[off + 4..next - 2].to_vec();
    let sum = data.iter().fold(0u16, |a, &b| a.wrapping_add(b as u16));
    if sum != u16::from_le_bytes([f[next - 2], f[next - 1]]) {
      return Err(format!("{}: the checksum doesn't match (damaged file)", name));
    }
    out.push(FileVar {
      folder: folder.clone(),
      name,
      typ,
      archived: attr == 2 || attr == 3,
      data,
    });
  }
  Ok(out)
}

/// The variables in a file: a `.tig` group (zip) or a single `.89*` file. Members of a
/// group that aren't variable files are skipped and named in the second list.
pub fn load(bytes: &[u8]) -> Result<(Vec<FileVar>, Vec<String>), String> {
  if !bytes.starts_with(b"PK") {
    return parse_89(bytes).map(|v| (v, Vec::new()));
  }
  let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
  let (mut vars, mut skipped) = (Vec::new(), Vec::new());
  for i in 0..zip.len() {
    let mut member = zip.by_index(i).map_err(|e| e.to_string())?;
    let mut b = Vec::new();
    member.read_to_end(&mut b).map_err(|e| e.to_string())?;
    match parse_89(&b) {
      Ok(v) => vars.extend(v),
      Err(_) => skipped.push(member.name().to_string()),
    }
  }
  Ok((vars, skipped))
}

/// A TI-89 family OS file (`.89u`, TIFL): its version ("3.10") and its data part. Refuses
/// anything else: another family's OS, a flash app, a file whose size doesn't match its header.
pub fn os_data(f: &[u8]) -> Result<(String, Vec<u8>), String> {
  if f.len() < 78 || &f[0..8] != b"**TIFL**" {
    return Err("This is not a TI-89 OS file (.89u).".into());
  }
  if f[48] != 0x98 || f[49] != 0x23 {
    return Err("This is not a TI-89 Titanium OS file: it is for another calculator, or not an OS.".into());
  }
  let len = u32::from_le_bytes([f[74], f[75], f[76], f[77]]) as usize;
  if 78 + len != f.len() {
    return Err("This OS file is damaged: its size doesn't match its header.".into());
  }
  // The OS header's product ID (field 80 11): 0x09 is the Titanium. A classic TI-89's OS
  // (0x03) shares the TIFL device type 0x98.
  let data = &f[78..];
  if data.len() < 9 || data[6..8] != [0x80, 0x11] || data[8] != 0x09 {
    return Err("This OS file is not for the TI-89 Titanium.".into());
  }
  Ok((format!("{:x}.{:02x}", f[8], f[9]), data.to_vec()))
}

/// Whether a file name looks like something `load` reads, from any of the three families the
/// SilverLink cable serves: `.89?`, `.9x?` (TI-92 Plus), `.v2?` (Voyage 200), and `.tig`.
pub fn is_variable_file_any(name: &str) -> bool {
  let lower = name.to_ascii_lowercase();
  match lower.rsplit_once('.') {
    Some((_, ext)) if ext == "tig" => true,
    Some((_, ext)) if ext.len() == 3 => {
      let (family, last) = ext.split_at(2);
      matches!(family, "89" | "9x" | "v2") && last != "u" && last != "k"
    }
    _ => false,
  }
}

/// A variable type's file extension for a calculator family ("89", "9x" or "v2").
pub fn ext_for(family: &str, typ: u8) -> String {
  format!("{}{}", family, type_info(typ).1.get(2..).unwrap_or(""))
}

/// `write_89` with another family's signature (`**TI92P*`, `**V200**`): the layout is the same.
pub fn write_9x(
  signature: &[u8; 8],
  folder: &str,
  name: &str,
  typ: u8,
  archived: bool,
  data: &[u8],
) -> Vec<u8> {
  let mut f = write_89(folder, name, typ, archived, data);
  f[..8].copy_from_slice(signature);
  f
}

fn pad8(s: &str) -> Vec<u8> {
  let mut v = s.as_bytes().to_vec();
  v.resize(8, 0);
  v
}

/// A single-variable `.89*` file, the inverse of `parse_89`.
pub fn write_89(folder: &str, name: &str, typ: u8, archived: bool, data: &[u8]) -> Vec<u8> {
  let mut f = Vec::new();
  f.extend_from_slice(b"**TI89**\x01\x00");
  f.extend_from_slice(&pad8(folder));
  let mut comment = b"Saved by SP-Link".to_vec();
  comment.resize(40, 0);
  f.extend_from_slice(&comment);
  f.extend_from_slice(&1u16.to_le_bytes());
  f.extend_from_slice(&0x52u32.to_le_bytes());
  f.extend_from_slice(&pad8(name));
  f.push(typ);
  f.push(if archived { 2 } else { 0 });
  f.extend_from_slice(&[0, 0]);
  f.extend_from_slice(&((0x52 + 4 + data.len() + 2) as u32).to_le_bytes());
  f.extend_from_slice(&[0xA5, 0x5A]);
  f.extend_from_slice(&[0, 0, 0, 0]);
  f.extend_from_slice(data);
  let sum = data.iter().fold(0u16, |a, &b| a.wrapping_add(b as u16));
  f.extend_from_slice(&sum.to_le_bytes());
  f
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn write_then_parse() {
    let data = [0x00, 0x05, 0x00, b'h', b'i', 0x00, 0x2D];
    let f = write_89("main", "greet", 0x0C, true, &data);
    let vars = parse_89(&f).unwrap();
    assert_eq!(vars.len(), 1);
    let v = &vars[0];
    assert_eq!((v.folder.as_str(), v.name.as_str(), v.typ, v.archived), ("main", "greet", 0x0C, true));
    assert_eq!(v.data, data);
    let mut damaged = f.clone();
    let last = damaged.len() - 3;
    damaged[last] ^= 1;
    assert!(parse_89(&damaged).is_err());
    assert!(parse_89(b"**TI89**").is_err());
  }

  #[test]
  fn families() {
    assert!(is_variable_file_any("spinit.v2z"));
    assert!(is_variable_file_any("spinit.9XZ"));
    assert!(is_variable_file_any("spinit.89z"));
    assert!(is_variable_file_any("StarPilot.tig"));
    assert!(!is_variable_file_any("os.v2u"));
    assert!(!is_variable_file_any("app.9xk"));
    assert!(!is_variable_file_any("notes.txt"));
    assert_eq!(ext_for("v2", 0x21), "v2z");
    assert_eq!(ext_for("9x", 0x0C), "9xs");
    let f = write_9x(b"**V200**", "main", "x", 0x0C, false, &[0, 1, 0x2D]);
    assert!(f.starts_with(b"**V200**"));
    assert_eq!(parse_89(&f).unwrap()[0].data, vec![0, 1, 0x2D]);
  }

  #[test]
  fn names() {
    assert_eq!(type_info(0x21), ("ASM", "89z"));
    assert!(is_variable_file("spinit.89Z"));
    assert!(is_variable_file("StarPilot.tig"));
    assert!(!is_variable_file("os.89u"));
    assert!(!is_variable_file("notes.txt"));
  }

  #[test]
  fn os_files() {
    let mut f = b"**TIFL**".to_vec();
    f.extend_from_slice(&[0x03, 0x10]);
    f.resize(48, 0);
    f.extend_from_slice(&[0x98, 0x23]);
    f.resize(74, 0);
    let data = [0x80, 0x0f, 0, 0, 0, 3, 0x80, 0x11, 0x09];
    f.extend_from_slice(&(data.len() as u32).to_le_bytes());
    f.extend_from_slice(&data);
    assert_eq!(os_data(&f).unwrap(), ("3.10".to_string(), data.to_vec()));
    let mut classic = f.clone();
    classic[78 + 8] = 0x03;
    assert!(os_data(&classic).is_err());
    let mut app = f.clone();
    app[49] = 0x24;
    assert!(os_data(&app).is_err());
    assert!(os_data(&f[..f.len() - 1]).is_err());
  }
}
