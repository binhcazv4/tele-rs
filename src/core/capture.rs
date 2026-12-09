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
    let path = folder(root, config, &receipt).join(format!("anh-{id}.png"));
    let (w, h, pixels) = load_png(file)?;
    atomic(&path, &png_bytes(w, h, &pixels)?)?;
    db.execute("INSERT INTO captures VALUES (?,'verified_manual',?,'Người dùng xác nhận đúng bài') ON CONFLICT(intent)
        DO UPDATE SET status=excluded.status,path=excluded.path,detail=excluded.detail",params![id,path.to_string_lossy()])?;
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

pub fn montage(files: &[PathBuf], output: &Path) -> Result<()> {
    if files.is_empty() || files.len() > 20 {
        return Err("Batch ảnh không hợp lệ".into());
    }
    let cols = files.len().min(3);
    let cell_w = 620usize;
    let cell_h = 400usize;
    let width = cols * cell_w;
    let height = files.len().div_ceil(cols) * cell_h;
    let mut pixels = vec![20; width * height * 3];
    for (index, file) in files.iter().enumerate() {
        let (w, h, src) = load_png(file)?;
        let (w, h) = (w as usize, h as usize);
        let scale = ((cell_w - 16) as f64 / w as f64)
            .min((cell_h - 16) as f64 / h as f64)
            .min(1.0);
        let (tw, th) = (
            ((w as f64 * scale) as usize).max(1),
            ((h as f64 * scale) as usize).max(1),
        );
        let base_x = (index % cols) * cell_w + (cell_w - tw) / 2;
        let base_y = (index / cols) * cell_h + (cell_h - th) / 2;
        for y in 0..th {
            for x in 0..tw {
                let from = (y * h / th * w + x * w / tw) * 3;
                let to = ((base_y + y) * width + base_x + x) * 3;
                pixels[to..to + 3].copy_from_slice(&src[from..from + 3]);
            }
        }
    }
    atomic(output, &png_bytes(width as u32, height as u32, &pixels)?)
}
