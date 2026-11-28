//! Unit tests of the presentation solve and the knot recorder (synthetic skeletons).
use super::*;
use crate::actor::{ActionData, Effects};
use ecstatica_formats::fant::{ev, Event};

fn e(t: i16, i: i16, a: i16, b: i16, c: i16) -> Event {
    Event { t, i, a, b, c, s: None }
}

/// Body → thigh (limb) → shin → foot, plus an arm hanging off the body.
fn body() -> Skeleton {
    let evs = vec![
        e(ev::ADD_PART_TO_THING, 0, 1, 0, 0),
        e(ev::OFFSET, 1, 0, -400, 0),
        e(ev::VECTOR1, 1, 50, 50, 50),
        e(ev::ADD_PART, 1, 2, 0, 0),
        e(ev::FLAGS, 2, 0x20, -1, 0),
        e(ev::ROTATE, 2, 16384, 0, 0),
        e(ev::VECTOR1, 2, 20, 20, 100),
        e(ev::VECTOR2, 2, 0, 0, 100),
        e(ev::ADD_PART, 2, 3, 0, 0),
        e(ev::OFFSET, 3, 0, 0, 100),
        e(ev::VECTOR1, 3, 20, 20, 100),
        e(ev::VECTOR2, 3, 0, 0, 100),
        e(ev::ADD_PART, 3, 4, 0, 0),
        e(ev::OFFSET, 4, 0, 0, 100),
        e(ev::POSITION, 4, 30, -50, 20),
        e(ev::VECTOR1, 4, 10, 10, 30),
        e(ev::ADD_PART, 1, 5, 0, 0),
        e(ev::OFFSET, 5, 60, 0, 0),
        e(ev::VECTOR1, 5, 15, 15, 80),
        e(ev::VECTOR2, 5, 0, 0, 80),
        e(ev::ADD_PART, 5, 6, 0, 0),
        e(ev::OFFSET, 6, 0, 0, 80),
        e(ev::VECTOR1, 6, 15, 15, 80),
    ];
    Skeleton::from_events("body", &evs)
}

/// A looping action swinging the arm (parts 5, 6) and stepping the foot (4), keys at uneven times.
fn swing() -> ActionData {
    ActionData::from_events(
        0,
        "swing",
        &[
            e(ev::PSEUDO_ACTION, 0, 60, 1, -1),
            e(ev::PSEUDO_KEY, 0, 9000, 0, 0),
            e(ev::ROTATE, 5, 6000, 0, 0),
            e(ev::POSITION, 4, 60, -40, 20),
            e(ev::PSEUDO_KEY, 0, 30000, 0, 0),
            e(ev::ROTATE, 5, -9000, 1000, 0),
            e(ev::ROTATE, 6, 4000, 0, 0),
            e(ev::PSEUDO_KEY, 0, 41000u16 as i16, 0, 0),
            e(ev::POSITION, 4, -20, -60, 20),
            e(ev::PSEUDO_KEY, 0, 64000u16 as i16, 0, 0),
            e(ev::ROTATE, 5, 30000, 0, 0),
            e(ev::ROTATE, 6, 0, 0, 0),
            e(ev::POSITION, 4, 30, -50, 20),
        ],
    )
}

fn frame_of(a: &Actor) -> ThingFrame {
    ThingFrame { pos: a.pos, m: rot_yxz(a.ang), ref_m: a.run.ref_m, ref_pos: a.run.ref_pos }
}

fn pp(a: &Actor) -> Vec<PP> {
    a.parts.iter().map(|q| PP { cur: q.cur, pos: q.pos, m: q.m, centre: q.centre }).collect()
}

#[test]
fn float_solve_matches_the_fixed_point_solve() {
    let mut a = Actor::new(Rc::new(body()));
    a.pos = [100.0, 0.0, 50.0];
    let mut worst = 0.0f32;
    for k in 0..40 {
        a.ang = [0.0, k as f32 * 1500.0, 0.0];
        let arm = a.skel.by_id[&5];
        a.parts[arm].cur.rotate = [k as f32 * 900.0, k as f32 * 300.0, 0.0];
        let foot = a.skel.by_id[&4];
        a.parts[foot].cur.position = [30.0 + k as f32 * 3.0, -50.0, 20.0 - k as f32];
        a.solve();
        let mut q = pp(&a);
        solve::solve(&a.skel, &mut q, &frame_of(&a));
        for (x, y) in q.iter().zip(a.parts.iter()) {
            worst = worst.max(len(sub(x.pos, y.pos))).max(len(sub(x.centre, y.centre)));
        }
    }
    // the fixed-point solve steps angles in 1/256 turns (~1.4°) and rounds to integers
    assert!(worst < 12.0, "{worst}");
}

