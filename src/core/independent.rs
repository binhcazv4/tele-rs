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
    let valid_name = |name: &str| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let number = |value: &str| {
        value
            .parse::<i64>()
            .ok()
            .filter(|value| (1..=i32::MAX as i64).contains(value))
            .ok_or("ID tin/chủ đề không hợp lệ")
    };
    let (peer, group, message, topic) = match segments.as_slice() {
        ["c", channel, rest @ ..] if rest.len() == 1 || rest.len() == 2 => {
            let channel = channel
                .parse::<i64>()
                .ok()
                .filter(|n| (1..1_000_000_000_000).contains(n))
                .ok_or("ID nhóm riêng không hợp lệ")?;
            (
                Some(-1_000_000_000_000 - channel),
                None,
                *rest.last().unwrap(),
                (rest.len() == 2).then(|| rest[0]),
            )
        }
        [username, rest @ ..] if valid_name(username) && (rest.len() == 1 || rest.len() == 2) => (
            None,
            Some(format!("https://t.me/{}", username.to_ascii_lowercase())),
            *rest.last().unwrap(),
            (rest.len() == 2).then(|| rest[0]),
        ),
        _ => return Err("Link phải trỏ tới một tin nhắn cụ thể".into()),
    };
    let id = number(message)?;
    let topic = topic.map(number).transpose()?;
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
    let mut destination = match peer {
        Some(peer) => format!(
            "tg://privatepost?channel={}&post={id}",
            -1_000_000_000_000 - peer
        ),
        None => format!("tg://resolve?domain={}&post={id}", segments[0]),
    };
    if let Some(topic) = topic {
        destination.push_str(&format!("&thread={topic}"));
    }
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
        desktop::screenshot(&target.profile, &target.title, &path, &cfg.capture)?;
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

pub fn publication(
    root: &Path,
    db: &Connection,
    cfg: &Config,
    intent: i64,
    confirmed: bool,
) -> Result<Option<PathBuf>> {
    let evidence = core::evidence(db, intent)?;
    let (plan, _) = crate::database::plan(db, evidence.run)?;
    let entry = plan
        .entries
        .iter()
        .find(|entry| entry.peer == evidence.peer)
        .ok_or("Không tìm thấy snapshot của bài")?;
    if evidence.link.is_empty() {
        return Err(
            "Nhóm chưa có deep link đã xác minh; hãy mở bằng profile phù hợp và gắn ảnh thủ công"
                .into(),
        );
    }
    let mut link = evidence.link.clone();
    let topic: Option<i64> = db.query_row(
        "SELECT topic FROM publish_results WHERE intent=?",
        [intent],
        |row| row.get(0),
    )?;
    if let Some(topic) = topic
        && let Some((prefix, last)) = link.rsplit_once('/')
    {
        link = format!("{prefix}/{topic}/{last}");
    }
    if !confirmed {
        navigate(root, db, cfg, entry.account, &link)?;
        return Ok(None);
    }
    let target = target(db, cfg, entry.account, &link)?;
    if target.message != evidence.message {
        return Err("Link không khớp tin nhắn đã xác nhận".into());
    }
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("window.png");
    desktop::screenshot(&target.profile, &target.title, &path, &cfg.capture)?;
    let (w, h, pixels) = core::load_png(&path)?;
    if w < 160 || h < 120 || !pixels.chunks_exact(3).skip(1).any(|px| px != &pixels[..3]) {
        return Err("Ảnh không có nội dung hợp lệ".into());
    }
    Ok(Some(core::attach(root, db, cfg, intent, &path)?))
}
