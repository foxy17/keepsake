//! Family suggestions from who is photographed together.
//!
//! Every photo ties each pair of its people with weight `1 / (k - 1)`, `k` being how many people
//! it holds, so one big group shot does not tie everyone to everyone. The couple are in almost
//! every photo and are left out. Pairs that stay under `FAMILY_MIN_WEIGHT` are dropped and the
//! rest of the graph is split into communities with the Louvain method (resolution 1.0).
//!
//! All arithmetic is exact. Pair weights are counted in units of `1 / UNIT`, where `UNIT` is the
//! least common multiple of every possible `k - 1`, and modularity gains are compared
//! cross-multiplied in integers. The input order of photos and of people within a photo cannot
//! change the result, and nothing is left to float rounding.

use std::collections::{BTreeMap, BTreeSet};

use pf_core::config::{FAMILY_MAX_PEOPLE_IN_PHOTO, FAMILY_MIN_WEIGHT};

use crate::PersonKey;

const fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The least common multiple of `1..=n`. Overflow fails the build.
const fn lcm_up_to(n: usize) -> u64 {
    let mut acc: u64 = 1;
    let mut i: u64 = 2;
    while i <= n as u64 {
        acc = acc / gcd(acc, i) * i;
        i += 1;
    }
    acc
}

/// One photo of `k` people adds `UNIT / (k - 1)` to each of its pairs.
const UNIT: u64 = lcm_up_to(FAMILY_MAX_PEOPLE_IN_PHOTO - 1);

/// Family suggestions: groups of two or more people, each sorted, the list sorted by first member.
/// `photos` holds the people who are main subjects of each photo.
pub fn family_groups(photos: &[Vec<PersonKey>], couple: &[PersonKey]) -> Vec<Vec<PersonKey>> {
    let couple: BTreeSet<PersonKey> = couple.iter().copied().collect();
    let mut pairs: BTreeMap<(PersonKey, PersonKey), u64> = BTreeMap::new();
    for photo in photos {
        let people: Vec<PersonKey> = photo
            .iter()
            .filter(|p| !couple.contains(p))
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let k = people.len();
        if !(2..=FAMILY_MAX_PEOPLE_IN_PHOTO).contains(&k) {
            continue;
        }
        let share = UNIT / (k as u64 - 1);
        for (i, &a) in people.iter().enumerate() {
            for &b in &people[i + 1..] {
                *pairs.entry((a, b)).or_insert(0) += share;
            }
        }
    }

    let min_weight = f64::from(FAMILY_MIN_WEIGHT) * UNIT as f64;
    debug_assert_eq!(
        min_weight.fract(),
        0.0,
        "FAMILY_MIN_WEIGHT must be a whole number of 1/UNIT steps"
    );
    let min_units = min_weight.round() as u64;
    pairs.retain(|_, units| *units >= min_units);
    if pairs.is_empty() {
        return Vec::new();
    }

    // Nodes are the people left with an edge, indexed in ascending id.
    let people: Vec<PersonKey> = pairs
        .keys()
        .flat_map(|&(a, b)| [a, b])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let index: BTreeMap<PersonKey, usize> =
        people.iter().enumerate().map(|(i, &p)| (p, i)).collect();
    let mut graph = Graph::new(people.len());
    for (&(a, b), &w) in &pairs {
        graph.add_edge(index[&a], index[&b], w);
    }

    let membership = louvain(graph);

    let mut groups: BTreeMap<usize, Vec<PersonKey>> = BTreeMap::new();
    for (node, &community) in membership.iter().enumerate() {
        groups.entry(community).or_default().push(people[node]);
    }
    let mut out: Vec<Vec<PersonKey>> = groups.into_values().filter(|g| g.len() >= 2).collect();
    for group in &mut out {
        group.sort_unstable();
    }
    out.sort_unstable_by_key(|g| g[0]);
    out
}

