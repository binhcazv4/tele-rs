use super::{App, MODULES, Metric, bento, button_primary, scheduler};
use crate::{
    Result,
    core::{self, Config},
    database as db,
};
use chrono::Utc;
use eframe::egui::{self, Color32, RichText};
use rusqlite::{Connection, OptionalExtension};

struct QueueRow {
    account: String,
    group: String,
    post: String,
    state: String,
    evidence: String,
}

#[derive(Default)]
pub(super) struct Dashboard {
    cards: [Metric; 9],
    next: String,
    pub(super) running: bool,
    paused: bool,
    available: i64,
    queued: i64,
    last: String,
    blocker: Option<(usize, &'static str)>,
    shown_run: Option<i64>,
    rows: Vec<QueueRow>,
}

impl Dashboard {
    pub(super) fn next_schedule(&self) -> &str {
        &self.next
    }
    pub(super) fn queue_size(&self) -> usize {
        self.queued.max(0) as usize
    }
    pub(super) fn load(db: &Connection, cfg: &Config) -> Result<Self> {
        let count = |sql: &str| -> Result<i64> { Ok(db.query_row(sql, [], |r| r.get(0))?) };
        let accounts = count("SELECT count(*) FROM accounts")?;
        let ready = count("SELECT count(*) FROM accounts WHERE ready=1")?;
        let enabled = count("SELECT count(*) FROM accounts WHERE enabled=1")?;
        let groups = count("SELECT count(*) FROM groups")?;
        let eligible = core::scope(db)?.len() as i64;
        let done = count(
            "SELECT count(*) FROM group_permissions p JOIN groups g ON g.id=p.group_id JOIN accounts a ON a.id=p.account JOIN publish_intents i ON i.peer=g.peer WHERE p.active=1 AND g.enabled=1 AND g.membership='member' AND a.ready=1 AND a.enabled=1 AND i.cycle=(SELECT MAX(id) FROM cycles) AND i.state='confirmed'",
        )?;
        let available = count(
            "SELECT count(*) FROM group_permissions p JOIN groups g ON g.id=p.group_id JOIN accounts a ON a.id=p.account WHERE p.active=1 AND g.enabled=1 AND g.membership='member' AND a.ready=1 AND a.enabled=1 AND NOT EXISTS(SELECT 1 FROM publish_intents i WHERE i.peer=g.peer AND i.cycle=(SELECT MAX(id) FROM cycles) AND i.state!='cancelled')",
        )?;
        let posts = count("SELECT count(*) FROM posts")?;
        let unused = count(
            "SELECT count(*) FROM posts p WHERE NOT EXISTS(SELECT 1 FROM publish_intents i JOIN post_versions v ON v.id=i.version WHERE v.post=p.id AND i.state!='cancelled')",
        )?;
        let selected_posts: i64 = db.query_row("SELECT count(*) FROM posts p WHERE p.preset=? AND NOT EXISTS(SELECT 1 FROM publish_intents i JOIN post_versions v ON v.id=i.version WHERE v.post=p.id AND i.state!='cancelled')", [&cfg.posts.default_preset], |r| r.get(0))?;
        let presets = count("SELECT count(*) FROM presets")?;
        let saved = count(
            "SELECT count(*) FROM captures WHERE status IN ('verified_manual','verified_desktop')",
        )?;
        let expected = count("SELECT count(*) FROM publish_results")?;
        let sent = count("SELECT count(*) FROM reports WHERE status='sent'")?;
        let reports = count("SELECT count(*) FROM reports")?;
        let last: Option<(i64, String, String)> = db.query_row(
            "SELECT id,state,control FROM runs WHERE state!='approved' ORDER BY state='running' DESC,id DESC LIMIT 1",
            [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).optional()?;
        let running = last.as_ref().is_some_and(|r| r.1 == "running");
        let paused = running && last.as_ref().is_some_and(|r| r.2 == "pause");
        let mut cards = std::array::from_fn(|_| Metric::default());
        let metric = |count, count_of, denominator, detail| Metric {
            count,
            count_of,
            denominator,
            detail,
        };
        cards[0] = metric(
            accounts,
            ready,
            accounts,
            format!("{ready}/{accounts} đã xác thực · {enabled} đang bật"),
        );
        cards[1] = metric(
            groups,
            done,
            eligible,
            format!("{done} đã đăng · {available} còn chờ trong vòng"),
        );
        cards[2] = metric(
            unused,
            unused,
            posts,
            format!("{presets} preset · {posts} bài trong kho"),
        );
        cards[6] = metric(
            saved,
            saved,
            expected,
            format!("{} cần xác nhận", expected.saturating_sub(saved)),
        );
        cards[7] = metric(
            sent,
            sent,
            reports,
            if cfg.report.enabled {
                format!("{sent}/{reports} báo cáo đã xác nhận")
            } else {
                "Tự động gửi đã tắt".into()
            },
        );

        let blocker = if !cfg.telegram.api_configured() {
            Some((0, "Thiếu API ID và API Hash"))
        } else if count("SELECT count(*) FROM accounts WHERE ready=1 AND enabled=1")? == 0 {
            Some((0, "Chưa có tài khoản đã xác thực và đang bật"))
        } else if core::blocked(db)? {
            Some((8, "Đang chờ hết giới hạn FloodWait"))
        } else if count(
            "SELECT count(*) FROM publish_intents WHERE state IN ('sending','uncertain')",
        )? > 0
        {
            Some((8, "Có bài đăng cần đối soát"))
        } else if available == 0 {
            Some((1, "Không còn nhóm đủ điều kiện trong vòng"))
        } else if selected_posts == 0 {
            Some((2, "Preset đã chọn hết bài chưa dùng"))
        } else if cfg.report.enabled
            && (core::report::identity(db)?.is_none() || core::report::target(db)?.is_none())
        {
            Some((7, "Cần xác thực tài khoản và nhóm nhận báo cáo"))
        } else if !core::daily::scope_approved(db, cfg)? {
            Some((5, "Cần xem trước và duyệt phạm vi"))
        } else {
            None
        };
        let next = scheduler::next(db, cfg, Utc::now())?
            .map(|slot| cfg.local(slot).format("%H:%M · %d/%m/%Y").to_string())
            .unwrap_or_else(|| "Chưa có lịch đã duyệt".into());
        let post_capacity = if cfg.campaign.mode == core::Mode::SamePost && selected_posts > 0 {
            available
        } else {
            selected_posts
        };
        let shown_run = last
            .as_ref()
            .filter(|(_, state, _)| {
                matches!(
                    state.as_str(),
                    "running" | "partial" | "completed" | "interrupted" | "stopped" | "failed"
                )
            })
            .map(|(id, _, _)| *id);
        let mut rows = Vec::new();
        if let Some(id) = shown_run {
            let (plan, _) = db::plan(db, id)?;
            let mut details = db.prepare("SELECT i.state, coalesce(c.path,'') FROM publish_intents i LEFT JOIN captures c ON c.intent=i.id WHERE i.run=? AND i.peer=?")?;
            for entry in plan.entries {
                let (state, evidence) = details
                    .query_row([id, entry.peer], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?
                    .unwrap_or_else(|| ("pending".into(), String::new()));
                rows.push(QueueRow {
                    account: entry.account_title,
                    group: entry.group,
                    post: entry.post,
                    state,
                    evidence,
                });
            }
        } else if let Ok(queue) = core::preview_dashboard(db, cfg, Utc::now()) {
            for entry in queue.entries {
                rows.push(QueueRow {
                    account: entry.account_title,
                    group: entry.group,
                    post: entry.post,
                    state: "pending".into(),
                    evidence: String::new(),
                });
            }
        }
        Ok(Self {
            cards,
            next,
            running,
            paused,
            available,
            queued: available
                .min(cfg.campaign.groups_per_run as i64)
                .min(post_capacity),
            last: last
                .map(|(id, state, _)| format!("Lượt {id} · {}", super::local_state(&state)))
                .unwrap_or_default(),
            blocker,
            shown_run,
            rows,
        })
    }
}

impl App {
    pub(super) fn toggle_palette(&mut self, ctx: &egui::Context) {
        if self.palette.is_none() {
            self.palette = Some(String::new());
            ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("palette-query")));
        } else {
            self.palette = None;
        }
    }

