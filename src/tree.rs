//! The default output: the resolved dependency graph, drawn as a tree like `cargo
//! tree`'s, with the requirements that hold a dependency back in red.
//!
//! A node is a package at the version Cargo resolved, so a crate resolved at
//! two versions is two nodes. An edge is a package's requirement on another:
//! it's red when it doesn't allow the dependency's latest version.
//!
//! Without `--full`, only the edges that hold a dependency back, or lead to
//! one that does, are drawn: see [`Graph::shows`].

mod diagram;

use crate::CrateVersions;
use anstream::println;
use anstyle::{AnsiColor, Style};
use cargo_metadata::semver::Version;
use cargo_metadata::{DependencyKind, Metadata, Package, PackageId};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;

const OUTDATED: Style = AnsiColor::Red.on_default().bold();
const MUTED: Style = Style::new().dimmed();
const BOLD: Style = Style::new().bold();

/// An edge of the graph: a package's requirement on another.
struct Edge<'a> {
    dependency: &'a Package,
    /// The requirement, when it doesn't allow the dependency's latest
    /// version, and that version.
    outdated: Option<(String, String)>,
    /// `[dev]` or `[build]` when the edge is only of that kind.
    kind: Option<&'static str>,
}

/// The dependency graph of `metadata`'s workspace.
pub struct Graph<'a> {
    packages: HashMap<&'a PackageId, &'a Package>,
    edges: HashMap<&'a PackageId, Vec<Edge<'a>>>,
    roots: Vec<&'a PackageId>,
    /// The packages a requirement that holds a dependency back can be
    /// reached from, its own package included.
    problems: HashSet<&'a PackageId>,
    /// Whether to draw every edge, not only the ones to `problems`.
    full: bool,
    /// Whether the graph is split, so the dependencies of a package not in
    /// `problems` aren't drawn, even with `full`.
    split: bool,
}

impl<'a> Graph<'a> {
    /// The graph Cargo resolved, with each edge checked against the latest
    /// versions in `crates`.
    pub fn new(
        metadata: &'a Metadata,
        crates: &HashMap<String, Option<CrateVersions>>,
        full: bool,
        split: bool,
    ) -> Self {
        let packages = metadata
            .packages
            .iter()
            .map(|p| (&p.id, p))
            .collect::<HashMap<_, _>>();
        let mut edges = HashMap::new();
        for node in metadata.resolve.iter().flat_map(|r| &r.nodes) {
            let Some(dependent) = packages.get(&node.id) else {
                continue;
            };
            let mut out = node
                .deps
                .iter()
                .filter_map(|dep| {
                    let dependency = *packages.get(&dep.pkg)?;
                    let kinds = dep.dep_kinds.iter().map(|k| k.kind).collect::<HashSet<_>>();
                    Some(Edge {
                        dependency,
                        outdated: outdated(dependent, dependency, &kinds, crates),
                        kind: label(&kinds),
                    })
                })
                .collect::<Vec<_>>();
            out.sort_by(|a, b| {
                (a.dependency.name.as_str(), &a.dependency.version)
                    .cmp(&(b.dependency.name.as_str(), &b.dependency.version))
            });
            edges.insert(&node.id, out);
        }
        let mut roots = metadata.workspace_members.iter().collect::<Vec<_>>();
        roots.sort_by_key(|id| packages.get(id).map(|p| (p.name.as_str(), &p.version)));

        // Up from each package with a requirement that holds a dependency
        // back, to everything that depends on it.
        let mut parents: HashMap<&PackageId, Vec<&PackageId>> = HashMap::new();
        for (&id, out) in &edges {
            for edge in out {
                parents.entry(&edge.dependency.id).or_default().push(id);
            }
        }
        let mut stack = edges
            .iter()
            .filter(|(_, out)| out.iter().any(|e| e.outdated.is_some()))
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();
        let mut problems = stack.iter().copied().collect::<HashSet<_>>();
        while let Some(id) = stack.pop() {
            for &parent in parents.get(id).into_iter().flatten() {
                if problems.insert(parent) {
                    stack.push(parent);
                }
            }
        }
        Self {
            packages,
            edges,
            roots,
            problems,
            full,
            split,
        }
    }

