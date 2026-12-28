//! Flowcharts: `graph TD`, `flowchart LR`.

use super::{Dir, Edge, End, Form, Graph, Group, Head, Line, Node, Of, Styles, Text, direction, split_word, trim};
use std::collections::HashMap;
use std::ops::Range;

/// What an id stands for, with where it was first written.
#[derive(Default)]
struct Names {
    of: HashMap<String, End>,
}

struct Parser<'a> {
    code: &'a str,
    at: usize,
    graph: Graph,
    names: Names,
    /// Open subgraphs, innermost last.
    open: Vec<usize>,
    styles: Styles,
}

pub fn parse(code: &str, lines: &[Range<usize>]) -> Option<Graph> {
    let head = lines[0].of(code);
    // `graph TD; A-->B` may go on after the direction.
    let (_, rest) = split_word(head);
    let word = rest.split([' ', ';']).next().unwrap_or("");
    let dir = match word {
        ">" => Some(Dir::Right),
        "<" => Some(Dir::Left),
        "^" => Some(Dir::Up),
        "v" => Some(Dir::Down),
        word => direction(word),
    };
    let mut p = Parser {
        code,
        at: 0,
        graph: Graph { dir: dir.unwrap_or_default(), ..Graph::default() },
        names: Names::default(),
        open: Vec::new(),
        styles: Styles::default(),
    };
    let content = lines[0].end - rest.len() + if dir.is_some() { word.len() } else { 0 };
    let mut starts = vec![content..lines[0].end];
    starts.extend(lines[1..].iter().cloned());
    // Groups are known by name before they are opened: `A --> one` may
    // come before `subgraph one`.
    for line in &starts {
        if let ("subgraph", rest) = split_word(line.of(code)) {
            let (name, label) = subgraph(code, line.end - rest.len()..line.end);
            let i = p.graph.groups.len();
            p.graph.groups.push(Group { label, ..Group::default() });
            p.names.of.entry(name).or_insert(End::Group(i));
        }
    }
    let mut groups = 0;
    for line in starts {
        // A quoted label can go on over several lines.
        if line.start < p.at {
            continue;
        }
        p.at = line.start;
        p.line(line.end, &mut groups)?;
    }
    if !p.open.is_empty() {
        return None;
    }
    let Parser { mut graph, names, styles, .. } = p;
    for (name, end) in names.of {
        let accent = styles.accent(&name);
        match end {
            End::Node(i) => graph.nodes[i].accent = accent,
            End::Group(i) => graph.groups[i].accent = accent,
        }
    }
    Some(graph)
}

/// The name and title of `subgraph id [title]`, `subgraph some title`.
fn subgraph(code: &str, range: Range<usize>) -> (String, Text) {
    let text = range.of(code).trim_end_matches(';');
    let range = trim(code, range.start..range.start + text.len());
    let text = range.of(code);
    match text.find('[').filter(|_| text.ends_with(']') && !text.starts_with('"')) {
        Some(open) => {
            let name = text[..open].trim().to_string();
            (name, Text::new(code, range.start + open + 1..range.end - 1))
        }
        None => (text.trim_matches('"').to_string(), Text::new(code, range)),
    }
}

/// Opening and closing brackets of the shapes of nodes, longer ones first.
const BRACKETS: &[(&str, &[(&str, Form)])] = &[
    ("(((", &[(")))", Form::DoubleCircle)]),
    ("((", &[("))", Form::Circle)]),
    ("([", &[("])", Form::Stadium)]),
    ("[[", &[("]]", Form::Subroutine)]),
    ("[(", &[(")]", Form::Cylinder)]),
    ("{{", &[("}}", Form::Hexagon)]),
    (
        "[/",
        &[("/]", Form::Slanted([true, false, true, false])), ("\\]", Form::Slanted([true, true, false, false]))],
    ),
    (
        "[\\",
        &[("\\]", Form::Slanted([false, true, false, true])), ("/]", Form::Slanted([false, false, true, true]))],
    ),
    ("(", &[(")", Form::Round)]),
    ("[", &[("]", Form::Rect)]),
    ("{", &[("}", Form::Diamond)]),
    (">", &[("]", Form::Flag)]),
];

