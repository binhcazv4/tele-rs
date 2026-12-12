use crate::{
    Result,
    core::{Plan, PostData},
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior::Immediate, params};
use serde::Serialize;
use std::{fs, path::Path, time::Duration};

pub fn connect(root: &Path) -> Result<Connection> {
    fs::create_dir_all(root)?;
    let mut db = Connection::open(root.join("state.db"))?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
    let before = db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?;
    if (1..7).contains(&before) {
        // VACUUM copies committed database pages, including pages still in WAL.
        let backup = root.join(if before < 4 {
            format!("state-before-schema-4-v{before}.db")
        } else if before < 5 {
            format!("state-before-schema-5-v{before}.db")
        } else if before < 6 {
            format!("state-before-schema-6-v{before}.db")
        } else {
            format!("state-before-schema-7-v{before}.db")
        });
        if !backup.exists() {
            let file = tempfile::NamedTempFile::new_in(root)?;
            db.execute(
                "VACUUM main INTO ?1",
                [file.path().to_string_lossy().as_ref()],
            )?;
            if let Err(error) = file.persist_noclobber(backup)
                && error.error.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(error.error.into());
            }
        }
    }
    let tx = db.transaction_with_behavior(Immediate)?;
    let version = tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?;
    match version {
        0 => {
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.execute_batch(include_str!("report.sql"))?;
        }
        1 => tx.execute_batch(include_str!("report.sql"))?,
        2..=7 => (),
        _ => return Err("Phiên bản dữ liệu chưa được hỗ trợ".into()),
    }
    if version < 3 {
        tx.execute_batch(
            "ALTER TABLE groups ADD COLUMN notes TEXT NOT NULL DEFAULT ''; PRAGMA user_version=3;",
        )?;
    }
    if version < 4 {
        tx.execute_batch(include_str!("v4.sql"))?;
    }
    if version < 5 {
        tx.execute_batch(include_str!("v5.sql"))?;
    }
    if version < 6 {
        tx.execute_batch(include_str!("v6.sql"))?;
    }
    if version < 7 {
        tx.execute_batch(include_str!("v7.sql"))?;
    }
    tx.execute_batch("CREATE TABLE IF NOT EXISTS group_checks(group_id INTEGER PRIMARY KEY REFERENCES groups(id) ON DELETE CASCADE,status TEXT NOT NULL,checked INTEGER NOT NULL);")?;
    tx.commit()?;
    Ok(db)
}

