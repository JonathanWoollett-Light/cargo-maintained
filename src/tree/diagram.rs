//! `--top-down`: each graph drawn as a tree diagram, its root at the top and
//! each package's dependencies spread out below it.
//!
//! A package is drawn in full once in a diagram, as its main node: where
//! it's closest to the root. Everywhere else a short link node stands for
//! it: its name and `→(a)`, where `(a)` labels the main node. With
//! `--split`, a package another graph draws is a link node to that graph,
//! `→[n]`. An edge whose requirement doesn't allow the dependency's latest
//! version is red, with the requirement and the latest version under the
//! node it leads to.
//!
//! Without `--full`, only the edges that hold a dependency back, or lead to
//! one that does, are drawn: `…` stands for the dependencies skipped between
//! two drawn ones, and `⋮` under a node for all of its dependencies.
//!
//! Siblings are packed as close as their subtrees' outlines allow, row by
//! row, and three or more dependencies without dependencies of their own
//! drawn are stacked in a column under one line.

use super::{BOLD, Edge, Graph, MUTED, OUTDATED, Split};
use anstyle::Style;
use cargo_metadata::PackageId;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write;

/// Columns between sibling subtrees.
const GAP: i64 = 2;
/// How many leaves a node needs for them to be stacked.
const STACK: usize = 3;

/// A run of text in one style.
type Span = (String, Style);

/// The leftmost and rightmost column a subtree uses in each of its rows,
/// relative to its node's centre.
type Contour = Vec<(i64, i64)>;

/// What a node of the diagram is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A package.
    Package,
    /// A package whose last line is a `⋮` for its dependencies, none of
    /// which are drawn.
    Collapsed,
    /// A `…` for skipped dependencies.
    Ellipsis,
    /// A stack of leaves, its lines starting at its centre rather than
    /// centred on it, hanging from its first column.
    Stack,
}

/// A node of the diagram, with its subtree laid out.
struct Node {
    lines: Vec<Vec<Span>>,
    /// Whether the edge into it holds the dependency back.
    outdated: bool,
    kind: Kind,
    children: Vec<Node>,
    /// Its centre's column relative to its parent's, once laid out.
    offset: i64,
}

impl Node {
    fn new(lines: Vec<Vec<Span>>) -> Self {
        Self {
            lines,
            outdated: false,
            kind: Kind::Package,
            children: Vec::new(),
            offset: 0,
        }
    }

    fn ellipsis() -> Self {
        Self {
            kind: Kind::Ellipsis,
            ..Self::new(vec![vec![("…".to_owned(), MUTED)]])
        }
    }

    /// Where `line` starts, relative to the centre.
    fn start(&self, line: &[Span]) -> i64 {
        if self.kind == Kind::Stack {
            0
        } else {
            -(width(line) / 2)
        }
    }

    /// Places the children, each as far left as the ones before allow, and
    /// returns the subtree's contour.
    fn layout(&mut self) -> Contour {
        let mut contour = self
            .lines
            .iter()
            .map(|line| {
                let start = self.start(line);
                (start, start + width(line).max(1) - 1)
            })
            .collect::<Contour>();
        if self.children.is_empty() {
            return contour;
        }

        let mut below: Contour = Vec::new();
        let mut positions: Vec<i64> = Vec::new();
        for child in &mut self.children {
            let outline = child.layout();
            let mut position = positions.last().map_or(0, |p| p + 1);
            for (row, &(left, _)) in outline.iter().enumerate() {
                if let Some(&(_, right)) = below.get(row) {
                    position = position.max(right + GAP + 1 - left);
                }
            }
            for (row, &(left, right)) in outline.iter().enumerate() {
                let (left, right) = (position + left, position + right);
                match below.get_mut(row) {
                    Some(used) => *used = (used.0.min(left), used.1.max(right)),
                    None => below.push((left, right)),
                }
            }
            positions.push(position);
        }
        let first = positions[0];
        let last = positions[positions.len() - 1];
        let middle = (first + last).div_euclid(2);
        for (child, position) in self.children.iter_mut().zip(&positions) {
            child.offset = position - middle;
        }
        // The line joining the children, then the lines down to them.
        contour.push(((first - middle).min(0), (last - middle).max(0)));
        contour.push((first - middle, last - middle));
        contour.extend(below.iter().map(|&(l, r)| (l - middle, r - middle)));
        contour
    }
}

