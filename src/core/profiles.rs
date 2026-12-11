use crate::{Result, ipc::Telegram};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize)]
pub struct Profile {
    pub directory: PathBuf,
    pub session: Option<PathBuf>,
    pub tdata: bool,
    pub status: &'static str,
}

pub fn scan(parent: &Path) -> Result<Vec<Profile>> {
    if parent.as_os_str().is_empty() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for item in fs::read_dir(parent)? {
        let item = item?;
        if !item.file_type()?.is_dir() {
            continue;
        }
        let mut sessions = vec![];
        let mut tdata = false;
        for child in fs::read_dir(item.path())? {
            let child = child?;
            let kind = child.file_type()?;
            if kind.is_dir() && child.file_name() == "tdata" {
                tdata = true;
            }
            if kind.is_file() && child.path().extension().is_some_and(|ext| ext == "session") {
                sessions.push(child.path());
            }
        }
        let session = if sessions.len() == 1 {
            Some(sessions.remove(0).canonicalize()?)
        } else {
            None
        };
        let status = if let Some(file) = &session {
            if Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .and_then(|db| {
                    db.query_row(
                        "SELECT (SELECT version FROM version LIMIT 1) IN (7,8)
                         AND (SELECT count(*) FROM pragma_table_info('sessions')
                              WHERE name IN ('dc_id','server_address','port','auth_key','takeout_id'))=5
                         AND (SELECT count(*) FROM sessions WHERE length(auth_key)=256)=1",
                        [],
                        |r| r.get::<_, bool>(0),
                    )
                })
                .ok()
                == Some(true)
            {
                "candidate"
            } else {
                "invalid"
            }
        } else if sessions.is_empty() {
            "missing"
        } else {
            "multiple"
        };
        out.push(Profile {
            directory: item.path(),
            session,
            tdata,
            status,
        });
    }
    out.sort_by(|a, b| a.directory.cmp(&b.directory));
    Ok(out)
}

pub fn verify(db: &Connection, worker: &mut dyn Telegram, source: &Path) -> Result<i64> {
    let source = source
        .to_str()
        .ok_or("Đường dẫn session không phải UTF-8")?;
    let info = worker.call(json!({"op":"account","source":source}))?;
    let id = info["id"]
        .as_i64()
        .filter(|id| *id > 0)
        .ok_or("Cần session Telegram đã đăng nhập")?;
    if db
        .query_row(
            "SELECT 1 FROM report_identity WHERE account=?",
            [id],
            |_| Ok(()),
        )
        .optional()?
        .is_some()
    {
        return Err("Danh tính báo cáo dùng riêng".into());
    }
    let other: Option<String> = db
        .query_row("SELECT source FROM accounts WHERE id=?", [id], |r| r.get(0))
        .optional()?;
    if other.as_deref().is_some_and(|value| value != source) {
        return Err("Trùng Telegram user ID".into());
    }
    db.execute(
        "UPDATE accounts SET ready=0 WHERE source=? AND id!=?",
        params![source, id],
    )?;
    db.execute("INSERT INTO accounts(id,source,title,username,avatar) VALUES (?,?,?,?,?)
        ON CONFLICT(id) DO UPDATE SET title=excluded.title,username=excluded.username,avatar=excluded.avatar,ready=1",
        params![id,source,info["title"].as_str().unwrap_or(""),info["username"].as_str().unwrap_or(""),info["avatar"].as_str().unwrap_or("")])?;
    Ok(id)
}

pub fn links(input: &str) -> Vec<Result<String>> {
    let mut seen = std::collections::BTreeSet::new();
    input
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .filter(|s| !s.is_empty())
        .map(normalize)
        .filter(|item| {
            item.as_ref()
                .map(|value| seen.insert(value.clone()))
                .unwrap_or(true)
        })
        .collect()
}

