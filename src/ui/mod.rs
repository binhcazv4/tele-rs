mod canvas;
mod components;
mod service;
mod tray;

use crate::{
    Result,
    core::{self, Config, Plan, PostData, report, scheduler},
    database as db, platform,
};
use canvas::{Layout, NODES};
use chrono::{NaiveDate, Utc};
use components::Pick;
use eframe::egui::{self, Color32, RichText};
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
            .with_inner_size([1460., 880.])
            .with_min_inner_size([850., 530.])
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

struct App {
    tray: Option<tray::Tray>,
    icon_textures: [egui::TextureHandle; NODES.len()],
    picker: Option<(Pick, Receiver<Vec<PathBuf>>)>,
    picker_dir: Option<PathBuf>,
    reveal_hash: bool,
    palette: Option<String>,
    redo: Vec<Layout>,
    stats_open: bool,
    diagnostics: Option<String>,
    post_search: String,
    post_selection: Option<std::ops::Range<usize>>,
    draft_snapshot: String,
    variable_key: String,
    capture_filter: String,
    level_filter: usize,
    root: PathBuf,
    db: Connection,
    cfg: Config,
    saved: String,
    last_config_change: Option<Instant>,
    layout: Layout,
    saved_layout: Layout,
    undo: Vec<Layout>,
    node: Option<usize>,
    inspector: bool,
    logs: bool,
    note: String,
    input: String,
    clipboard: Option<arboard::Clipboard>,
    join: bool,
    join_ok: bool,
    account: Option<i64>,
    profiles: Vec<core::Profile>,
    profiles_dir: String,
    query: String,
    filter: usize,
    reverse: bool,
    group: Option<i64>,
    scope: String,
    group_notes: String,
    groups_marked: std::collections::BTreeSet<i64>,
    delete: bool,
    post_id: Option<i64>,
    post: PostData,
    variables: String,
    import: String,
    preset_id: String,
    preset_title: String,
    preset_body: String,
    plan: Option<Plan>,
    approved: Option<i64>,
    confirm: bool,
    new_cycle: bool,
    schedule_mode: usize,
    schedule_date: NaiveDate,
    schedule_days: [bool; 7],
    schedule_times: Vec<chrono::NaiveTime>,
    schedule_approval: bool,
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
        style.visuals.panel_fill = Color32::from_gray(10);
        style.visuals.extreme_bg_color = Color32::BLACK;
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
        style.visuals.override_text_color = Some(Color32::from_gray(234));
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
        let layout: Layout = fs::read(root.join("layout.json"))
            .ok()
            .and_then(|x| serde_json::from_slice::<Layout>(&x).ok())
            .filter(Layout::valid)
            .unwrap_or_default();
        let (tx, rx) = service::start(root.clone(), cc.egui_ctx.clone());
        let today = cfg.local(Utc::now()).date_naive();
        let picker_dir = fs::read_to_string(root.join("picker-dir"))
            .ok()
            .map(PathBuf::from);
        let icon_textures = canvas::load_icons(&cc.egui_ctx);
        let draft = fs::read(root.join("draft.json"))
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
                    let image = image::open(&path).ok()?.thumbnail(96, 96).into_rgba8();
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
        Self {
            tray: None,
            icon_textures,
            picker: None,
            picker_dir,
            reveal_hash: false,
            palette: None,
            redo: vec![],
            stats_open: true,
            diagnostics: None,
            post_search: String::new(),
            capture_filter: String::new(),
            level_filter: 0,
            saved: toml::to_string(&cfg).unwrap_or_default(),
            profiles_dir: cfg.telegram.profiles_directory.clone(),
            join: cfg.groups.auto_join_after_authorized_import,
            schedule_times: cfg.schedule.times.clone(),
            root,
            db,
            cfg,
            last_config_change: None,
            saved_layout: layout.clone(),
            layout,
            undo: vec![],
            node: Some(1),
            inspector: true,
            logs: false,
            note: String::new(),
            input: String::new(),
            clipboard: arboard::Clipboard::new().ok(),
            join_ok: false,
            account: None,
            profiles: vec![],
            query: String::new(),
            filter: 0,
            reverse: false,
            group: None,
            scope: String::new(),
            group_notes: String::new(),
            groups_marked: Default::default(),
            delete: false,
            post_id: None,
            draft_snapshot: serde_json::to_string(&draft).unwrap_or_default(),
            post_selection: None,
            variable_key: String::new(),
            post: draft,
            variables: "{}".into(),
            import: String::new(),
            preset_id: String::new(),
            preset_title: String::new(),
            preset_body: String::new(),
            plan: None,
            approved: None,
            confirm: false,
            new_cycle: false,
            schedule_mode: 0,
            schedule_date: today,
            schedule_days: [true, true, true, true, true, false, false],
            schedule_approval: false,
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
    fn preview(&mut self) {
        if let Some(plan) = self.outcome(
            core::preview(&self.db, &self.cfg, Utc::now()),
            "Đã tạo bản xem trước",
        ) {
            self.plan = Some(plan);
            self.approved = None;
            self.confirm = false;
            self.node = Some(5);
            self.inspector = true;
        }
    }
    fn reload(&mut self) {
        if let Some(cfg) = self.outcome(Config::load(&self.root), "Đã nạp cấu hình") {
            self.saved = toml::to_string(&cfg).unwrap_or_default();
            self.profiles_dir = cfg.telegram.profiles_directory.clone();
            self.schedule_times = cfg.schedule.times.clone();
            self.cfg = cfg;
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
            self.saved = toml::to_string(&self.cfg).unwrap_or_default();
        }
        self.last_config_change = None;
    }
    fn save_layout(&mut self) {
        if self.saved_layout == self.layout {
            return;
        }
        if !self.layout.valid() {
            return;
        }
        self.undo.push(self.saved_layout.clone());
        self.redo.clear();
        if self.undo.len() > 50 {
            self.undo.remove(0);
        }
        self.saved_layout = self.layout.clone();
        if let Ok(data) = serde_json::to_vec(&self.layout) {
            let _ = core::atomic(&self.root.join("layout.json"), &data);
        }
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
    fn accounts(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("API Telegram").strong());
        ui.horizontal(|ui| {
            ui.label("API ID");
            ui.add(egui::DragValue::new(&mut self.cfg.telegram.api_id).range(0..=i32::MAX as u32));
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
        ui.separator();
        ui.label(RichText::new("Profile đăng bài").strong());
        if components::path(ui, &mut self.profiles_dir, "Thư mục cha chứa profile") {
            self.pick(Pick::Profiles, ui.ctx());
        }
        if ui.button("Quét / làm mới profile").clicked() {
            self.scan_profiles();
        }
        ui.collapsing("Nâng cao", |ui| {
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
        let pending = self
            .profiles
            .iter()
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
        let accounts = db::accounts(&self.db).unwrap_or_default();
        egui::ScrollArea::vertical()
            .id_salt("account-list")
            .max_height(280.)
            .show_rows(ui, 45., accounts.len(), |ui, range| {
                for account in &accounts[range] {
                    ui.horizontal(|ui| {
                        if account.avatar.is_empty() {
                            ui.label(
                                RichText::new(
                                    account.title.chars().next().unwrap_or('?').to_string(),
                                )
                                .size(21.)
                                .color(canvas::ACCENT),
                            );
                        } else {
                            self.avatar(ui, &account.avatar);
                        }
                        ui.vertical(|ui| {
                            ui.radio_value(&mut self.account, Some(account.id), &account.title);
                            ui.label(
                                RichText::new(if account.username.is_empty() {
                                    if account.ready {
                                        "Sẵn sàng".into()
                                    } else {
                                        "Đã tắt".into()
                                    }
                                } else {
                                    format!("@{}", account.username)
                                })
                                .small()
                                .color(canvas::MUTED),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut ready = account.ready;
                            if ui
                                .checkbox(&mut ready, "")
                                .on_hover_text("Cho phép dùng")
                                .changed()
                            {
                                self.outcome(
                                    self.db
                                        .execute(
                                            "UPDATE accounts SET ready=? WHERE id=?",
                                            params![ready, account.id],
                                        )
                                        .map_err(Into::into),
                                    "Đã lưu tài khoản",
                                );
                            }
                        });
                    });
                }
            });
    }

    fn groups(&mut self, ui: &mut egui::Ui) {
        ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .desired_width(f32::INFINITY)
                .hint_text("Tìm nhóm theo tên hoặc liên kết"),
        );
        ui.horizontal(|ui| {
            for (i, filter) in ["Tất cả", "Đã đăng", "Chờ", "Lỗi"].into_iter().enumerate()
            {
                ui.selectable_value(&mut self.filter, i, filter);
            }
        });
        if ui
            .button(if self.reverse {
                "Tên: Z → A"
            } else {
                "Tên: A → Z"
            })
            .clicked()
        {
            self.reverse = !self.reverse;
        }

        let mut rows = db::groups(&self.db).unwrap_or_default();
        let q = self.query.to_lowercase();
        rows.retain(|g| {
            (g.title.to_lowercase().contains(&q) || g.input.to_lowercase().contains(&q))
                && match self.filter {
                    1 => g.state.as_deref() == Some("confirmed"),
                    2 => g.state.is_none(),
                    3 => matches!(g.state.as_deref(), Some("failed" | "uncertain")),
                    _ => true,
                }
        });
        if self.reverse {
            rows.reverse();
        }
        if !self.groups_marked.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Đã chọn {}", self.groups_marked.len()));
                for (enabled, label) in [
                    (true, "Bật các nhóm đã chọn"),
                    (false, "Tắt các nhóm đã chọn"),
                ] {
                    if ui.small_button(label).clicked() {
                        let result = (|| -> Result<()> {
                            let tx = self.db.transaction()?;
                            for group in &self.groups_marked {
                                tx.execute(
                                    "UPDATE groups SET enabled=? WHERE id=?",
                                    params![enabled, group],
                                )?;
                            }
                            tx.commit()?;
                            Ok(())
                        })();
                        self.outcome(result, "Đã lưu trạng thái nhóm");
                    }
                }
                if ui.small_button("Bỏ chọn").clicked() {
                    self.groups_marked.clear();
                }
            });
        }
        if rows.is_empty() {
            components::empty(
                ui,
                "Chưa có nhóm phù hợp. Dán liên kết nhóm vào thanh công cụ để thêm.",
            );
        }
        egui::ScrollArea::vertical()
            .id_salt("group-list")
            .max_height(225.)
            .show_rows(ui, 38., rows.len(), |ui, range| {
                for g in &rows[range] {
                    ui.horizontal(|ui| {
                        self.avatar(ui, &g.avatar);
                        let mut marked = self.groups_marked.contains(&g.id);
                        if ui
                            .checkbox(&mut marked, "")
                            .on_hover_text("Chọn nhóm cho thao tác nhiều dòng")
                            .changed()
                        {
                            if marked {
                                self.groups_marked.insert(g.id);
                            } else {
                                self.groups_marked.remove(&g.id);
                            }
                        }
                        ui.label(if g.account.is_some() && g.enabled {
                            "Đã duyệt"
                        } else if !g.enabled {
                            "Đã tắt"
                        } else {
                            "Chưa duyệt"
                        });
                        if ui
                            .selectable_label(
                                self.group == Some(g.id),
                                if g.title.is_empty() {
                                    &g.input
                                } else {
                                    &g.title
                                },
                            )
                            .clicked()
                        {
                            self.group = Some(g.id);
                            self.scope = g.scope.clone().unwrap_or_default();
                            self.group_notes = g.notes.clone();
                            self.delete = false;
                        }
                    });
                }
            });
        if let Some(g) = rows.iter().find(|g| self.group == Some(g.id)) {
            ui.separator();
            self.avatar(ui, &g.avatar);
            ui.label(format!(
                "{} · {} · {}",
                local_state(&g.membership),
                local_state(g.state.as_deref().unwrap_or("chờ")),
                g.last_sent.as_deref().unwrap_or("chưa đăng")
            ));
            ui.label(&g.input);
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
            ui.label("Bằng chứng và phạm vi quyền đăng của tài khoản đã chọn");
            ui.text_edit_multiline(&mut self.scope);
            if let Some(account) = self.account
                && ui
                    .button(format!("Xác nhận quyền cho ID {account}"))
                    .clicked()
            {
                let result = db::authorize(&mut self.db, g.id, account, &self.scope);
                self.outcome(result, "Đã lưu quyền nhóm");
            }
            if ui.button("Thu hồi quyền").clicked() {
                self.outcome(db::revoke(&self.db, g.id), "Đã thu hồi quyền");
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
        components::input(ui, &mut self.post_search, "Tìm bài theo tiêu đề");
        let term = self.post_search.to_lowercase();
        let posts = db::posts(&self.db)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, p, _)| p.title.to_lowercase().contains(&term))
            .collect::<Vec<_>>();
        egui::ScrollArea::vertical()
            .id_salt("posts-list")
            .max_height(128.)
            .show_rows(ui, 28., posts.len(), |ui, range| {
                for (id, post, unused) in &posts[range] {
                    if ui
                        .selectable_label(
                            self.post_id == Some(*id),
                            format!(
                                "{} · {}",
                                post.title,
                                if *unused { "Chưa dùng" } else { "Đã dùng" }
                            ),
                        )
                        .clicked()
                    {
                        self.post_id = Some(*id);
                        self.post = post.clone();
                        self.variables =
                            serde_json::to_string_pretty(&post.variables).unwrap_or_default();
                    }
                }
            });
        ui.horizontal(|ui| {
            if ui.button("Bài mới").clicked() {
                self.new_post();
            }
            if ui
                .add_enabled(!self.post.title.is_empty(), egui::Button::new("Nhân bản"))
                .clicked()
            {
                self.post_id = None;
                self.post.title.push_str(" (bản sao)");
            }
        });
        components::heading(ui, "Soạn bài");
        components::input(ui, &mut self.post.title, "Tiêu đề");
        if self.post.preset.is_empty() {
            self.post.preset = self.cfg.posts.default_preset.clone();
        }
        let presets = self
            .db
            .prepare("SELECT id,title,body FROM presets ORDER BY id")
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
        let mut format = None;
        ui.horizontal_wrapped(|ui| {
            for (label, open, close) in [
                ("Đậm", "**", "**"),
                ("Nghiêng", "*", "*"),
                ("Gạch dưới", "__", "__"),
                ("Gạch ngang", "~~", "~~"),
                ("Liên kết", "[", "](https://example.com)"),
            ] {
                if ui.small_button(label).clicked() {
                    format = Some((open, close));
                }
            }
        });
        let response = egui::TextEdit::multiline(&mut self.post.content)
            .desired_width(f32::INFINITY)
            .desired_rows(6)
            .hint_text("Nội dung tin nhắn")
            .show(ui);
        if let Some(range) = response.cursor_range {
            self.post_selection = Some(range.as_sorted_char_range());
        }
        if let Some((open, close)) = format {
            let text = &mut self.post.content;
            let range = self.post_selection.clone().unwrap_or_else(|| {
                let n = text.chars().count();
                n..n
            });
            let start = text
                .char_indices()
                .nth(range.start)
                .map_or(text.len(), |(i, _)| i);
            let end = text
                .char_indices()
                .nth(range.end)
                .map_or(text.len(), |(i, _)| i);
            let formatted = format!("{open}{}{close}", &text[start..end]);
            text.replace_range(start..end, &formatted);
            self.post.formatting = true;
        }

        components::heading(ui, "Biến");
        let mut change = None;
        for (key, value) in &mut self.post.variables {
            ui.push_id(key, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{{{{{key}}}}}"));
                    if ui.small_button("Xóa").clicked() {
                        change = Some(key.clone());
                    }
                });
                match value {
                    core::Variable::Text(text) => {
                        components::input(ui, text, "Giá trị");
                    }
                    core::Variable::Link { label, url } => {
                        components::input(ui, label, "Chữ hiển thị");
                        components::input(ui, url, "https://…");
                    }
                }
            });
        }
        if let Some(key) = change {
            self.post.variables.remove(&key);
        }
        components::input(ui, &mut self.variable_key, "Tên biến");
        ui.horizontal(|ui| {
            let key = self.variable_key.trim().to_owned();
            let enabled = !key.is_empty()
                && key.chars().all(|c| c.is_alphanumeric() || c == '_')
                && !self.post.variables.contains_key(&key);
            if ui
                .add_enabled(enabled, egui::Button::new("Thêm văn bản"))
                .clicked()
            {
                self.post
                    .variables
                    .insert(key.clone(), core::Variable::Text(String::new()));
                self.variable_key.clear();
            }
            if ui
                .add_enabled(enabled, egui::Button::new("Thêm liên kết"))
                .clicked()
            {
                self.post.variables.insert(
                    key,
                    core::Variable::Link {
                        label: String::new(),
                        url: String::new(),
                    },
                );
                self.variable_key.clear();
            }
        });

