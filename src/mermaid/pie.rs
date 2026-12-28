//! Pie charts.

use super::{Of, Text, place};
use std::ops::Range;

pub struct Pie {
    pub title: Option<Text>,
    /// Whether the values are shown next to the shares.
    pub values: bool,
    pub slices: Vec<(Text, f32)>,
}

pub fn parse(code: &str, lines: &[Range<usize>]) -> Option<Pie> {
    let mut pie = Pie { title: None, values: false, slices: Vec::new() };
    for line in lines {
        let mut text = line.of(code).trim();
        if let Some(rest) = text.strip_prefix("showData") {
            pie.values = true;
            text = rest.trim_start();
        }
        if let Some(title) = text.strip_prefix("title") {
            pie.title = Text::new(code, place(code, title)).some();
        } else if !text.is_empty() {
            let (label, value) = text.rsplit_once(':')?;
            let value: f32 = value.trim().parse().ok().filter(|v: &f32| v.is_finite() && *v >= 0.0)?;
            pie.slices.push((Text::new(code, place(code, label)), value));
        }
    }
    let total: f32 = pie.slices.iter().map(|(_, value)| value).sum();
    (total > 0.0 && pie.slices.len() <= 40).then_some(pie)
}

#[cfg(test)]
mod tests {
    use super::super::{Chart, parse};

    #[test]
    fn slices() {
        let Some(Chart::Pie(pie)) = parse("pie showData title Pets\n\"Dogs\" : 38.6\n\"Cats: all\" : 2") else {
            panic!("should parse")
        };
        assert_eq!((pie.title.unwrap().text.as_str(), pie.values), ("Pets", true));
        assert_eq!(pie.slices[1].0.text, "Cats: all");
        assert_eq!(pie.slices[0].1, 38.6);
        assert!(parse("pie\n\"a\" : x").is_none());
    }
}
