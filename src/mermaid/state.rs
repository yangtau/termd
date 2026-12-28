//! State diagrams: `stateDiagram-v2`.

use super::{Edge, End, Form, Graph, Group, Head, Line, Node, Of, Styles, Text, direction, place, split_word};
use std::collections::HashMap;
use std::ops::Range;

struct Parser<'a> {
    code: &'a str,
    graph: Graph,
    names: HashMap<String, End>,
    open: Vec<usize>,
    styles: Styles,
}

pub fn parse(code: &str, lines: &[Range<usize>]) -> Option<Graph> {
    let mut p = Parser {
        code,
        graph: Graph::default(),
        names: HashMap::new(),
        open: Vec::new(),
        styles: Styles::default(),
    };
    // Composite states are known before they are opened.
    for line in lines {
        if let Some((name, label)) = composite(code, line.of(code)) {
            let i = p.graph.groups.len();
            p.graph.groups.push(Group { label, ..Group::default() });
            p.names.entry(name).or_insert(End::Group(i));
        }
    }
    let mut groups = 0;
    let mut lines = lines.iter();
    while let Some(line) = lines.next() {
        let text = line.of(code).trim_end_matches(';');
        if composite(code, text).is_some() {
            p.graph.groups[groups].parent = p.open.last().copied();
            p.open.push(groups);
            groups += 1;
        } else if text == "}" {
            p.open.pop()?;
        } else if let ("note", rest) = split_word(text) {
            let (place_of, target) = rest.split_once(" of ")?;
            if !matches!(place_of.trim(), "left" | "right") {
                return None;
            }
            let (target, label) = match target.split_once(':') {
                Some((target, label)) => (target, Text::new(code, place(code, label))),
                // Lines up to `end note`.
                None => {
                    let mut whole: Option<Range<usize>> = None;
                    loop {
                        let next = lines.next()?;
                        if next.of(code) == "end note" {
                            break;
                        }
                        whole = Some(whole.map_or(next.start, |w| w.start)..next.end);
                    }
                    (target, Text::new(code, whole?))
                }
            };
            let to = p.state(place(code, target.trim()))?;
            let group = match to {
                End::Node(i) => p.graph.nodes[i].group,
                End::Group(i) => p.graph.groups[i].parent,
            };
            let note = p.graph.nodes.len();
            p.graph.nodes.push(Node { form: Form::Note, label, group, ..Node::default() });
            let edge = Edge { line: Line::Dotted, heads: [Head::None; 2], ..Edge::new(to, End::Node(note)) };
            p.graph.edges.push(edge);
        } else {
            p.statement(text)?;
        }
    }
    if !p.open.is_empty() {
        return None;
    }
    let Parser { mut graph, names, styles, .. } = p;
    for (name, end) in names {
        let accent = styles.accent(&name);
        match end {
            End::Node(i) => graph.nodes[i].accent = accent.filter(|_| graph.nodes[i].form == Form::Round),
            End::Group(i) => graph.groups[i].accent = accent,
        }
    }
    Some(graph)
}

/// The name and title of a composite state that `line` opens.
fn composite(code: &str, line: &str) -> Option<(String, Text)> {
    let (word, rest) = split_word(line);
    let head = rest.strip_suffix('{').filter(|_| word == "state")?.trim();
    Some(match head.rsplit_once(" as ") {
        Some((title, name)) => (name.trim().to_string(), Text::new(code, place(code, title))),
        None => (head.to_string(), Text::new(code, place(code, head))),
    })
}

