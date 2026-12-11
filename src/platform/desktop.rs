mod control;
#[cfg(target_os = "linux")]
mod output_capture;
#[cfg(target_os = "linux")]
mod scrolling;
#[cfg(target_os = "linux")]
mod wayland_capture;
use crate::{Result, core::Config, database, platform};
pub use control::{Monitor, Operation, monitors};
use rusqlite::Connection;
use serde::Serialize;
use std::io::Read;
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub directory: PathBuf,
    executable: PathBuf,
}

pub fn profiles(
    db: &Connection,
    config: &Config,
    selected: Option<i64>,
) -> Result<Vec<(i64, String, Result<Profile>)>> {
    profiles_for(db, config, selected.as_slice(), false)
}

fn profiles_for(
    db: &Connection,
    config: &Config,
    selected: &[i64],
    include_disabled: bool,
) -> Result<Vec<(i64, String, Result<Profile>)>> {
    type Row = (i64, String, Result<Profile>);
    let rows: Vec<Row> = database::accounts(db)?
        .into_iter()
        .filter(|account| selected.is_empty() || selected.contains(&account.id))
        .filter(|account| include_disabled || account.enabled || !selected.is_empty())
        .map(|account| {
            let candidate = || -> Result<Profile> {
                if !include_disabled && !account.enabled {
                    return Err("Tài khoản đã tắt".into());
                }
                let parent = Path::new(&config.telegram.profiles_directory);
                if parent.as_os_str().is_empty() {
                    return Err("Chưa chọn thư mục cha của profile".into());
                }
                let parent = parent
                    .canonicalize()
                    .map_err(|_| "Thư mục cha của profile không khả dụng")?;
                let directory = Path::new(&account.source)
                    .parent()
                    .ok_or("Thiếu thư mục profile")?
                    .canonicalize()
                    .map_err(|_| "Thư mục profile không khả dụng")?;
                if directory.parent() != Some(parent.as_path()) {
                    return Err("Profile nằm ngoài thư mục cha đã chọn".into());
                }
                if !fs::symlink_metadata(directory.join("tdata"))
                    .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
                {
                    return Err("Thiếu thư mục tdata hợp lệ".into());
                }
                if db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM report_identity WHERE account=?)",
                    [account.id],
                    |row| row.get::<_, bool>(0),
                )? {
                    return Err("Tài khoản báo cáo dùng riêng".into());
                }
                let executable =
                    platform::desktop_executable(&directory, &config.telegram.executable)
                        .ok_or("Không tìm thấy Telegram Desktop")?
                        .canonicalize()
                        .map_err(|_| "Không mở được executable Telegram Desktop")?;
                Ok(Profile {
                    id: account.id,
                    name: account.title.clone(),
                    directory,
                    executable,
                })
            };
            let profile = candidate();
            (account.id, account.title, profile)
        })
        .collect();
    Ok(rows)
}

#[derive(Debug)]
struct Process {
    pid: u32,
    birth: String,
    executable: PathBuf,
    arguments: Vec<OsString>,
    cwd: Option<PathBuf>,
}

#[derive(Clone, Serialize)]
pub struct Status {
    pub account: i64,
    pub name: String,
    pub state: String,
    pub detail: String,
}

fn work_directory(process: &Process) -> Option<PathBuf> {
    if let Some(index) = process.arguments.iter().position(|arg| arg == "-workdir") {
        let path = process.arguments.get(index + 1).map(Path::new)?;
        return if path.is_absolute() {
            path.canonicalize().ok()
        } else {
            process.cwd.as_ref()?.join(path).canonicalize().ok()
        };
    }
    let cwd = process.cwd.as_ref()?.canonicalize().ok()?;
    fs::symlink_metadata(cwd.join("tdata"))
        .ok()
        .filter(|entry| entry.is_dir())
        .map(|_| cwd)
}

fn matching(process: &Process, profile: &Profile) -> bool {
    process.executable.canonicalize().ok().as_ref() == Some(&profile.executable)
        && work_directory(process).as_ref() == Some(&profile.directory)
}

