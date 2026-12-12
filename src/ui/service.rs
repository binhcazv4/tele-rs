use crate::{
    Result,
    core::{self, Config, report, scheduler},
    database,
    ipc::{Telegram, Worker},
    platform::desktop,
};
use chrono::Utc;
use eframe::egui;
use serde_json::{Value, json};
use std::{
    fs::File,
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::Duration,
};

pub enum Task {
    Verify(PathBuf),
    Diagnose,
    Updates,
    Backup(PathBuf),
    ImportGroups(String),
    ImportGroupsFile(PathBuf),
    JoinGroups,
    CheckGroups(Vec<i64>),
    Start(Option<String>),
    Reconcile(i64, i64),
    Preview(Option<String>),
    Scan(PathBuf),
    ConfigChanged,
    HistoryExport(PathBuf, Vec<report::Published>),
    Qr,
    Password(String),
    Logout,
    Target(String),
    Test,
    TestReport(Vec<PathBuf>, String),
    Desktop(
        Vec<i64>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        bool,
    ),
    CaptureTest(i64, String, bool),
    PublicationCapture(i64, bool),
    MonitorList,
    ManageDesktop(Vec<i64>, desktop::Operation),
    Workflow(Option<i64>, Option<core::workflow::Step>, Option<String>),
    Retry(i64),
    SelectedReport(report::SelectedReport),
}
pub enum Reply {
    Message(String),
    Qr(Value),
    Diagnostics(Value),
    Preview(core::daily::Review),
    Profiles(Vec<core::Profile>),
    Started,
    DesktopProgress(usize, usize, desktop::Status),
    DesktopDone(Option<String>),
    Monitors(Vec<desktop::Monitor>),
    CaptureTest(core::independent::Captured),
    MembershipDone(Option<String>),
    CheckedGroups(String),
    GroupImportSummary(String),
}

