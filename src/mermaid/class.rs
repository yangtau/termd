//! Class diagrams.

use super::{Edge, End, Form, Graph, Group, Head, Line, Node, Of, Styles, Text, direction, place, split_word};
use std::collections::HashMap;
use std::ops::Range;

struct Parser<'a> {
    code: &'a str,
    graph: Graph,
    names: HashMap<String, usize>,
    group: Option<usize>,
    styles: Styles,
}

pub fn parse(code: &str, lines: &[Range<usize>]) -> Option<Graph> {
    let mut p =
        Parser { code, graph: Graph::default(), names: HashMap::new(), group: None, styles: Styles::default() };
    // The class whose body is open.
    let mut body: Option<usize> = None;
    for line in lines {
        let text = line.of(code);
        if let Some(class) = body {
            match text.strip_suffix('}') {
                Some(rest) if !rest.contains('{') => {
                    p.member(class, rest);
                    body = None;
                }
                _ => p.member(class, text),
            }
            continue;
        }
        let (word, rest) = split_word(text);
        match word {
            "}" => {
                p.group.take()?;
            }
            "direction" => p.graph.dir = direction(rest)?,
            "namespace" => {
                let name = rest.strip_suffix('{')?.trim();
                p.group = Some(p.graph.groups.len());
                let label = Text::plain(code, place(code, name));
                p.graph.groups.push(Group { label, ..Group::default() });
            }
            "note" => {
                let (to, label) = match rest.strip_prefix("for ") {
                    Some(rest) => {
                        let at = rest.find('"')?;
                        (Some(p.class(rest[..at].trim())?), &rest[at..])
                    }
                    None => (None, rest),
                };
                let note = p.graph.nodes.len();
                let label = Text::new(code, place(code, label));
                p.graph.nodes.push(Node { form: Form::Note, label, group: p.group, ..Node::default() });
                if let Some(to) = to {
                    let edge = Edge::new(End::Node(note), End::Node(to));
                    p.graph.edges.push(Edge { line: Line::Dotted, heads: [Head::None; 2], ..edge });
                }
            }
            // (`class A,B name` gives classes a style; `class A` declares one.)
            "class" => {
                let (head, inside) = match rest.split_once('{') {
                    Some((head, inside)) => (head.trim(), Some(inside)),
                    None => (rest, None),
                };
                let class = p.class(head)?;
                match inside.map(|i| i.trim_end().strip_suffix('}').ok_or(i)) {
                    Some(Ok(members)) => members.split(';').for_each(|m| p.member(class, m)),
                    Some(Err(first)) => {
                        p.member(class, first);
                        body = Some(class);
                    }
                    None => {}
                }
            }
            _ if text.starts_with("<<") => {
                let end = text.find(">>")? + 2;
                let class = p.class(text[end..].trim())?;
                p.member(class, &text[..end]);
            }
            _ if p.styles.statement(text) => {}
            _ => p.relation(text)?,
        }
    }
    if body.is_some() || p.group.is_some() {
        return None;
    }
    let Parser { mut graph, names, styles, .. } = p;
    for (name, i) in names {
        graph.nodes[i].accent = styles.accent(&name);
    }
    // A plain class still shows as one, by its compartments.
    Some(graph)
}

/// `List~int~` stands for `List<int>`; of the same length, so that it maps
/// to the source as it is.
fn generics(mut text: Text) -> Text {
    let mut open = false;
    let count = text.text.matches('~').count();
    // (A single one is the visibility of a member.)
    let skip = if text.text.starts_with('~') && count % 2 == 1 { 1 } else { 0 };
    let mut seen = 0;
    text.text = text
        .text
        .chars()
        .map(|c| match c {
            '~' if seen < skip => {
                seen += 1;
                c
            }
            '~' => {
                open = !open;
                if open { '<' } else { '>' }
            }
            c => c,
        })
        .collect();
    text
}

/// The heads of a relation, at its left and at its right end.
const LEFT: &[(&str, Head)] =
    &[("<|", Head::Triangle), ("*", Head::FilledDiamond), ("o", Head::Diamond), ("<", Head::Open), ("()", Head::Circle)];
const RIGHT: &[(&str, Head)] =
    &[("|>", Head::Triangle), ("*", Head::FilledDiamond), ("o", Head::Diamond), (">", Head::Open), ("()", Head::Circle)];

