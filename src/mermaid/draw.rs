//! From a `Chart` to shapes and labels, in the style of the page: thin
//! lines and faint fills made of the text color, labels in the interface
//! typeface, no boxes behind text (lines stop short of it instead, so the
//! page stays transparent).

use super::layered::{self, Gaps};
use super::{Chart, Dir, End, Form, Graph, Head, Line, Text};
use crate::doc::{Engine, TextStyle, make_buffer, measure, plain_span, wrap};
use crate::fonts::Face;
use crate::theme::Rgb;
use cosmic_text::{Align, Buffer};
use tiny_skia::{Path, PathBuilder};

/// A color by what it is for; the page knows the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    /// Labels, and the quieter ones.
    Text,
    Dim,
    /// Fill and outline of nodes, with the hue the diagram gives them.
    Fill(Option<Rgb>),
    Outline(Option<Rgb>),
    /// Fill and outline of groups.
    Ground(Option<Rgb>),
    Frame(Option<Rgb>),
    Edge,
    /// Lines that only guide the eye.
    Guide,
    /// One of a series of colors.
    Series(usize),
}

#[derive(Clone)]
pub struct Shape {
    pub path: Path,
    pub fill: Option<Ink>,
    /// Color and thickness.
    pub stroke: Option<(Ink, f32)>,
    /// Length of its dashes, if it is dashed.
    pub dash: Option<f32>,
}

#[derive(Clone)]
pub struct Label {
    pub x: f32,
    pub y: f32,
    pub h: f32,
    pub buf: Buffer,
    pub ink: Ink,
    pub text: Text,
}

/// A diagram ready to be put on the page; coordinates are pixels from its
/// top left corner.
#[derive(Clone, Default)]
pub struct Diagram {
    pub w: f32,
    pub h: f32,
    pub shapes: Vec<Shape>,
    pub labels: Vec<Label>,
}

type Point = (f32, f32);

/// Draw `chart` with text of about `em` pixels.
pub fn draw(eng: &mut Engine, chart: &Chart, em: f32) -> Diagram {
    let line = (em / 14.0).round().max(1.0);
    let mut pen = Pen { eng, em, line, out: Diagram::default() };
    match chart {
        Chart::Graph(graph) => pen.graph(graph),
        Chart::Sequence(seq) => pen.sequence(seq),
        Chart::Pie(pie) => pen.pie(pie),
    }
    let Pen { mut out, .. } = pen;
    // In the order they are written, which is how the page is read,
    // selected and searched.
    out.labels.sort_by_key(|l| l.text.pieces.first().map_or(0, |(_, src)| src.start));
    (out.w, out.h) = (out.w.ceil(), out.h.ceil());
    out
}

struct Pen<'a> {
    eng: &'a mut Engine,
    em: f32,
    /// Thickness of lines.
    line: f32,
    out: Diagram,
}

/// Shaped text and its size.
struct Shaped {
    buf: Buffer,
    w: f32,
    h: f32,
    text: Text,
}

fn polygon(points: &[Point], close: bool) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    pb.move_to(first.0, first.1);
    rest.iter().for_each(|p| pb.line_to(p.0, p.1));
    if close {
        pb.close();
    }
    pb.finish()
}

/// Points along an ellipse around (`x`, `y`), from one angle to another, in
/// quarter turns clockwise from the right.
fn arc(points: &mut Vec<Point>, (x, y): Point, (rx, ry): (f32, f32), from: f32, to: f32) {
    let steps = ((rx.max(ry) * (to - from).abs()).sqrt() * 2.0).ceil().clamp(4.0, 48.0);
    for i in 0..=steps as usize {
        let a = (from + (to - from) * i as f32 / steps) * std::f32::consts::FRAC_PI_2;
        points.push((x + rx * a.cos(), y + ry * a.sin()));
    }
}

/// A rectangle around (0, 0) with corners of radii `rx`, `ry`.
fn rounded(w: f32, h: f32, rx: f32, ry: f32) -> Vec<Point> {
    let (a, b) = (w / 2.0, h / 2.0);
    let (rx, ry) = (rx.min(a), ry.min(b));
    let mut points = Vec::new();
    for (i, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        arc(&mut points, (sx * (a - rx), sy * (b - ry)), (rx, ry), i as f32, i as f32 + 1.0);
    }
    points
}

/// The outline of a node around (0, 0).
fn outline(form: Form, w: f32, h: f32, em: f32) -> Vec<Point> {
    let (a, b) = (w / 2.0, h / 2.0);
    match form {
        Form::Rect | Form::Subroutine => rounded(w, h, 0.3 * em, 0.3 * em),
        Form::Round => rounded(w, h, 0.7 * em, 0.7 * em),
        Form::Stadium => rounded(w, h, b, b),
        Form::Bar => rounded(w, h, a.min(b), a.min(b)),
        Form::Circle | Form::DoubleCircle | Form::Start | Form::End => rounded(w, h, a, b),
        Form::Cylinder => rounded(w, h, a, 0.4 * em),
        Form::Diamond => vec![(a, 0.0), (0.0, b), (-a, 0.0), (0.0, -b)],
        Form::Hexagon => {
            let s = (h / 4.0).min(a);
            vec![(a, 0.0), (a - s, b), (s - a, b), (-a, 0.0), (s - a, -b), (a - s, -b)]
        }
        Form::Slanted([tl, tr, br, bl]) => {
            let s = |on: bool| if on { (h * 0.4).min(a) } else { 0.0 };
            vec![(a - s(br), b), (s(bl) - a, b), (s(tl) - a, -b), (a - s(tr), -b)]
        }
        Form::Flag => vec![(a, b), (-a, b), ((h * 0.35).min(a) - a, 0.0), (-a, -b), (a, -b)],
        Form::Note => {
            let s = (0.7 * em).min(a).min(b);
            vec![(a, b), (-a, b), (-a, -b), (a - s, -b), (a, s - b)]
        }
    }
}

/// How much of half its width, seen from an edge that comes from above or
/// below, a node can take edges on.
fn reach(form: Form, sideways: bool) -> f32 {
    match form {
        Form::Diamond => 0.3,
        Form::Circle | Form::DoubleCircle | Form::Start | Form::End => 0.45,
        Form::Hexagon | Form::Flag | Form::Stadium if sideways => 0.5,
        Form::Slanted(_) | Form::Note => 0.5,
        _ => 0.72,
    }
}

