use crate::{
    Result,
    core::{self, Config, Plan},
    database,
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;

// Disabled destinations remain in an approved envelope so toggling them back on
// does not require reapproval. Execution always uses the live eligible subset.
fn envelope(db: &Connection) -> Result<BTreeSet<i64>> {
    let mut query = db.prepare("SELECT id FROM group_permissions WHERE active=1")?;
    Ok(query
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn scope_approved(db: &Connection, config: &Config) -> Result<bool> {
    let approval: Option<(String, usize)> = db
        .query_row(
            "SELECT permissions,max_groups FROM daily_approvals WHERE preset=?",
            [&config.posts.default_preset],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((permissions, limit)) = approval else {
        return Ok(false);
    };
    let approved: BTreeSet<i64> = serde_json::from_str(&permissions)?;
    Ok(config.campaign.groups_per_run <= limit
        && core::scope(db)?
            .iter()
            .all(|permission| approved.contains(permission)))
}

#[derive(Clone)]
pub struct Review {
    pub plan: Plan,
    pub scope: Vec<(i64, String, String, String)>,
    pub preset: String,
    pub limit: usize,
    pub mode: core::Mode,
}

pub fn review(db: &mut Connection, config: &Config) -> Result<Review> {
    let tx = db.transaction()?;
    let plan = core::preview_daily(&tx, config, Utc::now())?;
    let mut query = tx.prepare(
        "SELECT p.id,g.title,a.title,p.scope FROM group_permissions p
         JOIN groups g ON g.id=p.group_id JOIN accounts a ON a.id=p.account
         WHERE p.active=1 ORDER BY g.sort_order IS NULL,g.sort_order,g.title,g.id",
    )?;
    let scope = query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Review {
        plan,
        scope,
        preset: config.posts.default_preset.clone(),
        limit: config.campaign.groups_per_run,
        mode: config.campaign.mode,
    })
}

pub fn approve(db: &mut Connection, config: &Config, reviewed: &Review) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let shown: BTreeSet<_> = reviewed.scope.iter().map(|row| row.0).collect();
    let actual = core::preview_daily(&tx, config, reviewed.plan.created)?;
    if actual.entries.is_empty()
        || reviewed.preset != config.posts.default_preset
        || reviewed.limit != config.campaign.groups_per_run
        || reviewed.mode != config.campaign.mode
        || serde_json::to_vec(&actual)? != serde_json::to_vec(&reviewed.plan)?
        || envelope(&tx)? != shown
    {
        return Err("Lượt hoặc phạm vi đã thay đổi. Hãy xem trước lại.".into());
    }
    tx.execute(
        "INSERT INTO daily_approvals(preset,permissions,max_groups) VALUES (?,?,?)
         ON CONFLICT(preset) DO UPDATE SET permissions=excluded.permissions,max_groups=excluded.max_groups",
        params![reviewed.preset, serde_json::to_string(&shown)?,reviewed.limit],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn check(db: &Connection, config: &Config) -> Result<()> {
    if !config.telegram.api_configured() {
        return Err("Cần API ID và API Hash hợp lệ".into());
    }
    if core::blocked(db)? {
        return Err("Telegram đang giới hạn gửi (FloodWait)".into());
    }
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE state='running')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Err("Đang có lượt chạy".into());
    }
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM publish_intents WHERE state IN ('sending','uncertain'))",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Err("Còn bài chưa đối soát. Mở Lịch sử để kiểm tra kết quả.".into());
    }
    if config.report.enabled
        && (core::report::identity(db)?.is_none() || core::report::target(db)?.is_none())
    {
        return Err("Cần xác thực tài khoản và nhóm nhận báo cáo".into());
    }
    if core::scope(db)?.is_empty() {
        return Err("Chưa có nhóm được duyệt với tài khoản sẵn sàng".into());
    }
    Ok(())
}

// Caller holds the same execution lock used by the scheduler and by explicit runs.
pub fn prepare(db: &mut Connection, config: &Config) -> Result<i64> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let run = prepare_in(&tx, config)?;
    tx.commit()?;
    Ok(run)
}

pub(super) fn prepare_in(db: &Connection, config: &Config) -> Result<i64> {
    check(db, config)?;
    if !scope_approved(db, config)? {
        return Err("Cần xem trước và duyệt phạm vi lần đầu hoặc sau khi mở rộng".into());
    }
    let plan = core::preview_daily(db, config, Utc::now())?;
    if plan.entries.is_empty() {
        return Err(plan
            .excluded
            .first()
            .map(|(_, reason)| reason.as_str())
            .unwrap_or("Không còn nhóm đủ điều kiện")
            .to_owned()
            .into());
    }
    database::save_plan(db, &plan)
}
