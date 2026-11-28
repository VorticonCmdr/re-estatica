//! Floating-point skeleton solve for presented poses: the same structure as the game's fixed-point
//! [`crate::actor::Actor::solve`] (docs/re/03: part chain `M_child = M_parent·Ry·Rx·Rz(rotate)`,
//! joint = parent joint + M_parent·(parent.v2 + offset), two-bone IK with PlaceEnd / stretch /
//! auto-roll), but with exact trigonometry instead of the 256-step tables, so interpolated
//! angles turn continuously. Only used for display.
use crate::actor::{PartVals, Skeleton, FLAG_ABS, FLAG_ABS_REF, FLAG_AUTOROLL, FLAG_FIXED, FLAG_LIMB};
use crate::math::*;

/// One presented part: animated inputs and solved world transform.
#[derive(Clone, Copy, Debug, Default)]
pub struct PP {
    pub cur: PartVals,
    pub pos: V3,
    pub m: M3,
    pub centre: V3,
}

/// The thing-level inputs of a solve.
#[derive(Clone, Copy, Debug)]
pub struct ThingFrame {
    pub pos: V3,
    /// Thing matrix (from the angles or the holder's hand).
    pub m: M3,
    /// Root-motion reference frame (ABS_REF ends).
    pub ref_m: M3,
    pub ref_pos: V3,
}

/// `M·Ry(r.y)·Rx(r.x)·Rz(r.z)` (16-bit angle units, unquantised).
pub fn rot_yxz_m(m: &M3, r: V3) -> M3 {
    mul(m, &rot_yxz(r))
}

fn asin16(s: f32) -> f32 {
    s.clamp(-1.0, 1.0).asin() * (32768.0 / core::f32::consts::PI)
}

fn rot_axis(axis: u8, a: f32) -> M3 {
    let (s, c) = sin_cos16f(a);
    match axis {
        b'x' => rx(s, c),
        b'y' => ry(s, c),
        _ => rz(s, c),
    }
}

/// Solve every part of `skel` into `parts` (`parts[i].cur` are the inputs; `pos`, `m`, `centre`
/// are written; IK limbs also rewrite their stretch / knee channels in `cur` like the game).
/// Parts flagged FIXED keep the transform already in `parts`.
pub fn solve(skel: &Skeleton, parts: &mut [PP], f: &ThingFrame) {
    for &r in &skel.roots {
        if r >= parts.len() {
            continue;
        }
        let pos = add(f.pos, xf(&f.m, parts[r].cur.offset));
        solve_child(skel, parts, f, r, pos, f.m, 0);
    }
}

fn set_solved(parts: &mut [PP], c: usize, pos: V3, m: M3) {
    let p = &mut parts[c];
    p.pos = pos;
    p.m = m;
    p.centre = add(xf(&m, p.cur.v2), pos);
}

fn solve_child(skel: &Skeleton, parts: &mut [PP], f: &ThingFrame, c: usize, pos: V3, parent_m: M3, depth: usize) {
    if depth > 64 {
        return;
    }
    if parts[c].cur.flags & FLAG_LIMB != 0 {
        parts[c].pos = pos;
        parts[c].m = parent_m;
        if solve_limb(skel, parts, f, c, depth) {
            return;
        }
    }
    let m = rot_yxz_m(&parent_m, parts[c].cur.rotate);
    set_solved(parts, c, pos, m);
    solve_children(skel, parts, f, c, 0, depth);
}

fn solve_children(skel: &Skeleton, parts: &mut [PP], f: &ThingFrame, node: usize, skip: usize, depth: usize) {
    let (m, pos, v2) = (parts[node].m, parts[node].pos, parts[node].cur.v2);
    for &c in skel.parts[node].children.iter().skip(skip) {
        if c >= parts.len() {
            continue;
        }
        let base = add(v2, parts[c].cur.offset);
        let cp = add(pos, xf(&m, base));
        solve_child(skel, parts, f, c, cp, m, depth + 1);
    }
}

fn place_end(parts: &mut [PP], f: &ThingFrame, end: usize) {
    let p = parts[end];
    if p.cur.flags & FLAG_FIXED != 0 {
        return;
    }
    let (pos, m) = if p.cur.flags & FLAG_ABS == 0 {
        (add(f.pos, xf(&f.m, p.cur.position)), f.m)
    } else if p.cur.flags & FLAG_ABS_REF != 0 {
        (add(f.ref_pos, xf(&f.ref_m, p.cur.position)), f.ref_m)
    } else {
        (p.cur.position, I3)
    };
    let m = rot_yxz_m(&m, p.cur.rotate);
    set_solved(parts, end, pos, m);
}