fn length(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn between(a: Point, b: Point, t: f32) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// `line` without its last `by` pixels.
fn shorten(line: &mut Vec<Point>, mut by: f32) {
    while let [.., a, b] = line[..] {
        let len = length(a, b);
        if len > by {
            *line.last_mut().expect("two points") = between(b, a, by / len);
            return;
        }
        by -= len;
        line.pop();
    }
}

/// The parts of `line` outside of the boxes (left, top, right, bottom).
fn outside(line: Vec<Point>, boxes: &[[f32; 4]]) -> Vec<Vec<Point>> {
    let mut parts = vec![line];
    for &[l, t, r, b] in boxes {
        let mut kept = Vec::new();
        for part in parts {
            let mut now: Vec<Point> = part.first().copied().into_iter().collect();
            for pair in part.windows(2) {
                let (p, q) = (pair[0], pair[1]);
                // Where the segment is in the box: Liang and Barsky.
                let (mut from, mut to) = (0.0f32, 1.0f32);
                for (d, lo, hi) in [(q.0 - p.0, l - p.0, r - p.0), (q.1 - p.1, t - p.1, b - p.1)] {
                    if d.abs() < 1e-6 {
                        if lo > 0.0 || hi < 0.0 {
                            to = -1.0;
                        }
                    } else {
                        let (x, y) = (lo / d, hi / d);
                        (from, to) = (from.max(x.min(y)), to.min(x.max(y)));
                    }
                }
                if from >= to {
                    if now.is_empty() {
                        now.push(p);
                    }
                    now.push(q);
                    continue;
                }
                if from > 0.0 {
                    now.push(between(p, q, from));
                }
                if now.len() > 1 {
                    kept.push(std::mem::take(&mut now));
                }
                now.clear();
                if to < 1.0 {
                    now.extend([between(p, q, to), q]);
                }
            }
            if now.len() > 1 {
                kept.push(now);
            }
        }
        parts = kept;
    }
    parts
}

/// A smooth line down through `knots` (sorted by y) that starts and ends
/// straight down, does not swing out between them, and stays straight where
/// two of them are right above each other: a monotone cubic.
fn curve(knots: &[Point]) -> Vec<Point> {
    let slope = |a: Point, b: Point| if b.1 - a.1 > 0.01 { (b.0 - a.0) / (b.1 - a.1) } else { 0.0 };
    let tangent = |i: usize| {
        if i == 0 || i + 1 == knots.len() {
            return 0.0;
        }
        let (d, e) = (slope(knots[i - 1], knots[i]), slope(knots[i], knots[i + 1]));
        if d * e <= 0.0 { 0.0 } else { 2.0 * d * e / (d + e) }
    };
    let mut points = vec![knots[0]];
    for i in 1..knots.len() {
        let (a, b) = (knots[i - 1], knots[i]);
        let h = b.1 - a.1;
        if (a.0 - b.0).abs() >= 0.5 && h > 0.01 {
            let (s, t) = (tangent(i - 1) * h, tangent(i) * h);
            let steps = (length(a, b).sqrt() * 1.5).ceil().clamp(8.0, 40.0);
            for k in 1..steps as usize {
                let v = k as f32 / steps;
                let (v2, v3) = (v * v, v * v * v);
                let x = (2.0 * v3 - 3.0 * v2 + 1.0) * a.0 + (v3 - 2.0 * v2 + v) * s + (3.0 * v2 - 2.0 * v3) * b.0
                    + (v3 - v2) * t;
                points.push((x, a.1 + h * v));
            }
        }
        points.push(b);
    }
    points
}

/// Where the parts of a scope (the whole graph, or a group that is laid out
/// on its own) are, from its top left corner.
#[derive(Default)]
struct Plan {
    w: f32,
    h: f32,
    nodes: Vec<(usize, Point)>,
    groups: Vec<(usize, [f32; 4])>,
    edges: Vec<(usize, Vec<Point>, Option<Point>)>,
}

/// What planning a graph needs to know about it.
struct Sizes<'a> {
    graph: &'a Graph,
    em: f32,
    nodes: Vec<(f32, f32)>,
    edges: Vec<Option<(f32, f32)>>,
    titles: Vec<(f32, f32)>,
}