/// The two people in the most photos (ties to the lower id); fewer when there are fewer people.
pub fn likely_couple(photos: &[Vec<PersonKey>]) -> Vec<PersonKey> {
    let mut counts: BTreeMap<PersonKey, usize> = BTreeMap::new();
    for photo in photos {
        for person in photo.iter().copied().collect::<BTreeSet<_>>() {
            *counts.entry(person).or_insert(0) += 1;
        }
    }
    let mut ranked: Vec<(PersonKey, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.into_iter().take(2).map(|(p, _)| p).collect()
}

/// An undirected weighted graph. `self_loop[i]` is the `A_ii` term, so a node's degree is
/// `self_loop[i]` plus its edge weights, and twice the total weight is the sum of all degrees.
struct Graph {
    /// Neighbours other than the node itself, ascending.
    adj: Vec<BTreeMap<usize, u64>>,
    self_loop: Vec<u64>,
}

impl Graph {
    fn new(n: usize) -> Self {
        Self {
            adj: vec![BTreeMap::new(); n],
            self_loop: vec![0; n],
        }
    }

    fn len(&self) -> usize {
        self.adj.len()
    }

    fn add_edge(&mut self, a: usize, b: usize, w: u64) {
        *self.adj[a].entry(b).or_insert(0) += w;
        *self.adj[b].entry(a).or_insert(0) += w;
    }

    fn degree(&self, i: usize) -> u64 {
        self.self_loop[i] + self.adj[i].values().sum::<u64>()
    }
}

/// Louvain: local moves until a pass moves nothing, then each community becomes a node, until a
/// level moves nothing. Returns each original node's final community, numbered from 0.
fn louvain(mut graph: Graph) -> Vec<usize> {
    let mut membership: Vec<usize> = (0..graph.len()).collect();
    loop {
        let Some(community) = local_moves(&graph) else {
            return membership;
        };
        // Number the communities by their lowest node, so lower ids keep coming first.
        let mut renumber: BTreeMap<usize, usize> = BTreeMap::new();
        for &c in &community {
            let next = renumber.len();
            renumber.entry(c).or_insert(next);
        }
        let community: Vec<usize> = community.iter().map(|c| renumber[c]).collect();
        for m in &mut membership {
            *m = community[*m];
        }
        graph = aggregate(&graph, &community, renumber.len());
    }
}

/// The moving phase of one level. `None` when no node moved at all.
fn local_moves(graph: &Graph) -> Option<Vec<usize>> {
    let n = graph.len();
    let degree: Vec<u64> = (0..n).map(|i| graph.degree(i)).collect();
    let two_m = i128::from(degree.iter().sum::<u64>());
    let mut community: Vec<usize> = (0..n).collect();
    let mut total: Vec<u64> = degree.clone();
    let mut moved_any = false;
    loop {
        let mut moved = false;
        for i in 0..n {
            let own = community[i];
            let k_i = i128::from(degree[i]);
            total[own] -= degree[i];
            let mut links: BTreeMap<usize, u64> = BTreeMap::new();
            links.insert(own, 0);
            for (&j, &w) in &graph.adj[i] {
                *links.entry(community[j]).or_insert(0) += w;
            }
            // Modularity gain of joining `c`, times 2m^2: k_i,c * 2m - resolution * tot(c) * k_i,
            // with resolution 1.0.
            let gain = |c: usize, k_ic: u64| i128::from(k_ic) * two_m - i128::from(total[c]) * k_i;
            let stay = gain(own, links[&own]);
            let mut best: Option<(usize, i128)> = None;
            // Ascending `c` with a strict `>` sends ties to the lowest community label (the
            // node index the community started from at this level), not its lowest member.
            for (&c, &k_ic) in &links {
                if c == own {
                    continue;
                }
                let g = gain(c, k_ic);
                if g > stay && best.is_none_or(|(_, b)| g > b) {
                    best = Some((c, g));
                }
            }
            let target = best.map_or(own, |(c, _)| c);
            total[target] += degree[i];
            if target != own {
                community[i] = target;
                moved = true;
            }
        }
        if !moved {
            break;
        }
        moved_any = true;
    }
    moved_any.then_some(community)
}

/// The graph whose nodes are `graph`'s communities.
fn aggregate(graph: &Graph, community: &[usize], count: usize) -> Graph {
    let mut next = Graph::new(count);
    for i in 0..graph.len() {
        let ci = community[i];
        next.self_loop[ci] += graph.self_loop[i];
        for (&j, &w) in &graph.adj[i] {
            let cj = community[j];
            if ci == cj {
                // Seen once from each end, as `A_ij` and `A_ji`.
                next.self_loop[ci] += w;
            } else {
                *next.adj[ci].entry(cj).or_insert(0) += w;
            }
        }
    }
    next
}
