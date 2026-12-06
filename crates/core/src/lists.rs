//! Allow and block lists (`DIR_DB.sender_lists`) as a recipient override for the trust
//! score.
//!
//! A pattern is a full address, `@domain` or `*@domain`. Owner `*` applies to every
//! recipient. The recipient's own entries win over global ones, and within the same owner
//! a block wins over an allow.

use crate::trust::UserOverride;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub owner: String,
    pub pattern: String,
    pub block: bool,
}

pub fn override_for(entries: &[Entry], recipient: &str, sender: &str) -> Option<UserOverride> {
    let sender = sender.trim().to_ascii_lowercase();
    let domain = sender.rsplit_once('@').map(|(_, d)| d).unwrap_or_default();
    let hits = |own: bool| {
        entries
            .iter()
            .filter(|e| {
                let mine = e.owner.eq_ignore_ascii_case(recipient);
                (own == mine) && (own || e.owner == "*")
            })
            .filter(|e| matches(&e.pattern, &sender, domain))
            .map(|e| e.block)
            .collect::<Vec<_>>()
    };
    [hits(true), hits(false)].into_iter().find_map(|h| {
        if h.contains(&true) {
            Some(UserOverride::Blocked)
        } else if h.contains(&false) {
            Some(UserOverride::Allowed)
        } else {
            None
        }
    })
}

fn matches(pattern: &str, sender: &str, domain: &str) -> bool {
    let p = pattern.trim().to_ascii_lowercase();
    match p.strip_prefix("*@").or_else(|| p.strip_prefix('@')) {
        Some(d) => !domain.is_empty() && d == domain,
        None => p == sender,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(owner: &str, pattern: &str, block: bool) -> Entry {
        Entry {
            owner: owner.into(),
            pattern: pattern.into(),
            block,
        }
    }

    #[test]
    fn own_entries_beat_global_and_block_beats_allow() {
        let list = vec![
            e("*", "@spam.example", true),
            e("bob@example.org", "*@spam.example", false),
            e("bob@example.org", "x@other.example", false),
            e("bob@example.org", "@other.example", true),
        ];
        let o = |r, s| override_for(&list, r, s);
        assert_eq!(
            o("alice@example.org", "a@spam.example"),
            Some(UserOverride::Blocked)
        );
        assert_eq!(
            o("bob@example.org", "A@Spam.example"),
            Some(UserOverride::Allowed)
        );
        assert_eq!(
            o("bob@example.org", "x@other.example"),
            Some(UserOverride::Blocked)
        );
        assert_eq!(o("alice@example.org", "x@other.example"), None);
        assert_eq!(o("alice@example.org", "a@notspam.example"), None);
    }
}