/// Shapes by the names of `A@{ shape: name }`.
fn named_form(name: &str) -> Form {
    match name {
        "rounded" | "event" => Form::Round,
        "stadium" | "terminal" | "pill" => Form::Stadium,
        "subproc" | "subprocess" | "subroutine" | "fr-rect" | "framed-rectangle" => Form::Subroutine,
        "cyl" | "cylinder" | "database" | "db" | "h-cyl" | "das" | "lin-cyl" | "disk" => Form::Cylinder,
        "circle" | "circ" => Form::Circle,
        "dbl-circ" | "double-circle" => Form::DoubleCircle,
        "sm-circ" | "small-circle" | "start" => Form::Start,
        "framed-circle" | "fr-circ" | "stop" => Form::End,
        "diam" | "diamond" | "decision" | "question" => Form::Diamond,
        "hex" | "hexagon" | "prepare" => Form::Hexagon,
        "lean-r" | "lean-right" | "in-out" => Form::Slanted([true, false, true, false]),
        "lean-l" | "lean-left" | "out-in" => Form::Slanted([false, true, false, true]),
        "trap-b" | "trapezoid" | "trapezoid-bottom" | "priority" => Form::Slanted([true, true, false, false]),
        "trap-t" | "inv-trapezoid" | "trapezoid-top" | "manual" => Form::Slanted([false, false, true, true]),
        "odd" => Form::Flag,
        "fork" | "join" => Form::Bar,
        _ => Form::Rect,
    }
}

struct Link {
    line: Line,
    heads: [Head; 2],
    label: Option<Text>,
    len: usize,
}

