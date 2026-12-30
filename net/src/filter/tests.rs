// SPDX-License-Identifier: GPL-2.0-or-later
//! Tests of `filter`: they read a table the way the kernel does, with sizes and places written down
//! here once more.
use super::*;

fn number(bytes: &[u8], at: usize) -> usize {
    u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn half(bytes: &[u8], at: usize) -> usize {
    u16::from_ne_bytes(bytes[at..at + 2].try_into().unwrap()).into()
}

/// `target_offset` in `ipt_entry` and in `ip6t_entry`, as a C compiler for this kernel lays
/// them out. Not taken from `Family`, or a mistake there would find itself right.
fn sizes(family: Family) -> usize {
    match family {
        Family::V4 => 88,
        Family::V6 => 140,
    }
}

/// Where each entry begins, found the way the kernel does it.
fn begins(family: Family, table: &[u8]) -> Vec<usize> {
    let (mut at, mut all) = (0, Vec::new());
    let rules = &table[TOP..];
    let sizes = sizes(family);
    while at < rules.len() {
        all.push(at);
        let (target, next) = (half(rules, at + sizes), half(rules, at + sizes + 2));
        assert_eq!((at % STEP, next % STEP), (0, 0));
        // The target has the size that is left for it.
        assert_eq!(half(rules, at + target), next - target);
        at += next;
    }
    assert_eq!(at, rules.len());
    all
}

#[test]
fn the_kernel_finds_every_entry_and_every_end() {
    for family in [Family::V4, Family::V6] {
        let one = Rule::new(What::Anything, Then::Users);
        let table = Table {
            coming: vec![
                Rule::new(What::Known, Then::Accept),
                Rule::new(What::Udp(67..=67, 68..=68), Then::Accept),
                Rule::new(What::Anything, Then::Home),
            ],
            home: vec![
                Rule::new(What::Tcp(22..=22), Then::Accept),
                Rule::new(What::Control(8), Then::Accept),
                Rule::new(What::Tcp(ALL), Then::Refuse),
            ],
            going: vec![
                Rule {
                    user: Some(5..=5),
                    then: Then::Drop,
                    ..one.clone()
                },
                Rule {
                    user: Some(6..=9),
                    ..one
                },
            ],
            users: vec![Rule::new(What::Protocol(6), Then::Accept)],
        };
        let table = bytes(family, &table);
        let begins = begins(family, &table);
        // Incoming with its end, forwarded, outgoing with its end, two chains with a name and
        // an end each, and the last mark.
        assert_eq!(
            begins.len(),
            (3 + 1) + 1 + (2 + 1) + (1 + 3 + 1) + (1 + 1 + 1) + 1
        );
        assert_eq!(number(&table, 32), 0b1110);
        assert_eq!(number(&table, 36), begins.len());
        assert_eq!(number(&table, 40), table.len() - TOP);
        let hooks: Vec<_> = (0..PLACES).map(|at| number(&table, 44 + 4 * at)).collect();
        let ends: Vec<_> = (0..PLACES).map(|at| number(&table, 64 + 4 * at)).collect();
        assert_eq!(hooks, [0, 0, begins[4], begins[5], 0]);
        assert_eq!(ends, [0, begins[3], begins[4], begins[7], 0]);
        let says = |entry: usize| {
            let at = TOP + begins[entry];
            number(&table, at + half(&table, at + sizes(family)) + HEAD) as i32
        };
        assert_eq!([3, 4, 5, 7].map(says), [DROP, DROP, DROP, ACCEPT]);
        assert_eq!([12, 14, 15].map(says), [BACK, ACCEPT, DROP]);
        // A jump leads to the first rule of its chain, behind the name.
        assert_eq!(
            [2, 6].map(|jump| says(jump) as usize),
            [begins[9], begins[14]]
        );
    }
}

#[test]
fn a_user_and_a_receiver_are_at_their_places() {
    let mut one = Rule::new(What::Udp(ALL, 53..=53), Then::Accept);
    one.user = Some(26200..=26202);
    one.into = Some("lo");
    one.to = Some(([10, 1, 2, 3].into(), [255, 255, 0, 0].into()));
    let bytes = one.bytes(Family::V4, Chains::default());
    assert_eq!(
        bytes[..16],
        [0, 0, 0, 0, 10, 1, 0, 0, 0, 0, 0, 0, 255, 255, 0, 0]
    );
    // Not where it came through, but where it leaves.
    assert_eq!(
        (&bytes[16..19], &bytes[32..36]),
        (&[0; 3][..], &b"lo\0\0"[..])
    );
    assert_eq!(
        (&bytes[48..51], &bytes[64..68]),
        (&[0; 3][..], &[255, 255, 255, 0][..])
    );
    // `xt_owner.h`: the size, the name, the version, two users, two groups, what counts and
    // what is the other way round.
    assert_eq!(bytes[112..120], [56, 0, b'o', b'w', b'n', b'e', b'r', 0]);
    assert_eq!(bytes[143], 1);
    assert_eq!(
        [144, 148, 152, 156].map(|at| number(&bytes, at)),
        [26200, 26202, 0, 0]
    );
    assert_eq!(bytes[160..168], [1, 0, 0, 0, 0, 0, 0, 0]);
    // Then the ports, as without a user.
    assert_eq!(bytes[168..174], [48, 0, b'u', b'd', b'p', 0]);
    assert_eq!((half(&bytes, 80), half(&bytes, 88)), (17, 216));

    let mask = "::ffff:ffff:0:0".parse().unwrap();
    one.to = Some(("2001:db8::5efe:1.2.3.4".parse().unwrap(), mask));
    let bytes = one.bytes(Family::V6, Chains::default());
    assert_eq!(
        bytes[16..32],
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x5e, 0xfe, 0, 0, 0, 0]
    );
    assert_eq!(bytes[56..61], [0xff, 0xff, 0xff, 0xff, 0]);
    assert_eq!(
        (&bytes[64..67], &bytes[80..84]),
        (&[0; 3][..], &b"lo\0\0"[..])
    );
}

