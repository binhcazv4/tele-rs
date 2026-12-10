use crate::{
    Result,
    core::{self, Config},
};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

fn stage(destination: &Path) -> Result<tempfile::TempDir> {
    if destination.exists() {
        return Err("Hãy chọn tên thư mục chưa tồn tại".into());
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    Ok(tempfile::tempdir_in(parent)?)
}

pub fn backup(root: &Path, destination: &Path) -> Result<PathBuf> {
    let _lock = core::lock(root)?;
    let temp = stage(destination)?;
    let mut config = Config::load(root)?;
    config.telegram.api_hash.clear();
    config.save(temp.path())?;
    for name in ["layout.json", "ui-state.json"] {
        if root.join(name).is_file() {
            fs::copy(root.join(name), temp.path().join(name))?;
        }
    }
    let source = crate::database::connect(root)?;
    let database = temp.path().join("state.db");
    source.execute("VACUUM main INTO ?1", [database.to_string_lossy().as_ref()])?;
    {
        let snapshot = Connection::open(&database)?;
        snapshot.busy_timeout(Duration::from_secs(5))?;
        snapshot.execute_batch(
            "UPDATE accounts SET ready=0; DELETE FROM report_target; DELETE FROM report_identity;",
        )?;
    }
    fs::rename(temp.path(), destination)?;
    Ok(destination.to_owned())
}

pub fn restore(source: &Path, destination: &Path) -> Result<PathBuf> {
    let original = source.join("state.db");
    let db = Connection::open_with_flags(&original, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let integrity: String = db.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err("SQLite trong bản sao lưu không hợp lệ".into());
    }
    if !Config::path(source).is_file() {
        return Err("Bản sao lưu thiếu config.toml".into());
    }
    let mut config = Config::load(source)?;
    config.telegram.api_hash.clear();
    let temp = stage(destination)?;
    config.save(temp.path())?;
    db.execute(
        "VACUUM main INTO ?1",
        [temp.path().join("state.db").to_string_lossy().as_ref()],
    )?;
    for name in ["layout.json", "ui-state.json"] {
        if source.join(name).is_file() {
            fs::copy(source.join(name), temp.path().join(name))?;
        }
    }
    drop(db);
    fs::rename(temp.path(), destination)?;
    Ok(destination.to_owned())
}
