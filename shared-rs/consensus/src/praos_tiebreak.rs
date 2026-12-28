//! Equal-length Praos chain comparison in the pinned w51a Haskell protocol.
//!
//! Candidate ordering uses the unrestricted comparison. Replacing an already
//! adopted tip uses the active era's slot-distance limit. These are separate
//! decisions because a restricted comparison can be non-transitive.

use std::cmp::Ordering;

/// Header fields used by the pinned Haskell `PraosTiebreakerView`.
/// `vrf_output` is the certified, unified VRF output from the header, before
/// range extension for leader election.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PraosTiebreakerView {
    pub slot: u64,
    pub issuer: Vec<u8>,
    pub issue_no: u64,
    pub vrf_output: [u8; 64],
}

/// Order two equal-length candidates. `Greater` means `a` is preferred.
/// This is the unrestricted `Ord` rule in the pinned Haskell implementation.
pub fn compare_candidates(a: &PraosTiebreakerView, b: &PraosTiebreakerView) -> Ordering {
    if a.slot == b.slot && a.issuer == b.issuer {
        match a.issue_no.cmp(&b.issue_no) {
            Ordering::Equal => {}
            result => return result,
        }
    }
    // The lower raw VRF output wins. Equal values do not invite a block-hash
    // fallback; the incumbent is retained in the switch decision.
    b.vrf_output.cmp(&a.vrf_output)
}

/// Whether an equal-length candidate should replace the adopted tip.
/// For Conway and later the pinned Haskell block config sets `max_slot_distance`
/// to five; earlier eras use `None` for unrestricted VRF comparison.
pub fn prefer_candidate(
    ours: &PraosTiebreakerView,
    candidate: &PraosTiebreakerView,
    max_slot_distance: Option<u64>,
) -> bool {
    if ours.slot == candidate.slot && ours.issuer == candidate.issuer {
        match ours.issue_no.cmp(&candidate.issue_no) {
            Ordering::Less => return true,
            Ordering::Greater => return false,
            Ordering::Equal => {}
        }
    }
    if max_slot_distance.is_some_and(|max| ours.slot.abs_diff(candidate.slot) > max) {
        return false;
    }
    candidate.vrf_output < ours.vrf_output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(slot: u64, issuer: u8, issue_no: u64, vrf: u8) -> PraosTiebreakerView {
        PraosTiebreakerView {
            slot,
            issuer: vec![issuer; 32],
            issue_no,
            vrf_output: [vrf; 64],
        }
    }

    #[test]
    fn lower_unified_vrf_wins_in_both_arrival_orders() {
        let a = view(1391, 1, 0, 9);
        let b = view(1391, 2, 0, 3);
        assert_eq!(compare_candidates(&a, &b), Ordering::Less);
        assert_eq!(compare_candidates(&b, &a), Ordering::Greater);
        assert!(prefer_candidate(&a, &b, Some(5)));
        assert!(!prefer_candidate(&b, &a, Some(5)));
    }

    #[test]
    fn same_issuer_slot_uses_higher_certificate_issue_number_first() {
        let old = view(1391, 1, 2, 1);
        let renewed = view(1391, 1, 3, 9);
        assert_eq!(compare_candidates(&renewed, &old), Ordering::Greater);
        assert!(prefer_candidate(&old, &renewed, Some(5)));
        assert!(!prefer_candidate(&renewed, &old, Some(5)));
    }

    #[test]
    fn distant_slots_retain_incumbent_but_remain_ordered_as_candidates() {
        let incumbent = view(100, 1, 0, 9);
        let later = view(106, 2, 0, 1);
        assert_eq!(compare_candidates(&later, &incumbent), Ordering::Greater);
        assert!(!prefer_candidate(&incumbent, &later, Some(5)));
        assert!(prefer_candidate(&incumbent, &later, None));
        assert!(prefer_candidate(&incumbent, &view(105, 2, 0, 1), Some(5)));
    }

    #[test]
    fn equal_values_retain_incumbent() {
        let incumbent = view(100, 1, 0, 1);
        let other = view(100, 2, 0, 1);
        assert_eq!(compare_candidates(&incumbent, &other), Ordering::Equal);
        assert!(!prefer_candidate(&incumbent, &other, Some(5)));
        assert!(!prefer_candidate(&other, &incumbent, Some(5)));
    }
}