        components::heading(ui, "Media");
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
                                .color(canvas::MUTED),
                            );
                        });
                }
                Err(error) => components::error(ui, &error.to_string()),
            });
        }
        if ui
            .add_enabled(
                preview.is_some_and(|item| item.is_ok()),
                button_primary("Lưu phiên bản"),
            )
            .clicked()
        {
            let result = db::save_post(&mut self.db, self.post_id, &self.post);
            if let Some(id) = self.outcome(result, "Đã lưu bài") {
                self.post_id = Some(id);
            }
        }
        if self.post_id.is_none()
            && let Ok(text) = serde_json::to_string(&self.post)
            && text != self.draft_snapshot
            && core::atomic(&self.root.join("draft.json"), text.as_bytes()).is_ok()
        {
            self.draft_snapshot = text;
        }
        ui.collapsing("Nâng cao · preset và nhập hàng loạt",|ui|{
            for (id,title,body) in &presets {
                if ui.small_button(title).clicked(){self.preset_id=id.clone();self.preset_title=title.clone();self.preset_body=body.clone();}
            }
            components::input(ui,&mut self.preset_id,"Mã preset");
            components::input(ui,&mut self.preset_title,"Tiêu đề preset");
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
                    for post in &posts{db::save_post(&mut self.db,None,post)?;}
                    Ok(posts.len())
                })();
                self.outcome(result,"Đã nhập kho bài");
            }
            ui.add(egui::TextEdit::multiline(&mut self.variables).desired_width(f32::INFINITY).hint_text("Biến JSON"));
            ui.horizontal(|ui|{
                if ui.small_button("Xuất biến").clicked(){self.variables=serde_json::to_string_pretty(&self.post.variables).unwrap_or_default();}
                if ui.small_button("Áp dụng JSON").clicked(){
                    let parsed=serde_json::from_str(&self.variables).map_err(|_|"JSON biến không hợp lệ".into());
                    if let Some(variables)=self.outcome(parsed,"Đã áp dụng JSON"){self.post.variables=variables;}
                }
            });
        });
    }
    fn allocation(&mut self, ui: &mut egui::Ui) {
        components::heading(ui, "Nhóm mỗi lượt");
        components::stepper(ui, &mut self.cfg.campaign.groups_per_run, 1, 10_000);
        components::segmented(
            ui,
            &mut self.cfg.campaign.mode,
            &[
                (core::Mode::DifferentPostPerGroup, "Mỗi nhóm một bài"),
                (core::Mode::SamePost, "Dùng chung bài"),
            ],
        );
        if ui.button("Xem trước phân bổ").clicked() {
            self.preview();
        }
        ui.separator();
        ui.checkbox(&mut self.new_cycle, "Cho phép mở vòng xuất bản mới");
        if ui
            .add_enabled(self.new_cycle, egui::Button::new("Mở vòng mới"))
            .clicked()
        {
            self.outcome(
                self.db
                    .execute(
                        "INSERT INTO cycles(created) VALUES (?)",
                        [Utc::now().to_rfc3339()],
                    )
                    .map_err(Into::into),
                "Đã mở vòng mới. Cần xem trước và duyệt lượt.",
            );
            self.new_cycle = false;
        }
    }
    fn schedule(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.cfg.schedule.enabled, "Bật lịch chạy");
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
        let _ = ui.checkbox(&mut self.new_cycle, "Mở vòng mới cho từng khung đã duyệt");
        ui.checkbox(
            &mut self.schedule_approval,
            "Duyệt trước nhóm có quyền và bài hợp lệ trong kho",
        );
        if ui
            .add_enabled(
                self.schedule_approval,
                egui::Button::new("Lưu và duyệt lịch"),
            )
            .clicked()
        {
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
                scheduler::approve(&mut self.db, &self.cfg, kind, self.new_cycle)
            })();
            self.outcome(result, "Đã lưu lịch đã duyệt");
            self.schedule_approval = false;
        }
        if ui.button("Hủy lịch đã duyệt").clicked() {
            self.outcome(
                self.db
                    .execute("UPDATE schedules SET active=0 WHERE active=1", [])
                    .map_err(Into::into),
                "Đã hủy lịch",
            );
        }
    }
    fn publish(&mut self, ui: &mut egui::Ui) {
        if let Some(plan) = &self.plan {
            ui.label(format!(
                "Vòng {} · {} đích · {}",
                plan.cycle,
                plan.entries.len(),
                self.cfg.local(plan.created).format("%d/%m %H:%M")
            ));
            for entry in &plan.entries {
                ui.collapsing(format!("{} · {}", entry.group, entry.account_title), |ui| {
                    ui.label(format!(
                        "{} · {} · {}",
                        entry.peer, entry.preset, entry.scope
                    ));
                    ui.label(&entry.rendered.text);
                    for (label, url) in &entry.rendered.links {
                        ui.hyperlink_to(label, url);
                    }
                    for file in &entry.rendered.media {
                        ui.label(file);
                    }
                });
            }
            ui.collapsing("Đích bị loại", |ui| {
                for (group, why) in &plan.excluded {
                    ui.label(format!("{group} · {why}"));
                }
            });
            ui.checkbox(
                &mut self.confirm,
                "Tôi duyệt đúng nội dung và các đích trên",
            );
            if ui
                .add_enabled(
                    self.confirm && !plan.entries.is_empty(),
                    egui::Button::new("Duyệt lượt"),
                )
                .clicked()
            {
                let result = db::save_plan(&self.db, plan);
                self.approved = self.outcome(result, "Đã duyệt bản xem trước. Có thể Chạy.");
                self.confirm = false;
            }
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
        ui.radio_value(
            &mut self.cfg.capture.mode,
            core::CaptureMode::DesktopWhenSupported,
            "Ảnh Telegram Desktop khi khả dụng",
        );
        ui.radio_value(
            &mut self.cfg.capture.mode,
            core::CaptureMode::Receipt,
            "Biên nhận PNG từ metadata",
        );
        ui.label(format!(
            "Nền tảng {} · Có thể gắn ảnh Desktop đã đối chiếu",
            platform::display_server()
        ));
        if components::path(ui, &mut self.cfg.capture.output_directory, "Thư mục ảnh") {
            self.pick(Pick::CaptureDir, ui.ctx());
        }
        ui.add(
            egui::DragValue::new(&mut self.cfg.capture.windows_per_batch)
                .range(1..=20)
                .prefix("Ảnh mỗi batch "),
        );
        components::heading(ui, "Thư viện ảnh");
        components::input(
            ui,
            &mut self.capture_filter,
            "Lọc theo ngày, nhóm hoặc lượt",
        );
        let search = self.capture_filter.to_lowercase();
        let list=self.db.prepare("SELECT c.intent,c.status,c.path,r.sent,i.run,COALESCE(g.title,'') FROM captures c JOIN publish_results r ON r.intent=c.intent JOIN publish_intents i ON i.id=c.intent LEFT JOIN groups g ON i.peer=g.peer ORDER BY c.intent DESC LIMIT 250")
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
                                    if status == "verified_manual" {
                                        "Ảnh đã đối chiếu"
                                    } else {
                                        "Biên nhận metadata"
                                    }
                                ))
                                .small()
                                .color(canvas::MUTED),
                            );
                        });
                    });
                }
            });
        if let Some((_, _, path, _, _, _)) = list
            .iter()
            .find(|(id, _, _, _, _, _)| *id == self.capture_id)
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
            Pick::Import => self.import = text,
            Pick::ReportDir => self.cfg.report.output_directory = text,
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
        self.cfg.telegram.profiles_directory = self.profiles_dir.clone();
        if let Some(list) =
            self.outcome(core::scan(Path::new(&self.profiles_dir)), "Đã quét profile")
        {
            self.profiles = list;
        }
    }
    fn new_post(&mut self) {
        self.post_id = None;
        self.post = PostData {
            preset: self.cfg.posts.default_preset.clone(),
            ..Default::default()
        };
        self.variables = "{}".into();
        self.post_selection = None;
    }
    fn node_action(&mut self, ctx: &egui::Context, index: usize) {
        self.node = Some(index);
        self.inspector = true;
        match index {
            0 if !self.profiles_dir.trim().is_empty() => self.scan_profiles(),
            0 => ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("profiles-dir"))),
            1 => ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("group-input"))),
            2 => self.new_post(),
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
        let records = match report::recent_publications(&self.db) {
            Ok(records) => records,
            Err(error) => {
                ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
                return;
            }
        };
        let filter = ui.add(
            egui::TextEdit::singleline(&mut self.log_search)
                .desired_width(f32::INFINITY)
                .hint_text("Tìm theo tiêu đề, nhóm hoặc ID"),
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
                RichText::new(format!("Đã chọn {}", self.log_selected.len())).color(canvas::ACCENT),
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
        if records.is_empty() {
            ui.label(RichText::new("Không có bài đã đăng trong danh sách.").color(canvas::MUTED));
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
                                                "#{} · Lượt {} · {} · {}",
                                                item.id,
                                                item.run,
                                                item.group,
                                                self.cfg.local(item.sent).format("%d/%m %H:%M")
                                            ))
                                            .small()
                                            .color(canvas::MUTED),
                                        )
                                        .truncate(),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        if !item.link.is_empty() {
                                            ui.hyperlink_to("Bài gốc", &item.link);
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

    fn switch_layout(&mut self, redo: bool) {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(layout) = from.pop() {
            to.push(self.layout.clone());
            self.layout = layout.clone();
            self.saved_layout = layout;
            if let Ok(data) = serde_json::to_vec(&self.layout) {
                let _ = core::atomic(&self.root.join("layout.json"), &data);
            }
        }
    }
    fn command_palette(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        const ACTIONS: &[&str] = &[
            "Tài khoản và API",
            "Tìm nhóm",
            "Kho bài",
            "Phân bổ",
            "Lịch chạy",
            "Đăng bài",
            "Thư viện ảnh",
            "Gửi báo cáo",
            "Lịch sử bài đăng",
            "Quét profile",
            "Tạo bài mới",
            "Xem trước lượt",
            "Căn khung",
            "Mở config",
            "Mở thư mục dữ liệu",
            "Nhật ký hệ thống",
            "Chẩn đoán worker",
            "Kiểm tra cập nhật",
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
                12 => {
                    self.layout.fit();
                    self.save_layout();
                }
                13 => {
                    self.outcome(platform::open(&Config::path(&self.root)), "Đã mở config");
                }
                14 => {
                    self.outcome(platform::open(&self.root), "Đã mở thư mục dữ liệu");
                }
                15 => self.logs = true,
                16 => self.task(Task::Diagnose),
                17 => self.task(Task::Updates),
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
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(self.approved.is_some(), button_primary("Chạy lượt"))
                            .clicked()
                            && let Some(run) = self.approved.take()
                        {
                            self.task(Task::Run(run));
                        }
                        if ui.button("Xem trước").clicked() {
                            self.preview();
                        }
                        ui.menu_button("Điều khiển", |ui| {
                            for (label, action) in
                                [("Tạm dừng", "pause"), ("Tiếp tục", "go"), ("Dừng", "stop")]
                            {
                                if ui.button(label).clicked() {
                                    self.outcome(
                                        db::control(&self.db, action),
                                        "Đã cập nhật lệnh điều khiển",
                                    );
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.menu_button("Cấu hình", |ui| {
                            if ui.button("API Telegram").clicked() {
                                self.node = Some(0);
                                self.inspector = true;
                                ctx.memory_mut(|memory| {
                                    memory.request_focus(egui::Id::new("telegram-api-hash"))
                                });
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
                    });
                });
                ui.add_space(8.);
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
                    let add = ui.add_enabled(
                        !self.input.trim().is_empty(),
                        egui::Button::new("Thêm nhóm"),
                    );
                    if (add.clicked()
                        || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                        && !self.input.trim().is_empty()
                    {
                        self.task(Task::Import {
                            input: self.input.clone(),
                            account: self.account,
                            join: self.join && self.join_ok,
                        });
                        self.join_ok = false;
                    }
                    ui.menu_button("Tham gia", |ui| {
                        ui.checkbox(&mut self.join, "Tự tham gia");
                        ui.checkbox(
                            &mut self.join_ok,
                            "Tôi xác nhận quyền tham gia bằng tài khoản đã chọn",
                        );
                    });
                });
            });
    }

    fn report(&mut self, ui: &mut egui::Ui) {
        let identity = report::identity(&self.db).ok().flatten();
        let target = report::target(&self.db).ok().flatten();
        ui.add_enabled(
            identity.is_some() && target.is_some(),
            egui::Checkbox::new(&mut self.cfg.report.enabled, "Tự động gửi báo cáo"),
        );
        if let Some(info) = identity {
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
        ui.separator();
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
        if let Some(info) = target {
            self.avatar(ui, info["avatar"].as_str().unwrap_or(""));
            ui.label(format!(
                "{} · ID {}",
                info["title"].as_str().unwrap_or(""),
                info["peer"]
            ));
        }
        components::heading(ui, "Thời điểm gửi");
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
        ui.checkbox(
            &mut self.test_allowed,
            "Duyệt gửi một tin thử vào nhóm đã lưu",
        );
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
            ui.checkbox(&mut self.cfg.report.as_file, "Gửi ảnh dạng file");
            ui.label("Giờ tổng hợp");
            ui.horizontal(|ui| components::time(ui, &mut self.cfg.report.daily_time));
            if components::path(ui, &mut self.cfg.report.output_directory, "Thư mục báo cáo") {
                self.pick(Pick::ReportDir, ui.ctx());
            }
            ui.label("Mẫu tổng kết");
            ui.text_edit_multiline(&mut self.cfg.report.template);
        });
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
    }
}

