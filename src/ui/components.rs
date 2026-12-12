use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};
use eframe::egui::{self, Color32, RichText};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

pub fn heading(ui: &mut egui::Ui, label: &str) {
    ui.add_space(5.);
    ui.label(RichText::new(label).strong().color(Color32::from_gray(236)));
}

pub fn input(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    )
}

pub fn error(ui: &mut egui::Ui, text: &str) {
    ui.colored_label(Color32::LIGHT_RED, text);
}

pub fn empty(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(Color32::from_gray(18))
        .inner_margin(12)
        .corner_radius(6)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(text);
        });
}

pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, selected: &mut T, options: &[(T, &str)]) {
    ui.horizontal_wrapped(|ui| {
        for &(value, label) in options {
            ui.selectable_value(selected, value, label);
        }
    });
}

pub fn secret(
    ui: &mut egui::Ui,
    text: &mut String,
    reveal: &mut bool,
    id: egui::Id,
    hint: &str,
) -> egui::Response {
    ui.horizontal(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(text)
                .id(id)
                .desired_width((ui.available_width() - 76.).max(70.))
                .password(!*reveal)
                .hint_text(hint),
        );
        if ui.button(if *reveal { "Ẩn" } else { "Hiện" }).clicked() {
            *reveal = !*reveal;
        }
        response
    })
    .inner
}

pub fn stepper(ui: &mut egui::Ui, value: &mut usize, min: usize, max: usize) {
    ui.horizontal(|ui| {
        if ui
            .add_enabled(*value > min, egui::Button::new("−"))
            .clicked()
        {
            *value -= 1;
        }
        ui.add(egui::DragValue::new(value).range(min..=max));
        if ui
            .add_enabled(*value < max, egui::Button::new("+"))
            .clicked()
        {
            *value += 1;
        }
    });
}

pub fn date(ui: &mut egui::Ui, dt: &mut NaiveDate) {
    let (mut day, mut month, mut year) = (dt.day(), dt.month(), dt.year());
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut day).range(1..=31).prefix("Ngày "));
        ui.add(
            egui::DragValue::new(&mut month)
                .range(1..=12)
                .prefix("Tháng "),
        );
        ui.add(
            egui::DragValue::new(&mut year)
                .range(1900..=9999)
                .prefix("Năm "),
        );
    });
    while NaiveDate::from_ymd_opt(year, month, day).is_none() {
        day -= 1;
    }
    *dt = NaiveDate::from_ymd_opt(year, month, day).expect("ngày đã kiểm tra");
}

pub fn time(ui: &mut egui::Ui, value: &mut NaiveTime) {
    let (mut h, mut m) = (value.hour(), value.minute());
    ui.add(egui::DragValue::new(&mut h).range(0..=23).prefix("Giờ "));
    ui.add(egui::DragValue::new(&mut m).range(0..=59).prefix("Phút "));
    *value = NaiveTime::from_hms_opt(h, m, value.second()).expect("giờ và phút đã kiểm tra");
}

#[derive(Clone, Copy)]
pub enum Pick {
    Profiles,
    Executable,
    CaptureDir,
    Evidence,
    Media,
    TestImages,
    Import,
    GroupImport,
    PresetImport,
    PresetExport,
    HistoryExport,
    ReportDir,
    Backup,
}