impl Parser<'_> {
    fn rest(&self, end: usize) -> &str {
        &self.code[self.at..end]
    }

    fn space(&mut self, end: usize) {
        let rest = self.rest(end);
        self.at += rest.len() - rest.trim_start().len();
    }

    fn line(&mut self, end: usize, groups: &mut usize) -> Option<()> {
        let mut end = end;
        loop {
            self.space(end);
            while self.at < end && self.rest(end).starts_with(';') {
                self.at += 1;
                self.space(end);
            }
            if self.at >= end || self.rest(end).starts_with("%%") {
                return Some(());
            }
            let rest = &self.code[self.at..end];
            let (word, after) = split_word(rest);
            match word.trim_end_matches(';') {
                "subgraph" => {
                    let i = *groups;
                    *groups += 1;
                    self.graph.groups[i].parent = self.open.last().copied();
                    self.open.push(i);
                    return Some(());
                }
                "end" => {
                    self.open.pop()?;
                    self.at += 3;
                    continue;
                }
                "direction" => {
                    let dir = direction(after.trim_end_matches(';').trim())?;
                    match self.open.last() {
                        Some(&i) => self.graph.groups[i].dir = Some(dir),
                        None => self.graph.dir = dir,
                    }
                    return Some(());
                }
                _ => {}
            }
            // `style`, `classDef`...: up to the end of the statement.
            let statement = rest.split(';').next().unwrap_or(rest);
            if self.styles.statement(statement) {
                self.at += statement.len();
                continue;
            }
            end = self.chain(end)?;
        }
    }

    /// `A & B --> C -->|label| D`. Returns where the line ends, which is
    /// further down if a quoted label went on there.
    fn chain(&mut self, mut end: usize) -> Option<usize> {
        let mut from = self.nodes(&mut end)?;
        loop {
            self.space(end);
            if self.at >= end || self.rest(end).starts_with([';']) || self.rest(end).starts_with("%%") {
                return Some(end);
            }
            let link = self.link(end)?;
            self.space(end);
            let to = self.nodes(&mut end)?;
            for &from in &from {
                for &to in &to {
                    let Link { line, heads, label, len } = &link;
                    let edge = Edge::new(from, to);
                    self.graph.edges.push(Edge { line: *line, heads: *heads, label: label.clone(), len: *len, ..edge });
                }
            }
            from = to;
        }
    }

    fn nodes(&mut self, end: &mut usize) -> Option<Vec<End>> {
        let mut nodes = vec![self.node(end)?];
        loop {
            self.space(*end);
            if !self.rest(*end).starts_with('&') {
                return Some(nodes);
            }
            self.at += 1;
            self.space(*end);
            nodes.push(self.node(end)?);
        }
    }

    fn node(&mut self, end: &mut usize) -> Option<End> {
        let start = self.at;
        let rest = self.rest(*end);
        let mut len = rest.len();
        for (i, c) in rest.char_indices() {
            let link = || ["--", "==", "-.", "~~~", "<-", "<="].iter().any(|l| rest[i..].starts_with(l));
            if c.is_whitespace() || "[](){}<>|&;@\"".contains(c) || rest[i..].starts_with(":::") || link() {
                len = i;
                break;
            }
        }
        if len == 0 {
            return None;
        }
        let name = rest[..len].to_string();
        self.at += len;
        let known = self.names.of.get(&name).copied();
        let index = match known {
            Some(End::Node(i)) => i,
            Some(group) => {
                self.class(*end, &name);
                return Some(group);
            }
            None => {
                let label = Text::plain(self.code, start..start + len);
                let i = self.graph.nodes.len();
                self.graph.nodes.push(Node { label, ..Node::default() });
                self.names.of.insert(name.clone(), End::Node(i));
                i
            }
        };
        // A node belongs to the first subgraph that mentions it.
        let node = &mut self.graph.nodes[index];
        node.group = node.group.or(self.open.last().copied());
        if self.rest(*end).starts_with("@{") {
            self.attributes(index, end)?;
        }
        let rest = self.rest(*end);
        if let Some((open, closers)) = BRACKETS.iter().find(|(open, _)| rest.starts_with(open)) {
            let from = self.at + open.len();
            // A quoted text ends with its quote, wherever that is.
            let inside = self.code[from..].trim_start();
            let quote = self.code.len() - inside.len();
            let after = match inside.starts_with('"') {
                true => {
                    let close = quote + 1 + self.code[quote + 1..].find('"')? + 1;
                    let line = self.code[close..].find('\n').map_or(self.code.len(), |i| close + i);
                    *end = (*end).max(line);
                    close
                }
                false => from,
            };
            let text = &self.code[after..*end];
            let found = closers.iter().filter_map(|(close, form)| Some((text.find(close)?, close.len(), *form)));
            let (at, len, form) = found.min_by_key(|(at, ..)| *at)?;
            let label = Text::new(self.code, from..after + at);
            let node = &mut self.graph.nodes[index];
            (node.form, node.label) = (form, label);
            self.at = after + at + len;
        }
        self.class(*end, &name);
        Some(End::Node(index))
    }

    /// `:::class` after a node.
    fn class(&mut self, end: usize, name: &str) {
        if let Some(class) = self.rest(end).strip_prefix(":::") {
            let len = class.find(|c: char| !c.is_alphanumeric() && c != '_' && c != '-').unwrap_or(class.len());
            // `A:::hot-->B`: the hyphens are those of the link.
            let len = class[..len].find("--").unwrap_or(len);
            let class = class[..len].to_string();
            self.at += 3 + len;
            self.styles.of.push((name.to_string(), class));
        }
    }

    /// `@{ shape: diamond, label: "text" }`.
    fn attributes(&mut self, node: usize, end: &mut usize) -> Option<()> {
        let from = self.at + 2;
        let close = from + self.code[from..].find('}')?;
        let mut at = from;
        for part in self.code[from..close].split([',', '\n']) {
            let range = at..at + part.len();
            at += part.len() + 1;
            let Some((key, value)) = part.split_once(':') else { continue };
            let node = &mut self.graph.nodes[node];
            match key.trim() {
                "shape" => node.form = named_form(value.trim().trim_matches('"')),
                "label" => node.label = Text::new(self.code, range.end - value.len()..range.end),
                _ => {}
            }
        }
        self.at = close + 1;
        *end = (*end).max(self.code[self.at..].find('\n').map_or(self.code.len(), |i| self.at + i));
        Some(())
    }

    fn link(&mut self, end: usize) -> Option<Link> {
        // `e1@-->` names the edge.
        let rest = self.rest(end);
        if let Some(at) = rest.find('@').filter(|&at| rest[..at].chars().all(|c| c.is_alphanumeric() || c == '_')) {
            self.at += at + 1;
        }
        let head = |c: u8| match c {
            b'<' | b'>' => Some(Head::Arrow),
            b'x' => Some(Head::Cross),
            b'o' => Some(Head::Circle),
            _ => None,
        };
        let mut link = Link { line: Line::Solid, heads: [Head::None; 2], label: None, len: 1 };
        let first = *self.rest(end).as_bytes().first()?;
        if let Some(start) = head(first).filter(|_| first != b'>') {
            link.heads[0] = start;
            self.at += 1;
        }
        let rest = self.rest(end);
        if rest.starts_with("~~~") {
            self.at += rest.len() - rest.trim_start_matches('~').len();
            link.line = Line::Hidden;
            return Some(link);
        }
        // Either the whole link (`-->`), or how one with a text starts (`--`).
        let (line, len, whole) = stroke(rest)?;
        link.line = line;
        self.at += len;
        let mut tail = whole;
        if whole.is_none() {
            let from = self.at;
            let rest = self.rest(end);
            // The text ends where a whole link of the same kind follows.
            let quoted = rest.trim_start().starts_with('"');
            let skip = if quoted { rest.find('"').and_then(|a| Some(a + 2 + rest[a + 1..].find('"')?))? } else { 0 };
            let starts = rest[skip..].char_indices().map(|(i, _)| skip + i);
            let (at, len, found) = starts
                .filter(|&i| matches!(rest.as_bytes()[i], b'-' | b'=' | b'.'))
                .find_map(|i| match line {
                    // `-. text .->`
                    Line::Dotted => {
                        let dots = rest[i..].len() - rest[i..].trim_start_matches('.').len();
                        let after = rest[i + dots..].strip_prefix('-').filter(|_| dots > 0)?;
                        let head = after.bytes().next().filter(|c| b">xo".contains(c));
                        Some((i, dots + 1 + head.is_some() as usize, (dots, head)))
                    }
                    _ => stroke(&rest[i..]).filter(|s| s.0 == line).and_then(|(_, len, whole)| Some((i, len, whole?))),
                })?;
            link.label = Text::new(self.code, from..from + at).some();
            self.at = from + at + len;
            tail = Some(found);
        }
        let (len, end_head) = tail?;
        link.len = len;
        link.heads[1] = end_head.and_then(head).unwrap_or(Head::None);
        self.space(end);
        if let Some(text) = self.rest(end).strip_prefix('|') {
            let len = match text.trim_start().starts_with('"') {
                true => {
                    let open = text.find('"')? + 1;
                    let close = open + text[open..].find('"')?;
                    close + text[close..].find('|')?
                }
                false => text.find('|')?,
            };
            let from = self.at + 1;
            link.label = Text::new(self.code, from..from + len).some();
            self.at = from + len + 1;
        }
        Some(link)
    }
}

