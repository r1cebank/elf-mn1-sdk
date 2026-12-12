use elf_mn1_sdk::commands::{COMMANDS, Evidence, Source, lookup};
use std::collections::BTreeSet;

#[test]
fn covers_distinct_surveyed_pairs() {
    let items: BTreeSet<_> = COMMANDS.iter().map(|c| c.item).collect();
    assert_eq!(items.len(), 46);
    assert_eq!(COMMANDS.len(), 76);
    assert!(
        COMMANDS
            .windows(2)
            .all(|p| (p[0].item, p[0].action) < (p[1].item, p[1].action))
    );
    for c in COMMANDS {
        assert_eq!(lookup(c.item, c.action), Some(c));
        assert_eq!(c.reply_len.is_some(), c.evidence == Evidence::Replied);
        assert!(!c.arguments.is_empty() && !c.name.is_empty());
        assert!(c.action <= 1);
    }
    assert_eq!(
        COMMANDS.iter().filter(|c| c.source != Source::Ios).count(),
        72
    );
    assert_eq!(
        COMMANDS
            .iter()
            .filter(|c| c.source != Source::Windows)
            .count(),
        23
    );
    for (action, evidence, n) in [
        (0, Evidence::Silent, 26),
        (0, Evidence::Replied, 14),
        (1, Evidence::Replied, 4),
        (1, Evidence::HostOnly, 32),
    ] {
        assert_eq!(
            COMMANDS
                .iter()
                .filter(|c| c.action == action && c.evidence == evidence)
                .count(),
            n
        );
    }
}

#[test]
fn distinguishes_aliases_from_events_and_unconfirmed_writes() {
    assert_eq!(lookup(0x17, 0).unwrap().reply_len, Some(28));
    assert_eq!(lookup(0x17, 1).unwrap().name, "Co color space");
    assert_eq!(lookup(0x3d, 0).unwrap().request_len, 2);
    assert_eq!(lookup(0x3e, 1).unwrap().request_len, 246);
    for i in [0x2a, 0x2b, 0x3b, 0x3e] {
        assert_eq!(lookup(i, 1).unwrap().evidence, Evidence::HostOnly);
    }
    for i in [0x29, 0x2c] {
        assert_eq!(lookup(i, 0).unwrap().evidence, Evidence::Silent);
    }
    assert!(lookup(0x2c, 1).is_none());
    for i in [0x3a, 0x3f] {
        assert!(lookup(i, 1).is_none());
    }
}
