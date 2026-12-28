//! Mermaid diagrams: from the text of a ```` ```mermaid ```` block to shapes
//! and labels that the page draws like everything else on it.
//!
//! There are three steps, all plain Rust without a browser, SVG or any
//! other intermediate image:
//!
//! - a parser per kind of diagram (`flow`, `state`, `class`, `er`,
//!   `sequence`, `pie`) turns the text into a `Chart`. Flowcharts, state,
//!   class and entity diagrams all are a `Graph`;
//! - a graph is arranged in ranks by `layered`; the other charts have a
//!   layout of their own;
//! - `draw` measures the labels with the page's fonts and yields a
//!   `Diagram`: vector shapes and shaped text.
//!
//! A parser gives up (`None`) on whatever it does not understand, and the
//! block is then shown as code: the source is better than a wrong picture.

mod class;
mod draw;
mod er;
mod flow;
mod layered;
mod pie;
mod sequence;
mod state;

pub use draw::{Diagram, Ink, draw};

use crate::theme::Rgb;
use std::ops::Range;

/// Diagrams beyond this are shown as code: nobody can read them on a page,
/// and laying them out would be felt.
const MAX_NODES: usize = 300;
const MAX_EDGES: usize = 400;

/// Some text of a diagram and where in the block it is written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub text: String,
    /// (length of a piece of `text`, where it comes from): what a
    /// `TextMap` is made of.
    pub pieces: Vec<(usize, Range<usize>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Dir {
    #[default]
    Down,
    Up,
    Right,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Form {
    #[default]
    Rect,
    Round,
    Stadium,
    Subroutine,
    Cylinder,
    Circle,
    DoubleCircle,
    Diamond,
    Hexagon,
    /// Slanted sides: how far the top and the bottom edge are moved in at
    /// the left and at the right, as signs: `[top left, top right, bottom
    /// right, bottom left]`.
    Slanted([bool; 4]),
    Flag,
    Note,
    /// Where a state diagram starts and ends.
    Start,
    End,
    /// The bar where concurrent states part and meet.
    Bar,
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub form: Form,
    pub label: Text,
    /// Small text above the label (`<<interface>>`).
    pub kind: Option<Text>,
    /// Compartments under the label, each of rows of cells.
    pub sections: Vec<Vec<Vec<Text>>>,
    pub group: Option<usize>,
    pub accent: Option<Rgb>,
}

#[derive(Clone, Debug, Default)]
pub struct Group {
    pub label: Text,
    pub parent: Option<usize>,
    /// Its own direction, if it says one.
    pub dir: Option<Dir>,
    pub accent: Option<Rgb>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Node(usize),
    Group(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Line {
    #[default]
    Solid,
    Dotted,
    Thick,
    Hidden,
}

/// What an edge has at an end.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Head {
    #[default]
    None,
    Arrow,
    /// Two strokes instead of a filled triangle.
    Open,
    Cross,
    Circle,
    Triangle,
    Diamond,
    FilledDiamond,
    /// Crow's feet: how many there can be (at least one or not, many or not).
    Count { optional: bool, many: bool },
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub from: End,
    pub to: End,
    pub label: Option<Text>,
    pub line: Line,
    /// At `from` and at `to`.
    pub heads: [Head; 2],
    /// Small text at the ends ("1", "0..*").
    pub ends: [Option<Text>; 2],
    /// How many ranks it spans at least.
    pub len: usize,
}

impl Edge {
    fn new(from: End, to: End) -> Edge {
        let heads = [Head::None, Head::Arrow];
        Edge { from, to, label: None, line: Line::Solid, heads, ends: [None, None], len: 1 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub dir: Dir,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
}

pub enum Chart {
    Graph(Graph),
    Sequence(sequence::Sequence),
    Pie(pie::Pie),
}

/// Understand the text of a block. `None` if it is a kind of diagram, or
/// uses something, that is not supported.
pub fn parse(code: &str) -> Option<Chart> {
    let mut lines = lines(code);
    let head = lines.first()?.clone();
    let (word, _) = split_word(head.of(code));
    let chart = match word.trim_end_matches(';') {
        "graph" | "flowchart" | "flowchart-elk" => Chart::Graph(flow::parse(code, &lines)?),
        "sequenceDiagram" => Chart::Sequence(sequence::parse(code, &lines[1..])?),
        "stateDiagram" | "stateDiagram-v2" => Chart::Graph(state::parse(code, &lines[1..])?),
        "classDiagram" | "classDiagram-v2" => Chart::Graph(class::parse(code, &lines[1..])?),
        "erDiagram" => Chart::Graph(er::parse(code, &lines[1..])?),
        "pie" => {
            // What follows the word on its line is already content.
            lines[0].start += word.len();
            Chart::Pie(pie::parse(code, &lines)?)
        }
        _ => return None,
    };
    let fits = match &chart {
        Chart::Graph(g) => !g.nodes.is_empty() && g.nodes.len() <= MAX_NODES && g.edges.len() <= MAX_EDGES,
        Chart::Sequence(s) => s.fits(),
        Chart::Pie(_) => true,
    };
    fits.then_some(chart)
}

impl Chart {
    /// Let a graph that runs across the page run down it, where there is no
    /// room for it. Returns false if it does not run across.
    pub fn turn(&mut self) -> bool {
        match self {
            Chart::Graph(g) if matches!(g.dir, Dir::Left | Dir::Right) => {
                g.dir = Dir::Down;
                true
            }
            _ => false,
        }
    }
}

/// A line of the block (or a part of one), without the space around it.
trait Of {
    fn of<'a>(&self, code: &'a str) -> &'a str;
}

impl Of for Range<usize> {
    fn of<'a>(&self, code: &'a str) -> &'a str {
        &code[self.clone()]
    }
}

/// `range` without the space around it.
fn trim(code: &str, range: Range<usize>) -> Range<usize> {
    let text = range.of(code);
    let start = range.start + (text.len() - text.trim_start().len());
    start..start + text.trim().len()
}

/// The lines that say something: not the empty ones, the comments and
/// directives (`%%`), the front matter and the texts for screen readers.
fn lines(code: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    let (mut matter, mut directive, mut described) = (false, false, false);
    for line in code.split('\n') {
        let range = trim(code, at..at + line.len());
        at += line.len() + 1;
        let text = range.of(code);
        if text == "---" && (matter || found.is_empty()) {
            matter = !matter;
        } else if matter || text.is_empty() {
        } else if directive || text.starts_with("%%{") {
            directive = !text.contains("}%%");
        } else if described || text.starts_with("accDescr") {
            described = !text.contains('}') && (described || text.contains('{'));
        } else if !text.starts_with("%%") && !text.starts_with("accTitle") {
            found.push(range);
        }
    }
    found
}

/// The first word of `text` and what follows it, without space in between.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    (&text[..end], text[end..].trim_start())
}

/// Where in `code` its slice `part` is.
fn place(code: &str, part: &str) -> Range<usize> {
    let start = (part.as_ptr() as usize).saturating_sub(code.as_ptr() as usize).min(code.len());
    start..(start + part.len()).min(code.len())
}

fn direction(word: &str) -> Option<Dir> {
    match word {
        "TB" | "TD" => Some(Dir::Down),
        "BT" => Some(Dir::Up),
        "LR" => Some(Dir::Right),
        "RL" => Some(Dir::Left),
        _ => None,
    }
}

/// HTML tags that only style a label; left out of it.
const TAGS: &[&str] =
    &["b", "i", "u", "s", "em", "strong", "small", "sub", "sup", "span", "div", "p", "code", "center", "font", "a"];

impl Text {
    /// The label written at `range`: without the quotes around it, with
    /// line breaks for `<br>`, and entities replaced.
    pub fn new(code: &str, range: Range<usize>) -> Text {
        let mut range = trim(code, range);
        let quoted = |range: &Range<usize>, q: char| {
            let text = range.of(code);
            text.len() >= 2 && text.starts_with(q) && text.ends_with(q)
        };
        let mut markdown = false;
        if quoted(&range, '"') {
            range = trim(code, range.start + 1..range.end - 1);
            if quoted(&range, '`') {
                range = trim(code, range.start + 1..range.end - 1);
                markdown = true;
            }
        }
        let mut out = Text::default();
        let raw = range.of(code);
        let (mut at, mut plain) = (0, 0);
        while at < raw.len() {
            let rest = &raw[at..];
            let found: Option<(usize, String)> = match rest.as_bytes()[0] {
                b'<' => tag(rest),
                b'\\' if rest.starts_with("\\n") => Some((2, "\n".into())),
                b'#' | b'&' => entity(rest),
                b'*' if markdown => Some((1, String::new())),
                b'f' => icon(rest).map(|len| (len, String::new())),
                b'\n' => Some((1 + rest[1..].len() - rest[1..].trim_start().len(), "\n".into())),
                _ => None,
            };
            match found {
                Some((len, with)) => {
                    out.push(&raw[plain..at], range.start + plain);
                    if !with.is_empty() {
                        out.pieces.push((with.len(), range.start + at..range.start + at + len));
                        out.text.push_str(&with);
                    }
                    at += len;
                    plain = at;
                }
                None => at += rest.chars().next().map_or(1, char::len_utf8),
            }
        }
        out.push(&raw[plain..], range.start + plain);
        out
    }

    fn push(&mut self, plain: &str, at: usize) {
        if !plain.is_empty() {
            self.text.push_str(plain);
            self.pieces.push((plain.len(), at..at + plain.len()));
        }
    }

    /// The text at `range` just as it is written.
    pub fn plain(code: &str, range: Range<usize>) -> Text {
        let mut text = Text::default();
        text.push(range.of(code), range.start);
        text
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    fn some(self) -> Option<Text> {
        (!self.is_empty()).then_some(self)
    }
}

/// An HTML tag at the start of `text`: its length and what it stands for.
fn tag(text: &str) -> Option<(usize, String)> {
    let end = text.find('>')?;
    let inside = text[1..end].trim_start_matches('/');
    let name = inside.split(|c: char| !c.is_ascii_alphanumeric()).next()?.to_ascii_lowercase();
    match name.as_str() {
        "br" => Some((end + 1, "\n".into())),
        name if TAGS.contains(&name) => Some((end + 1, String::new())),
        _ => None,
    }
}

/// `#35;`, `#quot;`, `&amp;` at the start of `text`.
fn entity(text: &str) -> Option<(usize, String)> {
    let end = text.find(';').filter(|&end| (2..=10).contains(&end))?;
    let name = text[1..end].trim_start_matches('#');
    let c = match name {
        "quot" => '"',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "apos" => '\'',
        "nbsp" => ' ',
        "semi" => ';',
        "colon" => ':',
        "num" => '#',
        _ => {
            let code = match name.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => name.parse().ok()?,
            };
            char::from_u32(code).filter(|c| !c.is_control())?
        }
    };
    Some((end + 1, c.to_string()))
}

/// The length of an icon (`fa:fa-car `), of which there are no glyphs.
fn icon(text: &str) -> Option<usize> {
    let rest = text.strip_prefix("fa").map(|r| r.trim_start_matches(['b', 'r', 's', 'l', 'k']))?;
    let name = rest.strip_prefix(":fa-")?;
    let end = name.find(|c: char| !c.is_ascii_alphanumeric() && c != '-').unwrap_or(name.len());
    let after = &name[end..];
    Some(text.len() - after.len() + (after.len() - after.trim_start_matches(' ').len()))
}

/// The color a list of styles (`fill:#f96,stroke:#333`) gives something: a
/// fill, or else a stroke, that is a color and not a shade of gray. Only
/// its hue ends up on the page (see `draw`), so that a diagram styled for
/// a white page is readable on any.
fn accent(styles: &str) -> Option<Rgb> {
    let value = |name: &str| {
        styles.split([',', ';']).find_map(|s| s.split_once(':').filter(|(n, _)| n.trim() == name).map(|(_, v)| v))
    };
    let colorful = |c: &Rgb| {
        let (hi, lo) = (c.0.max(c.1).max(c.2), c.0.min(c.1).min(c.2));
        hi - lo > 24
    };
    ["fill", "stroke"].iter().find_map(|name| css_color(value(name)?).filter(colorful))
}

fn css_color(value: &str) -> Option<Rgb> {
    let value = value.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
    if let Some(hex) = value.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16).ok()?;
        let nibble = |shift: u32| ((n >> shift & 0xf) * 17) as u8;
        return match hex.len() {
            3 => Some(Rgb(nibble(8), nibble(4), nibble(0))),
            6 => Some(Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)),
            _ => None,
        };
    }
    if let Some(args) = value.strip_prefix("rgb").and_then(|v| v.trim_start_matches('a').strip_prefix('(')) {
        let mut parts = args.trim_end_matches(')').split(',').map(|p| p.trim().parse::<f32>().ok());
        let mut next = || parts.next().flatten().map(|v| v.clamp(0.0, 255.0) as u8);
        return Some(Rgb(next()?, next()?, next()?));
    }
    Some(match value.as_str() {
        "red" | "crimson" => Rgb(0xe0, 0x31, 0x31),
        "pink" | "lightpink" | "hotpink" => Rgb(0xf0, 0x6e, 0xa9),
        "orange" | "darkorange" => Rgb(0xf0, 0x8c, 0x00),
        "yellow" | "gold" | "lightyellow" => Rgb(0xe8, 0xb9, 0x00),
        "green" | "lightgreen" | "lime" | "limegreen" => Rgb(0x2f, 0x9e, 0x44),
        "teal" | "cyan" | "lightcyan" | "aqua" => Rgb(0x0c, 0x9a, 0xa8),
        "blue" | "lightblue" | "skyblue" | "steelblue" | "dodgerblue" => Rgb(0x22, 0x7b, 0xe0),
        "purple" | "violet" | "magenta" | "lavender" => Rgb(0x8e, 0x4e, 0xc6),
        "brown" => Rgb(0xa0, 0x5a, 0x2c),
        _ => return None,
    })
}