fn width(line: &[Span]) -> i64 {
    line.iter()
        .map(|(text, _)| i64::try_from(text.chars().count()).unwrap_or(i64::MAX))
        .sum()
}

/// Stacks `children`'s leaves, if there are enough, in one column where the
/// first of them was.
fn stack(children: Vec<Node>) -> Vec<Node> {
    let leaves = children.iter().filter(|c| c.children.is_empty()).count();
    if leaves < STACK {
        return children;
    }
    // Each leaf as a line, then any more lines it has, in its edge's style;
    // one `⋮` for skipped dependencies with none drawn between them.
    let mut out = Vec::new();
    let mut entries: Vec<(Vec<Vec<Span>>, Style)> = Vec::new();
    let mut at = None;
    let mut after_ellipsis = false;
    for mut child in children {
        if !child.children.is_empty() {
            out.push(child);
            continue;
        }
        at.get_or_insert(out.len());
        if child.kind == Kind::Ellipsis {
            if !after_ellipsis {
                entries.push((vec![vec![("⋮".to_owned(), MUTED)]], MUTED));
            }
            after_ellipsis = true;
            continue;
        }
        after_ellipsis = false;
        let collapsed = child.kind == Kind::Collapsed;
        if collapsed {
            child.lines.pop();
        }
        let mut first = child.lines[0].clone();
        if let Some(second) = child.lines.get(1) {
            first.push((" ".to_owned(), Style::new()));
            first.extend(second.iter().cloned());
        }
        if collapsed {
            first.push((" …".to_owned(), MUTED));
        }
        let mut lines = vec![first];
        lines.extend(child.lines.into_iter().skip(2));
        entries.push((lines, if child.outdated { OUTDATED } else { MUTED }));
    }
    let count = entries.len();
    let mut lines = Vec::new();
    for (i, (entry, style)) in entries.into_iter().enumerate() {
        let last = i + 1 == count;
        for (j, line) in entry.into_iter().enumerate() {
            let prefix = match (j, last) {
                (0, false) => "├ ",
                (0, true) => "└ ",
                (_, false) => "│ ",
                (_, true) => "  ",
            };
            let mut out = vec![(prefix.to_owned(), style)];
            out.extend(line);
            lines.push(out);
        }
    }
    let column = Node {
        kind: Kind::Stack,
        ..Node::new(lines)
    };
    out.insert(at.unwrap_or(0), column);
    out
}

/// A grid of styled characters.
struct Canvas {
    rows: Vec<Vec<(char, Style)>>,
}

impl Canvas {
    fn put(&mut self, x: i64, y: usize, c: char, style: Style) {
        let Ok(x) = usize::try_from(x) else {
            return;
        };
        let row = &mut self.rows[y];
        if row.len() <= x {
            row.resize(x + 1, (' ', Style::new()));
        }
        row[x] = (c, style);
    }

    /// Draws `node`'s subtree, its centre at column `centre` and its top at
    /// row `top`.
    fn draw(&mut self, node: &Node, centre: i64, top: usize) {
        for (i, line) in node.lines.iter().enumerate() {
            let mut x = centre + node.start(line);
            for (text, style) in line {
                for c in text.chars() {
                    self.put(x, top + i, c, *style);
                    x += 1;
                }
            }
        }
        if node.children.is_empty() {
            return;
        }
        let bus = top + node.lines.len();
        let columns = node
            .children
            .iter()
            .map(|c| centre + c.offset)
            .collect::<Vec<_>>();
        let low = columns[0].min(centre);
        let high = columns[columns.len() - 1].max(centre);
        for x in low..=high {
            let child = columns.iter().position(|&c| c == x);
            let c = junction((x == centre, child.is_some(), x > low, x < high));
            let style = match child {
                Some(i) if node.children[i].outdated => OUTDATED,
                _ => MUTED,
            };
            self.put(x, bus, c, style);
        }
        for (child, &x) in node.children.iter().zip(&columns) {
            let style = if child.outdated { OUTDATED } else { MUTED };
            self.put(x, bus + 1, '│', style);
            self.draw(child, x, bus + 2);
        }
    }

    fn lines(&self) -> impl Iterator<Item = String> {
        self.rows.iter().map(|row| {
            let mut line = String::new();
            let mut current = Style::new();
            let end = row
                .iter()
                .rposition(|(c, _)| *c != ' ')
                .map_or(0, |i| i + 1);
            for &(c, style) in &row[..end] {
                if style != current {
                    let _ = write!(line, "{current:#}{style}");
                    current = style;
                }
                line.push(c);
            }
            let _ = write!(line, "{current:#}");
            line
        })
    }
}

