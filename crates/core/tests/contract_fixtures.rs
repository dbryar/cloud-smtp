//! Golden fixtures: queue messages as earlier releases wrote them. Every release must
//! still decode all of them (the contract's rule that a consumer reads what older
//! producers sent). Add a fixture for each release that changes the shape; never edit or
//! delete one. The reverse check, an older release reading newer fixtures, is what the
//! deploy order guarantees (consumer first), not this test.

use edge_mail_core::feedback::Event;
use edge_mail_core::handoff::Delivery;
use edge_mail_core::reputation::Outcome;

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn deliveries_from_every_release_decode() {
    for name in ["delivery-v1-0.1.0.json", "delivery-v1-0.2.0.json"] {
        let d: Delivery = serde_json::from_str(&fixture(name)).expect(name);
        assert_eq!(d.v, 1, "{name}");
        assert!(d.raw_key.starts_with("stage/"), "{name}");
    }
    let old: Delivery = serde_json::from_str(&fixture("delivery-v1-0.1.0.json")).unwrap();
    assert!(!old.released && old.score.is_none(), "added fields default");
}

#[test]
fn events_from_every_release_decode() {
    for name in ["event-v1-0.2.0.json", "event-v1-0.3.0.json"] {
        let evs: Vec<Event> = serde_json::from_str(&fixture(name)).expect(name);
        assert!(!evs.is_empty(), "{name}");
        assert!(evs.iter().all(|e| e.v == 1), "{name}");
    }
    let evs: Vec<Event> = serde_json::from_str(&fixture("event-v1-0.3.0.json")).unwrap();
    assert_eq!(evs[0].outcome, Outcome::Forgotten);
    assert_eq!(evs[1].outcome, Outcome::Answered);
}
