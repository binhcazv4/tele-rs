use crate::{
    Result,
    core::{Config, atomic},
    database,
};
use rusqlite::{Connection, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

pub const LEGACY: &str = "telegram-rs";
pub const CURRENT: &str = "bg_pr3a";

fn lock_file(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    fs2::FileExt::try_lock_exclusive(&file)
        .map_err(|_| "Hãy đóng ứng dụng đang dùng thư mục dữ liệu rồi thử lại")?;
    Ok(file)
}

pub fn gui_instance(root: &Path) -> Result<File> {
    fs::create_dir_all(root)?;
    lock_file(&root.join("gui.lock"))
}

pub fn data_directory(base: &Path) -> Result<PathBuf> {
    let next = base.join(CURRENT);
    let old = base.join(LEGACY);
    let pending = ".bg-pr3a-migration";
    if !old.exists() && !next.join(pending).exists() {
        return Ok(next);
    }
    if next.exists() && !next.join(pending).exists() {
        return Ok(next);
    }

    let _guard = lock_file(&base.join(".bg_pr3a-migrate.lock"))?;
    if old.exists() && !next.exists() {
        if fs::symlink_metadata(&old)?.file_type().is_symlink() {
            return Err("Thư mục telegram-rs là liên kết. Hãy mở dữ liệu bằng --data-dir.".into());
        }
        // Close the legacy handle before the directory rename on Windows.
        drop(lock_file(&old.join("execution.lock"))?);
        atomic(&old.join(pending), b"1")?;
        fs::rename(&old, &next)
            .map_err(|error| format!("Không chuyển được dữ liệu cũ. Hãy đóng bản cũ: {error}"))?;
    }
    if next.join(pending).is_file() {
        let base = fs::canonicalize(base)?;
        relocate(&next, &base.join(LEGACY), &base.join(CURRENT))?;
        fs::remove_file(next.join(pending))?;
    }
    Ok(next)
}

#[cfg(windows)]
fn normal(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(local) = text.strip_prefix(r"\\?\") {
        PathBuf::from(local)
    } else {
        path.to_owned()
    }
}
#[cfg(not(windows))]
fn normal(path: &Path) -> PathBuf {
    path.to_owned()
}

fn rebase(value: &mut String, from: &Path, to: &Path) -> bool {
    if let Ok(suffix) = normal(Path::new(value)).strip_prefix(normal(from)) {
        let path = normal(to).join(suffix);
        *value = path.to_string_lossy().into_owned();
        return true;
    }
    false
}

fn rebase_json(value: &mut Value, from: &Path, to: &Path) -> bool {
    let mut changed = false;
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                match (name.as_str(), value) {
                    ("avatar", Value::String(path)) => changed |= rebase(path, from, to),
                    ("media" | "paths", Value::Array(paths)) => {
                        for path in paths {
                            if let Value::String(path) = path {
                                changed |= rebase(path, from, to);
                            }
                        }
                    }
                    (_, value) => changed |= rebase_json(value, from, to),
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                changed |= rebase_json(value, from, to);
            }
        }
        _ => (),
    }
    changed
}

fn rows(db: &Connection, table: &str, field: &str) -> Result<Vec<(i64, String)>> {
    let mut statement = db.prepare(&format!("SELECT rowid, {field} FROM {table}"))?;
    Ok(statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn publisher_session(root: &Path, source: &str) -> PathBuf {
    root.join("sessions").join(format!(
        "publisher-{:x}.session",
        Sha256::digest(source.as_bytes())
    ))
}

fn relocate(root: &Path, from: &Path, to: &Path) -> Result<()> {
    if Config::path(root).exists() {
        let mut config = Config::load(root)?;
        let mut changed = rebase(&mut config.telegram.profiles_directory, from, to);
        changed |= rebase(&mut config.telegram.executable, from, to);
        changed |= rebase(&mut config.capture.output_directory, from, to);
        changed |= rebase(&mut config.report.output_directory, from, to);
        if changed {
            config.save(root)?;
        }
    }
    if !root.join("state.db").exists() {
        return Ok(());
    }
    let mut db = database::connect(root)?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for (table, field) in [
        ("accounts", "source"),
        ("accounts", "avatar"),
        ("groups", "avatar"),
        ("captures", "path"),
    ] {
        for (id, mut value) in rows(&tx, table, field)? {
            let old = value.clone();
            if !rebase(&mut value, from, to) {
                continue;
            }
            if table == "accounts" && field == "source" {
                let (orig, dest) = (
                    publisher_session(root, &old),
                    publisher_session(root, &value),
                );
                // Retain the old copy as well. The transaction can be restarted after a crash.
                for suffix in ["", "-wal", "-journal"] {
                    let a = PathBuf::from(format!("{}{suffix}", orig.display()));
                    let b = PathBuf::from(format!("{}{suffix}", dest.display()));
                    if a.is_file() {
                        let mut temp = tempfile::NamedTempFile::new_in(b.parent().unwrap())?;
                        std::io::copy(&mut File::open(&a)?, temp.as_file_mut())?;
                        temp.as_file().sync_all()?;
                        temp.persist(b)?;
                    }
                }
            }
            tx.execute(
                &format!("UPDATE {table} SET {field}=?1 WHERE rowid=?2"),
                params![value, id],
            )?;
        }
    }
    for (table, field) in [
        ("post_versions", "data"),
        ("runs", "plan"),
        ("reports", "payload"),
        ("report_identity", "data"),
        ("report_target", "data"),
    ] {
        for (id, value) in rows(&tx, table, field)? {
            let mut data = serde_json::from_str(&value)?;
            if rebase_json(&mut data, from, to) {
                tx.execute(
                    &format!("UPDATE {table} SET {field}=?1 WHERE rowid=?2"),
                    params![data.to_string(), id],
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}
