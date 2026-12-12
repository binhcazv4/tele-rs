mod bento;
mod components;
mod composer;
mod dashboard;
mod lists;
mod paste;
mod service;
mod tray;

use crate::{
    Result,
    core::{self, Config, PostData, report, scheduler},
    database as db, platform,
};
use bento::{MODULES, Metric};
use chrono::{NaiveDate, Utc};
use components::Pick;
use dashboard::Dashboard;
use eframe::egui::{self, Color32, RichText};
use lists::OrderChange;
use rusqlite::{Connection, params};
use serde_json::Value;
use service::{Reply, Task};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

pub fn launch(root: PathBuf) -> Result<()> {
    let _instance = platform::gui_instance(&root)?;
    let config = Config::load(&root)?;
    let db = db::connect(&root)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1080., 690.])
            .with_min_inner_size([560., 460.])
            .with_app_id("bg_pr3a")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!(
                "../../assets/bg_pr3a-window.png"
            ))?)
            .with_active(false),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "BG_PR3A",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, root, config, db)))),
    )
    .map_err(|e| e.to_string().into())
}

#[derive(Clone, PartialEq, serde::Deserialize, serde::Serialize)]
struct UiState {
    module: usize,
    inspector: bool,
    filter: usize,
    group_query: String,
    sort_by_name: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            module: 1,
            inspector: true,
            filter: 0,
            group_query: String::new(),
            sort_by_name: false,
        }
    }
}