impl Pick {
    fn filters(self) -> Option<(&'static str, &'static [&'static str])> {
        match self {
            Self::Media => Some((
                "Ảnh, GIF và video",
                &["png", "jpg", "jpeg", "gif", "mp4", "mov", "webp"],
            )),
            Self::TestImages => Some(("Ảnh", &["png", "jpg", "jpeg"])),
            Self::GroupImport => Some(("Danh sách nhóm TXT", &["txt"])),
            Self::Import => Some(("TXT, JSON, CSV", &["txt", "json", "csv"])),
            Self::PresetImport | Self::PresetExport => Some(("Preset BG_PR3A", &["json"])),
            Self::HistoryExport => Some(("Lịch sử CSV", &["csv"])),
            Self::Evidence => Some(("Ảnh PNG", &["png"])),
            Self::Executable if cfg!(windows) => Some(("Ứng dụng Windows", &["exe"])),
            _ => None,
        }
    }
    pub fn dialog(self, last: Option<&Path>, ctx: &egui::Context) -> mpsc::Receiver<Vec<PathBuf>> {
        let (send, recv) = mpsc::channel();
        let ctx = ctx.clone();
        let last = last.map(Path::to_owned);
        let folder = matches!(
            self,
            Self::Profiles | Self::CaptureDir | Self::ReportDir | Self::Backup
        );
        std::thread::spawn(move || {
            #[cfg(target_os = "linux")]
            let paths = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(async {
                    let mut dialog = rfd::AsyncFileDialog::new().set_title(if folder {
                        "Chọn thư mục · BG_PR3A"
                    } else {
                        "Chọn tệp · BG_PR3A"
                    });
                    if let Some(path) = last.filter(|p| p.is_dir()) {
                        dialog = dialog.set_directory(path);
                    }
                    if let Some((name, extensions)) = self.filters() {
                        dialog = dialog.add_filter(name, extensions);
                    }
                    let handles = if matches!(self, Self::PresetExport | Self::HistoryExport) {
                        dialog
                            .set_file_name(if matches!(self, Self::HistoryExport) {
                                "BG_PR3A-lich-su.csv"
                            } else {
                                "preset.json"
                            })
                            .save_file()
                            .await
                            .into_iter()
                            .collect()
                    } else if folder {
                        dialog.pick_folder().await.into_iter().collect::<Vec<_>>()
                    } else if matches!(self, Self::Media | Self::TestImages) {
                        dialog.pick_files().await.unwrap_or_default()
                    } else {
                        dialog.pick_file().await.into_iter().collect()
                    };
                    handles
                        .into_iter()
                        .map(|file| file.path().to_owned())
                        .collect()
                }),
                Err(_) => Vec::new(),
            };
            #[cfg(not(target_os = "linux"))]
            let paths = {
                let mut dialog = rfd::FileDialog::new().set_title(if folder {
                    "Chọn thư mục · BG_PR3A"
                } else {
                    "Chọn tệp · BG_PR3A"
                });
                if let Some(path) = last.filter(|p| p.is_dir()) {
                    dialog = dialog.set_directory(path);
                }
                if let Some((name, extensions)) = self.filters() {
                    dialog = dialog.add_filter(name, extensions);
                }
                if matches!(self, Self::PresetExport | Self::HistoryExport) {
                    dialog
                        .set_file_name(if matches!(self, Self::HistoryExport) {
                            "BG_PR3A-lich-su.csv"
                        } else {
                            "preset.json"
                        })
                        .save_file()
                        .into_iter()
                        .collect()
                } else if folder {
                    dialog.pick_folder().into_iter().collect()
                } else if matches!(self, Self::Media | Self::TestImages) {
                    dialog.pick_files().unwrap_or_default()
                } else {
                    dialog.pick_file().into_iter().collect()
                }
            };
            let _ = send.send(paths);
            ctx.request_repaint();
        });
        recv
    }
}

pub fn path(ui: &mut egui::Ui, text: &mut String, hint: &str) -> bool {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(text)
                .desired_width((ui.available_width() - 85.).max(60.))
                .hint_text(hint),
        );
        ui.button("Chọn…").clicked()
    })
    .inner
}

pub fn message(ui: &mut egui::Ui, markup: &str) {
    ui.label(message_layout(markup));
}
pub fn message_layout(mut markup: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut active = Vec::new();
    while !markup.is_empty() {
        if let Some(rest) = markup.strip_prefix('<')
            && let Some((tag, tail)) = rest.split_once('>')
        {
            if tag.starts_with('/') {
                active.pop();
            } else {
                active.push(tag.split_ascii_whitespace().next().unwrap_or_default());
            }
            markup = tail;
            continue;
        }
        let end = markup.find('<').unwrap_or(markup.len());
        let (text, tail) = markup.split_at(end);
        let text = text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&amp;", "&");
        let underline = if active.contains(&"a") || active.contains(&"u") {
            egui::Stroke::new(1., Color32::LIGHT_GRAY)
        } else {
            egui::Stroke::NONE
        };
        job.append(
            &text,
            0.,
            egui::TextFormat {
                font_id: egui::FontId::proportional(if active.contains(&"b") { 15. } else { 14. }),
                italics: active.contains(&"i"),
                underline,
                strikethrough: if active.contains(&"s") {
                    egui::Stroke::new(1., Color32::LIGHT_GRAY)
                } else {
                    egui::Stroke::NONE
                },
                color: if active.contains(&"a") {
                    super::bento::ACCENT
                } else {
                    Color32::WHITE
                },
                ..Default::default()
            },
        );
        markup = if end == 0 { &tail[1..] } else { tail };
    }
    job
}
