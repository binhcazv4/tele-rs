use crate::{Result, core::Config};
use chrono::{DateTime, NaiveDate, Utc};
use flate2::{Compression, write::GzEncoder};
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::Path,
};

pub fn log(
    root: &Path,
    config: &Config,
    now: DateTime<Utc>,
    level: &str,
    module: &str,
    run: Option<i64>,
    event: &str,
) -> Result<()> {
    let levels = ["debug", "info", "warn", "error"];
    if levels.iter().position(|x| x == &level)
        < levels.iter().position(|x| x == &config.logging.level)
    {
        return Ok(());
    }
    // Callers pass fixed event names and public numeric status, never external strings.
    let safe = event
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' '))
        .take(120)
        .collect::<String>();
    let local = config.local(now);
    let folder = root.join("logs");
    fs::create_dir_all(&folder)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(".lock"))?;
    fs2::FileExt::lock_exclusive(&file)?;
    let path = folder.join(format!("{}.log", local.date_naive()));
    let first = !path.exists();
    let line = serde_json::json!({"timestamp":local.to_rfc3339(),"level":level,"module":module,"run":run,"event":safe});
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(format!("{line}\n").as_bytes())?;
    if first {
        for entry in fs::read_dir(folder)? {
            let p = entry?.path();
            let Some(name) = p.file_name().and_then(|x| x.to_str()) else {
                continue;
            };
            let Some(day) = name
                .get(..10)
                .and_then(|x| NaiveDate::parse_from_str(x, "%Y-%m-%d").ok())
            else {
                continue;
            };
            let age = (local.date_naive() - day).num_days();
            if age >= config.logging.retention_days
                && (name.ends_with(".log") || name.ends_with(".log.gz"))
            {
                fs::remove_file(&p)?;
            } else if age > 0 && config.logging.compress_old_logs && name.ends_with(".log") {
                let mut tmp = tempfile::NamedTempFile::new_in(p.parent().unwrap())?;
                let mut encoder = GzEncoder::new(tmp.as_file_mut(), Compression::fast());
                std::io::copy(&mut fs::File::open(&p)?, &mut encoder)?;
                encoder.finish()?;
                tmp.persist(p.with_extension("log.gz"))?;
                fs::remove_file(&p)?;
            }
        }
    }
    Ok(())
}
pub fn read_logs(root: &Path, day: NaiveDate, filter: &str, limit: usize) -> Result<Vec<String>> {
    let path = root.join("logs").join(format!("{day}.log"));
    let input: Box<dyn BufRead> = if path.is_file() {
        Box::new(BufReader::new(fs::File::open(path)?))
    } else if path.with_extension("log.gz").is_file() {
        Box::new(BufReader::new(flate2::read::GzDecoder::new(
            fs::File::open(path.with_extension("log.gz"))?,
        )))
    } else {
        return Ok(vec![]);
    };
    let mut lines = std::collections::VecDeque::new();
    for line in input.lines() {
        let line = line?;
        if line.contains(filter) {
            lines.push_back(line);
            if lines.len() > limit {
                lines.pop_front();
            }
        }
    }
    Ok(lines.into())
}
