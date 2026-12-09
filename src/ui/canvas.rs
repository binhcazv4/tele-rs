use eframe::egui::{self, Color32, Rect, Stroke, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

pub const NODES: [(&str, &str, &str); 9] = [
    ("accounts", "Tài khoản", "Quét profile"),
    ("groups", "Nhóm", "Nhập liên kết"),
    ("posts", "Kho bài", "Bài mới"),
    ("allocation", "Phân bổ", "Xem phân bổ"),
    ("schedule", "Lịch chạy", "Chỉnh lịch"),
    ("publish", "Đăng bài", "Xem trước lượt"),
    ("capture", "Chụp ảnh", "Ảnh gần nhất"),
    ("report", "Gửi báo cáo", "Xem tổng kết"),
    ("log", "Lịch sử", "Chọn bài"),
];
const EDGES: [(usize, usize); 9] = [
    (0, 3),
    (1, 3),
    (2, 3),
    (3, 5),
    (4, 5),
    (5, 6),
    (6, 7),
    (5, 8),
    (8, 7),
];
const PRIMARY: &[usize] = &[1, 3, 5, 6, 7];
const WIDTH: f32 = 154.;
const HEIGHT: f32 = 109.;
const STEP: f32 = 210.;
const ROW: f32 = 145.;
pub const ACCENT: Color32 = Color32::from_rgb(119, 221, 184);
pub const MUTED: Color32 = Color32::from_rgb(150, 164, 180);
const OUTLINE: Color32 = Color32::from_gray(48);

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Layout {
    positions: [[f32; 2]; NODES.len()],
    collapsed: [bool; NODES.len()],
    pan: [f32; 2],
    zoom: f32,
    auto_fit: bool,
    pub locked: bool,
    pub minimap: bool,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            positions: [
                [0., 0.],
                [0., ROW],
                [0., ROW * 2.],
                [STEP, ROW],
                [STEP * 2., ROW * 2.],
                [STEP * 2., ROW],
                [STEP * 3., ROW],
                [STEP * 4., ROW],
                [STEP * 3., ROW * 2.],
            ],
            collapsed: [false; NODES.len()],
            pan: [0., 0.],
            zoom: 1.,
            auto_fit: true,
            locked: false,
            minimap: false,
        }
    }
}

pub struct Interaction {
    pub save: bool,
    pub action: Option<usize>,
    pub selected_node: bool,
}

pub fn load_icons(ctx: &egui::Context) -> [egui::TextureHandle; NODES.len()] {
    let files: [&[u8]; 9] = [
        include_bytes!("../../assets/icons/accounts.png"),
        include_bytes!("../../assets/icons/groups.png"),
        include_bytes!("../../assets/icons/posts.png"),
        include_bytes!("../../assets/icons/allocation.png"),
        include_bytes!("../../assets/icons/schedule.png"),
        include_bytes!("../../assets/icons/publish.png"),
        include_bytes!("../../assets/icons/capture.png"),
        include_bytes!("../../assets/icons/report.png"),
        include_bytes!("../../assets/icons/log.png"),
    ];
    std::array::from_fn(|index| {
        let image = image::load_from_memory(files[index])
            .expect("icon PNG")
            .into_rgba8();
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        );
        ctx.load_texture(NODES[index].0, color, egui::TextureOptions::LINEAR)
    })
}