fn verified_pids(processes: &[Process], profile: &Profile) -> Result<Vec<u32>> {
    let mut pids = Vec::new();
    for process in processes {
        if process.executable.canonicalize().ok().as_ref() != Some(&profile.executable) {
            continue;
        }
        let directory = work_directory(process)
            .ok_or("Có tiến trình Telegram cùng executable nhưng chưa xác định được workdir")?;
        if directory == profile.directory {
            pids.push(process.pid);
        }
    }
    if pids.len() > 1 {
        return Err("Có nhiều instance Telegram khớp profile".into());
    }
    Ok(pids)
}

#[cfg(target_os = "linux")]
fn linux_birth(pid: u32) -> Option<String> {
    let raw = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    raw.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)
        .map(str::to_owned)
}

#[cfg(target_os = "linux")]
fn processes(profile: &Profile) -> Result<Vec<Process>> {
    use std::os::unix::ffi::OsStringExt;
    Ok(fs::read_dir("/proc")?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let executable = fs::read_link(entry.path().join("exe")).ok()?;
            if executable.canonicalize().ok().as_ref() != Some(&profile.executable) {
                return None;
            }
            let command = fs::read(entry.path().join("cmdline")).unwrap_or_default();
            let arguments = command
                .split(|byte| *byte == 0)
                .filter(|a| !a.is_empty())
                .map(|bytes| OsString::from_vec(bytes.to_vec()))
                .collect();
            Some(Process {
                pid,
                birth: linux_birth(pid)?,
                executable,
                arguments,
                cwd: fs::read_link(entry.path().join("cwd")).ok(),
            })
        })
        .collect())
}

#[cfg(windows)]
fn processes(profile: &Profile) -> Result<Vec<Process>> {
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Item {
        process_id: u32,
        executable_path: Option<PathBuf>,
        command_line: Option<String>,
        birth: Option<String>,
    }
    let mut command = powershell(
        r#"
        $ErrorActionPreference='Stop'
        [Console]::OutputEncoding=[System.Text.Encoding]::UTF8
        $name = $env:BG_PR3A_DESKTOP_NAME
        if ($name -notmatch '^[a-zA-Z0-9_. -]+$') { throw 'Unsupported executable name' }
        $items=@(Get-CimInstance Win32_Process -Filter "Name='$name'" |
            Select-Object ProcessId,ExecutablePath,CommandLine,@{Name='Birth';Expression={if ($_.CreationDate) {$_.CreationDate.ToUniversalTime().Ticks.ToString().Substring(0,14)}}})
        ConvertTo-Json -InputObject $items -Compress
    "#,
    );
    command.env(
        "BG_PR3A_DESKTOP_NAME",
        profile
            .executable
            .file_name()
            .ok_or("Thiếu tên executable")?,
    );
    let items: Vec<Item> = serde_json::from_slice(&output(&mut command, Duration::from_secs(12))?)?;
    Ok(items
        .into_iter()
        .filter_map(|item| {
            Some(Process {
                pid: item.process_id,
                birth: item.birth?,
                executable: item.executable_path?,
                arguments: item
                    .command_line
                    .as_deref()
                    .and_then(windows_arguments)
                    .unwrap_or_default(),
                cwd: None,
            })
        })
        .collect())
}

#[cfg(windows)]
fn windows_arguments(text: &str) -> Option<Vec<OsString>> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn CommandLineToArgvW(line: *const u16, count: *mut i32) -> *mut *mut u16;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    }
    let line: Vec<_> = text.encode_utf16().chain([0]).collect();
    let mut count = 0;
    // The returned buffer is allocated by Windows and freed using LocalFree.
    unsafe {
        let argv = CommandLineToArgvW(line.as_ptr(), &mut count);
        if argv.is_null() {
            return None;
        }
        let result = (0..count as usize)
            .map(|index| {
                let ptr = *argv.add(index);
                let length = (0..).take_while(|&offset| *ptr.add(offset) != 0).count();
                OsString::from_wide(std::slice::from_raw_parts(ptr, length))
            })
            .collect();
        LocalFree(argv.cast());
        Some(result)
    }
}

#[cfg(windows)]
fn powershell(script: &str) -> Command {
    let mut command = Command::new("powershell.exe");
    platform::background(&mut command);
    command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    command
}

