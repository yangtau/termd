//! Arranging a graph in ranks (Sugiyama's method), the way Mermaid's own
//! layout does it, over plain arrays: a typical diagram takes well under a
//! millisecond.
//!
//! Everything here is in terms of a graph that runs down the page: `x` goes
//! across the ranks' order, `y` from rank to rank. `draw` turns the result
//! for the other directions.
//!
//! 1. Edges that close a cycle are turned around.
//! 2. Every node gets a rank, with the edges as short as they can be
//!    (network simplex).
//! 3. Edges across several ranks are cut into pieces between points in the
//!    ranks they pass; an edge's label is such a point too.
//! 4. The order in each rank is improved until fewer edges cross. What is
//!    in a group stays together.
//! 5. Coordinates: everything is drawn towards what it is connected to, as
//!    far as the room its neighbors need allows.

#[derive(Clone, Default)]
pub struct Node {
    pub w: f32,
    pub h: f32,
    pub group: Option<usize>,
    /// How far from its middle an edge can start or end.
    pub reach: f32,
}

#[derive(Clone, Default)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    /// Least number of ranks from `from` to `to`.
    pub len: usize,
    /// Size of its label.
    pub label: Option<(f32, f32)>,
    /// Only keeps nodes in ranks; it has no path.
    pub hidden: bool,
}

#[derive(Clone, Default)]
pub struct Group {
    pub parent: Option<usize>,
    /// Room between its border and its content: left, right, above, below.
    pub pad: [f32; 4],
    /// The least it has to measure (its title).
    pub min: (f32, f32),
}

pub struct Gaps {
    /// Between neighbors in a rank.
    pub node: f32,
    /// Between an edge and its neighbor in a rank.
    pub edge: f32,
    /// Between ranks.
    pub rank: f32,
}

#[derive(Default, Debug)]
pub struct Placed {
    /// Centers of the nodes.
    pub nodes: Vec<(f32, f32)>,
    pub ranks: Vec<usize>,
    /// For every edge the points it passes from rank to rank between its
    /// ends, as (x, top of the rank, bottom of the rank), in the order from
    /// `from` to `to`. Points it may as well go past are left out.
    pub edges: Vec<Vec<(f32, f32, f32)>>,
    /// Centers of the edges' labels.
    pub labels: Vec<Option<(f32, f32)>>,
    /// The groups' borders: left, top, right, bottom.
    pub groups: Vec<[f32; 4]>,
    /// Top and bottom of the ranks.
    pub bands: Vec<(f32, f32)>,
    pub w: f32,
    pub h: f32,
}

/// Something that takes a place in a rank: a node, or a point of an edge.
struct Slot {
    w: f32,
    h: f32,
    rank: usize,
    group: Option<usize>,
    node: bool,
}

/// Turn edges around until there are no cycles. Returns the edges as
/// (from, to), in the order given.
fn acyclic(n: usize, edges: &[Edge]) -> Vec<(usize, usize)> {
    let mut out = vec![Vec::new(); n];
    for (i, e) in edges.iter().enumerate() {
        out[e.from].push(i);
    }
    let mut ends: Vec<_> = edges.iter().map(|e| (e.from, e.to)).collect();
    // 0: not seen, 1: on the way here, 2: done.
    let mut state = vec![0u8; n];
    let mut entered = vec![false; n];
    for e in edges {
        entered[e.to] |= e.from != e.to;
    }
    // Start where nothing leads to, then wherever something is left.
    let starts = (0..n).filter(|&v| !entered[v]).chain(0..n);
    for start in starts {
        if state[start] != 0 {
            continue;
        }
        let mut stack = vec![(start, 0)];
        state[start] = 1;
        while let Some((v, next)) = stack.last_mut() {
            let Some(&e) = out[*v].get(*next) else {
                state[*v] = 2;
                stack.pop();
                continue;
            };
            *next += 1;
            let to = edges[e].to;
            match state[to] {
                0 => {
                    state[to] = 1;
                    stack.push((to, 0));
                }
                1 => ends[e] = (to, edges[e].from),
                _ => {}
            }
        }
    }
    ends
}

struct Arc {
    from: usize,
    to: usize,
    len: i32,
    weight: i32,
}