struct App {
    tray: Option<tray::Tray>,
    picker: Option<(Pick, Receiver<Vec<PathBuf>>)>,
    picker_dir: Option<PathBuf>,
    reveal_hash: bool,
    palette: Option<String>,
    diagnostics: Option<String>,
    post_search: String,
    composer: composer::Editor,
    template_editor: composer::Editor,
    draft_snapshot: String,
    message_tab: Option<core::MessagePool>,
    tab_drafts: std::collections::HashMap<Option<usize>, (Option<i64>, PostData)>,
    capture_filter: String,
    level_filter: usize,
    root: PathBuf,
    db: Connection,
    cfg: Config,
    saved: String,
    last_config_change: Option<Instant>,
    node: Option<usize>,
    inspector: bool,
    logs: bool,
    note: String,
    input: String,
    clipboard: Option<arboard::Clipboard>,
    checking_groups: bool,
    membership_running: bool,
    membership_error: Option<String>,
    group_import_summary: Option<String>,
    account: Option<i64>,
    profiles: Vec<core::Profile>,
    profiles_dir: String,
    query: String,
    filter: usize,
    reverse: bool,
    group: Option<i64>,
    group_notes: String,
    groups_marked: std::collections::BTreeSet<i64>,
    delete: bool,
    post_id: Option<i64>,
    post: PostData,
    import: String,
    preset_id: String,
    preset_title: String,
    preset_body: String,
    review: Option<core::daily::Review>,
    starting: bool,
    metrics: Dashboard,
    refreshed: Option<Instant>,
    reorder_undo: Vec<OrderChange>,
    reorder_redo: Vec<OrderChange>,
    accounts_marked: std::collections::BTreeSet<i64>,
    selection_anchor: Option<(db::List, i64)>,
    api_open: bool,
    desktop_monitors: Vec<platform::desktop::Monitor>,
    manual_run: Option<i64>,
    close_desktop_confirm: bool,
    desktop_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    desktop_count: (usize, usize),
    desktop_phase: String,
    desktop_issue: Option<String>,
    desktop_manage_pending: bool,
    desktop_arrange_only: bool,
    desktop_retry_targets: Vec<i64>,
    desktop_statuses: Vec<platform::desktop::Status>,
    test_account: Option<i64>,
    test_link: String,
    test_images: Vec<PathBuf>,
    test_note: String,
    test_confirm: bool,
    test_capture: Option<core::independent::Captured>,
    saved_ui: UiState,
    new_cycle: bool,
    schedule_new_cycle: bool,
    schedule_mode: usize,
    schedule_date: NaiveDate,
    schedule_days: [bool; 7],
    schedule_times: Vec<chrono::NaiveTime>,
    capture_id: i64,
    capture_path: String,
    capture_checked: bool,
    report_link: String,
    report_allowed: bool,
    qr: Option<Value>,
    password: String,
    test_allowed: bool,
    report_preview: bool,
    log_search: String,
    history_day: String,
    history_run: String,
    history_peer: Option<i64>,
    queue_scroll: Option<(i64, Option<i64>, bool)>,
    export_rows: Vec<report::Published>,
    reconcile_intent: i64,
    reconcile_message: i64,
    log_selected: std::collections::BTreeSet<i64>,
    selected_report: Option<report::SelectedReport>,
    day: String,
    log_filter: String,
    log_tail: bool,
    tx: Sender<Task>,
    rx: Receiver<Reply>,
    avatars: std::collections::BTreeMap<String, Option<egui::TextureHandle>>,
    avatar_request: Sender<String>,
    avatar_result: Receiver<(String, Option<egui::ColorImage>)>,
    pending_avatars: std::collections::BTreeSet<String>,
}
impl App {
    fn new(cc: &eframe::CreationContext<'_>, root: PathBuf, cfg: Config, db: Connection) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.animation_time = 0.;
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::BLACK;
        style.visuals.extreme_bg_color = Color32::from_gray(21);
        style.visuals.faint_bg_color = Color32::from_gray(20);
        style.visuals.widgets.inactive.bg_fill = Color32::from_gray(25);
        style.visuals.widgets.inactive.weak_bg_fill = Color32::from_gray(25);
        style.visuals.widgets.hovered.bg_fill = Color32::from_gray(38);
        style.visuals.widgets.hovered.weak_bg_fill = Color32::from_gray(38);
        style.visuals.widgets.active.bg_fill = Color32::from_gray(46);
        style.visuals.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1., Color32::from_gray(48));
        style.spacing.item_spacing = egui::vec2(9., 8.);
        style.spacing.button_padding = egui::vec2(10., 5.);
        style.spacing.interact_size.y = 26.;
        for visuals in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            visuals.corner_radius = egui::CornerRadius::same(5);
        }
        for (widget, width) in [
            (&mut style.visuals.widgets.inactive, 1.5),
            (&mut style.visuals.widgets.hovered, 2.),
            (&mut style.visuals.widgets.active, 2.),
            (&mut style.visuals.widgets.noninteractive, 1.5),
        ] {
            widget.bg_stroke = egui::Stroke::new(width, bento::BORDER);
        }
        style.visuals.override_text_color = Some(Color32::from_gray(242));
        style.visuals.selection.bg_fill = Color32::from_rgb(45, 105, 86);
        cc.egui_ctx.set_style(style);
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "DejaVu".into(),
            std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
                "../../assets/DejaVuSans.ttf"
            ))),
        );
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "DejaVu".into());
        cc.egui_ctx.set_fonts(fonts);
        let (tx, rx) = service::start(root.clone(), cc.egui_ctx.clone());
        let today = cfg.local(Utc::now()).date_naive();
        let picker_dir = fs::read_to_string(root.join("picker-dir"))
            .ok()
            .map(PathBuf::from);
        let draft: PostData = fs::read(root.join("draft.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let (avatar_request, requests) = std::sync::mpsc::channel::<String>();
        let (reply, avatar_result) = std::sync::mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            while let Ok(path) = requests.recv() {
                let pixels = (|| {
                    if fs::metadata(&path).ok()?.len() > 32 * 1024 * 1024 {
                        return None;
                    }
                    let path = Path::new(&path);
                    let test = path.file_name().is_some_and(|name| name == "window.png")
                        && path.components().any(|part| part.as_os_str() == "captures");
                    let limit = if test { 720 } else { 96 };
                    let image = image::open(path).ok()?.thumbnail(limit, limit).into_rgba8();
                    Some(egui::ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.as_raw(),
                    ))
                })();
                if reply.send((path, pixels)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        let day = today.to_string();
        if !cfg.telegram.profiles_directory.is_empty() {
            let _ = tx.send(Task::Scan(PathBuf::from(&cfg.telegram.profiles_directory)));
        }
        let saved_ui: UiState = fs::read(root.join("ui-state.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let approved_schedule = scheduler::active(&db).ok().flatten();
        let mut schedule_days = [true, true, true, true, true, false, false];
        let (schedule_mode, schedule_date) = match approved_schedule.as_ref().map(|s| &s.kind) {
            Some(scheduler::ScheduleKind::OneShot { date }) => (0, *date),
            Some(scheduler::ScheduleKind::DaysOfWeek { days }) => {
                schedule_days = std::array::from_fn(|i| days.contains(&(i as u32 + 1)));
                (2, today)
            }
            _ => (1, today),
        };
        Self {
            tray: None,
            picker: None,
            picker_dir,
            reveal_hash: false,
            palette: None,
            diagnostics: None,
            post_search: String::new(),
            capture_filter: String::new(),
            level_filter: 0,
            saved: toml::to_string(&cfg).unwrap_or_default(),
            profiles_dir: cfg.telegram.profiles_directory.clone(),
            checking_groups: false,
            membership_running: false,
            membership_error: None,
            group_import_summary: None,
            schedule_times: cfg.schedule.times.clone(),
            root,
            db,
            cfg,
            last_config_change: None,
            node: Some(saved_ui.module.min(MODULES.len() - 1)),
            inspector: false,
            logs: false,
            note: String::new(),
            input: String::new(),
            clipboard: arboard::Clipboard::new().ok(),
            account: None,
            profiles: vec![],
            query: saved_ui.group_query.clone(),
            filter: saved_ui.filter.min(10),
            reverse: saved_ui.sort_by_name,
            group: None,
            group_notes: String::new(),
            groups_marked: Default::default(),
            delete: false,
            post_id: None,
            draft_snapshot: serde_json::to_string(&draft).unwrap_or_default(),
            composer: Default::default(),
            template_editor: Default::default(),
            message_tab: Some(draft.pool.unwrap_or(core::MessagePool::A)),
            tab_drafts: Default::default(),
            post: draft,
            import: String::new(),
            preset_id: String::new(),
            preset_title: String::new(),
            preset_body: String::new(),
            review: None,
            starting: false,
            metrics: Dashboard::default(),
            refreshed: None,
            reorder_undo: Vec::new(),
            reorder_redo: Vec::new(),
            accounts_marked: Default::default(),
            selection_anchor: None,
            api_open: false,
            desktop_monitors: Vec::new(),
            manual_run: None,
            close_desktop_confirm: false,
            desktop_cancel: None,
            desktop_count: (0, 0),
            desktop_phase: String::new(),
            desktop_issue: None,
            desktop_manage_pending: false,
            desktop_arrange_only: false,
            desktop_retry_targets: Vec::new(),
            desktop_statuses: Vec::new(),
            test_account: None,
            test_link: String::new(),
            test_images: Vec::new(),
            test_note: String::new(),
            test_confirm: false,
            test_capture: None,
            saved_ui,
            new_cycle: false,
            schedule_mode,
            schedule_date,
            schedule_days,
            schedule_new_cycle: approved_schedule.is_some_and(|s| s.new_cycle),
            capture_id: 0,
            capture_path: String::new(),
            capture_checked: false,
            report_link: String::new(),
            report_allowed: false,
            qr: None,
            password: String::new(),
            test_allowed: false,
            report_preview: false,
            log_search: String::new(),
            history_day: String::new(),
            history_run: String::new(),
            history_peer: None,
            queue_scroll: None,
            export_rows: Vec::new(),
            reconcile_intent: 0,
            reconcile_message: 0,
            log_selected: Default::default(),
            selected_report: None,
            day,
            log_filter: String::new(),
            log_tail: false,
            tx,
            rx,
            avatars: Default::default(),
            avatar_request,
            avatar_result,
            pending_avatars: Default::default(),
        }
    }
    fn outcome<T>(&mut self, result: Result<T>, success: &str) -> Option<T> {
        match result {
            Ok(v) => {
                self.note = success.into();
                Some(v)
            }
            Err(e) => {
                self.note = e.to_string();
                None
            }
        }
    }
    fn task(&mut self, task: Task) {
        self.note = if self.tx.send(task).is_ok() {
            "Đang xử lý…"
        } else {
            "Worker điều khiển đã đóng"
        }
        .into();
    }
    fn paste(&mut self) -> Option<String> {
        self.clipboard
            .as_mut()
            .and_then(|c| c.get_text().ok())
            .or_else(|| {
                self.note = "Clipboard không khả dụng. Có thể dùng Ctrl+V.".into();
                None
            })
    }
    fn select(&mut self, module: usize) {
        self.node = Some(module);
        self.inspector = true;
    }

    fn save_pending(&mut self) -> bool {
        if toml::to_string(&self.cfg).is_ok_and(|current| current != self.saved) {
            self.save_config();
        }
        toml::to_string(&self.cfg).is_ok_and(|current| current == self.saved)
    }

    fn preview(&mut self) {
        self.select(5);
        self.review = None;
        if self.save_pending() {
            self.task(Task::Preview(self.cfg.posts.message.clone()));
        }
    }
    fn reload(&mut self) {
        if let Some(cfg) = self.outcome(Config::load(&self.root), "Đã nạp cấu hình") {
            self.saved = toml::to_string(&cfg).unwrap_or_default();
            self.profiles_dir = cfg.telegram.profiles_directory.clone();
            self.schedule_times = cfg.schedule.times.clone();
            self.cfg = cfg;
            self.refreshed = None;
            let _ = self.tx.send(Task::ConfigChanged);
            self.last_config_change = None;
        }
    }
    fn save_config(&mut self) {
        if self.cfg.report.enabled
            && (report::identity(&self.db).ok().flatten().is_none()
                || report::target(&self.db).ok().flatten().is_none())
        {
            self.note = "Cần tài khoản và nhóm nhận hợp lệ trước khi bật báo cáo".into();
            self.cfg.report.enabled = false;
        }
        let result = self.cfg.save(&self.root);
        if self.outcome(result, "Đã lưu cấu hình").is_some() {
            self.refreshed = None;
            let _ = self.tx.send(Task::ConfigChanged);
            self.saved = toml::to_string(&self.cfg).unwrap_or_default();
        }
        self.last_config_change = None;
    }
    fn avatar(&mut self, ui: &mut egui::Ui, file: &str) {
        if file.is_empty() {
            return;
        }
        if let Some(Some(texture)) = self.avatars.get(file) {
            ui.image((texture.id(), egui::vec2(34., 34.)));
        } else if !self.avatars.contains_key(file)
            && self.pending_avatars.len() < 64
            && self.pending_avatars.insert(file.to_owned())
        {
            let _ = self.avatar_request.send(file.to_owned());
        }
    }
    fn launch_desktop(&mut self, account: Option<i64>) {
        self.launch_desktop_ids(account.into_iter().collect());
    }

    fn launch_desktop_ids(&mut self, selected: Vec<i64>) {
        self.start_desktop(selected, false);
    }

    fn start_desktop(&mut self, selected: Vec<i64>, arrange_only: bool) {
        if self.desktop_cancel.is_none() && !self.desktop_manage_pending && self.save_pending() {
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            if self
                .tx
                .send(Task::Desktop(
                    selected.clone(),
                    cancel.clone(),
                    arrange_only,
                ))
                .is_ok()
            {
                self.desktop_cancel = Some(cancel);
                self.desktop_statuses.clear();
                self.desktop_count = (0, 0);
                self.desktop_issue = None;
                self.desktop_arrange_only = arrange_only;
                self.desktop_retry_targets = if arrange_only { selected } else { Vec::new() };
                self.desktop_phase = if arrange_only {
                    "Đang đợi cửa sổ".into()
                } else {
                    "Đang mở tiến trình".into()
                };
                self.note = "Đang mở profile Telegram Desktop…".into();
            }
        }
    }

    fn desktop_actions(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.desktop_cancel.is_none() && !self.desktop_manage_pending,
                    egui::Button::new("Mở tất cả"),
                )
                .clicked()
            {
                self.launch_desktop(None);
            }
            if ui
                .add_enabled(
                    (self.desktop_cancel.is_none() && !self.desktop_manage_pending)
                        && (self.account.is_some() || !self.accounts_marked.is_empty()),
                    egui::Button::new("Mở đã chọn"),
                )
                .clicked()
            {
                let selected = if self.accounts_marked.is_empty() {
                    self.account.into_iter().collect()
                } else {
                    self.accounts_marked.iter().copied().collect()
                };
                self.launch_desktop_ids(selected);
            }
            if let Some(cancel) = &self.desktop_cancel
                && self.desktop_phase != "Đang sắp xếp cửa sổ"
                && ui.small_button("Hủy phần đang chờ").clicked()
            {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        });
        let enabled = crate::platform::desktop::capability() != "manual"
            && (self.desktop_cancel.is_none() && !self.desktop_manage_pending);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(enabled, egui::Button::new("Sắp xếp"))
                .clicked()
                && self.save_pending()
            {
                self.manage_desktop(platform::desktop::Operation::Arrange);
            }
            if ui
                .add_enabled(enabled, egui::Button::new("Đóng tất cả"))
                .clicked()
            {
                self.close_desktop_confirm = !self.close_desktop_confirm;
            }
        });
        if self.close_desktop_confirm {
            ui.label("Gửi yêu cầu đóng đến các cửa sổ đã nhận diện, kể cả profile đã tắt.");
            if ui
                .add_enabled(enabled, egui::Button::new("Xác nhận đóng"))
                .clicked()
            {
                self.close_desktop_confirm = false;
                self.manage_desktop(platform::desktop::Operation::Close);
            }
        }
        if self.desktop_cancel.is_some() || self.desktop_manage_pending || self.desktop_count.1 > 0
        {
            ui.label(format!(
                "{} · {}/{}",
                self.desktop_phase, self.desktop_count.0, self.desktop_count.1
            ));
        }
        if let Some(issue) = &self.desktop_issue {
            components::error(ui, issue);
            if self.desktop_cancel.is_none()
                && !self.desktop_manage_pending
                && !self.desktop_retry_targets.is_empty()
                && ui.small_button("Thử lại các profile này").clicked()
            {
                self.start_desktop(
                    self.desktop_retry_targets.clone(),
                    self.desktop_arrange_only,
                );
            }
        }
        for item in &self.desktop_statuses {
            ui.label(format!("{} · {}", item.name, item.detail));
        }
    }

    fn manage_desktop(&mut self, operation: platform::desktop::Operation) {
        if self
            .tx
            .send(Task::ManageDesktop(Vec::new(), operation))
            .is_ok()
        {
            self.desktop_manage_pending = true;
            self.desktop_statuses.clear();
            self.desktop_retry_targets.clear();
            self.desktop_issue = None;
            self.desktop_count = (0, 0);
            self.desktop_phase = if operation == platform::desktop::Operation::Arrange {
                "Đang sắp xếp cửa sổ".into()
            } else {
                "Đang đóng cửa sổ".into()
            };
        }
    }

    fn layout_picker(&mut self, ui: &mut egui::Ui) {
        use core::layout::{self, Layout};
        ui.collapsing("Bố cục cửa sổ", |ui| {
            let wm = &mut self.cfg.window_management;
            let count = db::accounts(&self.db)
                .map(|accounts| accounts.iter().filter(|a| a.enabled).count())
                .unwrap_or(0)
                .min(40);
            let scrolling = if cfg!(target_os = "linux") {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut wm.umbriel_scrolling, false, "Floating");
                    ui.selectable_value(&mut wm.umbriel_scrolling, true, "Scrolling");
                });
                wm.umbriel_scrolling
            } else {
                false
            };
            if scrolling {
                ui.label("Cột ngang · Workspace riêng");
                components::input(ui, &mut wm.umbriel_workspace, "Tên workspace");
                ui.add(
                    egui::DragValue::new(&mut wm.umbriel_fixed_width)
                        .range(0..=4096)
                        .suffix(" px logical"),
                );
                ui.label("0 là chia theo viewport. Chiều rộng cố định có thể cuộn ngang.");
            }
            if !scrolling {
                egui::ComboBox::from_id_salt("desktop-layout")
                    .selected_text(format!("{:?}", wm.layout))
                    .show_ui(ui, |ui| {
                        for (layout, label) in [
                            (Layout::Auto, "Tự động"),
                            (Layout::TwoThree, "2 trên · 3 dưới"),
                            (Layout::ThreeTwo, "3 trên · 2 dưới"),
                            (Layout::Grid, "Lưới"),
                            (Layout::Horizontal, "Hàng ngang"),
                            (Layout::Vertical, "Hàng dọc"),
                            (Layout::MainSecondary, "Chính và phụ"),
                            (Layout::Cascade, "Xếp lớp"),
                            (Layout::Custom, "Tự chọn"),
                        ] {
                            ui.selectable_value(&mut wm.layout, layout, label);
                        }
                    });
            }
            ui.checkbox(&mut wm.auto_arrange, "Tự sắp xếp khi mở tất cả");
            ui.add(
                egui::DragValue::new(&mut wm.gap_logical_px)
                    .range(0..=100)
                    .prefix("Khoảng cách "),
            );
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("desktop-monitor")
                    .selected_text(&wm.monitor)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut wm.monitor, "current".into(), "Màn hình hiện tại");
                        for monitor in &self.desktop_monitors {
                            ui.selectable_value(
                                &mut wm.monitor,
                                monitor.name.clone(),
                                format!(
                                    "{} · {}×{}",
                                    monitor.name, monitor.area.width, monitor.area.height
                                ),
                            );
                        }
                    });
                if ui.small_button("Lấy danh sách màn hình").clicked() {
                    let _ = self.tx.send(Task::MonitorList);
                }
            });
            if !scrolling
                && wm.layout == Layout::Custom
                && count > 0
                && ui.button("Tạo bố cục từ lưới").clicked()
                && let Ok(slots) = layout::slots(Layout::Grid, count, &[])
            {
                wm.custom_name = "Bố cục cá nhân".into();
                wm.custom_layouts
                    .retain(|preset| preset.name != wm.custom_name);
                wm.custom_layouts.push(layout::CustomLayout {
                    name: wm.custom_name.clone(),
                    slots,
                });
            }
            let selected = wm
                .custom_layouts
                .iter_mut()
                .find(|x| x.name == wm.custom_name);
            let mut slots = layout::slots(
                if scrolling {
                    Layout::Horizontal
                } else {
                    wm.layout
                },
                count,
                selected.as_ref().map_or(&[][..], |x| x.slots.as_slice()),
            )
            .unwrap_or_default();
            let (rect, _) = ui
                .allocate_exact_size(egui::vec2(ui.available_width(), 130.), egui::Sense::hover());
            ui.painter().rect_stroke(
                rect,
                3.,
                egui::Stroke::new(1.5, bento::BORDER),
                egui::StrokeKind::Inside,
            );
            for (index, slot) in slots.iter_mut().enumerate() {
                let cell = egui::Rect::from_min_size(
                    rect.min + egui::vec2(slot.x * rect.width(), slot.y * rect.height()),
                    egui::vec2(slot.w * rect.width(), slot.h * rect.height()),
                )
                .shrink(2.);
                ui.painter().rect_filled(cell, 3., bento::BORDER);
                ui.painter().text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    index + 1,
                    egui::FontId::proportional(11.),
                    bento::ACCENT,
                );
                if !scrolling && wm.layout == Layout::Custom {
                    let corner = egui::Rect::from_min_size(
                        cell.max - egui::vec2(11., 11.),
                        egui::vec2(11., 11.),
                    );
                    ui.painter().rect_filled(corner, 2., bento::ACCENT);
                    let movement = ui.interact(
                        cell,
                        ui.id().with(("move-slot", index)),
                        egui::Sense::drag(),
                    );
                    let resize = ui.interact(
                        corner,
                        ui.id().with(("resize-slot", index)),
                        egui::Sense::drag(),
                    );
                    if resize.dragged() {
                        let delta = resize.drag_motion();
                        slot.w = (slot.w + delta.x / rect.width()).clamp(0.06, 1. - slot.x);
                        slot.h = (slot.h + delta.y / rect.height()).clamp(0.06, 1. - slot.y);
                    } else if movement.dragged() {
                        let delta = movement.drag_motion();
                        slot.x = (slot.x + delta.x / rect.width()).clamp(0., 1. - slot.w);
                        slot.y = (slot.y + delta.y / rect.height()).clamp(0., 1. - slot.h);
                    }
                }
            }
            if !scrolling
                && wm.layout == Layout::Custom
                && let Some(preset) = selected
                && preset.slots.len() == slots.len()
            {
                preset.slots = slots;
            }
        });
    }

    fn capture_test_ui(&mut self, ui: &mut egui::Ui) {
        let accounts = db::accounts(&self.db).unwrap_or_default();
        egui::ComboBox::from_id_salt("test-capture-account")
            .selected_text(
                accounts
                    .iter()
                    .find(|a| Some(a.id) == self.test_account)
                    .map_or("Chọn profile nguồn", |a| a.title.as_str()),
            )
            .show_ui(ui, |ui| {
                for account in accounts.iter().filter(|a| a.enabled) {
                    if ui
                        .selectable_value(&mut self.test_account, Some(account.id), &account.title)
                        .changed()
                    {
                        self.test_capture = None;
                    }
                }
            });
        if components::input(ui, &mut self.test_link, "Link tin nhắn Telegram đã có").changed()
        {
            self.test_capture = None;
        }
        ui.horizontal_wrapped(|ui| {
            let enabled = self.test_account.is_some() && !self.test_link.trim().is_empty();
            for (label, confirmed) in [
                ("Mở bài trong Desktop", false),
                ("Chụp cửa sổ đã đối chiếu", true),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked()
                    && let Some(account) = self.test_account
                    && self.save_pending()
                {
                    self.test_capture = None;
                    self.task(Task::CaptureTest(
                        account,
                        self.test_link.clone(),
                        confirmed,
                    ));
                }
            }
        });
        ui.label(format!("Backend · {}", platform::desktop::capability()));
        if let Some(result) = self.test_capture.clone() {
            ui.label(format!(
                "{} × {} · {} byte · {}",
                result.width, result.height, result.bytes, result.time
            ));
            let path = result.path.to_string_lossy().into_owned();
            if let Some(Some(texture)) = self.avatars.get(&path) {
                let dimensions = texture.size_vec2();
                let width = dimensions.x.min(ui.available_width());
                ui.image((texture.id(), dimensions * (width / dimensions.x)));
            } else {
                self.avatar(ui, &path);
            }
            if ui.small_button("Mở PNG đã chụp").clicked() {
                self.outcome(platform::open(&result.path), "Đã mở ảnh thử");
            }
        }
    }

    fn report_test_ui(&mut self, ui: &mut egui::Ui) {
        let target = report::target(&self.db).ok().flatten();
        ui.label(
            target
                .as_ref()
                .and_then(|value| value["title"].as_str())
                .unwrap_or("Chưa chọn nhóm nhận"),
        );
        components::input(ui, &mut self.test_note, "Nội dung thử tùy chọn");
        if ui.button("Chọn ảnh thử…").clicked() {
            self.pick(Pick::TestImages, ui.ctx());
        }
        if !self.test_images.is_empty() {
            ui.label(format!("{} ảnh đã chọn", self.test_images.len()));
            if ui.small_button("Bỏ ảnh").clicked() {
                self.test_images.clear();
            }
        }
        ui.checkbox(
            &mut self.test_confirm,
            "Tôi xác nhận gửi tin [TEST] đến nhóm báo cáo trên",
        );
        let enabled = self.test_confirm && target.is_some();
        if ui
            .add_enabled(enabled, egui::Button::new("Test báo cáo"))
            .clicked()
            && self.save_pending()
        {
            self.test_confirm = false;
            self.task(Task::TestReport(
                self.test_images.clone(),
                self.test_note.clone(),
            ));
        }
        if ui
            .add_enabled(
                enabled && self.test_capture.is_some(),
                egui::Button::new("Test chụp + báo cáo"),
            )
            .clicked()
            && self.save_pending()
            && let Some(capture) = &self.test_capture
        {
            self.test_confirm = false;
            self.task(Task::TestReport(
                vec![capture.path.clone()],
                self.test_note.clone(),
            ));
        }
    }

    fn accounts(&mut self, ui: &mut egui::Ui) {
        components::heading(ui, "Tài khoản gửi");
        if components::path(ui, &mut self.profiles_dir, "Thư mục cha chứa profile") {
            self.pick(Pick::Profiles, ui.ctx());
        }
        if ui.button("Quét / làm mới profile").clicked() {
            self.scan_profiles();
        }
        self.desktop_actions(ui);
        components::heading(ui, "Bố trí cửa sổ");
        self.layout_picker(ui);
        egui::CollapsingHeader::new("Nâng cao · API và Telegram Desktop")
            .open(self.api_open.then_some(true))
            .show(ui, |ui| {
                self.api_open = false;
                ui.label(RichText::new("API Telegram").strong());
                ui.horizontal(|ui| {
                    ui.label("API ID");
                    ui.add(
                        egui::DragValue::new(&mut self.cfg.telegram.api_id)
                            .range(0..=i32::MAX as u32),
                    );
                });
                ui.label("API hash");
                components::secret(
                    ui,
                    &mut self.cfg.telegram.api_hash,
                    &mut self.reveal_hash,
                    egui::Id::new("telegram-api-hash"),
                    "32 ký tự hệ 16",
                );
                let valid_hash = self.cfg.telegram.api_hash.is_empty()
                    || core::Telegram::valid_api_hash(&self.cfg.telegram.api_hash);
                if !valid_hash {
                    ui.colored_label(Color32::LIGHT_RED, "API hash cần đúng 32 ký tự hệ 16.");
                }
                if ui
                    .add_enabled(valid_hash, button_primary("Lưu cấu hình API"))
                    .clicked()
                {
                    self.save_config();
                }

                if components::path(ui, &mut self.cfg.telegram.executable, "Telegram Desktop") {
                    self.pick(Pick::Executable, ui.ctx());
                }
                if let Some(exe) = platform::desktop_executable(
                    Path::new(&self.profiles_dir),
                    &self.cfg.telegram.executable,
                ) {
                    ui.label(exe.display().to_string());
                }
            });
        let accounts = db::accounts(&self.db).unwrap_or_default();
        let pending = self
            .profiles
            .iter()
            .filter(|profile| {
                !accounts.iter().any(|account| {
                    Path::new(&account.source).parent() == Some(profile.directory.as_path())
                })
            })
            .map(|p| {
                (
                    p.directory
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    p.session.clone(),
                    p.status,
                    p.tdata,
                )
            })
            .collect::<Vec<_>>();
        for (name, session, status, tdata) in pending {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{name} · {status}{}",
                    if tdata { " · tdata" } else { "" }
                ));
                if let Some(session) = session.filter(|_| status == "candidate")
                    && ui.small_button("Kiểm tra phiên").clicked()
                {
                    self.task(Task::Verify(session));
                }
            });
        }
        components::heading(ui, "Danh sách tài khoản");
        if accounts.is_empty() {
            components::empty(ui, "Chọn thư mục cha rồi quét các profile.");
        }
        let order: Vec<_> = accounts.iter().map(|row| row.id).collect();
        self.list_actions(ui, db::List::Accounts, true);
        egui::ScrollArea::vertical()
            .id_salt("account-list")
            .max_height((ui.ctx().screen_rect().height() - 320.).max(180.))
            .show_rows(ui, 34., accounts.len(), |ui, range| {
                for index in range {
                    let account = &accounts[index];
                    let row = bento::frame(
                        self.account == Some(account.id)
                            || self.accounts_marked.contains(&account.id),
                        bento::COLORS[0],
                    )
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            self.row_handle(ui, db::List::Accounts, account.id, index, true);
                            self.avatar(ui, &account.avatar);
                            let name = if account.username.is_empty() {
                                account.title.clone()
                            } else {
                                format!("{} · @{}", account.title, account.username)
                            };
                            let label_width = (ui.available_width() - 88.).max(40.);
                            let hit = ui
                                .allocate_ui(egui::vec2(label_width, 26.), |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_min_width(label_width);
                                        ui.spacing_mut().item_spacing.y = 0.;
                                        ui.add(egui::Label::new(name).truncate());
                                        ui.label(
                                            RichText::new(if account.ready {
                                                "Đã xác thực"
                                            } else {
                                                "Cần xác thực"
                                            })
                                            .size(10.)
                                            .color(bento::MUTED),
                                        );
                                    });
                                })
                                .response;
                            if ui
                                .interact(
                                    hit.rect,
                                    ui.id().with(("account", account.id)),
                                    egui::Sense::click(),
                                )
                                .clicked()
                            {
                                self.select_row(ui, db::List::Accounts, &order, account.id);
                                self.account = Some(account.id);
                            }
                            if ui.small_button("Xóa").clicked() {
                                let result = db::remove_rows(
                                    &mut self.db,
                                    db::List::Accounts,
                                    &[account.id],
                                );
                                if self.outcome(result, "Đã gỡ tài khoản").is_some() {
                                    self.account = None;
                                    self.accounts_marked.remove(&account.id);
                                    self.refreshed = None;
                                    self.review = None;
                                }
                            }
                            if lists::toggle(ui, account.enabled).clicked() {
                                self.set_enabled(
                                    db::List::Accounts,
                                    &[account.id],
                                    !account.enabled,
                                );
                            }
                        });
                    })
                    .response;
                    self.drop_row(ui, &row, db::List::Accounts, account.id, true);
                }
            });
    }

    fn join_groups(&mut self) {
        if !self.membership_running && self.save_pending() && self.tx.send(Task::JoinGroups).is_ok()
        {
            self.membership_running = true;
            self.membership_error = None;
        }
    }

    fn open_group_details(&mut self, id: i64) {
        if let Some(group) = db::groups(&self.db)
            .unwrap_or_default()
            .into_iter()
            .find(|group| group.id == id)
        {
            self.group = Some(id);
            self.group_notes = group.notes;
            self.delete = false;
            self.select(1);
        }
    }

    fn groups(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.input)
                    .id(egui::Id::new("group-input"))
                    .desired_width((ui.available_width() - 253.).max(180.))
                    .hint_text("Dán liên kết nhóm Telegram"),
            );
            if ui.button("Dán").clicked()
                && let Some(text) = self.paste()
            {
                self.input = text.split_whitespace().collect::<Vec<_>>().join(" ");
            }
            let add = ui.add_enabled(!self.input.trim().is_empty(), egui::Button::new("+ Thêm"));
            if (add.clicked()
                || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                && !self.input.trim().is_empty()
            {
                self.select(1);
                let input = std::mem::take(&mut self.input);
                self.task(Task::ImportGroups(input));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Dán danh sách").clicked()
                && let Some(text) = self.paste()
            {
                self.task(Task::ImportGroups(text));
            }
            if ui.button("Nhập TXT").clicked() {
                self.pick(Pick::GroupImport, ui.ctx());
            }
            if ui
                .add_enabled(!self.membership_running, button_primary("Tham gia nhóm"))
                .clicked()
            {
                self.join_groups();
            }
        });
        if let Some(summary) = &self.group_import_summary {
            ui.label(summary);
        }
        if let Some(error) = &self.membership_error {
            components::error(ui, error);
        }
        if let Ok(Some(job)) = core::membership::latest(&self.db)
            && job.state != "legacy_closed"
        {
            if self.membership_running {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Đang tham gia nhóm");
                    if ui.small_button("Tạm dừng").clicked() {
                        self.outcome(
                            core::membership::control(&self.db, job.id, "paused"),
                            "Đã yêu cầu tạm dừng",
                        );
                    }
                });
            } else if job.state == "paused" && ui.small_button("Tiếp tục tham gia").clicked() {
                self.join_groups();
            }
            if job.state == "rate_limited"
                && let Some(until) = chrono::DateTime::from_timestamp(job.limited_until, 0)
            {
                ui.label(format!(
                    "Telegram yêu cầu chờ đến {}",
                    self.cfg.local(until).format("%d/%m %H:%M:%S")
                ));
            }
        }
        let rows = db::groups(&self.db).unwrap_or_default();
        if let Some(g) = rows.iter().find(|g| self.group == Some(g.id)) {
            ui.separator();
            let mut enabled = g.enabled;
            if ui
                .checkbox(&mut enabled, "Dùng nhóm trong các lượt")
                .changed()
            {
                self.set_enabled(db::List::Groups, &[g.id], enabled);
            }
            self.avatar(ui, &g.avatar);
            ui.label(format!(
                "{} · {} · {}",
                local_state(&g.membership),
                local_state(g.state.as_deref().unwrap_or("chờ")),
                g.last_sent.as_deref().unwrap_or("chưa đăng")
            ));
            let label = core::group_label(&g.input, &g.title);
            if label.starts_with('@') {
                ui.hyperlink_to(label, &g.input).on_hover_text(&g.input);
            } else {
                ui.label(label);
            }
            ui.collapsing("Thành viên theo tài khoản", |ui| {
                for (name, state, checked) in
                    core::membership::details(&self.db, g.id).unwrap_or_default()
                {
                    let date = chrono::DateTime::from_timestamp(checked, 0)
                        .map(|time| self.cfg.local(time).format("%d/%m %H:%M").to_string())
                        .unwrap_or_default();
                    ui.label(format!(
                        "{name} · {} · {date}",
                        core::membership::label(&state)
                    ));
                }
            });
            components::heading(ui, "Ghi chú");
            let note = ui.add(
                egui::TextEdit::multiline(&mut self.group_notes)
                    .desired_width(f32::INFINITY)
                    .desired_rows(2),
            );
            if note.lost_focus() && self.group_notes != g.notes {
                self.outcome(
                    self.db
                        .execute(
                            "UPDATE groups SET notes=? WHERE id=?",
                            params![self.group_notes, g.id],
                        )
                        .map_err(Into::into),
                    "Đã lưu ghi chú",
                );
            }
            ui.checkbox(&mut self.delete, "Xác nhận xóa nhóm này");
            if ui
                .add_enabled(self.delete, egui::Button::new("Xóa nhóm"))
                .clicked()
            {
                let result = db::delete_group(&mut self.db, g.id);
                self.outcome(result, "Đã xóa nhóm");
                self.group = None;
                self.delete = false;
            }
        }
    }
    fn posts(&mut self, ui: &mut egui::Ui) {
        let posts = db::posts(&self.db).unwrap_or_default();
        let mut selected = self.message_tab;
        let pools = self.cfg.posts.pools();
        if selected.is_some_and(|p| !pools.contains(&p)) {
            selected = pools.first().copied();
        }
        ui.horizontal_wrapped(|ui| {
            for pool in self.cfg.posts.pools() {
                let n = posts
                    .iter()
                    .filter(|(_, p, _)| p.pool == Some(pool))
                    .count();
                ui.selectable_value(&mut selected, Some(pool), format!("{}  {n}", pool.label()));
            }
            if ui.small_button("+ Hệ").clicked() {
                let cfg = &mut self.cfg.posts;
                let i = if let Some(i) = cfg.removed_pools.pop() {
                    cfg.enabled_pools[i] = true;
                    i
                } else {
                    cfg.enabled_pools.push(true);
                    cfg.pool_weights.push(1);
                    cfg.pool_weights.len() - 1
                };
                selected = Some(core::MessagePool::at(i));
                self.refreshed = None;
            }
            if self.message_tab.is_none() || posts.iter().any(|(_, p, _)| p.pool.is_none()) {
                ui.selectable_value(&mut selected, None, "Chưa phân hệ");
            }
        });
        if self.message_tab != selected {
            self.tab_drafts.insert(
                self.message_tab.map(|p| p.index()),
                (self.post_id, std::mem::take(&mut self.post)),
            );
            (self.post_id, self.post) = self
                .tab_drafts
                .remove(&selected.map(|p| p.index()))
                .unwrap_or_default();
            self.message_tab = selected;
            self.post_search.clear();
            self.template_editor = Default::default();
        }
        let tab = self.message_tab;
        let mut posts = posts
            .into_iter()
            .filter(|(_, post, _)| post.pool == tab)
            .collect::<Vec<_>>();
        if let Some(pool) = tab {
            ui.horizontal_wrapped(|ui| {
                let i = pool.index();
                ui.label("Trọng số");
                ui.add(egui::DragValue::new(&mut self.cfg.posts.pool_weights[i]).range(1..=255));
                ui.menu_button("Xóa hệ", |ui| {
                    if ui
                        .button(format!("Xóa {} và {} mẫu", pool.label(), posts.len()))
                        .clicked()
                    {
                        let ids: Vec<_> = posts.iter().map(|p| p.0).collect();
                        let result = db::archive_posts(&mut self.db, &ids);
                        if self.outcome(result, "Đã xóa hệ").is_some() {
                            self.cfg.posts.removed_pools.push(i);
                            self.cfg.posts.enabled_pools[i] = false;
                            self.new_post();
                            self.refreshed = None;
                            self.review = None;
                        }
                        ui.close_menu();
                    }
                });
            });
        }
        if posts.len() > 4 || !self.post_search.is_empty() {
            components::input(ui, &mut self.post_search, "Tìm trong hệ này…");
            let term = self.post_search.to_lowercase();
            posts.retain(|(_, p, _)| {
                p.content.to_lowercase().contains(&term) || p.title.to_lowercase().contains(&term)
            });
        }
        if !posts.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt(("saved-messages", tab.map(|p| p.index())))
                .max_height(116.)
                .show_rows(ui, 26., posts.len(), |ui, range| {
                    for (id, post, _) in &posts[range] {
                        ui.horizontal(|ui| {
                            if ui.small_button("Xóa").clicked() {
                                let result = db::archive_posts(&mut self.db, &[*id]);
                                if self.outcome(result, "Đã xóa mẫu").is_some() {
                                    if self.post_id == Some(*id) {
                                        self.new_post();
                                    }
                                    self.refreshed = None;
                                    self.review = None;
                                }
                            }
                            let text = composer::summary(&post.content);
                            let label = if text.is_empty() {
                                "Tin nhắn có tệp đính kèm"
                            } else {
                                &text
                            };
                            if ui
                                .add_sized(
                                    [ui.available_width(), 24.],
                                    egui::Label::new(egui::RichText::new(label).color(
                                        if self.post_id == Some(*id) {
                                            bento::ACCENT
                                        } else {
                                            ui.visuals().text_color()
                                        },
                                    ))
                                    .truncate()
                                    .sense(egui::Sense::click()),
                                )
                                .clicked()
                            {
                                self.post_id = Some(*id);
                                self.post = post.clone();
                                self.post.content = paste::normalize(&post.content);
                                self.post.formatting |= self.post.content != post.content
                                    || self.post.content.contains("](")
                                    || self.post.content.contains("**");
                                self.template_editor = Default::default();
                            }
                        });
                    }
                });
        }
        ui.horizontal(|ui| {
            if ui.button("+ Tin mới").clicked() {
                self.new_post();
            }
            if self.post_id.is_some() && ui.button("Nhân bản").clicked() {
                self.post_id = None;
            }
        });
        if self.post.preset.is_empty() {
            self.post.preset = "plain".into();
        }
        let presets = self
            .db
            .prepare("SELECT id,title,body FROM presets WHERE id!='__direct' ORDER BY id")
            .and_then(|mut q| {
                q.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap_or_default();
        let edited = ui
            .push_id(("message", tab.map(|p| p.index()), self.post_id), |ui| {
                self.template_editor.show(ui, &mut self.post.content, 6)
            })
            .inner;
        if edited {
            self.post.formatting = true;
        }
        if !ui.ctx().input(|i| i.raw.dropped_files.is_empty()) {
            let files = ui.ctx().input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            for file in files {
                let path = file.to_string_lossy().into_owned();
                if !self.post.media.contains(&path) {
                    self.post.media.push(path);
                }
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Chọn media…").clicked() {
                self.pick(Pick::Media, ui.ctx());
            }
            if ui.button("Dán ảnh").clicked() {
                let result = (|| -> Result<String> {
                    let image = self
                        .clipboard
                        .as_mut()
                        .ok_or("Không mở được clipboard")?
                        .get_image()?;
                    if image.bytes.len() > 64 * 1024 * 1024 {
                        return Err("Ảnh clipboard lớn hơn 64 MiB".into());
                    }
                    let png = self
                        .root
                        .join("media")
                        .join(format!("clipboard-{}.png", Utc::now().timestamp_micros()));
                    let rgba = image::RgbaImage::from_raw(
                        image.width.try_into()?,
                        image.height.try_into()?,
                        image.bytes.into_owned(),
                    )
                    .ok_or("Ảnh clipboard sai kích thước")?;
                    let mut bytes = std::io::Cursor::new(Vec::new());
                    image::DynamicImage::ImageRgba8(rgba)
                        .write_to(&mut bytes, image::ImageFormat::Png)?;
                    core::atomic(&png, bytes.get_ref())?;
                    Ok(fs::canonicalize(png)?.to_string_lossy().into_owned())
                })();
                if let Some(path) = self.outcome(result, "Đã dán ảnh") {
                    self.post.media.push(path);
                }
            }
        });
        let mut remove = None;
        for (index, path) in self.post.media.clone().iter().enumerate() {
            ui.horizontal(|ui| {
                self.avatar(ui, path);
                ui.add(
                    egui::Label::new(
                        Path::new(path)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy(),
                    )
                    .truncate(),
                );
                if ui.small_button("Xóa").clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = remove {
            self.post.media.remove(index);
        }
        let preview = presets
            .iter()
            .find(|(id, _, _)| id == &self.post.preset)
            .map(|(_, _, body)| core::render(body, &self.post));
        if let Some(preview) = &preview {
            ui.collapsing("Xem trước tin nhắn", |ui| match preview {
                Ok(rendered) => {
                    egui::Frame::new()
                        .fill(Color32::from_gray(22))
                        .corner_radius(8)
                        .inner_margin(12)
                        .show(ui, |ui| {
                            components::message(ui, &rendered.html);
                            ui.label(
                                RichText::new(format!(
                                    "{} ký tự UTF-16 · {} tệp",
                                    rendered.text.encode_utf16().count(),
                                    rendered.media.len()
                                ))
                                .color(bento::MUTED),
                            );
                        });
                }
                Err(error) => components::error(ui, &error.to_string()),
            });
        }
        let valid = preview.is_some_and(|result| result.is_ok());
        let save = if let Some(pool) = tab {
            let label = if self.post_id.is_some() {
                "Lưu thay đổi".to_string()
            } else {
                pool.button()
            };
            ui.add_enabled(valid, button_primary(&label))
                .clicked()
                .then_some(pool)
        } else {
            self.add_buttons(ui, valid)
        };
        if let Some(pool) = save
            && let Some(id) = self.save_to_pool(self.post.clone(), self.post_id, pool)
        {
            if tab.is_none() {
                self.new_post();
            } else {
                self.post.pool = Some(pool);
                self.post_id = Some(id);
            }
        }
        if self.post_id.is_none()
            && (edited || !self.post.media.is_empty())
            && let Ok(text) = serde_json::to_string(&PostData {
                pool: tab,
                ..self.post.clone()
            })
            && text != self.draft_snapshot
            && core::atomic(&self.root.join("draft.json"), text.as_bytes()).is_ok()
        {
            self.draft_snapshot = text;
        }
        ui.collapsing("Nâng cao",|ui|{
        egui::ComboBox::from_id_salt("post-preset")
            .width(ui.available_width())
            .selected_text(
                presets
                    .iter()
                    .find(|(id, _, _)| id == &self.post.preset)
                    .map_or(&self.post.preset, |(_, title, _)| title),
            )
            .show_ui(ui, |ui| {
                for (id, title, _) in &presets {
                    ui.selectable_value(&mut self.post.preset, id.clone(), title);
                }
            });

            for (id,title,body) in &presets {
                if ui.small_button(title).clicked(){self.preset_id=id.clone();self.preset_title=title.clone();self.preset_body=body.clone();}
            }
            components::input(ui,&mut self.preset_id,"Mã preset");
            components::input(ui,&mut self.preset_title,"Tên mẫu");
            ui.add(egui::TextEdit::multiline(&mut self.preset_body).desired_width(f32::INFINITY).hint_text("Mẫu preset"));
            if ui.add_enabled(!self.preset_id.trim().is_empty()&&!self.preset_body.trim().is_empty(),egui::Button::new("Lưu preset")).clicked(){
                self.outcome(self.db.execute("INSERT INTO presets VALUES (?,?,?) ON CONFLICT(id) DO UPDATE SET title=excluded.title,body=excluded.body",params![self.preset_id,self.preset_title,self.preset_body]).map_err(Into::into),"Đã lưu preset");
            }
            ui.horizontal(|ui|{
                if ui.button("Nhập preset…").clicked(){self.pick(Pick::PresetImport,ui.ctx());}
                if ui.add_enabled(!self.preset_id.is_empty(),egui::Button::new("Xuất preset…")).clicked(){self.pick(Pick::PresetExport,ui.ctx());}
            });
            if components::path(ui,&mut self.import,"TXT, JSON hoặc CSV"){self.pick(Pick::Import,ui.ctx());}
            if ui.button("Nhập vào kho").clicked(){
                let result=(||->Result<usize>{
                    let posts=core::import(Path::new(&self.import),&self.cfg.posts.default_preset)?;
                    for mut post in posts.iter().cloned(){post.pool=tab.or(post.pool);db::save_post(&mut self.db,None,&post)?;}
                    Ok(posts.len())
                })();
                self.outcome(result,"Đã nhập tin nhắn");
            }
        });
    }
    fn add_buttons(&self, ui: &mut egui::Ui, enabled: bool) -> Option<core::MessagePool> {
        let mut selected = None;
        ui.horizontal_wrapped(|ui| {
            for pool in self.cfg.posts.pools() {
                if ui
                    .add_enabled(enabled, egui::Button::new(pool.button()))
                    .clicked()
                {
                    selected = Some(pool);
                }
            }
        });
        selected
    }
    fn save_to_pool(
        &mut self,
        mut post: PostData,
        id: Option<i64>,
        pool: core::MessagePool,
    ) -> Option<i64> {
        post.pool = Some(pool);
        let result = (|| -> Result<i64> {
            let body: String = self.db.query_row(
                "SELECT body FROM presets WHERE id=?",
                [&post.preset],
                |row| row.get(0),
            )?;
            core::render(&body, &post)?;
            db::save_post(&mut self.db, id, &post)
        })();
        self.refreshed = None;
        self.review = None;
        self.outcome(result, &format!("Đã lưu vào {}", pool.label()))
    }
    fn message_picker(&mut self, ui: &mut egui::Ui) {
        let presets = self
            .db
            .prepare("SELECT id,title FROM presets WHERE id!='__direct' ORDER BY title")
            .and_then(|mut q| {
                q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap_or_default();
        egui::ComboBox::from_id_salt("daily-preset")
            .selected_text(if self.cfg.posts.message.is_some() {
                "Nhập trực tiếp"
            } else if self.cfg.posts.daily_ab {
                "Tự động"
            } else {
                presets
                    .iter()
                    .find(|p| p.0 == self.cfg.posts.default_preset)
                    .map_or(self.cfg.posts.default_preset.as_str(), |p| p.1.as_str())
            })
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        self.cfg.posts.daily_ab && self.cfg.posts.message.is_none(),
                        "Xoay hệ mỗi ngày",
                    )
                    .clicked()
                {
                    self.cfg.posts.daily_ab = true;
                    self.cfg.posts.message = None;
                    self.review = None;
                    self.refreshed = None;
                }
                if ui
                    .selectable_label(self.cfg.posts.message.is_some(), "Nhập trực tiếp")
                    .clicked()
                {
                    self.cfg.posts.message.get_or_insert_with(String::new);
                    self.refreshed = None;
                }
                for (id, post, _) in db::posts(&self.db).unwrap_or_default().into_iter().rev() {
                    if post.pool.is_some_and(|pool| {
                        !self
                            .cfg
                            .posts
                            .enabled_pools
                            .get(pool.index())
                            .copied()
                            .unwrap_or(false)
                    }) {
                        continue;
                    }
                    if post.preset == "plain" && post.media.is_empty() && post.variables.is_empty()
                    {
                        let label = post.content.chars().take(60).collect::<String>();
                        if ui
                            .push_id(id, |ui| ui.selectable_label(false, label))
                            .inner
                            .clicked()
                        {
                            self.cfg.posts.message = Some(paste::normalize(&post.content));
                            self.review = None;
                            self.refreshed = None;
                        }
                    }
                }
                ui.separator();
                for (id, title) in presets {
                    if ui
                        .selectable_label(
                            !self.cfg.posts.daily_ab
                                && self.cfg.posts.message.is_none()
                                && self.cfg.posts.default_preset == id,
                            title,
                        )
                        .clicked()
                    {
                        self.cfg.posts.daily_ab = false;
                        self.cfg.posts.default_preset = id;
                        self.cfg.posts.message = None;
                        self.review = None;
                        self.refreshed = None;
                    }
                }
            });
    }
    fn allocation(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Tỷ lệ chia tài khoản", |ui| {
            ui.label("Số càng lớn, hệ càng được dùng thường xuyên.");
            for pool in self.cfg.posts.pools() {
                ui.horizontal(|ui| {
                    ui.label(pool.label());
                    ui.add(
                        egui::DragValue::new(&mut self.cfg.posts.pool_weights[pool.index()])
                            .range(1..=255),
                    );
                });
            }
        });
        components::heading(ui, "Nhóm mỗi lượt");
        components::stepper(ui, &mut self.cfg.campaign.groups_per_run, 1, 10_000);
        components::segmented(
            ui,
            &mut self.cfg.campaign.mode,
            &[
                (core::Mode::DifferentPostPerGroup, "Luân phiên tin"),
                (core::Mode::SamePost, "Cùng tin"),
            ],
        );
        self.message_picker(ui);
        if ui.button("Xem trước phân bổ").clicked() {
            self.preview();
        }
        ui.separator();
        ui.checkbox(&mut self.new_cycle, "Cho phép mở vòng xuất bản mới");
        if ui
            .add_enabled(self.new_cycle, egui::Button::new("Mở vòng mới"))
            .clicked()
        {
            let result = (|| -> Result<()> {
                let _guard = core::lock(&self.root)?;
                let tx = self.db.transaction()?;
                tx.execute(
                    "INSERT INTO cycles(created) VALUES (?)",
                    [Utc::now().to_rfc3339()],
                )?;
                tx.execute("DELETE FROM daily_approvals", [])?;
                tx.commit()?;
                Ok(())
            })();
            self.outcome(result, "Đã mở vòng mới");
            self.refreshed = None;
            self.new_cycle = false;
        }
    }
    fn schedule(&mut self, ui: &mut egui::Ui) {
        components::heading(ui, "Lần chạy tiếp theo");
        ui.checkbox(&mut self.cfg.schedule.enabled, "Bật lịch chạy");
        ui.label(format!(
            "{} · {}",
            self.metrics.next_schedule(),
            self.cfg.local(Utc::now()).format("UTC%:z")
        ));
        components::segmented(
            ui,
            &mut self.schedule_mode,
            &[(0, "Một lần"), (1, "Hằng ngày"), (2, "Theo thứ")],
        );
        if self.schedule_mode == 0 {
            components::date(ui, &mut self.schedule_date);
        }
        if self.schedule_mode == 2 {
            ui.horizontal_wrapped(|ui| {
                for (i, label) in ["T2", "T3", "T4", "T5", "T6", "T7", "CN"]
                    .into_iter()
                    .enumerate()
                {
                    if ui.selectable_label(self.schedule_days[i], label).clicked() {
                        self.schedule_days[i] = !self.schedule_days[i];
                    }
                }
            });
        }
        components::heading(ui, "Khung giờ");
        let mut remove = None;
        let removable = self.schedule_times.len() > 1;
        for (index, time) in self.schedule_times.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    components::time(ui, time);
                    if ui
                        .add_enabled(removable, egui::Button::new("Xóa"))
                        .clicked()
                    {
                        remove = Some(index);
                    }
                })
            });
        }
        if let Some(index) = remove {
            self.schedule_times.remove(index);
        }
        if ui
            .add_enabled(
                self.schedule_times.len() < 48,
                egui::Button::new("Thêm khung giờ"),
            )
            .clicked()
        {
            self.schedule_times
                .push(chrono::NaiveTime::from_hms_opt(9, 0, 0).unwrap());
        }
        ui.collapsing("Nâng cao", |ui| {
            ui.checkbox(
                &mut self.cfg.worker.background_enabled,
                "Cho phép daemon chạy nền",
            );
            ui.label(self.cfg.general.timezone.to_string());
            components::segmented(
                ui,
                &mut self.cfg.schedule.missed_run,
                &[
                    (core::Missed::Skip, "Bỏ qua lịch lỡ"),
                    (core::Missed::CatchUp, "Chạy bù"),
                ],
            );
        });
        ui.checkbox(&mut self.schedule_new_cycle, "Mở vòng mới ở mỗi khung giờ");
        if ui.button("Lưu lịch").clicked() {
            let result = (|| -> Result<i64> {
                let kind = match self.schedule_mode {
                    0 => scheduler::ScheduleKind::OneShot {
                        date: self.schedule_date,
                    },
                    2 => {
                        let days = self
                            .schedule_days
                            .iter()
                            .enumerate()
                            .filter_map(|(i, selected)| selected.then_some(i as u32 + 1))
                            .collect::<Vec<_>>();
                        if days.is_empty() {
                            return Err("Chọn ít nhất một ngày trong tuần".into());
                        }
                        scheduler::ScheduleKind::DaysOfWeek { days }
                    }
                    _ => scheduler::ScheduleKind::Daily,
                };
                self.cfg.schedule.times = self.schedule_times.clone();
                self.cfg.save(&self.root)?;
                scheduler::approve(&mut self.db, &self.cfg, kind, self.schedule_new_cycle)
            })();
            self.outcome(result, "Đã lưu lịch");
            let _ = self.tx.send(Task::ConfigChanged);
            self.refreshed = None;
        }
        if ui.button("Hủy lịch").clicked() {
            self.outcome(
                self.db
                    .execute("UPDATE schedules SET active=0 WHERE active=1", [])
                    .map_err(Into::into),
                "Đã hủy lịch",
            );
            self.refreshed = None;
        }
    }
    fn publish(&mut self, ui: &mut egui::Ui) {
        if let Some(review) = &self.review {
            let plan = &review.plan;
            ui.label(format!(
                "Vòng {} · {} đích · {}",
                plan.cycle,
                plan.entries.len(),
                self.cfg.local(plan.created).format("%d/%m %H:%M")
            ));
            for entry in &plan.entries {
                ui.collapsing(
                    format!(
                        "{} · {} · {}",
                        entry.group, entry.account_title, entry.preset
                    ),
                    |ui| {
                        ui.label(format!(
                            "{} · {} · {}",
                            entry.peer, entry.preset, entry.scope
                        ));
                        components::message(ui, &entry.rendered.html);
                        for (label, url) in &entry.rendered.links {
                            ui.hyperlink_to(label, url);
                        }
                        for file in &entry.rendered.media {
                            ui.label(file);
                        }
                    },
                );
            }
            ui.collapsing("Đích bị loại", |ui| {
                for (group, why) in &plan.excluded {
                    ui.label(format!("{group} · {why}"));
                }
            });
            ui.label(format!(
                "Preset: {} · tối đa {} nhóm/lượt",
                review.preset, review.limit
            ));
        }
        if let Ok(mut q) = self
            .db
            .prepare("SELECT id,state,control FROM runs ORDER BY id DESC LIMIT 12")
        {
            if let Ok(rows) = q.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (id, state, control) in rows.flatten() {
                    ui.label(format!("Lượt {id} · {state} · {control}"));
                }
            }
        }
    }
    fn capture(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.cfg.capture.enabled, "Tạo bằng chứng sau khi đăng");
        components::heading(ui, "Cách lấy ảnh");
        components::segmented(
            ui,
            &mut self.cfg.capture.mode,
            &[
                (
                    core::CaptureMode::IndividualComposite,
                    "▣ Chụp riêng + ghép",
                ),
                (core::CaptureMode::ScreenLayout, "▤ Chụp chung"),
                (core::CaptureMode::Receipt, "Biên nhận metadata"),
            ],
        );
        match self.cfg.capture.mode {
            core::CaptureMode::IndividualComposite => {
                components::heading(ui, "Kích thước yêu cầu");
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.cfg.capture.width_px)
                            .range(160..=4096)
                            .suffix(" px rộng"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut self.cfg.capture.height_px)
                            .range(120..=4096)
                            .suffix(" px cao"),
                    );
                    for (width, height) in [(900, 700), (720, 720), (1280, 720), (720, 1280)] {
                        if ui.small_button(format!("{width}×{height}")).clicked() {
                            self.cfg.capture.width_px = width;
                            self.cfg.capture.height_px = height;
                        }
                    }
                });
                components::heading(ui, "Bố cục ảnh ghép");
                components::segmented(
                    ui,
                    &mut self.cfg.capture.composite_layout,
                    &[
                        (core::layout::Layout::TwoThree, "2–3"),
                        (core::layout::Layout::ThreeTwo, "3–2"),
                        (core::layout::Layout::Grid, "Lưới"),
                        (core::layout::Layout::Horizontal, "Ngang"),
                        (core::layout::Layout::Vertical, "Dọc"),
                    ],
                );
                ui.checkbox(&mut self.cfg.capture.save_combined, "Lưu ảnh ghép");
            }
            core::CaptureMode::ScreenLayout => {
                components::heading(ui, "Màn hình và khu vực");
                if cfg!(target_os = "linux") {
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt("capture-output")
                            .selected_text(if self.cfg.capture.umbriel_output == "auto" {
                                "Màn hình của cửa sổ"
                            } else {
                                &self.cfg.capture.umbriel_output
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.cfg.capture.umbriel_output,
                                    "auto".into(),
                                    "Màn hình của cửa sổ",
                                );
                                for output in &self.desktop_monitors {
                                    ui.selectable_value(
                                        &mut self.cfg.capture.umbriel_output,
                                        output.name.clone(),
                                        &output.name,
                                    );
                                }
                            });
                        if ui.small_button("Lấy danh sách màn hình").clicked() {
                            let _ = self.tx.send(Task::MonitorList);
                        }
                    });
                    components::segmented(
                        ui,
                        &mut self.cfg.capture.full_output,
                        &[(false, "Vùng cửa sổ"), (true, "Toàn màn hình")],
                    );
                    if self.cfg.capture.full_output {
                        ui.label("Toàn màn hình có thể chứa nội dung riêng tư. Chỉ chụp khi cửa sổ đã xác nhận phủ kín và vùng chụp không có lớp phủ.");
                    }
                } else {
                    ui.label("Hãy chọn chụp riêng hoặc gắn ảnh đã đối chiếu trên Windows.");
                }
            }
            core::CaptureMode::Receipt => {
                ui.label("Biên nhận dùng thông tin bài đăng từ Telegram.");
            }
        }
        ui.checkbox(
            &mut self.cfg.capture.close_auto_opened_after_run,
            "Đóng cửa sổ do lượt mở",
        );
        ui.collapsing("Nâng cao", |ui| {
            components::heading(ui, "Lưu ảnh");
            components::segmented(
                ui,
                &mut self.cfg.capture.format,
                &[
                    (core::ImageFormat::Png, "PNG"),
                    (core::ImageFormat::Jpeg, "JPEG"),
                ],
            );
            if components::path(ui, &mut self.cfg.capture.output_directory, "Thư mục ảnh") {
                self.pick(Pick::CaptureDir, ui.ctx());
            }
            ui.checkbox(&mut self.cfg.capture.save_individual, "Giữ ảnh riêng");
            ui.checkbox(&mut self.cfg.capture.auto_open, "Mở profile khi cần");
            ui.checkbox(
                &mut self.cfg.capture.restore_window_geometry,
                "Khôi phục hình học",
            );
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.cfg.capture.composite_gap_px)
                        .range(0..=256)
                        .prefix("Khoảng cách ghép "),
                );
                ui.add(
                    egui::DragValue::new(&mut self.cfg.capture.windows_per_batch)
                        .range(1..=20)
                        .prefix("Ảnh mỗi đợt "),
                );
            });
            components::heading(ui, "Kiểm tra chụp ảnh");
            self.capture_test_ui(ui);
        });
        components::heading(ui, "Thư viện ảnh");
        components::input(
            ui,
            &mut self.capture_filter,
            "Lọc theo ngày, nhóm hoặc lượt",
        );
        let search = self.capture_filter.to_lowercase();
        let list=self.db.prepare("SELECT r.intent,COALESCE(c.status,'pending'),COALESCE(c.path,''),r.sent,i.run,COALESCE(g.title,'') FROM publish_results r JOIN publish_intents i ON i.id=r.intent LEFT JOIN captures c ON c.intent=r.intent LEFT JOIN groups g ON i.peer=g.peer ORDER BY r.intent DESC LIMIT 250")
            .and_then(|mut q|q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?,r.get::<_,String>(5)?)))?.collect::<rusqlite::Result<Vec<_>>>()).unwrap_or_default()
            .into_iter().filter(|(_,_,_,date,run,group)|search.is_empty()||date.contains(&search)||run.to_string()==search||group.to_lowercase().contains(&search)).collect::<Vec<_>>();
        if list.is_empty() {
            components::empty(ui, "Chưa có ảnh phù hợp.");
        }
        egui::ScrollArea::vertical()
            .id_salt("capture-gallery")
            .max_height(290.)
            .show_rows(ui, 60., list.len(), |ui, range| {
                for (id, status, path, date, run, group) in &list[range] {
                    ui.horizontal(|ui| {
                        self.avatar(ui, path);
                        ui.vertical(|ui| {
                            ui.radio_value(
                                &mut self.capture_id,
                                *id,
                                format!(
                                    "{} · lượt {run}",
                                    if group.is_empty() { "Ảnh" } else { group }
                                ),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    date.get(..10).unwrap_or(date),
                                    match status.as_str() {
                                        "verified_manual" | "verified_desktop" =>
                                            "Ảnh đã đối chiếu",
                                        "pending" => "Chờ ảnh",
                                        _ => "Biên nhận metadata",
                                    }
                                ))
                                .small()
                                .color(bento::MUTED),
                            );
                        });
                    });
                }
            });
        if let Some((_, _, path, _, _, _)) = list
            .iter()
            .find(|(id, _, path, _, _, _)| *id == self.capture_id && !path.is_empty())
        {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Mở ảnh").clicked() {
                    self.outcome(platform::open(Path::new(path)), "Đã mở ảnh");
                }
                if ui.button("Mở thư mục").clicked()
                    && let Some(folder) = Path::new(path).parent()
                {
                    self.outcome(platform::open(folder), "Đã mở thư mục");
                }
                if ui.button("Sao chép ảnh").clicked() {
                    let result = (|| -> Result<()> {
                        let rgba = image::open(path)?.into_rgba8();
                        let clipboard = self.clipboard.as_mut().ok_or("Không mở được clipboard")?;
                        clipboard.set_image(arboard::ImageData {
                            width: rgba.width() as usize,
                            height: rgba.height() as usize,
                            bytes: rgba.into_raw().into(),
                        })?;
                        Ok(())
                    })();
                    self.outcome(result, "Đã sao chép ảnh");
                }
            });
        }
        if ui
            .add_enabled(self.capture_id > 0, egui::Button::new("Tạo lại biên nhận"))
            .clicked()
        {
            self.outcome(
                core::capture(&self.root, &self.db, &self.cfg, self.capture_id),
                "Đã tạo biên nhận",
            );
        }
        if components::path(ui, &mut self.capture_path, "Ảnh PNG đã đối chiếu") {
            self.pick(Pick::Evidence, ui.ctx());
        }
        ui.checkbox(
            &mut self.capture_checked,
            "Đã kiểm tra đúng nhóm, bài và vùng ảnh",
        );
        ui.horizontal_wrapped(|ui| {
            let backend = platform::desktop::capability();
            if ui
                .add_enabled(
                    self.capture_id > 0 && backend != "manual",
                    egui::Button::new("Mở tin đã đăng"),
                )
                .clicked()
            {
                self.task(Task::PublicationCapture(self.capture_id, false));
            }
            if ui
                .add_enabled(
                    self.capture_id > 0 && self.capture_checked && backend != "manual",
                    egui::Button::new("Chụp cửa sổ đã đối chiếu"),
                )
                .clicked()
            {
                self.capture_checked = false;
                self.task(Task::PublicationCapture(self.capture_id, true));
            }
        });
        if ui
            .add_enabled(
                self.capture_id > 0 && self.capture_checked,
                egui::Button::new("Gắn ảnh đã kiểm tra"),
            )
            .clicked()
        {
            self.outcome(
                core::attach(
                    &self.root,
                    &self.db,
                    &self.cfg,
                    self.capture_id,
                    Path::new(&self.capture_path),
                ),
                "Đã lưu ảnh xác nhận",
            );
            self.capture_checked = false;
        }
    }
    fn pick(&mut self, kind: Pick, ctx: &egui::Context) {
        if self.picker.is_none() {
            self.picker = Some((kind, kind.dialog(self.picker_dir.as_deref(), ctx)));
        }
    }
    fn handle_picker(&mut self) {
        let Some((kind, paths)) = self
            .picker
            .as_ref()
            .and_then(|(kind, rx)| match rx.try_recv() {
                Ok(paths) => Some((*kind, paths)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some((*kind, Vec::new())),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            })
        else {
            return;
        };
        self.picker = None;
        let Some(first) = paths.first() else {
            return;
        };
        let text = first.to_string_lossy().into_owned();
        self.picker_dir = if first.is_dir() {
            Some(first.clone())
        } else {
            first.parent().map(Path::to_owned)
        };
        if let Some(dir) = &self.picker_dir {
            let _ = core::atomic(
                &self.root.join("picker-dir"),
                dir.to_string_lossy().as_bytes(),
            );
        }
        match kind {
            Pick::Backup => self.task(Task::Backup(first.clone())),
            Pick::Profiles => {
                self.profiles_dir = text;
                self.scan_profiles();
            }
            Pick::Executable => self.cfg.telegram.executable = text,
            Pick::CaptureDir => self.cfg.capture.output_directory = text,
            Pick::Evidence => self.capture_path = text,
            Pick::PresetImport => {
                let result = (|| -> Result<core::PresetFile> {
                    let preset: core::PresetFile = serde_json::from_slice(&fs::read(first)?)?;
                    preset.validate()?;
                    Ok(preset)
                })();
                if let Some(preset) =
                    self.outcome(result, "Đã nạp preset. Bấm Lưu preset để áp dụng.")
                {
                    self.preset_id = preset.id;
                    self.preset_title = preset.title;
                    self.preset_body = preset.body;
                }
            }
            Pick::PresetExport => {
                let result = (|| -> Result<()> {
                    let preset = core::PresetFile {
                        id: self.preset_id.clone(),
                        title: self.preset_title.clone(),
                        body: self.preset_body.clone(),
                    };
                    preset.validate()?;
                    core::atomic(first, &serde_json::to_vec_pretty(&preset)?)
                })();
                self.outcome(result, "Đã xuất preset");
            }
            Pick::HistoryExport => {
                let rows = std::mem::take(&mut self.export_rows);
                self.task(Task::HistoryExport(first.clone(), rows));
            }
            Pick::Import => self.import = text,
            Pick::GroupImport => self.task(Task::ImportGroupsFile(first.clone())),
            Pick::ReportDir => self.cfg.report.output_directory = text,
            Pick::TestImages => self.test_images = paths.into_iter().take(10).collect(),
            Pick::Media => {
                for path in paths {
                    let value = path.to_string_lossy().into_owned();
                    if !self.post.media.contains(&value) {
                        self.post.media.push(value);
                    }
                }
            }
        }
    }
    fn scan_profiles(&mut self) {
        if !self.profiles_dir.trim().is_empty() {
            self.cfg.telegram.profiles_directory = self.profiles_dir.clone();
            self.task(Task::Scan(PathBuf::from(&self.profiles_dir)));
        }
    }
    fn new_post(&mut self) {
        self.post_id = None;
        self.post = PostData {
            preset: "plain".into(),
            ..Default::default()
        };
        self.template_editor = Default::default();
    }
    fn node_action(&mut self, ctx: &egui::Context, index: usize) {
        self.node = Some(index);
        self.inspector = true;
        match index {
            0 if !self.profiles_dir.trim().is_empty() => self.scan_profiles(),
            0 => ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("profiles-dir"))),
            1 => ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("group-input"))),
            2 => (),
            3 | 5 => self.preview(),
            6 => {
                let path: Option<String> = self
                    .db
                    .query_row(
                        "SELECT path FROM captures ORDER BY intent DESC LIMIT 1",
                        [],
                        |row| row.get(0),
                    )
                    .ok();
                if let Some(path) = path {
                    self.outcome(platform::open(Path::new(&path)), "Đã mở ảnh gần nhất");
                }
            }
            7 => self.report_preview = true,
            _ => (),
        }
    }

    fn publication_log(&mut self, ui: &mut egui::Ui) {
        let uncertain = core::uncertain_publications(&self.db).unwrap_or_default();
        if !uncertain.is_empty() {
            ui.collapsing(format!("Cần đối soát · {} bài", uncertain.len()), |ui| {
                for (intent, run, peer) in &uncertain {
                    ui.radio_value(&mut self.reconcile_intent, *intent, format!("#{intent} · lượt {run} · nhóm {peer}"));
                }
                ui.label("Mở nhóm tương ứng và lấy ID tin đã đăng. Có thể đối soát bài văn bản do chính tài khoản gửi.");
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::DragValue::new(&mut self.reconcile_message).range(0..=i32::MAX as i64).prefix("ID tin "));
                    if ui.add_enabled(
                        uncertain.iter().any(|row| row.0 == self.reconcile_intent) && self.reconcile_message > 0,
                        egui::Button::new("Đối soát trên Telegram"),
                    ).clicked() {
                        self.task(Task::Reconcile(self.reconcile_intent, self.reconcile_message));
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.history_day)
                    .hint_text("Ngày · YYYY-MM-DD")
                    .desired_width(106.),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.history_run)
                    .hint_text("ID lượt")
                    .desired_width(62.),
            );
        });
        if self.history_peer.is_some() && ui.small_button("Lịch sử tất cả nhóm").clicked()
        {
            self.history_peer = None;
        }
        let day = self.history_day.trim().parse::<NaiveDate>().ok();
        let run = self.history_run.trim().parse::<i64>().ok();
        if (!self.history_day.trim().is_empty() && day.is_none())
            || (!self.history_run.trim().is_empty() && run.is_none())
        {
            components::error(ui, "Nhập ngày theo YYYY-MM-DD và ID lượt là số.");
            return;
        }
        let records =
            match report::publications_for_peer(&self.db, &self.cfg, day, run, self.history_peer) {
                Ok(records) => records,
                Err(error) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
                    return;
                }
            };
        let filter = ui.add(
            egui::TextEdit::singleline(&mut self.log_search)
                .desired_width(f32::INFINITY)
                .hint_text("Tìm theo nội dung, nhóm hoặc ID"),
        );
        if filter.changed() {
            self.selected_report = None;
        }
        let term = self.log_search.trim().to_lowercase();
        let records = records
            .iter()
            .filter(|item| {
                term.is_empty()
                    || item.post.to_lowercase().contains(&term)
                    || item.group.to_lowercase().contains(&term)
                    || item.id.to_string() == term
            })
            .collect::<Vec<_>>();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Đã chọn {}", self.log_selected.len())).color(bento::ACCENT),
            );
            if !records.is_empty() && ui.small_button("Chọn kết quả lọc").clicked() {
                self.log_selected.extend(records.iter().map(|item| item.id));
                self.selected_report = None;
            }
            if !self.log_selected.is_empty() && ui.small_button("Bỏ chọn").clicked() {
                self.log_selected.clear();
                self.selected_report = None;
            }
        });
        if ui
            .add_enabled(!records.is_empty(), egui::Button::new("Xuất CSV…"))
            .clicked()
        {
            self.export_rows = records.iter().map(|item| (*item).clone()).collect();
            self.pick(Pick::HistoryExport, ui.ctx());
        }
        if records.is_empty() {
            ui.label(RichText::new("Không có bài đã đăng trong danh sách.").color(bento::MUTED));
        }
        egui::ScrollArea::vertical()
            .id_salt("publication-records")
            .max_height(325.)
            .show_rows(ui, 72., records.len(), |ui, visible| {
                for item in &records[visible] {
                    egui::Frame::new()
                        .fill(Color32::from_gray(20))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(9, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let mut selected = self.log_selected.contains(&item.id);
                                if ui
                                    .checkbox(&mut selected, "")
                                    .on_hover_text("Chọn bài này")
                                    .changed()
                                {
                                    if selected {
                                        self.log_selected.insert(item.id);
                                    } else {
                                        self.log_selected.remove(&item.id);
                                    }
                                    self.selected_report = None;
                                }
                                self.avatar(ui, &item.image);
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&item.post).strong())
                                            .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "#{} · Lượt {} · {} · {} · {}",
                                                item.id,
                                                item.run,
                                                item.group,
                                                item.account,
                                                self.cfg.local(item.sent).format("%d/%m %H:%M")
                                            ))
                                            .small()
                                            .color(bento::MUTED),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&item.stage);
                                    ui.horizontal_wrapped(|ui| {
                                        if !item.link.is_empty()
                                            && ui.small_button("Mở bài").clicked()
                                        {
                                            self.task(Task::PublicationCapture(item.id, false));
                                        }
                                        if !item.image.is_empty()
                                            && ui.small_button("Ảnh bằng chứng").clicked()
                                        {
                                            self.outcome(
                                                platform::open(Path::new(&item.image)),
                                                "Đã mở ảnh",
                                            );
                                        }
                                    });
                                });
                            });
                        });
                }
            });
        let configured = report::target(&self.db).ok().flatten().is_some();
        ui.separator();
        if !configured && !records.is_empty() {
            ui.label("Cần xác thực tài khoản báo cáo và nhóm nhận.");
            if ui.button("Thiết lập nhóm nhận").clicked() {
                self.node = Some(7);
            }
        }
        let can_preview = configured && !self.log_selected.is_empty();
        if ui
            .add_enabled(can_preview, egui::Button::new("Xem trước báo cáo đã chọn"))
            .clicked()
        {
            let ids = self.log_selected.iter().copied().collect::<Vec<_>>();
            self.selected_report = self.outcome(
                report::prepare_selected(&self.db, &self.cfg, &ids),
                "Đã chuẩn bị báo cáo",
            );
        }
        if let Some(preview) = self.selected_report.as_ref() {
            ui.label(RichText::new(&preview.destination).strong());
            ui.label(format!(
                "{} bài · {} tin nhắn",
                preview.post_count,
                preview.messages.len()
            ));
            egui::ScrollArea::vertical()
                .id_salt("selected-report-preview")
                .max_height(225.)
                .show(ui, |ui| {
                    for (index, text) in preview.messages.iter().enumerate() {
                        if index > 0 {
                            ui.separator();
                        }
                        ui.label(text);
                    }
                });
            if ui.add(button_primary("Gửi báo cáo đã xem")).clicked()
                && let Some(preview) = self.selected_report.take()
            {
                self.task(Task::SelectedReport(preview));
            }
        }
    }

    fn command_palette(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        const ACTIONS: &[&str] = &[
            "Tài khoản và API",
            "Tìm nhóm",
            "Tin nhắn",
            "Phân bổ",
            "Lịch chạy",
            "Gửi tin nhắn",
            "Thư viện ảnh",
            "Gửi báo cáo",
            "Lịch sử gửi tin",
            "Quét profile",
            "Soạn tin nhắn",
            "Xem trước lượt",
            "Thiết lập lượt mặc định",
            "Mở config",
            "Mở thư mục dữ liệu",
            "Nhật ký hệ thống",
            "Chẩn đoán worker",
            "Kiểm tra cập nhật",
            "Mở tất cả cửa sổ Telegram",
        ];
        let mut chosen = None;
        if let Some(query) = self.palette.as_mut() {
            ui.scope(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(query)
                        .id(egui::Id::new("palette-query"))
                        .desired_width(f32::INFINITY)
                        .hint_text("Tìm lệnh · Enter mở kết quả đầu"),
                );
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                egui::ScrollArea::vertical()
                    .max_height(210.)
                    .show(ui, |ui| {
                        let filter = query.to_lowercase();
                        for (index, label) in ACTIONS
                            .iter()
                            .enumerate()
                            .filter(|(_, label)| label.to_lowercase().contains(&filter))
                        {
                            if (enter && chosen.is_none())
                                || ui.selectable_label(false, *label).clicked()
                            {
                                chosen = Some(index);
                            }
                        }
                    });
                if response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    chosen = Some(usize::MAX);
                }
            });
        }
        if let Some(index) = chosen {
            self.palette = None;
            match index {
                0..=8 => {
                    self.node = Some(index);
                    self.inspector = true;
                }
                9 => self.node_action(ctx, 0),
                10 => self.node_action(ctx, 2),
                11 => self.preview(),
                12 => self.select(3),
                13 => {
                    self.outcome(platform::open(&Config::path(&self.root)), "Đã mở config");
                }
                14 => {
                    self.outcome(platform::open(&self.root), "Đã mở thư mục dữ liệu");
                }
                15 => self.logs = true,
                16 => self.task(Task::Diagnose),
                17 => self.task(Task::Updates),
                18 => {
                    self.select(0);
                    self.launch_desktop(None);
                }
                _ => (),
            }
        }
    }
    fn toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(Color32::BLACK)
                    .inner_margin(egui::Margin::symmetric(18, 11)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("BG_PR3A")
                            .size(19.)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.label(
                        RichText::new(if self.starting || self.metrics.running {
                            "● Đang chạy"
                        } else {
                            "● Sẵn sàng"
                        })
                        .small()
                        .color(bento::ACCENT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("Cấu hình", |ui| {
                            if ui.button("API Telegram").clicked() {
                                self.select(0);
                                self.api_open = true;
                                ui.close_menu();
                            }
                            if ui.button("Mở tệp").clicked() {
                                self.outcome(
                                    platform::open(&Config::path(&self.root)),
                                    "Đã mở config",
                                );
                                ui.close_menu();
                            }
                            if ui.button("Mở thư mục dữ liệu").clicked() {
                                self.outcome(platform::open(&self.root), "Đã mở thư mục dữ liệu");
                                ui.close_menu();
                            }
                            if ui.button("Kiểm tra cập nhật").clicked() {
                                self.task(Task::Updates);
                                ui.close_menu();
                            }
                            if ui.button("Mở trang phát hành").clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(
                                    "https://github.com/binhcazv4/tele-rs/releases",
                                ));
                                ui.close_menu();
                            }
                            if ui.button("Chẩn đoán").clicked() {
                                self.task(Task::Diagnose);
                                ui.close_menu();
                            }
                            if ui.button("Sao lưu dữ liệu…").clicked() {
                                self.pick(Pick::Backup, ui.ctx());
                                ui.close_menu();
                            }
                            ui.checkbox(&mut self.cfg.ui.tray_enabled, "Bật biểu tượng khay");
                            if ui.button("Nạp lại").clicked() {
                                self.reload();
                                ui.close_menu();
                            }
                            if ui.button("Lưu ngay").clicked() {
                                self.save_config();
                                ui.close_menu();
                            }
                        });
                        if ui.button("Ctrl + K").clicked() {
                            self.toggle_palette(ctx);
                        }
                    });
                });
            });
    }

    fn report(&mut self, ui: &mut egui::Ui) {
        components::heading(ui, "Tài khoản báo cáo");
        let identity = report::identity(&self.db).ok().flatten();
        let target = report::target(&self.db).ok().flatten();
        if let Some(info) = &identity {
            self.avatar(ui, info["avatar"].as_str().unwrap_or(""));
            ui.label(format!(
                "{} · @{} · Đã xác thực",
                info["title"].as_str().unwrap_or(""),
                info["username"].as_str().unwrap_or("")
            ));
        } else if ui.button("Đăng nhập bằng QR").clicked() {
            self.task(Task::Qr);
        }
        if let Some(info) = self.qr.as_ref() {
            match info["state"].as_str() {
                Some("qr") => {
                    if let Some(code) = info["url"]
                        .as_str()
                        .and_then(|url| qrcode::QrCode::new(url.as_bytes()).ok())
                    {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(200., 200.), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 0., Color32::WHITE);
                        let unit = 200. / (code.width() + 8) as f32;
                        for y in 0..code.width() {
                            for x in 0..code.width() {
                                if code[(x, y)] == qrcode::Color::Dark {
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(
                                            rect.min
                                                + egui::vec2(
                                                    (x + 4) as f32 * unit,
                                                    (y + 4) as f32 * unit,
                                                ),
                                            egui::vec2(unit, unit),
                                        ),
                                        0.,
                                        Color32::BLACK,
                                    );
                                }
                            }
                        }
                        ui.label("Quét qua Telegram → Thiết bị. Mã tự làm mới.");
                    }
                }
                Some("2fa") => {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.password)
                            .password(true)
                            .hint_text("Mật khẩu 2FA"),
                    );
                    if ui.button("Xác thực 2FA").clicked() && !self.password.is_empty() {
                        let secret = std::mem::take(&mut self.password);
                        self.task(Task::Password(secret));
                    }
                }
                _ => (),
            }
        }
        if self.qr.is_some() || report::identity(&self.db).ok().flatten().is_some() {
            ui.menu_button("Tài khoản", |ui| {
                if ui.button("Đăng xuất / đổi tài khoản").clicked() {
                    self.cfg.report.enabled = false;
                    self.task(Task::Logout);
                    ui.close_menu();
                }
            });
        }
        components::heading(ui, "Nhóm nhận báo cáo");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.report_link)
                    .desired_width((ui.available_width() - 55.).max(40.))
                    .hint_text("Liên kết nhóm nhận"),
            );
            if ui.button("Dán").clicked()
                && let Some(value) = self.paste()
            {
                self.report_link = value.trim().into();
            }
        });
        ui.checkbox(
            &mut self.report_allowed,
            "Tôi cho phép gửi báo cáo vào nhóm này",
        );
        if ui
            .add_enabled(
                self.report_allowed && !self.report_link.trim().is_empty(),
                egui::Button::new("Xác minh và lưu nhóm"),
            )
            .clicked()
        {
            self.task(Task::Target(self.report_link.clone()));
            self.report_allowed = false;
        }
        if let Some(info) = &target {
            self.avatar(ui, info["avatar"].as_str().unwrap_or(""));
            ui.label(format!(
                "{} · ID {}",
                info["title"].as_str().unwrap_or(""),
                info["peer"]
            ));
        }
        components::heading(ui, "Thiết lập gửi");
        ui.add_enabled(
            identity.is_some() && target.is_some(),
            egui::Checkbox::new(&mut self.cfg.report.enabled, "Tự động gửi báo cáo"),
        );
        components::segmented(
            ui,
            &mut self.cfg.report.timing,
            &[
                (core::ReportTiming::AfterRun, "Sau lượt"),
                (core::ReportTiming::AfterCapture, "Sau chụp ảnh"),
                (core::ReportTiming::Daily, "Cuối ngày"),
            ],
        );
        egui::ComboBox::from_id_salt("report-images")
            .selected_text(match self.cfg.report.images {
                core::ReportImages::Individual => "Ảnh riêng",
                core::ReportImages::Combined => "Ảnh tổng hợp",
                core::ReportImages::Both => "Cả hai",
            })
            .show_ui(ui, |ui| {
                for (value, label) in [
                    (core::ReportImages::Individual, "Ảnh riêng"),
                    (core::ReportImages::Combined, "Ảnh tổng hợp"),
                    (core::ReportImages::Both, "Cả hai"),
                ] {
                    ui.selectable_value(&mut self.cfg.report.images, value, label);
                }
            });
        ui.checkbox(&mut self.cfg.report.summary, "Kèm tổng kết");
        ui.checkbox(&mut self.cfg.report.as_file, "Gửi ảnh dạng file");
        if self.cfg.report.timing == core::ReportTiming::Daily {
            ui.horizontal(|ui| components::time(ui, &mut self.cfg.report.daily_time));
        }
        components::heading(ui, "Xem trước và gửi thử");
        ui.horizontal(|ui| {
            if ui.button("Xem trước").clicked() {
                self.report_preview = !self.report_preview;
            }
            if ui
                .add_enabled(self.test_allowed, egui::Button::new("Gửi thử"))
                .clicked()
            {
                self.task(Task::Test);
                self.test_allowed = false;
            }
        });
        if target.is_some() {
            ui.checkbox(
                &mut self.test_allowed,
                "Duyệt gửi một tin thử vào nhóm đã lưu",
            );
        }
        if self.report_preview {
            match report::summary(
                &self.db,
                &self.cfg,
                None,
                Some(self.cfg.local(Utc::now()).date_naive()),
                Utc::now(),
            ) {
                Ok(value) => {
                    ui.label(value);
                }
                Err(error) => {
                    ui.colored_label(Color32::LIGHT_RED, error.to_string());
                }
            }
        }
        ui.collapsing("Nâng cao", |ui| {
            if components::path(ui, &mut self.cfg.report.output_directory, "Thư mục báo cáo") {
                self.pick(Pick::ReportDir, ui.ctx());
            }
            ui.label("Mẫu tổng kết");
            ui.text_edit_multiline(&mut self.cfg.report.template);
            components::heading(ui, "Kiểm thử báo cáo có ảnh");
            self.report_test_ui(ui);
            components::heading(ui, "Lịch sử gửi và đối soát");
            let items = report::history(&self.db).unwrap_or_default();
            for item in items.into_iter().take(10) {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "#{} · {} · {} ảnh",
                        item.id,
                        local_state(&item.state),
                        item.images
                    ));
                    if matches!(item.state.as_str(), "failed" | "uncertain" | "sending")
                        && ui.small_button("Gửi lại / đối soát").clicked()
                    {
                        self.task(Task::Retry(item.id));
                    }
                });
            }
        });
    }
}

