use crate::Result;
use chrono::{DateTime, NaiveTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::Path};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub general: General,
    pub telegram: Telegram,
    pub groups: Groups,
    pub campaign: Campaign,
    pub posts: Posts,
    pub schedule: Schedule,
    pub capture: Capture,
    pub ui: Ui,
    pub logging: Logging,
    pub worker: Worker,
    #[serde(default)]
    pub report: Report,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct General {
    pub language: String,
    pub timezone: Tz,
    pub auto_save: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Telegram {
    pub api_id: u32,
    pub profiles_directory: String,
    pub executable: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Groups {
    pub auto_join_after_authorized_import: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Campaign {
    pub groups_per_run: usize,
    pub mode: Mode,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    SamePost,
    DifferentPostPerGroup,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Posts {
    pub default_preset: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub enabled: bool,
    pub times: Vec<NaiveTime>,
    pub missed_run: Missed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missed {
    Skip,
    CatchUp,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub enabled: bool,
    pub mode: CaptureMode,
    pub windows_per_batch: usize,
    pub output_directory: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    DesktopWhenSupported,
    Receipt,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ui {
    pub inspector_width: f32,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Logging {
    pub level: String,
    pub retention_days: i64,
    pub compress_old_logs: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Worker {
    pub background_enabled: bool,
}

pub const EXAMPLE: &str = include_str!("../../config/config.example.toml");

impl Default for Config {
    fn default() -> Self {
        toml::from_str(EXAMPLE).expect("config mẫu hợp lệ")
    }
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        super::report::template(
            &self.report.template,
            &super::report::VARIABLES.map(|key| (key, String::from("0"))),
        )?;
        if self.campaign.groups_per_run == 0
            || self.campaign.groups_per_run > 10_000
            || self.capture.windows_per_batch == 0
            || self.capture.windows_per_batch > 20
            || !(200.0..=900.0).contains(&self.ui.inspector_width)
            || self.schedule.times.is_empty()
            || self.schedule.times.len() > 48
            || self.capture.output_directory.trim().is_empty()
            || self.posts.default_preset.trim().is_empty()
            || !matches!(
                self.logging.level.as_str(),
                "debug" | "info" | "warn" | "error"
            )
            || !(1..=3650).contains(&self.logging.retention_days)
        {
            return Err("Giá trị cấu hình ngoài phạm vi cho phép".into());
        }
        Ok(())
    }
    pub fn path(root: &Path) -> std::path::PathBuf {
        root.join("config.toml")
    }
    pub fn load(root: &Path) -> Result<Self> {
        let path = Self::path(root);
        if !path.exists() {
            Self::default().save(root)?;
        }
        let config: Self = toml::from_str(&fs::read_to_string(path)?)
            .map_err(|_| "TOML không hợp lệ hoặc có trường không được hỗ trợ")?;
        config.validate()?;
        Ok(config)
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        self.validate()?;
        atomic(&Self::path(root), toml::to_string_pretty(self)?.as_bytes())
    }
    pub fn local(&self, time: DateTime<Utc>) -> DateTime<Tz> {
        time.with_timezone(&self.general.timezone)
    }
}

pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub enabled: bool,
    pub timing: ReportTiming,
    pub images: ReportImages,
    pub summary: bool,
    pub as_file: bool,
    pub daily_time: NaiveTime,
    pub template: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportTiming {
    AfterCapture,
    AfterRun,
    Daily,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportImages {
    Individual,
    Combined,
    Both,
}

impl Default for Report {
    fn default() -> Self {
        #[derive(Deserialize)]
        struct Section {
            report: Report,
        }
        toml::from_str::<Section>(EXAMPLE)
            .expect("config mẫu có section báo cáo")
            .report
    }
}
