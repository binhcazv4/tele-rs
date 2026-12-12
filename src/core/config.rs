use crate::Result;
use chrono::{DateTime, NaiveTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::{env, fmt, fs, io::Write, path::Path};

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
    #[serde(default)]
    pub window_management: WindowManagement,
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
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Telegram {
    pub api_id: u32,
    #[serde(default)]
    pub api_hash: String,
    pub profiles_directory: String,
    pub executable: String,
}
impl fmt::Debug for Telegram {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Telegram")
            .field("api_id", &self.api_id)
            .field("api_hash_set", &!self.api_hash.is_empty())
            .field("profiles_directory", &self.profiles_directory)
            .field("executable", &self.executable)
            .finish()
    }
}
impl Telegram {
    pub fn valid_api_hash(hash: &str) -> bool {
        hash.len() == 32 && hash.bytes().all(|c| c.is_ascii_hexdigit())
    }

    pub fn credentials(&self) -> (String, String) {
        let id = env::var("TG_API_ID")
            .ok()
            .filter(|value| value.parse::<i32>().is_ok_and(|id| id > 0))
            .unwrap_or_else(|| self.api_id.to_string());
        let hash = env::var("TG_API_HASH")
            .ok()
            .filter(|value| Self::valid_api_hash(value))
            .unwrap_or_else(|| self.api_hash.clone());
        (id, hash)
    }

    pub fn api_configured(&self) -> bool {
        let (id, hash) = self.credentials();
        id.parse::<i32>().is_ok_and(|id| id > 0) && Self::valid_api_hash(&hash)
    }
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
fn enabled_pools() -> Vec<bool> {
    vec![true; 4]
}
fn pool_weights() -> Vec<u8> {
    vec![2, 3, 1, 1]
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Posts {
    pub default_preset: String,
    #[serde(default)]
    pub daily_ab: bool,
    #[serde(default = "enabled_pools")]
    pub enabled_pools: Vec<bool>,
    #[serde(default = "pool_weights")]
    pub pool_weights: Vec<u8>,
    #[serde(default)]
    pub removed_pools: Vec<usize>,
    #[serde(skip)]
    pub message: Option<String>,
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
#[serde(default, deny_unknown_fields)]
pub struct Capture {
    pub enabled: bool,
    pub mode: CaptureMode,
    pub windows_per_batch: usize,
    pub umbriel_output: String,
    pub full_output: bool,
    pub output_directory: String,
    pub width_px: u32,
    pub height_px: u32,
    pub composite_layout: super::layout::Layout,
    pub composite_gap_px: u32,
    pub composite_background: String,
    pub format: ImageFormat,
    pub save_individual: bool,
    pub save_combined: bool,
    pub auto_open: bool,
    pub close_auto_opened_after_run: bool,
    pub restore_window_geometry: bool,
}
impl Default for Capture {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: CaptureMode::IndividualComposite,
            windows_per_batch: 5,
            umbriel_output: "auto".into(),
            full_output: false,
            output_directory: "screenshots".into(),
            width_px: 900,
            height_px: 700,
            composite_layout: super::layout::Layout::TwoThree,
            composite_gap_px: 0,
            composite_background: "#000000".into(),
            format: ImageFormat::Png,
            save_individual: true,
            save_combined: true,
            auto_open: true,
            close_auto_opened_after_run: false,
            restore_window_geometry: true,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    #[serde(alias = "desktop_when_supported")]
    IndividualComposite,
    ScreenLayout,
    Receipt,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpeg,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowManagement {
    pub auto_arrange: bool,
    pub layout: super::layout::Layout,
    pub monitor: String,
    pub gap_logical_px: u32,
    pub reuse_existing: bool,
    pub custom_layouts: Vec<super::layout::CustomLayout>,
    pub custom_name: String,
    pub umbriel_scrolling: bool,
    pub umbriel_workspace: String,
    pub umbriel_fixed_width: u32,
}
impl Default for WindowManagement {
    fn default() -> Self {
        Self {
            auto_arrange: true,
            layout: super::layout::Layout::Auto,
            monitor: "current".into(),
            gap_logical_px: 6,
            reuse_existing: true,
            custom_layouts: Vec::new(),
            custom_name: String::new(),
            umbriel_scrolling: false,
            umbriel_workspace: "BG_PR3A".into(),
            umbriel_fixed_width: 0,
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ui {
    pub inspector_width: f32,
    #[serde(default)]
    pub tray_enabled: bool,
    #[serde(default)]
    pub manual_steps_expanded: bool,
    #[serde(default = "start_height")]
    pub start_button_height_logical_px: u32,
}
fn start_height() -> u32 {
    40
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
        if !self.telegram.api_hash.is_empty() && !Telegram::valid_api_hash(&self.telegram.api_hash)
        {
            return Err("Telegram API hash cần đúng 32 ký tự hệ 16".into());
        }
        super::report::template(
            &self.report.template,
            &super::report::VARIABLES.map(|key| (key, String::from("0"))),
        )?;
        if self.campaign.groups_per_run == 0
            || self.campaign.groups_per_run > 10_000
            || self.capture.windows_per_batch == 0
            || self.capture.windows_per_batch > 20
            || !(160..=4096).contains(&self.capture.width_px)
            || !(120..=4096).contains(&self.capture.height_px)
            || self.capture.composite_gap_px > 256
            || super::parse_background(&self.capture.composite_background).is_err()
            || self.window_management.gap_logical_px > 100
            || self.window_management.umbriel_fixed_width > 4096
            || self.window_management.umbriel_workspace.trim().is_empty()
            || !(36..=44).contains(&self.ui.start_button_height_logical_px)
            || self.window_management.custom_layouts.iter().any(|item| {
                item.name.trim().is_empty()
                    || item.slots.is_empty()
                    || item.slots.len() > 40
                    || !item.slots.iter().all(|slot| slot.valid())
            })
            || !(200.0..=900.0).contains(&self.ui.inspector_width)
            || self.schedule.times.is_empty()
            || self.schedule.times.len() > 48
            || self.capture.output_directory.trim().is_empty()
            || self.report.output_directory.trim().is_empty()
            || self
                .posts
                .removed_pools
                .iter()
                .any(|&i| i >= self.posts.pool_weights.len())
            || self.posts.pool_weights.len() < 4
            || self.posts.pool_weights.len() != self.posts.enabled_pools.len()
            || self.posts.pool_weights.contains(&0)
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
    pub fn redacted_toml(&self) -> Result<String> {
        let mut display = self.clone();
        if !display.telegram.api_hash.is_empty() {
            display.telegram.api_hash = "[ẩn]".into();
        }
        Ok(toml::to_string_pretty(&display)?)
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
    #[serde(default = "report_dir")]
    pub output_directory: String,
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

fn report_dir() -> String {
    "reports".into()
}

impl Posts {
    pub fn pools(&self) -> Vec<super::MessagePool> {
        (0..self.pool_weights.len())
            .filter(|i| !self.removed_pools.contains(i))
            .map(super::MessagePool::at)
            .collect()
    }
}
