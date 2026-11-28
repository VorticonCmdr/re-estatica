//! Synthetic malformed inputs (no disc needed).
use ecstatica_formats::actor::*;
use ecstatica_formats::fant::{ev, Event, Fant};
use ecstatica_formats::image::{decode_mhwanh, decode_view};
use ecstatica_formats::music::parse_tune;
use ecstatica_formats::{Error, Iso};

fn e(t: i16, i: i16, a: i16, b: i16, c: i16) -> Event {
    Event { t, i, a, b, c, s: None }
}

#[test]
fn empty_and_garbage() {
    assert!(Iso::new(&[][..]).is_err());
    assert!(Iso::new(vec![0u8; 40000]).is_err());
    assert!(matches!(Fant::parse(b"FAN", 0), Err(Error::BadSignature { .. })));
    assert!(Fant::parse(b"FANT\0\0", 0).is_err());
    assert!(Fant::parse(b"FANT", 999).is_err());
    assert!(decode_view(&[1, 2, 3]).is_err());
    assert!(decode_mhwanh(&[]).is_err());
    let t = parse_tune(&[]);
    assert!(t.notes.is_empty());
    let t = parse_tune(&[0xff; 64]);
    assert!(t.ticks < u32::MAX);
}

#[test]
fn view_header_lies() {
    let mut b = vec![0u8; 20];
    b[2..6].copy_from_slice(&u32::MAX.to_le_bytes());
    b[6..10].copy_from_slice(&u32::MAX.to_le_bytes());
    b[10] = (200 << 2) | 3; // run of 200 at 0
    let v = decode_view(&b).unwrap();
    assert_eq!(v.colour.len(), 64000);
    assert!(v.trailer.is_empty());
}

#[test]
fn weird_skeleton() {
    // Self-parented part, limb flags on a leaf, missing parents, duplicate ids.
    let evs = vec![
        e(ev::ADD_PART_TO_THING, 0, 1, 0, 0),
        e(ev::ADD_PART, 1, 1, 0, 0),
        e(ev::ADD_PART, 9, 2, 0, 0),
        e(ev::FLAGS, 1, 0x20, 0, 0),
        e(ev::FLAGS, 2, 0x20, 0, 0),
        e(ev::ADD_PART, 2, 3, 0, 0),
        e(ev::ADD_PART, 3, 4, 0, 0),
        e(ev::POSITION, 4, 100, 100, 100),
        e(ev::OFFSET, 3, 0, 50, 0),
        e(ev::OFFSET, 4, 0, 50, 0),
        e(ev::COLOUR_TRIANGLE, 0, 1, 2, 3),
        e(ev::OFFSET_POINT, 7, 1, 2, 3),
    ];
    let a = build_actor(0, "w", &evs, |i| i.to_string());
    let s = solve_pose(&a, &base_pose(&a), true);
    assert!(s.values().all(|v| v.t.iter().all(|x| x.is_finite())));
    // Pose missing parts entirely.
    let s = solve_pose(&a, &Pose::new(), true);
    assert!(s.is_empty());
}

#[test]
fn sampling_edges() {
    let tr = Track { kind: ev::ROTATE, part: 0, times: vec![], values: vec![] };
    assert!(sample_track(&tr, 0.0, 0.0, [0.0; 3], true).is_none());
    let tr = Track { kind: ev::ROTATE, part: 0, times: vec![100.0], values: vec![[65000.0, 0.0, 0.0]] };
    let v = sample_track(&tr, 50.0, 0.0, [0.0; 3], true).unwrap();
    assert!((v[0] - (-268.0)).abs() < 1e-9, "shortest arc: {v:?}");
    assert_eq!(shade_index(0, 300), 31);
    assert_eq!(shade_index(15, -300), 255); // ramp 8 * 32 clamps to 255
    assert_eq!(shade_index(1, -300), 32);
}