    /// Whether to draw `edge`: with `--full`, or when it holds its
    /// dependency back or leads to one that does.
    fn shows(&self, edge: &Edge) -> bool {
        self.full || edge.outdated.is_some() || self.problems.contains(&edge.dependency.id)
    }

    /// The edges out of `id` that are drawn.
    fn out(&self, id: &PackageId) -> impl Iterator<Item = &Edge<'a>> {
        self.edges
            .get(id)
            .into_iter()
            .flatten()
            .filter(move |e| self.opens(id) && self.shows(e))
    }

    /// Whether `id`'s dependencies may be drawn: split, not when it can't
    /// reach a requirement that holds a dependency back.
    fn opens(&self, id: &PackageId) -> bool {
        !self.split || self.problems.contains(id)
    }

    /// Whether `id` has dependencies that are drawn.
    fn expands(&self, id: &PackageId) -> bool {
        self.out(id).next().is_some()
    }

    /// Whether `id` has dependencies, none of which are drawn.
    fn collapsed(&self, id: &PackageId) -> bool {
        self.has_children(id) && self.out(id).next().is_none()
    }

    /// Prints the graph, then how many of its requirements are red. With
    /// `split`, as a graph per workspace member and per direct dependency of
    /// one: see [`Split`]. With `top_down`, each graph as a diagram: see
    /// [`diagram`].
    pub fn print(&self, top_down: bool, line_length: usize) {
        let split = self.split;
        // Split, then split the biggest dependency each graph wider than the
        // line length draws in full into a graph of its own, until they all
        // fit or none can be split.
        let split = if split {
            let mut extra = Vec::new();
            loop {
                let split = Split::new(self, &extra);
                let mut more = Vec::new();
                for i in (0..split.graphs.len()).filter(|&i| self.printed(&split, i)) {
                    let (_, width) = self.render(&split, i, top_down, &mut HashSet::new());
                    if width > line_length {
                        more.extend(split.splittable(self, i));
                    }
                }
                if more.is_empty() {
                    break split;
                }
                extra.extend(more);
            }
        } else {
            Split::whole(self)
        };

        let mut seen = HashSet::new();
        let mut widest = 0;
        let mut first = true;
        for (i, root) in split.graphs.iter().enumerate() {
            if !self.printed(&split, i) {
                continue;
            }
            if !std::mem::take(&mut first) {
                println!();
            }
            let Some(package) = self.packages.get(root) else {
                continue;
            };
            let mut header = if top_down {
                String::new()
            } else {
                format!(" {} v{}", package.name, package.version)
            };
            if split.numbered {
                header = format!("{BOLD}[{}]{BOLD:#}{header}", i + 1);
                let mut from = split.inbound[i]
                    .iter()
                    .filter(|&&j| self.printed(&split, j))
                    .map(|j| format!("[{}]", j + 1))
                    .peekable();
                if from.peek().is_some() {
                    let _ = write!(
                        header,
                        " {MUTED}← {}{MUTED:#}",
                        from.collect::<Vec<_>>().join(" ")
                    );
                }
            }
            if !top_down && self.collapsed(root) {
                let _ = write!(header, " {MUTED}…{MUTED:#}");
            }
            let header = header.trim_start();
            if !header.is_empty() {
                println!("{header}");
            }
            let (lines, width) = self.render(&split, i, top_down, &mut seen);
            widest = widest.max(width);
            for line in lines {
                println!("{line}");
            }
        }

        let all = self.edges.values().flatten();
        let outdated = all.clone().filter(|e| e.outdated.is_some()).count();
        println!();
        if outdated == 0 {
            println!(
                "None of the {} requirements hold a dependency back.",
                all.count()
            );
        } else {
            println!(
                "{OUTDATED}{outdated}{OUTDATED:#} of the {} requirements hold a dependency back.",
                all.count()
            );
        }

        if widest > line_length {
            let hint = if split.numbered {
                ", and can't be split further"
            } else {
                ": try --split"
            };
            eprintln!(
                "The widest graph is {widest} columns, more than the line length of {line_length}{hint}."
            );
        }
    }

    /// Whether graph `i` of `split` is printed: not if it has nothing to
    /// draw but its root, unless it's a workspace member's.
    fn printed(&self, split: &Split, i: usize) -> bool {
        i < self.roots.len() || self.problems.contains(split.graphs[i])
    }

    /// Graph `i` of `split`'s lines, below its header, and their width.
    fn render(
        &self,
        split: &Split<'a>,
        i: usize,
        top_down: bool,
        seen: &mut HashSet<&'a PackageId>,
    ) -> (Vec<String>, usize) {
        if top_down {
            return diagram::render(self, split, i);
        }
        let mut lines = Vec::new();
        self.tree_lines(split.graphs[i], "", seen, split, i, &mut lines);
        let width = lines
            .iter()
            .map(|line| {
                anstream::adapter::strip_str(line)
                    .to_string()
                    .chars()
                    .count()
            })
            .max()
            .unwrap_or(0);
        (lines, width)
    }

    /// The lines of the edges out of `id`, in graph `graph`, below a line indented
    /// by `prefix`. A dependency whose own dependencies another graph draws
    /// links to it; one this graph has already drawn is marked `(*)`.
    /// Without `--full`, a run of edges that aren't drawn is `⋮ (n more)`,
    /// and a dependency none of whose edges are drawn ends in `…`.
    fn tree_lines(
        &self,
        id: &'a PackageId,
        prefix: &str,
        seen: &mut HashSet<&'a PackageId>,
        split: &Split<'a>,
        graph: usize,
        lines: &mut Vec<String>,
    ) {
        if !seen.insert(id) {
            return;
        }
        if self.collapsed(id) {
            return;
        }
        // The edges to draw, with how many were skipped in runs between.
        let mut items = Vec::new();
        let mut skipped = 0;
        for edge in self.edges.get(id).into_iter().flatten() {
            if self.shows(edge) {
                if skipped > 0 {
                    items.push(Err(std::mem::take(&mut skipped)));
                }
                items.push(Ok(edge));
            } else {
                skipped += 1;
            }
        }
        if skipped > 0 {
            items.push(Err(skipped));
        }
        for (i, item) in items.iter().enumerate() {
            let last = i + 1 == items.len();
            let branch = if last { "└── " } else { "├── " };
            let edge = match item {
                Ok(edge) => edge,
                Err(skipped) => {
                    lines.push(format!(
                        "{MUTED}{prefix}{branch}⋮ ({skipped} more){MUTED:#}"
                    ));
                    continue;
                }
            };
            let dependency = edge.dependency;
            let elsewhere = split.owners.get(&dependency.id).filter(|&&j| j != graph);
            let repeated = elsewhere.is_none()
                && seen.contains(&dependency.id)
                && self.expands(&dependency.id);
            let (style, name) = if edge.outdated.is_some() {
                (OUTDATED, OUTDATED)
            } else {
                (MUTED, Style::new())
            };

            let mut line = format!(
                "{MUTED}{prefix}{MUTED:#}{style}{branch}{style:#}{name}{} v{}{name:#}",
                dependency.name, dependency.version
            );
            if let Some(kind) = edge.kind {
                let _ = write!(line, " {MUTED}{kind}{MUTED:#}");
            }
            if let Some((requirement, latest)) = &edge.outdated {
                let _ = write!(
                    line,
                    " {OUTDATED}(requires {requirement}, latest {latest}){OUTDATED:#}"
                );
            }
            if let Some(j) = elsewhere {
                let _ = write!(line, " {BOLD}→ [{}]{BOLD:#}", j + 1);
            } else if repeated {
                let _ = write!(line, " {MUTED}(*){MUTED:#}");
            } else if self.collapsed(&dependency.id) {
                let _ = write!(line, " {MUTED}…{MUTED:#}");
            }
            lines.push(line);

            if elsewhere.is_none() && !repeated {
                let prefix = format!("{prefix}{}", if last { "    " } else { "│   " });
                self.tree_lines(&dependency.id, &prefix, seen, split, graph, lines);
            }
        }
    }

    /// For each package with dependencies of its own that isn't one of
    /// `roots`, the roots that reach it without going through another root.
    fn reach(
        &self,
        roots: &HashSet<&'a PackageId>,
    ) -> HashMap<&'a PackageId, HashSet<&'a PackageId>> {
        let mut reach: HashMap<_, HashSet<_>> = HashMap::new();
        for &root in roots {
            let mut seen = HashSet::new();
            let mut stack = vec![root];
            while let Some(id) = stack.pop() {
                for edge in self.out(id) {
                    let child = &edge.dependency.id;
                    if roots.contains(child) || !self.expands(child) || !seen.insert(child) {
                        continue;
                    }
                    reach.entry(child).or_default().insert(root);
                    stack.push(child);
                }
            }
        }
        reach
    }

    /// What packages are listed by: name, then version.
    fn key(&self, id: &PackageId) -> Option<(&str, &Version)> {
        self.packages.get(id).map(|p| (p.name.as_str(), &p.version))
    }

    /// Sorts `ids` by [`Self::key`], without repeats.
    fn sort(&self, ids: &mut Vec<&'a PackageId>) {
        ids.sort_by(|a, b| self.key(a).cmp(&self.key(b)));
        ids.dedup();
    }

    fn has_children(&self, id: &PackageId) -> bool {
        self.edges.get(id).is_some_and(|e| !e.is_empty())
    }
}