    pub(super) fn dashboard(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("module-rail")
            .frame(
                egui::Frame::new()
                    .fill(Color32::BLACK)
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                let modules = [0, 1, 2, 6, 7, 4];
                if ctx.screen_rect().height() < 560. && ui.available_width() < 900. {
                    ui.columns(modules.len(), |columns| {
                        for (ui, id) in columns.iter_mut().zip(modules) {
                            let title = MODULES[id].1;
                            let count = self.metrics.cards[id].count;
                            let label = if id == 4 {
                                title.to_owned()
                            } else {
                                format!("{title}\n{count:02}")
                            };
                            let color = bento::COLORS[id];
                            let active = self.inspector && self.node == Some(id);
                            if ui
                                .add_sized(
                                    [ui.available_width(), 48.],
                                    egui::Button::new(RichText::new(label).size(12.).color(color))
                                        .fill(if active {
                                            color.gamma_multiply(0.17)
                                        } else {
                                            bento::CARD
                                        })
                                        .stroke(egui::Stroke::new(
                                            if active { 3. } else { 2. },
                                            color.gamma_multiply(if active { 1. } else { 0.55 }),
                                        )),
                                )
                                .clicked()
                            {
                                self.select(id);
                            }
                        }
                    });
                } else {
                    bento::row(ui, &modules, |ui, id| {
                        if id == 4 {
                            if bento::schedule(
                                ui,
                                &self.metrics.next,
                                if self.cfg.schedule.enabled {
                                    "Đã bật"
                                } else {
                                    "Đã tắt"
                                },
                                self.inspector && self.node == Some(id),
                            ) {
                                self.select(id);
                            }
                        } else if bento::metric_card(
                            ui,
                            id,
                            &self.metrics.cards[id],
                            self.inspector && self.node == Some(id),
                            76.,
                        ) {
                            self.select(id);
                        }
                    });
                }
            });
        if self.inspector
            && let Some(selected) = self.node
        {
            let available = ctx.screen_rect().width();
            let max_width = (available * 0.52).min(690.);
            let min_width = 245_f32.min(max_width);
            let saved_width = self.cfg.ui.inspector_width;
            let default_width = if (saved_width - 340.).abs() < 1. {
                available * 0.35
            } else {
                saved_width.min(available * 0.45)
            }
            .clamp(min_width, max_width);
            let viewport_band = (available / 160.).floor() as u32;
            let panel = egui::SidePanel::right(egui::Id::new(("inspector", viewport_band)))
                .resizable(true)
                .width_range(min_width..=max_width)
                .default_width(default_width)
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_gray(8))
                        .inner_margin(egui::Margin::symmetric(14, 11))
                        .stroke(egui::Stroke::new(2., bento::BORDER)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Thiết lập mô-đun")
                                .size(11.)
                                .color(bento::MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("‹")
                                .on_hover_text("Thu gọn Inspector")
                                .clicked()
                            {
                                self.inspector = false;
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(MODULES[selected].1).size(21.).strong());
                        if selected == 1 {
                            let enabled = self
                                .db
                                .query_row("SELECT count(*) FROM groups WHERE enabled=1", [], |r| {
                                    r.get::<_, i64>(0)
                                })
                                .unwrap_or_default();
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{enabled}/{} đang bật",
                                            self.metrics.cards[1].count
                                        ))
                                        .size(10.)
                                        .color(bento::COLORS[1]),
                                    );
                                },
                            );
                        }
                    });
                    ui.add_space(5.);
                    egui::ScrollArea::vertical()
                        .id_salt(MODULES[selected].0)
                        .auto_shrink(false)
                        .show(ui, |ui| match selected {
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
                });
            if ctx.input(|i| {
                i.pointer.any_down()
                    && i.pointer.delta().x != 0.
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| (pos.x - panel.response.rect.left()).abs() <= 5.)
            }) && available > 920.
            {
                self.cfg.ui.inspector_width = panel.response.rect.width().clamp(245., 690.);
            }
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::BLACK)
                    .inner_margin(egui::Margin::symmetric(14, 11)),
            )
            .show(ctx, |ui| {
                let pinned = ui.available_height() < 405. || ui.available_width() < 460.;
                if pinned {
                    egui::TopBottomPanel::bottom("compact-run-actions").show_inside(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            self.run_actions(ui, 112.);
                            if ui.button("Xem trước").clicked() {
                                self.preview();
                            }
                            if ui.small_button("Lịch sử").clicked() {
                                self.select(8);
                            }
                        });
                    });
                }
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        self.command_center(ui, pinned);
                        self.work_area(ui);
                    });
            });
    }

    fn work_area(&mut self, ui: &mut egui::Ui) {
        bento::frame(false, bento::ACCENT).show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.).max(0.));
            ui.horizontal_wrapped(|ui| {
                ui.heading(if let Some(run) = self.metrics.shown_run {
                    format!("Lượt #{run}")
                } else {
                    "Hàng đợi sắp tới".into()
                });
                ui.label(format!("{} mục", self.metrics.rows.len()));
                if ui.small_button("Đối soát và lịch sử").clicked() {
                    self.select(8);
                }
            });
            if self.metrics.rows.is_empty() {
                super::components::empty(
                    ui,
                    self.metrics
                        .blocker
                        .map_or("Chưa có mục trong hàng đợi.", |(_, message)| {
                            message
                        }),
                );
            }
            let columns = ui.available_width() > 640.;
            if columns && !self.metrics.rows.is_empty() {
                ui.separator();
                ui.columns(4, |cells| {
                    for (ui, title) in
                        cells
                            .iter_mut()
                            .zip(["Nhóm", "Tài khoản", "Bài", "Trạng thái"])
                    {
                        ui.label(RichText::new(title).small().color(bento::MUTED));
                    }
                });
            }
            for index in 0..self.metrics.rows.len() {
                let row = &self.metrics.rows[index];
                let evidence = row.evidence.clone();
                let group = format!("{:02}  {}", index + 1, row.group);
                let account = row.account.clone();
                let post = row.post.clone();
                let state = super::local_state(&row.state).to_owned();
                ui.separator();
                if columns {
                    ui.columns(4, |cells| {
                        cells[0].add(egui::Label::new(RichText::new(group).strong()).truncate());
                        cells[1].add(egui::Label::new(account).truncate());
                        cells[2].add(egui::Label::new(post).truncate());
                        cells[3].horizontal(|ui| {
                            if !evidence.is_empty() {
                                self.avatar(ui, &evidence);
                            }
                            ui.label(state);
                        });
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if !evidence.is_empty() {
                            self.avatar(ui, &evidence);
                        }
                        ui.label(RichText::new(group).strong());
                        ui.label(format!("{account} · {post}"));
                        ui.label(state);
                    });
                }
            }
        });
    }

    fn run_actions(&mut self, ui: &mut egui::Ui, width: f32) {
        if self.metrics.running {
            let (label, action) = if self.metrics.paused {
                ("Tiếp tục", "go")
            } else {
                ("Tạm dừng", "pause")
            };
            if ui.button(label).clicked() {
                self.outcome(db::control(&self.db, action), "Đã cập nhật lượt");
                self.refreshed = None;
            }
            if ui.button("Dừng").clicked() {
                self.outcome(db::control(&self.db, "stop"), "Đã yêu cầu dừng");
            }
        } else if ui
            .add_enabled_ui(!self.starting && self.metrics.blocker.is_none(), |ui| {
                ui.add_sized(
                    [width, self.cfg.ui.start_button_height_logical_px as f32],
                    button_primary("▶  Bắt đầu"),
                )
            })
            .inner
            .clicked()
            && self.save_pending()
        {
            self.starting = self.tx.send(super::Task::Start).is_ok();
            self.note = if self.starting {
                "Đang kiểm tra trước khi chạy…"
            } else {
                "Worker điều khiển đã đóng"
            }
            .into();
        }
    }

    fn command_center(&mut self, ui: &mut egui::Ui, pinned: bool) {
        let width = ui.available_width();
        bento::frame(false, bento::ACCENT).show(ui, |ui| {
            ui.set_min_width((width - 26.).max(0.));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Lượt tiếp theo").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let status = if self.starting || self.metrics.running {
                        "Đang xử lý…".into()
                    } else if self.metrics.blocker.is_some() {
                        "Cần kiểm tra".into()
                    } else {
                        format!("Sẵn sàng · {} nhóm", self.metrics.queued)
                    };
                    ui.label(RichText::new(status).small().color(bento::ACCENT));
                });
            });
            let group = &self.metrics.cards[1];
            if group.denominator > 0 {
                ui.add(
                    egui::ProgressBar::new(group.count_of as f32 / group.denominator as f32)
                        .fill(bento::COLORS[1])
                        .desired_height(4.)
                        .desired_width(ui.available_width()),
                )
                .on_hover_text(format!(
                    "{}/{} nhóm đã hoàn thành trong vòng",
                    group.count_of, group.denominator
                ));
            }
            ui.horizontal_wrapped(|ui| {
                let slot = if ui.available_width() >= 455. && !self.metrics.running {
                    ((ui.available_width() - 3. * ui.spacing().item_spacing.x) / 4.).floor()
                } else {
                    0.
                };
                let cap = &mut self.cfg.campaign.groups_per_run;
                let old = *cap;
                ui.allocate_ui(egui::vec2(slot, 26.), |ui| {
                    super::components::stepper(ui, cap, 1, 10_000);
                })
                .response
                .on_hover_text("Số nhóm tối đa trong mỗi lượt");
                if *cap != old {
                    self.refreshed = None;
                }
                if !pinned {
                    if ui
                        .add_sized([slot, 26.], egui::Button::new("Lịch sử"))
                        .clicked()
                    {
                        self.select(8);
                    }
                    if ui
                        .add_sized([slot, 26.], egui::Button::new("Xem trước"))
                        .clicked()
                    {
                        self.preview();
                    }
                    self.run_actions(ui, slot.clamp(92., 176.));
                }
            });
            if let Some((module, message)) = self.metrics.blocker
                && !self.starting
                && !self.metrics.running
                && ui.link(message).clicked()
            {
                if module == 5 {
                    self.preview();
                } else {
                    self.select(module);
                }
                if module == 0 && !self.cfg.telegram.api_configured() {
                    self.api_open = true;
                }
            }
            ui.horizontal_wrapped(|ui| {
                let mode = if self.cfg.campaign.mode == core::Mode::SamePost {
                    "Cùng bài"
                } else {
                    "Bài khác nhau"
                };
                if ui
                    .small_button(format!("{} · {mode}", self.cfg.posts.default_preset))
                    .clicked()
                {
                    self.select(3);
                }
                if !self.metrics.last.is_empty() {
                    ui.label(
                        RichText::new(&self.metrics.last)
                            .small()
                            .color(bento::MUTED),
                    );
                }
                if self.metrics.available > self.metrics.queued {
                    ui.label(
                        RichText::new(format!("{} nhóm đang chờ", self.metrics.available))
                            .small()
                            .color(bento::MUTED),
                    );
                }
            });
            let run = self.manual_run.or_else(|| {
                self.db
                    .query_row("SELECT id FROM runs ORDER BY id DESC LIMIT 1", [], |row| {
                        row.get(0)
                    })
                    .ok()
            });
            let states = run
                .and_then(|run| core::workflow::status(&self.db, run).ok())
                .unwrap_or_default();
            let total = states
                .iter()
                .filter(|state| matches!(state.state.as_str(), "complete" | "skipped"))
                .count();
            egui::CollapsingHeader::new(format!("Điều khiển từng bước · {total}/7"))
                .id_salt("workflow-manual")
                .default_open(self.cfg.ui.manual_steps_expanded)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("workflow-steps")
                        .max_height((ui.ctx().screen_rect().height() * 0.27).clamp(104., 220.))
                        .show(ui, |ui| {
                            let enabled = !self.starting && !self.metrics.running;
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Lượt");
                                let mut number = run.unwrap_or(0);
                                if ui
                                    .add(egui::DragValue::new(&mut number).range(0..=i64::MAX))
                                    .changed()
                                {
                                    self.manual_run = (number > 0).then_some(number);
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("Chuẩn bị lượt mới"))
                                    .clicked()
                                    && self.save_pending()
                                {
                                    self.manual_run = None;
                                    self.starting = self
                                        .tx
                                        .send(super::Task::Workflow(
                                            None,
                                            Some(core::workflow::Step::Prepare),
                                        ))
                                        .is_ok();
                                }
                                if ui
                                    .add_enabled(
                                        enabled && !states.is_empty(),
                                        egui::Button::new("Tiếp tục bước còn lại"),
                                    )
                                    .clicked()
                                    && self.save_pending()
                                {
                                    self.starting =
                                        self.tx.send(super::Task::Workflow(run, None)).is_ok();
                                }
                            });
                            for state in &states {
                                if state.step == core::workflow::Step::Prepare {
                                    continue;
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(state.step.label());
                                    let label = match state.state.as_str() {
                                        "complete" => "Hoàn tất",
                                        "skipped" => "Bỏ qua",
                                        "running" => "Đang chạy",
                                        "failed" => "Cần xử lý",
                                        "uncertain" => "Cần đối soát",
                                        "interrupted" => "Gián đoạn",
                                        _ => "Chưa chạy",
                                    };
                                    ui.label(label).on_hover_text(&state.detail);
                                    let retry = matches!(
                                        state.step,
                                        core::workflow::Step::Windows
                                            | core::workflow::Step::Capture
                                            | core::workflow::Step::Compose
                                    );
                                    let ready = enabled
                                        && (retry
                                            || !matches!(
                                                state.state.as_str(),
                                                "complete" | "skipped"
                                            ));
                                    if ui
                                        .add_enabled(
                                            ready,
                                            egui::Button::new(if state.state == "pending" {
                                                "Chạy"
                                            } else {
                                                "Chạy lại bước"
                                            }),
                                        )
                                        .clicked()
                                        && self.save_pending()
                                    {
                                        self.starting = self
                                            .tx
                                            .send(super::Task::Workflow(run, Some(state.step)))
                                            .is_ok();
                                    }
                                });
                            }
                        });
                });
            egui::CollapsingHeader::new("Thiết lập lần đầu")
                .default_open(false)
                .show(ui, |ui| {
                    for (ready, module, label) in [
                        (self.cfg.telegram.api_configured(), 0, "API Telegram"),
                        (self.metrics.cards[0].count_of > 0, 0, "Xác thực profile"),
                        (
                            self.metrics.cards[1].denominator > 0,
                            1,
                            "Nhóm và quyền đăng",
                        ),
                        (self.metrics.cards[2].count > 0, 2, "Kho bài và preset"),
                        (
                            self.metrics.blocker.is_none(),
                            5,
                            "Xem trước và duyệt phạm vi",
                        ),
                    ] {
                        if ui
                            .small_button(format!("{} {label}", if ready { "✓" } else { "○" }))
                            .clicked()
                        {
                            if module == 5 {
                                self.preview();
                            } else {
                                self.select(module);
                            }
                            if module == 0 && !self.cfg.telegram.api_configured() {
                                self.api_open = true;
                            }
                        }
                    }
                });
        });
    }
}