/// Lays out and draws `root`, returning the canvas and its width.
fn draw(mut root: Node) -> (Canvas, usize) {
    let contour = root.layout();
    let left = contour.iter().map(|&(l, _)| l).min().unwrap_or(0);
    let right = contour.iter().map(|&(_, r)| r).max().unwrap_or(0);
    let mut canvas = Canvas {
        rows: vec![Vec::new(); contour.len()],
    };
    canvas.draw(&root, -left, 0);
    (canvas, usize::try_from(right - left + 1).unwrap_or(0))
}

/// The box-drawing character joining the lines that leave a cell.
fn junction(up_down_left_right: (bool, bool, bool, bool)) -> char {
    match up_down_left_right {
        (true, true, true, true) => '┼',
        (true, true, true, false) => '┤',
        (true, true, false, true) => '├',
        (true, true, false, false) => '│',
        (true, false, true, true) => '┴',
        (true, false, true, false) => '┘',
        (true, false, false, true) => '└',
        (false, true, true, true) => '┬',
        (false, true, true, false) => '┐',
        (false, true, false, true) => '┌',
        _ => '─',
    }
}

/// `n` as a label: a, b, …, z, aa, ab, ….
fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'a' + u8::try_from(n % 26).unwrap_or(0));
        n /= 26;
        if n == 0 {
            break;
        }
        n -= 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// A version without its build metadata, which doesn't order versions.
fn short(version: &str) -> &str {
    version.split('+').next().unwrap_or(version)
}

/// How a diagram draws each package it reaches.
struct Plan<'g, 'a> {
    graph: &'g Graph<'a>,
    split: &'g Split<'a>,
    /// The diagram's graph, in `split`.
    index: usize,
    /// For each package drawn in full, the package it's drawn under.
    parents: HashMap<&'a PackageId, Option<&'a PackageId>>,
    /// The labels of main nodes that link nodes stand for.
    labels: HashMap<&'a PackageId, String>,
}

impl<'g, 'a> Plan<'g, 'a> {
    fn new(graph: &'g Graph<'a>, split: &'g Split<'a>, index: usize) -> Self {
        let root = split.graphs[index];
        let mut plan = Self {
            graph,
            split,
            index,
            parents: HashMap::from([(root, None)]),
            labels: HashMap::new(),
        };
        // Breadth first, so each package is drawn in full where it's
        // closest to the root.
        let mut order = vec![root];
        let mut queue = VecDeque::from([root]);
        while let Some(id) = queue.pop_front() {
            for edge in graph.out(id) {
                let child = &edge.dependency.id;
                if plan.elsewhere(child).is_none() && !plan.parents.contains_key(child) {
                    plan.parents.insert(child, Some(id));
                    order.push(child);
                    queue.push_back(child);
                }
            }
        }
        // Label the packages that link nodes stand for, top down.
        let linked = order
            .iter()
            .flat_map(|&id| plan.shown(id).map(move |e| (id, &e.dependency.id)))
            .filter(|&(id, child)| {
                plan.elsewhere(child).is_none() && plan.parents[child] != Some(id)
            })
            .map(|(_, child)| child)
            .collect::<HashSet<_>>();
        for id in order.into_iter().filter(|id| linked.contains(id)) {
            let label = letters(plan.labels.len());
            plan.labels.insert(id, label);
        }
        plan
    }

