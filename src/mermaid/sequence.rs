//! Sequence diagrams.

use super::{Head, Line, Of, Text, place, split_word};
use std::collections::HashMap;
use std::ops::Range;

#[derive(Debug)]
pub struct Actor {
    pub label: Text,
    /// A person (`actor`) rather than a part of a system.
    pub person: bool,
}

#[derive(Debug)]
pub enum Step {
    Message { from: usize, to: usize, label: Text, line: Line, heads: [Head; 2] },
    /// A note over the actors from the first to the last of the two, or
    /// beside one.
    Note { over: (usize, usize), side: Side, label: Text },
    Activate(usize),
    Deactivate(usize),
    /// `loop`, `alt`...: the word, and the condition.
    Open { kind: Text, label: Text },
    /// `else`, `and`, `option`.
    Next { label: Text },
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Over,
    Left,
    Right,
}

#[derive(Default)]
pub struct Sequence {
    pub title: Option<Text>,
    pub actors: Vec<Actor>,
    pub steps: Vec<Step>,
    pub numbered: bool,
}

impl Sequence {
    pub fn fits(&self) -> bool {
        !self.actors.is_empty() && self.actors.len() <= 60 && self.steps.len() <= 1000
    }
}

/// The arrows, longer ones first.
const ARROWS: &[(&str, Line, [Head; 2])] = &[
    ("<<-->>", Line::Dotted, [Head::Arrow, Head::Arrow]),
    ("<<->>", Line::Solid, [Head::Arrow, Head::Arrow]),
    ("-->>", Line::Dotted, [Head::None, Head::Arrow]),
    ("->>", Line::Solid, [Head::None, Head::Arrow]),
    ("-->", Line::Dotted, [Head::None, Head::None]),
    ("->", Line::Solid, [Head::None, Head::None]),
    ("--x", Line::Dotted, [Head::None, Head::Cross]),
    ("-x", Line::Solid, [Head::None, Head::Cross]),
    ("--)", Line::Dotted, [Head::None, Head::Open]),
    ("-)", Line::Solid, [Head::None, Head::Open]),
];

pub fn parse(code: &str, lines: &[Range<usize>]) -> Option<Sequence> {
    let mut seq = Sequence::default();
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut actor = |seq: &mut Sequence, name: &str| -> Option<usize> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        Some(*names.entry(name.to_string()).or_insert_with(|| {
            seq.actors.push(Actor { label: Text::new(code, place(code, name)), person: false });
            seq.actors.len() - 1
        }))
    };
    // What each `end` closes: a frame that shows, or only a grouping.
    let mut open: Vec<bool> = Vec::new();
    for line in lines {
        let text = line.of(code).trim_end_matches(';').trim_end();
        let (word, rest) = split_word(text);
        let label = |rest: &str| Text::new(code, place(code, rest));
        match word {
            "participant" | "actor" | "create" => {
                let (word, rest) = if word == "create" { split_word(rest) } else { (word, rest) };
                let (name, shown) = rest.split_once(" as ").unwrap_or((rest, rest));
                // `A@{ "type": "database" }`: only the name matters here.
                let (name, shown) = match name.split_once("@{") {
                    Some((name, _)) if shown == rest => (name, name),
                    Some((name, _)) => (name, shown),
                    None => (name, shown),
                };
                let i = actor(&mut seq, name)?;
                seq.actors[i].label = label(shown);
                seq.actors[i].person = word == "actor";
            }
            "autonumber" => seq.numbered = rest != "off",
            "title" | "title:" => seq.title = label(rest).some(),
            "activate" => {
                let i = actor(&mut seq, rest)?;
                seq.steps.push(Step::Activate(i));
            }
            "deactivate" => {
                let i = actor(&mut seq, rest)?;
                seq.steps.push(Step::Deactivate(i));
            }
            "destroy" | "link" | "links" | "properties" | "details" => {}
            "loop" | "alt" | "opt" | "par" | "critical" | "break" => {
                open.push(true);
                let kind = Text::plain(code, place(code, word));
                seq.steps.push(Step::Open { kind, label: label(rest) });
            }
            "rect" | "box" => open.push(false),
            "else" | "and" | "option" => {
                open.last().filter(|shows| **shows)?;
                seq.steps.push(Step::Next { label: label(rest) });
            }
            "end" => {
                if open.pop()? {
                    seq.steps.push(Step::Close);
                }
            }
            "note" | "Note" => {
                let (at, shown) = rest.split_once(':')?;
                let (side, who) = if let Some(who) = at.strip_prefix("over ") {
                    (Side::Over, who)
                } else if let Some(who) = at.strip_prefix("left of ") {
                    (Side::Left, who)
                } else {
                    (Side::Right, at.strip_prefix("right of ")?)
                };
                let (first, last) = who.split_once(',').unwrap_or((who, who));
                let (first, last) = (actor(&mut seq, first)?, actor(&mut seq, last)?);
                seq.steps.push(Step::Note { over: (first.min(last), first.max(last)), side, label: label(shown) });
            }
            _ => {
                let (ends, shown) = text.split_once(':').unwrap_or((text, ""));
                // The leftmost arrow; of those that start there, the longest.
                let (at, (arrow, line, heads)) = ARROWS
                    .iter()
                    .filter_map(|arrow| Some((ends.find(arrow.0)?, arrow)))
                    .min_by_key(|(at, arrow)| (*at, std::cmp::Reverse(arrow.0.len())))?;
                let to = ends[at + arrow.len()..].trim_start();
                let (mark, to) = match to.as_bytes().first()? {
                    b'+' => (Some(true), &to[1..]),
                    b'-' => (Some(false), &to[1..]),
                    _ => (None, to),
                };
                let (from, to) = (actor(&mut seq, &ends[..at])?, actor(&mut seq, to)?);
                seq.steps.push(Step::Message { from, to, label: label(shown), line: *line, heads: *heads });
                match mark {
                    Some(true) => seq.steps.push(Step::Activate(to)),
                    Some(false) => seq.steps.push(Step::Deactivate(from)),
                    None => {}
                }
            }
        }
    }
    open.is_empty().then_some(seq)
}

#[cfg(test)]
mod tests {
    use super::super::{Chart, parse};
    use super::*;

    #[test]
    fn steps() {
        let code = "sequenceDiagram\nautonumber\nactor U as User\nparticipant S\nU->>+S: hi: there\nS-->>-U: ok\n\
                    alt good\nS-xDB-1: write\nelse bad\nNote over U,S: hm<br>m\nend\nrect rgb(1,2,3)\nS-)S: self\nend";
        let Some(Chart::Sequence(seq)) = parse(code) else { panic!("should parse") };
        let actors: Vec<_> = seq.actors.iter().map(|a| (a.label.text.as_str(), a.person)).collect();
        assert_eq!(actors, [("User", true), ("S", false), ("DB-1", false)]);
        assert!(seq.numbered);
        assert_eq!(seq.steps.len(), 10);
        assert!(matches!(&seq.steps[0], Step::Message { from: 0, to: 1, label, line: Line::Solid, .. } if label.text == "hi: there"));
        assert!(matches!(seq.steps[1], Step::Activate(1)));
        assert!(matches!(seq.steps[3], Step::Deactivate(1)));
        assert!(matches!(&seq.steps[7], Step::Note { over: (0, 1), side: Side::Over, label } if label.text == "hm\nm"));
        assert!(parse("sequenceDiagram\nA->>B: x\nend").is_none());
        assert!(parse("sequenceDiagram\nA says hi").is_none());
    }
}
