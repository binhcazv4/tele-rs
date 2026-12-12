use super::{App, MODULES, Metric, bento, button_primary, scheduler};
use crate::{
    Result,
    core::{self, Config},
    database as db,
};
use chrono::Utc;
use eframe::egui::{self, Color32, RichText};
use rusqlite::{Connection, OptionalExtension};

#[derive(Clone)]
struct QueueRow {
    enabled: bool,
    check: usize,
    failed: bool,
    id: i64,
    peer: Option<i64>,
    account: String,
    group: String,
    title: String,
    avatar: String,
    state: &'static str,
    detail: String,
    evidence: String,
    intent: Option<i64>,
    has_link: bool,
}

#[derive(Default)]
pub(super) struct Dashboard {
    cards: [Metric; 9],
    next: String,
    pub(super) running: bool,
    paused: bool,
    available: i64,
    queued: i64,
    pool_counts: Vec<usize>,
    last: String,
    blocker: Option<(usize, &'static str)>,
    cycle: i64,
    last_run_id: Option<i64>,
    rows: Vec<QueueRow>,
}

impl Dashboard {
    pub(super) fn next_schedule(&self) -> &str {
        &self.next
    }
    pub(super) fn load(db: &Connection, cfg: &Config) -> Result<Self> {
        let count = |sql: &str| -> Result<i64> { Ok(db.query_row(sql, [], |r| r.get(0))?) };
        let accounts = count("SELECT count(*) FROM accounts")?;
        let ready = count("SELECT count(*) FROM accounts WHERE ready=1")?;
        let enabled = count("SELECT count(*) FROM accounts WHERE enabled=1")?;
        let groups = count("SELECT count(*) FROM groups")?;
        let eligible = core::scope(db)?.len() as i64;
        let done = count(
            "SELECT count(*) FROM publish_intents WHERE cycle=(SELECT MAX(id) FROM cycles) AND state='confirmed'",
        )?;
        let available = count(
            "SELECT count(*) FROM groups g WHERE g.enabled=1 AND NOT EXISTS(SELECT 1 FROM publish_intents i WHERE i.peer=g.peer AND i.cycle=(SELECT MAX(id) FROM cycles) AND i.state!='cancelled')",
        )?;
        let posts = count("SELECT count(*) FROM posts WHERE preset!='__direct'")?;
        let mut pool_counts = vec![0_usize; cfg.posts.pool_weights.len()];
        let mut selected_posts = 0;
        let mut counts = db.prepare(
            "SELECT p.preset,json_extract(v.data,'$.pool'),count(*) FROM posts p
            JOIN post_versions v ON v.id=(SELECT max(id) FROM post_versions WHERE post=p.id)
            WHERE p.preset!='__direct' GROUP BY 1,2",
        )?;
        let mut records = counts.query([])?;
        while let Some(row) = records.next()? {
            let pool: Option<String> = row.get(1)?;
            let n: usize = row.get(2)?;
            if let Some(name) = pool {
                if let Some(index) = core::MessagePool::try_from(name)
                    .ok()
                    .map(|p| p.index())
                    .filter(|i| *i < pool_counts.len())
                {
                    pool_counts[index] += n;
                }
            } else if row.get::<_, String>(0)? == cfg.posts.default_preset {
                selected_posts += n;
            }
        }
        let rotating = cfg.posts.daily_ab && cfg.posts.message.is_none();
        let missing_pool = rotating
            && !(0..pool_counts.len()).any(|i| cfg.posts.enabled_pools[i] && pool_counts[i] > 0);
        let presets = count("SELECT count(*) FROM presets WHERE id!='__direct'")?;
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
            done + available,
            format!("{done} đã gửi · {available} còn chờ trong vòng"),
        );
        cards[2] = metric(
            posts,
            posts,
            posts,
            format!("{presets} preset · {posts} tin đã lưu"),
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
        } else if count("SELECT count(*) FROM groups WHERE enabled=1")? == 0 {
            Some((1, "Chưa có nhóm đang bật"))
        } else if eligible == 0 {
            Some((0, "Chưa có tài khoản gửi đang bật và đã đăng nhập"))
        } else if available == 0 {
            Some((1, "Các nhóm đang bật đã có kết quả trong vòng"))
        } else if missing_pool {
            Some((2, "Bật một hệ có mẫu hoặc thêm tin nhắn"))
        } else if !rotating
            && cfg
                .posts
                .message
                .as_ref()
                .map_or(selected_posts == 0, |text| text.trim().is_empty())
        {
            Some((2, "Nhập tin nhắn hoặc chọn mẫu có nội dung"))
        } else {
            None
        };
        let next = scheduler::next(db, cfg, Utc::now())?
            .map(|slot| cfg.local(slot).format("%H:%M · %d/%m/%Y").to_string())
            .unwrap_or_else(|| "Chưa lưu lịch".into());
        let cycle = db::current_cycle(db)?;
        let mut upcoming = std::collections::HashMap::new();
        if let Ok(plan) = core::preview_dashboard(db, cfg, Utc::now()) {
            for entry in plan.entries {
                if let Some(id) = entry.group_id {
                    upcoming.insert(id, entry);
                }
            }
        }
        let current_run = last.as_ref().map(|row| row.0);
        let running_ids = if running {
            current_run
                .and_then(|id| db::plan(db, id).ok())
                .map(|(plan, _)| {
                    plan.entries
                        .into_iter()
                        .filter_map(|entry| entry.group_id)
                        .collect::<std::collections::HashSet<_>>()
                })
                .unwrap_or_default()
        } else {
            Default::default()
        };
        let mut receipts = db.prepare("SELECT i.id,r.sent,r.link,coalesce(c.path,''),i.cycle,
            coalesce((SELECT json_extract(e.value,'$.account_title') FROM json_each(b.plan,'$.entries') e
                        WHERE json_extract(e.value,'$.peer')=i.peer LIMIT 1),'')
            FROM publish_intents i JOIN publish_results r ON r.intent=i.id JOIN runs b ON b.id=i.run
            LEFT JOIN captures c ON c.intent=i.id AND c.status IN ('verified_manual','verified_desktop','receipt')
            WHERE i.peer=? AND i.state='confirmed' ORDER BY i.cycle DESC,i.id DESC LIMIT 1")?;
        let mut errors = db.prepare("SELECT s.detail FROM publish_stage s JOIN runs b ON b.id=s.run
            JOIN group_permissions p ON p.id=s.permission WHERE p.group_id=? AND b.cycle=? ORDER BY s.run DESC LIMIT 1")?;
        let mut checks = db.prepare("SELECT status,checked FROM group_checks WHERE group_id=?")?;
        let mut rows = Vec::new();
        for g in db::groups(db)? {
            let receipt = receipts
                .query_row([g.peer], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                })
                .optional()?;
            let posted = receipt.as_ref().is_some_and(|r| r.4 == cycle);
            let problem: Option<String> =
                errors.query_row([g.id, cycle], |r| r.get(0)).optional()?;
            let check_info = checks
                .query_row([g.id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                })
                .optional()?;
            let check = match check_info.as_ref().map(|c| c.0.as_str()) {
                Some("verified") => 6,
                Some("bad_link") => 7,
                Some("not_group") => 8,
                Some("inaccessible" | "restricted" | "conflict") => 9,
                _ => 10,
            };
            let failed = !posted
                && (matches!(check, 7..=9)
                    || problem.is_some()
                    || matches!(g.state.as_deref(), Some("failed" | "uncertain" | "blocked")));
            let state = if !g.enabled {
                "disabled"
            } else if posted {
                "posted"
            } else if running_ids.contains(&g.id) {
                "running"
            } else if upcoming.contains_key(&g.id) {
                "next"
            } else if failed {
                "error"
            } else {
                "pending"
            };
            let (account, detail) = if posted {
                let r = receipt.as_ref().unwrap();
                let sent =
                    r.1.parse::<chrono::DateTime<Utc>>()
                        .ok()
                        .map(|time| cfg.local(time).format("%d/%m %H:%M").to_string())
                        .unwrap_or_default();
                (r.5.clone(), sent)
            } else if let Some(problem) = problem {
                (
                    upcoming
                        .get(&g.id)
                        .map(|e| e.account_title.clone())
                        .unwrap_or_default(),
                    problem,
                )
            } else if let Some(entry) = upcoming.get(&g.id) {
                (
                    entry.account_title.clone(),
                    if rotating {
                        format!("{} · {}", entry.preset, entry.post)
                    } else {
                        entry.post.clone()
                    },
                )
            } else {
                (String::new(), String::new())
            };
            let mut detail = detail;
            if let Some((status, stamp)) = check_info {
                let time = chrono::DateTime::from_timestamp(stamp, 0)
                    .map(|t| cfg.local(t).format("%d/%m %H:%M").to_string())
                    .unwrap_or_default();
                detail = format!(
                    "{} · {} · {} · {}  {}",
                    core::membership::label(&status),
                    g.title,
                    g.peer.map(|p| p.to_string()).unwrap_or_default(),
                    time,
                    detail
                );
            }
            rows.push(QueueRow {
                enabled: g.enabled,
                check,
                failed,
                id: g.id,
                peer: g.peer,
                account,
                group: core::group_label(&g.input, &g.title),
                title: g.title,
                avatar: g.avatar,
                state,
                detail,
                evidence: receipt.as_ref().map(|r| r.3.clone()).unwrap_or_default(),
                intent: receipt.as_ref().map(|r| r.0),
                has_link: receipt.is_some_and(|r| !r.2.is_empty()),
            });
        }
        Ok(Self {
            cards,
            next,
            running,
            paused,
            available,
            pool_counts,
            queued: upcoming.len() as i64,
            last: last
                .map(|(id, state, _)| format!("Lượt {id} · {}", super::local_state(&state)))
                .unwrap_or_default(),
            blocker,
            cycle,
            last_run_id: current_run,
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
                        ui.label(RichText::new("Chi tiết").size(11.).color(bento::MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("Đóng")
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
                            self.run_actions(ui, 102.);
                            super::components::stepper(
                                ui,
                                &mut self.cfg.campaign.groups_per_run,
                                1,
                                10_000,
                            );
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
                        egui::CollapsingHeader::new(format!(
                            "Danh sách nhóm · {} đang chờ",
                            self.metrics.available
                        ))
                        .id_salt("queue-list")
                        .show(ui, |ui| self.work_area(ui));
                    });
            });
    }

