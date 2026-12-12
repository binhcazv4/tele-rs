use crate::{
    Result,
    core::{Config, Mode, PostData, Rendered, log, render},
    database as db,
    ipc::{Rejection, Telegram},
};
use chrono::{DateTime, Datelike, Utc};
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<i64>,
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
pub(crate) fn publishers(db: &Connection) -> Result<Vec<db::Account>> {
    let report: Option<i64> = db
        .query_row(
            "SELECT account FROM report_identity WHERE slot=1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(db::accounts(db)?
        .into_iter()
        .filter(|a| a.enabled && a.ready && Some(a.id) != report)
        .collect())
}

pub(crate) fn publisher_for<'a>(
    publishers: &'a [db::Account],
    group: &db::Group,
) -> Option<&'a db::Account> {
    publishers
        .iter()
        .find(|account| Some(account.id) == group.account)
        .or_else(|| {
            let index = group.id.saturating_sub(1) as usize;
            publishers.get(index % publishers.len().max(1))
        })
}

pub fn scope(db: &Connection) -> Result<Vec<i64>> {
    if publishers(db)?.is_empty() {
        return Ok(Vec::new());
    }
    Ok(db
        .prepare("SELECT id FROM groups WHERE enabled=1 ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn preview(db: &Connection, config: &Config, now: DateTime<Utc>) -> Result<Plan> {
    preview_for(db, config, now, None, true)
}

pub fn preview_daily(db: &Connection, config: &Config, now: DateTime<Utc>) -> Result<Plan> {
    preview_for(db, config, now, Some(&config.posts.default_preset), true)
}

pub(crate) fn preview_dashboard(
    db: &Connection,
    config: &Config,
    now: DateTime<Utc>,
) -> Result<Plan> {
    preview_for(db, config, now, Some(&config.posts.default_preset), false)
}

struct DailyPools {
    day: usize,
    messages: Vec<Vec<(i64, PostData, String)>>,
    wheel: Vec<usize>,
}

impl DailyPools {
    fn load(db: &Connection, day: usize, cfg: &super::Posts) -> Result<Self> {
        let mut messages = vec![Vec::new(); cfg.pool_weights.len()];
        let mut stmt = db.prepare(
            "SELECT v.id,v.data,t.body FROM posts p
            JOIN post_versions v ON v.id=(SELECT MAX(id) FROM post_versions WHERE post=p.id)
            JOIN presets t ON t.id=p.preset
            WHERE json_extract(v.data,'$.pool') IS NOT NULL AND p.preset!='__direct' ORDER BY p.id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let post: PostData = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let Some(pool) = post.pool else { continue };
            let index = pool.index();
            if index >= messages.len() || cfg.removed_pools.contains(&index) {
                continue;
            }
            messages[index].push((row.get(0)?, post, row.get(2)?));
        }
        // Interleave the slots so shorter batches also alternate between pools.
        let mut wheel = Vec::new();
        for level in 0..cfg.pool_weights.iter().copied().max().unwrap_or(0) {
            for (index, items) in messages.iter().enumerate() {
                if cfg.enabled_pools[index] && !items.is_empty() && cfg.pool_weights[index] > level
                {
                    wheel.push(index);
                }
            }
        }
        if wheel.is_empty() {
            return Err("Bật ít nhất một hệ có mẫu tin nhắn".into());
        }
        Ok(Self {
            day,
            messages,
            wheel,
        })
    }

    fn select(&self, account_index: usize, accounts: usize) -> &(i64, PostData, String) {
        let position = self.day + account_index;
        let pool = self.wheel[position % self.wheel.len()];
        let choices = &self.messages[pool];
        let offset = (0..account_index)
            .filter(|i| self.wheel[(self.day + i) % self.wheel.len()] == pool)
            .count();
        // Count earlier days on which this pool was assigned to at least one account.
        let active = |day: usize| {
            (0..accounts.min(self.wheel.len()))
                .any(|i| self.wheel[(day + i) % self.wheel.len()] == pool)
        };
        let days = if accounts >= self.wheel.len() {
            self.day
        } else {
            let n = self.wheel.len();
            self.day / n * (0..n).filter(|&d| active(d)).count()
                + (0..self.day % n).filter(|&d| active(d)).count()
        };
        &choices[(days + offset) % choices.len()]
    }
}

fn preview_for(
    db: &Connection,
    config: &Config,
    now: DateTime<Utc>,
    preset: Option<&str>,
    hash_attachments: bool,
) -> Result<Plan> {
    let cycle = db::current_cycle(db)?;
    let mut result = Plan {
        cycle,
        created: now,
        entries: vec![],
        excluded: vec![],
    };
    let mut stmt = db.prepare(
        "SELECT v.id,v.data,presets.body FROM posts p
        JOIN post_versions v ON v.id=(SELECT MAX(id) FROM post_versions WHERE post=p.id)
        JOIN presets ON presets.id=p.preset
        WHERE (?1 IS NULL OR p.preset=?1) AND p.preset!='__direct' AND json_extract(v.data,'$.pool') IS NULL
        ORDER BY (SELECT MAX(i.id) FROM publish_intents i JOIN post_versions old ON old.id=i.version
                  WHERE old.post=p.id AND i.state='confirmed'),p.id",
    )?;
    let mut posts = stmt.query([preset])?;
    let direct = config.posts.message.as_ref();
    let mut next = if let Some(content) = direct {
        let post = PostData {
            content: content.clone(),
            preset: "__direct".into(),
            formatting: true,
            ..Default::default()
        };
        let rendered = render("{{content}}", &post)?;
        Some((0_i64, post, rendered, Vec::new()))
    } else {
        None
    };
    let publishers = publishers(db)?;
    let pools = if config.posts.daily_ab && direct.is_none() {
        Some(DailyPools::load(
            db,
            config.local(now).date_naive().num_days_from_ce() as usize,
            &config.posts,
        )?)
    } else {
        None
    };
    let mut allocated: usize = if pools.is_some() {
        db.query_row(
            "SELECT count(*) FROM publish_intents WHERE cycle=? AND state!='cancelled'",
            [cycle],
            |row| row.get(0),
        )?
    } else {
        0
    };
    for group in db::groups(db)? {
        let excluded = if !group.enabled {
            "Đã tắt"
        } else if group.peer.is_some()
            && db::used_in_cycle(db, cycle, group.peer.unwrap_or_default())?
        {
            "Đã có kết quả hoặc cần đối soát trong vòng này"
        } else if result.entries.len() >= config.campaign.groups_per_run {
            "Ngoài giới hạn lượt"
        } else {
            ""
        };
        if !excluded.is_empty() {
            result.excluded.push((
                super::group_label(&group.input, &group.title),
                excluded.into(),
            ));
            continue;
        }
        let assignment = if pools.is_some() && !publishers.is_empty() {
            publishers.get(allocated % publishers.len())
        } else {
            publisher_for(&publishers, &group)
        };
        let Some(account) = assignment else {
            result.excluded.push((
                super::group_label(&group.input, &group.title),
                "Chưa có tài khoản đang bật và đã đăng nhập".into(),
            ));
            continue;
        };
        let permission = db
            .query_row(
                "SELECT id FROM group_permissions WHERE group_id=? AND account=? AND active=1",
                params![group.id, account.id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if let Some(pools) = &pools {
            let (version, post, body) =
                pools.select(allocated % publishers.len(), publishers.len());
            let rendered = render(body, post)?;
            let hashes = if hash_attachments {
                media_hashes(&rendered)?
            } else {
                Vec::new()
            };
            next = Some((*version, post.clone(), rendered, hashes));
            allocated += 1;
        } else if next.is_none()
            || (direct.is_none() && config.campaign.mode == Mode::DifferentPostPerGroup)
        {
            let row = match posts.next()? {
                Some(row) => Some(row),
                None => {
                    drop(posts);
                    posts = stmt.query([preset])?;
                    posts.next()?
                }
            };
            let Some(row) = row else {
                result.excluded.push((
                    super::group_label(&group.input, &group.title),
                    "Chọn mẫu hoặc nhập tin nhắn".into(),
                ));
                continue;
            };
            let post: PostData = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let rendered = render(&row.get::<_, String>(2)?, &post)?;
            let hashes = if hash_attachments {
                media_hashes(&rendered)?
            } else {
                Vec::new()
            };
            next = Some((row.get::<_, i64>(0)?, post, rendered, hashes));
        }
        let (version, post, rendered, hashes) = next.as_ref().unwrap();
        result.entries.push(Entry {
            peer: group.peer.unwrap_or(0),
            group_id: Some(group.id),
            group: super::group_label(&group.input, &group.title),
            account: account.id,
            account_title: account.title.clone(),
            permission,
            scope: "Tài khoản và nhóm đang bật".into(),
            version: *version,
            post: if post.title.is_empty() {
                rendered.text.chars().take(48).collect()
            } else {
                post.title.clone()
            },
            preset: if pools.is_some() {
                post.pool
                    .map_or_else(|| post.preset.clone(), |pool| pool.label())
            } else {
                post.preset.clone()
            },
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
    super::workflow::advance(root, db, config, worker, run, None).map(|_| ())
}

pub(super) fn publish_only(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: i64,
) -> Result<&'static str> {
    let (plan, state) = db::plan(db, run)?;
    if !matches!(
        state.as_str(),
        "approved" | "partial" | "interrupted" | "blocked"
    ) || plan.cycle != db::current_cycle(db)?
    {
        return Err("Lượt hoặc vòng không còn hiệu lực".into());
    }
    if blocked(db)? || db.query_row(
        "SELECT EXISTS(SELECT 1 FROM publish_intents WHERE run=? AND state IN ('sending','uncertain'))",
        [run], |r| r.get::<_,bool>(0),
    )? {
        return Err("Đang FloodWait hoặc cần đối soát trước khi gửi tiếp".into());
    }
    db.execute("UPDATE runs SET state='running' WHERE id=?", [run])?;
    let result = execute(root, db, config, worker, run, &plan);
    let state = match result.as_ref() {
        Ok(&"completed") => "partial",
        Ok(state) => *state,
        Err(_) => "interrupted",
    };
    db.execute("UPDATE runs SET state=? WHERE id=?", params![state, run])?;
    result
}

fn execute(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: i64,
    plan: &Plan,
) -> Result<&'static str> {
    let mut working = plan.clone();
    let mut incomplete = false;
    let mut cursor = 0;
    while cursor < working.entries.len() {
        let index = cursor;
        cursor += 1;
        let mut entry = working.entries[index].clone();
        if db.query_row("SELECT EXISTS(SELECT 1 FROM publish_intents WHERE run=? AND peer=? AND state='confirmed')",
            params![run,entry.peer],|r|r.get::<_,bool>(0))? { continue; }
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
        let permission_check = "SELECT a.source,g.id,g.peer,g.input,g.title,
            COALESCE((SELECT state='joined' AND checked>=unixepoch()-600 FROM group_memberships m WHERE m.account=a.id AND m.group_id=g.id),
                g.membership='member' AND NOT EXISTS(SELECT 1 FROM group_memberships m WHERE m.group_id=g.id))
            FROM group_permissions p JOIN accounts a ON a.id=p.account JOIN groups g ON g.id=p.group_id JOIN runs r ON r.id=?1
            WHERE p.id=?2 AND p.active=1 AND p.account=?3 AND a.ready=1 AND a.enabled=1 AND g.enabled=1
            AND (?4=0 OR g.peer=?4) AND (?5 IS NULL OR g.id=?5) AND r.control='go'
            AND NOT EXISTS(SELECT 1 FROM report_identity WHERE account=a.id)";
        type Route = (String, i64, Option<i64>, String, String, bool);
        let route = |db: &Connection, entry: &Entry| -> Result<Option<Route>> {
            Ok(db
                .query_row(
                    permission_check,
                    params![
                        run,
                        entry.permission,
                        entry.account,
                        entry.peer,
                        entry.group_id
                    ],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .optional()?)
        };
        let Some((_, group, peer, input, _, cached)) = route(db, &entry)? else {
            stage(db, run, entry.permission, "Nhóm hoặc tài khoản đã đổi")?;
            incomplete = true;
            continue;
        };
        if !cached || peer.is_none() {
            let status = super::membership::attempt(
                db,
                worker,
                entry.account,
                &input,
                None,
                Some(entry.permission),
            )?;
            if !matches!(status, "joined" | "already_joined") {
                if matches!(status, "bad_link" | "not_group") {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    stage(&tx, run, entry.permission, super::membership::label(status))?;
                    super::membership::record_check(&tx, group, status)?;
                    tx.execute("UPDATE groups SET enabled=0 WHERE id=?", [group])?;
                    let assigned: std::collections::HashSet<_> =
                        working.entries.iter().filter_map(|e| e.group_id).collect();
                    for candidate in db::groups(&tx)? {
                        if !candidate.enabled || assigned.contains(&candidate.id) {
                            continue;
                        }
                        if let Some(peer) = candidate.peer
                            && (db::used_in_cycle(&tx, plan.cycle, peer)?
                                || working.entries.iter().any(|e| e.peer == peer))
                        {
                            continue;
                        }
                        tx.execute(
                            "UPDATE group_permissions SET active=0 WHERE group_id=?",
                            [candidate.id],
                        )?;
                        tx.execute("INSERT INTO group_permissions(group_id,account,scope,approved_at) VALUES (?,?,'Tự phân công',?)",params![candidate.id,entry.account,Utc::now().to_rfc3339()])?;
                        entry.permission = tx.last_insert_rowid();
                        entry.group_id = Some(candidate.id);
                        entry.peer = candidate.peer.unwrap_or(0);
                        entry.group = super::group_label(&candidate.input, &candidate.title);
                        working.entries[index] = entry;
                        tx.execute(
                            "UPDATE runs SET plan=?2 WHERE id=?1",
                            params![run, serde_json::to_string(&working)?],
                        )?;
                        cursor = index;
                        break;
                    }
                    tx.commit()?;
                    incomplete |= cursor != index;
                    continue;
                }
                stage(db, run, entry.permission, super::membership::label(status))?;
                let _ = log(
                    root,
                    config,
                    Utc::now(),
                    "warn",
                    "membership",
                    Some(run),
                    status,
                );
                if matches!(status, "rate_limited" | "join_limit" | "transient") {
                    return Ok("blocked");
                }
                incomplete = true;
                continue;
            }
        }
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some((source, current_group, Some(peer), input, title, _)) = route(&tx, &entry)? else {
            stage(
                &tx,
                run,
                entry.permission,
                "Nhóm hoặc tài khoản đã đổi trong lúc kiểm tra",
            )?;
            tx.commit()?;
            incomplete = true;
            continue;
        };
        if group != current_group {
            return Ok("blocked");
        }
        if entry.peer == 0 {
            entry.peer = peer;
            entry.group_id = Some(group);
            entry.group = super::group_label(&input, &title);
            working.entries[index] = entry.clone();
            tx.execute(
                "UPDATE runs SET plan=?2 WHERE id=?1",
                params![run, serde_json::to_string(&working)?],
            )?;
        }
        let known_unsent:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM publish_intents WHERE run=? AND cycle=? AND peer=? AND state='failed')",
            params![run,plan.cycle,entry.peer],|r|r.get(0))?;
        if !known_unsent && db::used_in_cycle(&tx, plan.cycle, entry.peer)? {
            stage(&tx, run, entry.permission, "Nhóm đã có kết quả trong vòng")?;
            tx.commit()?;
            incomplete = true;
            continue;
        }
        tx.execute("INSERT INTO publish_intents(run,cycle,peer,version,state) VALUES (?,?,?,?,'sending')
            ON CONFLICT(cycle,peer) DO UPDATE SET run=excluded.run,version=excluded.version,state='sending' WHERE state='cancelled' OR (publish_intents.run=excluded.run AND state='failed')",
            params![run,plan.cycle,entry.peer,entry.version])?;
        let intent: i64 = tx.query_row(
            "SELECT id FROM publish_intents WHERE cycle=? AND peer=?",
            params![plan.cycle, entry.peer],
            |r| r.get(0),
        )?;
        tx.commit()?;
        let reply=worker.call(json!({"op":"publish","source":source,"peer":entry.peer,"account":entry.account,"group_link":input,"html":entry.rendered.html,"media":entry.rendered.media}));
        match reply {
            Ok(info) if info["message"].as_i64().is_some_and(|n| n > 0) => {
                let tx = db.transaction()?;
                tx.execute(
                    "INSERT INTO publish_results(intent,message,sent,link,topic,messages) VALUES (?,?,?,?,?,?)",
                    params![
                        intent,
                        info["message"].as_i64(),
                        info["sent"].as_str().and_then(|sent| sent.parse::<DateTime<Utc>>().ok()).unwrap_or_else(Utc::now).to_rfc3339(),
                        info["link"].as_str().unwrap_or(""),
                        info["topic"].as_i64(),
                        serde_json::to_string(&info["messages"].as_array().cloned().unwrap_or_else(|| vec![info["message"].clone()]))?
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
            }
            error => {
                let mut state = "uncertain";
                if let Err(ref err) = error {
                    register_flood(db, err.as_ref())?;
                    if err.downcast_ref::<Rejection>().is_some_and(|x| {
                        matches!(
                            x.code.as_str(),
                            "flood_wait" | "restricted" | "invalid" | "dependency" | "not_member"
                        )
                    }) {
                        state = "failed";
                    }
                }
                db.execute(
                    "UPDATE publish_intents SET state=? WHERE id=?",
                    params![state, intent],
                )?;
                if error
                    .as_ref()
                    .err()
                    .and_then(|e| e.downcast_ref::<Rejection>())
                    .is_some_and(|e| e.code == "not_member")
                {
                    super::membership::set_membership(db, entry.account, group, "not_joined")?;
                }
                let detail = error
                    .as_ref()
                    .err()
                    .and_then(|e| e.downcast_ref::<Rejection>())
                    .map_or("Chưa rõ kết quả gửi".into(), ToString::to_string);
                stage(db, run, entry.permission, &detail)?;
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
    Ok(if incomplete { "partial" } else { "completed" })
}

fn stage(db: &Connection, run: i64, permission: i64, detail: &str) -> Result<()> {
    db.execute(
        "INSERT INTO publish_stage(run,permission,detail) VALUES (?1,?2,?3)
        ON CONFLICT(run,permission) DO UPDATE SET detail=excluded.detail,attempts=attempts+1",
        params![run, permission, detail],
    )?;
    Ok(())
}

pub fn uncertain_publications(db: &Connection) -> Result<Vec<(i64, i64, i64)>> {
    let mut query = db.prepare(
        "SELECT id,run,peer FROM publish_intents WHERE state='uncertain' ORDER BY id DESC LIMIT 50",
    )?;
    Ok(query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn reconcile_publication(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    intent: i64,
    message: i64,
) -> Result<()> {
    if !(1..=i32::MAX as i64).contains(&message) || blocked(db)? {
        return Err("ID tin không hợp lệ hoặc đang chờ hết FloodWait".into());
    }
    let (run, peer, version): (i64, i64, i64) = db.query_row(
        "SELECT run,peer,version FROM publish_intents WHERE id=? AND state='uncertain'",
        [intent],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (plan, _) = db::plan(db, run)?;
    let entry = plan
        .entries
        .iter()
        .find(|e| e.peer == peer && e.version == version)
        .ok_or("Thiếu kế hoạch đã lưu")?;
    if !entry.rendered.media.is_empty() {
        return Err(
            "Bài có media cần đối chiếu thủ công. Kết quả vẫn được giữ để chống đăng trùng.".into(),
        );
    }
    let source: String = db.query_row(
        "SELECT a.source FROM accounts a JOIN group_permissions p ON p.account=a.id JOIN groups g ON p.group_id=g.id
         WHERE p.id=? AND p.active=1 AND a.id=? AND g.peer=? AND a.ready=1",
        params![entry.permission,entry.account,peer], |r| r.get(0),
    ).optional()?.ok_or("Quyền đăng gốc không còn hiệu lực")?;
    let result = worker.call(json!({
        "op":"publication_check","source":source,"account":entry.account,"peer":peer,
        "message":message,"html":entry.rendered.html,"earliest":plan.created.timestamp()
    }));
    let info = match result {
        Ok(info) => info,
        Err(e) => {
            register_flood(db, e.as_ref())?;
            return Err(e);
        }
    };
    if info["message"].as_i64() != Some(message) {
        return Err("Không tìm được tin khớp tác giả, nội dung và thời gian trong nhóm gốc".into());
    }
    let sent: DateTime<Utc> = info["sent"]
        .as_str()
        .ok_or("Thiếu thời điểm tin")?
        .parse()?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM publish_results r JOIN publish_intents i ON i.id=r.intent WHERE i.peer=? AND r.message=?)",
        params![peer,message], |r| r.get::<_,bool>(0),
    )? {
        return Err("Tin này đã thuộc một bài đăng trong lịch sử".into());
    }
    tx.execute(
        "INSERT INTO publish_results(intent,message,sent,link) VALUES (?,?,?,?)",
        params![
            intent,
            message,
            sent.to_rfc3339(),
            info["link"].as_str().unwrap_or_default()
        ],
    )?;
    tx.execute(
        "UPDATE publish_intents SET state='confirmed' WHERE id=? AND state='uncertain'",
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
        "reconciled",
    );
    Ok(())
}