fn output(command: &mut Command, timeout: Duration) -> Result<Vec<u8>> {
    let file = tempfile::tempfile()?;
    platform::background(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Thiếu công cụ hệ thống hoặc không thực thi được")?;
    let until = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(format!("Công cụ hệ thống kết thúc với mã {status}").into());
            }
            let mut file = file;
            std::io::Seek::rewind(&mut file)?;
            let mut bytes = Vec::new();
            file.take(1024 * 1024).read_to_end(&mut bytes)?;
            return Ok(bytes);
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Hết thời gian chờ công cụ hệ thống".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn open(profile: &Profile, link: Option<&str>) -> Result<Child> {
    let mut command = Command::new(&profile.executable);
    #[cfg(windows)]
    let directory = {
        let text = profile
            .directory
            .to_str()
            .ok_or("Đường dẫn profile cần Unicode")?;
        let path = text.strip_prefix(r"\\?\").unwrap_or(text);
        if path.as_bytes().get(1..3).is_none_or(|part| part != b":\\")
            || path.encode_utf16().count() >= 260
        {
            return Err(
                "Telegram Desktop cần đường dẫn profile cục bộ trong giới hạn Windows".into(),
            );
        }
        Path::new(path)
    };
    #[cfg(not(windows))]
    let directory = &profile.directory;
    command
        .arg("-workdir")
        .arg(directory)
        .current_dir(directory);
    if let Some(link) = link {
        command.arg("--").arg(link);
    }
    // Telegram Desktop is an interactive application.
    Ok(command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Không khởi động được Telegram Desktop")?)
}

fn running(profile: &Profile) -> Result<Vec<u32>> {
    verified_pids(&processes(profile)?, profile)
}

fn launch(profile: &Profile, link: Option<&str>) -> Result<(&'static str, &'static str)> {
    ensure_supported()?;
    let pids = running(profile)?;
    if !pids.is_empty() {
        if let Some(window) = control::checked(profile)? {
            control::restore_minimized(&window)?;
        }
        if link.is_some() {
            reap(open(profile, link)?);
        }
        return Ok(("reused", "Tiến trình Telegram của profile đang chạy"));
    }
    let mut child = open(profile, link)?;
    let until = Instant::now() + Duration::from_secs(6);
    loop {
        if child.try_wait()?.is_some() {
            if !running(profile)?.is_empty() {
                return Ok(("reused", "Telegram đã chuyển tiếp vào profile đang chạy"));
            }
            return Err("Telegram đã thoát mà chưa nhận diện được profile".into());
        }
        // On Linux /proc exposes the workdir immediately. Windows creation is
        // corroborated by enumerating the original process before returning.
        if running(profile)?.contains(&child.id()) {
            reap(child);
            return Ok(("started", "Đã mở tiến trình theo đúng thư mục profile"));
        }
        if Instant::now() >= until {
            reap(child);
            return Err("Chưa xác nhận được tiến trình profile trong thời gian chờ".into());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[cfg(target_os = "linux")]
fn reap(mut child: Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

fn lock(root: &Path) -> Result<std::fs::File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("desktop-launch.lock"))?;
    fs2::FileExt::try_lock_exclusive(&file).map_err(|_| "Đang mở các cửa sổ Telegram")?;
    Ok(file)
}

#[cfg(windows)]
fn reap(child: Child) {
    // Windows reclaims process resources once the last handle is closed.
    drop(child);
}

pub fn batch(
    root: &Path,
    db: &Connection,
    config: &Config,
    selected: &[i64],
    cancelled: impl FnMut() -> bool,
    update: impl FnMut(usize, usize, Status),
) -> Result<()> {
    batch_for_run(root, db, config, selected, None, cancelled, update)
}

pub fn batch_for_run(
    root: &Path,
    db: &Connection,
    config: &Config,
    selected: &[i64],
    run: Option<i64>,
    cancelled: impl FnMut() -> bool,
    update: impl FnMut(usize, usize, Status),
) -> Result<()> {
    batch_windows(
        root,
        db,
        config,
        selected,
        LaunchMode::Open(run),
        cancelled,
        update,
    )
}

pub fn retry_arrange(
    root: &Path,
    db: &Connection,
    config: &Config,
    selected: &[i64],
    cancelled: impl FnMut() -> bool,
    update: impl FnMut(usize, usize, Status),
) -> Result<()> {
    if selected.is_empty() {
        return Err("Cần chọn các profile đã mở để thử xếp lại".into());
    }
    batch_windows(
        root,
        db,
        config,
        selected,
        LaunchMode::Existing,
        cancelled,
        update,
    )
}

enum LaunchMode {
    Open(Option<i64>),
    Existing,
}

fn batch_windows(
    root: &Path,
    db: &Connection,
    config: &Config,
    selected: &[i64],
    mode: LaunchMode,
    mut cancelled: impl FnMut() -> bool,
    mut update: impl FnMut(usize, usize, Status),
) -> Result<()> {
    ensure_supported()?;
    let _lock = lock(root)?;
    let rows = open_profiles(db, config, selected)?;
    let total = rows.len();
    if total == 0 {
        return Err("Không có profile đang bật và thuộc phạm vi đã chọn".into());
    }
    if matches!(mode, LaunchMode::Existing) && selected.len() != total {
        return Err("Tập profile cần thử lại đã đổi. Chưa sắp xếp".into());
    }
    let targets: Vec<_> = rows
        .iter()
        .filter_map(|(_, _, result)| result.as_ref().ok().cloned())
        .collect();
    let run = match mode {
        LaunchMode::Open(run) => run,
        LaunchMode::Existing => None,
    };
    let log_stage = |level, event: &str| {
        let _ = crate::core::log(
            root,
            config,
            chrono::Utc::now(),
            level,
            "desktop",
            run,
            event,
        );
    };
    let phase = |update: &mut dyn FnMut(usize, usize, Status), done, state: &str, detail: &str| {
        update(
            done,
            total,
            Status {
                account: 0,
                name: String::new(),
                state: state.into(),
                detail: detail.into(),
            },
        );
    };
    if matches!(mode, LaunchMode::Open(_)) {
        log_stage("info", &format!("launch_batch_{total}"));
        let mut failed = 0;
        launch_rows(
            rows,
            &mut cancelled,
            &mut |done, total, status| {
                if status.state == "failed" {
                    failed += 1;
                    log_stage("warn", "launch_failed");
                }
                update(done, total, status);
            },
            |profile| {
                if !config.window_management.reuse_existing && !running(profile)?.is_empty() {
                    return Err("Profile đang chạy nhưng cấu hình đã tắt dùng lại cửa sổ".into());
                }
                let (state, detail) = launch(profile, None)?;
                let instances = processes(profile)?;
                let mut matches = instances
                    .iter()
                    .filter(|process| matching(process, profile));
                if let Some(instance) = matches.next()
                    && matches.next().is_none()
                {
                    let owner = if state == "started" { run } else { None };
                    db.execute("INSERT INTO desktop_managed VALUES (?,?,?,?) ON CONFLICT(account) DO UPDATE SET
                pid=excluded.pid,birth=excluded.birth,
                opened_by=CASE WHEN pid=excluded.pid AND birth=excluded.birth THEN opened_by ELSE excluded.opened_by END",
                rusqlite::params![profile.id,instance.pid,instance.birth,owner])?;
                }
                Ok((state, detail))
            },
        );
        if cancelled() {
            log_stage("info", "launch_cancelled");
            return Err("Đã hủy. Các tiến trình đã mở vẫn chạy".into());
        }
        if failed > 0 {
            return Err(format!("{failed}/{total} profile lỗi khi mở. Chưa sắp xếp cửa sổ").into());
        }
        if !config.window_management.auto_arrange {
            log_stage("info", "auto_arrange_disabled");
            return Ok(());
        }
    } else if targets.len() != total {
        return Err("Một số profile đã đổi cấu hình. Chưa sắp xếp".into());
    }

    let result = (|| -> Result<()> {
        log_stage("info", "window_waiting");
        let start = Instant::now();
        let deadline = start + Duration::from_secs(20);
        let mut previous_count = None;
        let mut previous = Vec::new();
        let mut attempt = 0;
        let ready = loop {
            if cancelled() {
                return Err("Đã hủy chờ cửa sổ. Chưa sắp xếp".into());
            }
            attempt += 1;
            let next_poll = Instant::now() + Duration::from_millis(200);
            let observed = match control::WindowSnapshot::fetch() {
                Ok(snapshot) => Some(ready_windows(&snapshot, &targets)?),
                Err(error) => {
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|io| io.kind() == std::io::ErrorKind::PermissionDenied)
                    {
                        log_stage("warn", "readiness_failed_permission");
                        return Err("Không có quyền đọc IPC cửa sổ".into());
                    }
                    let class = if error.is::<serde_json::Error>() {
                        "ipc_reply"
                    } else if error.is::<std::io::Error>() {
                        "ipc_transport"
                    } else {
                        "ipc_unavailable"
                    };
                    log_stage(
                        "warn",
                        &format!(
                            "readiness_retry_{class}_attempt_{attempt}_elapsed_ms_{}_expected_{total}_ready_{}",
                            start.elapsed().as_millis(),
                            previous_count.unwrap_or(0)
                        ),
                    );
                    None
                }
            };
            if let Some(windows) = observed {
                let count = windows.iter().flatten().count();
                if previous_count != Some(count) {
                    phase(
                        &mut update,
                        count,
                        "window_waiting",
                        "Đang đợi cửa sổ Telegram ổn định",
                    );
                    log_stage(
                        "info",
                        &format!(
                            "window_ready_{count}_of_{total}_elapsed_ms_{}",
                            start.elapsed().as_millis()
                        ),
                    );
                    previous_count = Some(count);
                }
                if count == total && stable_windows(&previous, &windows) {
                    break windows;
                }
                previous = windows;
            } else {
                previous.clear();
            }
            if Instant::now() >= deadline {
                let count = previous.iter().flatten().count();
                for (index, profile) in targets.iter().enumerate() {
                    if count == total || previous.get(index).is_none_or(Option::is_none) {
                        update(
                            count,
                            total,
                            Status {
                                account: profile.id,
                                name: profile.name.clone(),
                                state: "timeout".into(),
                                detail: "Chưa xác nhận cửa sổ ổn định trước hạn".into(),
                            },
                        );
                    }
                }
                log_stage(
                    "warn",
                    &format!(
                        "readiness_timeout_elapsed_ms_{}_expected_{total}_ready_{count}",
                        start.elapsed().as_millis()
                    ),
                );
                return Err(format!(
                    "Hết thời gian chờ, thấy {count}/{total} cửa sổ. Chưa sắp xếp"
                )
                .into());
            }
            std::thread::sleep(
                next_poll
                    .min(deadline)
                    .saturating_duration_since(Instant::now()),
            );
        };
        let selected: Vec<_> = targets.iter().map(|profile| profile.id).collect();
        let current = open_profiles(db, config, &selected)?;
        if current.len() != total
            || !current
                .iter()
                .zip(&targets)
                .all(|((_, _, profile), target)| {
                    profile.as_ref().is_ok_and(|profile| {
                        profile.id == target.id
                            && profile.directory == target.directory
                            && profile.executable == target.executable
                    })
                })
        {
            return Err("Danh sách hoặc quyền profile đã thay đổi. Chưa sắp xếp".into());
        }
        let verified: Vec<_> = ready.into_iter().flatten().zip(targets).collect();
        if cancelled() {
            return Err("Đã hủy trước khi sắp xếp".into());
        }
        log_stage("info", "arranging");
        phase(&mut update, total, "arranging", "Đang sắp xếp cửa sổ");
        let results = match control::apply(verified.clone(), config, Operation::Arrange, true) {
            Err(error) if retryable_ipc(error.as_ref()) && !cancelled() => {
                log_stage("warn", "arrange_retry_ipc_after_recheck");
                let profiles: Vec<_> = verified
                    .iter()
                    .map(|(_, profile)| profile.clone())
                    .collect();
                let snapshot = control::WindowSnapshot::fetch()?;
                let seen = ready_windows(&snapshot, &profiles)?;
                let unchanged = verified.iter().zip(&seen).all(|((old, _), fresh)| {
                    fresh
                        .as_ref()
                        .is_some_and(|fresh| control::same_identity(old, fresh))
                });
                if !unchanged || cancelled() {
                    return Err("Cửa sổ đã đổi hoặc thao tác bị hủy trước khi thử xếp lại".into());
                }
                let scope = open_profiles(db, config, &selected)?;
                if scope.len() != profiles.len()
                    || !scope.iter().zip(&profiles).all(|((_, _, status), old)| {
                        status.as_ref().is_ok_and(|current| {
                            current.id == old.id
                                && current.directory == old.directory
                                && current.executable == old.executable
                        })
                    })
                {
                    return Err("Phạm vi profile đã đổi trước khi thử xếp lại".into());
                }
                control::apply(
                    seen.into_iter().flatten().zip(profiles).collect(),
                    config,
                    Operation::Arrange,
                    false,
                )?
            }
            result => result?,
        };
        let complete = results
            .iter()
            .filter(|status| status.state == "complete")
            .count();
        for (index, status) in results.into_iter().enumerate() {
            update(index + 1, total, status);
        }
        if complete != total {
            log_stage("warn", &format!("partial_{complete}_of_{total}"));
            return Err(format!(
                "Xác nhận bố cục {complete}/{total} cửa sổ. Xem chi tiết trong Tài khoản"
            )
            .into());
        }
        log_stage(
            "info",
            &format!(
                "verified_elapsed_ms_{}_expected_{total}_ready_{total}",
                start.elapsed().as_millis()
            ),
        );
        phase(&mut update, total, "verified", "Đã xác nhận bố cục");
        Ok(())
    })();
    if let Err(error) = &result {
        log_stage("warn", "auto_arrange_incomplete");
        phase(&mut update, 0, "failed", &error.to_string());
    }
    result
}

type ProfileRow = (i64, String, Result<Profile>);

fn open_profiles(db: &Connection, config: &Config, selected: &[i64]) -> Result<Vec<ProfileRow>> {
    let enabled = database::accounts(db)?
        .into_iter()
        .filter(|account| account.enabled)
        .map(|account| account.id)
        .collect::<std::collections::HashSet<_>>();
    let mut report = db.prepare("SELECT account FROM report_identity")?;
    let report = report
        .query_map([], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut rows = profiles_for(db, config, selected, false)?;
    rows.retain(|(id, _, _)| enabled.contains(id) && !report.contains(id));
    Ok(rows)
}

fn retryable_ipc(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    error.is::<serde_json::Error>()
        || error.downcast_ref::<std::io::Error>().is_some_and(|error| {
            matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::BrokenPipe
            )
        })
}

fn stable_windows(a: &[Option<control::Window>], b: &[Option<control::Window>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a,b)| matches!((a,b), (Some(a),Some(b))
        if control::same_identity(a,b) && a.area.width == b.area.width && a.area.height == b.area.height))
}

fn ready_windows(
    snapshot: &control::WindowSnapshot,
    targets: &[Profile],
) -> Result<Vec<Option<control::Window>>> {
    let mut ids = std::collections::HashSet::new();
    targets
        .iter()
        .map(|profile| {
            let window = snapshot
                .ready(profile)
                .map_err(|error| format!("{}: {error}", profile.name))?;
            if let Some(window) = &window
                && !ids.insert(window.id.clone())
            {
                return Err("Nhiều profile trùng cùng một cửa sổ. Chưa sắp xếp".into());
            }
            Ok(window)
        })
        .collect()
}

fn managed(
    db: &Connection,
    config: &Config,
    run: Option<i64>,
) -> Result<Vec<(i64, String, Result<Profile>)>> {
    let mut result = Vec::new();
    for (account, name, profile) in profiles_for(db, config, &[], true)? {
        let Ok(profile) = profile else {
            continue;
        };
        let registered:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM desktop_managed WHERE account=? AND (?2 IS NULL OR opened_by=?2))",
            rusqlite::params![account,run],|r|r.get(0))?;
        if !registered {
            continue;
        }
        let verified = (|| -> Result<Profile> {
            let (pid, birth): (u32, String) = db.query_row(
                "SELECT pid,birth FROM desktop_managed WHERE account=?",
                [account],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if !processes(&profile)?
                .iter()
                .any(|p| p.pid == pid && p.birth == birth && matching(p, &profile))
            {
                return Err("Phiên cửa sổ đã kết thúc hoặc đổi định danh".into());
            }
            Ok(profile)
        })();
        result.push((account, name, verified));
    }
    Ok(result)
}

pub fn close_run(root: &Path, db: &Connection, config: &Config, run: i64) -> Result<Vec<Status>> {
    let _desktop = lock(root)?;
    let rows = managed(db, config, Some(run))?;
    control::batch(rows, config, Operation::Close)
}

fn launch_rows(
    rows: Vec<(i64, String, Result<Profile>)>,
    cancelled: &mut impl FnMut() -> bool,
    update: &mut impl FnMut(usize, usize, Status),
    mut start: impl FnMut(&Profile) -> Result<(&'static str, &'static str)>,
) {
    let total = rows.len();
    for (index, (account, name, result)) in rows.into_iter().enumerate() {
        let (state, detail) = if cancelled() {
            ("cancelled".into(), "Đã hủy trước khi mở".into())
        } else {
            match result.and_then(|profile| start(&profile)) {
                Ok((state, detail)) => (state.into(), detail.into()),
                Err(error) => ("failed".into(), error.to_string()),
            }
        };
        update(
            index + 1,
            total,
            Status {
                account,
                name,
                state,
                detail,
            },
        );
    }
}

pub fn navigate(root: &Path, profile: &Profile, link: &str) -> Result<()> {
    let _guard = lock(root)?;
    launch(profile, Some(link))?;
    Ok(())
}

pub fn capability() -> &'static str {
    #[cfg(windows)]
    return "win32_printwindow";
    #[cfg(target_os = "linux")]
    if control::umbriel_socket().is_some() {
        "umbriel_wayland"
    } else {
        "manual"
    }
}

