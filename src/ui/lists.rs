use super::{App, bento};
use crate::database::{self as db, List};
use eframe::egui::{self, RichText, Stroke};
use std::collections::BTreeSet;

pub(super) struct OrderChange {
    list: List,
    previous: Vec<i64>,
    next: Vec<i64>,
}

#[derive(Clone)]
struct Drag {
    list: List,
    ids: BTreeSet<i64>,
}

impl App {
    fn marked(&mut self, list: List) -> &mut BTreeSet<i64> {
        match list {
            List::Accounts => &mut self.accounts_marked,
            List::Groups => &mut self.groups_marked,
        }
    }

    pub(super) fn select_row(&mut self, ui: &egui::Ui, list: List, order: &[i64], id: i64) {
        let modifiers = ui.input(|i| i.modifiers);
        if modifiers.shift
            && let Some((kind, anchor)) = self.selection_anchor
            && kind == list
            && let Some(a) = order.iter().position(|&row| row == anchor)
            && let Some(b) = order.iter().position(|&row| row == id)
        {
            if !modifiers.command {
                self.marked(list).clear();
            }
            self.marked(list)
                .extend(order[a.min(b)..=a.max(b)].iter().copied());
            return;
        }
        if modifiers.command {
            if !self.marked(list).remove(&id) {
                self.marked(list).insert(id);
            }
        } else {
            self.marked(list).clear();
            self.marked(list).insert(id);
        }
        self.selection_anchor = Some((list, id));
    }

    pub(super) fn row_handle(
        &mut self,
        ui: &mut egui::Ui,
        list: List,
        id: i64,
        index: usize,
        reorder: bool,
    ) {
        let marked = self.marked(list);
        let drag = ui.add_enabled(
            reorder,
            egui::Label::new(RichText::new("⠿").color(bento::MUTED)).sense(egui::Sense::drag()),
        );
        drag.dnd_set_drag_payload(Drag {
            list,
            ids: if marked.contains(&id) {
                marked.clone()
            } else {
                BTreeSet::from([id])
            },
        });
        drag.on_hover_text("Kéo để đổi thứ tự. Ctrl hoặc Shift để chọn nhiều dòng.");
        ui.label(
            RichText::new(format!("{:02}", index + 1))
                .small()
                .color(bento::MUTED),
        );
    }

    pub(super) fn drop_row(
        &mut self,
        ui: &mut egui::Ui,
        row: &egui::Response,
        list: List,
        id: i64,
        reorder: bool,
    ) {
        if !reorder {
            return;
        }
        let Some(payload) = row
            .dnd_hover_payload::<Drag>()
            .filter(|p| p.list == list && !p.ids.contains(&id))
        else {
            return;
        };
        let below = ui.input(|i| {
            i.pointer
                .hover_pos()
                .is_some_and(|p| p.y > row.rect.center().y)
        });
        let edge = if below {
            row.rect.bottom()
        } else {
            row.rect.top()
        };
        ui.painter()
            .hline(row.rect.x_range(), edge, Stroke::new(2., bento::ACCENT));
        let visible = ui.clip_rect();
        if row.rect.top() - visible.top() < 23. {
            ui.scroll_with_delta(egui::vec2(0., 8.));
        } else if visible.bottom() - row.rect.bottom() < 23. {
            ui.scroll_with_delta(egui::vec2(0., -8.));
        }
        if row.dnd_release_payload::<Drag>().is_some() {
            self.move_rows(list, &payload.ids, Some((id, below)));
        }
    }

    fn move_rows(&mut self, list: List, ids: &BTreeSet<i64>, target: Option<(i64, bool)>) {
        let Ok(previous) = list.order(&self.db) else {
            return;
        };
        let (moving, mut next): (Vec<_>, Vec<_>) =
            previous.iter().copied().partition(|id| ids.contains(id));
        let insert = match target {
            Some((id, below)) => next
                .iter()
                .position(|row| *row == id)
                .map(|pos| pos + usize::from(below)),
            None => Some(0),
        };
        let Some(insert) = insert else {
            return;
        };
        next.splice(insert..insert, moving);
        if previous != next {
            let result = list.reorder(&mut self.db, &next);
            if self.outcome(result, "Đã lưu thứ tự ưu tiên").is_some() {
                self.reorder_undo.push(OrderChange {
                    list,
                    previous,
                    next,
                });
                if self.reorder_undo.len() > 24 {
                    self.reorder_undo.remove(0);
                }
                self.reorder_redo.clear();
                self.refreshed = None;
            }
        }
    }

