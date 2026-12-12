use crate::{
    Result,
    ipc::{Rejection, Telegram},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior::Immediate, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const ACCOUNTS: &str = "SELECT id FROM accounts a WHERE a.enabled=1 AND a.ready=1
    AND NOT EXISTS(SELECT 1 FROM report_identity r WHERE r.account=a.id)";
const ELIGIBLE: &str = "SELECT a.source,g.id,g.peer,g.enabled AND a.enabled AND a.ready
    AND NOT EXISTS(SELECT 1 FROM report_identity r WHERE r.account=a.id)
    FROM accounts a JOIN group_aliases l ON l.input=?2 JOIN groups g ON g.id=l.group_id WHERE a.id=?1";

#[derive(Default, Debug)]
pub struct Import {
    pub total: usize,
    pub added: usize,
    pub duplicate: usize,
    pub existing: usize,
    pub unresolved: usize,
    pub invalid: Vec<usize>,
}

pub fn import(db: &mut Connection, text: &str) -> Result<Import> {
    let tx = db.transaction_with_behavior(Immediate)?;
    let mut seen = HashSet::new();
    let mut result = Import::default();
    for token in text
        .trim_start_matches('\u{feff}')
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .filter(|s| !s.is_empty())
    {
        result.total += 1;
        let Ok(input) = super::normalize(token) else {
            result.invalid.push(result.total);
            continue;
        };
        if !seen.insert(input.clone()) {
            result.duplicate += 1;
            continue;
        }
        let prior: Option<Option<i64>> = tx.query_row("SELECT g.peer FROM group_aliases l JOIN groups g ON g.id=l.group_id WHERE l.input=?",
            [&input], |row| row.get(0)).optional()?;
        if let Some(peer) = prior {
            result.existing += 1;
            result.unresolved += usize::from(peer.is_none());
            continue;
        }
        result.added += tx.execute(
            "INSERT OR IGNORE INTO groups(input,title,membership) VALUES (?,'','unverified')",
            [&input],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO group_aliases SELECT input,id FROM groups WHERE input=?",
            [&input],
        )?;
        result.unresolved += 1;
    }
    tx.commit()?;
    Ok(result)
}

pub struct Job {
    pub id: i64,
    pub state: String,
    pub total: usize,
    pub done: usize,
    pub joined: usize,
    pub pending: usize,
    pub errors: usize,
    pub skipped: usize,
    pub limited_until: i64,
}

pub fn latest(db: &Connection) -> Result<Option<Job>> {
    Ok(db.query_row("SELECT j.id,j.state,count(p.account),
        count(CASE WHEN p.state!='queued' THEN 1 END),
        count(CASE WHEN p.state IN ('joined','already_joined') THEN 1 END),
        count(CASE WHEN p.state IN ('pending_approval','uncertain') THEN 1 END),
        count(CASE WHEN p.state IN ('error','conflict','invalid','restricted','inaccessible','unresolved','not_authorized') THEN 1 END),
        j.blocked_until,count(CASE WHEN p.state IN ('skipped','already_joined') THEN 1 END)
        FROM membership_jobs j LEFT JOIN membership_pairs p ON p.job=j.id
        GROUP BY j.id ORDER BY j.id DESC LIMIT 1",[],|r| Ok(Job {
            id:r.get(0)?,state:r.get(1)?,total:r.get(2)?,done:r.get(3)?,joined:r.get(4)?,pending:r.get(5)?,errors:r.get(6)?,limited_until:r.get(7)?,skipped:r.get(8)?
        })).optional()?)
}

pub fn control(db: &Connection, job: i64, state: &str) -> Result<()> {
    if !matches!(state, "paused" | "cancelled") {
        return Err("Điều khiển tham gia không hợp lệ".into());
    }
    db.execute("UPDATE membership_jobs SET state=?2 WHERE id=?1 AND state IN ('paused','running','rate_limited')",params![job,state])?;
    Ok(())
}