#[test]
fn recorded_corners_reproduce_the_linear_logic() {
    let mut a = Actor::new(Rc::new(body()));
    let act = Rc::new(swing());
    let mut g = 0.0;
    a.anim = Some(Box::new(trace::AnimTrace::new(1, g)));
    a.start_action(act.clone());
    let mut look = |_: i32| None;
    let mut consistent = 0;
    for f in 0..200 {
        a.anim.as_deref_mut().unwrap().begin_frame(g);
        let mut fx = Effects::default();
        // uneven logic steps (dt = 3, sometimes 0 or 6) like the game
        let dt = [3, 3, 0, 3, 6][f % 5];
        a.advance(dt, &mut look, &mut fx);
        g += dt as f64;
        let k = knots_of(&a).expect("knots");
        let mask = limb_out_mask(&a.skel, &a.parts);
        assert!(knots_consistent(&k, &a.parts, &mask, g), "frame {f}: corners do not reproduce the logic pose");
        consistent += 1;
        // the spline passes through every recorded corner
        for (n, c) in k.pts.iter().enumerate() {
            if n + 1 < k.pts.len() && (k.ts[n + 1] - c.t).abs() < 1e-9 {
                continue;
            }
            let seg = spline::locate(&k.ts, c.t);
            let arm = a.skel.by_id[&5];
            let v = spline::eval(&seg, |j| k.pts[j].vals[arm][0]);
            assert!((v - c.vals[arm][0]).abs() < 1e-2, "corner {n} at {}: {v} vs {}", c.t, c.vals[arm][0]);
        }
    }
    assert_eq!(consistent, 200);
}

#[test]
fn spline_values_stay_between_corners() {
    // monotone: over a looped swing the arm angle never leaves the range of the two corners of
    // its segment
    let mut a = Actor::new(Rc::new(body()));
    let act = Rc::new(swing());
    a.anim = Some(Box::new(trace::AnimTrace::new(1, 0.0)));
    a.start_action(act);
    let mut look = |_: i32| None;
    let mut g = 0.0;
    let arm = a.skel.by_id[&5];
    for _ in 0..120 {
        a.anim.as_deref_mut().unwrap().begin_frame(g);
        a.advance(3, &mut look, &mut Effects::default());
        let k = knots_of(&a).expect("knots");
        for s in 0..=12 {
            let t = g + 3.0 * s as f64 / 12.0;
            let seg = spline::locate(&k.ts, t);
            if let spline::Seg::In { s: i, .. } = seg {
                let (v0, v1) = (k.pts[i].vals[arm][0], k.pts[i + 1].vals[arm][0]);
                let v = spline::eval(&seg, |j| k.pts[j].vals[arm][0]);
                assert!(v >= v0.min(v1) - 1e-2 && v <= v0.max(v1) + 1e-2, "{v} outside [{v0}, {v1}]");
            }
        }
        g += 3.0;
    }
}

#[test]
fn trace_marks_scripted_jumps() {
    let mut a = Actor::new(Rc::new(body()));
    // scene timing (flag 2): a SCRIPT_MOVE key at 30 ticks reached smoothly, then a jump (two
    // keys at the same time)
    let act = Rc::new(ActionData::from_events(
        0,
        "script",
        &[
            e(ev::PSEUDO_ACTION, 0, 100, 2, -1),
            e(ev::PSEUDO_KEY, 0, 0, 0, 0),
            e(ev::SCRIPT_MOVE, 0, 0, 0, 0),
            e(ev::PSEUDO_KEY, 0, 30, 0, 0),
            e(ev::SCRIPT_MOVE, 0, 300, 0, 0),
            e(ev::PSEUDO_KEY, 0, 30, 0, 0),
            e(ev::SCRIPT_MOVE, 0, 5000, 0, 0),
        ],
    ));
    a.anim = Some(Box::new(trace::AnimTrace::new(1, 0.0)));
    a.start_action(act);
    let mut look = |_: i32| None;
    let mut jumps = Vec::new();
    let mut g = 0.0;
    for _ in 0..15 {
        a.anim.as_deref_mut().unwrap().begin_frame(g);
        a.advance(3, &mut look, &mut Effects::default());
        g += 3.0;
        jumps.push(a.anim.as_ref().unwrap().jumped);
    }
    // frames 0..8 move smoothly towards x = 300; the frame reaching t = 30 jumps to 5000
    assert_eq!(jumps.iter().filter(|&&j| j).count(), 1, "{jumps:?}");
    assert!(jumps[9], "{jumps:?}");
    assert_eq!(a.pos[0], 5000.0);
}
