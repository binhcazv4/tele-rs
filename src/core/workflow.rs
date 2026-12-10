use crate::{
    Result,
    core::{self, Capture, CaptureMode, Config, Report, ReportTiming, WindowManagement, report},
    database,
    ipc::Telegram,
    platform::desktop,
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Prepare,
    Publish,
    Windows,
    Capture,
    Compose,
    Report,
    Finalize,
}

impl Step {
    pub const ALL: [Self; 7] = [
        Self::Prepare,
        Self::Publish,
        Self::Windows,
        Self::Capture,
        Self::Compose,
        Self::Report,
        Self::Finalize,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Publish => "publish",
            Self::Windows => "windows",
            Self::Capture => "capture",
            Self::Compose => "compose",
            Self::Report => "report",
            Self::Finalize => "finalize",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Prepare => "Chuẩn bị",
            Self::Publish => "Đăng bài",
            Self::Windows => "Cửa sổ Telegram",
            Self::Capture => "Chụp ảnh",
            Self::Compose => "Ghép ảnh",
            Self::Report => "Báo cáo",
            Self::Finalize => "Hoàn tất",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Options {
    capture: Capture,
    windows: WindowManagement,
    report: Report,
    report_route: Option<(i64, i64)>,
}
fn snapshot(db: &Connection, config: &Config, run: i64) -> Result<Config> {
    let options = Options {
        capture: config.capture.clone(),
        windows: config.window_management.clone(),
        report: config.report.clone(),
        report_route: report::recipients(db).ok(),
    };
    db.execute(
        "INSERT OR IGNORE INTO run_options VALUES (?,?)",
        params![run, serde_json::to_string(&options)?],
    )?;
    let text: String = db.query_row("SELECT options FROM run_options WHERE run=?", [run], |r| {
        r.get(0)
    })?;
    let options: Options = serde_json::from_str(&text)?;
    let mut snapshot = config.clone();
    snapshot.capture = options.capture;
    snapshot.window_management = options.windows;
    snapshot.report = options.report;
    Ok(snapshot)
}

pub fn prepare(db: &mut Connection, config: &Config) -> Result<i64> {
    let run = core::daily::prepare(db, config)?;
    snapshot(db, config, run)?;
    record(
        db,
        run,
        Step::Prepare,
        "complete",
        "Đã chốt hàng đợi và cấu hình lượt",
    )?;
    Ok(run)
}

#[derive(Serialize)]
pub struct State {
    pub step: Step,
    pub state: String,
    pub detail: String,
}

pub fn status(db: &Connection, run: i64) -> Result<Vec<State>> {
    let (_, overall) = database::plan(db, run)?;
    let mut query = db.prepare("SELECT state,detail FROM run_steps WHERE run=? AND step=?")?;
    let mut result = Vec::new();
    for step in Step::ALL {
        let row = query
            .query_row(params![run, step.key()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .optional()?;
        let (state, detail) = row.unwrap_or_else(|| {
            if step == Step::Prepare || (overall == "completed" && step == Step::Publish) {
                ("complete".into(), "Từ dữ liệu lượt đã lưu".into())
            } else {
                ("pending".into(), String::new())
            }
        });
        result.push(State {
            step,
            state,
            detail,
        });
    }
    Ok(result)
}

fn record(db: &Connection, run: i64, step: Step, state: &str, detail: &str) -> Result<()> {
    db.execute("INSERT INTO run_steps VALUES (?,?,?,?,?) ON CONFLICT(run,step) DO UPDATE SET state=excluded.state,detail=excluded.detail,updated=excluded.updated",
        params![run,step.key(),state,detail,Utc::now().to_rfc3339()])?;
    Ok(())
}

fn intents(db: &Connection, run: i64) -> Result<Vec<(i64, i64, String)>> {
    let mut stmt=db.prepare("SELECT i.id,i.peer,r.link FROM publish_intents i JOIN publish_results r ON r.intent=i.id WHERE i.run=? ORDER BY i.id")?;
    Ok(stmt
        .query_map([run], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn compose_run(
    root: &Path,
    db: &Connection,
    config: &Config,
    run: i64,
) -> Result<Vec<core::Composite>> {
    let intents = intents(db, run)?;
    let mut query=db.prepare("SELECT path FROM captures WHERE intent=? AND (status IN ('verified_manual','verified_desktop') OR (?2 AND status='receipt'))")?;
    let mut files = Vec::new();
    for (intent, _, _) in intents {
        let path: Option<String> = query
            .query_row(
                params![intent, config.capture.mode == CaptureMode::Receipt],
                |r| r.get(0),
            )
            .optional()?;
        let path = path
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .ok_or_else(|| format!("Thiếu ảnh đã đối chiếu cho tin #{intent}"))?;
        files.push((intent, path));
    }
    if files.is_empty() {
        return Err("Lượt chưa có bài đã xác nhận".into());
    }
    let base = root
        .join(&config.capture.output_directory)
        .join("composites")
        .join(run.to_string());
    std::fs::create_dir_all(&base)?;
    let temp = tempfile::Builder::new().prefix("v-").tempdir_in(&base)?;
    let mut result = Vec::new();
    for (index, chunk) in files.chunks(config.capture.windows_per_batch).enumerate() {
        let extension = if config.capture.format == core::ImageFormat::Png {
            "png"
        } else {
            "jpg"
        };
        let path = temp.path().join(format!("{index}.{extension}"));
        result.push(core::compose(chunk, &path, &config.capture)?);
    }
    let _ = temp.keep();
    db.execute(
        "INSERT INTO run_artifacts(run,kind,path,created) VALUES (?,'composite',?,?)",
        params![
            run,
            result[0].path.parent().unwrap().to_string_lossy(),
            Utc::now().to_rfc3339()
        ],
    )?;
    Ok(result)
}
pub(super) fn composite_path(db: &Connection, run: i64, index: usize) -> Result<Option<PathBuf>> {
    let folder:Option<String>=db.query_row("SELECT path FROM run_artifacts WHERE run=? AND kind='composite' ORDER BY id DESC LIMIT 1",
        [run],|r|r.get(0)).optional()?;
    Ok(folder.and_then(|folder| {
        ["png", "jpg"]
            .into_iter()
            .map(|ext| Path::new(&folder).join(format!("{index}.{ext}")))
            .find(|path| path.is_file())
    }))
}

fn perform(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: i64,
    step: Step,
) -> Result<(&'static str, String)> {
    let done = |detail: &str| Ok(("complete", detail.into()));
    let skip = |detail: &str| Ok(("skipped", detail.into()));
    match step {
        Step::Prepare => done("Đã chốt hàng đợi và cấu hình lượt"),
        Step::Publish => {
            let result = core::execution::publish_only(root, db, config, worker, run)?;
            if result == "completed" {
                done("Telegram đã xác nhận các bài trong lượt")
            } else if db.query_row(
                "SELECT EXISTS(SELECT 1 FROM publish_intents WHERE run=? AND state='uncertain')",
                [run],
                |r| r.get::<_, bool>(0),
            )? {
                Ok((
                    "uncertain",
                    "Cần đối soát tin Telegram trước khi gửi tiếp".into(),
                ))
            } else {
                Ok(("failed", format!("Đăng bài: {result}")))
            }
        }
        Step::Windows => {
            if !config.capture.enabled
                || !config.capture.auto_open
                || config.capture.mode == CaptureMode::Receipt
            {
                return skip("Không cần mở Telegram Desktop");
            }
            if desktop::capability() == "manual" {
                return skip("Hệ thống hiện chỉ hỗ trợ gắn ảnh thủ công");
            }
            let (plan, _) = database::plan(db, run)?;
            let published = intents(db, run)?;
            let accounts: Vec<_> = plan
                .entries
                .iter()
                .filter(|entry| published.iter().any(|(_, peer, _)| *peer == entry.peer))
                .map(|entry| entry.account)
                .collect();
            if accounts.is_empty() {
                return skip("Chưa có bài đã xác nhận");
            }
            let mut failed = 0;
            desktop::batch_for_run(
                root,
                db,
                config,
                &accounts,
                Some(run),
                || false,
                |_, _, item| {
                    if item.state == "failed" {
                        failed += 1;
                    }
                },
            )?;
            if failed > 0 {
                Err(format!("{failed} profile không mở được; có thể gắn ảnh đã đối chiếu").into())
            } else {
                done("Đã mở hoặc tái sử dụng profile thuộc lượt")
            }
        }
        Step::Capture => {
            if !config.capture.enabled {
                return skip("Đã tắt ảnh");
            }
            let intents = intents(db, run)?;
            if intents.is_empty() {
                return Err("Lượt chưa có bài đã xác nhận".into());
            }
            let mut missing = 0;
            for (intent, _, _) in intents {
                let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM captures WHERE intent=? AND (status IN ('verified_manual','verified_desktop') OR (?2 AND status='receipt')))",
                    params![intent,config.capture.mode==CaptureMode::Receipt],|r|r.get(0))?;
                if !exists && config.capture.mode == CaptureMode::Receipt {
                    core::capture(root, db, config, intent)?;
                } else if !exists {
                    missing += 1;
                }
            }
            if missing > 0 {
                Err(
                    format!("Còn {missing} tin cần đối chiếu nội dung trong Desktop và gắn ảnh")
                        .into(),
                )
            } else {
                if status(db, run)?
                    .iter()
                    .any(|item| item.step == Step::Windows && item.state == "failed")
                {
                    record(
                        db,
                        run,
                        Step::Windows,
                        "skipped",
                        "Đã dùng ảnh đối chiếu thủ công",
                    )?;
                }
                done("Đã có ảnh hoặc biên nhận theo chế độ của lượt")
            }
        }
        Step::Compose => {
            if !config.capture.enabled || !config.capture.save_combined {
                return skip("Đã tắt ảnh ghép");
            }
            if config.capture.mode == CaptureMode::Receipt {
                return skip("Chế độ biên nhận riêng lẻ");
            }
            let result = compose_run(root, db, config, run)?;
            Ok((
                "complete",
                format!("{} ảnh ghép đã lưu kèm manifest", result.len()),
            ))
        }
        Step::Report => {
            let states = status(db, run)?;
            if !states
                .iter()
                .any(|s| s.step == Step::Publish && s.state == "complete")
            {
                return Err("Cần hoàn tất hoặc đối soát bước đăng bài trước khi báo cáo".into());
            }
            if config.capture.enabled
                && !states
                    .iter()
                    .any(|s| s.step == Step::Capture && s.state == "complete")
            {
                return Err("Còn ảnh chưa đối chiếu, chưa thể gửi báo cáo ảnh".into());
            }
            if !config.report.enabled || config.report.timing == ReportTiming::Daily {
                return skip("Tắt báo cáo trực tiếp hoặc chờ lịch hằng ngày");
            }
            let text: String =
                db.query_row("SELECT options FROM run_options WHERE run=?", [run], |r| {
                    r.get(0)
                })?;
            if serde_json::from_str::<Options>(&text)?.report_route != Some(report::recipients(db)?)
            {
                return Err("Nhóm hoặc danh tính nhận báo cáo đã đổi".into());
            }
            let pending: Vec<i64> = {
                let mut stmt=db.prepare("SELECT id FROM reports WHERE run=? AND status IN ('failed','uncertain','sending') ORDER BY id")?;
                stmt.query_map([run], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?
            };
            for id in pending {
                report::retry(root, db, config, worker, id)?;
            }
            if config.report.timing == ReportTiming::AfterCapture {
                for (index, (intent, _, _)) in intents(db, run)?.into_iter().enumerate() {
                    report::after_capture(root, db, config, worker, run, intent, index)?;
                }
            }
            report::after_run(root, db, config, worker, run)?;
            done("Đã xử lý báo cáo theo nhóm nhận đã duyệt")
        }
        Step::Finalize => {
            if config.capture.enabled && config.capture.close_auto_opened_after_run {
                let statuses = desktop::close_run(root, db, config, run)?;
                if statuses.iter().any(|item| item.state == "failed") {
                    return Err("Một số cửa sổ do lượt mở cần đóng thủ công".into());
                }
            }
            done("Đã lưu tổng kết lượt")
        }
    }
}

pub fn advance(
    root: &Path,
    db: &mut Connection,
    config: &Config,
    worker: &mut dyn Telegram,
    run: i64,
    only: Option<Step>,
) -> Result<Vec<State>> {
    let (_, initial) = database::plan(db, run)?;
    if initial == "stopped" && (only.is_none() || only == Some(Step::Publish)) {
        return Err("Lượt này đã được dừng. Có thể chọn riêng bước ảnh cho bài đã gửi.".into());
    }
    if (only.is_none() || only==Some(Step::Publish)) &&
        db.query_row("SELECT EXISTS(SELECT 1 FROM publish_intents WHERE run=? AND state IN ('sending','uncertain'))",
            [run],|r|r.get::<_,bool>(0))?
    {return Err("Cần đối soát tin đang chưa rõ kết quả trước khi tiếp tục đăng".into());}
    let config = snapshot(db, config, run)?;
    if let Some(step) = only
        && matches!(
            step,
            Step::Capture | Step::Compose | Step::Report | Step::Finalize
        )
        && intents(db, run)?.is_empty()
    {
        return Err("Cần bài đã xác nhận trước bước này".into());
    }

    for step in Step::ALL
        .into_iter()
        .filter(|step| only.is_none_or(|only| only == *step))
    {
        let previous = status(db, run)?
            .into_iter()
            .find(|state| state.step == step)
            .unwrap();
        if matches!(previous.state.as_str(), "complete" | "skipped")
            && !(only.is_some() && matches!(step, Step::Windows | Step::Capture | Step::Compose))
        {
            continue;
        }
        if step == Step::Finalize
            && status(db, run)?
                .iter()
                .take(6)
                .any(|s| !matches!(s.state.as_str(), "complete" | "skipped"))
        {
            record(db, run, step, "pending", "Còn bước chưa hoàn tất")?;
            break;
        }
        record(db, run, step, "running", "Đang xử lý")?;
        let result = perform(root, db, &config, worker, run, step);
        let (state, detail) = match result {
            Ok(result) => result,
            Err(error) => {
                let uncertain= step==Step::Report && db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM reports WHERE run=? AND status IN ('sending','uncertain'))",[run],|r|r.get::<_,bool>(0))?;
                (
                    if uncertain { "uncertain" } else { "failed" },
                    error.to_string(),
                )
            }
        };
        record(db, run, step, state, &detail)?;
        if step == Step::Windows && state == "failed" && only.is_none() {
            continue;
        }
        if state == "failed" || state == "uncertain" {
            db.execute(
                "UPDATE runs SET state='partial' WHERE id=? AND state!='stopped'",
                [run],
            )?;
            break;
        }
        if step == Step::Finalize {
            db.execute("UPDATE runs SET state='completed' WHERE id=?", [run])?;
        }
    }
    status(db, run)
}