/// Ranks with the least total length of the arcs (which have no cycles):
/// Gansner et al., "A technique for drawing directed graphs".
fn rank(n: usize, arcs: &[Arc]) -> Vec<i32> {
    let mut at = vec![Vec::new(); n];
    let mut incoming = vec![0; n];
    for (i, a) in arcs.iter().enumerate() {
        at[a.from].push(i);
        at[a.to].push(i);
        incoming[a.to] += 1;
    }
    // Everything as high up as it can be.
    let mut ranks = vec![0i32; n];
    let mut ready: Vec<usize> = (0..n).filter(|&v| incoming[v] == 0).collect();
    while let Some(v) = ready.pop() {
        for a in at[v].iter().map(|&i| &arcs[i]).filter(|a| a.from == v) {
            ranks[a.to] = ranks[a.to].max(ranks[v] + a.len);
            incoming[a.to] -= 1;
            if incoming[a.to] == 0 {
                ready.push(a.to);
            }
        }
    }
    let slack = |ranks: &[i32], a: &Arc| ranks[a.to] - ranks[a.from] - a.len;

    // One spanning tree of tight arcs per connected part.
    let mut in_tree = vec![false; arcs.len()];
    let mut part = vec![usize::MAX; n];
    for root in 0..n {
        if part[root] != usize::MAX {
            continue;
        }
        part[root] = root;
        let mut members = vec![root];
        let mut done = 0;
        loop {
            while done < members.len() {
                let v = members[done];
                done += 1;
                for &i in &at[v] {
                    let other = arcs[i].from + arcs[i].to - v;
                    if part[other] == usize::MAX && slack(&ranks, &arcs[i]) == 0 {
                        part[other] = root;
                        in_tree[i] = true;
                        members.push(other);
                    }
                }
            }
            // Move the whole tree to the nearest node next to it.
            let next = members
                .iter()
                .flat_map(|&v| at[v].iter().map(move |&i| (v, i)))
                .filter(|&(v, i)| part[arcs[i].from + arcs[i].to - v] == usize::MAX)
                .min_by_key(|&(_, i)| slack(&ranks, &arcs[i]));
            let Some((v, i)) = next else { break };
            let by = slack(&ranks, &arcs[i]);
            let by = if arcs[i].from == v { by } else { -by };
            members.iter().for_each(|&m| ranks[m] += by);
            done = 0;
        }
    }

    let mut parent = vec![usize::MAX; n]; // the tree arc towards the root
    let mut order = Vec::with_capacity(n);
    let mut inside = vec![false; n];
    for _ in 0..(4 * n).clamp(20, 400) {
        // Walk the trees; `order` has parents before children.
        order.clear();
        parent.fill(usize::MAX);
        for root in (0..n).filter(|&v| part[v] == v) {
            let start = order.len();
            order.push(root);
            let mut done = start;
            while done < order.len() {
                let v = order[done];
                done += 1;
                for &i in at[v].iter().filter(|&&i| in_tree[i]) {
                    if i == parent[v] {
                        continue;
                    }
                    let child = arcs[i].from + arcs[i].to - v;
                    parent[child] = i;
                    order.push(child);
                }
            }
        }
        // What a subtree's arcs pull down minus what they pull up; arcs
        // inside of it cancel out.
        let mut pull = vec![0i32; n];
        for a in arcs {
            pull[a.from] += a.weight;
            pull[a.to] -= a.weight;
        }
        let mut leave: Option<(i32, usize)> = None;
        for &v in order.iter().rev().filter(|&&v| parent[v] != usize::MAX) {
            let a = &arcs[parent[v]];
            let up = a.from + a.to - v;
            let cut = if a.from == v { pull[v] } else { -pull[v] };
            if cut < 0 && leave.is_none_or(|(least, _)| cut < least) {
                leave = Some((cut, v));
            }
            pull[up] += pull[v];
        }
        let Some((_, top)) = leave else { break };
        // Cut that arc; its lower part moves until another arc is tight.
        inside.fill(false);
        inside[top] = true;
        for &v in &order {
            if parent[v] != usize::MAX && v != top {
                let a = &arcs[parent[v]];
                inside[v] |= inside[a.from + a.to - v];
            }
        }
        let old = parent[top];
        let tail_inside = arcs[old].from == top;
        // The new arc crosses the cut the other way.
        let enter = (0..arcs.len())
            .filter(|&i| inside[arcs[i].from] != inside[arcs[i].to] && inside[arcs[i].from] != tail_inside)
            .min_by_key(|&i| slack(&ranks, &arcs[i]));
        let Some(new) = enter else { break };
        let by = slack(&ranks, &arcs[new]);
        let by = if inside[arcs[new].from] { by } else { -by };
        (0..n).filter(|&v| inside[v]).for_each(|v| ranks[v] += by);
        in_tree[old] = false;
        in_tree[new] = true;
    }
    // Every part starts at the top.
    let mut least = vec![i32::MAX; n];
    (0..n).for_each(|v| least[part[v]] = least[part[v]].min(ranks[v]));
    (0..n).map(|v| ranks[v] - least[part[v]]).collect()
}

struct Tree<'a> {
    groups: &'a [Group],
}

impl Tree<'_> {
    /// `group` and the groups around it, innermost first.
    fn up(&self, group: Option<usize>) -> impl Iterator<Item = usize> {
        std::iter::successors(group, |&g| self.groups[g].parent)
    }

    fn holds(&self, outer: usize, group: Option<usize>) -> bool {
        self.up(group).any(|g| g == outer)
    }
}

/// How many pairs of links between two ranks cross; `links` are pairs of
/// positions in the upper and the lower rank.
fn crossings(links: &mut [(usize, usize)], tree: &mut Vec<u32>, width: usize) -> u64 {
    links.sort_unstable();
    tree.clear();
    tree.resize(width + 1, 0);
    let mut count = 0;
    for (seen, &(_, to)) in links.iter().enumerate() {
        // How many before it end at or left of `to`.
        let (mut i, mut left) = (to + 1, 0);
        while i > 0 {
            left += tree[i];
            i &= i - 1;
        }
        count += seen as u64 - left as u64;
        let mut i = to + 1;
        while i <= width {
            tree[i] += 1;
            i += i & i.wrapping_neg();
        }
    }
    count
}

struct Order<'a> {
    slots: &'a [Slot],
    tree: Tree<'a>,
    up: &'a [Vec<usize>],
    down: &'a [Vec<usize>],
}

