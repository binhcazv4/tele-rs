use crate::{
    Result,
    core::{self, Config},
    platform::desktop,
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize)]
pub struct Captured {
    pub run_type: &'static str,
    pub account: i64,
    pub message: i64,
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub time: String,
    pub backend: &'static str,
}

struct Target {
    profile: desktop::Profile,
    title: String,
    message: i64,
    destination: String,
}

fn target(db: &Connection, cfg: &Config, account: i64, link: &str) -> Result<Target> {
    let (_, _, profile) = desktop::profiles(db, cfg, Some(account))?
        .into_iter()
        .next()
        .ok_or("Chọn một profile xuất bản đang bật")?;
    let profile = profile?;
    let url = url::Url::parse(link.trim()).map_err(|_| "Cần URL tin nhắn Telegram")?;
    if url.scheme() != "https"
        || url.host_str() != Some("t.me")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Chỉ dùng liên kết tin nhắn https://t.me".into());
    }
    let segments = url
        .path_segments()
        .ok_or("Thiếu đường dẫn tin nhắn")?
        .collect::<Vec<_>>();
    let (peer, group, message) = match segments.as_slice() {
        ["c", channel, message] => {
            let channel = channel
                .parse::<i64>()
                .ok()
                .filter(|n| (1..1_000_000_000_000).contains(n))
                .ok_or("ID nhóm riêng không hợp lệ")?;
            (Some(-1_000_000_000_000 - channel), None, *message)
        }
        [username, message]
            if !username.is_empty()
                && username
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_') =>
        {
            (
                None,
                Some(format!("https://t.me/{}", username.to_ascii_lowercase())),
                *message,
            )
        }
        _ => return Err("Link phải trỏ tới một tin nhắn cụ thể".into()),
    };
    let id = message
        .parse::<i64>()
        .ok()
        .filter(|n| (1..=i32::MAX as i64).contains(n))
        .ok_or("ID tin không hợp lệ")?;
    let title: String = db
        .query_row(
            "SELECT g.title FROM groups g JOIN group_permissions p ON p.group_id=g.id
         WHERE p.account=? AND p.active=1 AND g.membership='member' AND (g.peer=? OR g.input=?)",
            params![account, peer, group],
            |row| row.get(0),
        )
        .optional()?
        .filter(|title: &String| !title.trim().is_empty())
        .ok_or("Nhóm nguồn chưa được duyệt cho profile này")?;
    let destination = match peer {
        Some(peer) => format!(
            "tg://privatepost?channel={}&post={id}",
            -1_000_000_000_000 - peer
        ),
        None => format!("tg://resolve?domain={}&post={id}", segments[0]),
    };
    Ok(Target {
        profile,
        title,
        message: id,
        destination,
    })
}

pub fn navigate(
    root: &Path,
    db: &Connection,
    cfg: &Config,
    account: i64,
    link: &str,
) -> Result<()> {
    let target = target(db, cfg, account, link)?;
    desktop::navigate(root, &target.profile, &target.destination)?;
    let _ = core::log(
        &root.join("tests"),
        cfg,
        Utc::now(),
        "info",
        "capture",
        None,
        "test_navigated",
    );
    Ok(())
}

pub fn capture(
    root: &Path,
    db: &Connection,
    cfg: &Config,
    account: i64,
    link: &str,
) -> Result<Captured> {
    let result = (|| -> Result<Captured> {
        let target = target(db, cfg, account, link)?;
        let folder = root.join("tests/captures");
        std::fs::create_dir_all(&folder)?;
        let extent = tempfile::Builder::new()
            .prefix("capture-")
            .tempdir_in(&folder)?;
        let path = extent.path().join("window.png");
        desktop::screenshot(&target.profile, &target.title, &path)?;
        let (width, height, pixels) = core::load_png(&path)?;
        if width < 160
            || height < 120
            || !pixels.chunks_exact(3).skip(1).any(|px| px != &pixels[..3])
        {
            return Err("Ảnh cửa sổ trống hoặc không có kích thước hợp lệ".into());
        }
        let size = std::fs::metadata(&path)?.len();
        let _ = extent.keep();
        Ok(Captured {
            run_type: "test",
            account,
            message: target.message,
            path,
            width,
            height,
            bytes: size,
            time: cfg.local(Utc::now()).to_rfc3339(),
            backend: desktop::capability(),
        })
    })();
    let (level, event) = if result.is_ok() {
        ("info", "test_capture_confirmed")
    } else {
        ("warn", "test_capture_failed")
    };
    let _ = core::log(
        &root.join("tests"),
        cfg,
        Utc::now(),
        level,
        "capture",
        None,
        event,
    );
    result
}