/// `dependent`'s requirement on `dependency` (of one of `kinds`), and the
/// dependency's latest version, when the requirement doesn't allow it.
fn outdated(
    dependent: &Package,
    dependency: &Package,
    kinds: &HashSet<DependencyKind>,
    crates: &HashMap<String, Option<CrateVersions>>,
) -> Option<(String, String)> {
    let latest = &crates
        .get(dependency.name.as_str())?
        .as_ref()?
        .latest()
        .version;
    // The requirements in the dependent's manifest that Cargo could have
    // resolved to this version: a crate can require another more than once,
    // e.g. per platform, or as a normal and a dev dependency.
    let requirements = dependent
        .dependencies
        .iter()
        .filter(|d| d.name == dependency.name.as_str())
        .filter(|d| kinds.contains(&d.kind))
        .filter(|d| d.req.matches(&dependency.version))
        .map(|d| &d.req)
        .collect::<Vec<_>>();
    let behind = requirements.iter().find(|req| !req.matches(latest))?;
    Some((behind.to_string(), latest.to_string()))
}

/// `[dev]` or `[build]` for an edge that is only that kind.
fn label(kinds: &HashSet<DependencyKind>) -> Option<&'static str> {
    if kinds.contains(&DependencyKind::Normal) || kinds.len() != 1 {
        return None;
    }
    match kinds.iter().next()? {
        DependencyKind::Development => Some("[dev]"),
        DependencyKind::Build => Some("[build]"),
        _ => None,
    }
}