impl Order<'_> {
    fn count(&self, ranks: &[Vec<usize>]) -> u64 {
        let mut pos = vec![0; self.slots.len()];
        ranks.iter().for_each(|rank| rank.iter().enumerate().for_each(|(i, &s)| pos[s] = i));
        let (mut links, mut tree) = (Vec::new(), Vec::new());
        let mut total = 0;
        for rank in ranks {
            links.clear();
            for &s in rank {
                links.extend(self.down[s].iter().map(|&d| (pos[s], pos[d])));
            }
            let width = links.iter().map(|&(_, to)| to + 1).max().unwrap_or(0);
            total += crossings(&mut links, &mut tree, width);
        }
        total
    }

    /// Sort the slots of a rank by `key`, keeping what is in a group
    /// together. The place of a group is the same in all ranks (`groups`).
    fn arrange(&self, rank: &mut Vec<usize>, key: &[f32], groups: &[f32]) {
        fn level(o: &Order, slots: Vec<usize>, at: Option<usize>, key: &[f32], groups: &[f32], out: &mut Vec<usize>) {
            // The groups directly inside `at`, and slots that are in none.
            let mut items: Vec<(f32, Option<usize>, Vec<usize>)> = Vec::new();
            for s in slots {
                let child = o.tree.up(o.slots[s].group).take_while(|&g| Some(g) != at).last();
                match child.and_then(|g| items.iter_mut().find(|item| item.1 == Some(g))) {
                    Some(item) => item.2.push(s),
                    None => items.push((child.map_or(key[s], |g| groups[g]), child, vec![s])),
                }
            }
            items.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, group, slots) in items {
                match group {
                    Some(g) => level(o, slots, Some(g), key, groups, out),
                    None => out.extend(slots),
                }
            }
        }
        let mut out = Vec::with_capacity(rank.len());
        level(self, std::mem::take(rank), None, key, groups, &mut out);
        *rank = out;
    }

    /// Where the groups are among everything, from where their slots are.
    fn group_keys(&self, key: &[f32]) -> Vec<f32> {
        let mut sums = vec![(0.0f32, 0.0f32); self.tree.groups.len()];
        for (s, slot) in self.slots.iter().enumerate() {
            for g in self.tree.up(slot.group) {
                sums[g] = (sums[g].0 + key[s], sums[g].1 + 1.0);
            }
        }
        // Groups at the very same place still have an order.
        sums.iter().enumerate().map(|(i, (sum, n))| sum / n.max(1.0) + i as f32 * 1e-4).collect()
    }

    /// Improve the order in the ranks.
    fn improve(&self, ranks: &mut Vec<Vec<usize>>) {
        let mut key = vec![0.0f32; self.slots.len()];
        // Positions as a share of the rank's width, so that ranks of
        // different lengths compare.
        let place = |ranks: &[Vec<usize>], key: &mut [f32]| {
            let most = ranks.iter().map(Vec::len).max().unwrap_or(1) as f32;
            for rank in ranks {
                let shift = (most - rank.len() as f32) / 2.0;
                rank.iter().enumerate().for_each(|(i, &s)| key[s] = shift + i as f32);
            }
        };
        place(ranks, &mut key);
        if !self.tree.groups.is_empty() {
            let groups = self.group_keys(&key);
            ranks.iter_mut().for_each(|rank| self.arrange(rank, &key, &groups));
        }
        let mut best = (self.count(ranks), ranks.clone());
        let mut idle = 0;
        // Large graphs have to do with less.
        let large = self.slots.len() > 1500;
        for sweep in 0..if large { 6 } else { 24 } {
            if best.0 == 0 || idle >= 6 {
                break;
            }
            place(ranks, &mut key);
            let downward = sweep % 2 == 0;
            let n = ranks.len();
            for r in 0..n {
                let r = if downward { r } else { n - 1 - r };
                let near = if downward { self.up } else { self.down };
                for &s in &ranks[r] {
                    if !near[s].is_empty() {
                        let sum: f32 = near[s].iter().map(|&t| key[t]).sum();
                        // Ties go the other way every second time.
                        let nudge = if sweep / 2 % 2 == 0 { 1e-3 } else { -1e-3 };
                        key[s] = sum / near[s].len() as f32 + key[s] * nudge;
                    }
                }
                if self.tree.groups.is_empty() {
                    ranks[r].sort_by(|&a, &b| key[a].total_cmp(&key[b]));
                }
            }
            if !self.tree.groups.is_empty() {
                let groups = self.group_keys(&key);
                ranks.iter_mut().for_each(|rank| self.arrange(rank, &key, &groups));
            }
            if !large {
                self.swap(ranks);
            }
            let count = self.count(ranks);
            if count < best.0 {
                best = (count, ranks.clone());
                idle = 0;
            } else {
                idle += 1;
            }
        }
        *ranks = best.1;
    }

    /// Swap neighbors in the same group where that undoes crossings.
    fn swap(&self, ranks: &mut [Vec<usize>]) {
        let mut pos = vec![0usize; self.slots.len()];
        ranks.iter().for_each(|rank| rank.iter().enumerate().for_each(|(i, &s)| pos[s] = i));
        let crossed = |pos: &[usize], a: &[usize], b: &[usize]| -> i64 {
            a.iter().map(|&x| b.iter().filter(|&&y| pos[y] < pos[x]).count() as i64).sum()
        };
        for _ in 0..4 {
            let mut better = false;
            for rank in ranks.iter_mut() {
                for i in 1..rank.len() {
                    let (a, b) = (rank[i - 1], rank[i]);
                    if self.slots[a].group != self.slots[b].group {
                        continue;
                    }
                    let now = crossed(&pos, &self.up[a], &self.up[b]) + crossed(&pos, &self.down[a], &self.down[b]);
                    let then = crossed(&pos, &self.up[b], &self.up[a]) + crossed(&pos, &self.down[b], &self.down[a]);
                    if then < now {
                        rank.swap(i - 1, i);
                        (pos[a], pos[b]) = (i, i - 1);
                        better = true;
                    }
                }
            }
            if !better {
                break;
            }
        }
    }
}

