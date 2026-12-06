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
pub(crate) fn normalize_code(code: &str) -> Option<String> {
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
pub(crate) fn reason_of(page: &str) -> Option<String> {
  let start = page.find("<p class=\"reason\">")? + "<p class=\"reason\">".len();
  let end = start + page[start..].find("</p>")?;
  Some(html_text(&page[start..end]))
}

/// The visible text of an HTML fragment, as a person reads it: tags dropped, entities decoded,
/// white space collapsed. The server sits behind Cloudflare, whose Email Address Obfuscation
/// replaces an email address in any HTML it serves with an element carrying the address
/// encoded in `data-cfemail` (and "[email protected]" as its text): that element becomes the
/// address again.
fn html_text(html: &str) -> String {
  let mut out = String::new();
  let mut rest = html;
  while let Some(lt) = rest.find('<') {
    out.push_str(&rest[..lt]);
    let from = &rest[lt..];
    let gt = match from.find('>') {
      Some(gt) => gt,
      None => break,
    };
    let tag = &from[..=gt];
    rest = &from[gt + 1..];
    if let Some(email) = cloudflare_email(tag) {
      out.push_str(&email);
      // Skip the element's own text, up to its closing tag.
      let close = format!("</{}", tag_name(tag));
      if let Some(c) = rest.to_ascii_lowercase().find(&close) {
        let closing = &rest[c..];
        rest = closing.find('>').map_or("", |g| &closing[g + 1..]);
      }
    }
  }
  if !rest.contains('<') {
    out.push_str(rest);
  }
  decode_entities(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "a" for `<a href=...>`.
fn tag_name(tag: &str) -> String {
  tag
    .trim_start_matches('<')
    .chars()
    .take_while(|c| c.is_ascii_alphanumeric())
    .collect::<String>()
    .to_ascii_lowercase()
}

/// The address in a Cloudflare-protected element's `data-cfemail`: hex bytes, the first the
/// key the others are XORed with.
fn cloudflare_email(tag: &str) -> Option<String> {
  let start = tag.find("data-cfemail=\"")? + "data-cfemail=\"".len();
  let hex = &tag[start..start + tag[start..].find('"')?];
  if hex.len() < 4 || hex.len() % 2 != 0 {
    return None;
  }
  let bytes = (0..hex.len())
    .step_by(2)
    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
    .collect::<Option<Vec<u8>>>()?;
  let key = bytes[0];
  String::from_utf8(bytes[1..].iter().map(|b| b ^ key).collect()).ok()
}

/// `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, `&nbsp;`, `&#160;` and `&#xA0;` to their
/// characters; anything else stays as written.
fn decode_entities(text: &str) -> String {
  let mut out = String::new();
  let mut rest = text;
  while let Some(amp) = rest.find('&') {
    out.push_str(&rest[..amp]);
    let from = &rest[amp..];
    let decoded = from.find(';').filter(|&semi| semi <= 10).and_then(|semi| {
      let name = &from[1..semi];
      let c = match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        _ if name.starts_with("#x") || name.starts_with("#X") => {
          u32::from_str_radix(&name[2..], 16).ok().and_then(char::from_u32)
        }
        _ if name.starts_with('#') => name[1..].parse().ok().and_then(char::from_u32),
        _ => None,
      };
      c.map(|c| (c, semi))
    });
    match decoded {
      Some((c, semi)) => {
        out.push(c);
        rest = &from[semi + 1..];
      }
      None => {
        out.push('&');
        rest = &from[1..];
      }
    }
  }
  out.push_str(rest);
  out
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
    // Cloudflare's Email Address Obfuscation, as the server's refusal came back (2026-12-05).
    let page = "<p class=\"reason\">This license is already registered on as many devices as \
                it allows. To move it to this calculator, contact <a \
                href=\"/cdn-cgi/l/email-protection\" class=\"__cf_email__\" \
                data-cfemail=\"84ece1e8f4e0e1f7efc4f7f0e5f6f4e5f0ecaae7ebe9\">\
                [email&#160;protected]</a>.</p>";
    assert_eq!(
      reason_of(page).as_deref(),
      Some(
        "This license is already registered on as many devices as it allows. To move it to \
         this calculator, contact helpdesk@starpath.com."
      )
    );
    assert_eq!(
      reason_of("<p class=\"reason\">Write to <a href=\"mailto:x@y.z\">us</a>&nbsp;&#39;now&#x27;.</p>").as_deref(),
      Some("Write to us 'now'.")
    );
  }
}