/// The graphs the tree prints, and which of them draws each package's
/// dependencies.
///
/// Whole, there's a graph per workspace member, which draws everything
/// below it. Split, the members' graphs show only their direct
/// dependencies, each direct dependency with dependencies of its own gets a
/// graph, and so does each package more than one of those graphs would
/// otherwise reach (unless only through another such package). So each
/// package's dependencies are drawn in one graph, and the others link to it
/// (`→ [n]`). Each graph lists the graphs that link to it (`← [n]`).
struct Split<'a> {
    /// The root of each graph.
    graphs: Vec<&'a PackageId>,
    /// The graph that draws each package's dependencies; empty when whole.
    owners: HashMap<&'a PackageId, usize>,
    /// The graphs that link to each graph.
    inbound: Vec<BTreeSet<usize>>,
    /// Whether the graphs are numbered, for links.
    numbered: bool,
}

impl<'a> Split<'a> {
    /// The package to give a graph of its own to make graph `i` smaller:
    /// of those it draws in full right under its root, the one with the
    /// most packages it draws below it.
    fn splittable(&self, graph: &Graph<'a>, i: usize) -> Option<&'a PackageId> {
        let size = |start: &'a PackageId| {
            let mut seen = HashSet::from([start]);
            let mut stack = vec![start];
            while let Some(id) = stack.pop() {
                for edge in graph.out(id) {
                    let child = &edge.dependency.id;
                    if self.owners.get(child).is_none_or(|&j| j == i) && seen.insert(child) {
                        stack.push(child);
                    }
                }
            }
            seen.len()
        };
        graph
            .out(self.graphs[i])
            .map(|e| &e.dependency.id)
            .filter(|id| self.owners.get(id) == Some(&i) && graph.expands(id))
            .max_by_key(|&id| (size(id), std::cmp::Reverse(graph.key(id))))
    }