fn local_state(state: &str) -> &str {
    match state {
        "member" => "Đã tham gia",
        "not_member" => "Chưa tham gia",
        "unknown" => "Chưa xác minh",
        "queued" => "Đang chờ",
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
            .color(Color32::from_rgb(232, 255, 245)),
    )
    .fill(Color32::from_rgb(26, 99, 79))
    .stroke(egui::Stroke::new(1., Color32::from_rgb(52, 143, 113)))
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
            match message {
                Reply::Message(text) => self.note = text,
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
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::P)) {
            self.preview();
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::L)) {
            self.node = Some(8);
            self.inspector = true;
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Comma)) {
            self.outcome(platform::open(&Config::path(&self.root)), "Đã mở config");
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::K)) {
            if self.palette.is_none() {
                self.palette = Some(String::new());
                ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("palette-query")));
            } else {
                self.palette = None;
            }
        }
        if !ctx.wants_keyboard_input() {
            if let Some(redo) = ctx.input(|i| {
                (i.modifiers.ctrl && (i.key_pressed(egui::Key::Z) || i.key_pressed(egui::Key::Y)))
                    .then(|| i.modifiers.shift || i.key_pressed(egui::Key::Y))
            }) {
                self.switch_layout(redo);
            }
        }
        self.toolbar(ctx);
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.small_button("Nhật ký hệ thống").clicked() {
                    self.logs = !self.logs;
                }
                ui.label(if self.note.is_empty() {
                    "Sẵn sàng"
                } else {
                    &self.note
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
        let count = |sql: &str| {
            self.db
                .query_row(sql, [], |r| r.get::<_, i64>(0))
                .unwrap_or_default()
        };
        let summaries = [
            format!(
                "{}/{} sẵn sàng",
                count("SELECT count(*) FROM accounts WHERE ready=1"),
                count("SELECT count(*) FROM accounts")
            ),
            format!(
                "{} nhóm · {} đã đăng",
                count("SELECT count(*) FROM groups"),
                count(
                    "SELECT count(*) FROM publish_intents WHERE cycle=(SELECT MAX(id) FROM cycles) AND state='confirmed'"
                )
            ),
            format!("{} bài trong kho", count("SELECT count(*) FROM posts")),
            format!("{} nhóm mỗi lượt", self.cfg.campaign.groups_per_run),
            if self.cfg.schedule.enabled {
                "Đã bật".into()
            } else {
                "Đã tắt".into()
            },
            format!(
                "{} tin xác nhận",
                count("SELECT count(*) FROM publish_results")
            ),
            format!("{} ảnh/biên nhận", count("SELECT count(*) FROM captures")),
            if self.cfg.report.enabled {
                format!(
                    "{} đã gửi",
                    count("SELECT count(*) FROM reports WHERE status='sent'")
                )
            } else {
                "Đã tắt".into()
            },
            format!(
                "{} bài đã đăng",
                count("SELECT count(*) FROM publish_results")
            ),
        ];
        let allowed = core::scope(&self.db).map_or(0, |scope| scope.len());
        let done = count(
            "SELECT count(*) FROM publish_intents WHERE cycle=(SELECT MAX(id) FROM cycles) AND state='confirmed'",
        );
        let ready = count("SELECT count(*) FROM accounts WHERE ready=1");
        let running = count("SELECT count(*) FROM runs WHERE state='running'") > 0;
        let next = scheduler::next(&self.db, &self.cfg, Utc::now())
            .ok()
            .flatten();
        if self.inspector
            && let Some(node) = self.node
        {
            let max_width = (ctx.screen_rect().width() * 0.47).clamp(360., 660.);
            let width = egui::SidePanel::right("inspector")
                .resizable(true)
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_gray(10))
                        .inner_margin(egui::Margin::symmetric(17, 14)),
                )
                .default_width(if self.cfg.ui.inspector_width <= 320. {
                    440.
                } else {
                    self.cfg.ui.inspector_width
                })
                .width_range(350.0..=max_width)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(NODES[node].1).size(21.).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Ẩn").clicked() {
                                self.inspector = false;
                            }
                        });
                    });
                    ui.label(RichText::new(&summaries[node]).color(canvas::ACCENT));
                    ui.separator();
                    ui.add_space(4.);
                    egui::ScrollArea::vertical()
                        .id_salt(NODES[node].0)
                        .auto_shrink(false)
                        .show(ui, |ui| match node {
                            0 => self.accounts(ui),
                            1 => self.groups(ui),
                            2 => self.posts(ui),
                            3 => self.allocation(ui),
                            4 => self.schedule(ui),
                            5 => self.publish(ui),
                            6 => self.capture(ui),
                            7 => self.report(ui),
                            _ => self.publication_log(ui),
                        });
                })
                .response
                .rect
                .width();
            if ctx.input(|i| i.pointer.any_released()) {
                self.cfg.ui.inspector_width = width.clamp(350., 660.);
            }
        }
        let canvas = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::BLACK)
                    .inner_margin(egui::Margin::symmetric(14, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Luồng xuất bản").strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let toggled = ui
                                        .menu_button("Hiển thị", |ui| {
                                            let a = ui
                                                .checkbox(
                                                    &mut self.layout.minimap,
                                                    "Bản đồ thu nhỏ",
                                                )
                                                .changed();
                                            let b = ui
                                                .checkbox(
                                                    &mut self.layout.locked,
                                                    "Khóa vị trí node",
                                                )
                                                .changed();
                                            ui.checkbox(&mut self.stats_open, "Tổng quan");
                                            a || b
                                        })
                                        .inner
                                        .unwrap_or(false);
                                    if toggled {
                                        self.save_layout();
                                    }
                                    if ui.small_button("Xếp lại").clicked() {
                                        self.layout = Layout::default();
                                        self.save_layout();
                                    }
                                    if ui.small_button("Căn khung").clicked() {
                                        self.layout.fit();
                                        self.save_layout();
                                    }
                                    if !self.inspector && ui.small_button("Inspector").clicked() {
                                        self.inspector = true;
                                        if self.node.is_none() {
                                            self.node = Some(1);
                                        }
                                    }
                                },
                            );
                        });
                    });
                if self.stats_open {
                    egui::Frame::new()
                        .fill(Color32::from_gray(10))
                        .inner_margin(egui::Margin::symmetric(12, 5))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("{ready} tài khoản"));
                                ui.label(format!("{allowed} nhóm được duyệt"));
                                ui.label(format!(
                                    "{done} đã đăng · {} còn lại",
                                    allowed.saturating_sub(done as usize)
                                ));
                                if let Some(time) = next {
                                    ui.label(format!(
                                        "Lịch {}",
                                        self.cfg.local(time).format("%d/%m %H:%M")
                                    ));
                                }
                                ui.label(if running {
                                    "Đang chạy lượt"
                                } else {
                                    "Không có lượt đang chạy"
                                });
                            });
                        });
                }
                self.layout
                    .draw(ui, &mut self.node, &summaries, &self.icon_textures)
            })
            .inner;
        if self.node.is_some() && canvas.selected_node {
            self.inspector = true;
        }
        if let Some(action) = canvas.action {
            self.node_action(ctx, action);
        }
        if canvas.save {
            self.save_layout();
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
