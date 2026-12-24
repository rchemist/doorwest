//! Sequence alignment: patience diff with an LCS table for the short stretches, and an
//! order-preserving best matching for pairing what is left.

use std::collections::HashMap;

/// Largest LCS table (cells).
const LCS_BUDGET: usize = 4_000_000;

/// Index pairs `(i, j)` with `a[i] == b[j]`, increasing on both sides.
pub fn matches(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    // Ranges still to align; an explicit stack keeps deep splits off the call stack.
    let mut work = vec![(0, a.len(), 0, b.len())];
    while let Some((mut a0, mut a1, mut b0, mut b1)) = work.pop() {
        while a0 < a1 && b0 < b1 && a[a0] == b[b0] {
            out.push((a0, b0));
            a0 += 1;
            b0 += 1;
        }
        while a0 < a1 && b0 < b1 && a[a1 - 1] == b[b1 - 1] {
            a1 -= 1;
            b1 -= 1;
            out.push((a1, b1));
        }
        if a0 == a1 || b0 == b1 {
            continue;
        }
        let anchors = anchors(&a[a0..a1], &b[b0..b1]);
        if anchors.is_empty() {
            if (a1 - a0 + 1).saturating_mul(b1 - b0 + 1) <= LCS_BUDGET {
                lcs(&a[a0..a1], &b[b0..b1], a0, b0, &mut out);
            }
            continue;
        }
        let (mut x, mut y) = (a0, b0);
        for (i, j) in anchors {
            let (i, j) = (a0 + i, b0 + j);
            work.push((x, i, y, j));
            out.push((i, j));
            (x, y) = (i + 1, j + 1);
        }
        work.push((x, a1, y, b1));
    }
    out.sort_unstable();
    out
}

/// Items occurring exactly once on each side, reduced to the longest increasing run.
fn anchors(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let mut seen: HashMap<u32, (u32, u32, usize)> = HashMap::new();
    for &key in a {
        seen.entry(key).or_default().0 += 1;
    }
    for (j, &key) in b.iter().enumerate() {
        if let Some(entry) = seen.get_mut(&key) {
            entry.1 += 1;
            entry.2 = j;
        }
    }
    let pairs: Vec<(usize, usize)> = a
        .iter()
        .enumerate()
        .filter_map(|(i, key)| match seen.get(key) {
            Some(&(1, 1, j)) => Some((i, j)),
            _ => None,
        })
        .collect();
    // Longest increasing subsequence on j.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous = vec![usize::MAX; pairs.len()];
    for (k, &(_, j)) in pairs.iter().enumerate() {
        let at = tails.partition_point(|&t| pairs[t].1 < j);
        if at > 0 {
            previous[k] = tails[at - 1];
        }
        if at == tails.len() {
            tails.push(k);
        } else {
            tails[at] = k;
        }
    }
    let mut chain = Vec::with_capacity(tails.len());
    let mut k = tails.last().copied().unwrap_or(usize::MAX);
    while k != usize::MAX {
        chain.push(pairs[k]);
        k = previous[k];
    }
    chain.reverse();
    chain
}

fn lcs(a: &[u32], b: &[u32], a0: usize, b0: usize, out: &mut Vec<(usize, usize)>) {
    let (n, m) = (a.len(), b.len());
    let stride = m + 1;
    let mut table = vec![0u32; (n + 1) * stride];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i * stride + j] = if a[i] == b[j] {
                table[(i + 1) * stride + j + 1] + 1
            } else {
                table[(i + 1) * stride + j].max(table[i * stride + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((a0 + i, b0 + j));
            i += 1;
            j += 1;
        } else if table[(i + 1) * stride + j] >= table[i * stride + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// Order-preserving pairs of `0..n` and `0..m` with the largest total score. `score` returns
/// `None` for a pair that must not be made. Very large inputs are paired position by position.
pub fn pairs(
    n: usize,
    m: usize,
    score: impl Fn(usize, usize) -> Option<f32>,
) -> Vec<(usize, usize)> {
    if n == 0 || m == 0 {
        return Vec::new();
    }
    if n.saturating_mul(m) > 40_000 {
        return (0..n.min(m))
            .filter(|&k| score(k, k).is_some())
            .map(|k| (k, k))
            .collect();
    }
    let stride = m + 1;
    let mut best = vec![0f32; (n + 1) * stride];
    let mut take = vec![false; (n + 1) * stride];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let at = i * stride + j;
            best[at] = best[at + stride].max(best[at + 1]);
            if let Some(s) = score(i, j) {
                let with = s + best[at + stride + 1];
                if with >= best[at] {
                    best[at] = with;
                    take[at] = true;
                }
            }
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        let at = i * stride + j;
        if take[at] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if best[at + stride] >= best[at + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// How alike two texts are, 0 to 1: the larger of the shared head and tail and the shared
/// character pairs.
pub fn similarity(a: &str, b: &str) -> f32 {
    let a: Vec<char> = a.chars().take(2000).collect();
    let b: Vec<char> = b.chars().take(2000).collect();
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 1.0;
    }
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let edges = (head + tail) as f32 / longest as f32;
    if a.len() < 2 || b.len() < 2 {
        return edges;
    }
    let mut grams: HashMap<(char, char), i32> = HashMap::new();
    for w in a.windows(2) {
        *grams.entry((w[0], w[1])).or_default() += 1;
    }
    let mut shared = 0;
    for w in b.windows(2) {
        if let Some(count) = grams.get_mut(&(w[0], w[1])) {
            if *count > 0 {
                *count -= 1;
                shared += 1;
            }
        }
    }
    edges.max(2.0 * shared as f32 / (a.len() + b.len() - 2) as f32)
}