/// The stroke of a link at the start of `text`: its kind, its length, and
/// if it is a whole link (not the start of one with a text in it), how many
/// ranks it spans and the character of its head.
#[allow(clippy::type_complexity)]
fn stroke(text: &str) -> Option<(Line, usize, Option<(usize, Option<u8>)>)> {
    let count = |text: &str, c: char| text.len() - text.trim_start_matches(c).len();
    let head = |at: usize| text.as_bytes().get(at).copied().filter(|c| b">xo".contains(c));
    if text.starts_with("-.") {
        let dots = count(&text[1..], '.');
        return Some(match text[1 + dots..].starts_with('-') {
            true => {
                let head = head(2 + dots);
                (Line::Dotted, 2 + dots + head.is_some() as usize, Some((dots, head)))
            }
            false => (Line::Dotted, 1 + dots, None),
        });
    }
    let (line, c) = match text.as_bytes().first()? {
        b'-' => (Line::Solid, '-'),
        b'=' => (Line::Thick, '='),
        _ => return None,
    };
    let n = count(text, c);
    // `-- ok -->`: a head stands right at the line, a text does not start there.
    match (n, head(n)) {
        (0 | 1, _) => None,
        (n, Some(head)) => Some((line, n + 1, Some((n - 1, Some(head))))),
        (2, None) => Some((line, 2, None)),
        (n, None) => Some((line, n, Some((n - 2, None)))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(code: &str) -> Graph {
        parse(code, &super::super::lines(code)).unwrap_or_else(|| panic!("{code:?} should parse"))
    }

    /// Edges as "from>to" by label, with the edge's own label.
    fn edges(g: &Graph) -> Vec<String> {
        let name = |end: End| match end {
            End::Node(i) => g.nodes[i].label.text.clone(),
            End::Group(i) => format!("[{}]", g.groups[i].label.text),
        };
        let label = |e: &Edge| e.label.as_ref().map_or(String::new(), |l| format!(":{}", l.text));
        g.edges.iter().map(|e| format!("{}>{}{}", name(e.from), name(e.to), label(e))).collect()
    }

    #[test]
    fn chains_and_labels() {
        let g = graph("graph LR; A-->B & C -- yes --> D; D -->|\"no | way\"| my-node\nmy-node-.->A");
        assert_eq!(g.dir, Dir::Right);
        assert_eq!(edges(&g), ["A>B", "A>C", "B>D:yes", "C>D:yes", "D>my-node:no | way", "my-node>A"]);
    }

    #[test]
    fn kinds_of_links() {
        let g = graph(
            "flowchart TD\nA --- B\nA ==> B\nA == t ==> B\nA -.- B\nA -. t .-> B\nA --x B\nA o--o B\nA <--> B\n\
             A ----> B\nA ~~~ B\nA e1@--> B\nA x-- t --x B",
        );
        use Line::*;
        let got: Vec<_> = g.edges.iter().map(|e| (e.line, e.heads, e.len)).collect();
        let (n, a, x, o) = (Head::None, Head::Arrow, Head::Cross, Head::Circle);
        let want = [
            (Solid, [n, n], 1),
            (Thick, [n, a], 1),
            (Thick, [n, a], 1),
            (Dotted, [n, n], 1),
            (Dotted, [n, a], 1),
            (Solid, [n, x], 1),
            (Solid, [o, o], 1),
            (Solid, [a, a], 1),
            (Solid, [n, a], 3),
            (Hidden, [n, n], 1),
            (Solid, [n, a], 1),
            (Solid, [x, x], 1),
        ];
        assert_eq!(got, want);
        assert_eq!(edges(&g)[2], "A>B:t");
        assert_eq!(edges(&g)[4], "A>B:t");
    }

    #[test]
    fn shapes() {
        let g = graph(
            "graph TD\na[r]\nb(r)\nc([r])\nd[[r]]\ne[(r)]\nf((r))\ng{r}\nh{{r}}\ni[/r/]\nj[/r\\]\nk>r]\nl(((r)))\n\
             m@{ shape: cyl, label: \"r\" }\nn[\"a (b) [c]<br>d\"]\no[\"two\nlines\"] --> p",
        );
        assert!(g.nodes[..13].iter().all(|n| n.label.text == "r"));
        let forms: Vec<Form> = g.nodes[..13].iter().map(|n| n.form).collect();
        assert_eq!(forms[..8], [
            Form::Rect, Form::Round, Form::Stadium, Form::Subroutine, Form::Cylinder, Form::Circle, Form::Diamond,
            Form::Hexagon
        ]);
        assert_eq!(forms[8], Form::Slanted([true, false, true, false]));
        assert_eq!(forms[9], Form::Slanted([true, true, false, false]));
        assert_eq!(forms[10..], [Form::Flag, Form::DoubleCircle, Form::Cylinder]);
        assert_eq!(g.nodes[13].label.text, "a (b) [c]\nd");
        assert_eq!(edges(&g), ["two\nlines>p"]);
    }

    #[test]
    fn groups_and_styles() {
        let g = graph(
            "graph TB\nX --> one\nsubgraph one [First one]\n direction LR\n a --> b\n subgraph \"in ner\"\n c\n end\nend\n\
             b --> d:::hot\nclassDef hot fill:#f00\nstyle one fill:#0f0;\nclick a \"http://x\"",
        );
        assert_eq!(edges(&g), ["X>[First one]", "a>b", "b>d"]);
        let groups: Vec<_> = g.nodes.iter().map(|n| n.group).collect();
        assert_eq!(groups, [None, Some(0), Some(0), Some(1), None]);
        assert_eq!((g.groups[1].parent, g.groups[1].label.text.as_str()), (Some(0), "in ner"));
        assert_eq!(g.groups[0].dir, Some(Dir::Right));
        assert!(g.nodes[4].accent.is_some() && g.groups[0].accent.is_some() && g.nodes[0].accent.is_none());
    }
}