impl Sizes<'_> {
    fn up(&self, group: Option<usize>) -> impl Iterator<Item = usize> {
        std::iter::successors(group, |&g| self.graph.groups[g].parent)
    }

    /// The group an end of an edge is in.
    fn home(&self, end: End) -> Option<usize> {
        match end {
            End::Node(v) => self.graph.nodes[v].group,
            End::Group(g) => self.graph.groups[g].parent,
        }
    }

    fn holds(&self, scope: Option<usize>, end: End) -> bool {
        scope.is_none() || self.up(self.home(end)).any(|g| Some(g) == scope)
    }

    /// Room around the content of a group: left, top, right, bottom.
    fn pads(&self, g: usize) -> [f32; 4] {
        let title = if self.titles[g].1 > 0.0 { self.titles[g].1 + 0.35 * self.em } else { 0.0 };
        [0.9 * self.em, 0.75 * self.em + title, 0.9 * self.em, 0.9 * self.em]
    }

    fn plan(&self, scope: Option<usize>, dir: Dir) -> Plan {
        let graph = self.graph;
        let em = self.em;
        let sideways = matches!(dir, Dir::Left | Dir::Right);
        let turned = |(w, h): (f32, f32)| if sideways { (h, w) } else { (w, h) };

        // Groups that run in a direction of their own are laid out
        // separately and take part as if they were nodes. That is only
        // possible if no edge leads into them.
        let inside = |g: usize| scope.is_none() || self.up(graph.groups[g].parent).any(|p| Some(p) == scope);
        let alone = |g: usize| {
            graph.groups[g].dir.is_some_and(|d| d != dir)
                && graph.nodes.iter().any(|n| self.up(n.group).any(|p| p == g))
                && graph.edges.iter().all(|e| self.holds(Some(g), e.from) == self.holds(Some(g), e.to))
        };
        let groups: Vec<usize> = (0..graph.groups.len()).filter(|&g| inside(g)).collect();
        let apart: Vec<usize> = groups.iter().copied().filter(|&g| alone(g)).collect();
        // The outermost of those that `group` is in or is.
        let within = |group: Option<usize>| {
            self.up(group).take_while(|&g| Some(g) != scope).filter(|g| apart.contains(g)).last()
        };

        let mut nodes = Vec::new(); // for the layout
        let mut who = Vec::new(); // the node or group each stands for
        let mut of_node = vec![usize::MAX; graph.nodes.len()];
        let mut of_group = vec![usize::MAX; graph.groups.len()];
        let open: Vec<usize> = groups.iter().copied().filter(|&g| within(Some(g)).is_none()).collect();
        let local = |group: Option<usize>| group.and_then(|g| open.iter().position(|&o| o == g));
        for (v, node) in graph.nodes.iter().enumerate() {
            if self.holds(scope, End::Node(v)) && within(node.group).is_none() {
                let (mut w, h) = turned(self.nodes[v]);
                // Room for an edge from the node to itself.
                let loops = graph.edges.iter().zip(&self.edges).filter(|(e, _)| e.from == e.to && e.from == End::Node(v));
                w += loops.map(|(_, label)| 2.0 * self.loop_size(*label, sideways)).fold(0.0, f32::max);
                of_node[v] = nodes.len();
                // Round and pointed nodes take a single edge in the middle.
                let reach = match node.form {
                    Form::Diamond | Form::Circle | Form::DoubleCircle | Form::Start | Form::End => 0.0,
                    form => turned(self.nodes[v]).0 / 2.0 * reach(form, sideways),
                };
                nodes.push(layered::Node { w, h, reach, group: local(node.group) });
                who.push(End::Node(v));
            }
        }
        let mut plans = Vec::new();
        for &g in &apart {
            if within(graph.groups[g].parent).is_none() {
                let plan = self.plan(Some(g), graph.groups[g].dir.unwrap_or(dir));
                let [l, t, r, b] = self.pads(g);
                let (w, h) = ((plan.w + l + r).max(self.titles[g].0 + 1.6 * em), plan.h + t + b);
                let (lw, lh) = turned((w, h));
                of_group[g] = nodes.len();
                nodes.push(layered::Node { w: lw, h: lh, reach: lw * 0.36, group: local(graph.groups[g].parent) });
                who.push(End::Group(g));
                plans.push((g, (w, h), plan));
            }
        }

        // An edge to a group leads to something in its first (or last)
        // rank, and the rest of the group stays below (or above) it too.
        let members = |g: usize| -> Vec<usize> {
            let home = |i: usize| match who[i] {
                End::Node(v) => graph.nodes[v].group,
                End::Group(g) => graph.groups[g].parent,
            };
            (0..who.len()).filter(|&i| self.up(home(i)).any(|p| p == g)).collect()
        };
        let resolve = |end: End| match end {
            End::Node(v) => of_node[v],
            End::Group(g) => of_group[g],
        };
        let rim = |g: usize, first: bool| -> Vec<usize> {
            let all = members(g);
            let inner: Vec<usize> = all
                .iter()
                .copied()
                .filter(|&i| {
                    !graph.edges.iter().any(|e| {
                        let (a, b) = (resolve(e.from), resolve(e.to));
                        let (me, other) = if first { (b, a) } else { (a, b) };
                        me == i && other != i && all.contains(&other)
                    })
                })
                .collect();
            if inner.is_empty() { all } else { inner }
        };
        let mut edges = Vec::new();
        let mut index = Vec::new();
        for (i, e) in graph.edges.iter().enumerate() {
            if !self.holds(scope, e.from) || !self.holds(scope, e.to) {
                continue;
            }
            let ends = [(e.from, false), (e.to, true)].map(|(end, first)| match (resolve(end), end) {
                (usize::MAX, End::Group(g)) if within(Some(g)).is_none() => rim(g, first),
                (usize::MAX, _) => Vec::new(),
                (at, _) => vec![at],
            });
            let [Some(&from), Some(&to)] = ends.each_ref().map(|all| all.get(all.len() / 2)) else { continue };
            // (An edge between a group and something in it has no way to go.)
            let into = |g: End, other: End| matches!(g, End::Group(g) if self.holds(Some(g), other));
            if into(e.from, e.to) || into(e.to, e.from) {
                continue;
            }
            index.push((i, edges.len()));
            let hidden = e.line == Line::Hidden;
            let label = self.edges[i].filter(|_| from != to).map(turned);
            edges.push(layered::Edge { from, to, len: e.len, label, hidden });
            for &a in &ends[0] {
                for &b in &ends[1] {
                    if (a, b) != (from, to) && a != b {
                        edges.push(layered::Edge { from: a, to: b, len: e.len, label: None, hidden: true });
                    }
                }
            }
        }
        let boxes: Vec<layered::Group> = open
            .iter()
            .map(|&g| {
                let [l, t, r, b] = self.pads(g);
                let title = self.titles[g].0 + 1.6 * em;
                let (pad, min) = match dir {
                    Dir::Down => ([l, r, t, b], (title, 0.0)),
                    Dir::Up => ([l, r, b, t], (title, 0.0)),
                    Dir::Right => ([t, b, l, r], (0.0, title)),
                    Dir::Left => ([t, b, r, l], (0.0, title)),
                };
                layered::Group { parent: local(graph.groups[g].parent), pad, min }
            })
            .collect();
        let gaps = Gaps {
            node: if sideways { 1.5 * em } else { 2.0 * em },
            edge: 1.2 * em,
            rank: if sideways { 3.4 * em } else { 2.8 * em }
                + if graph.edges.iter().any(|e| e.ends.iter().any(Option::is_some)) { 1.6 * em } else { 0.0 }
                + if graph.edges.iter().any(|e| matches!(e.heads[0], Head::Count { .. })) { 1.4 * em } else { 0.0 },
        };
        let placed = layered::layout(&nodes, &edges, &boxes, &gaps);

        // Back to the direction it runs in.
        let turn = |(x, y): Point| match dir {
            Dir::Down => (x, y),
            Dir::Up => (x, placed.h - y),
            Dir::Right => (y, x),
            Dir::Left => (placed.h - y, x),
        };
        let mut plan = Plan::default();
        (plan.w, plan.h) = turned((placed.w, placed.h));
        for (&who, &at) in who.iter().zip(&placed.nodes) {
            if let End::Node(v) = who {
                plan.nodes.push((v, turn(at)));
            }
        }
        for (&g, &[l, t, r, b]) in open.iter().zip(&placed.groups) {
            let (p, q) = (turn((l, t)), turn((r, b)));
            plan.groups.push((g, [p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)]));
        }
        for (g, (w, h), inner) in plans {
            let at = turn(placed.nodes[of_group[g]]);
            let (x, y) = (at.0 - w / 2.0, at.1 - h / 2.0);
            let [l, t, r, _] = self.pads(g);
            let (dx, dy) = (x + l + (w - l - r - inner.w) / 2.0, y + t);
            plan.groups.push((g, [x, y, x + w, y + h]));
            plan.nodes.extend(inner.nodes.into_iter().map(|(v, (x, y))| (v, (x + dx, y + dy))));
            let moved = |[l, t, r, b]: [f32; 4]| [l + dx, t + dy, r + dx, b + dy];
            plan.groups.extend(inner.groups.into_iter().map(|(g, r)| (g, moved(r))));
            plan.edges.extend(inner.edges.into_iter().map(|(e, line, label)| {
                let line = line.into_iter().map(|(x, y)| (x + dx, y + dy)).collect();
                (e, line, label.map(|(x, y)| (x + dx, y + dy)))
            }));
        }

        // The outline of a node as the layout sees it.
        let shapes: Vec<Vec<Point>> = who
            .iter()
            .enumerate()
            .map(|(i, who)| {
                let points = match *who {
                    End::Node(v) => outline(graph.nodes[v].form, self.nodes[v].0, self.nodes[v].1, em),
                    End::Group(_) => {
                        let (w, h) = turned((nodes[i].w, nodes[i].h));
                        rounded(w, h, 0.5 * em, 0.5 * em)
                    }
                };
                let turn = |(x, y): Point| match dir {
                    Dir::Down => (x, y),
                    Dir::Up => (x, -y),
                    Dir::Right => (y, x),
                    Dir::Left => (y, -x),
                };
                points.into_iter().map(turn).collect()
            })
            .collect();
        // Half the width edges can come in on.
        let room = |i: usize| match who[i] {
            End::Node(v) => turned(self.nodes[v]).0 / 2.0 * reach(graph.nodes[v].form, sideways),
            End::Group(_) => nodes[i].w / 2.0 * 0.72,
        };

        // Where edges start and end on the nodes: as straight above or
        // below what they lead to as the node's width allows.
        struct Port {
            edge: usize,
            end: usize,
            want: f32,
        }
        let mut ports: Vec<[Vec<Port>; 2]> = nodes.iter().map(|_| [Vec::new(), Vec::new()]).collect();
        let upright = |e: &layered::Edge| placed.ranks[e.from] < placed.ranks[e.to];
        for &(_, k) in &index {
            let e = &edges[k];
            if e.from == e.to || e.hidden || placed.ranks[e.from] == placed.ranks[e.to] {
                continue;
            }
            let path = &placed.edges[k];
            for (end, me, other, next) in [(0, e.from, e.to, path.first()), (1, e.to, e.from, path.last())] {
                let (x, reach) = (placed.nodes[me].0, nodes[me].reach);
                let want = match next {
                    Some(point) => point.0,
                    None => {
                        // Two nodes above each other: in the middle of
                        // what they share.
                        let (x2, reach2) = (placed.nodes[other].0, nodes[other].reach);
                        let (lo, hi) = ((x - reach).max(x2 - reach2), (x + reach).min(x2 + reach2));
                        if lo <= hi { (lo + hi) / 2.0 } else { x2 }
                    }
                };
                let below = (end == 0) == upright(e);
                ports[me][below as usize].push(Port { edge: k, end, want: want.clamp(x - reach, x + reach) });
            }
        }
        let mut port_x = vec![[0.0f32; 2]; edges.len()];
        for (i, sides) in ports.iter_mut().enumerate() {
            for side in sides {
                side.sort_by(|a, b| a.want.total_cmp(&b.want).then(a.edge.cmp(&b.edge)));
                // A single edge comes in where it wants to be.
                let (x, reach) = (placed.nodes[i].0, if side.len() > 1 { room(i) } else { nodes[i].reach });
                let step = (0.95 * em).min(2.0 * reach / side.len().saturating_sub(1).max(1) as f32);
                let mut right: Vec<f32> = side.iter().map(|p| p.want).collect();
                let mut left = right.clone();
                for j in 1..side.len() {
                    right[j] = right[j].max(right[j - 1] + step);
                }
                for j in (1..side.len()).rev() {
                    left[j - 1] = left[j - 1].min(left[j] - step);
                }
                let count = side.len();
                for (j, port) in side.iter().enumerate() {
                    let least = x - reach + step * j as f32;
                    let most = x + reach - step * (count - 1 - j) as f32;
                    port_x[port.edge][port.end] = ((right[j] + left[j]) / 2.0).min(most).max(least);
                }
            }
        }

        for &(i, k) in &index {
            let e = &edges[k];
            if e.hidden {
                continue;
            }
            let given = &graph.edges[i];
            let label = placed.labels[k].map(turn);
            if e.from == e.to {
                let (line, at) = self.around(e.from, &placed, &shapes[e.from], self.edges[i], sideways);
                let label = self.edges[i].map(|_| turn(at));
                plan.edges.push((i, line.into_iter().map(turn).collect(), label));
                continue;
            }
            // How far from the node an edge has to run straight for its head.
            let straight = |head: Head| match head {
                Head::None => 0.2 * em,
                Head::Diamond | Head::FilledDiamond => 1.3 * em,
                Head::Count { .. } => 1.1 * em,
                _ => 0.8 * em,
            };
            let mut line: Vec<Point>;
            if placed.ranks[e.from] == placed.ranks[e.to] {
                // Side by side.
                let (a, b) = (placed.nodes[e.from], placed.nodes[e.to]);
                let side = |i: usize| shapes[i].iter().map(|p| p.0).fold(0.0, f32::max);
                let sign = if a.0 < b.0 { 1.0 } else { -1.0 };
                line = vec![(a.0 + sign * side(e.from), a.1), (b.0 - sign * side(e.to), b.1)];
            } else {
                // From the upper end to the lower one.
                let down = upright(e);
                let (top, bottom) = if down { (e.from, e.to) } else { (e.to, e.from) };
                let (x0, x1) = (port_x[k][!down as usize], port_x[k][down as usize]);
                let edge_of = |i: usize, x: f32, below: bool| {
                    let at = placed.nodes[i];
                    at.1 + crossing(&shapes[i], x - at.0, below)
                };
                let (y0, y1) = (edge_of(top, x0, true), edge_of(bottom, x1, false));
                let heads = if down { given.heads } else { [given.heads[1], given.heads[0]] };
                let (band0, band1) = (placed.bands[placed.ranks[top]].1, placed.bands[placed.ranks[bottom]].0);
                line = vec![(x0, y0), (x0, band0.max(y0 + straight(heads[0])))];
                let mut points = placed.edges[k].clone();
                if !down {
                    points.reverse();
                }
                for (x, top, bottom) in points {
                    line.push((x, top));
                    if bottom > top {
                        line.push((x, bottom));
                    }
                }
                line.extend([(x1, band1.min(y1 - straight(heads[1]))), (x1, y1)]);
                line = curve(&line);
                if !down {
                    line.reverse();
                }
            }
            let mut line: Vec<Point> = line.into_iter().map(turn).collect();
            // An edge to a group ends at its border.
            for (end, first) in [(given.from, true), (given.to, false)] {
                if let End::Group(g) = end
                    && let Some((_, frame)) = plan.groups.iter().find(|(o, _)| *o == g)
                    && of_group[g] == usize::MAX
                {
                    let mut parts = outside(std::mem::take(&mut line), &[*frame]);
                    line = if first { parts.pop() } else { (!parts.is_empty()).then(|| parts.swap_remove(0)) }
                        .unwrap_or_default();
                }
            }
            if line.len() > 1 {
                let middle = between(line[0], line[line.len() - 1], 0.5);
                plan.edges.push((i, line, label.or(self.edges[i].map(|_| middle))));
            }
        }
        plan
    }

    /// How far an edge from a node to itself, and its label, reach out.
    fn loop_size(&self, label: Option<(f32, f32)>, sideways: bool) -> f32 {
        let text = label.map_or(0.0, |(w, h)| if sideways { h } else { w } + 0.5 * self.em);
        1.4 * self.em + text
    }

    /// The path of an edge from node `i` to itself, and where its label is.
    fn around(
        &self,
        i: usize,
        placed: &layered::Placed,
        shape: &[Point],
        label: Option<(f32, f32)>,
        sideways: bool,
    ) -> (Vec<Point>, Point) {
        let em = self.em;
        let (x, y) = placed.nodes[i];
        let half = shape.iter().map(|p| p.1).fold(0.0, f32::max);
        let d = (0.5 * half).min(0.7 * em);
        // Where the outline is at that height.
        let turned: Vec<Point> = shape.iter().map(|&(x, y)| (y, x)).collect();
        let side = crossing(&turned, d, true);
        let out = side + 1.1 * em;
        let mut line = vec![(x + side, y - d)];
        let r = d.min(1.1 * em);
        arc(&mut line, (x + out - r, y), (r, d), -1.0, 1.0);
        line.push((x + side, y + d));
        let text = label.map_or(0.0, |(w, h)| if sideways { h } else { w });
        (line, (x + out + 0.4 * em + text / 2.0, y))
    }
}

