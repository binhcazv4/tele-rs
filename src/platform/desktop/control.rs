use super::{Profile, matching, processes};
use crate::{
    Result,
    core::{Config, layout},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Window {
    pub id: String,
    pub pid: u32,
    pub birth: String,
    pub minimized: bool,
    pub floating: bool,
    pub title: String,
    pub output: String,
    pub area: Area,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Monitor {
    pub name: String,
    pub area: Area,
    pub focused: bool,
    #[serde(default = "unit_scale")]
    pub scale: f64,
}
fn unit_scale() -> f64 {
    1.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Operation {
    Arrange,
    Close,
}

pub fn checked(profile: &Profile) -> Result<Option<Window>> {
    checked_with(profile, platform_windows)
}

fn checked_with(
    profile: &Profile,
    windows: impl FnOnce(u32) -> Result<Vec<Window>>,
) -> Result<Option<Window>> {
    let processes = processes(profile)?;
    let mut matches = processes
        .iter()
        .filter(|process| matching(process, profile));
    let Some(process) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err("Có nhiều tiến trình khớp cùng profile".into());
    }
    match windows(process.pid)?.as_slice() {
        [] => Ok(None),
        [window] if window.birth == process.birth => Ok(Some(window.clone())),
        _ => Err("Không xác nhận được duy nhất một cửa sổ của profile".into()),
    }
}

pub(super) struct WindowSnapshot {
    #[cfg(target_os = "linux")]
    rows: serde_json::Value,
}

impl WindowSnapshot {
    pub(super) fn fetch() -> Result<Self> {
        Ok(Self {
            #[cfg(target_os = "linux")]
            rows: {
                let rows = request_with_timeout(
                    serde_json::json!({"cmd":"windows"}),
                    std::time::Duration::from_millis(180),
                )?;
                if !rows.is_array() {
                    return Err("IPC chưa trả danh sách cửa sổ".into());
                }
                rows
            },
        })
    }

    pub(super) fn ready(&self, profile: &Profile) -> Result<Option<Window>> {
        #[cfg(target_os = "linux")]
        let window = checked_with(profile, |pid| parse_windows(&self.rows, pid, true))?;
        #[cfg(windows)]
        let window = checked(profile)?;
        Ok(window.filter(|window| window.area.width > 0 && window.area.height > 0))
    }
}

pub fn batch(
    rows: Vec<(i64, String, Result<Profile>)>,
    config: &Config,
    operation: Operation,
) -> Result<Vec<super::Status>> {
    let mut statuses = Vec::new();
    let mut windows = Vec::new();
    for (account, name, profile) in rows {
        match profile.and_then(|profile| Ok((checked(&profile)?, profile))) {
            Ok((Some(window), profile)) => windows.push((window, profile)),
            Ok((None, _)) => statuses.push(super::Status {
                account,
                name,
                state: "skipped".into(),
                detail: "Không tìm thấy cửa sổ đã nhận diện".into(),
            }),
            Err(error) => statuses.push(super::Status {
                account,
                name,
                state: "failed".into(),
                detail: error.to_string(),
            }),
        }
    }
    statuses.extend(apply(windows, config, operation, false)?);
    Ok(statuses)
}

pub(super) fn apply(
    windows: Vec<(Window, Profile)>,
    config: &Config,
    operation: Operation,
    _retry_transport: bool,
) -> Result<Vec<super::Status>> {
    let mut statuses = Vec::new();
    if windows.is_empty() {
        return Ok(statuses);
    }
    let wm = &config.window_management;
    let destinations = if operation == Operation::Arrange {
        let mut outputs = monitors()?;
        let index = if wm.monitor == "current" {
            outputs.iter().position(|m| m.focused).unwrap_or(0)
        } else {
            outputs
                .iter()
                .position(|m| m.name == wm.monitor)
                .ok_or("Màn hình đã chọn không khả dụng")?
        };
        if outputs.is_empty() {
            return Err("Không tìm thấy màn hình khả dụng".into());
        }
        let monitor = outputs.remove(index);
        #[cfg(target_os = "linux")]
        if wm.umbriel_scrolling {
            let targets: Vec<_> = windows.iter().map(|(win, _)| win.clone()).collect();
            let result = super::scrolling::arrange(&targets, &monitor, wm);
            let (state, detail) = match result {
                Ok(detail) => ("complete", detail),
                Err(err) if _retry_transport && super::retryable_ipc(err.as_ref()) => {
                    return Err(err);
                }
                Err(err) => ("failed", err.to_string()),
            };
            statuses.extend(windows.into_iter().map(|(_, profile)| super::Status {
                account: profile.id,
                name: profile.name,
                state: state.into(),
                detail: detail.clone(),
            }));
            return Ok(statuses);
        }
        let custom = wm
            .custom_layouts
            .iter()
            .find(|x| x.name == wm.custom_name)
            .map_or(&[][..], |x| x.slots.as_slice());
        layout::slots(wm.layout, windows.len(), custom)?
            .into_iter()
            .map(|slot| {
                let area = monitor.area;
                let gap = (wm.gap_logical_px as f64 * monitor.scale).round() as i32;
                Area {
                    x: area.x + (area.width as f32 * slot.x).round() as i32 + gap / 2,
                    y: area.y + (area.height as f32 * slot.y).round() as i32 + gap / 2,
                    width: (area.width as f32 * slot.w).round() as i32 - gap,
                    height: (area.height as f32 * slot.h).round() as i32 - gap,
                }
            })
            .map(|area| (monitor.name.clone(), area))
            .collect()
    } else {
        Vec::new()
    };
    for (index, (window, profile)) in windows.into_iter().enumerate() {
        let outcome = (|| -> Result<&'static str> {
            if !checked(&profile)?.is_some_and(|current| same_identity(&current, &window)) {
                return Err("Cửa sổ đã đổi trong lúc thao tác".into());
            }
            if operation == Operation::Close {
                action(&window, "close", None)?;
                return Ok("Đã gửi yêu cầu đóng bình thường; Telegram có thể thu xuống khay");
            }
            let (monitor, area) = &destinations[index];
            if area.width < 360 || area.height < 280 {
                return Err("Ô bố cục nhỏ hơn 360×280; giảm số cửa sổ".into());
            }
            #[cfg(target_os = "linux")]
            if window.output != *monitor {
                return Err("Umbriel cần cửa sổ trên màn hình đã chọn trước khi xếp".into());
            }
            #[cfg(windows)]
            let _ = monitor;
            action(&window, "arrange", Some(*area))?;
            Ok("Đã áp dụng bố cục")
        })();
        let (state, detail) = match outcome {
            Ok(detail) => ("complete", detail.into()),
            Err(e) => ("failed", e.to_string()),
        };
        statuses.push(super::Status {
            account: profile.id,
            name: profile.name,
            state: state.into(),
            detail,
        });
    }
    Ok(statuses)
}

pub fn same_identity(a: &Window, b: &Window) -> bool {
    a.id == b.id && a.pid == b.pid && a.birth == b.birth
}

pub fn restore_minimized(window: &Window) -> Result<()> {
    if window.minimized {
        action(window, "restore", None)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn umbriel_socket() -> Option<std::path::PathBuf> {
    use std::os::unix::fs::FileTypeExt;
    let path = std::env::var_os("UMBRIEL_SOCKET")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let display = std::env::var_os("WAYLAND_DISPLAY")?;
            Some(
                std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
                    .join(format!("umbriel-{}.sock", display.to_string_lossy())),
            )
        })?;
    std::fs::metadata(&path)
        .ok()
        .filter(|md| md.file_type().is_socket())
        .map(|_| path)
}

#[cfg(target_os = "linux")]
pub(super) fn request(payload: serde_json::Value) -> Result<serde_json::Value> {
    request_with_timeout(payload, std::time::Duration::from_secs(3))
}

#[cfg(target_os = "linux")]
fn request_with_timeout(
    payload: serde_json::Value,
    timeout: std::time::Duration,
) -> Result<serde_json::Value> {
    use std::io::{BufRead, BufReader, Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(
        umbriel_socket().ok_or("Không có IPC Umbriel khả dụng")?,
    )?;
    let timeout = Some(timeout);
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    serde_json::to_writer(&mut stream, &payload)?;
    stream.write_all(b"\n")?;
    let mut reply = String::new();
    BufReader::new(stream)
        .take(1024 * 1024)
        .read_line(&mut reply)?;
    let response: serde_json::Value = serde_json::from_str(&reply)?;
    response.get("ok").cloned().ok_or_else(|| {
        let action = payload["action"]
            .as_str()
            .or_else(|| payload["cmd"].as_str())
            .unwrap_or("IPC");
        format!("Umbriel từ chối thao tác {action}").into()
    })
}

#[cfg(target_os = "linux")]
fn platform_windows(pid: u32) -> Result<Vec<Window>> {
    parse_windows(&request(serde_json::json!({"cmd":"windows"}))?, pid, false)
}

#[cfg(target_os = "linux")]
fn parse_windows(rows: &serde_json::Value, pid: u32, unique_id: bool) -> Result<Vec<Window>> {
    let rows = rows
        .as_array()
        .ok_or("Phản hồi danh sách cửa sổ Umbriel không hợp lệ")?;
    let Some(birth) = super::linux_birth(pid) else {
        if unique_id {
            return Ok(Vec::new());
        }
        return Err("Không xác nhận được thời điểm bắt đầu tiến trình".into());
    };
    let candidates: Vec<_> = rows
        .iter()
        .filter(|row| {
            row["pid"].as_u64() == Some(u64::from(pid)) && row["parent"].as_str() == Some("")
        })
        .collect();
    if unique_id && candidates.len() > 1 {
        return Err("Nhiều toplevel trùng một profile".into());
    }
    candidates
        .into_iter()
        .filter(|row| {
            !unique_id
                || (row["id"].as_str().is_some_and(|id| !id.is_empty())
                    && ["x", "y", "w", "h"].iter().all(|key| {
                        row[*key]
                            .as_i64()
                            .and_then(|n| i32::try_from(n).ok())
                            .is_some()
                    })
                    && row["w"].as_i64().is_some_and(|n| n > 0)
                    && row["h"].as_i64().is_some_and(|n| n > 0))
        })
        .map(|row| {
            let number = |key: &str| {
                row[key]
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .ok_or("Thiếu hình học Umbriel")
            };
            let id = row["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or("Thiếu ID cửa sổ Umbriel")?;
            if unique_id
                && rows
                    .iter()
                    .filter(|candidate| candidate["id"] == id)
                    .count()
                    != 1
            {
                return Err("ID cửa sổ Umbriel không duy nhất".into());
            }
            Ok(Window {
                id: id.to_owned(),
                pid,
                birth: birth.clone(),
                minimized: row["minimized"].as_bool().unwrap_or(false),
                floating: row["floating"].as_bool().unwrap_or(false),
                title: row["title"].as_str().unwrap_or("").to_owned(),
                output: row["output"].as_str().unwrap_or("").to_owned(),
                area: Area {
                    x: number("x")?,
                    y: number("y")?,
                    width: number("w")?,
                    height: number("h")?,
                },
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
pub fn monitors() -> Result<Vec<Monitor>> {
    let response = request(serde_json::json!({"cmd":"outputs"}))?;
    let outputs = response
        .as_array()
        .ok_or("Phản hồi màn hình Umbriel không hợp lệ")?;
    outputs
        .iter()
        .filter(|entry| entry["enabled"] == true)
        .map(|entry| {
            Ok(Monitor {
                name: entry["name"]
                    .as_str()
                    .ok_or("Thiếu tên màn hình")?
                    .to_owned(),
                focused: entry["focused"] == true,
                area: serde_json::from_value(entry["usable_area"].clone())?,
                scale: 1.,
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn action(window: &Window, mode: &str, area: Option<Area>) -> Result<()> {
    use serde_json::json;
    let current = platform_windows(window.pid)?
        .into_iter()
        .find(|w| same_identity(w, window))
        .ok_or("ID cửa sổ Umbriel đã đổi")?;
    match mode {
        "close" => {
            request(json!({"cmd":"action","action":"window-close","window":current.id}))?;
        }
        "restore" => {
            request(json!({"cmd":"action","action":"window-focus","window":current.id}))?;
        }
        _ => {
            let area = area.ok_or("Thiếu tọa độ")?;
            if !current.floating {
                return Err("Cần bật floating cho cửa sổ trên Umbriel".into());
            }
            let monitor = monitors()?
                .into_iter()
                .find(|m| m.name == current.output)
                .ok_or("Màn hình Umbriel không còn khả dụng")?;
            if current.area.width > area.width || current.area.height > area.height {
                return Err(
                    "Ô Umbriel nhỏ hơn cửa sổ hiện tại. Hãy giảm kích thước hoặc số cửa sổ.".into(),
                );
            }
            let target = Area {
                x: area.x + (area.width - current.area.width) / 2,
                y: area.y + (area.height - current.area.height) / 2,
                width: current.area.width,
                height: current.area.height,
            };
            request(
                json!({"cmd":"action","action":"window-move-to","anchor":"top_left",
                "x":target.x-monitor.area.x,"y":target.y-monitor.area.y,"window":current.id}),
            )?;
            for _ in 0..8 {
                if platform_windows(window.pid)?.iter().any(|w| {
                    same_identity(w, window)
                        && (w.area.width - target.width).abs() <= 3
                        && (w.area.height - target.height).abs() <= 3
                        && (w.area.x - target.x).abs() <= 3
                        && (w.area.y - target.y).abs() <= 3
                }) {
                    return Ok(());
                }
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
            return Err("Umbriel không xác nhận kích thước/vị trí yêu cầu".into());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn platform_windows(pid: u32) -> Result<Vec<Window>> {
    win("query", pid, None, None)
}
#[cfg(windows)]
pub fn monitors() -> Result<Vec<Monitor>> {
    win("monitors", 0, None, None)
}
#[cfg(windows)]
fn action(window: &Window, mode: &str, area: Option<Area>) -> Result<()> {
    let _: serde_json::Value = win(mode, window.pid, Some(window), area)?;
    Ok(())
}
#[cfg(windows)]
fn win<T: serde::de::DeserializeOwned>(
    mode: &str,
    pid: u32,
    window: Option<&Window>,
    area: Option<Area>,
) -> Result<T> {
    let mut command = super::powershell(include_str!("window-control.ps1"));
    command
        .env("BG_WINDOW_MODE", mode)
        .env("BG_WINDOW_PID", pid.to_string())
        .env("BG_WINDOW_ID", window.map_or("", |w| w.id.as_str()))
        .env("BG_WINDOW_BIRTH", window.map_or("", |w| w.birth.as_str()))
        .env("BG_WINDOW_AREA", serde_json::to_string(&area)?);
    let bytes = super::output(&mut command, std::time::Duration::from_secs(12))?;
    Ok(serde_json::from_slice(&bytes)?)
}
