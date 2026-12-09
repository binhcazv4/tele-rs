mod canvas;
mod service;

use crate::{
    Result,
    core::{self, Config, Plan, PostData, report, scheduler},
    database as db, platform,
};
use canvas::{Layout, NODES};
use chrono::{NaiveDate, Utc};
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
    let config = Config::load(&root)?;
    let db = db::connect(&root)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1460., 880.])
            .with_min_inner_size([850., 530.])
            .with_active(false),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "TELEGRAM / RS",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, root, config, db)))),
    )
    .map_err(|e| e.to_string().into())
}

struct App {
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
    delete: bool,
    post_id: Option<i64>,
    post: PostData,
    variables: String,
    media: String,
    import: String,
    preset_id: String,
    preset_title: String,
    preset_body: String,
    plan: Option<Plan>,
    approved: Option<i64>,
    confirm: bool,
    new_cycle: bool,
    schedule_mode: usize,
    schedule_date: String,
    schedule_days: String,
    schedule_times: String,
    schedule_approval: bool,
    capture_id: i64,
    capture_path: String,
    capture_checked: bool,
    report_link: String,
    report_allowed: bool,
    qr: Option<Value>,
    password: String,
    report_time: String,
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
    avatars: std::collections::BTreeMap<String, egui::TextureHandle>,
}
impl App {
    fn new(cc: &eframe::CreationContext<'_>, root: PathBuf, cfg: Config, db: Connection) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.animation_time = 0.;
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::from_rgb(15, 23, 34);
        style.visuals.extreme_bg_color = Color32::from_rgb(10, 17, 26);
        style.visuals.faint_bg_color = Color32::from_rgb(22, 33, 46);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(29, 41, 55);
        style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(29, 41, 55);
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(44, 64, 79);
        style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(44, 64, 79);
        style.visuals.widgets.active.bg_fill = Color32::from_rgb(53, 79, 88);
        style.visuals.widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1., Color32::from_rgb(39, 51, 65));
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
        let day = cfg.local(Utc::now()).date_naive().to_string();
        Self {
            saved: toml::to_string(&cfg).unwrap_or_default(),
            profiles_dir: cfg.telegram.profiles_directory.clone(),
            join: cfg.groups.auto_join_after_authorized_import,
            schedule_times: cfg
                .schedule
                .times
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            report_time: cfg.report.daily_time.to_string(),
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
            delete: false,
            post_id: None,
            post: PostData::default(),
            variables: "{}".into(),
            media: String::new(),
            import: String::new(),
            preset_id: String::new(),
            preset_title: String::new(),
            preset_body: String::new(),
            plan: None,
            approved: None,
            confirm: false,
            new_cycle: false,
            schedule_mode: 0,
            schedule_date: day.clone(),
            schedule_days: "1,2,3,4,5".into(),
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
            self.schedule_times = cfg
                .schedule
                .times
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            self.report_time = cfg.report.daily_time.to_string();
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
        if !self.avatars.contains_key(file) {
            if self.avatars.len() >= 64 {
                self.avatars.clear();
            }
            if let Ok(img) = image::open(file) {
                let img = img.thumbnail(80, 80).into_rgba8();
                let pixels = egui::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                );
                self.avatars.insert(
                    file.into(),
                    ui.ctx()
                        .load_texture(file, pixels, egui::TextureOptions::LINEAR),
                );
            }
        }
        if let Some(tex) = self.avatars.get(file) {
            ui.image((tex.id(), egui::vec2(36., 36.)));
        }
    }
    fn accounts(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("API Telegram").strong());
        ui.horizontal(|ui| {
            ui.label("API ID");
            ui.add(egui::DragValue::new(&mut self.cfg.telegram.api_id).range(0..=i32::MAX as u32));
        });
        ui.horizontal(|ui| {
            ui.label("API hash");
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.telegram.api_hash)
                    .id(egui::Id::new("telegram-api-hash"))
                    .password(true)
                    .desired_width((ui.available_width() - 8.).max(100.))
                    .hint_text("32 ký tự hệ 16"),
            );
        });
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
        ui.label("Thư mục cha chứa profile");
        ui.add(
            egui::TextEdit::singleline(&mut self.profiles_dir)
                .id(egui::Id::new("profiles-dir"))
                .desired_width(f32::INFINITY),
        );
        if ui.button("Quét thư mục").clicked() {
            self.scan_profiles();
        }
        ui.label("Executable Telegram Desktop");
        ui.text_edit_singleline(&mut self.cfg.telegram.executable);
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
        for account in db::accounts(&self.db).unwrap_or_default() {
            ui.horizontal(|ui| {
                self.avatar(ui, &account.avatar);
                ui.vertical(|ui| {
                    ui.radio_value(
                        &mut self.account,
                        Some(account.id),
                        format!("{} · @{}", account.title, account.username),
                    );
                    let mut ready = account.ready;
                    if ui.checkbox(&mut ready, "Cho phép dùng").changed() {
                        let result = self
                            .db
                            .execute(
                                "UPDATE accounts SET ready=? WHERE id=?",
                                params![ready, account.id],
                            )
                            .map_err(Into::into);
                        self.outcome(result, "Đã lưu lựa chọn tài khoản");
                    }
                });
            });
        }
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
        ui.checkbox(&mut self.reverse, "Sắp xếp Z → A");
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
        egui::ScrollArea::vertical()
            .id_salt("group-list")
            .max_height(225.)
            .show_rows(ui, 24., rows.len(), |ui, range| {
                for g in &rows[range] {
                    ui.horizontal(|ui| {
                        let mut enabled = g.enabled;
                        if ui.checkbox(&mut enabled, "").changed() {
                            let _ = self.db.execute(
                                "UPDATE groups SET enabled=? WHERE id=?",
                                params![enabled, g.id],
                            );
                        }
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
                g.membership,
                g.state.as_deref().unwrap_or("chờ"),
                g.last_sent.as_deref().unwrap_or("chưa đăng")
            ));
            ui.label(&g.input);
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
        let posts = db::posts(&self.db).unwrap_or_default();
        egui::ScrollArea::vertical()
            .id_salt("posts-list")
            .max_height(110.)
            .show_rows(ui, 22., posts.len(), |ui, range| {
                for (id, post, unused) in &posts[range] {
                    if ui
                        .selectable_label(
                            self.post_id == Some(*id),
                            format!(
                                "{} · {}",
                                post.title,
                                if *unused {
                                    "chưa dùng"
                                } else {
                                    "đã dùng/giữ chỗ"
                                }
                            ),
                        )
                        .clicked()
                    {
                        self.post_id = Some(*id);
                        self.post = post.clone();
                        self.variables =
                            serde_json::to_string_pretty(&post.variables).unwrap_or_default();
                        self.media = post.media.join("\n");
                    }
                }
            });
        if ui.button("Bài mới").clicked() {
            self.new_post();
        }
        ui.label("Tiêu đề");
        ui.text_edit_singleline(&mut self.post.title);
        ui.label("Nội dung");
        ui.text_edit_multiline(&mut self.post.content);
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
            .selected_text(&self.post.preset)
            .show_ui(ui, |ui| {
                for (id, title, _) in &presets {
                    ui.selectable_value(&mut self.post.preset, id.clone(), title);
                }
            });
        ui.label("Biến JSON");
        ui.text_edit_multiline(&mut self.variables);
        ui.label("Media · mỗi dòng một đường dẫn tuyệt đối");
        ui.text_edit_multiline(&mut self.media);
        if ui.button("Lưu phiên bản").clicked() {
            let result = (|| -> Result<i64> {
                self.post.variables =
                    serde_json::from_str(&self.variables).map_err(|_| "JSON biến không hợp lệ")?;
                self.post.media = self
                    .media
                    .lines()
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .map(str::to_owned)
                    .collect();
                db::save_post(&mut self.db, self.post_id, &self.post)
            })();
            if let Some(id) = self.outcome(result, "Đã lưu bài") {
                self.post_id = Some(id);
            }
        }
        ui.collapsing("Preset và nhập hàng loạt",|ui|{
            ui.label("Preset mặc định");ui.text_edit_singleline(&mut self.cfg.posts.default_preset);
            for (id,title,body) in &presets {
                if ui.small_button(title).clicked(){self.preset_id=id.clone();self.preset_title=title.clone();self.preset_body=body.clone();}
            }
            ui.label("Mã, tiêu đề và mẫu preset");ui.text_edit_singleline(&mut self.preset_id);ui.text_edit_singleline(&mut self.preset_title);ui.text_edit_multiline(&mut self.preset_body);
            if ui.add_enabled(!self.preset_id.trim().is_empty()&&!self.preset_body.trim().is_empty(),egui::Button::new("Lưu preset")).clicked() {
                self.outcome(self.db.execute("INSERT INTO presets VALUES (?,?,?) ON CONFLICT(id) DO UPDATE SET title=excluded.title,body=excluded.body",params![self.preset_id,self.preset_title,self.preset_body]).map_err(Into::into),"Đã lưu preset");
            }
            ui.label("Đường dẫn TXT, JSON hoặc CSV");ui.text_edit_singleline(&mut self.import);
            if ui.button("Nhập vào kho").clicked(){
                let result=(||->Result<usize>{
                    let posts=core::import(Path::new(&self.import),&self.cfg.posts.default_preset)?;
                    for post in &posts{db::save_post(&mut self.db,None,post)?;}
                    Ok(posts.len())
                })();
                self.outcome(result,"Đã nhập kho bài");
            }
        });
    }
    fn allocation(&mut self, ui: &mut egui::Ui) {
        ui.add(
            egui::DragValue::new(&mut self.cfg.campaign.groups_per_run)
                .range(1..=10_000)
                .prefix("Nhóm mỗi lượt "),
        );
        ui.radio_value(
            &mut self.cfg.campaign.mode,
            core::Mode::DifferentPostPerGroup,
            "Mỗi nhóm một bài",
        );
        ui.radio_value(
            &mut self.cfg.campaign.mode,
            core::Mode::SamePost,
            "Dùng chung bài",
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
        ui.checkbox(
            &mut self.cfg.worker.background_enabled,
            "Cho phép lệnh daemon chạy nền",
        );
        ui.label("Múi giờ IANA trong config");
        ui.label(self.cfg.general.timezone.to_string());
        for (index, label) in ["Một lần", "Hằng ngày", "Theo thứ"].into_iter().enumerate()
        {
            ui.radio_value(&mut self.schedule_mode, index, label);
        }
        if self.schedule_mode == 0 {
            ui.label("Ngày YYYY-MM-DD");
            ui.text_edit_singleline(&mut self.schedule_date);
        }
        if self.schedule_mode == 2 {
            ui.label("Các thứ ISO 1–7, cách nhau bởi dấu phẩy");
            ui.text_edit_singleline(&mut self.schedule_days);
        }
        ui.label("Giờ HH:MM hoặc HH:MM:SS, cách nhau bởi dấu phẩy");
        ui.text_edit_singleline(&mut self.schedule_times);
        ui.radio_value(
            &mut self.cfg.schedule.missed_run,
            core::Missed::Skip,
            "Bỏ qua lịch lỡ",
        );
        ui.radio_value(
            &mut self.cfg.schedule.missed_run,
            core::Missed::CatchUp,
            "Chạy bù khung gần nhất",
        );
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
                let times = self
                    .schedule_times
                    .split(',')
                    .map(|x| parse_time(x.trim()))
                    .collect::<Result<Vec<_>>>()?;
                let kind = match self.schedule_mode {
                    0 => scheduler::ScheduleKind::OneShot {
                        date: self.schedule_date.parse()?,
                    },
                    2 => {
                        let days = self
                            .schedule_days
                            .split(',')
                            .map(|x| x.trim().parse::<u32>())
                            .collect::<std::result::Result<Vec<_>, _>>()?;
                        if days.iter().any(|x| !(1..=7).contains(x)) {
                            return Err("Thứ ngoài phạm vi 1–7".into());
                        }
                        scheduler::ScheduleKind::DaysOfWeek { days }
                    }
                    _ => scheduler::ScheduleKind::Daily,
                };
                self.cfg.schedule.times = times;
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
        ui.label("Thư mục lưu");
        ui.text_edit_singleline(&mut self.cfg.capture.output_directory);
        ui.add(
            egui::DragValue::new(&mut self.cfg.capture.windows_per_batch)
                .range(1..=20)
                .prefix("Ảnh mỗi batch "),
        );
        let list=self.db.prepare("SELECT r.intent,COALESCE(c.status,'waiting'),COALESCE(c.path,'') FROM publish_results r LEFT JOIN captures c ON c.intent=r.intent ORDER BY r.intent DESC LIMIT 20")
            .and_then(|mut q|q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()).unwrap_or_default();
        for (id, status, path) in list {
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.capture_id, id, format!("Tin #{id} · {status}"));
                if !path.is_empty() && ui.small_button("Xem ảnh").clicked() {
                    self.outcome(platform::open(Path::new(&path)), "Đã mở ảnh");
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
        ui.label("Đường dẫn PNG của đúng tin nhắn");
        ui.text_edit_singleline(&mut self.capture_path);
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
        self.media.clear();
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
            .show_rows(ui, 50., records.len(), |ui, visible| {
                for item in &records[visible] {
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(22, 32, 44))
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
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&item.post).strong())
                                            .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "#{} · {} · {}",
                                                item.id,
                                                item.group,
                                                self.cfg.local(item.sent).format("%d/%m %H:%M")
                                            ))
                                            .small()
                                            .color(canvas::MUTED),
                                        )
                                        .truncate(),
                                    );
                                });
                            });
                        });
                }
            });
        let configured = report::target(&self.db).ok().flatten().is_some();
        ui.separator();
        if !configured {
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

    fn toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(17, 25, 36))
                    .inner_margin(egui::Margin::symmetric(18, 11)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("TELEGRAM / RS")
                            .size(19.)
                            .strong()
                            .color(Color32::from_rgb(238, 245, 250)),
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
        if ui.button("Đăng xuất / đổi tài khoản").clicked() {
            self.cfg.report.enabled = false;
            self.task(Task::Logout);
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
        for (t, label) in [
            (core::ReportTiming::AfterRun, "Sau lượt"),
            (core::ReportTiming::AfterCapture, "Sau chụp ảnh"),
            (core::ReportTiming::Daily, "Cuối ngày"),
        ] {
            ui.radio_value(&mut self.cfg.report.timing, t, label);
        }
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
            ui.text_edit_singleline(&mut self.report_time);
            if let Ok(time) = parse_time(&self.report_time) {
                self.cfg.report.daily_time = time;
            }
            ui.label("Mẫu tổng kết");
            ui.text_edit_multiline(&mut self.cfg.report.template);
        });
        let items = report::history(&self.db).unwrap_or_default();
        for item in items.into_iter().take(10) {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "#{} · {} · {} ảnh",
                    item.id, item.state, item.images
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

pub fn parse_time(value: &str) -> Result<chrono::NaiveTime> {
    Ok(chrono::NaiveTime::parse_from_str(value, "%H:%M:%S")
        .or_else(|_| chrono::NaiveTime::parse_from_str(value, "%H:%M"))?)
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
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Reply::Message(text) => self.note = text,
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
        if !ctx.wants_keyboard_input()
            && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Z))
            && let Some(layout) = self.undo.pop()
        {
            self.layout = layout.clone();
            self.saved_layout = layout;
            if let Ok(data) = serde_json::to_vec(&self.layout) {
                let _ = core::atomic(&self.root.join("layout.json"), &data);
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
                            core::read_logs(&self.root, day, &self.log_filter, 1500).ok()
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
        if self.inspector
            && let Some(node) = self.node
        {
            let max_width = (ctx.screen_rect().width() * 0.47).clamp(360., 660.);
            let width = egui::SidePanel::right("inspector")
                .resizable(true)
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(16, 24, 35))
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
                    .fill(Color32::from_rgb(14, 22, 32))
                    .inner_margin(egui::Margin::symmetric(14, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Luồng xuất bản").strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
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
                self.layout.draw(ui, &mut self.node, &summaries)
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