pub fn normalize(link: &str) -> Result<String> {
    let raw = if let Some(name) = link.strip_prefix('@') {
        format!("https://t.me/{name}")
    } else if link.starts_with("t.me/") || link.starts_with("telegram.me/") {
        format!("https://{link}")
    } else {
        link.to_owned()
    };
    let url = url::Url::parse(&raw).map_err(|_| "Liên kết Telegram không hợp lệ")?;
    if !matches!(url.host_str(), Some("t.me" | "telegram.me"))
        || !matches!(url.scheme(), "http" | "https")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Chỉ nhận liên kết nhóm t.me hoặc telegram.me".into());
    }
    let raw = url.path().trim_matches('/');
    let raw = if let Some((name, suffix)) = raw.split_once('/')
        && !matches!(name, "joinchat" | "c" | "s")
        && !name.starts_with('+')
        && suffix.split('/').count() <= 2
        && suffix
            .split('/')
            .all(|part| part.parse::<u32>().is_ok_and(|id| id > 0))
    {
        name
    } else {
        raw
    };
    if matches!(
        raw.to_ascii_lowercase().as_str(),
        "joinchat" | "share" | "addstickers" | "proxy" | "login" | "resolve" | "socks"
    ) {
        return Err("Liên kết không xác định nhóm Telegram".into());
    }
    let token = raw
        .strip_prefix("joinchat/")
        .map(|x| format!("+{x}"))
        .unwrap_or_else(|| raw.to_owned());
    let invite = token.starts_with('+');
    let chars = token.strip_prefix('+').unwrap_or(&token);
    if chars.len() < 3
        || chars.len() > 128
        || !chars
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || x == b'_' || (invite && x == b'-'))
    {
        return Err("Đường dẫn nhóm Telegram không hợp lệ".into());
    }
    Ok(format!(
        "https://t.me/{}",
        if invite {
            token
        } else {
            token.to_ascii_lowercase()
        }
    ))
}

/// A public locator is displayable. Invite tokens must stay out of labels.
pub fn group_label(input: &str, title: &str) -> String {
    if let Some(name) = input.strip_prefix("https://t.me/")
        && !name.is_empty()
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return format!("@{name}");
    }
    if title.trim().is_empty() || title.contains("t.me/") || title.contains("telegram.me/") {
        "Nhóm riêng · chưa xác định tên".into()
    } else {
        title.to_owned()
    }
}

pub fn import_link(
    db: &Connection,
    worker: Option<&mut dyn Telegram>,
    input: &str,
    account: Option<i64>,
    join: bool,
) -> Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO groups(input,title,membership) VALUES (?,'','unverified')",
        [input],
    )?;
    let (Some(worker), Some(account)) = (worker, account) else {
        return Ok(());
    };
    let source: String = db.query_row(
        "SELECT source FROM accounts WHERE id=? AND ready=1",
        [account],
        |r| r.get(0),
    )?;
    let group = match worker
        .call(json!({"op":"group","source":source,"account":account,"link":input,"join":join}))
    {
        Ok(value) => value,
        Err(err)
            if err
                .downcast_ref::<crate::ipc::Rejection>()
                .is_some_and(|x| x.code == "pending") =>
        {
            db.execute(
                "UPDATE groups SET membership='pending' WHERE input=?",
                [input],
            )?;
            return Ok(());
        }
        Err(err) => return Err(err),
    };
    let peer = group["peer"].as_i64();
    if let Some(peer) = peer {
        let existing: Option<String> = db
            .query_row("SELECT input FROM groups WHERE peer=?", [peer], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(existing) = existing.filter(|x| x != input) {
            db.execute("DELETE FROM groups WHERE input=? AND peer IS NULL", [input])?;
            db.execute(
                "UPDATE groups SET membership=?,title=?,avatar=? WHERE input=?",
                params![
                    group["membership"].as_str(),
                    group["title"].as_str(),
                    group["avatar"].as_str().unwrap_or(""),
                    existing
                ],
            )?;
            return Ok(());
        }
    }
    db.execute(
        "UPDATE groups SET peer=?,title=?,membership=?,avatar=? WHERE input=?",
        params![
            peer,
            group["title"].as_str(),
            group["membership"].as_str(),
            group["avatar"].as_str().unwrap_or(""),
            input
        ],
    )?;
    Ok(())
}
