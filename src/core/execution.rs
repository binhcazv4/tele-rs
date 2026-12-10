use crate::{
    Result,
    core::{Config, Mode, PostData, Rendered, capture, log, render, report},
    database as db,
    ipc::{Rejection, Telegram},
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    path::Path,
    time::Duration,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Plan {
    pub cycle: i64,
    pub created: DateTime<Utc>,
    pub entries: Vec<Entry>,
    pub excluded: Vec<(String, String)>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Entry {
    pub peer: i64,
    pub group: String,
    pub account: i64,
    pub account_title: String,
    pub permission: i64,
    pub scope: String,
    pub version: i64,
    pub post: String,
    pub preset: String,
    pub rendered: Rendered,
    pub hashes: Vec<String>,
}

fn media_hashes(rendered: &Rendered) -> Result<Vec<String>> {
    rendered
        .media
        .iter()
        .map(|path| {
            let mut hash = Sha256::new();
            std::io::copy(&mut File::open(path)?, &mut hash)?;
            Ok(format!("{:x}", hash.finalize()))
        })
        .collect()
}
pub fn lock(root: &Path) -> Result<File> {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("execution.lock"))?;
    fs2::FileExt::try_lock_exclusive(&f)
        .map_err(|_| "Đang có tác vụ Telegram hoặc lượt chạy khác")?;
    Ok(f)
}
pub fn scope(db: &Connection) -> Result<Vec<i64>> {
    let mut stmt=db.prepare("SELECT p.id FROM group_permissions p JOIN groups g ON g.id=p.group_id JOIN accounts a ON a.id=p.account
        WHERE p.active=1 AND g.enabled=1 AND g.membership='member' AND a.ready=1 AND a.enabled=1 ORDER BY p.id")?;
    Ok(stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn preview(db: &Connection, config: &Config, now: DateTime<Utc>) -> Result<Plan> {
    preview_for(db, config, now, None)
}

pub fn preview_daily(db: &Connection, config: &Config, now: DateTime<Utc>) -> Result<Plan> {
    preview_for(db, config, now, Some(&config.posts.default_preset))
}

fn preview_for(
    db: &Connection,
    config: &Config,
    now: DateTime<Utc>,
    preset: Option<&str>,
) -> Result<Plan> {
    let cycle = db::current_cycle(db)?;
    let mut result = Plan {
        cycle,
        created: now,
        entries: vec![],
        excluded: vec![],
    };
    let mut stmt=db.prepare("SELECT v.id,v.data,presets.body FROM posts p
        JOIN post_versions v ON v.id=(SELECT MAX(id) FROM post_versions WHERE post=p.id)
        JOIN presets ON presets.id=p.preset WHERE (?1 IS NULL OR p.preset=?1) AND NOT EXISTS (SELECT 1 FROM publish_intents i JOIN post_versions used ON used.id=i.version WHERE used.post=p.id AND i.state!='cancelled') ORDER BY p.id")?;
    let mut posts = stmt.query([preset])?;
    let mut next = None;
    for group in db::groups(db)? {
        let excluded = if !group.enabled {
            "Đã tắt"
        } else if group.membership != "member" {
            "Tài khoản chưa tham gia hoặc đang chờ duyệt"
        } else if group.account.is_none() {
            "Chưa xác nhận quyền đăng"
        } else if db::used_in_cycle(db, cycle, group.peer.unwrap_or_default())? {
            "Đã có kết quả hoặc cần đối soát trong vòng này"
        } else if result.entries.len() >= config.campaign.groups_per_run {
            "Ngoài giới hạn lượt"
        } else {
            ""
        };
        if !excluded.is_empty() {
            result.excluded.push((group.title, excluded.into()));
            continue;
        }
        let permitted=db.query_row("SELECT a.id,a.title,p.id,p.scope FROM group_permissions p JOIN accounts a ON a.id=p.account WHERE p.group_id=? AND p.active=1 AND a.ready=1 AND a.enabled=1",
            [group.id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?))).optional()?;
        let Some((account, account_title, permission, scope)) = permitted else {
            result
                .excluded
                .push((group.title, "Tài khoản chưa sẵn sàng".into()));
            continue;
        };
        if next.is_none() || config.campaign.mode == Mode::DifferentPostPerGroup {
            let Some(row) = posts.next()? else {
                result
                    .excluded
                    .push((group.title, "Hết bài chưa sử dụng".into()));
                continue;
            };
            let post: PostData = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let rendered = render(&row.get::<_, String>(2)?, &post)?;
            let hashes = media_hashes(&rendered)?;
            next = Some((row.get::<_, i64>(0)?, post, rendered, hashes));
        }
        let (version, post, rendered, hashes) = next.as_ref().unwrap();
        result.entries.push(Entry {
            peer: group.peer.ok_or("Thiếu ID nhóm")?,
            group: group.title,
            account,
            account_title,
            permission,
            scope,
            version: *version,
            post: post.title.clone(),
            preset: post.preset.clone(),
            rendered: rendered.clone(),
            hashes: hashes.clone(),
        });
    }
    Ok(result)
}

pub fn blocked(db: &Connection) -> Result<bool> {
    Ok(db
        .query_row(
            "SELECT value FROM runtime WHERE key='flood_until'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        > Utc::now().timestamp())
}
pub fn register_flood(
    db: &Connection,
    error: &(dyn std::error::Error + Send + Sync + 'static),
) -> Result<()> {
    if let Some(seconds) = error.downcast_ref::<Rejection>().and_then(|x| x.seconds) {
        db.execute("INSERT INTO runtime VALUES ('flood_until',?) ON CONFLICT(key) DO UPDATE SET value=MAX(value,excluded.value)",
            [Utc::now().timestamp().saturating_add(seconds.min(604800) as i64)])?;
    }
    Ok(())
}
pub fn run(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: i64,
) -> Result<()> {
    let (plan, state) = db::plan(db, run)?;
    if state != "approved" || plan.cycle != db::current_cycle(db)? {
        return Err("Lượt hoặc vòng không còn hiệu lực".into());
    }
    if blocked(db)? {
        return Err("Tạm dừng do Telegram FloodWait".into());
    }
    db.execute(
        "UPDATE runs SET state='running' WHERE id=? AND state='approved'",
        [run],
    )?;
    let _ = log(
        root,
        config,
        Utc::now(),
        "info",
        "publish",
        Some(run),
        "start",
    );
    let result = execute(root, db, config, worker, run, &plan);
    let state = result.as_ref().map(|state| *state).unwrap_or("interrupted");
    db.execute("UPDATE runs SET state=? WHERE id=?", params![state, run])?;
    let _ = log(
        root,
        config,
        Utc::now(),
        "info",
        "publish",
        Some(run),
        state,
    );
    if config.report.enabled && config.report.timing != super::ReportTiming::Daily && result.is_ok()
    {
        let _ = report::after_run(root, db, config, worker, run);
    }
    result.map(|_| ())
}

fn execute(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: i64,
    plan: &Plan,
) -> Result<&'static str> {
    for (index, entry) in plan.entries.iter().enumerate() {
        if blocked(db)? {
            return Ok("blocked");
        }
        loop {
            let control: String =
                db.query_row("SELECT control FROM runs WHERE id=?", [run], |r| r.get(0))?;
            if control == "stop" {
                return Ok("stopped");
            }
            if control == "go" {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        if media_hashes(&entry.rendered)? != entry.hashes {
            return Err("Media đã thay đổi sau khi duyệt".into());
        }
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let source=tx.query_row("SELECT a.source FROM group_permissions p JOIN accounts a ON a.id=p.account JOIN groups g ON g.id=p.group_id
            JOIN runs r ON r.id=? WHERE p.id=? AND p.active=1 AND a.id=? AND a.ready=1 AND g.peer=? AND g.membership='member'
            AND r.control='go' AND NOT EXISTS(SELECT 1 FROM report_identity WHERE account=a.id)",
            params![run,entry.permission,entry.account,entry.peer],|r|r.get::<_,String>(0)).optional()?;
        let Some(source) = source else {
            return Ok("blocked");
        };
        if db::used_in_cycle(&tx, plan.cycle, entry.peer)? {
            return Ok("blocked");
        }
        let used:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM publish_intents i JOIN post_versions original ON original.id=i.version
            WHERE original.post=(SELECT post FROM post_versions WHERE id=?) AND i.run!=? AND i.state!='cancelled')",
            params![entry.version,run],|r|r.get(0))?;
        if used {
            return Ok("blocked");
        }
        tx.execute("INSERT INTO publish_intents(run,cycle,peer,version,state) VALUES (?,?,?,?,'sending')
            ON CONFLICT(cycle,peer) DO UPDATE SET run=excluded.run,version=excluded.version,state='sending' WHERE state='cancelled'",
            params![run,plan.cycle,entry.peer,entry.version])?;
        let intent: i64 = tx.query_row(
            "SELECT id FROM publish_intents WHERE cycle=? AND peer=?",
            params![plan.cycle, entry.peer],
            |r| r.get(0),
        )?;
        tx.commit()?;
        let reply=worker.call(json!({"op":"publish","source":source,"peer":entry.peer,"account":entry.account,"html":entry.rendered.html,"media":entry.rendered.media}));
        match reply {
            Ok(info) if info["message"].as_i64().is_some_and(|n| n > 0) => {
                let tx = db.transaction()?;
                tx.execute(
                    "INSERT INTO publish_results(intent,message,sent,link) VALUES (?,?,?,?)",
                    params![
                        intent,
                        info["message"].as_i64(),
                        Utc::now().to_rfc3339(),
                        info["link"].as_str().unwrap_or("")
                    ],
                )?;
                tx.execute(
                    "UPDATE publish_intents SET state='confirmed' WHERE id=?",
                    [intent],
                )?;
                tx.commit()?;
                let _ = log(
                    root,
                    config,
                    Utc::now(),
                    "info",
                    "publish",
                    Some(run),
                    "confirmed",
                );
                if config.capture.enabled {
                    let _ = capture(root, db, config, intent);
                }
                if config.report.enabled
                    && config.report.timing == super::ReportTiming::AfterCapture
                {
                    let _ = report::after_capture(root, db, config, worker, run, intent, index);
                }
            }
            error => {
                let mut state = "uncertain";
                if let Err(ref err) = error {
                    register_flood(db, err.as_ref())?;
                    if err.downcast_ref::<Rejection>().is_some_and(|x| {
                        matches!(
                            x.code.as_str(),
                            "flood_wait" | "restricted" | "invalid" | "dependency"
                        )
                    }) {
                        state = "failed";
                    }
                }
                db.execute(
                    "UPDATE publish_intents SET state=? WHERE id=?",
                    params![state, intent],
                )?;
                let _ = log(
                    root,
                    config,
                    Utc::now(),
                    "warn",
                    "publish",
                    Some(run),
                    state,
                );
                return Ok("blocked");
            }
        }
    }
    Ok("completed")
}
