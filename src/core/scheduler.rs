use crate::{
    Result,
    core::{self, Config, Missed},
    database,
    ipc::Telegram,
};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ScheduleKind {
    OneShot { date: NaiveDate },
    Daily,
    DaysOfWeek { days: Vec<u32> },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Approved {
    pub kind: ScheduleKind,
    pub timezone: chrono_tz::Tz,
    pub times: Vec<NaiveTime>,
    pub missed: Missed,
    pub limit: usize,
    pub mode: core::Mode,
    pub approved: DateTime<Utc>,
    pub new_cycle: bool,
    #[serde(default)]
    pub preset: Option<String>,
}
impl Approved {
    pub fn due(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let day = now.with_timezone(&self.timezone).date_naive();
        let mut latest = None;
        let dates: Vec<_> = match self.kind {
            ScheduleKind::OneShot { date } => vec![date],
            _ => (0..=7)
                .filter_map(|delta| day.checked_sub_signed(Duration::days(delta)))
                .collect(),
        };
        for date in dates {
            if let ScheduleKind::DaysOfWeek { ref days } = self.kind
                && !days.contains(&date.weekday().number_from_monday())
            {
                continue;
            }
            for time in &self.times {
                let Some(local) = self
                    .timezone
                    .from_local_datetime(&date.and_time(*time))
                    .earliest()
                else {
                    continue;
                };
                let slot = local.with_timezone(&Utc);
                if slot > self.approved
                    && slot <= now
                    && (self.missed == Missed::CatchUp || now - slot < Duration::minutes(2))
                {
                    latest = latest.max(Some(slot));
                }
            }
        }
        latest
    }
}

pub fn approve(
    db: &mut Connection,
    config: &Config,
    kind: ScheduleKind,
    new_cycle: bool,
) -> Result<i64> {
    let scope = core::scope(db)?;
    if scope.is_empty() {
        return Err("Lịch cần nhóm đã duyệt quyền".into());
    }
    let approved = Approved {
        kind,
        timezone: config.general.timezone,
        times: config.schedule.times.clone(),
        missed: config.schedule.missed_run,
        limit: config.campaign.groups_per_run,
        mode: config.campaign.mode,
        approved: Utc::now(),
        new_cycle,
        preset: Some(config.posts.default_preset.clone()),
    };
    let tx = db.transaction()?;
    tx.execute("UPDATE schedules SET active=0 WHERE active=1", [])?;
    tx.execute(
        "INSERT INTO schedules(spec,scope) VALUES (?,?)",
        params![
            serde_json::to_string(&approved)?,
            serde_json::to_string(&scope)?
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(id)
}
pub fn active(db: &Connection) -> Result<Option<Approved>> {
    let row: Option<String> = db
        .query_row(
            "SELECT spec FROM schedules WHERE active=1 ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.map(|text| serde_json::from_str(&text)).transpose()?)
}

type Pending = (i64, Approved, String, DateTime<Utc>);

fn pending(db: &Connection, config: &Config, now: DateTime<Utc>) -> Result<Option<Pending>> {
    if !config.schedule.enabled || core::blocked(db)? {
        return Ok(None);
    }
    let choice = db
        .query_row(
            "SELECT id,spec,scope,last_slot FROM schedules WHERE active=1 ORDER BY id DESC LIMIT 1",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((id, text, scope, last)) = choice else {
        return Ok(None);
    };
    let approved: Approved = serde_json::from_str(&text)?;
    Ok(approved
        .due(now)
        .filter(|slot| {
            last.as_deref()
                .is_none_or(|last| slot.to_rfc3339().as_str() > last)
        })
        .map(|slot| (id, approved, scope, slot)))
}
pub fn has_due(db: &Connection, config: &Config, now: DateTime<Utc>) -> Result<bool> {
    Ok(pending(db, config, now)?.is_some())
}

pub fn tick(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    now: DateTime<Utc>,
) -> Result<()> {
    let Some((id, approved, saved, slot)) = pending(db, config, now)? else {
        return Ok(());
    };
    let scope = serde_json::to_string(&core::scope(db)?)?;
    let result = (|| -> Result<i64> {
        core::daily::check(db, config)?;
        if scope != saved
            || config.campaign.groups_per_run != approved.limit
            || config.campaign.mode != approved.mode
            || approved
                .preset
                .as_ref()
                .is_some_and(|value| value != &config.posts.default_preset)
            || config.general.timezone != approved.timezone
            || config.schedule.times != approved.times
            || config.schedule.missed_run != approved.missed
        {
            return Err("Phạm vi hoặc cấu hình lịch đã thay đổi, cần duyệt lại".into());
        }
        let tx = db.transaction()?;
        if approved.new_cycle {
            tx.execute("INSERT INTO cycles(created) VALUES (?)", [now.to_rfc3339()])?;
        }
        let plan = if approved.preset.is_some() {
            core::preview_daily(&tx, config, now)?
        } else {
            core::preview(&tx, config, now)?
        };
        let run = database::save_plan(&tx, &plan)?;
        tx.execute(
            "UPDATE schedules SET last_slot=?,active=? WHERE id=?",
            params![
                slot.to_rfc3339(),
                match approved.kind {
                    ScheduleKind::OneShot { date } => approved.times.iter().any(|time| approved
                        .timezone
                        .from_local_datetime(&date.and_time(*time))
                        .earliest()
                        .is_some_and(|local| local.with_timezone(&Utc) > slot)),
                    _ => true,
                },
                id
            ],
        )?;
        tx.commit()?;
        Ok(run)
    })();
    match result {
        Ok(run) => core::run(root, db, config, worker, run),
        Err(err) => {
            db.execute("UPDATE schedules SET active=0 WHERE id=?", [id])?;
            let _ = core::log(
                root,
                config,
                now,
                "warn",
                "schedule",
                None,
                "approval_paused",
            );
            Err(err)
        }
    }
}

pub fn next(db: &Connection, config: &Config, now: DateTime<Utc>) -> Result<Option<DateTime<Utc>>> {
    if !config.schedule.enabled {
        return Ok(None);
    }
    let spec: Option<String> = db
        .query_row(
            "SELECT spec FROM schedules WHERE active=1 ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(spec) = spec else { return Ok(None) };
    let schedule: Approved = serde_json::from_str(&spec)?;
    let date = now.with_timezone(&schedule.timezone).date_naive();
    let dates = match schedule.kind {
        ScheduleKind::OneShot { date } => vec![date],
        _ => (0..=7)
            .filter_map(|n| date.checked_add_signed(Duration::days(n)))
            .collect(),
    };
    Ok(dates
        .into_iter()
        .filter(|day| match &schedule.kind {
            ScheduleKind::DaysOfWeek { days } => days.contains(&day.weekday().number_from_monday()),
            _ => true,
        })
        .flat_map(|day| {
            schedule.times.iter().filter_map(move |time| {
                schedule
                    .timezone
                    .from_local_datetime(&day.and_time(*time))
                    .earliest()
                    .map(|time| time.with_timezone(&Utc))
            })
        })
        .filter(|time| *time > now && *time > schedule.approved)
        .min())
}