/// "`right` is at least `gap` to the right of `left`."
struct Apart {
    left: usize,
    right: usize,
    gap: f32,
}

/// The nearest positions to `x` that keep everything `apart` (sorted so that
/// what is left comes first): halfway between pushing all that is too close
/// to the right and pushing it to the left. Both are valid, so their middle
/// is, and it treats both sides alike.
fn settle(x: &mut [f32], apart: &[Apart], left: &mut Vec<f32>) {
    left.clear();
    left.extend_from_slice(x);
    for a in apart {
        x[a.right] = x[a.right].max(x[a.left] + a.gap);
    }
    for a in apart.iter().rev() {
        left[a.left] = left[a.left].min(left[a.right] - a.gap);
    }
    x.iter_mut().zip(left).for_each(|(x, left)| *x = (*x + *left) / 2.0);
}

/// Sort `apart` so that what pushes something comes after all that pushes
/// it. Drops what would go round in circles.
fn sorted(apart: Vec<Apart>, n: usize) -> Vec<Apart> {
    let mut out = vec![Vec::new(); n];
    let mut incoming = vec![0; n];
    for (i, a) in apart.iter().enumerate() {
        out[a.left].push(i);
        incoming[a.right] += 1;
    }
    let mut ready: Vec<usize> = (0..n).filter(|&v| incoming[v] == 0).collect();
    let mut order = Vec::with_capacity(apart.len());
    while let Some(v) = ready.pop() {
        for &i in &out[v] {
            order.push(i);
            let right = apart[i].right;
            incoming[right] -= 1;
            if incoming[right] == 0 {
                ready.push(right);
            }
        }
    }
    let mut apart: Vec<Option<Apart>> = apart.into_iter().map(Some).collect();
    order.into_iter().filter_map(|i| apart[i].take()).collect()
}

/// Give edges across several ranks as few bends as possible: as many of
/// their points as the room between their neighbors allows are put right
/// above each other.
fn straighten(
    x: &mut [f32],
    slots: &[Slot],
    paths: &[Vec<usize>],
    edges: &[Edge],
    ends: &[(usize, usize)],
    nodes: &[Node],
    apart: &[Apart],
) {
    let mut before = vec![Vec::new(); x.len()];
    let mut after = vec![Vec::new(); x.len()];
    for a in apart {
        before[a.right].push((a.left, a.gap));
        after[a.left].push((a.right, a.gap));
    }
    for (i, path) in paths.iter().enumerate().filter(|(_, path)| !path.is_empty()) {
        let (top, bottom) = ends[i];
        let mut points = path.clone();
        if top != edges[i].from {
            points.reverse();
        }
        points.insert(0, top);
        points.push(bottom);
        let mut at = 0;
        while at < points.len() {
            let (mut lo, mut hi) = (f32::MIN, f32::MAX);
            let (mut sum, mut count) = (0.0, 0.0f32);
            let mut end = at;
            for &s in &points[at..] {
                let (l, h) = if slots[s].node {
                    (x[s] - nodes[s].reach, x[s] + nodes[s].reach)
                } else {
                    (
                        before[s].iter().map(|&(t, gap)| x[t] + gap).fold(f32::MIN, f32::max),
                        after[s].iter().map(|&(t, gap)| x[t] - gap).fold(f32::MAX, f32::min),
                    )
                };
                let (l, h) = (lo.max(l), hi.min(h));
                if l > h {
                    break;
                }
                (lo, hi) = (l, h);
                (sum, count) = (sum + x[s], count + 1.0);
                end += 1;
            }
            if end == at {
                // (Its neighbors leave it no room at all; rounding.)
                at += 1;
                continue;
            }
            let to = (sum / count).max(lo).min(hi);
            points[at..end].iter().filter(|&&s| !slots[s].node).for_each(|&s| x[s] = to);
            at = end;
        }
    }
}

