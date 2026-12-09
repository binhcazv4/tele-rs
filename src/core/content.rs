use crate::Result;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PostData {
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

fn https_url(url: &str) -> Option<url::Url> {
    let parsed = url::Url::parse(url).ok()?;
    (matches!(parsed.scheme(), "http" | "https")
        && parsed.host().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none())
    .then_some(parsed)
}

fn format_content(mut input: &str, out: &mut Rendered) -> Result<()> {
    const MARKERS: [(&str, &str); 4] = [("**", "b"), ("__", "u"), ("~~", "s"), ("*", "i")];
    while !input.is_empty() {
        if let Some(rest) = input.strip_prefix('[')
            && let Some((label, tail)) = rest.split_once("](")
            && !label.contains(['\n', '[', ']'])
            && let Some((url, rest)) = tail.split_once(')')
        {
            let url = https_url(url).ok_or("Liên kết nội dung không hợp lệ")?;
            out.text.push_str(label);
            out.html.push_str(&format!(
                "<a href=\"{}\">{}</a>",
                escape(url.as_str()),
                escape(label)
            ));
            out.links.push((label.into(), url.into()));
            input = rest;
        } else if let Some((tag, value, rest)) = MARKERS.iter().find_map(|(marker, tag)| {
            let (value, rest) = input.strip_prefix(marker)?.split_once(marker)?;
            (!value.is_empty()).then_some((*tag, value, rest))
        }) {
            out.text.push_str(value);
            out.html
                .push_str(&format!("<{tag}>{}</{tag}>", escape(value)));
            input = rest;
        } else {
            let n = input.chars().next().unwrap().len_utf8();
            let (literal, rest) = input.split_at(n);
            out.text.push_str(literal);
            out.html.push_str(&escape(literal));
            input = rest;
        }
    }
    Ok(())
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
                    format_content(&post.content, &mut out)?;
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