impl Parser<'_> {
    fn statement(&mut self, text: &str) -> Option<()> {
        let code = self.code;
        let (word, rest) = split_word(text);
        if self.styles.statement(text) || text == "hide empty description" || word == "scale" {
            return Some(());
        }
        if word == "direction" {
            let dir = direction(rest)?;
            match self.open.last() {
                Some(&i) => self.graph.groups[i].dir = Some(dir),
                None => self.graph.dir = dir,
            }
            return Some(());
        }
        if let Some((from, to)) = text.split_once("-->") {
            let (to, label) = match to.split_once(':').filter(|(to, _)| !to.trim_end().is_empty()) {
                Some((to, label)) if !label.starts_with("::") => (to, Text::new(code, place(code, label)).some()),
                _ => (to, None),
            };
            let from = self.end(from, Form::Start)?;
            let to = self.end(to, Form::End)?;
            self.graph.edges.push(Edge { label, ..Edge::new(from, to) });
            return Some(());
        }
        if word == "state" {
            // `state "Some text" as s`, `state c <<choice>>`, `state s`
            if let Some((label, name)) = rest.rsplit_once(" as ") {
                let label = Text::new(code, place(code, label));
                let end = self.state(place(code, name.trim()))?;
                self.describe(end, label);
                return Some(());
            }
            let (name, kind) = split_word(rest);
            let form = match kind.trim_matches(['<', '>', '[', ']']) {
                "" => Form::Round,
                "choice" => Form::Diamond,
                "fork" | "join" => Form::Bar,
                _ => return None,
            };
            if let End::Node(i) = self.state(place(code, name))?
                && form != Form::Round
            {
                (self.graph.nodes[i].form, self.graph.nodes[i].label) = (form, Text::default());
            }
            return Some(());
        }
        // `s : description`, or a state on its own.
        match text.split_once(':').filter(|(_, rest)| !rest.starts_with("::")) {
            Some((name, label)) => {
                let end = self.state(place(code, name.trim()))?;
                self.describe(end, Text::new(code, place(code, label)));
            }
            None => {
                self.end(text, Form::Start)?;
            }
        }
        Some(())
    }

    fn describe(&mut self, end: End, label: Text) {
        match end {
            End::Node(i) => self.graph.nodes[i].label = label,
            End::Group(i) => self.graph.groups[i].label = label,
        }
    }

    /// An end of a transition; `[*]` is the start or the end of what it is in.
    fn end(&mut self, text: &str, form: Form) -> Option<End> {
        let text = text.trim();
        if text == "[*]" {
            let group = self.open.last().copied();
            let same = |n: &Node| n.form == form && n.group == group;
            let i = self.graph.nodes.iter().position(same).unwrap_or_else(|| {
                self.graph.nodes.push(Node { form, group, ..Node::default() });
                self.graph.nodes.len() - 1
            });
            return Some(End::Node(i));
        }
        let (name, class) = text.split_once(":::").unwrap_or((text, ""));
        if !class.is_empty() {
            self.styles.of.push((name.to_string(), class.to_string()));
        }
        self.state(place(self.code, name))
    }

    fn state(&mut self, at: Range<usize>) -> Option<End> {
        let name = at.of(self.code);
        // (`--` between concurrent parts of a state is not supported.)
        if name.is_empty() || name.contains(char::is_whitespace) || name.starts_with('-') || name.starts_with('[') {
            return None;
        }
        let group = self.open.last().copied();
        if let Some(&end) = self.names.get(name) {
            if let End::Node(i) = end {
                let node = &mut self.graph.nodes[i];
                node.group = node.group.or(group);
            }
            return Some(end);
        }
        let label = Text::plain(self.code, at.clone());
        let end = End::Node(self.graph.nodes.len());
        self.graph.nodes.push(Node { form: Form::Round, label, group, ..Node::default() });
        self.names.insert(name.to_string(), end);
        Some(end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        let code = "stateDiagram-v2\ndirection LR\n[*] --> Still\nStill --> Moving : go : now\nstate \"In motion\" as Moving\n\
                    state Still {\n[*] --> a\na --> [*]\n}\nMoving --> c\nstate c <<choice>>\nc --> [*]\n\
                    note right of Moving\nline one\nline two\nend note";
        let g = parse(code, &super::super::lines(code)[1..]).unwrap();
        let forms: Vec<_> = g.nodes.iter().map(|n| (n.form, n.label.text.as_str(), n.group)).collect();
        assert_eq!(forms, [
            (Form::Start, "", None),
            (Form::Round, "In motion", None),
            (Form::Start, "", Some(0)),
            (Form::Round, "a", Some(0)),
            (Form::End, "", Some(0)),
            (Form::Diamond, "", None),
            (Form::End, "", None),
            (Form::Note, "line one\nline two", None),
        ]);
        assert_eq!(g.edges[0].to, End::Group(0));
        assert_eq!(g.edges[1].label.as_ref().unwrap().text, "go : now");
        assert_eq!(g.edges.len(), 7);
    }

    #[test]
    fn gives_up_on_concurrency() {
        let code = "stateDiagram-v2\nstate A {\na --> b\n--\nc --> d\n}";
        assert!(parse(code, &super::super::lines(code)[1..]).is_none());
    }
}
