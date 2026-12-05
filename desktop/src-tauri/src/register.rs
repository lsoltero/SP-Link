//! Register StarPilot to a calculator and fetch the StarPilot.tns made for it.
//!
//! The server is SPKeyGen's nspire.cgi ("TI-Nspire registration (nspire.cgi)" in its design).
//! One form POST of the licence code, the calculator's ID, the ID's two check characters and
//! `action=download` registers the calculator (or reuses its slot) and answers with its
//! StarPilot.tns. A refusal answers with a web page whose `<p class="reason">` says why.

use std::time::Duration;

use crate::SerializedError;

const REGISTER_URL: &str = "https://www.starpilotllc.com/cgi-bin/spkg/nspire.cgi";

/// The ID's length: 27 hex digits.
const ID_LEN: usize = 27;
/// The licence code: 16 symbols of this alphabet (SPKeyGen's SPKG::Code).
const CODE_ALPHABET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CROCKFORD: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const POLY: u16 = 0x233;

/// The code as typed -> its 16 symbols, upper case, or None.
fn normalize_code(code: &str) -> Option<String> {
  let c: String = code
    .chars()
    .filter(|c| !c.is_whitespace() && *c != '-')
    .collect::<String>()
    .to_uppercase();
  if c.chars().count() == 16 && c.chars().all(|ch| CODE_ALPHABET.contains(ch)) {
    Some(c)
  } else {
    None
  }
}

fn feed(mut crc: u16, value: u16, nbits: u32) -> u16 {
  for k in (0..nbits).rev() {
    let bit = (value >> k) & 1;
    let top = (crc >> 9) & 1;
    crc = (crc << 1) & 0x3FF;
    if top != bit {
      crc ^= POLY;
    }
  }
  crc
}

/// The ID's two check characters: CRC-10 (polynomial 0x233, start 0x3FF) over each hex digit's
/// 4 bits, then the digit count as 8 bits; the 10 bits as two Crockford base-32 characters.
fn check_chars(id: &str) -> String {
  let mut crc: u16 = 0x3FF;
  for d in id.chars() {
    crc = feed(crc, d.to_digit(16).unwrap_or(0) as u16, 4);
  }
  crc = feed(crc, id.len() as u16, 8);
  let hi = CROCKFORD[(crc >> 5) as usize] as char;
  let lo = CROCKFORD[(crc & 31) as usize] as char;
  format!("{}{}", hi, lo)
}

/// The text of the reply page's `<p class="reason">`, if it has one.
fn reason_of(page: &str) -> Option<String> {
  let start = page.find("<p class=\"reason\">")? + "<p class=\"reason\">".len();
  let end = start + page[start..].find("</p>")?;
  let text = page[start..end]
    .replace("&lt;", "<")
    .replace("&gt;", ">")
    .replace("&quot;", "\"")
    .replace("&#39;", "'")
    .replace("&amp;", "&");
  Some(text.trim().to_string())
}

/// Register StarPilot with `code` to the calculator whose ID is `id`, and download its
/// StarPilot.tns. Resolves to the downloaded file's path.
#[tauri::command(async)]
pub fn register_starpilot(code: String, id: String) -> Result<String, SerializedError> {
  let code = normalize_code(&code).ok_or_else(|| {
    SerializedError(
      "That registration code is not in the right form. It has 16 letters and digits, like ABCD-EFGH-JKLM-NPQR."
        .into(),
    )
  })?;
  let id = id.trim().to_uppercase();
  if id.len() != ID_LEN || !id.chars().all(|c| c.is_ascii_hexdigit()) {
    return Err("SP-Link could not read this calculator's ID.".into());
  }
  let check = check_chars(&id);
  let response = attohttpc::post(REGISTER_URL)
    .header("User-Agent", concat!("SP-Link/", env!("CARGO_PKG_VERSION")))
    .connect_timeout(Duration::from_secs(20))
    .read_timeout(Duration::from_secs(60))
    .form(&[
      ("code", code.as_str()),
      ("id", id.as_str()),
      ("check", check.as_str()),
      ("action", "download"),
    ])
    .map_err(|e| SerializedError(format!("Could not prepare the registration: {}", e)))?
    .send()
    .map_err(|e| {
      eprintln!("register: {}", e);
      SerializedError(
        "Could not reach the StarPilot registration server. Check the internet connection.".into(),
      )
    })?;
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
    return Err(SerializedError(reason_of(&page).unwrap_or_else(|| {
      "The StarPilot registration server gave an answer SP-Link doesn't understand. Please try again later, or contact helpdesk@starpath.com.".into()
    })));
  }
  let bytes = response
    .bytes()
    .map_err(|e| SerializedError(format!("The StarPilot download stopped: {}", e)))?;
  if bytes.len() < 1024 {
    return Err("The StarPilot file from the server is too small to be StarPilot.".into());
  }
  let dir = std::env::temp_dir().join("SP-Link-StarPilot");
  std::fs::create_dir_all(&dir)?;
  // The calculator gets the file under this name.
  let dest = dir.join("StarPilot.tns");
  std::fs::write(&dest, &bytes)?;
  Ok(dest.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn check_matches_the_server() {
    // From SPKeyGen's SPKG::Nspire::check_chars.
    assert_eq!(check_chars("000000000000000000000000000"), "ZB");
    assert_eq!(check_chars("FFFFFFFFFFFFFFFFFFFFFFFFFFF"), "SN");
  }

  #[test]
  fn codes() {
    assert_eq!(normalize_code("abcd-efgh-jkmn-pqrs").as_deref(), Some("ABCDEFGHJKMNPQRS"));
    assert_eq!(normalize_code("ABCD EFGH JKMN PQR"), None);
    assert_eq!(normalize_code("ABCD-EFGH-JKMN-PQR0"), None);
  }

  #[test]
  fn reasons() {
    let page = "<html><p class=\"reason\">That code is for a demo &amp; cannot.</p></html>";
    assert_eq!(reason_of(page).as_deref(), Some("That code is for a demo & cannot."));
    assert_eq!(reason_of("<html></html>"), None);
  }
}
