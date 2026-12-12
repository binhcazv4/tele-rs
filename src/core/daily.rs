use crate::{
    Result,
    core::{self, Config, Plan},
    database,
};
use chrono::Utc;
use rusqlite::Connection;

#[derive(Clone)]
pub struct Review {
    pub plan: Plan,
    pub preset: String,
    pub limit: usize,
}

pub fn review(db: &mut Connection, config: &Config) -> Result<Review> {
    let tx = db.transaction()?;
    Ok(Review {
        plan: core::preview_daily(&tx, config, Utc::now())?,
        preset: if config.posts.message.is_some() {
            "Nhập trực tiếp".into()
        } else if config.posts.daily_ab {
            "Xoay A/B".into()
        } else {
            config.posts.default_preset.clone()
        },
        limit: config.campaign.groups_per_run,
    })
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
    if core::scope(db)?.is_empty() {
        return Err("Cần ít nhất một nhóm đang bật và một tài khoản đăng bài đã đăng nhập".into());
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