impl Parser<'_> {
    /// The class called `text`, which may give it a label (`A["Text"]`) or
    /// a style (`A:::name`).
    fn class(&mut self, text: &str) -> Option<usize> {
        let (text, style) = text.split_once(":::").unwrap_or((text, ""));
        let (name, label) = match text.split_once('[') {
            Some((name, label)) => (name.trim(), Some(label.trim_end().strip_suffix(']')?)),
            None => (text.trim(), None),
        };
        let name = name.trim_matches('`');
        // `List~int~` and `List` are the same class.
        let id = name.split('~').next()?.to_string();
        if id.is_empty() || id.contains(|c: char| c.is_whitespace() || "\"<>{}()|".contains(c)) {
            return None;
        }
        if !style.is_empty() {
            self.styles.of.push((id.clone(), style.trim().to_string()));
        }
        let class = *self.names.entry(id).or_insert_with(|| {
            let label = generics(Text::plain(self.code, place(self.code, name)));
            let sections = vec![Vec::new(), Vec::new()];
            self.graph.nodes.push(Node { label, sections, group: self.group, ..Node::default() });
            self.graph.nodes.len() - 1
        });
        if let Some(label) = label {
            self.graph.nodes[class].label = Text::new(self.code, place(self.code, label));
        } else if name.contains('~') {
            self.graph.nodes[class].label = generics(Text::plain(self.code, place(self.code, name)));
        }
        Some(class)
    }

    fn member(&mut self, class: usize, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let node = &mut self.graph.nodes[class];
        if text.starts_with("<<") {
            node.kind = Some(Text::plain(self.code, place(self.code, text)));
            return;
        }
        // `$` and `*` at the end mark static and abstract members.
        let text = text.trim_end_matches(['$', '*']);
        let method = text.contains('(');
        node.sections[method as usize].push(vec![generics(Text::plain(self.code, place(self.code, text)))]);
    }

    /// `A "1" <|-- "*" B : label`, `A : member`, or a class on its own.
    fn relation(&mut self, text: &str) -> Option<()> {
        let line = [("--", Line::Solid), ("..", Line::Dotted)];
        let found = line.iter().filter_map(|(s, line)| Some((text.find(s)?, *line))).min_by_key(|(at, _)| *at);
        // (A colon before the line belongs to a member: `A : a--b`.)
        let colon = text.replace(":::", "   ").find(':');
        let Some((at, line)) = found.filter(|(at, _)| colon.is_none_or(|colon| colon > *at)) else {
            let (name, member) = match colon {
                Some(colon) => (&text[..colon], Some(&text[colon + 1..])),
                None => (text, None),
            };
            let class = self.class(name.trim())?;
            member.into_iter().for_each(|m| self.member(class, m));
            return Some(());
        };
        let (left, right) = (text[..at].trim_end(), &text[at + 2..]);
        let (mut heads, mut ends) = ([Head::None; 2], [None, None]);
        let mut left = left;
        if let Some((s, head)) = LEFT.iter().find(|(s, _)| {
            // `Foo--Bar`: the o is the end of a name.
            let name = left.strip_suffix(s).filter(|_| *s == "o").and_then(|l| l.chars().next_back());
            left.ends_with(s) && name.is_none_or(|c| c.is_whitespace() || c == '"')
        }) {
            (left, heads[0]) = (left[..left.len() - s.len()].trim_end(), *head);
        }
        let mut right = right;
        if let Some((s, head)) = RIGHT.iter().find(|(s, _)| {
            let next = right.strip_prefix(s).filter(|_| *s == "o").and_then(|r| r.chars().next());
            right.starts_with(s) && next.is_none_or(|c| c.is_whitespace() || c == '"')
        }) {
            (right, heads[1]) = (&right[s.len()..], *head);
        }
        let mut right = right.trim_start();
        if let Some(open) = left.strip_suffix('"').and_then(|l| l.rfind('"')) {
            ends[0] = Text::new(self.code, place(self.code, &left[open..])).some();
            left = left[..open].trim_end();
        }
        if let Some(close) = right.strip_prefix('"').and_then(|r| r.find('"')) {
            ends[1] = Text::new(self.code, place(self.code, &right[..close + 2])).some();
            right = right[close + 2..].trim_start();
        }
        let colon = right.replace(":::", "   ").find(':');
        let (name, label) = match colon {
            Some(colon) => (&right[..colon], Text::new(self.code, place(self.code, &right[colon + 1..])).some()),
            None => (right, None),
        };
        let from = End::Node(self.class(left.trim())?);
        let to = End::Node(self.class(name.trim())?);
        self.graph.edges.push(Edge { label, line, heads, ends, ..Edge::new(from, to) });
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        let code = "classDiagram\nAnimal <|-- Duck : is a\nFoo \"1\" o-- \"0..*\" Bar\nFoo ..> List~int~\nAnimal : +int age\n\
                    Animal: +isMammal() bool\nclass Duck{\n<<bird>>\n+String color$\n~quack(List~int~ x)\n}\n\
                    <<interface>> Bar\nnote for Duck \"can fly\"\nclass Empty";
        let g = parse(code, &super::super::lines(code)[1..]).unwrap();
        let names: Vec<_> = g.nodes.iter().map(|n| n.label.text.as_str()).collect();
        assert_eq!(names, ["Animal", "Duck", "Foo", "Bar", "List<int>", "can fly", "Empty"]);
        let texts = |n: usize, s: usize| g.nodes[n].sections[s].iter().map(|r| r[0].text.clone()).collect::<Vec<_>>();
        assert_eq!((texts(0, 0), texts(0, 1)), (vec!["+int age".into()], vec!["+isMammal() bool".into()]));
        assert_eq!((texts(1, 0), texts(1, 1)), (vec!["+String color".into()], vec!["~quack(List<int> x)".into()]));
        assert_eq!(g.nodes[3].kind.as_ref().unwrap().text, "<<interface>>");
        let e = &g.edges;
        assert_eq!((e[0].heads, e[0].label.as_ref().unwrap().text.as_str()), ([Head::Triangle, Head::None], "is a"));
        assert_eq!(e[1].heads, [Head::Diamond, Head::None]);
        assert_eq!(e[1].ends.each_ref().map(|t| t.as_ref().unwrap().text.clone()), ["1", "0..*"]);
        assert_eq!((e[2].line, e[2].heads), (Line::Dotted, [Head::None, Head::Open]));
    }
}