#[test]
fn a_network_and_an_interface_are_at_their_places() {
    let mut one = Rule::new(What::Tcp(8008..=8009), Then::Accept);
    one.from = Some((IpAddr::from([172, 16, 9, 9]), 12));
    one.through = Some("lo");
    let bytes = one.bytes(Family::V4, Chains::default());
    assert_eq!(
        bytes[..16],
        [172, 16, 0, 0, 0, 0, 0, 0, 255, 240, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(bytes[16..20], *b"lo\0\0");
    assert_eq!(bytes[48..52], [255, 255, 255, 0]);
    assert_eq!((half(&bytes, 80), bytes[82]), (6, 0));
    assert_eq!(bytes[112..118], [48, 0, b't', b'c', b'p', 0]);
    assert_eq!((half(&bytes, 148), half(&bytes, 150)), (8008, 8009));

    one.from = Some(("fe80::1".parse().unwrap(), 10));
    let bytes = one.bytes(Family::V6, Chains::default());
    assert_eq!(bytes[..3], [0xfe, 0x80, 0]);
    assert_eq!(bytes[32..35], [255, 192, 0]);
    assert_eq!(bytes[64..67], *b"lo\0");
    // The protocol, and the bit that says that it counts.
    assert_eq!((half(&bytes, 128), bytes[131]), (6, 1));
}

#[test]
fn a_mask_has_as_many_bits_as_the_prefix() {
    assert_eq!(mask(0, 4), [0; 4]);
    assert_eq!(mask(13, 4), [255, 248, 0, 0]);
    assert_eq!(mask(32, 4), [255; 4]);
    assert_eq!(mask(64, 16)[7..9], [255, 0]);
}
