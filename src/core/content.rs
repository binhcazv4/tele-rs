use crate::Result;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "String", into = "String")]
pub enum MessagePool {
    A,
    B,
    C,
    D,
    Extra(usize),
}
impl MessagePool {
    pub const ALL: [Self; 4] = [Self::A, Self::B, Self::C, Self::D];
    pub fn at(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Extra(i))
    }
    pub fn index(self) -> usize {
        match self {
            Self::A => 0,
            Self::B => 1,
            Self::C => 2,
            Self::D => 3,
            Self::Extra(i) => i,
        }
    }
    pub fn label(self) -> String {
        format!("Hệ {}", String::from(self))
    }
    pub fn button(self) -> String {
        format!("Thêm vào {}", String::from(self))
    }
}
impl From<MessagePool> for String {
    fn from(pool: MessagePool) -> String {
        let mut i = pool.index();
        let mut out = String::new();
        loop {
            out.insert(0, (65 + (i % 26) as u8) as char);
            if i < 26 {
                break;
            }
            i = i / 26 - 1;
        }
        out
    }
}
impl TryFrom<String> for MessagePool {
    type Error = &'static str;
    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        let mut n = 0usize;
        for c in value.bytes() {
            if !c.is_ascii_uppercase() {
                return Err("Sai hệ");
            }
            n = n
                .checked_mul(26)
                .and_then(|v| v.checked_add((c - 64) as usize))
                .ok_or("Sai hệ")?;
        }
        Ok(Self::at(n.checked_sub(1).ok_or("Thiếu hệ")?))
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PostData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool: Option<MessagePool>,
    pub title: String,
    pub content: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub formatting: bool,
    pub preset: String,
    pub variables: BTreeMap<String, Variable>,
    pub media: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Variable {
    Text(String),
    Link { label: String, url: String },
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Rendered {
    pub text: String,
    pub html: String,
    pub links: Vec<(String, String)>,
    pub media: Vec<String>,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) fn https_url(url: &str) -> Option<url::Url> {
    let parsed = url::Url::parse(url).ok()?;
    (matches!(parsed.scheme(), "http" | "https")
        && parsed.host().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none())
    .then_some(parsed)
}

pub(crate) fn walk_message(
    mut input: &str,
    stack: &mut Vec<&'static str>,
    emit: &mut impl FnMut(&str, &[&'static str], Option<&str>),
) {
    const MARKERS: [&str; 4] = ["**", "__", "~~", "*"];
    while !input.is_empty() {
        if let Some(rest) = input.strip_prefix('[')
            && let Some((label, tail)) = rest.split_once("](")
            && !label.is_empty()
            && !label.contains(['\n', '[', ']'])
            && let Some((url, rest)) = tail.split_once(')')
            && https_url(url).is_some()
        {
            emit(label, stack, Some(url));
            input = rest;
        } else if stack.len() < 4
            && let Some((marker, value, rest)) = MARKERS.iter().find_map(|&marker| {
                let (value, rest) = input.strip_prefix(marker)?.split_once(marker)?;
                (!value.is_empty()).then_some((marker, value, rest))
            })
        {
            stack.push(marker);
            walk_message(value, stack, emit);
            stack.pop();
            input = rest;
        } else {
            let n = input.chars().next().unwrap().len_utf8();
            let end = input[n..]
                .find(['[', '*', '_', '~'])
                .map_or(input.len(), |i| i + n);
            emit(&input[..end], stack, None);
            input = &input[end..];
        }
    }
}

fn format_content(input: &str, out: &mut Rendered) {
    let tag = |marker: &&str| match *marker {
        "**" => "b",
        "__" => "u",
        "~~" => "s",
        _ => "i",
    };
    let mut active = Vec::new();
    walk_message(input, &mut Vec::new(), &mut |text, markers, url| {
        let shared = active
            .iter()
            .zip(markers)
            .take_while(|(a, b)| a == b)
            .count();
        for marker in active[shared..].iter().rev() {
            out.html.push_str(&format!("</{}>", tag(marker)));
        }
        for marker in &markers[shared..] {
            out.html.push_str(&format!("<{}>", tag(marker)));
        }
        active.clear();
        active.extend_from_slice(markers);
        out.text.push_str(text);
        if let Some(url) = url {
            out.html
                .push_str(&format!("<a href=\"{}\">{}</a>", escape(url), escape(text)));
            out.links.push((text.into(), url.into()));
        } else {
            out.html.push_str(&escape(text));
        }
    });
    for marker in active.iter().rev() {
        out.html.push_str(&format!("</{}>", tag(marker)));
    }
}

pub(crate) fn message_html(input: &str) -> String {
    let mut out = Rendered {
        text: String::new(),
        html: String::new(),
        links: vec![],
        media: vec![],
    };
    format_content(input, &mut out);
    out.html
}

pub fn render(template: &str, post: &PostData) -> Result<Rendered> {
    let mut out = Rendered {
        text: String::new(),
        html: String::new(),
        links: vec![],
        media: post.media.clone(),
    };
    let mut rest = template;
    while let Some((prefix, tail)) = rest.split_once("{{") {
        out.text.push_str(prefix);
        out.html.push_str(&escape(prefix));
        let (key, remaining) = tail.split_once("}}").ok_or("Thiếu dấu đóng biến")?;
        match post.variables.get(key.trim()) {
            Some(Variable::Link { label, url }) => {
                let parsed = https_url(url)
                    .filter(|_| !label.trim().is_empty())
                    .ok_or("URL hoặc nhãn biến không hợp lệ")?;
                out.text.push_str(label);
                out.html.push_str(&format!(
                    "<a href=\"{}\">{}</a>",
                    escape(parsed.as_str()),
                    escape(label)
                ));
                out.links.push((label.clone(), parsed.into()));
            }
            variable => {
                if variable.is_none() && key.trim() == "content" && post.formatting {
                    format_content(&post.content, &mut out);
                    rest = remaining;
                    continue;
                }
                let value = match variable {
                    Some(Variable::Text(x)) => x.as_str(),
                    None if key.trim() == "title" => &post.title,
                    None if key.trim() == "content" => &post.content,
                    None => return Err(format!("Thiếu biến {}", key.trim()).into()),
                    _ => unreachable!(),
                };
                out.text.push_str(value);
                out.html.push_str(&escape(value));
            }
        }
        rest = remaining;
    }
    out.text.push_str(rest);
    out.html.push_str(&escape(rest));
    let count = out.text.encode_utf16().count();
    let max = if out.media.is_empty() { 4096 } else { 1024 };
    if count > max || (out.text.trim().is_empty() && out.media.is_empty()) || out.media.len() > 10 {
        return Err("Nội dung hoặc album ngoài giới hạn".into());
    }
    for file in &out.media {
        let p = Path::new(file);
        let ext = p
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !p.is_absolute()
            || !p.is_file()
            || !matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "mp4" | "mov" | "webp"
            )
        {
            return Err("Media cần đường dẫn tuyệt đối đến tệp ảnh/video hợp lệ".into());
        }
    }
    Ok(out)
}

pub fn import(path: &Path, default_preset: &str) -> Result<Vec<PostData>> {
    let mut items: Vec<PostData> = match path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "json" => serde_json::from_slice(&std::fs::read(path)?)?,
        "txt" => std::fs::read_to_string(path)?
            .lines()
            .filter(|x| !x.trim().is_empty())
            .map(|x| PostData {
                title: x.chars().take(70).collect(),
                content: x.into(),
                preset: "plain".into(),
                ..PostData::default()
            })
            .collect(),
        "csv" => {
            #[derive(Deserialize)]
            struct Row {
                title: String,
                content: String,
                #[serde(default)]
                preset: String,
            }
            csv::Reader::from_path(path)?
                .deserialize::<Row>()
                .map(|row| {
                    row.map(|r| PostData {
                        title: r.title,
                        content: r.content,
                        preset: r.preset,
                        ..PostData::default()
                    })
                })
                .collect::<std::result::Result<_, _>>()?
        }
        _ => return Err("Chỉ hỗ trợ TXT, JSON, CSV".into()),
    };
    for item in &mut items {
        if item.preset.is_empty() {
            item.preset = default_preset.into();
        }
    }
    Ok(items)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetFile {
    pub id: String,
    pub title: String,
    pub body: String,
}

impl PresetFile {
    pub fn validate(&self) -> Result<()> {
        if self.id.is_empty()
            || self.id.len() > 80
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
            || self.title.trim().is_empty()
            || self.body.trim().is_empty()
            || self.body.len() > 16_000
        {
            return Err("Preset cần mã chữ/số hợp lệ, tiêu đề và nội dung".into());
        }
        Ok(())
    }
}