/// The names given to things, and what `classDef`, `class` and `style` say
/// about them; the diagrams that are graphs share these statements.
#[derive(Default)]
struct Styles {
    classes: Vec<(String, Rgb)>,
    /// (name of a node or a group, its class)
    of: Vec<(String, String)>,
    own: Vec<(String, Rgb)>,
}

impl Styles {
    /// Take in a statement that is about looks. Returns whether it was one.
    fn statement(&mut self, line: &str) -> bool {
        let (word, rest) = split_word(line);
        let (names, what) = split_word(rest);
        let names = names.split(',').map(str::trim).filter(|name| !name.is_empty());
        match word {
            "classDef" => {
                if let Some(color) = accent(what) {
                    self.classes.extend(names.map(|name| (name.to_string(), color)));
                }
            }
            "class" | "cssClass" if !what.is_empty() => {
                let class = what.trim_end_matches(';').trim();
                self.of.extend(names.map(|name| (name.trim_matches('"').to_string(), class.to_string())));
            }
            "style" => {
                if let Some(color) = accent(what) {
                    self.own.extend(names.map(|name| (name.to_string(), color)));
                }
            }
            "linkStyle" | "click" | "callback" | "link" | "links" | "href" => {}
            _ => return false,
        }
        true
    }

    fn accent(&self, name: &str) -> Option<Rgb> {
        let own = self.own.iter().rev().find(|(n, _)| n == name).map(|(_, color)| *color);
        let class = |class: &str| self.classes.iter().rev().find(|(n, _)| n == class).map(|(_, color)| *color);
        own.or_else(|| self.of.iter().rev().filter(|(n, _)| n == name).find_map(|(_, c)| class(c)))
            .or_else(|| class("default"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        let text = |code: &str| Text::new(code, 0..code.len()).text;
        assert_eq!(text(" \"a<br/>b\" "), "a\nb");
        assert_eq!(text("x #quot;y#quot; &amp; #35;1"), "x \"y\" & #1");
        assert_eq!(text("<b>bold</b> List<int>"), "bold List<int>");
        assert_eq!(text("fa:fa-car Car"), "Car");
        assert_eq!(text("\"`**md** 中文`\""), "md 中文");
        let code = "a<br>中文";
        let t = Text::new(code, 0..code.len());
        assert_eq!(t.pieces, [(1, 0..1), (1, 1..5), (6, 5..11)]);
    }

    #[test]
    fn leaves_out_what_is_not_content() {
        let code = "---\ntitle: x\n---\n%%{init: {\n'a':1}}%%\ngraph TD\n%% note\nA\naccDescr {\nfoo\n}\nB";
        let kept: Vec<&str> = lines(code).iter().map(|l| l.of(code)).collect();
        assert_eq!(kept, ["graph TD", "A", "B"]);
    }

    #[test]
    fn unknown_kinds_are_left_alone() {
        for code in ["", "gantt\n title x", "hello", "graph TD\nA -->", "graph TD\nA[open --> B", "flowchart LR"] {
            assert!(parse(code).is_none(), "{code:?}");
        }
    }

    #[test]
    fn colors_of_styles() {
        assert_eq!(accent("fill:#f96,stroke:#333"), Some(Rgb(0xff, 0x99, 0x66)));
        assert_eq!(accent("fill:#fff,stroke:#00ff00"), Some(Rgb(0, 255, 0)));
        assert_eq!(accent("stroke-width:2px,color:#f00"), None);
    }
}