fn begin(db: &mut Connection) -> Result<i64> {
    let tx = db.transaction_with_behavior(Immediate)?;
    if super::blocked(&tx)? {
        return Err("Đang chờ hết giới hạn Telegram".into());
    }
    if let Some(job) = latest(&tx)?
        && matches!(job.state.as_str(), "running" | "paused" | "rate_limited")
    {
        if job.limited_until > chrono::Utc::now().timestamp() {
            return Err("Telegram yêu cầu tiếp tục chờ".into());
        }
        tx.execute(
            "UPDATE membership_jobs SET state='running' WHERE id=?",
            [job.id],
        )?;
        tx.commit()?;
        return Ok(job.id);
    }
    tx.execute("INSERT INTO membership_jobs(state) VALUES ('running')", [])?;
    let job = tx.last_insert_rowid();
    let publishers = super::execution::publishers(&tx)?;
    let mut count = 0;
    for group in crate::database::groups(&tx)? {
        if !group.enabled {
            continue;
        }
        let Some(account) = super::execution::publisher_for(&publishers, &group) else {
            break;
        };
        count += tx.execute(
            "INSERT INTO membership_pairs(job,account,input,authorized)
            SELECT ?1,?2,?3,1 WHERE NOT EXISTS(SELECT 1 FROM group_memberships
                WHERE account=?2 AND group_id=?4 AND state='joined')",
            params![job, account.id, group.input, group.id],
        )?;
    }
    if count == 0 {
        tx.execute(
            "UPDATE membership_jobs SET state='complete' WHERE id=?",
            [job],
        )?;
    }
    tx.commit()?;
    Ok(job)
}

type PairTarget = (String, i64, Option<i64>, bool);

