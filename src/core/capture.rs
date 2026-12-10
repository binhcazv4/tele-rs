use crate::{
    Result,
    core::{CaptureMode, Config, atomic, log},
};
use ab_glyph::{Font, FontRef, ScaleFont, point};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Evidence {
    pub run: i64,
    pub peer: i64,
    pub message: i64,
    pub date: DateTime<Utc>,
    pub link: String,
    pub title: String,
}
pub fn evidence(db: &Connection, id: i64) -> Result<Evidence> {
    let (run,peer,message,date,link,title):(i64,i64,i64,String,String,String)=db.query_row(
        "SELECT i.run,i.peer,r.message,r.sent,r.link,COALESCE((SELECT title FROM groups WHERE peer=i.peer),'') FROM publish_results r JOIN publish_intents i ON i.id=r.intent WHERE i.id=?",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)))?;
    Ok(Evidence {
        run,
        peer,
        message,
        date: date.parse()?,
        link,
        title,
    })
}
fn folder(root: &Path, config: &Config, receipt: &Evidence) -> PathBuf {
    root.join(&config.capture.output_directory)
        .join(config.local(receipt.date).date_naive().to_string())
        .join(receipt.run.to_string())
}
pub fn png_bytes(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>> {
    let mut data = vec![];
    {
        let mut encoder = png::Encoder::new(&mut data, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(pixels)?;
    }
    Ok(data)
}
pub fn capture(root: &Path, db: &Connection, config: &Config, id: i64) -> Result<PathBuf> {
    let receipt = evidence(db, id)?;
    let path = folder(root, config, &receipt).join(format!("bien-nhan-{id}.png"));
    let width = 820usize;
    let height = 250usize;
    let mut pixels = vec![22; width * height * 3];
    let font = FontRef::try_from_slice(include_bytes!("../../assets/DejaVuSans.ttf"))?;
    let lines = [
        "BIÊN NHẬN DO APP TẠO".to_owned(),
        format!(
            "Lượt {}  |  Nhóm {}  |  Tin {}",
            receipt.run, receipt.peer, receipt.message
        ),
        format!(
            "Telegram xác nhận lúc {}",
            config.local(receipt.date).format("%d/%m/%Y %H:%M:%S %Z")
        ),
        "Nguồn: metadata phản hồi Telegram".to_owned(),
    ];
    for (row, line) in lines.iter().enumerate() {
        let f = font.as_scaled(if row == 0 { 33.0 } else { 21.0 });
        let mut x = 32.0;
        for c in line.chars() {
            let g = f.glyph_id(c);
            if let Some(outline) = font.outline_glyph(
                g.with_scale_and_position(f.scale(), point(x, 60.0 + row as f32 * 45.0)),
            ) {
                let b = outline.px_bounds();
                outline.draw(|gx, gy, value| {
                    let px = b.min.x as i32 + gx as i32;
                    let py = b.min.y as i32 + gy as i32;
                    if (0..width as i32).contains(&px) && (0..height as i32).contains(&py) {
                        let base = (py as usize * width + px as usize) * 3;
                        let color = if row == 0 {
                            [115, 201, 166]
                        } else {
                            [234, 234, 234]
                        };
                        for (i, c) in color.into_iter().enumerate() {
                            pixels[base + i] = (22.0 + (c as f32 - 22.0) * value) as u8;
                        }
                    }
                });
            }
            x += f.h_advance(g);
        }
    }
    atomic(&path, &png_bytes(width as u32, height as u32, &pixels)?)?;
    let (status, detail) = if config.capture.mode == CaptureMode::Receipt {
        ("receipt", "Biên nhận do app tạo")
    } else {
        (
            "manual_required",
            "Cần gắn ảnh Telegram Desktop đã xác minh",
        )
    };
    db.execute("INSERT INTO captures VALUES (?,?,?,?) ON CONFLICT(intent) DO UPDATE SET status=excluded.status,path=excluded.path,detail=excluded.detail
        WHERE captures.status!='verified_manual'",params![id,status,path.to_string_lossy(),detail])?;
    let _ = log(
        root,
        config,
        Utc::now(),
        "info",
        "capture",
        Some(receipt.run),
        status,
    );
    Ok(path)
}

pub fn load_png(file: &Path) -> Result<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(file)?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    if reader.output_buffer_size() > 64 * 1024 * 1024 {
        return Err("PNG quá lớn".into());
    }
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    let mut pixels = Vec::with_capacity(info.width as usize * info.height as usize * 3);
    for px in buf[..info.buffer_size()].chunks_exact(info.color_type.samples()) {
        let color = match px {
            [g] | [g, _] => [*g, *g, *g],
            [r, g, b] | [r, g, b, _] => [*r, *g, *b],
            _ => return Err("PNG không hợp lệ".into()),
        };
        pixels.extend_from_slice(&color);
    }
    Ok((info.width, info.height, pixels))
}

pub fn attach(
    root: &Path,
    db: &Connection,
    config: &Config,
    id: i64,
    file: &Path,
) -> Result<PathBuf> {
    let receipt = evidence(db, id)?;
    let directory = folder(root, config, &receipt);
    std::fs::create_dir_all(&directory)?;
    let version = tempfile::Builder::new()
        .prefix(&format!("anh-{id}-"))
        .tempdir_in(&directory)?;
    let path = version.path().join("window.png");
    let (w, h, pixels) = load_png(file)?;
    atomic(&path, &png_bytes(w, h, &pixels)?)?;
    let _ = version.keep();
    let tx = db.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO capture_versions(intent,path,previous_status,created)
        SELECT intent,path,status,?2 FROM captures WHERE intent=?1",
        params![id, Utc::now().to_rfc3339()],
    )?;
    tx.execute("INSERT INTO captures VALUES (?,'verified_manual',?,'Người dùng xác nhận đúng bài') ON CONFLICT(intent)
        DO UPDATE SET status=excluded.status,path=excluded.path,detail=excluded.detail",params![id,path.to_string_lossy()])?;
    tx.commit()?;
    let _ = log(
        root,
        config,
        Utc::now(),
        "info",
        "capture",
        Some(receipt.run),
        "verified_manual",
    );
    Ok(path)
}

pub fn parse_background(value: &str) -> Result<[u8; 3]> {
    let hex = value
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.is_ascii())
        .ok_or("Màu phải có dạng #RRGGBB")?;
    Ok([
        u8::from_str_radix(&hex[..2], 16)?,
        u8::from_str_radix(&hex[2..4], 16)?,
        u8::from_str_radix(&hex[4..], 16)?,
    ])
}

#[derive(Debug, serde::Serialize)]
pub struct Placement {
    pub intent: i64,
    pub source: PathBuf,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, serde::Serialize)]
