use crate::core;
use eframe::egui::{self, TextBuffer};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Editor {
    selection: Range<usize>,
    link: Option<(Range<usize>, String)>,
    source: String,
}

#[derive(Default, Clone, PartialEq)]
struct Style {
    markers: Vec<&'static str>,
    url: Option<String>,
}

#[derive(Default)]
struct Buffer {
    text: String,
    styles: Vec<Style>,
}

impl Buffer {
    fn parse(input: &str) -> Self {
        let mut buffer = Self::default();
        core::walk_message(input, &mut Vec::new(), &mut |text, markers, url| {
            buffer.text.push_str(text);
            let style = Style {
                markers: markers.to_vec(),
                url: url.map(String::from),
            };
            buffer
                .styles
                .extend(std::iter::repeat_n(style, text.chars().count()));
        });
        buffer
    }

    fn markdown(&self) -> String {
        let mut result = String::new();
        let mut previous = &Style::default();
        let empty = Style::default();
        for (letter, style) in self
            .text
            .chars()
            .zip(&self.styles)
            .chain(std::iter::once(('\0', &empty)))
        {
            if previous != style {
                if let Some(url) = &previous.url {
                    result.push_str(&format!("]({url})"));
                }
                let shared = previous
                    .markers
                    .iter()
                    .zip(&style.markers)
                    .take_while(|(a, b)| a == b)
                    .count();
                for marker in previous.markers[shared..].iter().rev() {
                    result.push_str(marker);
                }
                for marker in &style.markers[shared..] {
                    result.push_str(marker);
                }
                if style.url.is_some() {
                    result.push('[');
                }
            }
            if letter != '\0' {
                result.push(letter);
            }
            previous = style;
        }
        result
    }
}

impl TextBuffer for Buffer {
    fn is_mutable(&self) -> bool {
        true
    }
    fn as_str(&self) -> &str {
        &self.text
    }
    fn insert_text(&mut self, value: &str, at: usize) -> usize {
        let at = at.min(self.styles.len());
        let mut insert = Self::parse(&super::paste::normalize(value));
        if at > 0 && self.styles.get(at) == self.styles.get(at - 1) && insert.text == value {
            insert.styles.fill(self.styles[at - 1].clone());
        }
        let count = insert.styles.len();
        self.text.insert_text(&insert.text, at);
        self.styles.splice(at..at, insert.styles);
        count
    }
    fn delete_char_range(&mut self, range: Range<usize>) {
        let range = range.start.min(self.styles.len())..range.end.min(self.styles.len());
        self.text.delete_char_range(range.clone());
        self.styles.drain(range);
    }
}