fn eligible(db: &Connection, account: i64, input: &str) -> Result<Option<PairTarget>> {
    Ok(db
        .query_row(ELIGIBLE, params![account, input], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?)
}

pub(super) fn set_membership(db: &Connection, account: i64, group: i64, state: &str) -> Result<()> {
    db.execute(
        "INSERT INTO group_memberships VALUES (?1,?2,?3,?4)
        ON CONFLICT(account,group_id) DO UPDATE SET state=excluded.state,checked=excluded.checked",
        params![account, group, state, chrono::Utc::now().timestamp()],
    )?;
    if matches!(
        state,
        "joined"
            | "not_joined"
            | "pending_approval"
            | "inaccessible"
            | "uncertain"
            | "not_authorized"
            | "joining"
    ) {
        db.execute(
            "UPDATE groups SET membership=?3 WHERE id=?1 AND
          (EXISTS(SELECT 1 FROM group_permissions WHERE group_id=?1 AND account=?2 AND active=1)
           OR NOT EXISTS(SELECT 1 FROM group_permissions WHERE group_id=?1 AND active=1))",
            params![
                group,
                account,
                match state {
                    "joined" => "member",
                    "pending_approval" => "pending",
                    _ => "not_member",
                }
            ],
        )?;
    }
    Ok(())
}

fn resolve(db: &mut Connection, group: i64, value: &Value) -> Result<i64> {
    let Some(peer) = value["peer"].as_i64().filter(|peer| *peer < 0) else {
        return Ok(group);
    };
    let tx = db.transaction_with_behavior(Immediate)?;
    let stored: Option<i64> =
        tx.query_row("SELECT peer FROM groups WHERE id=?", [group], |row| {
            row.get(0)
        })?;
    if stored.is_some_and(|old| old != peer) {
        return Err("Liên kết đã đổi peer, giữ nhóm và quyền cũ".into());
    }
    let target = tx
        .query_row("SELECT id FROM groups WHERE peer=?", [peer], |row| {
            row.get::<_, i64>(0)
        })
        .optional()?
        .unwrap_or(group);
    if target != group {
        // A placeholder with managed metadata needs an explicit decision to avoid losing settings.
        let conflict: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM groups WHERE id=?1 AND
            (notes!='' OR sort_order IS NOT NULL OR enabled!=(SELECT enabled FROM groups WHERE id=?2)))
            OR EXISTS(SELECT 1 FROM group_permissions WHERE group_id=?1)", params![group,target], |row| row.get(0))?;
        if conflict {
            return Err(
                "Alias trùng peer có ghi chú, ưu tiên hoặc quyền cần giữ. Hãy kiểm tra nhóm".into(),
            );
        }
        tx.execute(
            "UPDATE group_aliases SET group_id=?2 WHERE group_id=?1",
            params![group, target],
        )?;
        tx.execute("INSERT INTO group_memberships SELECT account,?2,state,checked FROM group_memberships WHERE group_id=?1
            ON CONFLICT(account,group_id) DO UPDATE SET state=CASE
              WHEN group_memberships.state IN ('joined','pending_approval','joining','uncertain') THEN group_memberships.state
              ELSE excluded.state END,checked=MAX(group_memberships.checked,excluded.checked)",params![group,target])?;
        tx.execute("DELETE FROM groups WHERE id=?", [group])?;
    }
    tx.execute(
        "UPDATE groups SET peer=?2,title=CASE WHEN ?3!='' THEN ?3 ELSE title END WHERE id=?1",
        params![target, peer, value["title"].as_str().unwrap_or("")],
    )?;
    tx.commit()?;
    Ok(target)
}

pub fn run(
    db: &mut Connection,
    telegram: &mut dyn Telegram,
    mut refresh: impl FnMut(),
) -> Result<()> {
    if telegram.call(json!({"op":"ping"}))?["membership_protocol"].as_u64() != Some(1) {
        return Err("Cần cập nhật đồng thời telegram_worker.py của BG_PR3A v2.3.2".into());
    }
    let job = begin(db)?;
    let result = process(db, telegram, job, &mut refresh);
    if result.is_err() {
        db.execute(
            "UPDATE membership_jobs SET state='paused' WHERE id=? AND state='running'",
            [job],
        )?;
    }
    refresh();
    result
}

fn process(
    db: &mut Connection,
    telegram: &mut dyn Telegram,
    job: i64,
    refresh: &mut impl FnMut(),
) -> Result<()> {
    loop {
        let running = |db: &Connection| -> Result<bool> {
            Ok(db.query_row(
                "SELECT state='running' FROM membership_jobs WHERE id=?",
                [job],
                |row| row.get(0),
            )?)
        };
        if !running(db)? {
            return Ok(());
        }
        let next = db.query_row("SELECT account,input FROM membership_pairs WHERE job=? AND state='queued' ORDER BY rowid LIMIT 1",
            [job], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional()?;
        let Some((account, input)) = next else {
            db.execute(
                "UPDATE membership_jobs SET state='complete' WHERE id=? AND state='running'",
                [job],
            )?;
            return Ok(());
        };
        let state = attempt(db, telegram, account, &input, Some(job), None)?;
        if state == "rate_limited" {
            return Ok(());
        }
        if state == "transient" || state == "join_limit" {
            return Err(label(state).into());
        }
        db.execute(
            "UPDATE membership_pairs SET state=?4 WHERE job=?1 AND account=?2 AND input=?3",
            params![job, account, input, state],
        )?;
        refresh();
    }
}

pub(crate) fn label(state: &str) -> &'static str {
    match state {
        "joined" => "Đã xác nhận thành viên",
        "already_joined" => "Đã là thành viên",
        "pending_approval" => "Đang chờ Telegram hoặc quản trị viên duyệt",
        "not_authorized" => "Nhóm hoặc tài khoản đã đổi trong lúc chạy",
        "bad_link" => "Liên kết sai hoặc hết hạn",
        "not_group" => "Đích là người dùng, bot hoặc kênh",
        "verified" => "Đã xác minh",
        "invalid" => "Liên kết không hợp lệ hoặc trỏ tới người dùng/bot",
        "inaccessible" => "Không truy cập được nhóm hoặc liên kết đã hết hạn",
        "restricted" => "Telegram từ chối quyền của tài khoản",
        "transient" => "Chưa kiểm tra được thành viên, có thể thử lại",
        "unresolved" => "Telegram chưa trả định danh nhóm",
        "rate_limited" => "Telegram yêu cầu chờ (FloodWait)",
        "join_limit" => "Tài khoản đã đạt giới hạn tham gia của Telegram",
        "uncertain" | "joining" => "Chưa rõ kết quả tham gia, chỉ đối chiếu lại",
        "conflict" => "Liên kết trùng hoặc định danh nhóm đã đổi",
        "skipped" => "Nhóm hoặc tài khoản đã đổi",
        _ => "Chưa xác nhận thành viên",
    }
}

pub(crate) fn attempt(
    db: &mut Connection,
    telegram: &mut dyn Telegram,
    account: i64,
    input: &str,
    job: Option<i64>,
    permission: Option<i64>,
) -> Result<&'static str> {
    let Some((source, group, peer, true)) = eligible(db, account, input)? else {
        return Ok("skipped");
    };
    let previous = |db: &Connection, g| -> Result<Option<String>> {
        Ok(db
            .query_row(
                "SELECT state FROM group_memberships WHERE account=? AND group_id=?",
                params![account, g],
                |row| row.get(0),
            )
            .optional()?)
    };
    let prior = previous(db, group)?;
    let check = telegram.call(
        json!({"op":"membership_check","source":source,"account":account,"link":input,"peer":peer}),
    );
    let value = match check {
        Ok(value) => value,
        Err(error) => {
            let state = rejected(db, job, error.as_ref())?;
            if !prior
                .as_deref()
                .is_some_and(|s| matches!(s, "joining" | "uncertain" | "pending_approval"))
            {
                set_membership(db, account, group, state)?;
            }
            return Ok(state);
        }
    };
    let group = match resolve(db, group, &value) {
        Ok(target) if target != group && job.is_some() => return Ok("skipped"),
        Ok(group) => group,
        Err(_) => return Ok("conflict"),
    };
    let observed = value["state"].as_str().unwrap_or("");
    let prior = previous(db, group)?;
    let state = if observed == "joined" {
        set_membership(db, account, group, "joined")?;
        return Ok("already_joined");
    } else if prior.as_deref() == Some("pending_approval") {
        "pending_approval"
    } else if prior
        .as_deref()
        .is_some_and(|s| matches!(s, "joining" | "uncertain"))
    {
        "uncertain"
    } else if matches!(observed, "not_joined" | "unresolved") {
        let tx = db.transaction_with_behavior(Immediate)?;
        let allowed: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM group_aliases l
            JOIN groups g ON g.id=l.group_id JOIN accounts a ON a.id=?1 WHERE l.input=?2
            AND g.id=?3 AND g.enabled=1 AND a.enabled=1 AND a.ready=1 AND a.source=?4
            AND NOT EXISTS(SELECT 1 FROM report_identity r WHERE r.account=a.id)
            AND (?5 IS NULL OR EXISTS(SELECT 1 FROM membership_jobs j WHERE j.id=?5 AND state='running'))
            AND (?6 IS NULL OR EXISTS(SELECT 1 FROM group_permissions q WHERE q.id=?6 AND q.active=1 AND q.account=a.id AND q.group_id=g.id)))",
            params![account,input,group,source,job,permission],|r| r.get(0))?;
        if !allowed {
            tx.rollback()?;
            "not_authorized"
        } else {
            set_membership(&tx, account, group, "joining")?;
            tx.commit()?;
            match telegram.call(json!({"op":"membership_join","source":source,"account":account,"link":input,"peer":value["peer"].as_i64().or(peer)})) {
                Ok(value) => match resolve(db,group,&value) {
                    Ok(target) if value["state"] == "joined" => {
                        set_membership(db,account,target,"joined")?;
                        return Ok("joined");
                    }
                    _ => "uncertain",
                },
                Err(error) => match rejected(db,job,error.as_ref())? {
                    "pending_approval" => "pending_approval",
                    "rate_limited" => "rate_limited",
                    "join_limit" => "join_limit",
                    "restricted" => "restricted",
                    "invalid" => "invalid",
                    "inaccessible" => "inaccessible",
                    _ => "uncertain",
                }
            }
        }
    } else {
        "unresolved"
    };
    if let Some((_, target, _, _)) = eligible(db, account, input)? {
        set_membership(db, account, target, state)?;
    }
    Ok(state)
}