impl Layout {
    pub fn valid(&self) -> bool {
        self.zoom.is_finite()
            && (0.3..=2.5).contains(&self.zoom)
            && self
                .positions
                .iter()
                .flatten()
                .chain(self.pan.iter())
                .all(|x| x.is_finite() && x.abs() < 1e6)
    }
    pub fn fit(&mut self) {
        self.auto_fit = true;
    }
    fn fit_view(&mut self, view: Rect) {
        let bounds = self.positions.iter().fold(Rect::NOTHING, |bounds, p| {
            bounds.union(Rect::from_min_size(pos2(p[0], p[1]), vec2(WIDTH, HEIGHT)))
        });
        self.zoom = ((view.width() - 54.) / bounds.width())
            .min((view.height() - 62.) / bounds.height())
            .clamp(0.3, 1.4);
        let pan = view.size() * 0.5 - bounds.center().to_vec2() * self.zoom;
        self.pan = [pan.x, pan.y];
    }

    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        selected: &mut Option<usize>,
        summaries: &[String; NODES.len()],
        icons: &[egui::TextureHandle; NODES.len()],
    ) -> Interaction {
        let mut result = Interaction {
            save: false,
            action: None,
            selected_node: false,
        };
        let (_, view) = ui.allocate_space(ui.available_size());
        let canvas = ui.interact(view, ui.id().with("canvas"), egui::Sense::drag());
        let painter = ui.painter_at(view);
        painter.rect_filled(view, 0., Color32::BLACK);
        let mut y = view.top() + 10.;
        while y < view.bottom() {
            let mut x = view.left() + 10.;
            while x < view.right() {
                painter.circle_filled(pos2(x, y), 0.75, Color32::from_gray(37));
                x += 20.;
            }
            y += 20.;
        }

        let (space, fit, escape, pointer, delta, scroll) = ui.input(|i| {
            (
                i.key_down(egui::Key::Space),
                i.key_pressed(egui::Key::F),
                i.key_pressed(egui::Key::Escape),
                i.pointer.hover_pos(),
                i.pointer.delta(),
                if i.modifiers.ctrl {
                    i.raw_scroll_delta.y
                } else {
                    0.
                },
            )
        });
        if fit && !ui.ctx().wants_keyboard_input() {
            self.fit();
            result.save = true;
        }
        if self.auto_fit {
            self.fit_view(view);
        }
        if space && canvas.dragged() {
            self.auto_fit = false;
            self.pan[0] += delta.x;
            self.pan[1] += delta.y;
        }
        result.save |= canvas.drag_stopped();
        if let Some(mouse) = pointer.filter(|p| view.contains(*p))
            && scroll != 0.
        {
            self.auto_fit = false;
            let old = self.zoom;
            self.zoom = (old * (scroll / 420.).exp()).clamp(0.3, 2.5);
            let local = mouse - view.min;
            let pan = local - (local - Vec2::from(self.pan)) * (self.zoom / old);
            self.pan = [pan.x, pan.y];
            result.save = true;
        }
        let scale = self.zoom;
        let base = view.min + Vec2::from(self.pan);
        let rects: [Rect; NODES.len()] = std::array::from_fn(|i| {
            Rect::from_min_size(
                base + Vec2::from(self.positions[i]) * scale,
                vec2(WIDTH, if self.collapsed[i] { 38. } else { HEIGHT }) * scale,
            )
        });
        for (from, to) in EDGES {
            let branch = !PRIMARY.contains(&from) || !PRIMARY.contains(&to);
            let y = |r: Rect| r.top() + 18. * scale;
            let (a, b) = if from == 4 {
                (rects[from].center_top(), rects[to].center_bottom())
            } else {
                (
                    pos2(rects[from].right(), y(rects[from])),
                    pos2(rects[to].left(), y(rects[to])),
                )
            };
            if !Rect::from_two_pos(a, b)
                .expand(60. * scale)
                .intersects(view)
            {
                continue;
            }
            let bend = (b.x - a.x).abs().clamp(35. * scale, 220. * scale) * 0.6;
            let (p, q) = if from == 4 {
                (a - vec2(0., 24. * scale), b + vec2(0., 24. * scale))
            } else {
                (a + vec2(bend, 0.), b - vec2(bend, 0.))
            };
            let color = if branch {
                Color32::from_rgb(67, 85, 113)
            } else {
                Color32::from_rgb(77, 160, 142)
            };
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [a, p, q, b],
                false,
                Color32::TRANSPARENT,
                Stroke::new(1.5, color),
            ));
            painter.circle_filled(a, 2.6 * scale, color);
            painter.circle_filled(b, 2.6 * scale, color);
        }
        for (index, rect) in rects.into_iter().enumerate() {
            if !rect.intersects(view) {
                continue;
            }
            let (id, title, label) = NODES[index];
            let is_selected = *selected == Some(index);
            let header = Rect::from_min_size(rect.min, vec2(rect.width(), 36. * scale));
            let fold_area = Rect::from_min_max(
                pos2(header.right() - 24. * scale, header.top()),
                header.right_bottom(),
            );
            let drag_area = Rect::from_min_max(header.min, pos2(fold_area.left(), header.bottom()));
            let header_response = ui.interact(
                drag_area,
                ui.id().with((id, "header")),
                egui::Sense::click_and_drag(),
            );
            let fold = ui.interact(
                fold_area,
                ui.id().with((id, "toggle")),
                egui::Sense::click(),
            );
            let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.right_bottom());
            let button_area = Rect::from_min_max(
                rect.left_bottom() + vec2(10., -35.) * scale,
                rect.right_bottom() + vec2(-10., -10.) * scale,
            );
            painter.rect_filled(
                rect,
                8,
                if is_selected {
                    Color32::from_gray(25)
                } else {
                    Color32::from_gray(20)
                },
            );
            painter.rect_stroke(
                rect,
                8,
                Stroke::new(1., if is_selected { ACCENT } else { OUTLINE }),
                egui::StrokeKind::Inside,
            );
            let dot = pos2(rect.left() + 12. * scale, header.center().y);
            painter.image(
                icons[index].id(),
                Rect::from_center_size(dot + vec2(3. * scale, 0.), vec2(14., 14.) * scale),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                if PRIMARY.contains(&index) {
                    ACCENT
                } else {
                    Color32::from_rgb(145, 164, 220)
                },
            );
            painter.text(
                dot + vec2(15. * scale, 0.),
                egui::Align2::LEFT_CENTER,
                title,
                egui::FontId::proportional(14. * scale),
                Color32::from_rgb(232, 240, 248),
            );
            painter.text(
                fold_area.center(),
                egui::Align2::CENTER_CENTER,
                if self.collapsed[index] { "+" } else { "−" },
                egui::FontId::proportional(13. * scale),
                MUTED,
            );
            if header_response.clicked() || header_response.drag_started() {
                *selected = Some(index);
                result.selected_node = true;
            }
            if fold.clicked() {
                self.collapsed[index] = !self.collapsed[index];
                result.save = true;
            }
            if header_response.dragged() && (!self.locked || space) {
                self.auto_fit = false;
                if space {
                    self.pan[0] += delta.x;
                    self.pan[1] += delta.y;
                } else {
                    self.positions[index][0] += delta.x / scale;
                    self.positions[index][1] += delta.y / scale;
                }
            }
            result.save |= header_response.drag_stopped();
            if !self.collapsed[index] {
                let body_click =
                    ui.interact(body, ui.id().with((id, "body")), egui::Sense::click());
                let action = ui.interact(
                    button_area,
                    ui.id().with((id, "action")),
                    egui::Sense::click(),
                );
                if body_click.clicked() || action.clicked() {
                    *selected = Some(index);
                    result.selected_node = true;
                }
                if action.clicked() {
                    result.action = Some(index);
                }
                painter.with_clip_rect(rect.intersect(view)).text(
                    pos2(rect.left() + 11. * scale, header.bottom() + 14. * scale),
                    egui::Align2::LEFT_CENTER,
                    &summaries[index],
                    egui::FontId::proportional(12. * scale),
                    MUTED,
                );
                painter.rect_filled(
                    button_area,
                    5,
                    if action.hovered() {
                        Color32::from_gray(52)
                    } else {
                        Color32::from_gray(34)
                    },
                );
                painter.text(
                    button_area.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(11.5 * scale),
                    Color32::from_rgb(210, 227, 235),
                );
            }
        }
        if self.minimap {
            let map = Rect::from_min_size(view.right_bottom() - vec2(153., 87.), vec2(141., 75.));
            let world = self.positions.iter().fold(Rect::NOTHING, |r, p| {
                r.union(Rect::from_min_size(pos2(p[0], p[1]), vec2(WIDTH, HEIGHT)))
            });
            let scale = (map.width() / world.width()).min(map.height() / world.height()) * 0.86;
            let project = |p: egui::Pos2| map.center() + (p - world.center()) * scale;
            painter.rect_filled(map, 6, Color32::from_gray(17));
            painter.rect_stroke(map, 6, Stroke::new(1., OUTLINE), egui::StrokeKind::Inside);
            for (index, p) in self.positions.iter().enumerate() {
                painter.rect_filled(
                    Rect::from_min_size(project(pos2(p[0], p[1])), vec2(WIDTH, HEIGHT) * scale),
                    2,
                    if *selected == Some(index) {
                        ACCENT
                    } else {
                        Color32::from_gray(80)
                    },
                );
            }
            let top_left = pos2(-self.pan[0] / self.zoom, -self.pan[1] / self.zoom);
            let bottom_right = top_left + view.size() / self.zoom;
            painter.with_clip_rect(map).rect_stroke(
                Rect::from_two_pos(project(top_left), project(bottom_right)),
                0,
                Stroke::new(1., Color32::from_gray(220)),
                egui::StrokeKind::Inside,
            );
        }
        if escape && !ui.ctx().wants_keyboard_input() {
            *selected = None;
        }
        result
    }
}