pub(super) fn summary(source: &str) -> String {
    Buffer::parse(source)
        .text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_link(value: &str) -> &str {
    let mut url = value.trim();
    while let Some(inner) = url
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    {
        url = inner.trim();
    }
    url
}

impl Editor {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, source: &mut String, rows: usize) -> bool {
        if self.source != *source {
            self.selection = 0..0;
            self.link = None;
        }
        let mut buffer = Buffer::parse(source);
        let mut changed = false;
        let mut job = super::components::message_layout(&core::message_html(source));
        let mut layout = |ui: &egui::Ui, text: &str, width: f32| {
            if job.text != text {
                return ui.fonts(|f| {
                    f.layout(
                        text.into(),
                        egui::FontId::proportional(15.),
                        ui.visuals().text_color(),
                        width,
                    )
                });
            }
            job.wrap.max_width = width;
            ui.fonts(|f| f.layout_job(job.clone()))
        };
        let id = ui.make_persistent_id("rich-composer");
        super::paste::enrich(ui, id);
        let edit = egui::TextEdit::multiline(&mut buffer)
            .id(id)
            .desired_width(f32::INFINITY)
            .desired_rows(rows)
            .hint_text("Nhập tin nhắn hoặc dán Markdown…")
            .layouter(&mut layout)
            .show(ui);
        if edit.response.changed() {
            changed = true;
            self.link = None;
        }
        if let Some(range) = edit.cursor_range
            && edit.response.has_focus()
        {
            let selected = range.as_sorted_char_range();
            if self.selection != selected {
                self.link = None;
                if !selected.is_empty() && selected.end <= buffer.styles.len() {
                    let url = buffer.styles[selected.start]
                        .url
                        .clone()
                        .unwrap_or_default();
                    self.link = Some((selected.clone(), url));
                }
                self.selection = selected;
            }
        }
        if self.selection.end > buffer.styles.len() {
            self.selection = 0..0;
        }
        let mut range = self.selection.clone();
        let index = range.start;
        let target = buffer.styles.get(index).and_then(|style| style.url.clone());
        if target.is_some() && range.is_empty() {
            while range.start > 0 && buffer.styles[range.start - 1].url == target {
                range.start -= 1;
            }
            while range.end < buffer.styles.len() && buffer.styles[range.end].url == target {
                range.end += 1;
            }
        }
        if !range.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (name, marker) in [
                    ("Đậm", "**"),
                    ("Nghiêng", "*"),
                    ("Gạch dưới", "__"),
                    ("Gạch ngang", "~~"),
                ] {
                    if ui
                        .add_enabled(!self.selection.is_empty(), egui::Button::new(name).small())
                        .clicked()
                    {
                        let styles = &mut buffer.styles[self.selection.clone()];
                        let remove = styles.iter().all(|style| style.markers.contains(&marker));
                        for style in styles {
                            style.markers.retain(|item| *item != marker);
                            if !remove {
                                style.markers.push(marker);
                            }
                        }
                        changed = true;
                    }
                }
                if self.link.is_none()
                    && ui
                        .small_button(if target.is_some() {
                            "Sửa link"
                        } else {
                            "Gắn link"
                        })
                        .clicked()
                {
                    self.link = Some((range, target.unwrap_or_default()));
                }
            });
        }
        let mut close = false;
        if let Some((span, url)) = &mut self.link {
            ui.horizontal_wrapped(|ui| {
                let input = ui.add(
                    egui::TextEdit::singleline(url)
                        .hint_text("Dán liên kết…")
                        .desired_width((ui.available_width() - 190.).max(120.)),
                );
                if input.changed() && clean_link(url) != url {
                    *url = clean_link(url).to_owned();
                }
                let valid = core::https_url(url.trim()).is_some()
                    && !url.contains(['(', ')', '\n'])
                    && !buffer.char_range(span.clone()).contains(['[', ']', '\n']);
                let apply = ui
                    .add_enabled(valid, egui::Button::new("Áp dụng"))
                    .clicked()
                    || (valid
                        && input.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                let remove = buffer.styles[span.clone()].iter().any(|s| s.url.is_some())
                    && ui.button("Gỡ link").clicked();
                if apply || remove {
                    for style in &mut buffer.styles[span.clone()] {
                        style.url = apply.then(|| url.trim().to_owned());
                    }
                    changed = true;
                    close = true;
                }
                close |= ui.button("Hủy").clicked();
            });
        }
        if close {
            self.link = None;
        }
        if changed {
            *source = buffer.markdown();
        }
        self.source.clone_from(source);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_summaries() {
        assert_eq!(clean_link(" (( https://t.me/demo )) "), "https://t.me/demo");
        assert_eq!(summary("**[Tin](https://t.me/demo)**\n mới"), "Tin mới");
    }

    #[test]
    fn duplicate_labels_keep_distinct_destinations_after_paste_and_edit() {
        let mut buffer = Buffer::default();
        buffer.insert_text("**🎉 [THAM GIA NGAY](https://t.me/addlist/one)**\\\n\n**[👉🏻](https://t.me/logo) [THAM GIA NGAY](https://t.me/two)**", 0);
        assert_eq!(buffer.text, "🎉 THAM GIA NGAY\n\n👉🏻 THAM GIA NGAY");
        let start = buffer.styles.len() - "THAM GIA NGAY".chars().count();
        for style in &mut buffer.styles[start..] {
            style.url = Some("https://t.me/three".into());
        }
        let post = core::PostData {
            content: buffer.markdown(),
            formatting: true,
            ..Default::default()
        };
        let rendered = core::render("{{content}}", &post).unwrap();
        assert_eq!(rendered.text, buffer.text);
        assert_eq!(rendered.links.len(), 3);
        assert_eq!(rendered.links[0].1, "https://t.me/addlist/one");
        assert_eq!(rendered.links[2].1, "https://t.me/three");
        assert!(
            rendered
                .html
                .contains("<b><a href=\"https://t.me/logo\">👉🏻</a>")
        );
        for style in &mut buffer.styles[start..] {
            style.url = None;
        }
        assert_eq!(
            core::message_html(&buffer.markdown())
                .matches("<a ")
                .count(),
            2
        );
    }
}
