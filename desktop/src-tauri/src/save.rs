//! Saving downloaded files on this computer, never over a file there without the user's yes.
//!
//! The window asks first (`files_exist`, then its Replace / Skip question). `save` holds to the
//! answer whatever has happened in the folder since: a file not to be replaced is only ever
//! created, under another name if its own has been taken.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};

/// Which of `names` are already in the folder `dir`, in the same order.
#[tauri::command(async)]
pub fn files_exist(dir: String, names: Vec<String>) -> Vec<bool> {
  let dir = Path::new(&dir);
  names.iter().map(|n| dir.join(n).symlink_metadata().is_ok()).collect()
}

/// Write `data` to the file `name` in `dir`, over an existing one only if `replace`. Otherwise,
/// if the name is taken, save it as "name (2).ext" and so on. Returns the file written.
pub fn save(dir: &Path, name: &str, data: &[u8], replace: bool) -> Result<PathBuf> {
  if replace {
    let dest = dir.join(name);
    std::fs::write(&dest, data)?;
    return Ok(dest);
  }
  let (dest, mut file) = create_new(dir, name)?;
  if let Err(e) = file.write_all(data) {
    // Only a part of it, and ours: it was created above.
    drop(file);
    let _ = std::fs::remove_file(&dest);
    return Err(e);
  }
  Ok(dest)
}

fn create_new(dir: &Path, name: &str) -> Result<(PathBuf, File)> {
  let (stem, ext) = match name.rfind('.') {
    Some(i) if i > 0 => name.split_at(i),
    _ => (name, ""),
  };
  let mut n = 1;
  loop {
    let dest = if n == 1 {
      dir.join(name)
    } else {
      dir.join(format!("{} ({}){}", stem, n, ext))
    };
    match OpenOptions::new().write(true).create_new(true).open(&dest) {
      Ok(file) => {
        // (The tests share the user's log.)
        if n > 1 && !cfg!(test) {
          crate::applog::line(&format!("download: a name was taken, saved as number {}", n));
        }
        return Ok((dest, file));
      }
      Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 1000 => n += 1,
      Err(e) => return Err(e),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn replaces_only_when_told() {
    let dir = std::env::temp_dir().join(format!("sp-link-save-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap();

    // A free name: created, with or without replace.
    assert_eq!(save(&dir, "a.tns", b"one", false).unwrap(), dir.join("a.tns"));
    assert_eq!(save(&dir, "b.tns", b"one", true).unwrap(), dir.join("b.tns"));
    assert_eq!(
      files_exist(dir.to_string_lossy().to_string(), vec!["c.tns".into(), "a.tns".into()]),
      [false, true]
    );

    // A taken name, not to be replaced: the file there stays, the new one gets another name.
    assert_eq!(save(&dir, "a.tns", b"two", false).unwrap(), dir.join("a (2).tns"));
    assert_eq!(save(&dir, "a.tns", b"three", false).unwrap(), dir.join("a (3).tns"));
    assert_eq!((read("a.tns"), read("a (2).tns")), (b"one".to_vec(), b"two".to_vec()));
    save(&dir, "main.x.89p", b"one", false).unwrap();
    assert_eq!(save(&dir, "main.x.89p", b"two", false).unwrap(), dir.join("main.x (2).89p"));
    save(&dir, "none", b"one", false).unwrap();
    assert_eq!(save(&dir, "none", b"two", false).unwrap(), dir.join("none (2)"));

    // Replace: the same file, whole.
    assert_eq!(save(&dir, "a.tns", b"4", true).unwrap(), dir.join("a.tns"));
    assert_eq!(read("a.tns"), b"4");

    // A folder that isn't there is an error, not a loop.
    assert!(save(&dir.join("gone"), "a.tns", b"x", false).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
  }
}
