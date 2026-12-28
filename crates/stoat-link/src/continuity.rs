//! Match presentation state only. A request always targets a physical PaneId.
use crate::PaneId;
use std::collections::{HashMap, HashSet};

/// Metadata for an old or new terminal. The UUID is scoped to this desktop or
/// pairing. It is not a credential and never authorizes access to a terminal.
pub struct Identity<'a> {
    pub id: PaneId,
    pub agent: &'a str,
    pub launch: Option<&'a str>,
}

impl Identity<'_> {
    fn local(&self) -> bool {
        matches!(self.agent, "claude" | "codex" | "pi")
            && !self.id.address.is_empty()
            && !self.id.address.contains('/')
    }
}

/// Build the entire mapping before mutating drafts or recipient references.
/// Ambiguous matches (two old drafts, two live successors, or a predecessor
/// that is still live) must not depend on the iteration order of either list.
pub fn replacements<'a, K: Clone>(
    saved: impl IntoIterator<Item = (Identity<'a>, K)>,
    live: impl IntoIterator<Item = (Identity<'a>, Option<PaneId>, Option<PaneId>)>,
) -> HashMap<PaneId, K> {
    let mut by_launch = HashMap::new();
    let mut old = HashMap::new();
    for (item, key) in saved {
        if !item.local() {
            continue;
        }
        if let Some(log) = item.launch {
            by_launch
                .entry(log)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(item.id.clone()));
        }
        old.insert((item.id, item.agent), (key, item.launch));
    }

    let mut present = HashSet::new();
    let mut seen = HashSet::new();
    let mut duplicate = HashSet::new();
    let live: Vec<_> = live.into_iter().collect();
    for (item, _, _) in &live {
        present.insert(&item.id);
        if item.local()
            && let Some(log) = item.launch
            && !seen.insert(log)
        {
            duplicate.insert(log);
        }
    }
    let mut claims = HashMap::<PaneId, Option<(PaneId, K)>>::new();
    for (item, previous, origin) in &live {
        let Some(prior) = previous else { continue };
        if !item.local()
            || prior.address.contains('/')
            || prior.created_ms >= item.id.created_ms
            || present.contains(prior)
            || old.contains_key(&(item.id.clone(), item.agent))
            || item.launch.is_some_and(|log| duplicate.contains(log))
        {
            continue;
        }
        let stable = item.launch.and_then(|log| by_launch.get(log));
        let source = match stable {
            Some(Some(id)) => id,
            Some(None) => continue,
            None if old.contains_key(&(prior.clone(), item.agent)) => prior,
            None => match origin {
                Some(first) if first.created_ms <= prior.created_ms && item.launch.is_some() => {
                    first
                }
                _ => continue,
            },
        };
        let Some((key, log)) = old.get(&(source.clone(), item.agent)) else {
            continue;
        };
        // Address + creation time + agent is the fallback for stores written
        // before launch IDs. Never use it to override a known mismatched ID.
        if present.contains(source)
            || source.created_ms > prior.created_ms
            || log.is_some() && *log != item.launch
        {
            continue;
        }
        claims
            .entry(source.clone())
            .and_modify(|claim| *claim = None)
            .or_insert_with(|| Some((item.id.clone(), key.clone())));
    }
    claims.into_values().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(address: &str, created_ms: u64) -> PaneId {
        PaneId {
            address: address.into(),
            created_ms,
        }
    }
    fn identity<'a>(address: &str, ms: u64, agent: &'a str, log: Option<&'a str>) -> Identity<'a> {
        Identity {
            id: id(address, ms),
            agent,
            launch: log,
        }
    }
    #[test]
    fn never_move_across_hosts_agents_or_ambiguous_successors() {
        let saved = || [(identity("t1", 1, "codex", Some("one")), 42)];
        let successor = |name: &str| {
            (
                identity(name, 3, "codex", Some("one")),
                Some(id("t2", 2)),
                None,
            )
        };
        for next in [
            (
                identity("t2", 2, "pi", Some("one")),
                Some(id("t1", 1)),
                None,
            ),
            (
                identity("t2", 2, "codex", Some("two")),
                Some(id("t1", 1)),
                None,
            ),
            (
                identity("t2", 2, "codex", Some("one")),
                Some(id("ssh/t1", 1)),
                None,
            ),
            (
                identity("ssh/t2", 2, "codex", Some("one")),
                Some(id("t1", 1)),
                None,
            ),
            (identity("t2", 2, "codex", Some("one")), None, None),
        ] {
            assert!(replacements(saved(), [next]).is_empty());
        }
        assert!(replacements(saved(), [successor("t3"), successor("t4")]).is_empty());
        assert!(
            replacements(
                saved(),
                [
                    successor("t3"),
                    (identity("t1", 1, "codex", None), None, None)
                ]
            )
            .is_empty()
        );
        assert_eq!(replacements(saved(), [successor("t3")])[&id("t3", 3)], 42);
    }
    #[test]
    fn legacy_storage_matches_only_a_known_predecessor_or_first_process() {
        let known = || [(identity("t1", 1, "claude", None), 7)];
        let next = |ms| {
            (
                identity("t3", 3, "claude", Some("session")),
                Some(id("t2", 2)),
                Some(id("t1", ms)),
            )
        };
        assert!(replacements(known(), [next(0)]).is_empty());
        assert_eq!(replacements(known(), [next(1)])[&id("t3", 3)], 7);
    }
}