    pub(super) fn undo_order(&mut self, redo: bool) {
        let selection = if redo {
            self.reorder_redo.pop()
        } else {
            self.reorder_undo.pop()
        };
        if let Some(change) = selection {
            let result = change.list.reorder(
                &mut self.db,
                if redo { &change.next } else { &change.previous },
            );
            if self.outcome(result, "Đã lưu thứ tự ưu tiên").is_some() {
                if redo {
                    self.reorder_undo.push(change);
                } else {
                    self.reorder_redo.push(change);
                }
                self.refreshed = None;
            }
        }
    }

    pub(super) fn set_enabled(&mut self, list: List, ids: &[i64], enabled: bool) {
        let result = list.enable(&mut self.db, ids, enabled);
        self.outcome(result, "Đã lưu trạng thái");
        self.refreshed = None;
    }

    pub(super) fn list_actions(&mut self, ui: &mut egui::Ui, list: List, reorder: bool) {
        let marked = self.marked(list).clone();
        if reorder && !marked.is_empty() && !ui.ctx().wants_keyboard_input() {
            let movement = ui.input_mut(|i| {
                let modifiers = egui::Modifiers::ALT;
                if i.consume_key(modifiers, egui::Key::Home) {
                    Some(false)
                } else if i.consume_key(modifiers, egui::Key::End) {
                    Some(true)
                } else {
                    None
                }
            });
            if let Some(end) = movement {
                self.move_endpoint(list, &marked, end);
            }
        }
        ui.menu_button(
            if marked.is_empty() {
                "Thao tác danh sách"
            } else {
                "Thao tác mục đã chọn"
            },
            |ui| {
                let selected: Vec<_> = marked.iter().copied().collect();
                if reorder {
                    for (enabled, label) in [(true, "Bật tất cả"), (false, "Tắt tất cả")]
                    {
                        if ui.button(label).clicked()
                            && let Ok(all) = list.order(&self.db)
                        {
                            self.set_enabled(list, &all, enabled);
                            ui.close_menu();
                        }
                    }
                }
                for (enabled, label) in [(true, "Bật mục đã chọn"), (false, "Tắt mục đã chọn")]
                {
                    if ui
                        .add_enabled(!selected.is_empty(), egui::Button::new(label))
                        .clicked()
                    {
                        self.set_enabled(list, &selected, enabled);
                        ui.close_menu();
                    }
                }
                for (end, label) in [
                    (false, "Đưa lên đầu · Alt+Home"),
                    (true, "Đưa xuống cuối · Alt+End"),
                ] {
                    if ui
                        .add_enabled(reorder && !selected.is_empty(), egui::Button::new(label))
                        .clicked()
                    {
                        self.move_endpoint(list, &marked, end);
                        ui.close_menu();
                    }
                }
            },
        );
    }

    fn move_endpoint(&mut self, list: db::List, marked: &BTreeSet<i64>, end: bool) {
        if !end {
            self.move_rows(list, marked, None);
        } else if let Ok(order) = list.order(&self.db)
            && let Some(id) = order.into_iter().rev().find(|id| !marked.contains(id))
        {
            self.move_rows(list, marked, Some((id, true)));
        }
    }
}

pub(super) fn toggle(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28., 16.), egui::Sense::click());
    let fill = if on {
        bento::ACCENT
    } else {
        egui::Color32::from_gray(54)
    };
    ui.painter().rect_filled(rect, 8, fill);
    let x = if on {
        rect.right() - 8.
    } else {
        rect.left() + 8.
    };
    ui.painter().circle_filled(
        egui::pos2(x, rect.center().y),
        5.,
        if on {
            egui::Color32::from_gray(35)
        } else {
            bento::MUTED
        },
    );
    response.on_hover_text(if on {
        "Đang bật · bấm để tắt"
    } else {
        "Đã tắt · bấm để bật"
    })
}