fn ensure_supported() -> Result<()> {
    if capability() == "manual" {
        return Err("Điều khiển tự động cần Windows hoặc IPC Umbriel Wayland".into());
    }
    Ok(())
}

pub fn manage(
    root: &Path,
    db: &Connection,
    cfg: &Config,
    selected: &[i64],
    action: Operation,
) -> Result<Vec<Status>> {
    ensure_supported()?;
    let _execution = crate::core::lock(root)?;
    let _desktop = lock(root)?;
    let rows = if action == Operation::Close {
        managed(db, cfg, None)?
    } else {
        profiles_for(db, cfg, selected, false)?
    };
    control::batch(rows, cfg, action)
}

#[cfg(target_os = "linux")]
pub fn screenshot(
    profile: &Profile,
    expected_title: &str,
    path: &Path,
    config: &crate::core::Capture,
) -> Result<&'static str> {
    let checked = || -> Result<control::Window> {
        let window = control::checked(profile)?.ok_or("Không tìm thấy cửa sổ của profile")?;
        if expected_title.is_empty()
            || ![
                expected_title.to_owned(),
                format!("{expected_title} - Telegram"),
                format!("{expected_title} – Telegram"),
            ]
            .contains(&window.title)
            || window.minimized
        {
            return Err("Cửa sổ đã đổi nhóm hoặc đang thu nhỏ".into());
        }
        Ok(window)
    };
    let target = checked()?;
    let (image, backend) = if config.mode == crate::core::CaptureMode::ScreenLayout {
        if config.umbriel_output != "auto" && config.umbriel_output != target.output {
            return Err("Cửa sổ đã đối chiếu nằm trên màn hình khác".into());
        }
        (
            output_capture::capture(&target, config.full_output)?,
            if config.full_output {
                "umbriel_full_output"
            } else {
                "umbriel_output_region"
            },
        )
    } else {
        match wayland_capture::capture(&target.id) {
            Ok(image) => (image, "wayland_toplevel"),
            Err(native) => (
                output_capture::capture(&target, false)
                    .map_err(|region| format!("Chụp riêng: {native}. Chụp vùng: {region}"))?,
                "umbriel_output_region",
            ),
        }
    };
    if !control::same_identity(&target, &checked()?) {
        return Err("Cửa sổ đã đổi trong lúc chụp".into());
    }
    let mut encoded = std::io::Cursor::new(Vec::new());
    image.write_to(&mut encoded, image::ImageFormat::Png)?;
    crate::core::atomic(path, &encoded.into_inner())?;
    Ok(backend)
}