fn local_state(state: &str) -> &str {
    match state {
        "member" => "Đã tham gia",
        "not_member" => "Chưa tham gia",
        "unknown" => "Chưa xác minh",
        "queued" | "pending" => "Đang chờ",
        "completed" => "Hoàn tất",
        "running" => "Đang chạy",
        "blocked" => "Đã chặn",
        "interrupted" => "Gián đoạn",
        "stopped" => "Đã dừng",
        "unverified" => "Chưa xác minh",
        "sending" => "Đang gửi",
        "sent" | "confirmed" => "Đã xác nhận",
        "uncertain" => "Cần đối soát",
        "failed" => "Có lỗi",
        _ => state,
    }
}

fn button_primary(label: &str) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(label)
            .strong()
            .color(Color32::from_rgb(11, 36, 27)),
    )
    .fill(bento::ACCENT)
    .stroke(egui::Stroke::new(2., bento::ACCENT))
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.cfg.ui.tray_enabled && self.tray.is_none() {
            match tray::Tray::start(ctx) {
                Ok(tray) => self.tray = Some(tray),
                Err(error) => {
                    self.note = error.to_string();
                    self.cfg.ui.tray_enabled = false;
                }
            }
        } else if !self.cfg.ui.tray_enabled {
            self.tray = None;
        }
        let refocused = ctx.input(|i| {
            i.events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(true)))
        });
        if refocused
            && toml::to_string(&self.cfg).is_ok_and(|cfg| cfg == self.saved)
            && let Ok(config) = Config::load(&self.root)
            && toml::to_string(&config).is_ok_and(|cfg| cfg != self.saved)
        {
            self.reload();
        }
        while let Ok((path, pixels)) = self.avatar_result.try_recv() {
            self.pending_avatars.remove(&path);
            if self.avatars.len() >= 128 {
                self.avatars.pop_first();
            }
            let texture =
                pixels.map(|pixels| ctx.load_texture(&path, pixels, egui::TextureOptions::LINEAR));
            self.avatars.insert(path, texture);
        }
        self.handle_picker();
        while let Ok(message) = self.rx.try_recv() {
            self.refreshed = None;
            match message {
                Reply::DesktopProgress(done, total, status) => {
                    self.desktop_count = (done, total);
                    if matches!(status.state.as_str(), "started" | "reused" | "failed")
                        && status.account != 0
                        && !self.desktop_manage_pending
                        && !self.desktop_retry_targets.contains(&status.account)
                    {
                        self.desktop_retry_targets.push(status.account);
                    }
                    if status.account == 0 {
                        if status.state == "arranging" {
                            self.desktop_arrange_only = true;
                        }
                        self.desktop_phase = status.detail;
                    } else if let Some(item) = self
                        .desktop_statuses
                        .iter_mut()
                        .find(|item| item.account == status.account)
                    {
                        *item = status;
                    } else {
                        self.desktop_statuses.push(status);
                    }
                }
                Reply::Monitors(monitors) => self.desktop_monitors = monitors,
                Reply::DesktopDone(error) => {
                    let opening = self.desktop_cancel.take().is_some();
                    self.desktop_manage_pending = false;
                    let incomplete = self.desktop_statuses.iter().any(|item| {
                        matches!(
                            item.state.as_str(),
                            "failed" | "skipped" | "timeout" | "cancelled"
                        )
                    });
                    self.desktop_issue = error.or_else(|| {
                        incomplete
                            .then(|| "Một số profile chưa hoàn tất. Xem chi tiết bên dưới".into())
                    });
                    self.desktop_phase = if self.desktop_issue.is_some() {
                        "Chưa hoàn tất".into()
                    } else if self.desktop_statuses.is_empty() {
                        "Không có cửa sổ phù hợp".into()
                    } else if opening
                        && self
                            .desktop_statuses
                            .iter()
                            .all(|item| matches!(item.state.as_str(), "started" | "reused"))
                    {
                        "Đã mở hoặc dùng lại tiến trình".into()
                    } else {
                        "Hoàn tất".into()
                    };
                    self.note = self
                        .desktop_issue
                        .clone()
                        .unwrap_or_else(|| self.desktop_phase.clone());
                }
                Reply::CaptureTest(capture) => {
                    self.note = "Đã lưu ảnh cửa sổ thử".into();
                    self.test_capture = Some(capture);
                }
                Reply::Started => self.note = "Đang chạy lượt…".into(),
                Reply::GroupImportSummary(summary) => {
                    self.note = "Đã lưu danh sách nhóm".into();
                    self.group_import_summary = Some(summary);
                }
                Reply::CheckedGroups(text) => {
                    self.checking_groups = false;
                    self.note = text;
                    self.refreshed = None;
                }
                Reply::MembershipDone(error) => {
                    self.membership_running = false;
                    self.membership_error = error;
                    self.note = self.membership_error.clone().unwrap_or_else(|| {
                        core::membership::latest(&self.db).ok().flatten()
                            .map_or_else(|| "Chưa có nhóm cần tham gia".into(), |job| {
                                if job.total == 0 { "Chưa có nhóm cần tham gia trong phạm vi được phép".into() }
                                else { format!("Tham gia nhóm · {} đã tham gia · {} chờ duyệt hoặc đối chiếu · {} lỗi",job.joined,job.pending,job.errors) }
                            })
                    });
                }
                Reply::Preview(review) => {
                    self.note = "Đã tạo bản xem trước".into();
                    self.review = Some(review);
                }
                Reply::Profiles(profiles) => {
                    self.profiles = profiles;
                    self.note = "Đã quét profile".into();
                }
                Reply::Message(text) => {
                    self.starting = false;
                    self.note = text;
                }
                Reply::Diagnostics(info) => {
                    self.diagnostics = Some(format!(
                        "BG_PR3A {} ({}) · {} · Python {} · Telethon {} · session {} · SQLite {} · vendor {}",
                        env!("CARGO_PKG_VERSION"),
                        env!("BG_PR3A_BUILD_COMMIT"),
                        platform::display_server(),
                        info["python"],
                        info["version"],
                        info["session_schema"],
                        info["sqlite"],
                        info["vendor"]
                    ));
                    self.note = "Đã kiểm tra worker".into();
                }
                Reply::Qr(info) => {
                    if info["state"] == "ready" {
                        self.note = "Đăng nhập báo cáo thành công".into();
                    }
                    self.qr = if info["state"] == "login_required" {
                        None
                    } else {
                        Some(info)
                    };
                }
            }
        }
        let ctrl = egui::Modifiers::CTRL;
        let shortcut = |modifiers, key| ctx.input_mut(|i| i.consume_key(modifiers, key));
        if shortcut(ctrl, egui::Key::P) {
            self.preview();
        }
        if shortcut(ctrl, egui::Key::L) {
            self.logs = !self.logs;
        }
        if shortcut(ctrl, egui::Key::Comma) {
            self.select(0);
            self.api_open = true;
        }
        if shortcut(ctrl, egui::Key::K) {
            self.toggle_palette(ctx);
        }
        if !ctx.wants_keyboard_input() {
            if shortcut(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Z) {
                self.undo_order(true);
            } else if shortcut(ctrl, egui::Key::Z) {
                self.undo_order(false);
            }
        }
        if refocused
            || self
                .refreshed
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
        {
            self.metrics = Dashboard::load(&self.db, &self.cfg).unwrap_or_default();
            self.refreshed = Some(Instant::now());
        }
        if self.starting || self.metrics.running || self.membership_running {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        self.toolbar(ctx);
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .small_button(if self.logs {
                        "⌄ Nhật ký hôm nay"
                    } else {
                        "› Nhật ký hôm nay"
                    })
                    .clicked()
                {
                    self.logs = !self.logs;
                }
                ui.label(if self.note.is_empty() {
                    "Sẵn sàng"
                } else {
                    &self.note
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(concat!("BG_PR3A / ", env!("CARGO_PKG_VERSION")))
                            .small()
                            .color(bento::MUTED),
                    );
                });
            })
        });
        if self.palette.is_some() || self.diagnostics.is_some() {
            egui::TopBottomPanel::top("tools-inline").show(ctx, |ui| {
                self.command_palette(ctx, ui);
                if let Some(text) = self.diagnostics.clone() {
                    ui.label(&text);
                    ui.horizontal(|ui| {
                        if ui.button("Sao chép chẩn đoán").clicked() {
                            ui.ctx().copy_text(text);
                        }
                        if ui.button("Đóng").clicked() {
                            self.diagnostics = None;
                        }
                    });
                }
            });
        }
        if self.logs {
            egui::TopBottomPanel::bottom("log-list")
                .resizable(true)
                .default_height(180.)
                .show(ctx, |ui| {
                    let lines = self
                        .day
                        .parse::<NaiveDate>()
                        .ok()
                        .and_then(|day| {
                            core::read_logs(&self.root, day, &self.log_filter, 1500)
                                .ok()
                                .map(|mut lines| {
                                    let level =
                                        ["", "debug", "info", "warn", "error"][self.level_filter];
                                    if !level.is_empty() {
                                        lines.retain(|line| {
                                            line.to_lowercase()
                                                .contains(&format!("\"level\":\"{level}\""))
                                        });
                                    }
                                    lines
                                })
                        })
                        .unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.day).desired_width(100.));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.log_filter)
                                .hint_text("Lọc nội dung, level, module hoặc run"),
                        );
                        ui.checkbox(&mut self.log_tail, "Tự cuộn");
                        if ui.button("Copy").clicked() {
                            ctx.copy_text(lines.join("\n"));
                        }
                        if ui.button("Thư mục log").clicked() {
                            self.outcome(
                                platform::open(&self.root.join("logs")),
                                "Đã mở thư mục log",
                            );
                        }
                    });
                    components::segmented(
                        ui,
                        &mut self.level_filter,
                        &[
                            (0, "Tất cả"),
                            (1, "DEBUG"),
                            (2, "INFO"),
                            (3, "WARN"),
                            (4, "ERROR"),
                        ],
                    );
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(self.log_tail)
                        .show_rows(ui, 19., lines.len(), |ui, range| {
                            for line in &lines[range] {
                                ui.monospace(line);
                            }
                        });
                });
        }
        self.dashboard(ctx);
        let state = UiState {
            module: self.node.unwrap_or(1),
            inspector: self.inspector,
            filter: self.filter,
            group_query: self.query.clone(),
            sort_by_name: self.reverse,
        };
        if state != self.saved_ui
            && !ctx.wants_keyboard_input()
            && let Ok(bytes) = serde_json::to_vec(&state)
            && core::atomic(&self.root.join("ui-state.json"), &bytes).is_ok()
        {
            self.saved_ui = state;
        }
        if self.cfg.general.auto_save
            && let Ok(text) = toml::to_string(&self.cfg)
            && text != self.saved
        {
            let time = self.last_config_change.get_or_insert_with(Instant::now);
            if time.elapsed() >= Duration::from_millis(400) {
                if !Config::path(&self.root).exists() || Config::load(&self.root).is_ok() {
                    self.save_config();
                } else {
                    self.note =
                        "Config trên đĩa không hợp lệ. Sửa rồi nạp lại hoặc bấm Lưu config.".into();
                    self.last_config_change = None;
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(410));
            }
        }
    }
}