/// The lowest (or highest) point of a closed outline at `x`.
fn crossing(shape: &[Point], x: f32, below: bool) -> f32 {
    let mut found: Option<f32> = None;
    for (i, &a) in shape.iter().enumerate() {
        let b = shape[(i + 1) % shape.len()];
        if (a.0 <= x) != (b.0 <= x) {
            let y = a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0);
            found = Some(found.map_or(y, |f| if below { f.max(y) } else { f.min(y) }));
        }
    }
    found.unwrap_or(0.0)
}

impl Pen<'_> {
    fn shape(&mut self, text: &Text, scale: f32, weight: u16, max_w: f32) -> Shaped {
        let size = (self.em * scale).round().max(4.0);
        let style = TextStyle { size, line_h: (size * 1.4).round(), face: Face::Ui, weight };
        let mut buf = make_buffer(self.eng, &[plain_span(&text.text)], &style, None);
        let (mut w, mut h) = measure(&buf);
        if w > max_w {
            wrap(self.eng.system(), &mut buf, Some(max_w));
            (w, h) = measure(&buf);
        }
        // The page finds text by the width it was given.
        let w = w.ceil() + 1.0;
        if buf.lines.len() > 1 || buf.layout_runs().count() > 1 {
            buf.lines.iter_mut().for_each(|line| {
                line.set_align(Some(Align::Center));
            });
        }
        wrap(self.eng.system(), &mut buf, Some(w));
        Shaped { buf, w, h, text: text.clone() }
    }

    /// A label of usual size.
    fn label(&mut self, text: &Text) -> Shaped {
        self.shape(text, 0.92, 400, 15.0 * self.em)
    }

    fn small(&mut self, text: &Text) -> Shaped {
        self.shape(text, 0.82, 400, 14.0 * self.em)
    }

    /// Put `text` with its top left corner at (`x`, `y`).
    fn put(&mut self, text: Shaped, x: f32, y: f32, ink: Ink) {
        if !text.text.is_empty() {
            let Shaped { buf, h, text, .. } = text;
            self.out.labels.push(Label { x: x.round(), y: y.round(), h, buf, ink, text });
        }
    }

    /// Put `text` around (`x`, `y`). Returns the room it takes, for lines
    /// to keep out of.
    fn center(&mut self, text: Shaped, x: f32, y: f32, ink: Ink) -> [f32; 4] {
        let (w, h) = (text.w, text.h);
        let pad = 0.3 * self.em;
        self.put(text, x - w / 2.0, y - h / 2.0, ink);
        [x - w / 2.0 - pad, y - h / 2.0 - 0.3 * pad, x + w / 2.0 + pad, y + h / 2.0 + 0.3 * pad]
    }

    fn fill(&mut self, points: &[Point], fill: Option<Ink>, stroke: Option<Ink>) {
        if let Some(path) = polygon(points, true) {
            let stroke = stroke.map(|ink| (ink, self.line));
            self.out.shapes.push(Shape { path, fill, stroke, dash: None });
        }
    }

    fn stroke(&mut self, points: &[Point], ink: Ink, width: f32, dash: Option<f32>) {
        if let Some(path) = polygon(points, false).filter(|_| points.len() > 1) {
            self.out.shapes.push(Shape { path, fill: None, stroke: Some((ink, width)), dash });
        }
    }

    fn frame(&mut self, [l, t, r, b]: [f32; 4], radius: f32, fill: Option<Ink>, stroke: Option<Ink>) {
        let at = ((l + r) / 2.0, (t + b) / 2.0);
        let points: Vec<Point> =
            rounded(r - l, b - t, radius, radius).into_iter().map(|p| (p.0 + at.0, p.1 + at.1)).collect();
        self.fill(&points, fill, stroke);
    }

    /// Draw what an edge has at its end `tip`, coming from `from`. Returns
    /// how much shorter the line is for it, and the room to leave free.
    fn head(&mut self, head: Head, from: Point, tip: Point) -> (f32, Option<[f32; 4]>) {
        let em = self.em;
        let len = length(from, tip).max(1e-3);
        let (dx, dy) = ((tip.0 - from.0) / len, (tip.1 - from.1) / len);
        // `back` from the tip along the line, `side` away from it.
        let at = |back: f32, side: f32| (tip.0 - dx * back - dy * side, tip.1 - dy * back + dx * side);
        let ink = Ink::Edge;
        let width = self.line * 1.25;
        match head {
            Head::None => (0.0, None),
            Head::Arrow => {
                let (l, s) = (0.56 * em, 0.24 * em);
                self.fill(&[tip, at(l, s), at(l * 0.82, 0.0), at(l, -s)], Some(ink), None);
                (l * 0.8, None)
            }
            Head::Open => {
                let (l, s) = (0.55 * em, 0.3 * em);
                self.stroke(&[at(l, s), at(self.line * 0.5, 0.0), at(l, -s)], ink, width, None);
                (self.line, None)
            }
            Head::Cross => {
                let (c, s) = (0.45 * em, 0.25 * em);
                self.stroke(&[at(c - s, s), at(c + s, -s)], ink, width, None);
                self.stroke(&[at(c - s, -s), at(c + s, s)], ink, width, None);
                (c, None)
            }
            Head::Circle => {
                let r = 0.24 * em;
                let mut points = Vec::new();
                arc(&mut points, at(r + self.line, 0.0), (r, r), 0.0, 4.0);
                self.fill(&points, None, Some(ink));
                (2.0 * r + self.line, None)
            }
            Head::Triangle => {
                let (l, s) = (0.75 * em, 0.42 * em);
                self.fill(&[at(self.line * 0.5, 0.0), at(l, s), at(l, -s)], None, Some(ink));
                (l, None)
            }
            Head::Diamond | Head::FilledDiamond => {
                let (l, s) = (1.1 * em, 0.33 * em);
                let points = [at(self.line * 0.5, 0.0), at(l / 2.0, s), at(l, 0.0), at(l / 2.0, -s)];
                self.fill(&points, (head == Head::FilledDiamond).then_some(ink), Some(ink));
                (l, None)
            }
            Head::Count { optional, many } => {
                let (l, s) = (0.6 * em, 0.36 * em);
                if many {
                    self.stroke(&[at(0.0, s), at(l, 0.0), at(0.0, -s)], ink, self.line, None);
                } else {
                    self.stroke(&[at(0.45 * em, s), at(0.45 * em, -s)], ink, self.line, None);
                }
                if !optional {
                    let back = if many { l + 0.1 * em } else { 0.7 * em };
                    self.stroke(&[at(back, s), at(back, -s)], ink, self.line, None);
                    return (0.0, None);
                }
                let r = 0.22 * em;
                let c = at(if many { l } else { 0.45 * em } + r, 0.0);
                let mut points = Vec::new();
                arc(&mut points, c, (r, r), 0.0, 4.0);
                self.fill(&points, None, Some(ink));
                let r = r * 0.98;
                // (Edges come in straight, so a box is as good as the circle.)
                (0.0, Some([c.0 - r, c.1 - r, c.0 + r, c.1 + r]))
            }
        }
    }

    /// A line with its heads, that leaves `free` boxes out.
    fn edge(&mut self, mut points: Vec<Point>, line: Line, heads: [Head; 2], mut free: Vec<[f32; 4]>) {
        // The direction a head points in: that of the last stretch.
        let em = self.em;
        for (i, head) in heads.into_iter().enumerate() {
            if i == 0 {
                points.reverse();
            }
            if let [.., a, b] = points[..] {
                let mut back = a;
                // Segments of curves are short; look a little further back.
                for &p in points.iter().rev().skip(1) {
                    back = p;
                    if length(p, b) > 0.45 * em {
                        break;
                    }
                }
                let (shorter, room) = self.head(head, back, b);
                shorten(&mut points, shorter);
                free.extend(room);
            }
            if i == 0 {
                points.reverse();
            }
        }
        let width = if line == Line::Thick { 2.2 * self.line } else { self.line };
        let dash = (line == Line::Dotted).then_some(0.28 * em);
        for part in outside(points, &free) {
            self.stroke(&part, Ink::Edge, width, dash);
        }
    }

    fn graph(&mut self, graph: &Graph) {
        let em = self.em;
        let sideways = matches!(graph.dir, Dir::Left | Dir::Right);
        let mut contents: Vec<Content> = Vec::new();
        for node in &graph.nodes {
            contents.push(self.content(node, sideways));
        }
        let labels: Vec<Option<Shaped>> =
            graph.edges.iter().map(|e| e.label.as_ref().map(|text| self.small(text))).collect();
        let titles: Vec<Shaped> = graph.groups.iter().map(|g| self.small(&g.label)).collect();
        let sizes = Sizes {
            graph,
            em,
            nodes: contents.iter().map(|c| c.size).collect(),
            edges: labels.iter().map(|l| l.as_ref().map(|l| (l.w + 0.6 * em, l.h + 0.1 * em))).collect(),
            titles: titles.iter().map(|t| if t.text.is_empty() { (0.0, 0.0) } else { (t.w, t.h) }).collect(),
        };
        let mut plan = sizes.plan(None, graph.dir);
        // Lines are drawn around the middle of their path: leave room for
        // the outer half at the rim.
        let rim = self.line;
        // Outer groups first, then what is on them.
        plan.groups.sort_by_key(|&(g, _)| sizes.up(Some(g)).count());
        let mut titles: Vec<Option<Shaped>> = titles.into_iter().map(Some).collect();
        let mut contents: Vec<Option<Content>> = contents.into_iter().map(Some).collect();
        let mut labels = labels;
        for (g, [l, t, r, b]) in plan.groups {
            if r - l <= 0.0 {
                continue;
            }
            let accent = graph.groups[g].accent;
            let frame = [l, t, r, b].map(|v| v.round() + rim);
            self.frame(frame, 0.5 * em, Some(Ink::Ground(accent)), Some(Ink::Frame(accent)));
            if let Some(title) = titles[g].take() {
                self.put(title, l + rim + 0.8 * em, t + rim + 0.5 * em, Ink::Dim);
            }
        }
        for (i, line, label) in plan.edges {
            let edge = &graph.edges[i];
            let line: Vec<Point> = line.into_iter().map(|(x, y)| (x + rim, y + rim)).collect();
            let mut free = Vec::new();
            if let (Some((x, y)), Some(label)) = (label, labels[i].take()) {
                free.push(self.center(label, x + rim, y + rim, Ink::Dim));
            }
            for (end, text) in edge.ends.iter().enumerate() {
                let (tip, next) = match end {
                    0 => (line[0], line[1]),
                    _ => (line[line.len() - 1], line[line.len() - 2]),
                };
                if let Some(text) = text {
                    let text = self.shape(text, 0.78, 400, 10.0 * em);
                    let (w, h) = (text.w, text.h);
                    let (x, y) = if (tip.0 - next.0).abs() > (tip.1 - next.1).abs() {
                        let x = if next.0 > tip.0 { tip.0 + 0.4 * em } else { tip.0 - 0.4 * em - w };
                        (x, tip.1 - h - 0.35 * em)
                    } else {
                        let y = if next.1 > tip.1 { tip.1 + 0.25 * em } else { tip.1 - 0.25 * em - h };
                        (tip.0 + 0.5 * em, y)
                    };
                    self.put(text, x, y, Ink::Dim);
                }
            }
            self.edge(line, edge.line, edge.heads, free);
        }
        for (v, (x, y)) in plan.nodes {
            if let Some(content) = contents[v].take() {
                self.node(&graph.nodes[v], content, (x + rim, y + rim));
            }
        }
        // Labels at the ends of edges may hang over the side.
        let right = self.out.labels.iter().map(|l| l.x + l.buf.size().0.unwrap_or(0.0)).fold(0.0, f32::max);
        (self.out.w, self.out.h) = ((plan.w + 2.0 * rim).max(right), plan.h + 2.0 * rim);
    }

    /// Shape what is in a node, which gives its size.
    fn content(&mut self, node: &super::Node, sideways: bool) -> Content {
        let em = self.em;
        if !node.sections.is_empty() {
            return self.table(node);
        }
        let label = self.label(&node.label);
        let (w, h) = (label.w, label.h);
        let (wide, high) = ((w + 1.9 * em).max(3.0 * em), h + 1.1 * em);
        let size = match node.form {
            Form::Rect | Form::Round | Form::Note => (wide, high),
            Form::Stadium => (wide + 0.5 * em, high),
            Form::Subroutine => (wide + 0.8 * em, high),
            Form::Cylinder => (wide, high + 0.9 * em),
            Form::Circle | Form::DoubleCircle => {
                let ring = if node.form == Form::DoubleCircle { 0.5 * em } else { 0.0 };
                let d = (w.hypot(h) + 0.9 * em + ring).max(2.6 * em);
                (d, d)
            }
            // (The label's corners have to be inside.)
            Form::Diamond if node.label.is_empty() => (1.9 * em, 1.9 * em),
            Form::Diamond => (w * 1.45 + 1.8 * em, h * 2.3 + 0.9 * em),
            Form::Hexagon => (wide + high * 0.5, high),
            Form::Slanted(_) => (wide + high * 0.6, high),
            Form::Flag => (wide + high * 0.35, high),
            Form::Start => (0.95 * em, 0.95 * em),
            Form::End => (1.25 * em, 1.25 * em),
            Form::Bar if sideways => (0.4 * em, 4.5 * em),
            Form::Bar => (4.5 * em, 0.4 * em),
        };
        Content { size: (size.0.round(), size.1.round()), label, kind: None, sections: Vec::new() }
    }

    /// A class or an entity: its name, and rows of cells in columns.
    fn table(&mut self, node: &super::Node) -> Content {
        let em = self.em;
        let label = self.shape(&node.label, 0.92, 600, 24.0 * em);
        let kind = node.kind.as_ref().map(|kind| self.shape(kind, 0.78, 400, 24.0 * em));
        let mut w = label.w.max(kind.as_ref().map_or(0.0, |k| k.w));
        let mut h = label.h + kind.as_ref().map_or(0.0, |k| k.h) + 0.9 * em;
        let mut sections = Vec::new();
        for rows in node.sections.iter().filter(|rows| !rows.is_empty()) {
            let cells: Vec<Vec<Shaped>> = rows
                .iter()
                .map(|row| row.iter().map(|cell| self.shape(cell, 0.85, 400, 26.0 * em)).collect())
                .collect();
            let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
            // Columns with nothing in them take no room.
            let mut x = 0.0;
            let mut lefts = Vec::new();
            for c in 0..columns {
                let filled = cells.iter().filter_map(|row| row.get(c)).filter(|cell| !cell.text.is_empty());
                let widest = filled.map(|cell| cell.w).fold(0.0, f32::max);
                if widest > 0.0 && x > 0.0 {
                    x += 1.1 * em;
                }
                lefts.push(x);
                x += widest;
            }
            w = w.max(x);
            h += 0.8 * em + cells.iter().map(|row| row.iter().map(|c| c.h).fold(0.0, f32::max)).sum::<f32>();
            sections.push((lefts, cells));
        }
        Content { size: ((w + 1.8 * em).round(), h.round()), label, kind, sections }
    }

    fn node(&mut self, node: &super::Node, content: Content, (x, y): Point) {
        let em = self.em;
        let Content { size: (w, h), label, kind, sections } = content;
        // On whole pixels, so that straight sides are sharp.
        let half = self.line % 2.0 / 2.0;
        let snap = |v: f32, size: f32| (v - size / 2.0).round() + half + size / 2.0;
        let (x, y) = (snap(x, w), snap(y, h));
        let (fill, line) = (Ink::Fill(node.accent), Ink::Outline(node.accent));
        let shifted = |points: Vec<Point>| -> Vec<Point> { points.into_iter().map(|p| (p.0 + x, p.1 + y)).collect() };
        let shape = shifted(outline(node.form, w, h, em));
        match node.form {
            Form::Start | Form::Bar => self.fill(&shape, Some(Ink::Edge), None),
            Form::End => {
                self.fill(&shape, None, Some(Ink::Edge));
                self.fill(&shifted(rounded(w * 0.52, h * 0.52, w, h)), Some(Ink::Edge), None);
            }
            Form::Note => {
                self.fill(&shape, Some(Ink::Ground(None)), Some(Ink::Guide));
                let s = (0.7 * em).min(w / 2.0).min(h / 2.0);
                let (r, t) = (x + w / 2.0, y - h / 2.0);
                self.stroke(&[(r - s, t), (r - s, t + s), (r, t + s)], Ink::Guide, self.line, None);
            }
            _ => self.fill(&shape, Some(fill), Some(line)),
        }
        match node.form {
            Form::DoubleCircle => {
                let d = 0.5 * em;
                self.fill(&shifted(rounded(w - d, h - d, w, h)), None, Some(line));
            }
            Form::Subroutine => {
                for side in [-1.0, 1.0] {
                    let at = (x + side * (w / 2.0 - 0.45 * em)).round() + half;
                    self.stroke(&[(at, y - h / 2.0), (at, y + h / 2.0)], line, self.line, None);
                }
            }
            Form::Cylinder => {
                let mut lid = Vec::new();
                arc(&mut lid, (x, y - h / 2.0 + 0.4 * em), (w / 2.0, 0.4 * em), 0.0, 2.0);
                self.stroke(&lid, line, self.line, None);
            }
            _ => {}
        }
        if sections.is_empty() && node.sections.is_empty() {
            let (dx, dy) = match node.form {
                Form::Cylinder => (0.0, 0.32 * em),
                Form::Flag => (h * 0.12, 0.0),
                _ => (0.0, 0.0),
            };
            self.center(label, x + dx, y + dy, if node.form == Form::Note { Ink::Dim } else { Ink::Text });
            return;
        }
        let (left, right) = (x - w / 2.0, x + w / 2.0);
        let mut at = y - h / 2.0 + 0.45 * em;
        if let Some(kind) = kind {
            let h = kind.h;
            self.center(kind, x, at + h / 2.0, Ink::Dim);
            at += h;
        }
        let label_h = label.h;
        self.center(label, x, at + label_h / 2.0, Ink::Text);
        at += label_h + 0.45 * em;
        for (lefts, rows) in sections {
            let rule = at.round() + half;
            self.stroke(&[(left, rule), (right, rule)], line, self.line, None);
            at += 0.4 * em;
            for row in rows {
                let row_h = row.iter().map(|c| c.h).fold(0.0, f32::max);
                for (c, (cell, dx)) in row.into_iter().zip(&lefts).enumerate() {
                    self.put(cell, left + 0.9 * em + dx, at, if c == 0 { Ink::Text } else { Ink::Dim });
                }
                at += row_h;
            }
            at += 0.4 * em;
        }
    }

    fn sequence(&mut self, seq: &super::sequence::Sequence) {
        use super::sequence::{Side, Step};
        let em = self.em;
        let count = seq.actors.len();
        let heads: Vec<Shaped> = seq.actors.iter().map(|a| self.label(&a.label)).collect();
        // A person has a small figure before the name.
        let figure = 1.25 * em;
        let widths: Vec<f32> = heads
            .iter()
            .zip(&seq.actors)
            .map(|(h, a)| (h.w + 1.8 * em + if a.person { figure } else { 0.0 }).max(4.0 * em).round())
            .collect();
        let head_h = heads.iter().map(|h| h.h).fold(0.0, f32::max) + 1.0 * em;

        // Shape everything that is said, which tells how far apart the
        // actors have to be: (left, right, distance).
        let mut texts: Vec<Option<Shaped>> = Vec::new();
        let mut far: Vec<(usize, usize, f32)> = Vec::new();
        let turn = 1.7 * em; // how far a message to oneself reaches out
        let mut number = 0;
        for i in 1..count {
            far.push((i - 1, i, (widths[i - 1] + widths[i]) / 2.0 + 1.2 * em));
        }
        for step in &seq.steps {
            let text = match step {
                Step::Message { from, to, label, .. } => {
                    number += 1;
                    let mut label = label.clone();
                    if seq.numbered {
                        let start = label.pieces.first().map_or(0, |(_, src)| src.start);
                        let prefix = format!("{number}. ");
                        label.pieces.insert(0, (prefix.len(), start..start));
                        label.text.insert_str(0, &prefix);
                    }
                    let text = self.shape(&label, 0.88, 400, 22.0 * em);
                    let (a, b) = (*from.min(to), *from.max(to));
                    if a != b {
                        far.push((a, b, text.w + 2.4 * em));
                    } else if a + 1 < count {
                        far.push((a, a + 1, text.w + 1.6 * em));
                    }
                    Some(text)
                }
                Step::Note { over: (a, b), side, label } => {
                    let text = self.shape(label, 0.88, 400, 18.0 * em);
                    let w = text.w + 1.4 * em;
                    match side {
                        Side::Over if a != b => far.push((*a, *b, w - 2.0 * em)),
                        Side::Over => {
                            far.extend(a.checked_sub(1).map(|p| (p, *a, w / 2.0 + 0.8 * em)));
                            far.extend((a + 1 < count).then_some((*a, a + 1, w / 2.0 + 0.8 * em)));
                        }
                        Side::Left => far.extend(a.checked_sub(1).map(|p| (p, *a, w + 1.4 * em))),
                        Side::Right => far.extend((b + 1 < count).then_some((*b, b + 1, w + 1.4 * em))),
                    }
                    Some(text)
                }
                Step::Open { label, .. } | Step::Next { label } => Some(self.small(label)),
                _ => None,
            };
            texts.push(text);
        }
        let mut x = vec![0.0f32; count];
        x[0] = widths[0] / 2.0;
        for i in 1..count {
            x[i] = far.iter().filter(|f| f.1 == i).map(|f| x[f.0] + f.2).fold(0.0, f32::max).round();
        }

        let bar = 0.6 * em; // width of an activation
        let mut top = 0.0;
        if let Some(title) = &seq.title {
            let title = self.shape(title, 1.0, 600, 40.0 * em);
            top = title.h + 0.8 * em;
            let middle = (x[0] + x[count - 1]) / 2.0;
            self.center(title, middle, (top - 0.8 * em) / 2.0, Ink::Text);
        }
        let mut y = top + head_h + 0.7 * em;
        // The room lifelines keep out of, and the activations they pass.
        let mut free: Vec<[f32; 4]> = Vec::new();
        let mut active: Vec<Vec<f32>> = vec![Vec::new(); count];
        struct Open {
            top: f32,
            kind: Shaped,
            label: Shaped,
            parts: Vec<(f32, Shaped)>,
            left: f32,
            right: f32,
        }
        let mut frames: Vec<Open> = Vec::new();
        let (mut left, mut right) = (0.0f32, x[count - 1] + widths[count - 1] / 2.0);
        let mut bars: Vec<(usize, usize, f32, f32)> = Vec::new();
        for (k, step) in seq.steps.iter().enumerate() {
            let text = texts[k].take();
            let mut extent: Option<(f32, f32)> = None;
            match (step, text) {
                (Step::Message { from, to, line, heads, .. }, Some(text)) => {
                    // An activation that starts with this message is there
                    // when it arrives.
                    let starts = matches!(seq.steps.get(k + 1), Some(Step::Activate(a)) if a == to);
                    let depth = |a: usize| active[a].len();
                    let side = |a: usize, depth: usize, right: bool| match (depth, right) {
                        (0, _) => x[a],
                        (d, true) => x[a] + bar / 2.0 + (d - 1) as f32 * bar / 2.0,
                        (_, false) => x[a] - bar / 2.0,
                    };
                    let (w, h) = (text.w, text.h);
                    if from == to {
                        let start = side(*from, depth(*from), true);
                        let end = side(*from, depth(*from) + starts as usize, true);
                        let has = !text.text.is_empty();
                        let y0 = (y + if has { h + 0.2 * em } else { 0.0 }).round();
                        if has {
                            self.put(text, x[*from] + 0.8 * em, y, Ink::Text);
                        }
                        let (r, down) = (0.45 * em, 0.9 * em);
                        let out = x[*from] + turn;
                        let mut path = vec![(start, y0)];
                        arc(&mut path, (out - r, y0 + r), (r, r), -1.0, 0.0);
                        arc(&mut path, (out - r, y0 + down - r), (r, r), 0.0, 1.0);
                        path.push((end, y0 + down));
                        self.edge(path, *line, *heads, Vec::new());
                        extent = Some((x[*from] - bar, (x[*from] + 0.8 * em + w).max(out)));
                        y = y0 + down + 0.75 * em;
                    } else {
                        let rightward = x[*from] < x[*to];
                        let start = side(*from, depth(*from), rightward);
                        let end = side(*to, depth(*to) + starts as usize, !rightward);
                        let middle = (x[*from] + x[*to]) / 2.0;
                        if !text.text.is_empty() {
                            free.push(self.center(text, middle, y + h / 2.0, Ink::Text));
                            y += h + 0.15 * em;
                        }
                        let half = self.line % 2.0 / 2.0;
                        y = (y + 0.1 * em).round() + half;
                        self.edge(vec![(start, y), (end, y)], *line, *heads, Vec::new());
                        extent = Some((x[*from].min(x[*to]) - bar, x[*from].max(x[*to]) + bar));
                        y += 0.8 * em;
                    }
                }
                (Step::Note { over: (a, b), side, .. }, Some(text)) => {
                    let (w, h) = ((text.w + 1.4 * em).round(), text.h + 0.8 * em);
                    let (l, r) = match side {
                        Side::Over => {
                            let middle = (x[*a] + x[*b]) / 2.0;
                            let half = (w / 2.0).max((x[*b] - x[*a]) / 2.0 + 1.0 * em);
                            (middle - half, middle + half)
                        }
                        Side::Left => (x[*a] - 0.8 * em - w, x[*a] - 0.8 * em),
                        Side::Right => (x[*b] + 0.8 * em, x[*b] + 0.8 * em + w),
                    };
                    let half = self.line % 2.0 / 2.0;
                    let frame = [l.round() + half, y.round() + half, r.round() + half, (y + h).round() + half];
                    self.frame(frame, 0.3 * em, Some(Ink::Ground(None)), Some(Ink::Guide));
                    self.center(text, (l + r) / 2.0, y + h / 2.0, Ink::Dim);
                    free.push(frame);
                    extent = Some((l, r));
                    y += h + 0.75 * em;
                }
                (Step::Activate(a), _) => active[*a].push(y - 0.8 * em),
                (Step::Deactivate(a), _) => {
                    if let Some(start) = active[*a].pop() {
                        bars.push((*a, active[*a].len(), start, y - 0.8 * em));
                    }
                }
                (Step::Open { kind, .. }, Some(label)) => {
                    let kind = self.shape(kind, 0.78, 600, 20.0 * em);
                    let h = kind.h.max(label.h);
                    let right = f32::MIN;
                    frames.push(Open { top: y, kind, label, parts: Vec::new(), left: f32::MAX, right });
                    y += h + 0.95 * em;
                }
                (Step::Next { .. }, Some(label)) => {
                    let h = label.h;
                    if let Some(frame) = frames.last_mut() {
                        frame.parts.push((y, label));
                    }
                    y += h + 0.75 * em;
                }
                (Step::Close, _) => {
                    if let Some(open) = frames.pop() {
                        // A frame with nothing in it reaches over everybody.
                        let (l, r) = if open.left > open.right { (x[0], x[count - 1]) } else { (open.left, open.right) };
                        // The word stays clear of the first lifeline.
                        let tab = open.kind.w + 1.1 * em;
                        let l = l - tab.max(0.9 * em);
                        let heading = l + tab + open.label.w + 1.4 * em;
                        let parts = open.parts.iter().map(|(_, label)| l + label.w + 1.8 * em);
                        let r = parts.fold(r + 0.9 * em, f32::max).max(heading);
                        let half = self.line % 2.0 / 2.0;
                        let snap = |v: f32| v.round() + half;
                        let frame = [snap(l), snap(open.top), snap(r), snap(y)];
                        self.frame(frame, 0.4 * em, None, Some(Ink::Frame(None)));
                        let tab_h = open.kind.h + 0.35 * em;
                        // The word, in a corner cut off from the frame.
                        let (tl, tt, cut) = (frame[0], frame[1], 0.35 * em);
                        let mut corner = vec![(tl + tab, tt), (tl + tab, tt + tab_h - cut)];
                        corner.extend([(tl + tab - cut, tt + tab_h), (tl, tt + tab_h)]);
                        self.stroke(&corner, Ink::Frame(None), self.line, None);
                        let word = open.kind;
                        free.push(self.center(word, tl + tab / 2.0, tt + tab_h / 2.0, Ink::Dim));
                        for (at, label, dx) in std::iter::once((open.top, open.label, tab + 0.7 * em))
                            .chain(open.parts.into_iter().map(|(at, label)| (at, label, 0.9 * em)))
                        {
                            if at != open.top {
                                let at = snap(at);
                                self.stroke(&[(frame[0], at), (frame[2], at)], Ink::Frame(None), self.line, Some(0.3 * em));
                            }
                            if !label.text.is_empty() {
                                let (w, h) = (label.w, label.h);
                                let middle = (l + dx + w / 2.0, at + 0.2 * em + h / 2.0);
                                free.push(self.center(label, middle.0, middle.1, Ink::Dim));
                            }
                        }
                        extent = Some((frame[0], frame[2]));
                        y += 0.8 * em;
                    }
                }
                _ => {}
            }
            if let Some((l, r)) = extent {
                (left, right) = (left.min(l), right.max(r));
                if let Some(frame) = frames.last_mut() {
                    (frame.left, frame.right) = (frame.left.min(l), frame.right.max(r));
                }
            }
        }
        y += 0.2 * em;
        for (a, starts) in active.iter().enumerate() {
            bars.extend(starts.iter().enumerate().map(|(depth, &start)| (a, depth, start, y - 0.4 * em)));
        }
        // Tall diagrams show who is who at the bottom, too.
        let bottom = y;
        let twice = bottom - top > 45.0 * em;
        let half = self.line % 2.0 / 2.0;
        bars.sort_by_key(|b| b.1);
        let mut taken = Vec::new();
        for &(a, depth, start, end) in &bars {
            let l = (x[a] - bar / 2.0 + depth as f32 * bar / 2.0).round() + half;
            let frame = [l, start.round() + half, l + bar.round(), end.max(start + 0.5 * em).round() + half];
            // Text on it interrupts it, like it does a line.
            let middle = (frame[0] + frame[2]) / 2.0;
            for part in outside(vec![(middle, frame[1]), (middle, frame[3])], &free) {
                let piece = [frame[0], part[0].1.round() + half, frame[2], part[part.len() - 1].1.round() + half];
                self.frame(piece, 0.15 * em, Some(Ink::Fill(None)), Some(Ink::Outline(None)));
            }
            taken.push(frame);
        }
        free.extend(taken);
        for a in 0..count {
            let at = x[a].round() + half;
            for part in outside(vec![(at, top + head_h), (at, bottom)], &free) {
                self.stroke(&part, Ink::Guide, self.line, None);
            }
        }
        let copies: Vec<Option<Shaped>> = match twice {
            true => seq.actors.iter().map(|a| Some(self.label(&a.label))).collect(),
            false => (0..count).map(|_| None).collect(),
        };
        let rows = std::iter::once((top, heads.into_iter().map(Some).collect::<Vec<_>>())).chain(
            twice.then_some((bottom, copies)),
        );
        for (row_top, row) in rows.collect::<Vec<_>>() {
            for (a, name) in row.into_iter().enumerate() {
                let Some(name) = name else { continue };
                let l = (x[a] - widths[a] / 2.0).round() + half;
                let t = row_top.round() + half;
                let frame = [l, t, l + widths[a], t + head_h.round()];
                self.frame(frame, 0.3 * em, Some(Ink::Fill(None)), Some(Ink::Outline(None)));
                let middle = t + head_h / 2.0;
                let shift = if seq.actors[a].person { figure / 2.0 } else { 0.0 };
                if seq.actors[a].person {
                    let fx = x[a] + shift - name.w / 2.0 - 0.75 * em;
                    let mut head = Vec::new();
                    arc(&mut head, (fx, middle - 0.26 * em), (0.22 * em, 0.22 * em), 0.0, 4.0);
                    self.fill(&head, None, Some(Ink::Dim));
                    let mut body = Vec::new();
                    arc(&mut body, (fx, middle + 0.5 * em), (0.4 * em, 0.38 * em), 2.0, 4.0);
                    self.fill(&body, None, Some(Ink::Dim));
                }
                self.center(name, x[a] + shift, middle, Ink::Text);
            }
        }
        let height = bottom + if twice { head_h } else { 0.0 };
        self.shift(self.line - left.floor(), self.line);
        (self.out.w, self.out.h) = (right - left.floor() + 2.0 * self.line, height + 2.0 * self.line);
    }

    /// Move all that has been drawn by whole pixels.
    fn shift(&mut self, dx: f32, dy: f32) {
        let ts = tiny_skia::Transform::from_translate(dx, dy);
        self.out.shapes.retain_mut(|s| match s.path.clone().transform(ts) {
            Some(path) => {
                s.path = path;
                true
            }
            None => false,
        });
        self.out.labels.iter_mut().for_each(|l| (l.x, l.y) = (l.x + dx, l.y + dy));
    }

    fn pie(&mut self, pie: &super::pie::Pie) {
        let em = self.em;
        let mut top = 0.0;
        if let Some(title) = &pie.title {
            let title = self.shape(title, 1.0, 600, 40.0 * em);
            (top, self.out.w) = (title.h + 0.9 * em, title.w);
            self.put(title, 0.0, 0.0, Ink::Text);
        }
        let total: f32 = pie.slices.iter().map(|s| s.1).sum();
        // The legend carries the numbers, so that small slices have them too.
        let mut rows = Vec::new();
        for (label, value) in &pie.slices {
            let mut share = format!("{:.1}%", value / total * 100.0);
            if pie.values {
                share = format!("{value} · {share}");
            }
            let share = Text { text: share, pieces: Vec::new() };
            rows.push((self.label(label), self.small(&share)));
        }
        let row_h = rows.iter().map(|r| r.0.h).fold(0.0, f32::max) + 0.45 * em;
        let legend = row_h * rows.len() as f32;
        let r = 5.0 * em;
        let h = legend.max(2.0 * r);
        let center = (r + self.line, top + h / 2.0);
        let mut at = -1.0; // quarter turns; from the top
        for (i, (_, value)) in pie.slices.iter().enumerate() {
            let sweep = value / total * 4.0;
            if sweep > 0.0 {
                let mut points = Vec::new();
                arc(&mut points, center, (r, r), at, at + sweep);
                // A ring: lighter on the page than a full disc.
                arc(&mut points, center, (r * 0.58, r * 0.58), at + sweep, at);
                self.fill(&points, Some(Ink::Series(i)), None);
            }
            at += sweep;
        }
        // Gaps between the slices would need the page's color; thin lines
        // of the slices' own colors meeting are enough.
        let left = 2.0 * r + 2.2 * em;
        let names = rows.iter().map(|r| r.0.w).fold(0.0, f32::max);
        let shares = rows.iter().map(|r| r.1.w).fold(0.0, f32::max);
        let mut y = top + (h - legend) / 2.0;
        for (i, (label, share)) in rows.into_iter().enumerate() {
            let s = 0.7 * em;
            let middle = y + row_h / 2.0;
            let swatch = [left, middle - s / 2.0, left + s, middle + s / 2.0].map(f32::round);
            self.frame(swatch, 0.18 * em, Some(Ink::Series(i)), None);
            let (lh, sw, sh) = (label.h, share.w, share.h);
            self.put(label, left + 1.2 * em, middle - lh / 2.0, Ink::Text);
            self.put(share, left + 1.2 * em + names + 1.4 * em + shares - sw, middle - sh / 2.0, Ink::Dim);
            y += row_h;
        }
        self.out.w = self.out.w.max(left + 2.6 * em + names + shares);
        self.out.h = top + h + self.line;
    }
}

