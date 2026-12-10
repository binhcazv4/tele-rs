use crate::{Result, core::Config, database, platform};
use rusqlite::Connection;
use serde::Serialize;
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Read,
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
    type Row = (i64, String, Result<Profile>);
    let rows: Vec<Row> = database::accounts(db)?
        .into_iter()
        .filter(|account| account.enabled && selected.is_none_or(|id| account.id == id))
        .map(|account| {
            let candidate = || -> Result<Profile> {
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
    executable: PathBuf,
    arguments: Vec<OsString>,
}

#[derive(Clone, Serialize)]
pub struct Status {
    pub account: i64,
    pub name: String,
    pub state: String,
    pub detail: String,
}

fn work_directory(process: &Process) -> Option<&Path> {
    process
        .arguments
        .windows(2)
        .find_map(|pair| (pair[0] == "-workdir").then(|| Path::new(&pair[1])))
}

fn matching(process: &Process, profile: &Profile) -> bool {
    process.executable.canonicalize().ok().as_ref() == Some(&profile.executable)
        && work_directory(process)
            .and_then(|path| path.canonicalize().ok())
            .as_ref()
            == Some(&profile.directory)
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
            let command = fs::read(entry.path().join("cmdline")).ok()?;
            let arguments = command
                .split(|byte| *byte == 0)
                .filter(|a| !a.is_empty())
                .map(|bytes| OsString::from_vec(bytes.to_vec()))
                .collect();
            Some(Process {
                pid,
                executable,
                arguments,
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
    }
    let mut command = powershell(
        r#"
        $ErrorActionPreference='Stop'
        [Console]::OutputEncoding=[System.Text.Encoding]::UTF8
        $name = $env:BG_PR3A_DESKTOP_NAME
        if ($name -notmatch '^[a-zA-Z0-9_. -]+$') { throw 'Unsupported executable name' }
        $items=@(Get-CimInstance Win32_Process -Filter "Name='$name'" |
            Select-Object ProcessId,ExecutablePath,CommandLine)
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
                executable: item.executable_path?,
                arguments: windows_arguments(&item.command_line?)?,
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
    Ok(processes(profile)?
        .iter()
        .filter(|process| matching(process, profile))
        .map(|process| process.pid)
        .collect())
}

fn launch(profile: &Profile, link: Option<&str>) -> Result<(&'static str, &'static str)> {
    if platform::display_server() == "headless" {
        return Err("Cần phiên đồ họa Windows, X11 hoặc Wayland".into());
    }
    if !running(profile)?.is_empty() {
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

pub fn batch(
    root: &Path,
    db: &Connection,
    config: &Config,
    selected: Option<i64>,
    mut cancelled: impl FnMut() -> bool,
    mut update: impl FnMut(usize, usize, Status),
) -> Result<()> {
    let _lock = lock(root)?;
    let rows = profiles(db, config, selected)?;
    launch_rows(rows, &mut cancelled, &mut update, |profile| {
        launch(profile, None)
    });
    Ok(())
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
    match platform::display_server() {
        "Win32" => "win32_printwindow",
        "X11" => "x11_xprop_imagemagick",
        "Wayland" => "wayland_manual",
        _ => "unavailable",
    }
}

#[cfg(target_os = "linux")]
pub fn screenshot(profile: &Profile, expected_title: &str, path: &Path) -> Result<()> {
    if platform::display_server() != "X11" {
        return Err(
            "Wayland chưa cấp nhận diện cửa sổ theo profile. Dùng ảnh PNG chụp thủ công.".into(),
        );
    }
    let pids = running(profile)?;
    let mut root = Command::new("xprop");
    root.args(["-root", "_NET_CLIENT_LIST"]);
    let list = String::from_utf8_lossy(&output(&mut root, Duration::from_secs(3))?).into_owned();
    let mut matches = Vec::new();
    for window in list
        .split_whitespace()
        .map(|piece| piece.trim_end_matches(','))
    {
        if !window.starts_with("0x") || !window[2..].chars().all(|ch| ch.is_ascii_hexdigit()) {
            continue;
        }
        let mut property = Command::new("xprop");
        property.args(["-id", window, "_NET_WM_PID", "_NET_WM_NAME"]);
        let data = match output(&mut property, Duration::from_secs(2)) {
            Ok(data) => String::from_utf8_lossy(&data).into_owned(),
            Err(_) => continue,
        };
        if x11_title_matches(&data, &pids, expected_title) {
            matches.push(window);
        }
    }
    if matches.len() != 1 {
        return Err("Cần đúng một cửa sổ profile có tiêu đề trùng với nhóm đã chọn".into());
    }
    let mut command = Command::new("import");
    command.args(["-window", matches[0], "-silent"]).arg(path);
    output(&mut command, Duration::from_secs(12))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn x11_title_matches(properties: &str, pids: &[u32], expected_title: &str) -> bool {
    let pid = properties
        .lines()
        .find(|line| line.starts_with("_NET_WM_PID"))
        .and_then(|line| line.split_once('='))
        .and_then(|(_, value)| value.trim().parse::<u32>().ok());
    let title = properties
        .lines()
        .find(|line| line.starts_with("_NET_WM_NAME"))
        .and_then(|line| line.split_once('='))
        .map(|(_, value)| value.trim().trim_matches('"'));
    pid.is_some_and(|pid| pids.contains(&pid))
        && title.is_some_and(|title| {
            title == expected_title
                || title.strip_suffix(" – Telegram") == Some(expected_title)
                || title.strip_suffix(" - Telegram") == Some(expected_title)
        })
}

#[cfg(windows)]
pub fn screenshot(profile: &Profile, expected_title: &str, path: &Path) -> Result<()> {
    let pids = running(profile)?
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    if pids.is_empty() {
        return Err("Không thấy tiến trình của profile".into());
    }
    let mut command = powershell(include_str!("window-screenshot.ps1"));
    command
        .env("BG_PR3A_WINDOW_PIDS", pids)
        .env("BG_PR3A_WINDOW_TITLE", expected_title)
        .env("BG_PR3A_WINDOW_OUTPUT", path);
    output(&mut command, Duration::from_secs(15))
        .map_err(|_| "Không xác nhận hoặc chụp được đúng cửa sổ Telegram bằng Win32")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
