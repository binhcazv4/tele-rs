use super::control::{Area, Window, request};
use crate::Result;
use image::RgbImage;
use serde_json::{Value, json};
use std::{process::Command, time::Duration};

#[derive(PartialEq)]
struct Region {
    output: Area,
    target: Area,
    scale: f64,
}

fn area(value: &Value) -> Result<Area> {
    let number = |key: &str| {
        value[key]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or("Thiếu hình học IPC")
    };
    Ok(Area {
        x: number("x")?,
        y: number("y")?,
        width: number("w")?,
        height: number("h")?,
    })
}

fn edges(area: Area) -> (i64, i64, i64, i64) {
    let (x, y) = (i64::from(area.x), i64::from(area.y));
    (x, y, x + i64::from(area.width), y + i64::from(area.height))
}

fn overlaps(a: Area, b: Area) -> bool {
    let (x1, y1, x2, y2) = edges(a);
    let (u1, v1, u2, v2) = edges(b);
    x1 < u2 && u1 < x2 && y1 < v2 && v1 < y2
}

fn inside(area: Area, container: Area) -> bool {
    let (x1, y1, x2, y2) = edges(area);
    let (u1, v1, u2, v2) = edges(container);
    area.width > 0 && area.height > 0 && u1 <= x1 && v1 <= y1 && x2 <= u2 && y2 <= v2
}

fn preflight(target: &Window, full_output: bool) -> Result<Region> {
    let response = request(json!({"cmd":"outputs"}))?;
    let output = response
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["name"] == target.output))
        .ok_or("Không tìm thấy output của cửa sổ")?;
    if output["enabled"] != true || output["powered"] == false || output["transform"] != "normal" {
        return Err("Output tắt hoặc biến đổi màn hình chưa được hỗ trợ".into());
    }
    let scale = output["scale"]
        .as_f64()
        .filter(|s| *s > 0.)
        .ok_or("Thiếu tỉ lệ output")?;
    let output_area = area(&json!({
        "x":output["position"]["x"], "y":output["position"]["y"],
        "w":output["logical_size"]["width"], "h":output["logical_size"]["height"]
    }))?;
    let workspace = output["active_workspace"]
        .as_str()
        .filter(|name| !name.is_empty())
        .ok_or("Không xác định được workspace đang hiển thị")?;
    let windows = request(json!({"cmd":"windows"}))?;
    let windows = windows.as_array().ok_or("Thiếu danh sách cửa sổ")?;
    let selected = windows
        .iter()
        .find(|row| row["id"] == target.id && row["pid"].as_u64() == Some(u64::from(target.pid)))
        .ok_or("Không tìm thấy cửa sổ đã đối chiếu")?;
    if selected["workspace"] != workspace
        || selected["visible"] != true
        || selected["minimized"] != false
        || selected["output"] != target.output
        || selected["title"] != target.title
        || selected["active"] != true
        || target.minimized
    {
        return Err("Đưa cửa sổ đã đối chiếu lên trước trên workspace hiện tại".into());
    }
    let selected_area = area(selected)?;
    if full_output && selected_area != output_area {
        return Err("Chụp toàn màn hình cần cửa sổ đã đối chiếu phủ kín output".into());
    }
    if !inside(selected_area, output_area) {
        return Err("Cửa sổ bị cắt, ngoài màn hình hoặc nằm trên nhiều output".into());
    }
    for row in windows.iter().filter(|row| row["id"] != target.id) {
        if row["visible"].as_bool() != Some(false) && overlaps(selected_area, area(row)?) {
            return Err("Có cửa sổ khác giao với vùng chụp".into());
        }
    }
    let layers = request(json!({"cmd":"layers"}))?;
    for row in layers.as_array().ok_or("Thiếu danh sách lớp phủ")? {
        if row["output"] == target.output
            && row["mapped"] == true
            && (full_output || (row["layer"] != "background" && row["layer"] != "bottom"))
            && overlaps(selected_area, area(row)?)
        {
            return Err("Có thông báo hoặc lớp phủ giao với vùng chụp".into());
        }
    }
    Ok(Region {
        output: output_area,
        target: selected_area,
        scale,
    })
}

fn pixel_bounds(region: &Region, width: u32, height: u32) -> Result<(u32, u32, u32, u32)> {
    if !inside(region.target, region.output) {
        return Err("Vùng chụp nằm ngoài output".into());
    }
    let sx = f64::from(width) / f64::from(region.output.width);
    let sy = f64::from(height) / f64::from(region.output.height);
    if (f64::from(width) - f64::from(region.output.width) * region.scale).abs() > 3.
        || (f64::from(height) - f64::from(region.output.height) * region.scale).abs() > 3.
    {
        return Err("Kích thước thật của ảnh không khớp tỉ lệ output".into());
    }
    let (left, top, right, bottom) = edges(region.target);
    let ox = i64::from(region.output.x);
    let oy = i64::from(region.output.y);
    // Round inward to keep pixels just outside the approved bounds private.
    let x = ((left - ox) as f64 * sx).ceil() as u32;
    let y = ((top - oy) as f64 * sy).ceil() as u32;
    let right = (((right - ox) as f64 * sx).floor() as u32).min(width);
    let bottom = (((bottom - oy) as f64 * sy).floor() as u32).min(height);
    if right <= x || bottom <= y {
        return Err("Vùng chụp pixel không hợp lệ".into());
    }
    Ok((x, y, right - x, bottom - y))
}

pub(super) fn capture(target: &Window, full_output: bool) -> Result<RgbImage> {
    let region = preflight(target, full_output)?;
    std::thread::sleep(Duration::from_millis(180));
    if preflight(target, full_output)? != region {
        return Err("Vùng chụp đang thay đổi".into());
    }
    let path = tempfile::NamedTempFile::new()?;
    super::output(
        Command::new("grim")
            .args(["-t", "png", "-o", &target.output])
            .arg(path.path()),
        Duration::from_secs(5),
    )?;
    if preflight(target, full_output)? != region {
        return Err("Vùng chụp đã thay đổi trong lúc lấy ảnh".into());
    }
    let mut reader = image::ImageReader::with_format(
        std::io::BufReader::new(path.reopen()?),
        image::ImageFormat::Png,
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?.into_rgb8();
    if full_output {
        pixel_bounds(&region, image.width(), image.height())?;
        return Ok(image);
    }
    let (x, y, width, height) = pixel_bounds(&region, image.width(), image.height())?;
    Ok(image::imageops::crop_imm(&image, x, y, width, height).to_image())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crop_respects_origin_fractional_scale_and_clipping() -> Result<()> {
        let mut region = Region {
            output: Area {
                x: -1536,
                y: 32,
                width: 1536,
                height: 864,
            },
            target: Area {
                x: -1435,
                y: 232,
                width: 900,
                height: 530,
            },
            scale: 1.25,
        };
        assert_eq!(pixel_bounds(&region, 1920, 1080)?, (127, 250, 1124, 662));
        assert!(pixel_bounds(&region, 1536, 864).is_err());
        region.target.x = -700;
        assert!(pixel_bounds(&region, 1920, 1080).is_err());
        Ok(())
    }
}
