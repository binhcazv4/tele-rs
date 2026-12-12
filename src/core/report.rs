use crate::{
    Result,
    core::{self, Config, ReportImages, ReportTiming},
    ipc::{Rejection, Telegram},
};
use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn identity(db: &Connection) -> Result<Option<Value>> {
    let data: Option<String> = db
        .query_row("SELECT data FROM report_identity WHERE slot=1", [], |r| {
            r.get(0)
        })
        .optional()?;
    data.map(|data| serde_json::from_str(&data).map_err(Into::into))
        .transpose()
}
pub fn remember_identity(db: &Connection, info: &Value) -> Result<()> {
    if info["state"] != "ready" {
        return Ok(());
    }
    let id = info["id"].as_i64().ok_or("Thiếu danh tính Telegram")?;
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?)",
        [id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err("Tài khoản này thuộc danh sách đăng bài. Hãy đăng xuất và chọn tài khoản báo cáo riêng.".into());
    }
    db.execute("INSERT INTO report_identity VALUES (1,?,?) ON CONFLICT(slot) DO UPDATE SET account=excluded.account,data=excluded.data",
        params![id,serde_json::to_string(info)?])?;
    db.execute("DELETE FROM report_target WHERE account!=?", [id])?;
    Ok(())
}
pub fn logout(db: &Connection, worker: &mut dyn Telegram) -> Result<()> {
    worker.call(json!({"op":"report_logout"}))?;
    db.execute_batch("DELETE FROM report_target; DELETE FROM report_identity;")?;
    Ok(())
}
pub fn target(db: &Connection) -> Result<Option<Value>> {
    let data: Option<String> = db
        .query_row("SELECT data FROM report_target WHERE slot=1", [], |r| {
            r.get(0)
        })
        .optional()?;
    data.map(|data| serde_json::from_str(&data).map_err(Into::into))
        .transpose()
}
pub fn set_target(
    db: &Connection,
    worker: &mut dyn Telegram,
    link: &str,
    document: bool,
) -> Result<Value> {
    let id = identity(db)?
        .and_then(|info| info["id"].as_i64())
        .ok_or("Chưa đăng nhập tài khoản báo cáo")?;
    let info = worker.call(
        json!({"op":"report_group","account":id,"link":core::normalize(link)?,"document":document}),
    )?;
    let peer = info["peer"]
        .as_i64()
        .filter(|p| *p < 0)
        .ok_or("Cần nhóm báo cáo đã tham gia")?;
    if info["membership"] != "member" {
        return Err("Tài khoản báo cáo chưa tham gia nhóm".into());
    }
    db.execute("INSERT INTO report_target VALUES (1,?,?,?) ON CONFLICT(slot) DO UPDATE SET account=excluded.account,peer=excluded.peer,data=excluded.data",
        params![id,peer,serde_json::to_string(&info)?])?;
    Ok(info)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Payload {
    captions: Vec<String>,
    paths: Vec<String>,
    document: bool,
    marker: String,
}
#[derive(Debug, Serialize)]
pub struct Item {
    pub id: i64,
    pub run: Option<i64>,
    pub peer: i64,
    pub state: String,
    pub time: String,
    pub images: usize,
    pub messages: Vec<i64>,
}
pub fn history(db: &Connection) -> Result<Vec<Item>> {
    let mut stmt = db.prepare(
        "SELECT id,run,peer,status,updated,payload,messages FROM reports ORDER BY id DESC LIMIT 200",
    )?;
    let mut rows = stmt.query([])?;
    let mut result = vec![];
    while let Some(r) = rows.next()? {
        let body: Payload = serde_json::from_str(&r.get::<_, String>(5)?)?;
        result.push(Item {
            id: r.get(0)?,
            run: r.get(1)?,
            peer: r.get(2)?,
            state: r.get(3)?,
            time: r.get(4)?,
            images: body.paths.len(),
            messages: r
                .get::<_, Option<String>>(6)?
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?
                .unwrap_or_default(),
        });
    }
    Ok(result)
}

fn selected(
    db: &Connection,
    run: Option<i64>,
    date: Option<NaiveDate>,
    config: &Config,
) -> Result<Vec<(i64, PathBuf)>> {
    let mut stmt=db.prepare("SELECT c.intent,c.path,r.sent FROM captures c JOIN publish_results r ON r.intent=c.intent
        JOIN publish_intents i ON i.id=c.intent WHERE (?1 IS NULL OR i.run=?1) AND (c.status IN ('verified_manual','verified_desktop') OR (?2 AND c.status='receipt')) ORDER BY c.intent")?;
    let mut rows = stmt.query(params![
        run,
        config.capture.mode == super::CaptureMode::Receipt
    ])?;
    let mut result = vec![];
    while let Some(row) = rows.next()? {
        let sent: DateTime<Utc> = row.get::<_, String>(2)?.parse()?;
        let path = PathBuf::from(row.get::<_, String>(1)?);
        if date.is_none_or(|date| config.local(sent).date_naive() == date) && path.is_file() {
            result.push((row.get(0)?, path));
        }
    }
    Ok(result)
}

pub fn template(input: &str, values: &[(&str, String)]) -> Result<String> {
    let mut value = String::new();
    let mut rest = input;
    while let Some((before, tail)) = rest.split_once("{{") {
        value.push_str(before);
        let (key, next) = tail.split_once("}}").ok_or("Thiếu dấu đóng biến báo cáo")?;
        value.push_str(
            &values
                .iter()
                .find(|(name, _)| *name == key.trim())
                .ok_or("Biến báo cáo không hỗ trợ")?
                .1,
        );
        rest = next;
    }
    value.push_str(rest);
    if value.encode_utf16().count() > 3900 || value.trim().is_empty() {
        return Err("Tổng kết rỗng hoặc quá dài".into());
    }
    Ok(value)
}
pub const VARIABLES: [&str; 9] = [
    "date",
    "time",
    "account_count",
    "group_count",
    "success_count",
    "failed_count",
    "screenshot_count",
    "rotation_progress",
    "duration",
];

pub fn summary(
    db: &Connection,
    config: &Config,
    run: Option<i64>,
    date: Option<NaiveDate>,
    now: DateTime<Utc>,
) -> Result<String> {
    let mut stmt=db.prepare("SELECT id,plan,state,created FROM runs WHERE (?1 IS NULL OR id=?1) AND state NOT IN ('approved','running')")?;
    let mut rows = stmt.query([run])?;
    let mut accounts = std::collections::BTreeSet::new();
    let mut groups = std::collections::BTreeSet::new();
    let (mut success, mut failed, mut elapsed) = (0, 0, 0);
    while let Some(row) = rows.next()? {
        let created: DateTime<Utc> = row.get::<_, String>(3)?.parse()?;
        if date.is_some_and(|date| config.local(created).date_naive() != date) {
            continue;
        }
        let id: i64 = row.get(0)?;
        let plan: core::Plan = serde_json::from_str(&row.get::<_, String>(1)?)?;
        let mut intents=db.prepare("SELECT i.peer,i.state,r.sent FROM publish_intents i LEFT JOIN publish_results r ON i.id=r.intent WHERE i.run=?")?;
        let mut intents = intents.query([id])?;
        let mut end = created;
        while let Some(intent) = intents.next()? {
            let peer: i64 = intent.get(0)?;
            groups.insert(peer);
            if let Some(entry) = plan.entries.iter().find(|x| x.peer == peer) {
                accounts.insert(entry.account);
            }
            let state: String = intent.get(1)?;
            if state == "confirmed" {
                success += 1;
            } else if state != "cancelled" {
                failed += 1;
            }
            if let Some(sent) = intent.get::<_, Option<String>>(2)? {
                end = end.max(sent.parse()?);
            }
        }
        elapsed += (end - created).num_seconds().max(0);
    }
    let local = config.local(now);
    let total = core::scope(db)?.len();
    let progress:i64=db.query_row("SELECT count(*) FROM publish_intents WHERE cycle=(SELECT max(id) FROM cycles) AND state='confirmed'",[],|r|r.get(0))?;
    let values = [
        date.unwrap_or(local.date_naive()).to_string(),
        local.format("%H:%M").to_string(),
        accounts.len().to_string(),
        groups.len().to_string(),
        success.to_string(),
        failed.to_string(),
        selected(db, run, date, config)?.len().to_string(),
        format!("{progress}/{total}"),
        format!("{elapsed} giây"),
    ];
    template(
        &config.report.template,
        &VARIABLES.into_iter().zip(values).collect::<Vec<_>>(),
    )
}

pub(super) fn recipients(db: &Connection) -> Result<(i64, i64)> {
    Ok(db.query_row("SELECT t.account,t.peer FROM report_target t JOIN report_identity a ON a.account=t.account",[],|r|Ok((r.get(0)?,r.get(1)?)))
        .optional()?.ok_or("Cần xác thực tài khoản và chọn nhóm báo cáo")?)
}
fn enqueue(
    db: &Connection,
    routing: (i64, i64),
    run: Option<i64>,
    key: &str,
    config: &Config,
    captions: Vec<String>,
    paths: Vec<String>,
) -> Result<()> {
    let marker = db.query_row("SELECT 'TGRS-' || lower(hex(randomblob(10)))", [], |r| {
        r.get::<_, String>(0)
    })?;
    let payload = Payload {
        captions,
        paths,
        document: config.report.as_file,
        marker,
    };
    let now = Utc::now().to_rfc3339();
    db.execute("INSERT OR IGNORE INTO reports(report_key,run,account,peer,payload,status,created,updated) VALUES (?,?,?,?,?,'queued',?,?)",
        params![key,run,routing.0,routing.1,serde_json::to_string(&payload)?,now,now])?;
    Ok(())
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn caption(db: &Connection, config: &Config, id: i64) -> Result<String> {
    let e = core::evidence(db, id)?;
    Ok(format!(
        "{} · {} {}",
        e.title,
        config.local(e.date).format("%d/%m %H:%M"),
        e.link
    ))
}

fn dispatch(
    root: &Path,
    db: &Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    id: i64,
    retry: bool,
) -> Result<()> {
    if core::blocked(db)? {
        return Err("Đang chờ hết FloodWait".into());
    }
    let (account, peer, payload, state, retry_at, run): (
        i64,
        i64,
        String,
        String,
        Option<i64>,
        Option<i64>,
    ) = db.query_row(
        "SELECT account,peer,payload,status,retry_at,run FROM reports WHERE id=?",
        [id],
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
    )?;
    if recipients(db)? != (account, peer) {
        return Err("Danh tính hoặc nhóm báo cáo đã thay đổi".into());
    }
    let body: Payload = serde_json::from_str(&payload)?;
    let now = Utc::now();
    if retry_at.is_some_and(|at| at > now.timestamp()) {
        return Err("Đang chờ hết FloodWait".into());
    }
    if state == "sent" {
        return Ok(());
    }
    if matches!(state.as_str(), "sending" | "uncertain") {
        if !retry {
            return Ok(());
        }
        let result = worker
            .call(json!({"op":"report_check","account":account,"peer":peer,"marker":body.marker,"count":body.paths.len().max(1)}));
        if let Err(ref err) = result {
            core::register_flood(db, err.as_ref())?;
        }
        let found = result?;
        if found["messages"]
            .as_array()
            .is_some_and(|items| items.len() == body.paths.len().max(1))
        {
            db.execute(
                "UPDATE reports SET status='sent',messages=?,updated=? WHERE id=?",
                params![found["messages"].to_string(), now.to_rfc3339(), id],
            )?;
            let _ = core::log(root, config, now, "info", "report", run, "reconciled");
            return Ok(());
        }
        return Err("Chưa tìm được tin báo cáo để đối soát. Kết quả vẫn chưa xác định.".into());
    }
    if state != "queued" && !(retry && state == "failed") {
        return Ok(());
    }
    if body.paths.iter().any(|p| !Path::new(p).is_file()) {
        db.execute(
            "UPDATE reports SET status='failed',updated=? WHERE id=?",
            params![now.to_rfc3339(), id],
        )?;
        let _ = core::log(root, config, now, "warn", "report", run, "missing_image");
        return Err("Thiếu ảnh đã lưu".into());
    }
    if db.execute(
        "UPDATE reports SET status='sending',updated=? WHERE id=? AND status=?",
        params![now.to_rfc3339(), id, state],
    )? != 1
    {
        return Ok(());
    }
    let _ = core::log(root, config, now, "info", "report", run, "sending");
    let limit = if body.paths.is_empty() { 3950 } else { 920 };
    let captions: Vec<String> = body
        .captions
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let text = text
                .chars()
                .scan(0, |count, c| {
                    *count += c.len_utf16();
                    (*count <= limit).then_some(c)
                })
                .collect::<String>();
            if index == 0 {
                escape(&format!("{text}\n{}", body.marker))
            } else {
                escape(&text)
            }
        })
        .collect();
    let html = if body.paths.len() > 1 {
        json!(captions)
    } else {
        json!(captions.first())
    };
    let reply = worker.call(json!({"op":"report_send","account":account,"peer":peer,
        "html":html,"media":body.paths,"document":body.document}));
    let (state, messages, retry_at) = match reply {
        Ok(info)
            if info["messages"]
                .as_array()
                .is_some_and(|ids| ids.len() == body.paths.len().max(1)) =>
        {
            ("sent", Some(info["messages"].to_string()), None)
        }
        Err(err) => {
            core::register_flood(db, err.as_ref())?;
            let rejection = err.downcast_ref::<Rejection>();
            let state = if rejection.is_some_and(|r| {
                matches!(
                    r.code.as_str(),
                    "restricted" | "invalid" | "dependency" | "flood_wait"
                )
            }) {
                "failed"
            } else {
                "uncertain"
            };
            (
                state,
                None,
                rejection
                    .and_then(|r| r.seconds)
                    .map(|s| now.timestamp().saturating_add(s.min(604800) as i64)),
            )
        }
        _ => ("uncertain", None, None),
    };
    db.execute(
        "UPDATE reports SET status=?,messages=?,updated=?,retry_at=? WHERE id=?",
        params![state, messages, Utc::now().to_rfc3339(), retry_at, id],
    )?;
    let _ = core::log(
        root,
        config,
        Utc::now(),
        if state == "sent" { "info" } else { "warn" },
        "report",
        run,
        state,
    );
    if state == "sent" {
        Ok(())
    } else {
        Err(format!("Báo cáo: {state}").into())
    }
}

pub fn flush(
    root: &Path,
    db: &Connection,
    config: &Config,
    worker: &mut dyn Telegram,
) -> Result<()> {
    flush_job_queue(root, db, config, worker, None)
}

fn flush_job_queue(
    root: &Path,
    db: &Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: Option<i64>,
) -> Result<()> {
    if !config.report.enabled {
        return Ok(());
    }
    let mut stmt = db.prepare("SELECT r.id FROM reports r JOIN report_target t ON r.account=t.account AND r.peer=t.peer WHERE r.status='queued' AND (?1 IS NULL OR r.run=?1) ORDER BY r.id")?;
    let ids = stmt
        .query_map([run], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    for id in ids {
        dispatch(root, db, config, worker, id, false)?;
    }
    Ok(())
}
pub fn retry(
    root: &Path,
    db: &Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    id: i64,
) -> Result<()> {
    dispatch(root, db, config, worker, id, true)
}
pub fn test(
    root: &Path,
    db: &Connection,
    config: &Config,
    worker: &mut dyn Telegram,
) -> Result<()> {
    let route = recipients(db)?;
    let key = format!(
        "test:{}",
        db.query_row("SELECT hex(randomblob(12))", [], |r| r.get::<_, String>(0))?
    );
    enqueue(
        db,
        route,
        None,
        &key,
        config,
        vec!["Tin nhắn kiểm tra báo cáo BG_PR3A".into()],
        vec![],
    )?;
    let id = db.last_insert_rowid();
    dispatch(root, db, config, worker, id, false)
}

/// One entry for a post confirmed by Telegram, using its stored publication version.
#[derive(Clone, Debug)]
pub struct Published {
    pub id: i64,
    pub sent: DateTime<Utc>,
    pub post: String,
    pub group: String,
    pub account: String,
    pub peer: i64,
    pub link: String,
    pub run: i64,
    pub image: String,
    pub stage: String,
}

const PUBLICATIONS: &str = "SELECT r.intent,r.sent,
    coalesce(nullif(json_extract(v.data,'$.title'),''),substr(json_extract(v.data,'$.content'),1,80),'Tin nhắn'),
    coalesce((SELECT json_extract(entry.value,'$.group') FROM json_each(b.plan,'$.entries') entry
                WHERE json_extract(entry.value,'$.peer')=i.peer LIMIT 1),g.title,''),
    r.link,i.run,coalesce(c.path,''),coalesce(g.input,''),i.peer,
    coalesce((SELECT json_extract(entry.value,'$.account_title') FROM json_each(b.plan,'$.entries') entry
                WHERE json_extract(entry.value,'$.peer')=i.peer LIMIT 1),''),
    coalesce(c.status,''),coalesce((SELECT status FROM reports WHERE run=i.run ORDER BY id DESC LIMIT 1),''),
    coalesce((SELECT 'Lần thử '||s.attempts||': '||s.detail FROM publish_stage s
          JOIN json_each(b.plan,'$.entries') entry ON s.permission=json_extract(entry.value,'$.permission')
          WHERE s.run=i.run AND json_extract(entry.value,'$.peer')=i.peer LIMIT 1),'')
    FROM publish_results r JOIN publish_intents i ON i.id=r.intent JOIN runs b ON b.id=i.run
    JOIN post_versions v ON v.id=i.version LEFT JOIN groups g ON g.peer=i.peer LEFT JOIN captures c ON r.intent=c.intent";

fn published_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Published> {
    Ok(Published {
        id: row.get(0)?,
        sent: row.get::<_, String>(1)?.parse().map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                1,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        post: row.get(2)?,
        group: {
            let label: String = row.get(3)?;
            if label.starts_with('@') && !label.contains('/') {
                label
            } else {
                crate::core::group_label(&row.get::<_, String>(7)?, &label)
            }
        },
        link: row.get(4)?,
        run: row.get(5)?,
        image: row.get(6)?,
        peer: row.get(8)?,
        account: row.get(9)?,
        stage: {
            let image: String = row.get(10)?;
            let report: String = row.get(11)?;
            let retry: String = row.get(12)?;
            let mut stages = Vec::new();
            if !image.is_empty() {
                stages.push(format!("Ảnh: {image}"));
            }
            if !report.is_empty() {
                stages.push(format!("Báo cáo: {report}"));
            }
            if !retry.is_empty() {
                stages.push(retry);
            }
            stages.join(" · ")
        },
    })
}

pub fn recent_publications(db: &Connection) -> Result<Vec<Published>> {
    let mut query = db.prepare(&format!("{PUBLICATIONS} ORDER BY r.intent DESC LIMIT 250"))?;
    Ok(query
        .query_map([], published_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn publications(
    db: &Connection,
    config: &Config,
    day: Option<chrono::NaiveDate>,
    run: Option<i64>,
) -> Result<Vec<Published>> {
    publications_for_peer(db, config, day, run, None)
}

pub fn publications_for_peer(
    db: &Connection,
    config: &Config,
    day: Option<chrono::NaiveDate>,
    run: Option<i64>,
    peer: Option<i64>,
) -> Result<Vec<Published>> {
    let offset = config.local(Utc::now());
    let date_range = day.map(|day| {
        let local = |d: chrono::NaiveDate| {
            d.and_hms_opt(0, 0, 0)
                .and_then(|n| n.and_local_timezone(offset.timezone()).earliest())
                .map(|t| t.with_timezone(&Utc).timestamp())
        };
        (local(day), day.succ_opt().and_then(local))
    });
    let (lower, upper) = date_range.unwrap_or((None, None));
    let statement = format!(
        "{PUBLICATIONS} WHERE (?1 IS NULL OR i.run=?1)
        AND (?2 IS NULL OR unixepoch(r.sent)>=?2) AND (?3 IS NULL OR unixepoch(r.sent)<?3)
        AND (?4 IS NULL OR i.peer=?4)
        ORDER BY r.intent DESC LIMIT 250"
    );
    let mut query = db.prepare(&statement)?;
    Ok(query
        .query_map(params![run, lower, upper, peer], published_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn export_publications(path: &Path, config: &Config, rows: &[Published]) -> Result<()> {
    let mut writer = csv::Writer::from_writer(Vec::new());
    writer.write_record(["intent", "run", "group", "post", "sent", "link", "capture"])?;
    let text_cell = |text: &str| {
        if text.trim_start().starts_with(['=', '+', '-', '@']) {
            format!("'{text}")
        } else {
            text.to_owned()
        }
    };
    for row in rows {
        writer.serialize((
            row.id,
            row.run,
            text_cell(&row.group),
            text_cell(&row.post),
            config.local(row.sent).to_rfc3339(),
            text_cell(&row.link),
            text_cell(&row.image),
        ))?;
    }
    core::atomic(path, &writer.into_inner()?)?;
    Ok(())
}

#[derive(Clone)]
pub struct SelectedReport {
    route: (i64, i64),
    key: String,
    pub destination: String,
    pub messages: Vec<String>,
    pub post_count: usize,
}

pub fn prepare_selected(db: &Connection, config: &Config, ids: &[i64]) -> Result<SelectedReport> {
    use sha2::{Digest, Sha256};

    let ids: std::collections::BTreeSet<_> = ids.iter().copied().collect();
    if ids.is_empty() || ids.len() > 250 {
        return Err("Chọn từ 1 đến 250 bài đã đăng".into());
    }
    let route = recipients(db)?;
    let target = target(db)?.ok_or("Cần chọn nhóm báo cáo")?;
    let destination = format!(
        "{} · ID {}",
        target["title"].as_str().unwrap_or("Nhóm nhận"),
        route.1
    );
    let mut query = db.prepare(&format!("{PUBLICATIONS} WHERE r.intent=?"))?;
    let mut messages = Vec::new();
    let heading = format!("Báo cáo bài đã đăng · {} bài", ids.len());
    let mut page = heading.clone();
    let mut hash = Sha256::new();
    hash.update(route.0.to_le_bytes());
    hash.update(route.1.to_le_bytes());
    for id in &ids {
        hash.update(id.to_le_bytes());
        let record = query.query_row([id], published_row)?;
        let post: String = record
            .post
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(180)
            .collect();
        let group: String = record
            .group
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(120)
            .collect();
        let link: String = record.link.chars().take(600).collect();
        let line = format!(
            "\n\n#{id} · {} · {group}\n{post}{}",
            config.local(record.sent).format("%d/%m/%Y %H:%M"),
            if link.is_empty() {
                String::new()
            } else {
                format!("\n{link}")
            }
        );
        if page.encode_utf16().count() + line.encode_utf16().count() > 3700 {
            messages.push(std::mem::replace(&mut page, heading.clone()));
        }
        page.push_str(&line);
    }
    messages.push(page);
    Ok(SelectedReport {
        route,
        key: format!("selected:{:x}", hash.finalize()),
        destination,
        messages,
        post_count: ids.len(),
    })
}

pub fn send_selected(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    report: SelectedReport,
) -> Result<usize> {
    if recipients(db)? != report.route {
        return Err("Tài khoản hoặc nhóm nhận đã thay đổi. Hãy xem trước lại.".into());
    }
    let tx = db.transaction()?;
    let mut jobs = Vec::new();
    for (index, text) in report.messages.into_iter().enumerate() {
        let key = format!("{}:{index}", report.key);
        enqueue(&tx, report.route, None, &key, config, vec![text], vec![])?;
        jobs.push(
            tx.query_row("SELECT id FROM reports WHERE report_key=?", [&key], |row| {
                row.get::<_, i64>(0)
            })?,
        );
    }
    tx.commit()?;
    for id in &jobs {
        dispatch(root, db, config, worker, *id, false)?;
        let sent = db.query_row(
            "SELECT status='sent' FROM reports WHERE id=?",
            [id],
            |row| row.get::<_, bool>(0),
        )?;
        if !sent {
            return Err(
                "Có báo cáo chưa xác nhận. Mở node Gửi báo cáo để thử lại hoặc đối soát.".into(),
            );
        }
    }
    Ok(jobs.len())
}

struct Batch<'a> {
    key: &'a str,
    run: Option<i64>,
    images: &'a [(i64, PathBuf)],
    include_summary: bool,
    date: Option<NaiveDate>,
}
fn prepare(root: &Path, db: &mut Connection, config: &Config, batch: Batch<'_>) -> Result<()> {
    let route = recipients(db)?;
    let tx = db.transaction()?;
    if matches!(
        config.report.images,
        ReportImages::Individual | ReportImages::Both
    ) {
        for (i, chunk) in batch.images.chunks(10).enumerate() {
            let text = chunk
                .iter()
                .map(|(id, _)| caption(&tx, config, *id))
                .collect::<Result<Vec<_>>>()?;
            enqueue(
                &tx,
                route,
                batch.run,
                &format!("{}:individual:{i}", batch.key),
                config,
                text,
                chunk
                    .iter()
                    .map(|(_, p)| p.to_string_lossy().into_owned())
                    .collect(),
            )?;
        }
    }
    if matches!(
        config.report.images,
        ReportImages::Combined | ReportImages::Both
    ) {
        for (i, chunk) in batch
            .images
            .chunks(config.capture.windows_per_batch)
            .enumerate()
        {
            let extension = if config.capture.format == super::ImageFormat::Png {
                "png"
            } else {
                "jpg"
            };
            let prepared = batch
                .run
                .filter(|_| config.capture.save_combined && batch.key.starts_with("run:"))
                .and_then(|run| super::workflow::composite_path(&tx, run, i).ok().flatten());
            let path = prepared.unwrap_or_else(|| {
                root.join(&config.report.output_directory).join(format!(
                    "{}-{}.{extension}",
                    batch.key.replace(':', "-"),
                    i
                ))
            });
            if !path.exists() {
                core::compose(chunk, &path, &config.capture)?;
            }
            let text = chunk
                .iter()
                .map(|(id, _)| caption(&tx, config, *id))
                .collect::<Result<Vec<_>>>()?
                .join("\n");
            enqueue(
                &tx,
                route,
                batch.run,
                &format!("{}:combined:{i}", batch.key),
                config,
                vec![text],
                vec![path.to_string_lossy().into_owned()],
            )?;
        }
    }
    if batch.include_summary && config.report.summary {
        let text = summary(&tx, config, batch.run, batch.date, Utc::now())?;
        enqueue(
            &tx,
            route,
            batch.run,
            &format!("{}:summary", batch.key),
            config,
            vec![text],
            vec![],
        )?;
    }
    tx.commit()?;
    Ok(())
}
pub fn after_capture(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: i64,
    intent: i64,
    _index: usize,
) -> Result<()> {
    let images = selected(db, Some(run), None, config)?
        .into_iter()
        .filter(|(id, _)| *id == intent)
        .collect::<Vec<_>>();
    prepare(
        root,
        db,
        config,
        Batch {
            key: &format!("capture:{intent}"),
            run: Some(run),
            images: &images,
            include_summary: false,
            date: None,
        },
    )?;
    flush(root, db, config, worker)
}
pub fn after_run(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: i64,
) -> Result<()> {
    let images = if config.report.timing != ReportTiming::Daily {
        selected(db, Some(run), None, config)?
    } else {
        vec![]
    };
    prepare(
        root,
        db,
        config,
        Batch {
            key: &format!("run:{run}"),
            run: Some(run),
            images: &images,
            include_summary: true,
            date: None,
        },
    )?;
    flush_job_queue(root, db, config, worker, Some(run))
}
pub fn due(db: &Connection, config: &Config, now: DateTime<Utc>) -> Result<bool> {
    if !config.report.enabled || recipients(db).is_err() || core::blocked(db)? {
        return Ok(false);
    }
    if db.query_row("SELECT EXISTS(SELECT 1 FROM reports r JOIN report_target t ON r.account=t.account AND r.peer=t.peer WHERE r.status='queued')",[],|r|r.get::<_,bool>(0))? {return Ok(true);}
    let local = config.local(now);
    let today = local.date_naive();
    let key = format!("report_day_{today}");
    Ok(config.report.timing == ReportTiming::Daily
        && local.time() >= config.report.daily_time
        && db
            .query_row("SELECT 1 FROM runtime WHERE key=?", [key], |_| Ok(()))
            .optional()?
            .is_none())
}
pub fn tick(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    now: DateTime<Utc>,
) -> Result<()> {
    if !due(db, config, now)? {
        return Ok(());
    }
    let local = config.local(now);
    let date = local.date_naive();
    let key = format!("report_day_{date}");
    if config.report.timing == ReportTiming::Daily
        && local.time() >= config.report.daily_time
        && db
            .query_row("SELECT 1 FROM runtime WHERE key=?", [&key], |_| Ok(()))
            .optional()?
            .is_none()
    {
        let images = selected(db, None, Some(date), config)?;
        prepare(
            root,
            db,
            config,
            Batch {
                key: &format!("day:{date}"),
                run: None,
                images: &images,
                include_summary: true,
                date: Some(date),
            },
        )?;
        db.execute("INSERT OR IGNORE INTO runtime VALUES (?,1)", [key])?;
    }
    flush(root, db, config, worker)
}

#[derive(Debug, Serialize)]
pub struct TestDelivery {
    pub run_type: &'static str,
    pub status: String,
    pub messages: Vec<i64>,
    pub time: String,
}

pub fn test_isolated(
    root: &Path,
    db: &Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    images: &[PathBuf],
    text: &str,
) -> Result<TestDelivery> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    if images.len() > 10 {
        return Err("Chọn tối đa 10 ảnh cho một album thử".into());
    }
    if core::blocked(db)? {
        return Err("Đang chờ hết FloodWait".into());
    }
    let route = recipients(db)?;
    let folder = root.join("tests");
    std::fs::create_dir_all(&folder)?;
    let isolated = crate::database::connect(&folder)?;
    isolated.execute("INSERT INTO report_identity(slot,account,data) VALUES (1,?,'{}') ON CONFLICT(slot) DO UPDATE SET account=excluded.account", [route.0])?;
    isolated.execute("INSERT INTO report_target(slot,account,peer,data) VALUES (1,?,?,'{}') ON CONFLICT(slot) DO UPDATE SET account=excluded.account, peer=excluded.peer", params![route.0,route.1])?;
    let mut hash = Sha256::new();
    hash.update(route.0.to_le_bytes());
    hash.update(route.1.to_le_bytes());
    hash.update([u8::from(config.report.as_file)]);
    hash.update(text.as_bytes());
    let image_dir = folder.join("media");
    let mut paths = Vec::new();
    for path in images {
        let mut image = Vec::new();
        std::fs::File::open(path)?
            .take(20 * 1024 * 1024 + 1)
            .read_to_end(&mut image)?;
        if image.len() > 20 * 1024 * 1024 {
            return Err("Ảnh thử vượt 20 MiB".into());
        }
        let format = image::guess_format(&image)?;
        let extension = match format {
            image::ImageFormat::Png => "png",
            image::ImageFormat::Jpeg => "jpg",
            _ => return Err("Ảnh báo cáo thử phải là PNG hoặc JPEG".into()),
        };
        image::ImageReader::with_format(std::io::Cursor::new(&image), format).into_dimensions()?;
        let digest = Sha256::digest(&image);
        hash.update(digest);
        let copy = image_dir.join(format!("{digest:x}.{extension}"));
        if !copy.exists() {
            core::atomic(&copy, &image)?;
        }
        paths.push(
            copy.canonicalize()?
                .into_os_string()
                .into_string()
                .map_err(|_| "Đường dẫn ảnh cần UTF-8")?,
        );
    }
    let key = format!("test:{:x}", hash.finalize());
    let captions = std::iter::once(format!(
        "[TEST] {}",
        if text.trim().is_empty() {
            "BG_PR3A · Kiểm tra báo cáo"
        } else {
            text.trim()
        }
    ))
    .chain(std::iter::repeat_with(String::new))
    .take(images.len().max(1))
    .collect();
    enqueue(&isolated, route, None, &key, config, captions, paths)?;
    let id: i64 =
        isolated.query_row("SELECT id FROM reports WHERE report_key=?", [&key], |row| {
            row.get(0)
        })?;
    let result = dispatch(&folder, &isolated, config, worker, id, true);
    if let Some(until) = isolated
        .query_row(
            "SELECT value FROM runtime WHERE key='flood_until'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    {
        db.execute("INSERT INTO runtime VALUES ('flood_until',?) ON CONFLICT(key) DO UPDATE SET value=max(value,excluded.value)", [until])?;
    }
    let (status, messages, time): (String, Option<String>, String) = isolated.query_row(
        "SELECT status,messages,updated FROM reports WHERE id=?",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if let Err(error) = result
        && !matches!(status.as_str(), "failed" | "uncertain" | "sending")
    {
        return Err(error);
    }
    Ok(TestDelivery {
        run_type: "test",
        status,
        messages: messages
            .map(|ids| serde_json::from_str(&ids))
            .transpose()?
            .unwrap_or_default(),
        time,
    })
}
