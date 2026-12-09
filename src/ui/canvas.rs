use eframe::egui::{self, Color32, Rect, Stroke, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

pub const NODES: [(&str, &str); 8] = [
    ("accounts", "Tài khoản"),
    ("groups", "Nhóm"),
    ("posts", "Kho bài"),
    ("allocation", "Phân bổ"),
    ("schedule", "Lịch chạy"),
    ("publish", "Đăng bài"),
    ("capture", "Chụp ảnh"),
    ("report", "Gửi báo cáo"),
];
const EDGES: [(usize, usize); 7] = [(0, 3), (1, 3), (2, 3), (3, 5), (4, 5), (5, 6), (6, 7)];
#[derive(Clone, Deserialize, Serialize, PartialEq)]
pub struct Layout {
    positions: [[f32; 2]; 8],
    collapsed: [bool; 8],
    pan: [f32; 2],
    zoom: f32,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            positions: [
                [35., 35.],
                [35., 150.],
                [35., 265.],
                [245., 95.],
                [245., 245.],
                [455., 150.],
                [665., 150.],
                [875., 150.],
            ],
            collapsed: [false; 8],
            pan: [0., 0.],
            zoom: 0.8,
        }
    }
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
    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        selected: &mut Option<usize>,
        summaries: &[String; 8],
    ) -> bool {
        let mut save = false;
        let (_, view) = ui.allocate_space(ui.available_size());
        let canvas = ui.interact(view, ui.id().with("canvas"), egui::Sense::drag());
        let p = ui.painter_at(view);
        p.rect_filled(view, 0., Color32::BLACK);
        let mut y = view.min.y + 8.;
        while y < view.max.y {
            let mut x = view.min.x + 8.;
            while x < view.max.x {
                p.circle_filled(pos2(x, y), 0.8, Color32::from_rgb(48, 48, 48));
                x += 16.;
            }
            y += 16.;
        }
        let space = ui.input(|i| i.key_down(egui::Key::Space));
        if space && canvas.dragged() {
            let d = ui.input(|i| i.pointer.delta());
            self.pan[0] += d.x;
            self.pan[1] += d.y;
        }
        save |= canvas.drag_stopped();
        if let Some(mouse) = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|x| view.contains(*x))
        {
            let scroll = ui.input(|i| {
                if i.modifiers.ctrl {
                    i.raw_scroll_delta.y
                } else {
                    0.
                }
            });
            if scroll != 0. {
                let old = self.zoom;
                self.zoom = (old * (scroll / 420.).exp()).clamp(0.3, 2.5);
                let local = mouse - view.min;
                let p = local - (local - Vec2::from(self.pan)) * (self.zoom / old);
                self.pan = [p.x, p.y];
                save = true;
            }
        }
        if !ui.ctx().wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::F)) {
            let min = pos2(
                self.positions.iter().map(|p| p[0]).fold(f32::MAX, f32::min),
                self.positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min),
            );
            let max = pos2(
                self.positions
                    .iter()
                    .map(|p| p[0] + 166.)
                    .fold(f32::MIN, f32::max),
                self.positions
                    .iter()
                    .map(|p| p[1] + 76.)
                    .fold(f32::MIN, f32::max),
            );
            let size = max - min;
            self.zoom = ((view.width() - 40.) / size.x)
                .min((view.height() - 40.) / size.y)
                .clamp(0.3, 2.5);
            let origin = view.size() * 0.5 - (min.to_vec2() + size * 0.5) * self.zoom;
            self.pan = [origin.x, origin.y];
            save = true;
        }
        let zoom = self.zoom;
        let base = view.min + Vec2::from(self.pan);
        let rects: [Rect; 8] = std::array::from_fn(|i| {
            Rect::from_min_size(
                base + Vec2::from(self.positions[i]) * zoom,
                vec2(166., if self.collapsed[i] { 28. } else { 72. }) * zoom,
            )
        });
        let accent = Color32::from_rgb(115, 201, 166);
        for (a, b) in EDGES {
            let start = rects[a].right_center();
            let end = rects[b].left_center();
            if !Rect::from_two_pos(start, end)
                .expand(100. * zoom)
                .intersects(view)
            {
                continue;
            }
            let bend = (end.x - start.x).abs().max(45. * zoom) * 0.6;
            p.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [start, start + vec2(bend, 0.), end - vec2(bend, 0.), end],
                false,
                Color32::TRANSPARENT,
                Stroke::new(1.3, accent.gamma_multiply(0.65)),
            ));
        }
        for (i, rect) in rects.into_iter().enumerate() {
            if !rect.intersects(view) {
                continue;
            }
            let header = Rect::from_min_size(rect.min, vec2(rect.width(), 28. * zoom));
            let toggle = Rect::from_min_max(
                pos2(header.right() - 28. * zoom, header.top()),
                header.right_bottom(),
            );
            let drag = Rect::from_min_max(header.min, pos2(toggle.left(), header.bottom()));
            let head = ui.interact(
                drag,
                ui.id().with(NODES[i].0),
                egui::Sense::click_and_drag(),
            );
            let click = ui.interact(
                rect,
                ui.id().with((NODES[i].0, "body")),
                egui::Sense::click(),
            );
            let fold = ui.interact(
                toggle,
                ui.id().with((NODES[i].0, "toggle")),
                egui::Sense::click(),
            );
            if head.clicked() || click.clicked() || head.drag_started() {
                *selected = Some(i);
            }
            if fold.clicked() {
                self.collapsed[i] = !self.collapsed[i];
                save = true;
            }
            if head.dragged() {
                let d = ui.input(|i| i.pointer.delta());
                let target = if space {
                    &mut self.pan
                } else {
                    &mut self.positions[i]
                };
                let scale = if space { 1. } else { zoom };
                target[0] += d.x / scale;
                target[1] += d.y / scale;
            }
            save |= head.drag_stopped();
            p.rect_filled(rect, 4., Color32::from_gray(20));
            p.rect_filled(header, 4., Color32::from_gray(32));
            p.rect_stroke(
                rect,
                4.,
                Stroke::new(
                    1.,
                    if *selected == Some(i) {
                        accent
                    } else {
                        Color32::from_gray(51)
                    },
                ),
                egui::StrokeKind::Inside,
            );
            p.text(
                header.left_center() + vec2(9. * zoom, 0.),
                egui::Align2::LEFT_CENTER,
                NODES[i].1,
                egui::FontId::proportional(14. * zoom),
                Color32::from_gray(234),
            );
            p.text(
                toggle.center(),
                egui::Align2::CENTER_CENTER,
                if self.collapsed[i] { "+" } else { "−" },
                egui::FontId::proportional(13. * zoom),
                accent,
            );
            if !self.collapsed[i] {
                p.with_clip_rect(rect.intersect(view)).text(
                    rect.left_bottom() + vec2(9. * zoom, -15. * zoom),
                    egui::Align2::LEFT_BOTTOM,
                    &summaries[i],
                    egui::FontId::proportional(12. * zoom),
                    Color32::from_gray(170),
                );
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            *selected = None;
        }
        save
    }
}
