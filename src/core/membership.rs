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

#[derive(Default)]
pub struct Scope {
    pub accounts: Vec<i64>,
    pub inputs: Vec<String>,
    pub missing: usize,
}

pub fn scope(db: &Connection) -> Result<Scope> {
    let accounts = db
        .prepare(ACCOUNTS)?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    let inputs = db
        .prepare(
            "SELECT g.input FROM groups g JOIN group_aliases l ON l.input=g.input
        WHERE g.enabled=1 ORDER BY g.sort_order IS NULL,g.sort_order,g.id",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let prior: usize = db.query_row(
        &format!(
            "SELECT count(*) FROM group_join_permissions p JOIN groups g ON g.input=p.input
        WHERE g.enabled=1 AND p.account IN ({ACCOUNTS})"
        ),
        [],
        |row| row.get(0),
    )?;
    let missing = accounts
        .len()
        .saturating_mul(inputs.len())
        .saturating_sub(prior);
    Ok(Scope {
        accounts,
        inputs,
        missing,
    })
}

pub fn approve(db: &mut Connection, reviewed: &Scope) -> Result<()> {
    let tx = db.transaction_with_behavior(Immediate)?;
    let now = chrono::Utc::now().timestamp();
    let mut save = tx.prepare(&format!("INSERT OR IGNORE INTO group_join_permissions SELECT ?1,?2,?3
        WHERE ?1 IN ({ACCOUNTS}) AND EXISTS(SELECT 1 FROM group_aliases l JOIN groups g ON g.id=l.group_id WHERE l.input=?2 AND g.enabled=1)"))?;
    for account in &reviewed.accounts {
        for input in &reviewed.inputs {
            save.execute(params![account, input, now])?;
        }
    }
    drop(save);
    tx.commit()?;
    Ok(())
}

pub fn revoke(db: &Connection, group: i64) -> Result<()> {
    db.execute("DELETE FROM group_join_permissions WHERE input IN (SELECT input FROM group_aliases WHERE group_id=?)",[group])?;
    Ok(())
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
        count(CASE WHEN p.state IN ('error','inaccessible','unresolved','not_authorized') THEN 1 END),
        j.blocked_until,count(CASE WHEN p.state IN ('skipped','already_joined') THEN 1 END)
        FROM membership_jobs j LEFT JOIN membership_pairs p ON p.job=j.id
        GROUP BY j.id ORDER BY j.id DESC LIMIT 1",[],|r| Ok(Job {
            id:r.get(0)?,state:r.get(1)?,total:r.get(2)?,done:r.get(3)?,joined:r.get(4)?,pending:r.get(5)?,errors:r.get(6)?,limited_until:r.get(7)?,skipped:r.get(8)?
        })).optional()?)
}

