//! SP-Link's log: a line for each calculator command (what, which calculator, how long it took,
//! how it ended) and for a few events (start, calculators found or gone, driver installs), so a
//! problem on someone's PC can be read afterwards rather than described.
//!
//!   Windows  %LOCALAPPDATA%\SP-Link\sp-link.log
//!   macOS    ~/Library/Logs/SP-Link.log         (Console.app shows it too)
//!   Linux    ~/.local/state/SP-Link/sp-link.log
//!
//! A log over about 1 MB becomes <name>.old when SP-Link starts. Never a calculator's ID (it is
//! the copy-protection secret) or the contents of files. Times are UTC.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

lazy_static::lazy_static! {
  static ref LOG: Mutex<Option<File>> = Mutex::new(open());
}

pub fn path() -> Option<PathBuf> {
  #[cfg(windows)]
  let path = std::env::var_os("LOCALAPPDATA")
    .map(|d| PathBuf::from(d).join("SP-Link").join("sp-link.log"));
  #[cfg(target_os = "macos")]
  let path = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Logs/SP-Link.log"));
  #[cfg(not(any(windows, target_os = "macos")))]
  let path = std::env::var_os("HOME")
    .map(|h| PathBuf::from(h).join(".local/state/SP-Link/sp-link.log"));
  path
}

fn open() -> Option<File> {
  let path = path()?;
  std::fs::create_dir_all(path.parent()?).ok()?;
  if std::fs::metadata(&path).map_or(false, |m| m.len() > 1_000_000) {
    let mut old = path.clone().into_os_string();
    old.push(".old");
    let _ = std::fs::rename(&path, old);
  }
  OpenOptions::new().create(true).append(true).open(&path).ok()
}

/// Add a line to the log (and to stderr, for a run from a terminal).
pub fn line(text: &str) {
  let text = format!("{} {}", stamp(), text);
  eprintln!("{}", text);
  if let Ok(mut log) = LOG.lock() {
    if let Some(file) = log.as_mut() {
      let _ = writeln!(file, "{}", text);
    }
  }
}

/// "2026-12-05 16:41:07.123Z"
fn stamp() -> String {
  let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
  let secs = now.as_secs();
  let (y, m, d) = civil_from_days((secs / 86_400) as i64);
  format!(
    "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}Z",
    y,
    m,
    d,
    secs / 3600 % 24,
    secs / 60 % 60,
    secs % 60,
    now.subsec_millis()
  )
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
  let z = z + 719_468;
  let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
  let doe = (z - era * 146_097) as u64;
  let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
  let y = yoe as i64 + era * 400;
  let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
  let mp = (5 * doy + 2) / 153;
  let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
  let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
  (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
  #[test]
  fn civil_from_days() {
    assert_eq!(super::civil_from_days(0), (1970, 1, 1));
    assert_eq!(super::civil_from_days(20_427), (2025, 12, 5));
    assert_eq!(super::civil_from_days(20_792), (2026, 12, 5));
    assert_eq!(super::civil_from_days(11_016), (2000, 2, 29));
  }
}
