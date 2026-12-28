//! Entity relationship diagrams.

use super::{Edge, End, Graph, Head, Line, Node, Of, Styles, Text, direction, place, split_word};
use std::collections::HashMap;
use std::ops::Range;

const LEFT: &[(&str, bool, bool)] =
    &[("|o", true, false), ("||", false, false), ("}o", true, true), ("}|", false, true)];
const RIGHT: &[(&str, bool, bool)] =
    &[("o|", true, false), ("||", false, false), ("o{", true, true), ("|{", false, true)];

pub fn parse(code: &str, lines: &[Range<usize>]) -> Option<Graph> {
    let mut graph = Graph::default();
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut styles = Styles::default();
    let mut entity = |graph: &mut Graph, text: &str| -> Option<usize> {
        let text = text.trim();
        let text = text.split(":::").next()?;
        let (name, label) = match text.split_once('[') {
            Some((name, label)) => (name.trim(), Some(label.trim_end().strip_suffix(']')?)),
            None => (text, None),
        };
        let quoted = name.len() > 2 && name.starts_with('"') && name.ends_with('"');
        if name.is_empty() || !quoted && name.contains(|c: char| c.is_whitespace() || "|{}\"".contains(c)) {
            return None;
        }
        let i = *names.entry(name.trim_matches('"').to_string()).or_insert_with(|| {
            let label = Text::new(code, place(code, name));
            graph.nodes.push(Node { label, sections: vec![Vec::new()], ..Node::default() });
            graph.nodes.len() - 1
        });
        if let Some(label) = label {
            graph.nodes[i].label = Text::new(code, place(code, label));
        }
        Some(i)
    };
    let mut body: Option<usize> = None;
    for line in lines {
        let text = line.of(code);
        if let Some(i) = body {
            if text == "}" {
                body = None;
                continue;
            }
            graph.nodes[i].sections[0].push(attribute(code, text));
            continue;
        }
        if let ("direction", rest) = split_word(text) {
            graph.dir = direction(rest)?;
            continue;
        }
        if styles.statement(text) {
            continue;
        }
        if let Some((name, first)) = text.split_once('{').filter(|_| relation(text).is_none()) {
            let i = entity(&mut graph, name)?;
            let whole = first.trim_end().strip_suffix('}');
            let first = whole.unwrap_or(first).trim();
            if !first.is_empty() {
                graph.nodes[i].sections[0].push(attribute(code, first));
            }
            body = if whole.is_none() { Some(i) } else { None };
            continue;
        }
        let Some((left, heads, line, right)) = relation(text) else {
            entity(&mut graph, text)?;
            continue;
        };
        // (The label is not optional in the original, but it may be `""`.)
        let (right, label) = match right.split_once(':') {
            Some((right, label)) => (right, Text::new(code, place(code, label)).some()),
            None => (right, None),
        };
        let (from, to) = (entity(&mut graph, left)?, entity(&mut graph, right)?);
        graph.edges.push(Edge { label, heads, line, ..Edge::new(End::Node(from), End::Node(to)) });
    }
    if body.is_some() {
        return None;
    }
    for (name, i) in names {
        graph.nodes[i].accent = styles.accent(&name);
    }
    Some(graph)
}

/// `A ||--o{ B`: what is left and right of the relation, and the relation.
fn relation(text: &str) -> Option<(&str, [Head; 2], Line, &str)> {
    let head = |(_, optional, many): &(&str, bool, bool)| Head::Count { optional: *optional, many: *many };
    [("--", Line::Solid), ("..", Line::Dotted)].into_iter().find_map(|(stroke, line)| {
        text.match_indices(stroke).find_map(|(at, _)| {
            let (before, after) = (&text[..at], &text[at + 2..]);
            let left = LEFT.iter().find(|(s, ..)| before.ends_with(s))?;
            let right = RIGHT.iter().find(|(s, ..)| after.starts_with(s))?;
            Some((&before[..before.len() - 2], [head(left), head(right)], line, &after[2..]))
        })
    })
}

/// `string name PK, FK "comment"` as cells: name, type, keys, comment.
fn attribute(code: &str, text: &str) -> Vec<Text> {
    let (text, comment) = match text.find('"') {
        Some(at) => (text[..at].trim_end(), Text::new(code, place(code, &text[at..]))),
        None => (text, Text::default()),
    };
    let (kind, rest) = split_word(text);
    let (name, keys) = split_word(rest);
    let plain = |part: &str| Text::plain(code, place(code, part));
    vec![plain(name), plain(kind), plain(keys.trim()), comment]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities() {
        let code = "erDiagram\nCUSTOMER ||--o{ ORDER : places\nORDER }|..|{ \"LINE ITEM\" : \"has many\"\nORDER { int id PK \"the id\"\nstring name\n}\np[Person] {\n}";
        let g = parse(code, &super::super::lines(code)[1..]).unwrap();
        let names: Vec<_> = g.nodes.iter().map(|n| n.label.text.as_str()).collect();
        assert_eq!(names, ["CUSTOMER", "ORDER", "LINE ITEM", "Person"]);
        let count = |optional, many| Head::Count { optional, many };
        assert_eq!(g.edges[0].heads, [count(false, false), count(true, true)]);
        assert_eq!((g.edges[1].heads, g.edges[1].line), ([count(false, true); 2], Line::Dotted));
        assert_eq!(g.edges[1].label.as_ref().unwrap().text, "has many");
        let row: Vec<_> = g.nodes[1].sections[0][0].iter().map(|t| t.text.as_str()).collect();
        assert_eq!(row, ["id", "int", "PK", "the id"]);
    }
}