#[derive(Debug, Serialize)]
pub struct Account {
    pub id: i64,
    pub source: String,
    pub title: String,
    pub username: String,
    pub avatar: String,
    pub ready: bool,
    pub enabled: bool,
}
pub fn accounts(db: &Connection) -> Result<Vec<Account>> {
    let mut stmt =
        db.prepare("SELECT id,source,title,username,avatar,ready,enabled FROM accounts ORDER BY sort_order IS NULL,sort_order,title,id")?;
    Ok(stmt
        .query_map([], |r| {
            Ok(Account {
                id: r.get(0)?,
                source: r.get(1)?,
                title: r.get(2)?,
                username: r.get(3)?,
                avatar: r.get(4)?,
                ready: r.get(5)?,
                enabled: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}
#[derive(Debug, Serialize)]
pub struct Group {
    pub id: i64,
    pub input: String,
    pub peer: Option<i64>,
    pub title: String,
    pub membership: String,
    pub enabled: bool,
    pub account: Option<i64>,
    pub scope: Option<String>,
    pub last_sent: Option<String>,
    pub notes: String,
    pub avatar: String,
    pub state: Option<String>,
}
pub fn groups(db: &Connection) -> Result<Vec<Group>> {
    let mut stmt = db.prepare("SELECT g.id,g.input,g.peer,g.title,g.membership,g.enabled,p.account,p.scope,
       (SELECT MAX(r.sent) FROM publish_results r JOIN publish_intents i ON r.intent=i.id WHERE i.peer=g.peer),
       (SELECT i.state FROM publish_intents i WHERE i.peer=g.peer AND i.cycle=(SELECT MAX(id) FROM cycles)), g.avatar,g.notes
       FROM groups g LEFT JOIN group_permissions p ON p.group_id=g.id AND p.active=1 ORDER BY g.sort_order IS NULL,g.sort_order,g.title,g.id")?;
    Ok(stmt
        .query_map([], |r| {
            Ok(Group {
                id: r.get(0)?,
                input: r.get(1)?,
                peer: r.get(2)?,
                title: r.get(3)?,
                membership: r.get(4)?,
                enabled: r.get(5)?,
                account: r.get(6)?,
                scope: r.get(7)?,
                last_sent: r.get(8)?,
                state: r.get(9)?,
                avatar: r.get(10)?,
                notes: r.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn authorize(db: &mut Connection, group: i64, account: i64, scope: &str) -> Result<()> {
    if scope.trim().is_empty() {
        return Err("Cần mô tả bằng chứng và phạm vi quyền".into());
    }
    let tx = db.transaction_with_behavior(Immediate)?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM groups WHERE id=?1)
       AND EXISTS(SELECT 1 FROM accounts WHERE id=?2 AND ready=1)
       AND NOT EXISTS(SELECT 1 FROM report_identity WHERE account=?2)",
        params![group, account],
        |r| r.get::<_, bool>(0),
    )? {
        return Err("Cần nhóm đã lưu và tài khoản publisher đã xác thực".into());
    }
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM group_permissions WHERE group_id=? AND account=? AND scope=? AND active=1)",
        params![group, account, scope.trim()],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    tx.execute(
        "UPDATE group_permissions SET active=0 WHERE group_id=?",
        [group],
    )?;
    tx.execute(
        "INSERT INTO group_permissions(group_id,account,scope,approved_at) VALUES (?,?,?,?)",
        params![group, account, scope.trim(), Utc::now().to_rfc3339()],
    )?;

    tx.commit()?;
    Ok(())
}
pub fn revoke(db: &Connection, group: i64) -> Result<()> {
    db.execute(
        "UPDATE group_permissions SET active=0 WHERE group_id=?",
        [group],
    )?;
    Ok(())
}
pub fn delete_group(db: &mut Connection, group: i64) -> Result<()> {
    remove_rows(db, List::Groups, &[group])
}
pub fn save_post(db: &mut Connection, id: Option<i64>, post: &PostData) -> Result<i64> {
    if post.content.trim().is_empty()
        && post.media.is_empty()
        && post.title.trim().is_empty()
        && post.variables.is_empty()
    {
        return Err("Nhập tin nhắn hoặc chọn tệp".into());
    }
    let tx = db.transaction_with_behavior(Immediate)?;
    let id = if let Some(id) = id {
        if tx.execute(
            "UPDATE posts SET title=?,preset=? WHERE id=?",
            params![post.title, post.preset, id],
        )? != 1
        {
            return Err("Không tìm thấy bài".into());
        }
        id
    } else {
        tx.execute(
            "INSERT INTO posts(title,preset) VALUES (?,?)",
            params![post.title, post.preset],
        )?;
        tx.last_insert_rowid()
    };
    tx.execute(
        "INSERT INTO post_versions(post,data) VALUES (?,?)",
        params![id, serde_json::to_string(post)?],
    )?;
    tx.commit()?;
    Ok(id)
}
pub fn posts(db: &Connection) -> Result<Vec<(i64, PostData, bool)>> {
    let mut stmt = db.prepare("SELECT p.id,v.data,NOT EXISTS(SELECT 1 FROM publish_intents i JOIN post_versions old ON old.id=i.version WHERE old.post=p.id AND i.state!='cancelled') FROM posts p JOIN post_versions v ON v.id=(SELECT MAX(id) FROM post_versions WHERE post=p.id) WHERE p.preset!='__direct' ORDER BY p.id")?;
    let mut rows = stmt.query([])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        result.push((
            row.get(0)?,
            serde_json::from_str(&row.get::<_, String>(1)?)?,
            row.get(2)?,
        ));
    }
    Ok(result)
}
pub fn save_plan(db: &Connection, plan: &Plan) -> Result<i64> {
    if plan.entries.is_empty() {
        return Err("Không có đích đủ điều kiện".into());
    }
    let mut plan = plan.clone();
    if plan.entries[0].version == 0 {
        let message = &plan.entries[0].rendered.text;
        db.execute(
            "INSERT OR IGNORE INTO presets VALUES ('__direct','Nhập trực tiếp','{{content}}')",
            [],
        )?;
        db.execute("INSERT INTO posts(title,preset) VALUES ('','__direct')", [])?;
        let post = PostData {
            content: message.clone(),
            preset: "__direct".into(),
            ..Default::default()
        };
        db.execute(
            "INSERT INTO post_versions(post,data) VALUES (?,?)",
            params![db.last_insert_rowid(), serde_json::to_string(&post)?],
        )?;
        let version = db.last_insert_rowid();
        for entry in &mut plan.entries {
            entry.version = version;
        }
    }
    for entry in &mut plan.entries {
        if entry.permission == 0 {
            let group = entry.group_id.ok_or("Thiếu nhóm trong lượt")?;
            let account = entry.account;
            let allowed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM groups g CROSS JOIN accounts a
                WHERE g.id=?1 AND g.enabled=1 AND a.id=?2 AND a.enabled=1 AND a.ready=1
                  AND NOT EXISTS(SELECT 1 FROM report_identity WHERE account=a.id))",
                params![group, account],
                |r| r.get(0),
            )?;
            if !allowed {
                return Err("Nhóm hoặc tài khoản đã tắt".into());
            }
            db.execute(
                "UPDATE group_permissions SET active=0 WHERE group_id=? AND active=1",
                [group],
            )?;
            db.execute("INSERT INTO group_permissions(group_id,account,scope,approved_at) VALUES (?,?,'Tự phân công',?)",
                params![group,account,Utc::now().to_rfc3339()])?;
            entry.permission = db.last_insert_rowid();
        }
    }
    db.execute(
        "INSERT INTO runs(cycle,plan,state,created) VALUES (?,?,'approved',?)",
        params![
            plan.cycle,
            serde_json::to_string(&plan)?,
            Utc::now().to_rfc3339()
        ],
    )?;
    Ok(db.last_insert_rowid())
}
pub fn plan(db: &Connection, id: i64) -> Result<(Plan, String)> {
    let (plan, state): (String, String) =
        db.query_row("SELECT plan,state FROM runs WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    Ok((serde_json::from_str(&plan)?, state))
}
pub fn current_cycle(db: &Connection) -> Result<i64> {
    Ok(db.query_row("SELECT MAX(id) FROM cycles", [], |r| r.get(0))?)
}
pub fn control(db: &Connection, action: &str) -> Result<usize> {
    if !matches!(action, "go" | "pause" | "stop") {
        return Err("Lệnh điều khiển không hợp lệ".into());
    }
    Ok(db.execute(
        "UPDATE runs SET control=? WHERE state='running' AND control!='stop'",
        [action],
    )?)
}
pub fn recover(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(Immediate)?;
    tx.execute(
        "UPDATE publish_intents SET state='uncertain' WHERE state='sending'",
        [],
    )?;
    tx.execute(
        "UPDATE runs SET state='interrupted' WHERE state='running'",
        [],
    )?;
    tx.execute(
        "UPDATE reports SET status='uncertain' WHERE status='sending'",
        [],
    )?;
    tx.execute("UPDATE run_steps SET state='interrupted',detail='Phiên trước bị gián đoạn' WHERE state='running'", [])?;
    tx.commit()?;
    Ok(())
}
pub fn used_in_cycle(db: &Connection, cycle: i64, peer: i64) -> Result<bool> {
    Ok(db
        .query_row(
            "SELECT 1 FROM publish_intents WHERE cycle=? AND peer=? AND state!='cancelled'",
            params![cycle, peer],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum List {
    Accounts,
    Groups,
}
impl List {
    fn table(self) -> &'static str {
        match self {
            Self::Accounts => "accounts",
            Self::Groups => "groups",
        }
    }

    pub fn order(self, db: &Connection) -> Result<Vec<i64>> {
        let mut query = db.prepare(&format!(
            "SELECT id FROM {} ORDER BY sort_order IS NULL,sort_order,title,id",
            self.table()
        ))?;
        Ok(query
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn reorder(self, db: &mut Connection, ids: &[i64]) -> Result<()> {
        let tx = db.transaction_with_behavior(Immediate)?;
        let mut current = self.order(&tx)?;
        let mut proposed = ids.to_vec();
        current.sort_unstable();
        proposed.sort_unstable();
        if current != proposed {
            return Err("Danh sách đã thay đổi. Thử sắp xếp lại.".into());
        }
        {
            let mut update = tx.prepare(&format!(
                "UPDATE {} SET sort_order=? WHERE id=?",
                self.table()
            ))?;
            for (index, id) in ids.iter().enumerate() {
                update.execute(params![index as i64, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn enable(self, db: &mut Connection, ids: &[i64], enabled: bool) -> Result<()> {
        let tx = db.transaction_with_behavior(Immediate)?;
        {
            let mut update =
                tx.prepare(&format!("UPDATE {} SET enabled=? WHERE id=?", self.table()))?;
            for id in ids {
                update.execute(params![enabled, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

pub fn remove_rows(db: &mut Connection, list: List, ids: &[i64]) -> Result<()> {
    let tx = db.transaction_with_behavior(Immediate)?;
    for id in ids {
        let (unlink, delete) = match list {
            List::Groups => (
                "DELETE FROM group_permissions WHERE group_id=?",
                "DELETE FROM groups WHERE id=?",
            ),
            List::Accounts => (
                "DELETE FROM group_permissions WHERE account=?",
                "DELETE FROM accounts WHERE id=?",
            ),
        };
        tx.execute(unlink, [id])?;
        tx.execute(delete, [id])?;
    }
    tx.commit()?;
    Ok(())
}
pub fn archive_posts(db: &mut Connection, ids: &[i64]) -> Result<()> {
    let tx = db.transaction_with_behavior(Immediate)?;
    tx.execute(
        "INSERT OR IGNORE INTO presets VALUES ('__direct','Nhập trực tiếp','{{content}}')",
        [],
    )?;
    for id in ids {
        tx.execute("UPDATE posts SET preset='__direct' WHERE id=?", [id])?;
    }
    tx.commit()?;
    Ok(())
}