    fn work_area(&mut self, ui: &mut egui::Ui) {
        bento::frame(false, bento::ACCENT).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(format!("Vòng gửi {}", self.metrics.cycle));
                let status = &self.metrics.cards[1];
                ui.label(format!("{}/{} đã gửi", status.count_of, status.denominator));
                if status.denominator > 0 {
                    ui.add(
                        egui::ProgressBar::new(status.count_of as f32 / status.denominator as f32)
                            .desired_width(ui.available_width().min(140.))
                            .desired_height(5.)
                            .fill(bento::COLORS[1]),
                    );
                }
            });
            let filters = [
                (0, "Tất cả"),
                (1, "Tiếp theo"),
                (2, "Chưa gửi"),
                (3, "Đã gửi"),
                (5, "Lỗi"),
                (4, "Đã tắt"),
                (6, "Đã xác minh"),
                (7, "Sai/hết hạn"),
                (8, "Không phải nhóm"),
                (9, "Không truy cập"),
                (10, "Chưa xác minh"),
            ];
            if ui.available_width() < 1050. {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .desired_width((ui.available_width() - 104.).max(60.))
                            .hint_text("Tìm @username hoặc tên nhóm"),
                    );
                    egui::ComboBox::from_id_salt("queue-filter")
                        .width(88.)
                        .selected_text(
                            filters
                                .iter()
                                .find(|(id, _)| *id == self.filter)
                                .map_or("Tất cả", |(_, label)| *label),
                        )
                        .show_ui(ui, |ui| {
                            for (id, label) in filters {
                                ui.selectable_value(&mut self.filter, id, label);
                            }
                        });
                });
            } else {
                super::components::input(ui, &mut self.query, "Tìm @username hoặc tên nhóm");
                super::components::segmented(ui, &mut self.filter, &filters);
            }
            let query = self.query.to_lowercase();
            let mut indices: Vec<_> = self
                .metrics
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| {
                    (row.group.to_lowercase().contains(&query)
                        || row.title.to_lowercase().contains(&query))
                        && match self.filter {
                            1 => matches!(row.state, "next" | "running"),
                            2 => row.state != "posted",
                            3 => row.state == "posted",
                            4 => !row.enabled,
                            5 => row.failed,
                            6..=10 => row.check == self.filter,
                            _ => true,
                        }
                })
                .map(|(i, _)| i)
                .collect();
            if self.reverse {
                indices.sort_by_key(|index| self.metrics.rows[*index].group.to_lowercase());
            }
            let order: Vec<_> = indices.iter().map(|&i| self.metrics.rows[i].id).collect();
            let reorder = query.is_empty() && self.filter == 0 && !self.reverse;
            let visible: std::collections::BTreeSet<_> = order.iter().copied().collect();
            self.groups_marked.retain(|id| visible.contains(id));
            let focus = ui.id().with("queue-focus");
            if ui
                .interact(
                    egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO),
                    focus,
                    egui::Sense::focusable_noninteractive(),
                )
                .has_focus()
            {
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
                    self.groups_marked = visible;
                }
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                    self.groups_marked.clear();
                    self.selection_anchor = None;
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.reverse, "Tên A–Z");
                self.list_actions(ui, db::List::Groups, reorder);
                let ids: Vec<_> = self.groups_marked.iter().copied().collect();
                if !ids.is_empty() {
                    ui.label(format!("Đã chọn {} nhóm", ids.len()));
                    for (label, on) in [("Bật", true), ("Tắt", false)] {
                        if ui.button(label).clicked() {
                            self.set_enabled(db::List::Groups, &ids, on);
                        }
                    }
                    self.remove_groups_button(ui, &ids);
                }
                if ui
                    .add_enabled(
                        !order.is_empty() && !self.membership_running && !self.checking_groups,
                        egui::Button::new(if ids.is_empty() {
                            "Kiểm tra danh sách"
                        } else {
                            "Kiểm tra đã chọn"
                        }),
                    )
                    .clicked()
                    && self.save_pending()
                {
                    self.checking_groups = self
                        .tx
                        .send(super::Task::CheckGroups(if ids.is_empty() {
                            order.clone()
                        } else {
                            ids
                        }))
                        .is_ok();
                    self.note = "Đang kiểm tra nhóm…".into();
                }
            });
            let height = (ui.ctx().screen_rect().bottom() - ui.cursor().top() - 52.).max(115.);
            let row_height = if ui.available_width() > 540. {
                46.
            } else {
                65.
            };
            let next = indices
                .iter()
                .position(|index| self.metrics.rows[*index].state == "next");
            let key = (
                self.metrics.cycle,
                self.metrics.last_run_id,
                self.metrics.running,
            );
            let mut list = egui::ScrollArea::vertical()
                .id_salt("cyclic-queue")
                .max_height(height);
            if reorder
                && self.node != Some(8)
                && self.queue_scroll != Some(key)
                && !self.metrics.running
            {
                self.queue_scroll = Some(key);
                if let Some(next) = next {
                    list = list.vertical_scroll_offset(
                        next as f32 * (row_height + ui.spacing().item_spacing.y),
                    );
                }
            }
            if indices.is_empty() {
                ui.label("Không có nhóm khớp bộ lọc.");
            }
            list.show_rows(ui, row_height, indices.len(), |ui, range| {
                for &index in &indices[range] {
                    let row = self.metrics.rows[index].clone();
                    let (label, color) = match row.state {
                        "next" => ("Gửi tin nhắn", bento::COLORS[4]),
                        "running" => ("Đang chạy", bento::COLORS[0]),
                        "posted" => ("Đã gửi", bento::COLORS[1]),
                        "error" => ("Cần xử lý", Color32::LIGHT_RED),
                        "disabled" => ("Đã tắt", Color32::from_gray(100)),
                        _ => ("Chưa đến lượt", bento::MUTED),
                    };
                    let selected = self.groups_marked.contains(&row.id);
                    let color = if row.failed {
                        Color32::LIGHT_RED
                    } else {
                        color
                    };
                    let width = (ui.available_width() - 14.).max(0.);
                    let result = egui::Frame::new()
                        .fill(if selected {
                            Color32::from_rgb(23, 61, 111)
                        } else {
                            Color32::TRANSPARENT
                        })
                        .corner_radius(4.)
                        .stroke(egui::Stroke::new(
                            1.,
                            if row.failed || row.state == "next" {
                                color
                            } else {
                                bento::BORDER
                            },
                        ))
                        .inner_margin(egui::Margin::symmetric(6, 3))
                        .show(ui, |ui| {
                            ui.set_min_size(egui::vec2(width, row_height - 8.));
                            ui.horizontal(|ui| {
                                self.row_handle(ui, db::List::Groups, row.id, index, reorder);
                                if !row.avatar.is_empty() {
                                    self.avatar(ui, &row.avatar);
                                }
                                let w = (ui.available_width()
                                    - 100.
                                    - if row.intent.is_some() && row_height < 50. {
                                        175.
                                    } else {
                                        0.
                                    })
                                .max(40.);
                                let hit = ui.allocate_ui_with_layout(
                                    egui::vec2(w, 32.),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(w);
                                        ui.spacing_mut().item_spacing.y = 0.;
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "{}{}",
                                                    if selected { "✓  " } else { "" },
                                                    row.group
                                                ))
                                                .strong(),
                                            )
                                            .truncate(),
                                        );
                                        let detail =
                                            [label, row.account.as_str(), row.detail.as_str()]
                                                .into_iter()
                                                .filter(|s| !s.is_empty())
                                                .collect::<Vec<_>>()
                                                .join(" · ");
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&detail).small().color(color),
                                            )
                                            .truncate(),
                                        );
                                        detail
                                    },
                                );
                                let click = ui
                                    .interact(
                                        hit.response.rect,
                                        ui.id().with(("queue", row.id)),
                                        egui::Sense::click(),
                                    )
                                    .on_hover_text(hit.inner);
                                if click.clicked() {
                                    self.select_row(ui, db::List::Groups, &order, row.id);
                                    ui.memory_mut(|m| m.request_focus(focus));
                                }
                                if click.double_clicked() {
                                    self.open_group_details(row.id);
                                }
                                if row_height < 50. && row.intent.is_some() {
                                    self.queue_receipt_actions(ui, &row);
                                }
                                if super::lists::toggle(ui, row.enabled).clicked() {
                                    self.set_enabled(db::List::Groups, &[row.id], !row.enabled);
                                }
                                self.remove_groups_button(ui, &[row.id]);
                            });
                            if row_height >= 50. && row.intent.is_some() {
                                ui.horizontal(|ui| self.queue_receipt_actions(ui, &row));
                            }
                        })
                        .response;
                    self.drop_row(ui, &result, db::List::Groups, row.id, reorder);
                }
            });
        });
    }

    fn remove_groups_button(&mut self, ui: &mut egui::Ui, ids: &[i64]) {
        ui.menu_button("Xóa", |ui| {
            if ui
                .button(format!("Gỡ {} nhóm khỏi danh sách", ids.len()))
                .clicked()
            {
                let result = db::remove_rows(&mut self.db, db::List::Groups, ids);
                if self.outcome(result, "Đã gỡ nhóm").is_some() {
                    self.groups_marked.clear();
                    self.selection_anchor = None;
                    self.review = None;
                    self.refreshed = None;
                    if self.group.is_some_and(|id| ids.contains(&id)) {
                        self.group = None;
                    }
                }
                ui.close_menu();
            }
        });
    }
    fn queue_receipt_actions(&mut self, ui: &mut egui::Ui, row: &QueueRow) {
        if ui
            .add_enabled(row.has_link, egui::Button::new("Mở bài").small())
            .on_disabled_hover_text("Telegram chưa cung cấp link bài này")
            .clicked()
            && let Some(intent) = row.intent
        {
            self.task(super::Task::PublicationCapture(intent, false));
        }
        if ui
            .add_enabled(
                !row.evidence.is_empty() && std::path::Path::new(&row.evidence).is_file(),
                egui::Button::new("Xem ảnh").small(),
            )
            .on_disabled_hover_text("Chưa có tệp ảnh đã lưu")
            .clicked()
        {
            self.outcome(
                crate::platform::open(std::path::Path::new(&row.evidence)),
                "Đã mở ảnh",
            );
        }
        if ui.small_button("Lịch sử").clicked() {
            self.history_peer = row.peer;
            self.history_day.clear();
            self.history_run.clear();
            self.log_search.clear();
            self.selected_report = None;
            self.select(8);
        }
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
                    button_primary("▶  Gửi"),
                )
            })
            .inner
            .clicked()
            && self.save_pending()
        {
            self.starting = self
                .tx
                .send(super::Task::Start(self.cfg.posts.message.clone()))
                .is_ok();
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
                ui.label(RichText::new("Gửi tin nhắn").strong());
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
            ui.horizontal_wrapped(|ui| {
                ui.label("Mẫu");
                self.message_picker(ui);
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
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Bật hệ");
                if ui.small_button("Chia tài khoản").clicked() {
                    self.select(3);
                }
                for pool in self.cfg.posts.pools() {
                    let index = pool.index();
                    let n = self.metrics.pool_counts.get(index).copied().unwrap_or(0);
                    if n == 0 {
                        ui.add_enabled(
                            false,
                            egui::Checkbox::new(
                                &mut false,
                                format!("{} · Tắt · chưa có mẫu", pool.label()),
                            ),
                        );
                        continue;
                    }
                    let label = format!("{} · {n} mẫu", pool.label());
                    if ui
                        .checkbox(&mut self.cfg.posts.enabled_pools[index], label)
                        .changed()
                    {
                        self.review = None;
                        self.refreshed = None;
                    }
                }
            });
            if self.cfg.posts.daily_ab && self.cfg.posts.message.is_none() {
                ui.label("Tự chọn mẫu trong các hệ đã bật. Nhập bên dưới để gửi riêng lượt này.");
            }
            let mut draft = self.cfg.posts.message.clone().unwrap_or_default();
            if self.composer.show(ui, &mut draft, 8) {
                self.cfg.posts.message = Some(draft);
                self.review = None;
                self.refreshed = None;
            }
            if let Some(content) = self
                .cfg
                .posts
                .message
                .as_ref()
                .filter(|text| !text.trim().is_empty())
            {
                let post = core::PostData {
                    content: content.clone(),
                    formatting: true,
                    preset: "plain".into(),
                    ..Default::default()
                };
                if let Some(pool) = self.add_buttons(ui, true) {
                    self.save_to_pool(post, None, pool);
                }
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
            if !self.metrics.last.is_empty() {
                ui.label(
                    RichText::new(&self.metrics.last)
                        .small()
                        .color(bento::MUTED),
                );
            }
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
                                            self.cfg.posts.message.clone(),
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
                                    self.starting = self
                                        .tx
                                        .send(super::Task::Workflow(run, None, None))
                                        .is_ok();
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
                                            .send(super::Task::Workflow(
                                                run,
                                                Some(state.step),
                                                self.cfg.posts.message.clone(),
                                            ))
                                            .is_ok();
                                    }
                                });
                            }
                        });
                });
        });
    }
}