fn solve_limb(skel: &Skeleton, parts: &mut [PP], f: &ThingFrame, root: usize, depth: usize) -> bool {
    let Some(&mid) = skel.parts[root].children.first() else {
        return false;
    };
    let Some(&end) = skel.parts.get(mid).and_then(|p| p.children.first()) else {
        return false;
    };
    if mid == root || end == root || end == mid || mid >= parts.len() || end >= parts.len() {
        return false;
    }
    place_end(parts, f, end);
    let rm = parts[root].m;
    let rpos = parts[root].pos;
    let d = sub(parts[end].pos, rpos);
    let mut l = xft(&rm, d);
    let yaw = atan2_16(l[0], l[2]);
    l = xf(&rot_axis(b'y', -yaw), l);
    let pit = atan2_16(-l[1], l[2]);
    l = xf(&rot_axis(b'x', -pit), l);
    let dist = l[2];
    let (rdef, mdef, edef) = (skel.parts[root].def, skel.parts[mid].def, skel.parts[end].def);
    let l1 = rdef.v2[2] + mdef.offset[2];
    let l2 = mdef.v2[2] + edef.offset[2];
    let (a, b);
    if l1 + l2 > dist {
        parts[root].cur.v1[2] = rdef.v1[2];
        parts[root].cur.v2[2] = rdef.v2[2];
        parts[mid].cur.offset[2] = mdef.offset[2];
        parts[mid].cur.v1[2] = mdef.v1[2];
        parts[mid].cur.v2[2] = mdef.v2[2];
        parts[end].cur.offset[2] = edef.offset[2];
        if dist.abs() < 1e-6 {
            a = 16384.0;
            b = 16384.0;
        } else if l1 == 0.0 || l2 == 0.0 {
            a = 0.0;
            b = 0.0;
        } else {
            let t = (l1 * l1 - l2 * l2) / dist * 0.5;
            let a1 = dist * 0.5 + t;
            let a2 = dist * 0.5 - t;
            a = 16384.0 - asin16(a1 / l1);
            b = 16384.0 - asin16(a2 / l2);
        }
    } else {
        a = 0.0;
        b = 0.0;
        let k = dist / (l1 + l2);
        parts[root].cur.v1[2] = rdef.v1[2] * k;
        parts[root].cur.v2[2] = rdef.v2[2] * k;
        parts[mid].cur.offset[2] = mdef.offset[2] * k;
        parts[mid].cur.v1[2] = mdef.v1[2] * k;
        parts[mid].cur.v2[2] = mdef.v2[2] * k;
        parts[end].cur.offset[2] = edef.offset[2] * k;
    }
    parts[mid].cur.rotate = [-(a + b), 0.0, 0.0];
    let mut m = mul(&mul(&rm, &rot_axis(b'y', yaw)), &rot_axis(b'x', pit));
    let mut roll = parts[root].cur.rotate[2];
    if parts[root].cur.flags & FLAG_AUTOROLL != 0 {
        let em = parts[end].m;
        let col = [em[0][2] - em[0][1], em[1][2] - em[1][1], em[2][2] - em[2][1]];
        let e = xft(&m, col);
        roll += atan2_16(e[0], -e[1]);
    }
    m = mul(&mul(&m, &rot_axis(b'z', roll)), &rot_axis(b'x', a));
    set_solved(parts, root, rpos, m);
    let mm = rot_yxz_m(&m, parts[mid].cur.rotate);
    let base = add(parts[root].cur.v2, parts[mid].cur.offset);
    let mpos = add(rpos, xf(&m, base));
    set_solved(parts, mid, mpos, mm);
    solve_children(skel, parts, f, root, 1, depth + 1);
    solve_children(skel, parts, f, mid, 1, depth + 1);
    solve_children(skel, parts, f, end, 0, depth + 1);
    true
}

/// World position of skeleton point `i` (`M·offset + centre` of its part).
pub fn point_world(skel: &Skeleton, parts: &[PP], i: usize) -> Option<V3> {
    let pt = skel.points.get(i)?;
    let p = parts.get(pt.part)?;
    Some(add(xf(&p.m, pt.offset), p.centre))
}
