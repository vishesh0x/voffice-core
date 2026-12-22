//! Comment threads: replies (a link to the comment they answer) and resolved comments.

use super::Comment;

/// Takes away links that cannot hold: to a comment that is not there, to the comment itself, or round in a loop (a file can
/// say any of these). A reply sits on the paragraph of the comment at the top of its thread.
pub fn fit(cs: &mut [Comment]) {
    let n = cs.len();
    for k in 0..n {
        if cs[k].parent.is_some_and(|p| p >= n || p == k) {
            cs[k].parent = None;
        }
    }
    for k in 0..n {
        // Follow the links up: a loop is broken at the comment it was found from.
        let mut seen = vec![false; n];
        seen[k] = true;
        let mut at = cs[k].parent;
        while let Some(p) = at {
            if seen[p] {
                cs[k].parent = None;
                break;
            }
            seen[p] = true;
            at = cs[p].parent;
        }
    }
    for k in 0..n {
        let r = root(cs, k);
        if r != k {
            cs[k].para = cs[r].para;
        }
    }
}

/// The comment at the top of the thread comment `k` is in (`k` itself for a comment that answers none).
pub fn root(cs: &[Comment], k: usize) -> usize {
    let mut at = k;
    for _ in 0..cs.len() {
        match cs.get(at).and_then(|c| c.parent) {
            Some(p) if p < cs.len() => at = p,
            _ => break,
        }
    }
    at
}

/// Whether any comment is a reply or is resolved: only then do the writers add the parts that hold threads.
pub fn any(cs: &[Comment]) -> bool {
    cs.iter().any(|c| c.parent.is_some() || c.done)
}

/// For each comment, whether it is in a thread: a reply, a comment with replies, or a resolved one.
pub fn in_thread(cs: &[Comment]) -> Vec<bool> {
    let n = cs.len();
    let mut out: Vec<bool> = cs.iter().map(|c| c.done || c.parent.is_some_and(|p| p < n)).collect();
    for c in cs {
        if let Some(p) = c.parent.filter(|&p| p < n) {
            out[p] = true;
        }
    }
    out
}

/// The order the comments list shows: each thread's first comment by its paragraph (comments on no paragraph last, each kind in
/// list order), and under it the replies in list order. Each entry is (index, depth): depth 0 for a thread's first comment,
/// 1 for a reply. `paras` and `parents` are each comment's paragraph and parent.
pub fn order(paras: &[Option<usize>], parents: &[Option<usize>]) -> Vec<(usize, u32)> {
    let n = paras.len().min(parents.len());
    let cs: Vec<Comment> = (0..n).map(|k| Comment { para: paras[k], parent: parents[k], ..Default::default() }).collect();
    let mut cs = cs;
    fit(&mut cs);
    let mut tops: Vec<usize> = (0..n).filter(|&k| cs[k].parent.is_none()).collect();
    tops.sort_by_key(|&k| (cs[k].para.unwrap_or(usize::MAX), k));
    let mut out = Vec::with_capacity(n);
    for t in tops {
        out.push((t, 0));
        for k in 0..n {
            if k != t && cs[k].parent.is_some() && root(&cs, k) == t {
                out.push((k, 1));
            }
        }
    }
    out
}

/// The comments left when comment `k` is deleted, with its replies (a thread's first comment takes its whole thread with it), and
/// the links of the rest moved to the new indexes. Returns the indexes of the comments kept, in order.
pub fn delete(parents: &[Option<usize>], k: usize) -> Vec<usize> {
    let cs: Vec<Comment> = parents.iter().map(|&p| Comment { parent: p, ..Default::default() }).collect();
    let mut cs = cs;
    fit(&mut cs);
    let gone = |i: usize| -> bool {
        let mut at = Some(i);
        for _ in 0..=cs.len() {
            match at {
                Some(a) if a == k => return true,
                Some(a) => at = cs[a].parent,
                None => return false,
            }
        }
        false
    };
    (0..cs.len()).filter(|&i| !gone(i)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(para: Option<usize>, parent: Option<usize>) -> Comment {
        Comment { para, parent, ..Default::default() }
    }

    #[test]
    fn bad_links_are_dropped_and_replies_follow_their_thread() {
        let mut cs = vec![c(Some(3), None), c(Some(9), Some(0)), c(None, Some(7)), c(None, Some(4)), c(None, Some(3)), c(None, Some(3)), c(Some(1), Some(6))];
        fit(&mut cs);
        assert_eq!(cs[1].para, Some(3));
        assert_eq!(cs[2].parent, None, "a link to no comment");
        assert_eq!(cs[6].parent, None, "a link to itself");
        // 3 -> 4 -> 3 is a loop: one link of it goes.
        assert!(cs[3].parent.is_none() || cs[4].parent.is_none());
        assert_eq!(cs[2].para, None);
        assert_eq!(root(&cs, 5), root(&cs, 3));
    }

    #[test]
    fn order_puts_replies_under_their_thread() {
        let paras = [Some(5), Some(5), Some(1), None, Some(5)];
        let parents = [None, Some(0), None, None, Some(1)];
        assert_eq!(order(&paras, &parents), vec![(2, 0), (0, 0), (1, 1), (4, 1), (3, 0)]);
    }

    #[test]
    fn delete_takes_the_replies() {
        let parents = [None, Some(0), None, Some(1), Some(2)];
        assert_eq!(delete(&parents, 0), vec![2, 4]);
        assert_eq!(delete(&parents, 1), vec![0, 2, 4]);
        assert_eq!(delete(&parents, 4), vec![0, 1, 2, 3]);
    }
}
