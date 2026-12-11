use super::control::{Monitor, Window, request};
use crate::{Result, core::WindowManagement};
use serde_json::{Value, json};

fn query(command: &str) -> Result<Vec<Value>> {
    request(json!({"cmd":command}))?
        .as_array()
        .cloned()
        .ok_or_else(|| "Phản hồi IPC Umbriel không hợp lệ".into())
}

fn send(action: &str, mut fields: Value) -> Result<()> {
    fields["cmd"] = json!("action");
    fields["action"] = json!(action);
    request(fields)?;
    Ok(())
}

fn owned(rows: &[Value], id: &str, targets: &[Window]) -> bool {
    rows.iter().filter(|row| row["workspace"] == id).all(|row| {
        targets
            .iter()
            .any(|target| row["id"] == target.id && row["pid"].as_u64() == Some(target.pid.into()))
    })
}

fn window(target: &Window) -> Result<Value> {
    query("windows")?
        .into_iter()
        .find(|row| {
            row["id"] == target.id
                && row["pid"].as_u64() == Some(target.pid.into())
                && super::linux_birth(target.pid).as_deref() == Some(target.birth.as_str())
        })
        .ok_or_else(|| "Định danh cửa sổ đã đổi".into())
}

fn focused(target: &Window) -> Result<()> {
    let state = request(json!({"cmd":"focused-window"}))?;
    if state["id"] != target.id || state["pid"].as_u64() != Some(target.pid.into()) {
        return Err("Umbriel không còn focus đúng cửa sổ".into());
    }
    Ok(())
}

fn width_fraction(count: usize, width: i32, gap: u32, fixed: u32) -> f64 {
    let usable = f64::from(width.max(1));
    let requested = if fixed == 0 {
        (usable - f64::from(gap) * (count.saturating_sub(1) as f64)) / count.max(1) as f64
    } else {
        f64::from(fixed)
    };
    (requested / usable).clamp(0.1, 1.)
}