    fn whole(graph: &Graph<'a>) -> Self {
        Self {
            graphs: graph.roots.clone(),
            owners: HashMap::new(),
            inbound: vec![BTreeSet::new(); graph.roots.len()],
            numbered: false,
        }
    }

    /// The split graphs, with a graph for each of `extra` too.
    fn new(graph: &Graph<'a>, extra: &[&'a PackageId]) -> Self {
        let members = graph.roots.iter().copied().collect::<HashSet<_>>();
        let mut direct = graph
            .roots
            .iter()
            .flat_map(|root| graph.out(root))
            .map(|edge| &edge.dependency.id)
            .chain(extra.iter().copied())
            .filter(|&id| !members.contains(id) && graph.expands(id))
            .collect::<Vec<_>>();
        graph.sort(&mut direct);

        // Packages (with dependencies) that depend on each one.
        let mut parents: HashMap<&PackageId, HashSet<&PackageId>> = HashMap::new();
        for &id in graph.edges.keys() {
            for edge in graph.out(id) {
                parents.entry(&edge.dependency.id).or_default().insert(id);
            }
        }

        // Give a graph to each package more than one graph reaches, top
        // down: one reached only through another such package may be
        // reached by one graph once that one has its own.
        let mut shared = Vec::new();
        loop {
            let roots = graph
                .roots
                .iter()
                .chain(&direct)
                .chain(&shared)
                .copied()
                .collect::<HashSet<_>>();
            let reach = graph.reach(&roots);
            let candidates = reach
                .iter()
                .filter(|(_, from)| from.len() > 1)
                .map(|(&id, _)| id)
                .collect::<HashSet<_>>();
            let mut top = candidates
                .iter()
                .copied()
                .filter(|id| {
                    parents
                        .get(id)
                        .is_none_or(|p| p.iter().all(|parent| !candidates.contains(parent)))
                })
                .collect::<Vec<_>>();
            if top.is_empty() {
                // Only in a cycle of them (through dev-dependencies): break
                // it anywhere.
                top.extend(candidates.iter().copied().min_by_key(|id| graph.key(id)));
            }
            if top.is_empty() {
                break;
            }
            shared.extend(top);
        }
        // Numbered in the order their links are first reached.
        let roots = direct.into_iter().chain(shared).collect::<HashSet<_>>();
        let mut graphs = graph.roots.clone();
        let mut seen = graphs.iter().copied().collect::<HashSet<_>>();
        let mut stack = graph.roots.iter().rev().copied().collect::<Vec<_>>();
        while let Some(id) = stack.pop() {
            let children = graph.out(id).map(|e| &e.dependency.id).collect::<Vec<_>>();
            for &child in children.iter().rev() {
                if seen.insert(child) {
                    stack.push(child);
                }
            }
            if roots.contains(id) {
                graphs.push(id);
            }
        }
        let mut rest = roots
            .into_iter()
            .filter(|id| !graphs.contains(id))
            .collect::<Vec<_>>();
        graph.sort(&mut rest);
        graphs.extend(rest);
        let index = graphs
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect::<HashMap<_, _>>();
        let roots = index.keys().copied().collect::<HashSet<_>>();
        let mut owners = index.clone();
        let mut inbound = vec![BTreeSet::new(); graphs.len()];
        for (id, from) in graph.reach(&roots) {
            // `from` has one graph, but for the cycles above.
            if let Some(first) = from.iter().map(|r| index[r]).min() {
                owners.insert(id, first);
            }
        }
        for &id in graph.edges.keys() {
            let Some(&from) = owners.get(id) else {
                continue;
            };
            for edge in graph.out(id) {
                if let Some(&to) = index.get(&edge.dependency.id).filter(|&&to| to != from) {
                    inbound[to].insert(from);
                }
            }
        }
        Self {
            graphs,
            owners,
            inbound,
            numbered: true,
        }
    }
}
