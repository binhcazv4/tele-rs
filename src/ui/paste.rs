use crate::core;
use eframe::egui;

// Telegram's plain text export puts the URL after the label. Prefer the
// clipboard's explicit boundaries when HTML is available.
pub(super) fn normalize(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace("\\\n", "\n");
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

fn line(input: &str) -> String {
    let mut output = String::new();
    let mut rest = input;
    while let Some(start) = rest.find(" (http") {
        let Some((url, tail)) = rest[start + 2..].split_once(')') else {
            break;
        };
        let before = &rest[..start];
        if core::https_url(url).is_none() || before.trim().is_empty() || before.ends_with(']') {
            break;
        }
        let label = before.trim_end();
        let boundary = label
            .rsplit_once(['👉', '➡', '→', '|', '·', '\t'])
            .map_or(0, |(head, _)| head.len());
        let suffix = &label[boundary..];
        let mut offset = boundary;
        if let Some((leading, words)) = suffix.split_once(' ')
            && leading.chars().any(|c| c as u32 >= 0x1f000)
            && !words.trim().is_empty()
        {
            offset += leading.len() + 1;
        }
        let label = label[offset..].trim_start_matches([' ', '*', '~', '_']);
        if label.is_empty() || label.contains(['[', ']']) {
            break;
        }
        let prefix = &before[..before.trim_end().len() - label.len()];
        output.push_str(prefix);
        output.push_str(&format!("[{label}]({url})"));
        rest = tail;
    }
    output.push_str(rest);
    output
}

fn decode(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

fn html_message(html: &str, plain: &str) -> Option<String> {
    let mut input = html
        .split_once("<!--StartFragment-->")
        .map_or(html, |(_, s)| s);
    input = input
        .split_once("<!--EndFragment-->")
        .map_or(input, |(s, _)| s);
    let mut output = String::new();
    let mut href = None;
    let mut spans = Vec::new();
    while let Some((text, after)) = input.split_once('<') {
        output.push_str(&decode(text));
        let (raw, tail) = after.split_once('>')?;
        input = tail;
        let tag = raw.trim().to_ascii_lowercase();
        match tag
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim_end_matches('/')
        {
            "a" => {
                let attr = &raw[tag.find("href=")? + 5..];
                let quote = attr.chars().next()?;
                if !matches!(quote, '\'' | '"') {
                    return None;
                }
                let url = decode(attr[1..].split_once(quote)?.0);
                core::https_url(&url)?;
                href = Some(url);
                output.push('[');
            }
            "/a" => output.push_str(&format!("]({})", href.take()?)),
            "b" | "/b" | "strong" | "/strong" => output.push_str("**"),
            "i" | "/i" | "em" | "/em" => output.push('*'),
            "u" | "/u" => output.push_str("__"),
            "s" | "/s" | "del" | "/del" => output.push_str("~~"),
            "br" | "/p" | "/div" => output.push('\n'),
            "span" => {
                let style = tag.replace(' ', "");
                let bold = style.contains("font-weight:bold")
                    || style.contains("font-weight:700")
                    || style.contains("font-weight:600");
                spans.push(bold);
                if bold && href.is_none() {
                    output.push_str("**");
                }
            }
            "/span" if spans.pop() == Some(true) && href.is_none() => output.push_str("**"),
            _ => {}
        }
    }
    output.push_str(&decode(input));
    let output = output.trim_end_matches('\n');
    let rendered = core::render(
        "{{content}}",
        &core::PostData {
            content: output.into(),
            formatting: true,
            ..Default::default()
        },
    )
    .ok()?;
    let compact = |s: &str| s.split_whitespace().collect::<String>();
    (compact(&rendered.text) == compact(plain)
        && (!rendered.links.is_empty() || output.contains("**")))
    .then(|| output.into())
}

pub(super) fn enrich(ui: &egui::Ui, id: egui::Id) {
    if !ui.memory(|m| m.has_focus(id))
        || !ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))))
    {
        return;
    }
    let Ok(html) = arboard::Clipboard::new().and_then(|mut c| c.get().html()) else {
        return;
    };
    if html.len() > 1024 * 1024 {
        return;
    }
    ui.input_mut(|i| {
        for event in &mut i.events {
            if let egui::Event::Paste(text) = event
                && let Some(markdown) = html_message(&html, text)
            {
                *text = markdown;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_telegram_and_html() {
        let raw = "**🎉 THAM GIA NGAY (https://t.me/a)**\n💻 VIỆC LÀM HOT 👉🏻 (https://t.me/b) THAM GIA NGAY (https://t.me/c)";
        let text = normalize(raw);
        assert_eq!(
            text,
            "**🎉 [THAM GIA NGAY](https://t.me/a)**\n💻 VIỆC LÀM HOT [👉🏻](https://t.me/b) [THAM GIA NGAY](https://t.me/c)"
        );
        assert_eq!(normalize(&text), text);
        assert_eq!(
            html_message(
                "<b><a href=\"https://t.me/a\">Vào</a> <a href=\"https://t.me/b\">Vào</a></b>",
                "Vào Vào"
            )
            .unwrap(),
            "**[Vào](https://t.me/a) [Vào](https://t.me/b)**"
        );
    }
}