pub fn control(db: &Connection, job: i64, state: &str) -> Result<()> {
    if !matches!(state, "paused" | "cancelled") {
        return Err("Điều khiển đồng bộ không hợp lệ".into());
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
    let count = tx.execute(&format!("INSERT INTO membership_pairs(job,account,input,authorized)
        SELECT ?1,a.id,g.input,EXISTS(SELECT 1 FROM group_join_permissions p WHERE p.account=a.id AND p.input=g.input) FROM accounts a CROSS JOIN groups g JOIN group_aliases l ON l.input=g.input
        WHERE a.id IN ({ACCOUNTS}) AND g.enabled=1"),[job])?;
    if count == 0 {
        return Err("Cần tài khoản publisher đủ điều kiện và nhóm đang bật".into());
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

fn set_membership(db: &Connection, account: i64, group: i64, state: &str) -> Result<()> {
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
        let next = db.query_row("SELECT account,input,authorized FROM membership_pairs WHERE job=? AND state='queued' ORDER BY rowid LIMIT 1",
            [job], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?))).optional()?;
        let Some((account, input, approved_at_start)) = next else {
            db.execute(
                "UPDATE membership_jobs SET state='complete' WHERE id=? AND state='running'",
                [job],
            )?;
            return Ok(());
        };
        let finish = |db: &Connection, state: &str| -> Result<()> {
            db.execute(
                "UPDATE membership_pairs SET state=?4 WHERE job=?1 AND account=?2 AND input=?3",
                params![job, account, input, state],
            )?;
            Ok(())
        };
        let Some((source, group, peer, true)) = eligible(db, account, &input)? else {
            finish(db, "skipped")?;
            continue;
        };
        let prior: Option<String> = db
            .query_row(
                "SELECT state FROM group_memberships WHERE account=? AND group_id=?",
                params![account, group],
                |row| row.get(0),
            )
            .optional()?;
        let check = telegram.call(json!({"op":"membership_check","source":source,"account":account,"link":input,"peer":peer}));
        let value = match check {
            Ok(value) => value,
            Err(error) => {
                let status = rejected(db, job, error.as_ref())?;
                if status == "rate_limited" {
                    return Ok(());
                }
                if status == "join_limit" {
                    return Err(
                        "Telegram báo tài khoản đã đạt giới hạn tham gia. Đã tạm dừng lượt".into(),
                    );
                }
                let preserve = prior.as_deref().is_some_and(|state| {
                    matches!(state, "joining" | "uncertain" | "pending_approval")
                });
                if status == "error" {
                    if !preserve {
                        set_membership(db, account, group, status)?;
                    }
                    return Err(
                        "Chưa kiểm tra được thành viên. Có thể tiếp tục để kiểm tra lại".into(),
                    );
                }
                if !preserve {
                    set_membership(db, account, group, status)?;
                }
                finish(db, status)?;
                refresh();
                continue;
            }
        };
        let group = match resolve(db, group, &value) {
            Ok(group) => group,
            Err(_) => {
                if !prior.as_deref().is_some_and(|state| {
                    matches!(state, "joining" | "uncertain" | "pending_approval")
                }) {
                    set_membership(db, account, group, "conflict")?;
                }
                finish(db, "error")?;
                refresh();
                continue;
            }
        };
        let observed = value["state"].as_str().unwrap_or("error");
        let previous: Option<String> = db
            .query_row(
                "SELECT state FROM group_memberships WHERE account=? AND group_id=?",
                params![account, group],
                |r| r.get(0),
            )
            .optional()?;
        let sticky = match previous.as_deref() {
            Some("pending_approval") => Some("pending_approval"),
            Some("joining" | "uncertain") => Some("uncertain"),
            _ => None,
        };
        let authorized: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM group_join_permissions WHERE account=? AND input=?)",
            params![account, input],
            |row| row.get(0),
        )?;
        let state = if observed == "joined" {
            "joined"
        } else if let Some(state) = sticky {
            state
        } else if matches!(observed, "not_joined" | "unresolved") && authorized && approved_at_start
        {
            // Persist intent together with the final scope check. Other jobs
            // cannot use these sessions while the execution lock is held.
            let tx = db.unchecked_transaction()?;
            let in_scope: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM group_join_permissions p JOIN group_aliases l ON l.input=p.input
                JOIN groups g ON g.id=l.group_id JOIN accounts a ON a.id=p.account CROSS JOIN membership_jobs j
                WHERE p.account=?1 AND p.input=?2 AND g.id=?3 AND g.enabled=1 AND a.enabled=1 AND a.ready=1
                AND a.source=?4 AND j.id=?5 AND j.state='running'
                AND NOT EXISTS(SELECT 1 FROM report_identity r WHERE r.account=a.id))",
                params![account,input,group,source,job],|r| r.get(0))?;
            if !in_scope {
                tx.rollback()?;
                if !running(db)? {
                    return Ok(());
                }
                finish(db, "skipped")?;
                continue;
            }
            set_membership(&tx, account, group, "joining")?;
            tx.commit()?;
            match telegram.call(json!({"op":"membership_join","source":source,"account":account,"link":input,"peer":value["peer"].as_i64().or(peer)})) {
                Ok(value) => match resolve(db,group,&value) {
                    Ok(target) => {
                        let state = if value["state"] == "joined" {"joined"} else {"uncertain"};
                        set_membership(db,account,target,state)?;
                        state
                    }
                    Err(_) => "uncertain",
                },
                Err(error) => {
                    match rejected(db,job,error.as_ref())? {
                        "rate_limited" => { set_membership(db,account,group,"rate_limited")?; return Ok(()); }
                        "join_limit" => {
                            set_membership(db,account,group,"rate_limited")?;
                            return Err("Telegram báo tài khoản đã đạt giới hạn tham gia. Đã tạm dừng lượt".into());
                        }
                        "pending_approval" => "pending_approval",
                        "inaccessible" => "inaccessible",
                        _ => "uncertain",
                    }
                }
            }
        } else if matches!(observed, "not_joined" | "unresolved") {
            "not_authorized"
        } else {
            "error"
        };
        // Joining may have merged the placeholder into another canonical row.
        if let Some((_, target, _, _)) = eligible(db, account, &input)? {
            set_membership(db, account, target, state)?;
        }
        finish(
            db,
            if observed == "joined" {
                "already_joined"
            } else {
                state
            },
        )?;
        refresh();
    }
}

fn rejected(
    db: &Connection,
    job: i64,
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
            Some(("invalid" | "restricted" | "inaccessible", _)) => "inaccessible",
            _ => "error",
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
