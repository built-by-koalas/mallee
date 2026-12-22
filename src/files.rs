//! The small files mallee keeps for a person (lists, options, memory), each read and written back whole, by several
//! mallees and agents at once: one that can't be read is never written over, and none is ever seen half written.

use std::{fs, io::Write, path::Path};

/// What a file says; "" when there is none yet.
pub fn read(file: &Path) -> Result<String, String> {
    match fs::read_to_string(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        text => text.map_err(|e| format!("{}: {e}", file.display())),
    }
}

/// The turn to read a file and write it back, until dropped: one for every file of its folder.
pub fn turn(file: &Path) -> Result<fs::File, String> {
    let dir = file.parent().ok_or("no folder")?;
    let lock = dir.join(".mallee.lock");
    fs::create_dir_all(dir)
        .and_then(|()| fs::File::options().write(true).create(true).truncate(false).open(&lock))
        .and_then(|f| f.lock().map(|()| f))
        .map_err(|e| format!("{}: {e}", lock.display()))
}

/// Written whole beside it, then put in its place; a link stays one, and its file keeps who may read it.
pub fn write(file: &Path, text: &str) -> Result<(), String> {
    let file = file.canonicalize().unwrap_or_else(|_| file.to_owned());
    let dir = file.parent().ok_or("no folder")?;
    let put = || {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(dir)?;
        // As the umask has it, where the file is new.
        let mut tmp = tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o666)).tempfile_in(dir)?;
        tmp.write_all(text.as_bytes())?;
        if let Ok(was) = file.metadata() {
            tmp.as_file().set_permissions(was.permissions())?;
        }
        tmp.persist(&file).map_err(|e| e.error).map(drop)
    };
    put().map_err(|e| format!("{}: {e}", file.display()))
}

#[test]
fn a_file_is_replaced_whole_through_a_link_and_keeps_its_mode() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let (real, link) = (dir.path().join("dotfiles"), dir.path().join("pinned"));
    fs::write(&real, "a\n").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    symlink(&real, &link).unwrap();
    write(&link, "b\n").unwrap();
    assert!(link.is_symlink() && fs::read_to_string(&real).unwrap() == "b\n");
    assert_eq!(real.metadata().unwrap().permissions().mode() & 0o777, 0o640);
    assert_eq!(read(&dir.path().join("none")), Ok(String::new()));
    assert!(read(dir.path()).is_err());
}