pub fn layout(nodes: &[Node], edges: &[Edge], groups: &[Group], gaps: &Gaps) -> Placed {
    let n = nodes.len();
    if n == 0 {
        return Placed::default();
    }
    let tree = Tree { groups };
    // With labels, every rank is split in two, so that there is a rank
    // between any two nodes for the labels to be in.
    let split = if edges.iter().any(|e| e.label.is_some()) { 2 } else { 1 };
    let ends = acyclic(n, edges);
    let arcs: Vec<Arc> = edges
        .iter()
        .zip(&ends)
        .filter(|(_, (from, to))| from != to)
        .map(|(e, &(from, to))| {
            let len = (e.len.max(1) * split) as i32;
            Arc { from, to, len, weight: if e.hidden { 0 } else { 1 } }
        })
        .collect();
    let mut ranks: Vec<usize> = rank(n, &arcs).into_iter().map(|r| r as usize).collect();
    // A node of a group that nothing is connected to goes where the group is.
    let mut linked = vec![false; n];
    arcs.iter().for_each(|a| (linked[a.from], linked[a.to]) = (true, true));
    for v in (0..n).filter(|&v| !linked[v]) {
        let mut top = None;
        for g in tree.up(nodes[v].group) {
            top = top.or((0..n).filter(|&u| linked[u] && tree.holds(g, nodes[u].group)).map(|u| ranks[u]).min());
        }
        ranks[v] = top.unwrap_or(ranks[v]);
    }
    let count = ranks.iter().max().map_or(1, |r| r + 1);

    // The ranks each group reaches over.
    let mut span = vec![(usize::MAX, 0); groups.len()];
    for v in 0..n {
        for g in tree.up(nodes[v].group) {
            span[g] = (span[g].0.min(ranks[v]), span[g].1.max(ranks[v]));
        }
    }

    // Places in the ranks: the nodes, then the points of the edges.
    let mut slots: Vec<Slot> = nodes
        .iter()
        .zip(&ranks)
        .map(|(v, &rank)| Slot { w: v.w, h: v.h, rank, group: v.group, node: true })
        .collect();
    let mut paths: Vec<Vec<usize>> = Vec::with_capacity(edges.len());
    let mut label_slots = vec![None; edges.len()];
    let mut links: Vec<(usize, usize)> = Vec::new();
    for (i, (e, &(from, to))) in edges.iter().zip(&ends).enumerate() {
        let mut path = Vec::new();
        let (top, bottom) = (ranks[from], ranks[to]);
        if !e.hidden && from != to && top < bottom {
            // It leaves the groups around `from` and then enters those
            // around `to`, each where the group ends or begins.
            let shared = tree.up(nodes[from].group).find(|&g| tree.holds(g, nodes[to].group));
            let around = |v: usize| tree.up(nodes[v].group).take_while(|&g| Some(g) != shared);
            let middle = (top + bottom) / 2;
            let mut last = from;
            for r in top + 1..bottom {
                let group = around(from)
                    .find(|&g| span[g].1 >= r)
                    .or_else(|| around(to).find(|&g| span[g].0 <= r))
                    .or(shared);
                let label = e.label.filter(|_| r == middle);
                if label.is_some() {
                    label_slots[i] = Some(slots.len());
                }
                let (w, h) = label.unwrap_or((0.0, 0.0));
                links.push((last, slots.len()));
                last = slots.len();
                path.push(last);
                slots.push(Slot { w, h, rank: r, group, node: false });
            }
            links.push((last, to));
        }
        if (from, to) != (e.from, e.to) {
            path.reverse();
        }
        paths.push(path);
    }
    // A group has something in every rank it reaches over.
    for (g, &(top, bottom)) in span.iter().enumerate().filter(|(_, s)| s.0 != usize::MAX) {
        for r in top..=bottom {
            if !slots.iter().any(|s| s.rank == r && tree.holds(g, s.group)) {
                slots.push(Slot { w: 0.0, h: 0.0, rank: r, group: Some(g), node: false });
            }
        }
    }

    let total = slots.len();
    let (mut up, mut down) = (vec![Vec::new(); total], vec![Vec::new(); total]);
    for &(from, to) in &links {
        down[from].push(to);
        up[to].push(from);
    }
    // The first order: as a walk along the edges meets the slots.
    let mut order: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut seen = vec![false; total];
    let mut by_rank: Vec<usize> = (0..total).collect();
    by_rank.sort_by_key(|&s| slots[s].rank);
    for start in by_rank {
        let mut stack = vec![start];
        while let Some(s) = stack.pop() {
            if !std::mem::replace(&mut seen[s], true) {
                order[slots[s].rank].push(s);
                stack.extend(down[s].iter().rev());
            }
        }
    }
    Order { slots: &slots, tree: Tree { groups }, up: &up, down: &down }.improve(&mut order);

    // What has to be apart: neighbors in a rank, and the borders of groups
    // (`total + 2 * g` the left one, `+ 1` the right one) from what is in
    // the group and from what is next to it.
    let border = |g: usize, right: bool| total + 2 * g + right as usize;
    let mut apart = Vec::new();
    for rank in &order {
        for (i, &s) in rank.iter().enumerate() {
            let half = slots[s].w / 2.0;
            // The groups that begin and end between it and the one before.
            let before = i.checked_sub(1).map(|i| rank[i]);
            let inner = |g: &usize, other: Option<usize>| other.is_none_or(|o| !tree.holds(*g, slots[o].group));
            let ending: Vec<usize> =
                before.map_or(Vec::new(), |b| tree.up(slots[b].group).filter(|g| inner(g, Some(s))).collect());
            let mut starting: Vec<usize> = tree.up(slots[s].group).filter(|g| inner(g, before)).collect();
            starting.reverse();
            let mut last = before.map(|b| (b, slots[b].w / 2.0));
            for g in ending {
                if let Some((left, reach)) = last {
                    apart.push(Apart { left, right: border(g, true), gap: reach + groups[g].pad[1] });
                }
                last = Some((border(g, true), 0.0));
            }
            let mut gap = match before {
                Some(b) if slots[b].node && slots[s].node => gaps.node,
                // Two groups, or a group and an edge that passes it.
                _ => gaps.edge,
            };
            for g in starting {
                if let Some((left, reach)) = last {
                    apart.push(Apart { left, right: border(g, false), gap: reach + gap });
                }
                last = Some((border(g, false), 0.0));
                gap = groups[g].pad[0];
            }
            if let Some((left, reach)) = last {
                apart.push(Apart { left, right: s, gap: reach + gap + half });
            }
            // The groups that end with the rank.
            if i + 1 == rank.len() {
                let mut last = (s, half);
                for g in tree.up(slots[s].group) {
                    apart.push(Apart { left: last.0, right: border(g, true), gap: last.1 + groups[g].pad[1] });
                    last = (border(g, true), 0.0);
                }
            }
        }
    }
    for (g, group) in groups.iter().enumerate() {
        apart.push(Apart { left: border(g, false), right: border(g, true), gap: group.min.0 });
    }
    let apart = sorted(apart, total + 2 * groups.len());

    let mut x = vec![0.0f32; total + 2 * groups.len()];
    let mut scratch = Vec::new();
    settle(&mut x, &apart, &mut scratch);
    // Inner groups before those around them.
    let mut inner_first: Vec<usize> = (0..groups.len()).filter(|&g| span[g].0 != usize::MAX).collect();
    inner_first.sort_by_key(|&g| std::cmp::Reverse(tree.up(Some(g)).count()));
    let pull = |s: usize, t: usize| match (slots[s].node, slots[t].node) {
        (true, true) => 1.0,
        (false, false) => 8.0,
        _ => 2.0,
    };
    let rounds = if total > 1500 { 24 } else { 60 };
    for round in 0..rounds {
        let ends = round + 8 >= rounds;
        let wish = |s: usize, x: &[f32], up_too: bool, down_too: bool| {
            let near = up[s].iter().filter(|_| up_too).chain(down[s].iter().filter(|_| down_too));
            let (sum, weight) = near.fold((0.0, 0.0), |(sum, weight), &t| {
                let w = pull(s, t);
                (sum + x[t] * w, weight + w)
            });
            if weight > 0.0 { sum / weight } else { x[s] }
        };
        let rows: Box<dyn Iterator<Item = &Vec<usize>>> =
            if round % 2 == 0 { Box::new(order.iter()) } else { Box::new(order.iter().rev()) };
        for rank in rows {
            for &s in rank {
                x[s] = wish(s, &x, ends || round % 2 == 0, ends || round % 2 == 1);
            }
        }
        // Borders close in on what is inside.
        for &g in &inner_first {
            x[border(g, false)] = f32::MAX;
            x[border(g, true)] = f32::MIN;
        }
        for (s, slot) in slots.iter().enumerate() {
            if let Some(g) = slot.group {
                let (l, r) = (border(g, false), border(g, true));
                x[l] = x[l].min(x[s] - slot.w / 2.0 - groups[g].pad[0]);
                x[r] = x[r].max(x[s] + slot.w / 2.0 + groups[g].pad[1]);
            }
        }
        for &g in &inner_first {
            let (l, r) = (border(g, false), border(g, true));
            let missing = (groups[g].min.0 - (x[r] - x[l])).max(0.0) / 2.0;
            (x[l], x[r]) = (x[l] - missing, x[r] + missing);
            if let Some(p) = groups[g].parent {
                let (pl, pr) = (border(p, false), border(p, true));
                x[pl] = x[pl].min(x[l] - groups[p].pad[0]);
                x[pr] = x[pr].max(x[r] + groups[p].pad[1]);
            }
        }
        settle(&mut x, &apart, &mut scratch);
    }

    straighten(&mut x, &slots, &paths, edges, &ends, nodes, &apart);

    // Rows: as high as the highest in them, with room between them for the
    // borders of the groups that end and begin there.
    let mut heights = vec![0.0f32; count];
    slots.iter().for_each(|s| heights[s.rank] = heights[s.rank].max(s.h));
    let nested = |g: usize, side: usize, edge: fn(&(usize, usize)) -> usize| -> f32 {
        let at = edge(&span[g]);
        tree.up(Some(g)).take_while(|&o| edge(&span[o]) == at).map(|o| groups[o].pad[side]).sum()
    };
    let (mut above, mut below) = (vec![0.0f32; count], vec![0.0f32; count]);
    for (g, s) in span.iter().enumerate().filter(|(_, s)| s.0 != usize::MAX) {
        above[s.0] = above[s.0].max(nested(g, 2, |s| s.0));
        below[s.1] = below[s.1].max(nested(g, 3, |s| s.1));
    }
    let step = gaps.rank / split as f32;
    let rows = |below: &[f32]| {
        let mut y = above[0];
        let mut bands = Vec::with_capacity(count);
        for r in 0..count {
            if r > 0 {
                let borders = below[r - 1] + above[r];
                // Borders use some of the gap, but keep clear of each other.
                y += step.max(borders + 0.35 * step).max(if borders > 0.0 { 0.8 * step + borders * 0.8 } else { 0.0 });
            }
            bands.push((y, y + heights[r]));
            y += heights[r];
        }
        bands
    };
    let mut bands = rows(&below);
    let boxes = |bands: &[(f32, f32)]| {
        let mut boxes = vec![[0.0, f32::MAX, 0.0, f32::MIN]; groups.len()];
        for &g in &inner_first {
            boxes[g][0] = x[border(g, false)];
            boxes[g][2] = x[border(g, true)];
        }
        for v in slots.iter() {
            if let Some(g) = v.group {
                let (top, bottom) = bands[v.rank];
                let middle = (top + bottom) / 2.0;
                boxes[g][1] = boxes[g][1].min(middle - v.h / 2.0 - groups[g].pad[2]);
                boxes[g][3] = boxes[g][3].max(middle + v.h / 2.0 + groups[g].pad[3]);
            }
        }
        for &g in &inner_first {
            if let Some(p) = groups[g].parent {
                boxes[p][1] = boxes[p][1].min(boxes[g][1] - groups[p].pad[2]);
                boxes[p][3] = boxes[p][3].max(boxes[g][3] + groups[p].pad[3]);
            }
        }
        boxes
    };
    let mut frames = boxes(&bands);
    // A group too low for its title (sideways diagrams) gets more room.
    let mut short = false;
    for (g, frame) in frames.iter().enumerate().filter(|(g, _)| span[*g].0 != usize::MAX) {
        let missing = groups[g].min.1 - (frame[3] - frame[1]);
        if missing > 0.0 {
            below[span[g].1] += missing;
            short = true;
        }
    }
    if short {
        bands = rows(&below);
        frames = boxes(&bands);
        for (g, frame) in frames.iter_mut().enumerate() {
            frame[3] = frame[3].max(frame[1] + groups[g].min.1);
        }
    }

    // Move everything to start at 0.
    let (mut min, mut max) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    let mut reach = |l: f32, t: f32, r: f32, b: f32| {
        min = (min.0.min(l), min.1.min(t));
        max = (max.0.max(r), max.1.max(b));
    };
    for (s, slot) in slots.iter().enumerate() {
        let (top, bottom) = bands[slot.rank];
        reach(x[s] - slot.w / 2.0, top, x[s] + slot.w / 2.0, bottom);
    }
    let kept = |g: usize| span[g].0 != usize::MAX;
    frames.iter().enumerate().filter(|(g, _)| kept(*g)).for_each(|(_, f)| reach(f[0], f[1], f[2], f[3]));
    let (dx, dy) = min;
    let bands: Vec<(f32, f32)> = bands.into_iter().map(|(t, b)| (t - dy, b - dy)).collect();
    let middle = |r: usize| (bands[r].0 + bands[r].1) / 2.0;
    // Between nodes an edge goes straight down; where a rank has only
    // labels it just passes its point, or nothing if no label is near.
    let mut has_node = vec![false; count];
    ranks.iter().for_each(|&r| has_node[r] = true);
    let route = |i: usize| -> Vec<(f32, f32, f32)> {
        let path = &paths[i];
        let mut route = Vec::with_capacity(path.len());
        for (k, &s) in path.iter().enumerate() {
            let r = slots[s].rank;
            if has_node[r] {
                route.push((x[s] - dx, bands[r].0, bands[r].1));
                continue;
            }
            let before = k.checked_sub(1).map_or(edges[i].from, |k| path[k]);
            let after = path.get(k + 1).copied().unwrap_or(edges[i].to);
            let (lo, hi) = (x[before].min(x[after]), x[before].max(x[after]));
            let near = |&t: &usize| slots[t].w > 0.0 && x[t] + slots[t].w > lo && x[t] - slots[t].w < hi;
            if label_slots[i] == Some(s) || order[r].iter().any(near) {
                route.push((x[s] - dx, middle(r), middle(r)));
            }
        }
        route
    };
    Placed {
        nodes: (0..n).map(|v| (x[v] - dx, middle(ranks[v]))).collect(),
        edges: (0..paths.len()).map(route).collect(),
        labels: label_slots.iter().map(|s| s.map(|s| (x[s] - dx, middle(slots[s].rank)))).collect(),
        groups: frames
            .iter()
            .enumerate()
            .map(|(g, f)| if kept(g) { [f[0] - dx, f[1] - dy, f[2] - dx, f[3] - dy] } else { [0.0; 4] })
            .collect(),
        ranks,
        bands,
        w: max.0 - dx,
        h: max.1 - dy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAPS: Gaps = Gaps { node: 20.0, edge: 10.0, rank: 40.0 };

    fn graph(n: usize, edges: &[(usize, usize)]) -> (Vec<Node>, Vec<Edge>) {
        let nodes = vec![Node { w: 60.0, h: 30.0, group: None, reach: 20.0 }; n];
        let edges = edges.iter().map(|&(from, to)| Edge { from, to, len: 1, ..Edge::default() }).collect();
        (nodes, edges)
    }

    /// Nothing may lie on anything else.
    fn check(nodes: &[Node], groups: &[Group], p: &Placed) {
        let frame = |v: usize| {
            let ((x, y), n) = (p.nodes[v], &nodes[v]);
            [x - n.w / 2.0, y - n.h / 2.0, x + n.w / 2.0, y + n.h / 2.0]
        };
        let overlap = |a: [f32; 4], b: [f32; 4]| {
            a[0] + 0.1 < b[2] && b[0] + 0.1 < a[2] && a[1] + 0.1 < b[3] && b[1] + 0.1 < a[3]
        };
        let inside = |a: [f32; 4], b: [f32; 4]| {
            a[0] > b[0] - 0.1 && a[1] > b[1] - 0.1 && a[2] < b[2] + 0.1 && a[3] < b[3] + 0.1
        };
        let tree = Tree { groups };
        for v in 0..nodes.len() {
            assert!(inside(frame(v), [0.0, 0.0, p.w, p.h]), "node {v} is off the page");
            for u in 0..v {
                assert!(!overlap(frame(u), frame(v)), "nodes {u} and {v}: {:?} {:?}", frame(u), frame(v));
            }
            for g in 0..groups.len() {
                match tree.holds(g, nodes[v].group) {
                    true => assert!(inside(frame(v), p.groups[g]), "node {v} sticks out of group {g}"),
                    false => assert!(!overlap(frame(v), p.groups[g]), "node {v} is on group {g}"),
                }
            }
        }
        for a in 0..groups.len() {
            for b in 0..a {
                if !tree.holds(a, Some(b)) && !tree.holds(b, Some(a)) {
                    assert!(!overlap(p.groups[a], p.groups[b]), "groups {a} and {b}: {:?}", p.groups);
                }
            }
        }
    }

    #[test]
    fn a_chain_is_straight_and_a_fork_even() {
        let (nodes, edges) = graph(3, &[(0, 1), (1, 2)]);
        let p = layout(&nodes, &edges, &[], &GAPS);
        assert_eq!(p.nodes, [(30.0, 15.0), (30.0, 85.0), (30.0, 155.0)]);
        let (nodes, edges) = graph(3, &[(0, 1), (0, 2)]);
        let p = layout(&nodes, &edges, &[], &GAPS);
        check(&nodes, &[], &p);
        assert!((p.nodes[0].0 - (p.nodes[1].0 + p.nodes[2].0) / 2.0).abs() < 0.5, "{:?}", p.nodes);
        assert!(p.nodes[1].0 < p.nodes[2].0);
    }

    #[test]
    fn ranks_are_as_close_as_they_can_be() {
        // A short branch that joins a long one starts right above the join.
        let (nodes, edges) = graph(6, &[(0, 1), (1, 2), (2, 3), (4, 5), (5, 3)]);
        assert_eq!(layout(&nodes, &edges, &[], &GAPS).ranks, [0, 1, 2, 3, 1, 2]);
    }

    #[test]
    fn cycles_loops_and_parts() {
        let (nodes, edges) = graph(5, &[(0, 1), (1, 2), (2, 0), (1, 1), (3, 4), (4, 3)]);
        let p = layout(&nodes, &edges, &[], &GAPS);
        check(&nodes, &[], &p);
        assert_eq!(p.ranks, [0, 1, 2, 0, 1]);
        // The edge back passes the middle rank.
        assert_eq!(p.edges[2].len(), 1);
    }

    #[test]
    fn untangles() {
        let (nodes, edges) = graph(6, &[(0, 5), (1, 4), (2, 3)]);
        let p = layout(&nodes, &edges, &[], &GAPS);
        for e in &edges {
            assert!((p.nodes[e.from].0 - p.nodes[e.to].0).abs() < 0.5, "{:?}", p.nodes);
        }
    }

    #[test]
    fn labels_have_room() {
        let (nodes, mut edges) = graph(3, &[(0, 1), (0, 2)]);
        edges.iter_mut().for_each(|e| e.label = Some((100.0, 12.0)));
        let p = layout(&nodes, &edges, &[], &GAPS);
        check(&nodes, &[], &p);
        let (a, b) = (p.labels[0].unwrap(), p.labels[1].unwrap());
        assert!(b.0 - a.0 >= 100.0 && a.1 > p.nodes[0].1 + 15.0 && a.1 < p.nodes[1].1 - 15.0);
    }

    #[test]
    fn random_graphs_with_groups_never_overlap() {
        let mut seed = 1u64;
        let mut random = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for _ in 0..300 {
            let n = 2 + random(24);
            let count = random(5);
            let groups: Vec<Group> = (0..count)
                .map(|g| Group {
                    parent: (g > 0 && random(3) == 0).then(|| random(g)),
                    pad: [8.0, 8.0, 20.0, 8.0],
                    min: (50.0, 0.0),
                })
                .collect();
            let nodes: Vec<Node> = (0..n)
                .map(|_| Node {
                    w: 20.0 + random(80) as f32,
                    h: 20.0 + random(30) as f32,
                    reach: 5.0,
                    group: (count > 0 && random(3) > 0).then(|| random(count.max(1))),
                })
                .collect();
            let edges: Vec<Edge> = (0..random(2 * n))
                .map(|_| Edge {
                    from: random(n),
                    to: random(n),
                    len: 1 + random(2),
                    label: (random(3) == 0).then_some((40.0, 12.0)),
                    hidden: random(9) == 0,
                })
                .collect();
            let p = layout(&nodes, &edges, &groups, &GAPS);
            check(&nodes, &groups, &p);
        }
    }
}