fn rejected(
    db: &Connection,
    job: Option<i64>,
    error: &(dyn std::error::Error + Send + Sync + 'static),
) -> Result<&'static str> {
    Ok(
        match error
            .downcast_ref::<Rejection>()
            .map(|r| (r.code.as_str(), r.seconds))
        {
            Some(("flood_wait", Some(seconds))) => {
                let until = chrono::Utc::now()
                    .timestamp()
                    .saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX));
                db.execute("INSERT INTO runtime VALUES('flood_until',?) ON CONFLICT(key) DO UPDATE SET value=MAX(value,excluded.value)",[until])?;
                db.execute("UPDATE membership_jobs SET state='rate_limited',blocked_until=?2 WHERE id=?1 AND state='running'",params![job,until])?;
                "rate_limited"
            }
            Some(("join_limit", _)) => "join_limit",
            Some(("pending", _)) => "pending_approval",
            Some(("bad_link", _)) => "bad_link",
            Some(("not_group", _)) => "not_group",
            Some(("invalid", _)) => "invalid",
            Some(("restricted", _)) => "restricted",
            Some(("inaccessible", _)) => "inaccessible",
            _ => "transient",
        },
    )
}

pub fn counts(db: &Connection) -> Result<HashMap<i64, (usize, usize, usize)>> {
    let mut query = db.prepare(&format!("SELECT group_id,SUM(state='joined'),SUM(state IN ('pending_approval','uncertain','joining')),
        SUM(state IN ('error','conflict','inaccessible','unresolved','rate_limited')) FROM group_memberships WHERE account IN ({ACCOUNTS}) GROUP BY group_id"))?;
    Ok(query
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn details(db: &Connection, group: i64) -> Result<Vec<(String, String, i64)>> {
    Ok(db.prepare("SELECT a.title,m.state,m.checked FROM group_memberships m JOIN accounts a ON a.id=m.account
        WHERE m.group_id=? ORDER BY a.sort_order IS NULL,a.sort_order,a.id")?
        .query_map([group],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn record_check(db: &Connection, id: i64, state: &str) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO group_checks VALUES(?,?,unixepoch())",
        params![id, state],
    )?;
    Ok(())
}
pub fn verify_groups(db: &mut Connection, worker: &mut dyn Telegram, ids: &[i64]) -> Result<()> {
    let account = super::publishers(db)?
        .into_iter()
        .next()
        .ok_or("Cần tài khoản đang bật đã đăng nhập")?;
    let ids: HashSet<_> = ids.iter().copied().collect();
    for g in crate::database::groups(db)?
        .into_iter()
        .filter(|g| ids.contains(&g.id))
    {
        if super::blocked(db)? {
            return Err("Telegram yêu cầu chờ".into());
        }
        let mut id = g.id;
        let status=match worker.call(json!({"op":"membership_check","source":account.source,"account":account.id,"link":g.input,"peer":g.peer})){
 Ok(value) if value["peer"].as_i64().is_some_and(|p|p<0)=>match resolve(db,id,&value){Ok(target)=>{id=target;"verified"},Err(_)=>"conflict"},
 Ok(_)=>"unresolved",
 Err(err)=>rejected(db,None,err.as_ref())?
 };
        record_check(db, id, status)?;
        if matches!(status, "rate_limited" | "transient" | "join_limit") {
            return Err(label(status).into());
        }
    }
    Ok(())
}