    /// The edges out of `id` the diagram draws.
    fn shown<'s>(
        &'s self,
        id: &'s PackageId,
    ) -> impl Iterator<Item = &'g Edge<'a>> + use<'g, 'a, 's> {
        self.graph.out(id)
    }

    /// The graph that draws `id`, if it's another.
    fn elsewhere(&self, id: &PackageId) -> Option<usize> {
        self.split
            .owners
            .get(id)
            .copied()
            .filter(|&j| j != self.index)
    }

    /// The node for `id`, reached by `edge`, and its subtree.
    fn node(&self, id: &'a PackageId, parent: Option<&'a PackageId>, edge: Option<&Edge>) -> Node {
        let package = self.graph.packages[id];
        let elsewhere = self.elsewhere(id);
        let main = elsewhere.is_none() && self.parents.get(id) == Some(&parent);

        let outdated = edge.and_then(|e| e.outdated.as_ref());
        let name_style = if outdated.is_some() {
            OUTDATED
        } else if parent.is_none() {
            BOLD
        } else {
            Style::new()
        };
        let mut lines = vec![vec![(package.name.to_string(), name_style)]];
        let mut second = Vec::new();
        if let Some(graph) = elsewhere {
            second.push((format!("→[{}]", graph + 1), BOLD));
        } else if main {
            let style = if outdated.is_some() { OUTDATED } else { MUTED };
            second.push((format!("v{}", package.version), style));
            if let Some(label) = self.labels.get(id) {
                second.push((format!(" ({label})"), BOLD));
            }
        } else {
            second.push((format!("→({})", self.labels[id]), BOLD));
        }
        if let Some(kind) = edge.and_then(|e| e.kind) {
            second.push((format!(" {kind}"), MUTED));
        }
        lines.push(second);
        if let Some((requirement, latest)) = outdated {
            let text = format!("{} < {}", short(requirement), short(latest));
            lines.push(vec![(text, OUTDATED)]);
        }

        let mut children = Vec::new();
        let mut kind = Kind::Package;
        if main && self.graph.collapsed(id) {
            lines.push(vec![("⋮".to_owned(), MUTED)]);
            kind = Kind::Collapsed;
        } else if main {
            let all = self.graph.edges.get(id).map_or(0, Vec::len);
            let mut skipped = 0;
            for edge in self.graph.edges.get(id).into_iter().flatten() {
                if self.graph.shows(edge) {
                    if skipped > 0 {
                        children.push(Node::ellipsis());
                        skipped = 0;
                    }
                    children.push(self.node(&edge.dependency.id, Some(id), Some(edge)));
                } else {
                    skipped += 1;
                }
            }
            if skipped == all && all > 0 {
                lines.push(vec![("⋮".to_owned(), MUTED)]);
                kind = Kind::Collapsed;
            } else if skipped > 0 {
                children.push(Node::ellipsis());
            }
        }
        Node {
            outdated: outdated.is_some(),
            kind,
            children: stack(children),
            ..Node::new(lines)
        }
    }
}

/// Graph `index` of `split` drawn as a diagram: its lines and their width.
pub fn render(graph: &Graph, split: &Split, index: usize) -> (Vec<String>, usize) {
    let plan = Plan::new(graph, split, index);
    let root = plan.node(split.graphs[index], None, None);
    let (canvas, width) = draw(root);
    (canvas.lines().collect(), width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_count_like_columns() {
        let labels = [0, 1, 25, 26, 27, 701, 702].map(letters);
        assert_eq!(labels, ["a", "b", "z", "aa", "ab", "zz", "aaa"]);
    }

    fn leaf(text: &str) -> Node {
        Node::new(vec![vec![(text.to_owned(), Style::new())]])
    }

    fn with(mut node: Node, children: Vec<Node>) -> Node {
        node.children = stack(children);
        node
    }

    /// Draws `root` without styles.
    fn plain(root: Node) -> String {
        let (canvas, _) = draw(root);
        canvas
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|(c, _)| c)
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn draws_a_tree_top_down() {
        let six = with(leaf("6"), vec![leaf("5"), leaf("11")]);
        let seven = with(leaf("7"), vec![leaf("2"), six]);
        let nine = with(leaf("9"), vec![leaf("9")]);
        let one = with(leaf("1"), vec![seven, nine]);
        assert_eq!(
            plain(one),
            [
                "   1",
                " ┌─┴──┐",
                " │    │",
                " 7    9",
                "┌┴─┐  │",
                "│  │  │",
                "2  6  9",
                " ┌─┴─┐",
                " │   │",
                " 5  11",
            ]
            .join("\n")
        );
    }

    #[test]
    fn a_wide_label_moves_its_children_right() {
        let root = with(leaf("a-long-name"), vec![leaf("x")]);
        assert_eq!(
            plain(root),
            ["a-long-name", "     │", "     │", "     x"].join("\n")
        );
    }

    #[test]
    fn stacks_leaves() {
        let root = with(
            leaf("root"),
            vec![leaf("a"), Node::ellipsis(), Node::ellipsis(), leaf("c")],
        );
        assert_eq!(
            plain(root),
            ["root", "  │", "  │", "  ├ a", "  ├ ⋮", "  └ c"].join("\n")
        );
    }
}
