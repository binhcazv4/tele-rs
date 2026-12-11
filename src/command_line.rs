use bg_pr3a::{
    Result,
    core::{self, Config, report, scheduler},
    database as db,
    ipc::{Telegram, Worker},
    platform, ui,
};
use chrono::Utc;
use clap::{Parser, Subcommand};
use rusqlite::Connection;
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    version,
    about = "BG_PR3A · Xuất bản và báo cáo cho các nhóm được phép"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Action>,
}
#[derive(Subcommand)]
enum Action {
    Status,
    Preview,
    Start {
        #[arg(long)]
        approved_run: Option<i64>,
    },
    Approve {
        plan: PathBuf,
        #[arg(long)]
        confirm: bool,
    },
    Reconcile {
        intent: i64,
        message: i64,
    },
    Pause,
    Resume,
    Stop,
    Capture {
        intent: Option<i64>,
        #[command(subcommand)]
        action: Option<CaptureAction>,
        #[arg(long)]
        attach: Option<PathBuf>,
        #[arg(long)]
        confirm: bool,
    },
    Config {
        #[arg(long)]
        open: bool,
        #[arg(long)]
        defaults: bool,
        #[arg(long)]
        confirm: bool,
    },
    History {
        #[arg(long)]
        day: Option<chrono::NaiveDate>,
        #[arg(long)]
        csv: Option<PathBuf>,
    },
    Logs {
        #[arg(long)]
        day: Option<chrono::NaiveDate>,
        #[arg(long, default_value = "")]
        filter: String,
    },
    Backup {
        destination: PathBuf,
    },
    Restore {
        source: PathBuf,
        destination: PathBuf,
    },
    Doctor {
        #[arg(long)]
        session: Option<PathBuf>,
    },
    ArrangeWindows {
        #[arg(long)]
        account: Vec<i64>,
    },
    CloseWindows {
        #[arg(long)]
        confirm: bool,
    },
    #[command(subcommand)]
    Run(RunAction),
    OpenWindows {
        #[arg(long)]
        account: Option<i64>,
    },
    #[command(subcommand)]
    Test(TestAction),
    Daemon {
        #[arg(long)]
        once: bool,
    },
    #[command(subcommand)]
    Report(ReportAction),
}
#[derive(Subcommand)]
enum CaptureAction {
    Compose { run: i64 },
}
#[derive(Subcommand)]
enum RunAction {
    Prepare,
    Status {
        run: i64,
    },
    Step {
        run: i64,
        step: core::workflow::Step,
    },
    Continue {
        run: i64,
    },
}
#[derive(Subcommand)]
enum ReportAction {
    History,
    Preview,
    Retry {
        id: i64,
    },
    Test {
        #[arg(long)]
        confirm: bool,
    },
}
#[derive(Subcommand)]
enum TestAction {
    Capture {
        #[arg(long)]
        account: i64,
        #[arg(long)]
        link: String,
        #[arg(long)]
        confirm_visible: bool,
    },
    Report {
        #[arg(long = "image")]
        images: Vec<PathBuf>,
        #[arg(long, default_value = "")]
        text: String,
        #[arg(long)]
        confirm: bool,
    },
    CaptureReport {
        #[arg(long)]
        account: i64,
        #[arg(long)]
        link: String,
        #[arg(long)]
        confirm_visible: bool,
        #[arg(long)]
        confirm: bool,
    },
}

fn output(value: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}
fn daemon(root: &Path, once: bool) -> Result<()> {
    let mut db = db::connect(root)?;
    loop {
        let tick = (|| -> Result<()> {
            let cfg = Config::load(root)?;
            if !cfg.worker.background_enabled {
                return Err("Bật worker.background_enabled để chạy daemon".into());
            }
            let now = Utc::now();
            if scheduler::has_due(&db, &cfg, now)? || report::due(&db, &cfg, now)? {
                let guard = core::lock(root)?;
                db::recover(&mut db)?;
                let mut worker = Worker::start(root, &cfg)?;
                scheduler::tick(root, &mut db, &cfg, &mut worker, now)?;
                report::tick(root, &mut db, &cfg, &mut worker, now)?;
                drop(worker);
                drop(guard);
            }
            Ok(())
        })();
        if once {
            return tick;
        }
        if let Err(err) = tick {
            eprintln!("{err}");
        }
        std::thread::sleep(std::time::Duration::from_secs(15));
    }
}