pub struct Composite {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub layout: super::layout::Layout,
    pub gap_px: u32,
    pub created: DateTime<Utc>,
    pub sources: Vec<Placement>,
}

pub fn compose(
    files: &[(i64, PathBuf)],
    output: &Path,
    config: &super::Capture,
) -> Result<Composite> {
    use super::layout::Layout;
    if files.is_empty()
        || files.len() > 20
        || matches!(
            config.composite_layout,
            Layout::MainSecondary | Layout::Cascade | Layout::Custom
        )
    {
        return Err("Số ảnh hoặc bố cục ảnh ghép không hợp lệ".into());
    }
    let sizes: Vec<_> = files
        .iter()
        .map(|(_, path)| {
            let dimensions = image::ImageReader::open(path)?
                .with_guessed_format()?
                .into_dimensions()?;
            if dimensions.0 == 0
                || dimensions.1 == 0
                || u64::from(dimensions.0) * u64::from(dimensions.1) > 16_777_216
            {
                return Err("Ảnh nguồn vượt giới hạn pixel".into());
            }
            Ok(dimensions)
        })
        .collect::<Result<_>>()?;
    let gap = config.composite_gap_px;
    let canvas = config.composite_layout.rows(files.len());
    let mut rows = Vec::new();
    let mut start = 0;
    for count in canvas {
        let end = start + count;
        let (w, h) = sizes[start..end]
            .iter()
            .fold((0, 0), |(w, h), &(sw, sh)| (w + sw, h.max(sh)));
        rows.push((start, end, w + gap * (count.saturating_sub(1) as u32), h));
        start = end;
    }
    let width = rows.iter().map(|r| r.2).max().unwrap_or(0);
    let height =
        rows.iter().map(|r| r.3).sum::<u32>() + gap * (rows.len().saturating_sub(1) as u32);
    if u64::from(width) * u64::from(height) > 32_000_000 {
        return Err("Ảnh ghép vượt 32 triệu pixel, cần giảm batch".into());
    }
    let mut pixels = image::RgbImage::from_pixel(
        width,
        height,
        image::Rgb(parse_background(&config.composite_background)?),
    );
    let mut placements = Vec::new();
    let mut y = 0;
    for (start, end, w, h) in rows {
        let mut x = (width - w) / 2;
        for index in start..end {
            let (intent, path) = &files[index];
            let (sw, sh) = sizes[index];
            let sy = y + (h - sh) / 2;
            let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(sw);
            limits.max_image_height = Some(sh);
            limits.max_alloc = Some(80 * 1024 * 1024);
            reader.limits(limits);
            let source = reader.decode()?.into_rgb8();
            if source.dimensions() != (sw, sh) {
                return Err("Ảnh nguồn vừa thay đổi kích thước".into());
            }
            image::imageops::overlay(&mut pixels, &source, i64::from(x), i64::from(sy));
            placements.push(Placement {
                intent: *intent,
                source: path.clone(),
                x,
                y: sy,
                width: sw,
                height: sh,
            });
            x += sw + gap;
        }
        y += h + gap;
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    let format = if config.format == super::ImageFormat::Png {
        image::ImageFormat::Png
    } else {
        image::ImageFormat::Jpeg
    };
    pixels.write_to(&mut bytes, format)?;
    atomic(output, &bytes.into_inner())?;
    let composite = Composite {
        path: output.to_owned(),
        width,
        height,
        layout: config.composite_layout,
        gap_px: gap,
        created: Utc::now(),
        sources: placements,
    };
    atomic(
        &output.with_extension("json"),
        &serde_json::to_vec_pretty(&composite)?,
    )?;
    Ok(composite)
}