#[cfg(target_os = "linux")]
pub fn capture_diagnostics() -> serde_json::Value {
    use serde_json::json;
    let grim = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .any(|dir| dir.join("grim").is_file());
    let ipc = control::umbriel_socket().is_some();
    let outputs = ipc
        .then(|| control::request(json!({"cmd":"outputs"})).ok())
        .flatten()
        .and_then(|rows| {
            rows.as_array().map(|rows| {
                rows.iter().map(|row| json!({
            "name":row["name"], "position":row["position"], "logical_size":row["logical_size"],
            "scale":row["scale"], "transform":row["transform"]
        })).collect::<Vec<_>>()
            })
        });
    json!({
        "umbriel_ipc":ipc, "outputs":outputs,
        "toplevel_protocols":wayland_capture::supports_toplevel().unwrap_or(false),
        "grim_detected":grim, "state_capabilities":"requires_confirmed_capture",
        "identity_relation":"Umbriel IPC extForeignIdentifier"
    })
}

#[cfg(windows)]
pub fn screenshot(
    profile: &Profile,
    expected_title: &str,
    path: &Path,
    config: &crate::core::Capture,
) -> Result<&'static str> {
    if config.mode == crate::core::CaptureMode::ScreenLayout {
        return Err(
            "Chụp chung chưa xác minh được vùng màn hình. Dùng chụp riêng hoặc gắn ảnh thủ công."
                .into(),
        );
    }
    let window = control::checked(profile)?.ok_or("Không thấy cửa sổ của profile")?;
    let mut command = powershell(include_str!("window-screenshot.ps1"));
    command
        .env("BG_PR3A_WINDOW_PIDS", window.pid.to_string())
        .env("BG_PR3A_WINDOW_HANDLE", &window.id)
        .env("BG_PR3A_WINDOW_BIRTH", &window.birth)
        .env("BG_PR3A_WINDOW_WIDTH", config.width_px.to_string())
        .env("BG_PR3A_WINDOW_HEIGHT", config.height_px.to_string())
        .env(
            "BG_PR3A_WINDOW_RESTORE",
            if config.restore_window_geometry {
                "1"
            } else {
                "0"
            },
        )
        .env("BG_PR3A_WINDOW_TITLE", expected_title)
        .env("BG_PR3A_WINDOW_OUTPUT", path);
    output(&mut command, Duration::from_secs(15))
        .map_err(|_| "Không xác nhận hoặc chụp được đúng cửa sổ Telegram bằng Win32")?;
    Ok("win32_printwindow")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_instance_requires_a_known_profile() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("selected");
        let another = root.path().join("other");
        fs::create_dir_all(directory.join("tdata"))?;
        fs::create_dir_all(another.join("tdata"))?;
        let executable = root.path().join("Telegram");
        fs::write(&executable, b"fixture")?;
        let profile = Profile {
            id: 1,
            name: "fixture".into(),
            directory: directory.canonicalize()?,
            executable: executable.canonicalize()?,
        };
        let mut process = Process {
            pid: 123,
            birth: "now".into(),
            executable,
            arguments: Vec::new(),
            cwd: None,
        };
        assert!(verified_pids(std::slice::from_ref(&process), &profile).is_err());
        process.cwd = Some(another);
        assert!(verified_pids(std::slice::from_ref(&process), &profile)?.is_empty());
        process.cwd = Some(directory);
        assert_eq!(verified_pids(&[process], &profile)?, [123]);
        Ok(())
    }

    #[test]
    fn batch_preserves_order_and_cancels_pending_entries() {
        let path = PathBuf::from("fixture");
        let mut calls = Vec::new();
        let rows = [18, 6, 14]
            .into_iter()
            .map(|id| {
                (
                    id,
                    format!("Account {id}"),
                    Ok(Profile {
                        id,
                        name: id.to_string(),
                        directory: path.clone(),
                        executable: path.clone(),
                    }),
                )
            })
            .collect();
        let mut polled = 0;
        launch_rows(
            rows,
            &mut || {
                polled += 1;
                polled == 3
            },
            &mut |done, total, status| {
                calls.push((done, total, status.account, status.state));
            },
            |profile| {
                if profile.id == 18 {
                    Ok(("reused", "Existing process"))
                } else {
                    Err("Test failure".into())
                }
            },
        );
        assert_eq!(
            calls,
            [
                (1, 3, 18, "reused".into()),
                (2, 3, 6, "failed".into()),
                (3, 3, 14, "cancelled".into())
            ]
        );
    }
}