pub fn start(root: PathBuf, context: egui::Context) -> (Sender<Task>, Receiver<Reply>) {
    let (send, recv) = mpsc::channel();
    let (reply, inbox) = mpsc::channel();
    std::thread::spawn(move || {
        let mut worker: Option<Worker> = None;
        let mut qr_lock: Option<File> = None;
        let mut ticks = 0;
        loop {
            let configuration = Config::load(&root);
            let interval = if qr_lock.is_some() {
                Some(Duration::from_millis(850))
            } else if configuration
                .as_ref()
                .is_ok_and(|c| c.schedule.enabled || c.report.enabled)
            {
                Some(Duration::from_secs(15))
            } else {
                None
            };
            let task = if let Some(interval) = interval {
                match recv.recv_timeout(interval) {
                    Ok(task) => Some(task),
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => None,
                }
            } else {
                match recv.recv() {
                    Ok(task) => Some(task),
                    Err(_) => break,
                }
            };
            if matches!(task, Some(Task::ConfigChanged)) {
                continue;
            }
            let desktop_task = matches!(task, Some(Task::Desktop(..) | Task::ManageDesktop(..)));
            let checking = matches!(task, Some(Task::CheckGroups(_)));
            let membership_task = matches!(task, Some(Task::JoinGroups));
            let result = (|| -> Result<Option<Reply>> {
                if let Some(Task::Backup(folder)) = &task {
                    let path =
                        folder.join(format!("BG_PR3A-{}", Utc::now().format("%Y%m%d-%H%M%S")));
                    core::backup::backup(&root, &path)?;
                    return Ok(Some(Reply::Message(format!(
                        "Đã sao lưu vào {}",
                        path.display()
                    ))));
                }
                let mut config = Config::load(&root)?;
                if let Some(Task::HistoryExport(path, rows)) = &task {
                    report::export_publications(path, &config, rows)?;
                    return Ok(Some(Reply::Message("Đã xuất lịch sử CSV".into())));
                }
                if task.is_none()
                    && qr_lock.is_none()
                    && !config.schedule.enabled
                    && !config.report.enabled
                {
                    return Ok(None);
                }
                let mut db = database::connect(&root)?;
                match &task {
                    Some(Task::Desktop(selected, cancel, arrange_only)) => {
                        let work = if *arrange_only {
                            desktop::retry_arrange
                        } else {
                            desktop::batch
                        };
                        let result = work(
                            &root,
                            &db,
                            &config,
                            selected,
                            || cancel.load(std::sync::atomic::Ordering::Relaxed),
                            |done, total, item| {
                                let _ = reply.send(Reply::DesktopProgress(done, total, item));
                                context.request_repaint();
                            },
                        );
                        return result.map(|_| None);
                    }
                    Some(Task::MonitorList) => {
                        return Ok(Some(Reply::Monitors(desktop::monitors()?)));
                    }
                    Some(Task::PublicationCapture(intent, confirmed)) => {
                        let _lock = core::lock(&root)?;
                        let path = core::independent::publication(
                            &root, &db, &config, *intent, *confirmed,
                        )?;
                        return Ok(Some(Reply::Message(path.map_or(
                            "Đã yêu cầu mở bài. Đối chiếu đúng tin và tài khoản trước khi chụp.".into(),
                            |path| format!("Đã lưu ảnh đã đối chiếu · {}",path.display())
                        ))));
                    }
                    Some(Task::ManageDesktop(selected, operation)) => {
                        let items = desktop::manage(&root, &db, &config, selected, *operation)?;
                        let count = items.len();
                        for (index, item) in items.into_iter().enumerate() {
                            let _ = reply.send(Reply::DesktopProgress(index + 1, count, item));
                        }
                        return Ok(None);
                    }
                    Some(Task::CaptureTest(account, link, true)) => {
                        return Ok(Some(Reply::CaptureTest(core::independent::capture(
                            &root, &db, &config, *account, link,
                        )?)));
                    }
                    Some(Task::CaptureTest(account, link, false)) => {
                        core::independent::navigate(&root, &db, &config, *account, link)?;
                        return Ok(Some(Reply::Message("Đã yêu cầu mở bài. Kiểm tra đúng tài khoản và tin nhắn trong Telegram.".into())));
                    }
                    Some(Task::Preview(message)) => {
                        config.posts.message = message.clone();
                        return Ok(Some(Reply::Preview(core::daily::review(&mut db, &config)?)));
                    }
                    Some(Task::ImportGroups(_) | Task::ImportGroupsFile(_)) => {
                        let text = match &task {
                            Some(Task::ImportGroups(text)) => text.clone(),
                            Some(Task::ImportGroupsFile(path)) => {
                                if std::fs::metadata(path)?.len() > 2 * 1024 * 1024 {
                                    return Err("Tệp danh sách vượt quá 2 MiB".into());
                                }
                                std::fs::read_to_string(path)?
                            }
                            _ => unreachable!(),
                        };
                        let summary = core::membership::import(&mut db, &text)?;
                        let positions = summary
                            .invalid
                            .iter()
                            .take(12)
                            .map(usize::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Ok(Some(Reply::GroupImportSummary(format!(
                            "{} mục · {} mới · {} trùng trong danh sách · {} đã có · {} chưa xác minh · {} lỗi{}",
                            summary.total,
                            summary.added,
                            summary.duplicate,
                            summary.existing,
                            summary.unresolved,
                            summary.invalid.len(),
                            if positions.is_empty() {
                                String::new()
                            } else {
                                format!(" (mục {positions})")
                            }
                        ))));
                    }
                    Some(Task::Scan(path)) => return Ok(Some(Reply::Profiles(core::scan(path)?))),
                    _ => (),
                }

                let mut ordinary_lock = None;
                if qr_lock.is_none() {
                    if task.is_none()
                        && !scheduler::has_due(&db, &config, Utc::now())?
                        && !report::due(&db, &config, Utc::now())?
                    {
                        return Ok(None);
                    }
                    ordinary_lock = Some(core::lock(&root)?);
                    // The lock covers both session files and persisted in-flight state.
                    if !matches!(
                        task,
                        Some(
                            Task::Test
                                | Task::TestReport(..)
                                | Task::JoinGroups
                                | Task::CheckGroups(_)
                        )
                    ) {
                        database::recover(&mut db)?;
                    }
                    worker = None;
                }
                if qr_lock.is_some()
                    && task
                        .as_ref()
                        .is_some_and(|t| !matches!(t, Task::Qr | Task::Password(_) | Task::Logout))
                {
                    return Err("Hoàn thành hoặc hủy đăng nhập QR trước".into());
                }
                let worker = match worker.as_mut() {
                    Some(worker) => worker,
                    None => {
                        worker = Some(Worker::start(&root, &config)?);
                        worker.as_mut().unwrap()
                    }
                };
                let message = match task {
                    Some(Task::Verify(path)) => format!(
                        "Đã xác thực Telegram ID {}",
                        core::verify(&db, worker, &path)?
                    ),
                    Some(Task::CheckGroups(ids)) => {
                        core::membership::verify_groups(&mut db, worker, &ids)?;
                        "Đã kiểm tra nhóm".into()
                    }
                    Some(Task::JoinGroups) => {
                        core::membership::run(&mut db, worker, || context.request_repaint())?;
                        return Ok(None);
                    }
                    Some(Task::Start(message)) => {
                        config.posts.message = message;
                        let run = core::workflow::prepare(&mut db, &config)?;
                        let _ = reply.send(Reply::Started);
                        context.request_repaint();
                        core::run(&root, &mut db, &config, worker, run)?;
                        let (_, state) = database::plan(&db, run)?;
                        format!("Lượt {run} · {state}")
                    }
                    Some(Task::Workflow(run, step, message)) => {
                        config.posts.message = message;
                        let run = match run {
                            Some(id) => id,
                            None => core::workflow::prepare(&mut db, &config)?,
                        };
                        if step != Some(core::workflow::Step::Prepare) {
                            core::workflow::advance(&root, &mut db, &config, worker, run, step)?;
                        }
                        format!("Đã xử lý các bước của lượt {run}")
                    }
                    Some(Task::Reconcile(intent, message)) => {
                        core::reconcile_publication(
                            &root, &mut db, &config, worker, intent, message,
                        )?;
                        format!("Đã xác nhận bài #{intent} trên Telegram")
                    }
                    Some(Task::Target(link)) => {
                        report::set_target(&db, worker, &link, config.report.as_file)?;
                        "Đã xác minh và lưu nhóm nhận".into()
                    }
                    Some(Task::Test | Task::TestReport(..)) => {
                        let (images, text) = match &task {
                            Some(Task::TestReport(images, text)) => {
                                (images.as_slice(), text.as_str())
                            }
                            _ => (&[][..], ""),
                        };
                        let result =
                            report::test_isolated(&root, &db, &config, worker, images, text)?;
                        format!(
                            "[TEST] {} · ID {:?} · {}",
                            result.status, result.messages, result.time
                        )
                    }
                    Some(Task::Retry(id)) => {
                        report::retry(&root, &db, &config, worker, id)?;
                        "Đã xử lý báo cáo".into()
                    }
                    Some(Task::SelectedReport(report)) => {
                        let count = report::send_selected(&root, &mut db, &config, worker, report)?;
                        format!("Đã xác nhận {count} tin báo cáo")
                    }
                    Some(
                        Task::Backup(_)
                        | Task::Scan(_)
                        | Task::Preview(_)
                        | Task::ImportGroups(..)
                        | Task::ImportGroupsFile(..)
                        | Task::ConfigChanged
                        | Task::HistoryExport(..)
                        | Task::Desktop(..)
                        | Task::ManageDesktop(..)
                        | Task::PublicationCapture(..)
                        | Task::MonitorList
                        | Task::CaptureTest(..),
                    ) => {
                        unreachable!()
                    }
                    Some(Task::Updates) => {
                        let current = env!("CARGO_PKG_VERSION");
                        let result = worker.call(json!({"op":"latest_release"}))?;
                        let latest = result["version"].as_str().unwrap_or_default();
                        let parse = |text: &str| {
                            text.trim_start_matches('v')
                                .split('.')
                                .filter_map(|p| p.parse::<u64>().ok())
                                .collect::<Vec<_>>()
                        };
                        if latest.is_empty() {
                            format!("Chưa có bản phát hành để so sánh · hiện tại {current}")
                        } else if parse(latest) > parse(current) {
                            format!("Có bản cập nhật {latest} · hiện tại {current}")
                        } else {
                            format!("Bản đang dùng {current} · GitHub {latest}")
                        }
                    }
                    Some(Task::Diagnose) => {
                        return Ok(Some(Reply::Diagnostics(worker.call(json!({"op":"ping"}))?)));
                    }
                    Some(Task::Logout) => {
                        report::logout(&db, worker)?;
                        qr_lock = None;
                        return Ok(Some(Reply::Qr(json!({"state":"login_required"}))));
                    }
                    Some(Task::Qr) | Some(Task::Password(_)) | None
                        if qr_lock.is_some() || task.is_some() =>
                    {
                        let req = match task {
                            Some(Task::Password(password)) => {
                                json!({"op":"report_password","password":password})
                            }
                            Some(Task::Qr) => json!({"op":"report_login"}),
                            _ => json!({"op":"report_status"}),
                        };
                        let info = worker.call(req)?;
                        if info["state"] == "ready" {
                            qr_lock = None;
                            report::remember_identity(&db, &info)?;
                        } else if info["state"] == "qr" || info["state"] == "2fa" {
                            if qr_lock.is_none() {
                                qr_lock = ordinary_lock.take();
                            }
                            ticks += 1;
                            if ticks > 900 {
                                qr_lock = None;
                                ticks = 0;
                                return Err("Đã hết thời gian chờ đăng nhập".into());
                            }
                        }
                        return Ok(Some(Reply::Qr(info)));
                    }
                    None => {
                        scheduler::tick(&root, &mut db, &config, worker, Utc::now())?;
                        report::tick(&root, &mut db, &config, worker, Utc::now())?;
                        return Ok(Some(Reply::Message("Đã kiểm tra tác vụ đến hạn".into())));
                    }
                    Some(Task::Qr | Task::Password(_)) => unreachable!(),
                };
                Ok(Some(Reply::Message(message)))
            })();
            if qr_lock.is_none() {
                worker = None;
                ticks = 0;
            }
            if checking {
                let text = result
                    .err()
                    .map_or_else(|| "Đã kiểm tra nhóm".into(), |e| e.to_string());
                if reply.send(Reply::CheckedGroups(text)).is_err() {
                    break;
                }
                context.request_repaint();
                continue;
            }
            if membership_task {
                if reply
                    .send(Reply::MembershipDone(
                        result.err().map(|error| error.to_string()),
                    ))
                    .is_err()
                {
                    break;
                }
                context.request_repaint();
                continue;
            }
            if desktop_task {
                if reply
                    .send(Reply::DesktopDone(
                        result.err().map(|error| error.to_string()),
                    ))
                    .is_err()
                {
                    break;
                }
                context.request_repaint();
                continue;
            }
            match result {
                Ok(None) => continue,
                Ok(Some(message)) => {
                    if reply.send(message).is_err() {
                        break;
                    }
                }
                Err(err) => {
                    if reply.send(Reply::Message(err.to_string())).is_err() {
                        break;
                    }
                }
            }
            context.request_repaint();
        }
    });
    (send, inbox)
}
