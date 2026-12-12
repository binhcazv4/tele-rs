use eframe::egui::{self, Color32, RichText, Stroke, pos2, vec2};

pub const ACCENT: Color32 = Color32::from_rgb(131, 217, 182);
pub const MUTED: Color32 = Color32::from_gray(153);
pub const BORDER: Color32 = Color32::from_gray(68);
pub const CARD: Color32 = Color32::from_gray(16);

pub const MODULES: [(&str, &str); 9] = [
    ("accounts", "Tài khoản"),
    ("groups", "Nhóm"),
    ("posts", "Tin nhắn"),
    ("allocation", "Thiết lập lượt"),
    ("schedule", "Lịch chạy"),
    ("preview", "Xem trước lượt"),
    ("capture", "Chụp ảnh"),
    ("report", "Báo cáo"),
    ("history", "Lịch sử"),
];
pub const COLORS: [Color32; 9] = [
    Color32::from_rgb(97, 189, 241),
    Color32::from_rgb(168, 223, 125),
    Color32::from_rgb(189, 157, 245),
    ACCENT,
    Color32::from_rgb(234, 199, 126),
    ACCENT,
    Color32::from_rgb(115, 158, 245),
    Color32::from_rgb(233, 145, 181),
    ACCENT,
];

pub fn frame(selected: bool, color: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(
            if selected { 3. } else { 2. },
            if selected {
                color
            } else {
                color.gamma_multiply(0.55)
            },
        ))
        .corner_radius(7)
        .inner_margin(egui::Margin::symmetric(12, 9))
}

#[derive(Clone, Default)]
pub struct Metric {
    pub count: i64,
    pub count_of: i64,
    pub denominator: i64,
    pub detail: String,
}

pub fn metric_ring(ui: &mut egui::Ui, count: i64, total: i64, color: Color32) {
    if total <= 0 || count < 0 || count > total {
        return;
    }
    let ratio = count as f32 / total as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(52., 52.), egui::Sense::hover());
    let center = rect.center();
    let painter = ui.painter();
    painter.circle_stroke(center, 21., Stroke::new(8., Color32::from_gray(41)));
    if count > 0 {
        let segments = (ratio * 44.).ceil().max(2.) as usize;
        let points = (0..=segments)
            .map(|step| {
                let angle = std::f32::consts::TAU * ratio * step as f32 / segments as f32;
                center + vec2(angle.sin(), -angle.cos()) * 21.
            })
            .collect::<Vec<_>>();
        painter.circle_filled(points[0], 4., color);
        painter.circle_filled(points[segments], 4., color);
        painter.add(egui::Shape::line(points, Stroke::new(8., color)));
    }
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        format!("{:.0}%", ratio * 100.),
        egui::FontId::proportional(10.),
        color,
    );
}

pub fn metric_card(
    ui: &mut egui::Ui,
    id: usize,
    metric: &Metric,
    selected: bool,
    height: f32,
) -> bool {
    let width = ui.available_width();
    let response = frame(selected, COLORS[id])
        .show(ui, |ui| {
            ui.set_min_size(vec2((width - 29.).max(0.), height - 20.));
            ui.set_max_width((width - 29.).max(0.));
            let content = (width - 29.).max(0.);
            ui.allocate_ui_with_layout(
                vec2(content, height - 20.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let ring_width = if id != 1 && width > 122. && metric.denominator > 0 {
                        59.
                    } else {
                        0.
                    };
                    let text_width = (content - ring_width - ui.spacing().item_spacing.x).max(0.);
                    ui.allocate_ui_with_layout(
                        vec2(text_width, height - 22.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_width(text_width);
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.label(RichText::new(MODULES[id].1).color(MUTED).size(12.));
                            ui.label(
                                RichText::new(format!("{:02}", metric.count))
                                    .size(29.)
                                    .strong(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&metric.detail).color(MUTED).size(10.),
                                )
                                .truncate(),
                            );
                        },
                    );
                    if ring_width > 0. {
                        metric_ring(ui, metric.count_of, metric.denominator, COLORS[id]);
                    }
                },
            );
        })
        .response;
    ui.interact(
        response.rect,
        ui.id().with(("metric", id)),
        egui::Sense::click(),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(&metric.detail)
    .clicked()
}

pub fn row(ui: &mut egui::Ui, columns: &[usize], mut draw: impl FnMut(&mut egui::Ui, usize)) {
    let width = ui.available_width();
    let capacity = if width >= 900. {
        6
    } else if width >= 480. {
        3
    } else {
        2
    };
    for line in columns.chunks(capacity.min(columns.len())) {
        ui.columns(line.len(), |uis| {
            for (ui, id) in uis.iter_mut().zip(line) {
                draw(ui, *id);
            }
        });
    }
}

pub fn schedule(ui: &mut egui::Ui, date: &str, state: &str, selected: bool) -> bool {
    let width = ui.available_width();
    let response = frame(selected, COLORS[4])
        .show(ui, |ui| {
            ui.set_min_size(vec2((width - 29.).max(0.), 66.));
            ui.set_max_width((width - 29.).max(0.));
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(29., 29.), egui::Sense::hover());
                let c = rect.center();
                let stroke = Stroke::new(1.6, COLORS[4]);
                ui.painter().circle_stroke(c, 12., stroke);
                ui.painter().line_segment([c, pos2(c.x + 5., c.y)], stroke);
                ui.painter().line_segment([pos2(c.x, c.y - 7.), c], stroke);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Lịch chạy").small().color(MUTED));
                    ui.add(egui::Label::new(RichText::new(date).strong()).truncate());
                    ui.label(RichText::new(state).small().color(COLORS[4]));
                });
            });
        })
        .response;
    ui.interact(
        response.rect,
        ui.id().with("schedule-card"),
        egui::Sense::click(),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}