fn history(
    db: &Connection,
    cfg: &Config,
    day: Option<chrono::NaiveDate>,
    path: Option<PathBuf>,
) -> Result<()> {
    let mut stmt=db.prepare("SELECT i.id,i.run,i.peer,i.version,i.state,r.message,r.sent,r.link,COALESCE(c.status,'waiting') FROM publish_intents i
        LEFT JOIN publish_results r ON i.id=r.intent LEFT JOIN captures c ON c.intent=i.id ORDER BY i.id DESC")?;
    let mut rows = stmt.query([])?;
    let mut items = vec![];
    let mut csv = path.map(csv::Writer::from_path).transpose()?;
    if let Some(writer) = &mut csv {
        writer.write_record([
            "intent", "run", "peer", "version", "state", "message", "sent", "link", "capture",
        ])?;
    }
    while let Some(row) = rows.next()? {
        let sent: Option<String> = row.get(6)?;
        let local = sent
            .as_deref()
            .map(str::parse::<chrono::DateTime<Utc>>)
            .transpose()?
            .map(|x| cfg.local(x));
        if day.is_some_and(|day| local.is_none_or(|t| t.date_naive() != day)) {
            continue;
        }
        let id: i64 = row.get(0)?;
        let run: i64 = row.get(1)?;
        let peer: i64 = row.get(2)?;
        let version: i64 = row.get(3)?;
        let state: String = row.get(4)?;
        let message: Option<i64> = row.get(5)?;
        let sent = local.map(|x| x.to_rfc3339());
        let link: Option<String> = row.get(7)?;
        let capture: String = row.get(8)?;
        if let Some(writer) = &mut csv {
            writer.serialize((
                id, run, peer, version, &state, message, &sent, &link, &capture,
            ))?;
        } else {
            items.push(json!({"intent":id,"run":run,"peer":peer,"version":version,"state":state,"message":message,"sent":sent,"link":link,"capture":capture}));
        }
    }
    if let Some(mut writer) = csv {
        writer.flush()?;
    } else {
        output(&items)?;
    }
    Ok(())
}
fn run_cli() -> Result<()> {
    let cli = Cli::parse();
    if let Some(Action::Restore {
        source,
        destination,
    }) = &cli.command
    {
        return output(&json!({"data_dir":core::backup::restore(source,destination)?}));
    }
    let root = if let Some(root) = cli.data_dir {
        root
    } else {
        platform::data_root()?
    };
    if cli.command.is_none() {
        return ui::launch(root);
    }
    let mut db = db::connect(&root)?;
    let action = cli.command.unwrap();
    if let Action::Config {
        defaults: true,
        confirm,
        open: _,
    } = action
    {
        if !confirm {
            return Err("Dùng --confirm nếu muốn thay config bằng mặc định".into());
        }
        Config::default().save(&root)?;
        return Ok(());
    }
    let cfg = Config::load(&root)?;
    match action {
        Action::Backup { destination } => {
            output(&json!({"backup":core::backup::backup(&root,&destination)?}))?
        }
        Action::Restore { .. } => unreachable!(),
        Action::Status => {
            let mut stmt =
                db.prepare("SELECT id,state,control FROM runs ORDER BY id DESC LIMIT 20")?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            output(
                &json!({"cycle":db::current_cycle(&db)?,"accounts":db::accounts(&db)?.len(),"groups":db::groups(&db)?.len(),"runs":rows,
                "flood_wait":core::blocked(&db)?,"report_enabled":cfg.report.enabled,"report_target":report::target(&db)?.is_some()}),
            )?;
        }
        Action::Preview => output(&core::preview(&db, &cfg, Utc::now())?)?,
        Action::Approve { plan, confirm } => {
            if !confirm {
                return Err("Đọc bản xem trước và dùng --confirm để phê duyệt".into());
            }
            let plan: core::Plan = serde_json::from_slice(&std::fs::read(plan)?)?;
            let tx = db.transaction()?;
            let regenerated = core::preview(&tx, &cfg, plan.created)?;
            if serde_json::to_value(&regenerated)? != serde_json::to_value(&plan)? {
                return Err("Bản xem trước đã thay đổi. Tạo và kiểm tra lại.".into());
            }
            let run = db::save_plan(&tx, &plan)?;
            tx.commit()?;
            output(&json!({"approved_run":run}))?;
        }
        Action::Start { approved_run } => {
            let _guard = core::lock(&root)?;
            db::recover(&mut db)?;
            let mut worker = Worker::start(&root, &cfg)?;
            let approved_run = match approved_run {
                Some(id) => id,
                None => core::workflow::prepare(&mut db, &cfg)?,
            };
            core::run(&root, &mut db, &cfg, &mut worker, approved_run)?;
            let (_, state) = db::plan(&db, approved_run)?;
            output(&json!({"run":approved_run,"state":state}))?;
            if state != "completed" {
                return Err("Lượt chưa hoàn thành toàn bộ. Xem history/logs.".into());
            }
        }
        Action::Reconcile { intent, message } => {
            let _guard = core::lock(&root)?;
            db::recover(&mut db)?;
            let mut worker = Worker::start(&root, &cfg)?;
            core::reconcile_publication(&root, &mut db, &cfg, &mut worker, intent, message)?;
            output(&json!({"intent":intent,"message":message,"state":"confirmed"}))?;
        }
        Action::Pause => output(&json!({"affected":db::control(&db,"pause")?}))?,
        Action::Resume => output(&json!({"affected":db::control(&db,"go")?}))?,
        Action::Stop => output(&json!({"affected":db::control(&db,"stop")?}))?,
        Action::Capture {
            action: Some(CaptureAction::Compose { run }),
            ..
        } => {
            let _lock = core::lock(&root)?;
            output(&core::workflow::compose_run(&root, &db, &cfg, run)?)?;
        }
        Action::Capture {
            action: None,
            intent,
            attach,
            confirm,
        } => {
            let intent = intent.ok_or("Cần ID bài")?;
            let path = if let Some(path) = attach {
                if !confirm {
                    return Err("Cần đối chiếu ảnh với nhóm và tin nhắn, rồi dùng --confirm".into());
                }
                core::attach(&root, &db, &cfg, intent, &path)?
            } else {
                core::capture(&root, &db, &cfg, intent)?
            };
            output(&json!({"path":path}))?;
        }
        Action::Config { open, .. } => {
            if open {
                platform::open(&Config::path(&root))?;
            } else {
                print!("{}", cfg.redacted_toml()?);
            }
        }
        Action::History { day, csv } => history(&db, &cfg, day, csv)?,
        Action::Logs { day, filter } => {
            for line in core::read_logs(
                &root,
                day.unwrap_or_else(|| cfg.local(Utc::now()).date_naive()),
                &filter,
                2000,
            )? {
                println!("{line}");
            }
        }
        Action::Run(action) => {
            let _lock = core::lock(&root)?;
            db::recover(&mut db)?;
            use core::workflow;
            match action {
                RunAction::Prepare => output(&json!({"run":workflow::prepare(&mut db,&cfg)?}))?,
                RunAction::Status { run } => output(&workflow::status(&db, run)?)?,
                RunAction::Step { run, step } => {
                    let mut worker = Worker::start(&root, &cfg)?;
                    output(&workflow::advance(
                        &root,
                        &mut db,
                        &cfg,
                        &mut worker,
                        run,
                        Some(step),
                    )?)?;
                }
                RunAction::Continue { run } => {
                    let mut worker = Worker::start(&root, &cfg)?;
                    output(&workflow::advance(
                        &root,
                        &mut db,
                        &cfg,
                        &mut worker,
                        run,
                        None,
                    )?)?;
                }
            }
        }
        Action::ArrangeWindows { account } => output(&platform::desktop::manage(
            &root,
            &db,
            &cfg,
            &account,
            platform::desktop::Operation::Arrange,
        )?)?,
        Action::CloseWindows { confirm } => {
            if !confirm {
                return Err("Cần --confirm để đóng các cửa sổ đã nhận diện".into());
            }
            output(&platform::desktop::manage(
                &root,
                &db,
                &cfg,
                &[],
                platform::desktop::Operation::Close,
            )?)?;
        }
        Action::OpenWindows { account } => {
            let mut statuses = Vec::new();
            let mut launch_config = cfg.clone();
            if account.is_some() {
                launch_config.window_management.auto_arrange = false;
            }
            let result = platform::desktop::batch(
                &root,
                &db,
                &launch_config,
                account.as_slice(),
                || false,
                |_, _, status| {
                    if status.account != 0 {
                        statuses.push(status);
                    }
                },
            );
            output(&statuses)?;
            result?;
        }
        Action::Test(action) => {
            use core::independent;
            match action {
                TestAction::Capture {
                    account,
                    link,
                    confirm_visible,
                } => {
                    if confirm_visible {
                        output(&independent::capture(&root, &db, &cfg, account, &link)?)?;
                    } else {
                        independent::navigate(&root, &db, &cfg, account, &link)?;
                        output(&json!({"run_type":"test","status":"confirm_visible"}))?;
                    }
                }
                TestAction::Report {
                    images,
                    text,
                    confirm,
                } => test_delivery(&root, &db, &cfg, &images, &text, confirm)?,
                TestAction::CaptureReport {
                    account,
                    link,
                    confirm_visible,
                    confirm,
                } => {
                    if !confirm_visible || !confirm {
                        return Err("Mở bài bằng test capture, đối chiếu cửa sổ rồi dùng --confirm-visible và --confirm".into());
                    }
                    let capture = independent::capture(&root, &db, &cfg, account, &link)?;
                    output(&capture)?;
                    test_delivery(&root, &db, &cfg, &[capture.path], "", true)?;
                }
            }
        }
        Action::Doctor { session } => {
            let worker = Worker::start(&root, &cfg).and_then(|mut w| {
                let mut result = w.call(json!({"op":"ping"}))?;
                if let Some(path) = session {
                    let canonical = path
                        .canonicalize()
                        .map_err(|_| "Không tìm thấy tệp session để kiểm tra")?;
                    let source = canonical.to_str().ok_or("Đường dẫn session cần Unicode")?;
                    result["session_probe"] =
                        w.call(json!({"op":"session_probe","source":source}))?;
                }
                Ok(result)
            });
            #[cfg(target_os = "linux")]
            let capture_diagnostics = platform::desktop::capture_diagnostics();
            #[cfg(windows)]
            let capture_diagnostics = serde_json::Value::Null;
            output(
                &json!({"capture_diagnostics": capture_diagnostics,"app":"BG_PR3A","version":env!("CARGO_PKG_VERSION"),"commit":env!("BG_PR3A_BUILD_COMMIT"),"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"display":platform::display_server(),"database":"ok",
                "desktop":platform::desktop_executable(Path::new(&cfg.telegram.profiles_directory),&cfg.telegram.executable),
                "api_configured":cfg.telegram.api_configured(),"capture_backend":platform::desktop::capability(),
                "worker":worker.as_ref().map_err(ToString::to_string)}),
            )?;
            worker?;
        }
        Action::Daemon { once } => daemon(&root, once)?,
        Action::Report(ReportAction::History) => output(&report::history(&db)?)?,
        Action::Report(ReportAction::Preview) => println!(
            "{}",
            report::summary(
                &db,
                &cfg,
                None,
                Some(cfg.local(Utc::now()).date_naive()),
                Utc::now()
            )?
        ),
        Action::Report(action) => {
            let _guard = core::lock(&root)?;
            let mut worker = Worker::start(&root, &cfg)?;
            match action {
                ReportAction::Test { confirm: true } => {
                    let result = report::test_isolated(&root, &db, &cfg, &mut worker, &[], "")?;
                    output(&result)?;
                    if result.status != "sent" {
                        return Err("Báo cáo thử chưa được Telegram xác nhận".into());
                    }
                    return Ok(());
                }
                ReportAction::Test { confirm: false } => {
                    return Err("Cần duyệt --confirm để gửi một tin thử".into());
                }
                ReportAction::Retry { id } => report::retry(&root, &db, &cfg, &mut worker, id)?,
                _ => unreachable!(),
            }
            output(&json!({"status":"ok"}))?;
        }
    }
    Ok(())
}
fn test_delivery(
    root: &Path,
    db: &Connection,
    cfg: &Config,
    images: &[PathBuf],
    text: &str,
    confirm: bool,
) -> Result<()> {
    if !confirm {
        return Err("Dùng --confirm để gửi báo cáo [TEST] đến nhóm đã duyệt".into());
    }
    let _guard = core::lock(root)?;
    let mut worker = Worker::start(root, cfg)?;
    let delivery = report::test_isolated(root, db, cfg, &mut worker, images, text)?;
    output(&delivery)?;
    if delivery.status != "sent" {
        return Err("Báo cáo thử chưa được Telegram xác nhận".into());
    }
    Ok(())
}

pub fn main() {
    if let Err(err) = run_cli() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}
