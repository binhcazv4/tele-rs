use crate::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    #[default]
    Auto,
    #[serde(rename = "2-3")]
    #[value(name = "2-3")]
    TwoThree,
    #[serde(rename = "3-2")]
    #[value(name = "3-2")]
    ThreeTwo,
    Grid,
    Horizontal,
    Vertical,
    MainSecondary,
    Cascade,
    Custom,
}

impl Layout {
    pub fn rows(self, count: usize) -> Vec<usize> {
        let columns = (count as f64).sqrt().ceil() as usize;
        let count = count.max(1);
        let columns = match self {
            Self::Horizontal => count,
            Self::Vertical | Self::Cascade => 1,
            Self::TwoThree | Self::ThreeTwo => 3,
            _ => columns.max(1),
        };
        if count == 5 {
            match self {
                Self::Auto | Self::TwoThree => return vec![2, 3],
                Self::ThreeTwo => return vec![3, 2],
                _ => {}
            }
        }
        (0..count)
            .step_by(columns)
            .map(|index| (count - index).min(columns))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Slot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Slot {
    pub fn valid(self) -> bool {
        self.x >= 0.
            && self.y >= 0.
            && self.w > 0.
            && self.h > 0.
            && self.x + self.w <= 1.00001
            && self.y + self.h <= 1.00001
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomLayout {
    pub name: String,
    pub slots: Vec<Slot>,
}

pub fn slots(layout: Layout, n: usize, custom: &[Slot]) -> Result<Vec<Slot>> {
    if n == 0 {
        return Ok(Vec::new());
    }
    if layout == Layout::Custom {
        return if custom.len() == n && custom.iter().all(|slot| slot.valid()) {
            Ok(custom.to_vec())
        } else {
            Err("Bố cục tự chọn cần đúng số cửa sổ và tọa độ hợp lệ".into())
        };
    }
    if layout == Layout::Cascade {
        let offset = 0.28 / n.saturating_sub(1).max(1) as f32;
        return Ok((0..n)
            .map(|i| Slot {
                x: i as f32 * offset,
                y: i as f32 * offset,
                w: 0.72,
                h: 0.72,
            })
            .collect());
    }
    if layout == Layout::MainSecondary && n > 1 {
        let mut result = vec![Slot {
            x: 0.,
            y: 0.,
            w: 0.62,
            h: 1.,
        }];
        let h = 1. / (n - 1) as f32;
        result.extend((0..n - 1).map(|i| Slot {
            x: 0.62,
            y: i as f32 * h,
            w: 0.38,
            h,
        }));
        return Ok(result);
    }
    let rows = layout.rows(n);
    let width = 1. / rows.iter().copied().max().unwrap_or(1) as f32;
    let height = 1. / rows.len() as f32;
    Ok(rows
        .iter()
        .enumerate()
        .flat_map(|(y, &row)| {
            let left = (1. - row as f32 * width) / 2.;
            (0..row).map(move |x| Slot {
                x: left + x as f32 * width,
                y: y as f32 * height,
                w: width,
                h: height,
            })
        })
        .collect())
}