struct Content {
    size: (f32, f32),
    label: Shaped,
    kind: Option<Shaped>,
    /// The left edges of the columns and the rows of cells.
    sections: Vec<(Vec<f32>, Vec<Vec<Shaped>>)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_lines_at_boxes() {
        let line = vec![(0.0, 0.0), (0.0, 10.0), (0.0, 30.0)];
        let parts = outside(line.clone(), &[[-5.0, 12.0, 5.0, 20.0]]);
        assert_eq!(parts, [vec![(0.0, 0.0), (0.0, 10.0), (0.0, 12.0)], vec![(0.0, 20.0), (0.0, 30.0)]]);
        assert_eq!(outside(line.clone(), &[[1.0, 12.0, 5.0, 20.0]]), [line.clone()]);
        assert!(outside(line.clone(), &[[-1.0, -1.0, 5.0, 40.0]]).is_empty());
        let mut short = line;
        shorten(&mut short, 22.0);
        assert_eq!(short, [(0.0, 0.0), (0.0, 8.0)]);
    }

    #[test]
    fn finds_the_side_of_an_outline() {
        let diamond = outline(Form::Diamond, 40.0, 20.0, 16.0);
        assert_eq!(crossing(&diamond, 0.0, true), 10.0);
        assert_eq!(crossing(&diamond, 10.0, false), -5.0);
    }
}