pub(super) fn arrange(
    targets: &[Window],
    monitor: &Monitor,
    config: &WindowManagement,
) -> Result<String> {
    let name = config.umbriel_workspace.trim();
    let mut workspaces = query("workspaces")?;
    if workspaces
        .iter()
        .any(|ws| ws["name"] == name && ws["output"] != monitor.name)
    {
        return Err("Workspace đã có trên màn hình khác; chọn tên workspace riêng".into());
    }
    let mut existing = workspaces
        .iter()
        .find(|ws| ws["name"] == name && ws["named"] == true)
        .cloned();
    if let Some(ws) = &existing
        && (!owned(
            &query("windows")?,
            ws["id"].as_str().ok_or("Thiếu ID workspace")?,
            targets,
        ) || ws["output"] != monitor.name)
    {
        return Err("Workspace chứa cửa sổ ngoài nhóm đã chọn".into());
    }
    for target in targets {
        let row = window(target)?;
        if row["output"] != monitor.name
            || row["fullscreen"] == true
            || row["pinned"] == true
            || row["minimized"] == true
        {
            return Err(
                "Đưa các cửa sổ cần xếp lên cùng màn hình và thoát toàn màn hình/ghim/thu nhỏ"
                    .into(),
            );
        }
        if let Some(ws) = &existing
            && row["workspace"] == ws["id"]
        {
            continue;
        }
        // Moving is focus-sensitive. Confirm the exact identity before sending it.
        send("window-focus", json!({"window":target.id}))?;
        focused(target)?;
        send(
            "window-move-to-workspace-silent",
            json!({"workspace":name,"create":existing.is_none()}),
        )?;
        workspaces = query("workspaces")?;
        existing = workspaces
            .iter()
            .find(|ws| ws["name"] == name && ws["output"] == monitor.name && ws["named"] == true)
            .cloned();
        if existing.as_ref().is_none_or(|ws| {
            window(target)
                .ok()
                .is_none_or(|row| row["workspace"] != ws["id"])
        }) {
            return Err("Umbriel chưa xác nhận chuyển workspace".into());
        }
    }
    let workspace = existing.ok_or("Không tìm thấy workspace đã chọn")?;
    let id = workspace["id"].as_str().ok_or("Thiếu ID workspace")?;
    let verify = || -> Result<()> {
        if !owned(&query("windows")?, id, targets) {
            return Err("Có cửa sổ ngoài phạm vi xuất hiện; dừng xếp".into());
        }
        Ok(())
    };
    verify()?;
    send("workspace-switch", json!({"workspace":name}))?;
    send("window-focus", json!({"window":targets[0].id}))?;
    focused(&targets[0])?;
    verify()?;
    send("workspace-set-layout", json!({"layout":"scrolling"}))?;
    let extent = width_fraction(
        targets.len(),
        monitor.area.width,
        config.gap_logical_px,
        config.umbriel_fixed_width,
    );
    for target in targets {
        let row = window(target)?;
        if row["workspace"] != id {
            return Err("Cửa sổ rời workspace trong khi xếp".into());
        }
        if row["floating"] == true {
            send("window-toggle-floating", json!({"window":target.id}))?;
        }
        send("window-focus", json!({"window":target.id}))?;
        focused(target)?;
        verify()?;
        let row = window(target)?;
        if row["floating"] != false || row["column"].as_i64().is_none_or(|col| col < 0) {
            return Err("Umbriel chưa xác nhận cửa sổ tiled".into());
        }
        let col = row["column"].clone();
        if query("windows")?
            .iter()
            .filter(|item| {
                item["workspace"] == id && item["column"] == col && item["floating"] == false
            })
            .count()
            > 1
        {
            send("window-consume-or-expel-right", json!({}))?;
            focused(target)?;
            let changed = window(target)?;
            if changed["row"].as_i64() != Some(0)
                || query("windows")?
                    .iter()
                    .filter(|item| {
                        item["workspace"] == id
                            && item["column"] == changed["column"]
                            && item["floating"] == false
                    })
                    .count()
                    != 1
            {
                return Err("Không tách được cửa sổ thành cột riêng".into());
            }
        }
        send("column-set-display", json!({"display":"normal"}))?;
        focused(target)?;
        send("column-move-to-last", json!({}))?;
        focused(target)?;
        send("window-set-primary-extent", json!({"fraction":extent}))?;
    }
    send("window-focus", json!({"window":targets[0].id}))?;
    focused(&targets[0])?;
    send("column-center", json!({}))?;
    verify()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(800);
    loop {
        let rows = query("windows")?;
        let states = targets
            .iter()
            .map(|target| {
                rows.iter()
                    .find(|row| {
                        row["id"] == target.id
                            && row["pid"].as_u64() == Some(target.pid.into())
                            && super::linux_birth(target.pid).as_deref()
                                == Some(target.birth.as_str())
                    })
                    .ok_or("Cửa sổ đã đổi sau khi xếp")
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let ordered = states.iter().all(|row| {
            row["workspace"] == id
                && row["output"] == monitor.name
                && row["floating"] == false
                && row["row"].as_i64() == Some(0)
                && row["column"].as_i64().is_some_and(|column| column >= 0)
        }) && states
            .windows(2)
            .all(|pair| pair[0]["column"].as_i64() < pair[1]["column"].as_i64());
        let geometry = states
            .iter()
            .map(|row| {
                let position = row["x"].as_i64()?;
                let width = row["w"].as_i64()?;
                (width > 0 && row["h"].as_i64().is_some_and(|height| height > 0))
                    .then_some((position, width))
            })
            .collect::<Option<Vec<_>>>();
        if let (true, Some(geometry)) = (ordered, geometry) {
            let total: i64 = geometry.iter().map(|(_, width)| width).sum();
            let gap = i64::from(config.gap_logical_px) * targets.len().saturating_sub(1) as i64;
            let left = geometry.iter().map(|(x, _)| *x).min().unwrap_or(0);
            let right = geometry
                .iter()
                .map(|(x, width)| x + width)
                .max()
                .unwrap_or(0);
            let overflow = (total + gap).max(right - left) > i64::from(monitor.area.width) + 2;
            if !overflow || config.umbriel_fixed_width != 0 {
                return Ok(format!(
                    "{} cột Scrolling · {total} px logical{}",
                    targets.len(),
                    if overflow {
                        " · có cột ngoài viewport"
                    } else {
                        ""
                    }
                ));
            }
        }
        if std::time::Instant::now() >= deadline {
            return Err(if ordered {
                "Cột chưa vừa viewport hoặc Umbriel chưa xác nhận kích thước"
            } else {
                "Umbriel chưa xác nhận màn hình, workspace và thứ tự các cột"
            }
            .into());
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extent_respects_gap_and_fixed_width() {
        assert!((width_fraction(5, 1920, 5, 0) - 1900. / 9600.).abs() < 1e-8);
        assert_eq!(width_fraction(8, 1920, 6, 480), 0.25);
    }
}
