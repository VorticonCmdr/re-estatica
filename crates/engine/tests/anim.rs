//! SmoothAnimation (10) / SplineInterpolation (11) on the real disc (skipped without the ISO):
//! presentation must not leak into game logic, presented poses must be rigid, attached and
//! continuous, and discontinuities must snap. `--nocapture` prints the measurements.
use ecstatica_engine::anim::solve::PP;
use ecstatica_engine::enhance::Setting;
use ecstatica_engine::math::*;
use ecstatica_engine::{key, Game, Input};

fn iso() -> Option<Vec<u8>> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../game/ecstatica.iso")).ok()
}

fn game(smooth: i32, spline: i32) -> Option<Game> {
    let mut g = Game::new_instant(iso()?).expect("boot");
    g.set_enhancement(Setting::SmoothAnimation as u32, smooth);
    g.set_enhancement(Setting::SplineInterpolation as u32, spline);
    Some(g)
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// A long scripted / randomised run (walking, turning, mode keys, attacks, view teleports via
/// the debug chords, an intro skip) at an uneven display rate; returns the state hash and RNG
/// after every 50 calls.
fn scripted_run(enh: &[(Setting, i32)], calls: usize) -> Vec<(u64, u32, u64)> {
    let Some(iso) = iso() else { return Vec::new() };
    let mut g = Game::new(iso).expect("boot");
    for &(s, v) in enh {
        g.set_enhancement(s as u32, v);
    }
    let mut rng = Rng(0x00c0_ffee);
    let mut out = Vec::new();
    let mut keys = 0u32;
    for n in 0..calls {
        if n == 200 {
            // skip the intro
            g.tick(Input { keys: key::ACTION1 }, 17);
        }
        if n % 40 == 0 {
            let r = rng.next();
            keys = match r % 9 {
                0..=2 => key::UP,
                3 => key::UP | key::LEFT,
                4 => key::RIGHT,
                5 => key::KP7,
                6 => key::DOWN,
                7 => 0,
                _ => key::UP | key::ACTION1,
            };
            if r.is_multiple_of(23) {
                keys |= key::F1 << ((r >> 8) % 12);
            }
            if r.is_multiple_of(31) {
                // Esc + F3: debug view teleport (a cut outside GameFrames)
                g.tick(Input { keys: key::ESCAPE | key::F1 << 2 }, 0);
                g.tick(Input { keys: 0 }, 0);
            }
        }
        // 60 Hz-ish, 144 Hz-ish and slow frames mixed
        let dt = [16, 17, 7, 6, 33, 16, 17, 50][(n / 13) % 8];
        let k = if n % 40 == 0 { keys } else { keys & !(0xfff << 12) };
        g.tick(Input { keys: k }, dt);
        if g.menu_open() {
            g.tick(Input { keys: key::ESCAPE }, 17);
            g.tick(Input { keys: 0 }, 17);
        }
        if n % 50 == 0 {
            out.push((g.state_hash(), g.rng_state(), g.ticks()));
        }
    }
    out
}

#[test]
fn presentation_does_not_leak_into_logic() {
    let calls: usize = std::env::var("ANIM_CALLS").ok().and_then(|s| s.parse().ok()).unwrap_or(20000);
    let base = scripted_run(&[], calls);
    if base.is_empty() {
        return;
    }
    for enh in [
        vec![(Setting::SmoothAnimation, 1)],
        vec![(Setting::SplineInterpolation, 1)],
        vec![(Setting::SmoothAnimation, 1), (Setting::SplineInterpolation, 1), (Setting::RenderScale, 1)],
    ] {
        let run = scripted_run(&enh, calls);
        assert_eq!(run.len(), base.len());
        for (k, (a, b)) in base.iter().zip(run.iter()).enumerate() {
            assert_eq!(a, b, "state diverged at sample {k} with {enh:?}");
        }
    }
    let distinct: std::collections::BTreeSet<u64> = base.iter().map(|s| s.0).collect();
    println!("{} samples identical ({} distinct states), last tick {}", base.len(), distinct.len(), base.last().unwrap().2);
}

/// Walk on the flat ground from view 17 (through views 15 and 16) with the given settings;
/// calls `f(game)` after every tick of `dt_ms`.
fn walk(g: &mut Game, ticks: usize, dt_ms: &[u32], mut f: impl FnMut(&mut Game)) {
    g.teleport_to_camera(17);
    for _ in 0..12 {
        g.tick(Input { keys: 0 }, 17);
    }
    for n in 0..ticks {
        g.tick(Input { keys: key::UP }, dt_ms[n % dt_ms.len()]);
        f(g);
    }
}

fn hero_pose(g: &Game) -> Option<&ecstatica_engine::anim::Pose> {
    let pr = &g.enh.anim;
    pr.poses.iter().find(|p| p.idx == g.hero_idx)
}

/// Joint attachment: every non-limb child's joint sits at parent joint + M_parent·(parent.v2 +
/// child.offset) of the presented inputs. Returns the largest violation.
fn attachment_error(g: &Game, parts: &[PP]) -> f32 {
    let skel = &g.hero().skel;
    let mut worst = 0.0f32;
    for (i, d) in skel.parts.iter().enumerate() {
        let Some(p) = d.parent else { continue };
        if d.cut || i >= parts.len() || p >= parts.len() {
            continue;
        }
        // limb mids and ends are placed by the IK
        let limb_child = |x: usize| skel.parts[x].parent.is_some_and(|pp| parts[pp].cur.flags & 0x20 != 0);
        if parts[p].cur.flags & 0x20 != 0 || limb_child(p) || parts[i].cur.flags & 0x20 != 0 {
            continue;
        }
        let want = add(parts[p].pos, xf(&parts[p].m, add(parts[p].cur.v2, parts[i].cur.offset)));
        worst = worst.max(len(sub(want, parts[i].pos)));
    }
    worst
}

#[test]
fn alpha_one_is_the_logic_pose_and_joints_stay_attached() {
    let Some(mut g) = game(1, 0) else { return };
    let mut worst_att = 0.0f32;
    let mut worst_in = 0.0f32;
    let mut worst_joint = 0.0f32;
    let mut checked = 0;
    walk(&mut g, 200, &[16, 17, 16], |g| {
        // α = 1 with the spline off: presented inputs are the newest logic inputs
        g.anim_pose_at(1.0);
        let snap = g.enh.anim.cur.iter().find(|s| s.idx == g.hero_idx).cloned();
        let (Some(p), Some(s)) = (hero_pose(g).cloned(), snap) else { return };
        let hero = g.hero();
        for (i, (pp, lp)) in p.parts.iter().zip(hero.parts.iter()).enumerate() {
            let m = s.out_mask.get(i).copied().unwrap_or(0);
            let (a, b) = (ecstatica_engine::anim::trace::chans(&pp.cur), ecstatica_engine::anim::trace::chans(&lp.cur));
            for c in 0..15 {
                if m & (1 << c) == 0 {
                    worst_in = worst_in.max((a[c] - b[c]).abs());
                }
            }
            // float solve vs the game's fixed-point solve of the same inputs: 1/256-turn steps
            worst_joint = worst_joint.max(len(sub(pp.pos, lp.pos)));
        }
        checked += 1;
        // attachment across α
        for k in 0..=8 {
            g.anim_pose_at(k as f32 / 8.0);
            if let Some(p) = hero_pose(g) {
                let parts = p.parts.clone();
                worst_att = worst_att.max(attachment_error(g, &parts));
            }
        }
    });
    println!("α=1: {checked} frames, max input difference {worst_in:.2e}, max joint distance float vs fixed solve {worst_joint:.2} units; attachment error across α {worst_att:.2e}");
    assert!(checked > 100);
    assert!(worst_in < 1e-2, "{worst_in}");
    assert!(worst_att < 0.05, "{worst_att}");
    // the fixed-point solve uses 1/256-turn trig and int16 rounding
    assert!(worst_joint < 25.0, "{worst_joint}");
}

/// Rotation angle (radians) between two orientation matrices.
fn rot_angle(a: &M3, b: &M3) -> f32 {
    let r = mul(a, &transpose(b));
    ((r[0][0] + r[1][1] + r[2][2] - 1.0) * 0.5).clamp(-1.0, 1.0).acos()
}

/// Angular velocity discontinuities of a few hero parts sampled at 120 Hz while walking:
/// (max, mean of |ω_k − ω_{k−1}|) in rad/s per sample, over the parts with the most motion.
fn smoothness(smooth: i32, spline: i32) -> Option<Smooth> {
    smoothness_at(smooth, spline, &[8, 8, 9], 900)
}

/// The same, sampled with display intervals `dts` (ms) for `calls` calls.
fn smoothness_at(smooth: i32, spline: i32, dts: &[u32], calls: usize) -> Option<Smooth> {
    // smooth = 0: SmoothAnimation on but every sample shows the newest logic pose (α = 1), i.e.
    // the original's stepping at 18.2 Hz, solved the same way
    let mut g = game(1, spline)?;
    let mut series: Vec<Vec<M3>> = Vec::new();
    let mut snapped: Vec<bool> = Vec::new();
    walk(&mut g, calls, dts, |g| {
        if smooth == 0 {
            // logic-rate presentation: what the original shows at each display frame
            g.anim_pose_at(1.0);
        }
        let Some(p) = hero_pose(g) else { return };
        let ms: Vec<M3> = p.parts.iter().map(|q| q.m).collect();
        let pr = &g.enh.anim;
        snapped.push(pr.snap_all || pr.cur.iter().any(|s| s.idx == g.hero_idx && s.snap));
        series.push(ms);
    });
    // samples next to a snapped frame (camera cuts, dt = 0) are left out
    let near_snap = |k: usize| (k.saturating_sub(3)..(k + 3).min(snapped.len())).any(|j| snapped[j]);
    let n = series.len();
    let parts = series.iter().map(|s| s.len()).min()?;
    let dt = dts.iter().sum::<u32>() as f32 / dts.len() as f32 / 1000.0;
    // parts driven by their own key channels: not in an IK chain (the IK's knee angle has an
    // infinite derivative at full extension, linear or not)
    let hero = g.hero();
    let limb = |i: usize| hero.parts.get(i).is_some_and(|p| p.cur.flags & 0x20 != 0);
    let in_ik = |i: usize| {
        let par = hero.skel.parts[i].parent;
        let gp = par.and_then(|p| hero.skel.parts[p].parent);
        limb(i) || par.is_some_and(limb) || gp.is_some_and(limb)
    };
    // pick the parts with the largest total rotation
    let mut tot: Vec<(f32, usize)> = (0..parts).filter(|&i| !in_ik(i)).map(|i| ((1..n).map(|k| rot_angle(&series[k][i], &series[k - 1][i])).sum::<f32>(), i)).collect();
    tot.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut jumps = Vec::new();
    let mut kinks = Vec::new();
    for &(_, i) in tot.iter().take(4) {
        let w: Vec<f32> = (1..n).map(|k| rot_angle(&series[k][i], &series[k - 1][i]) / dt).collect();
        for k in 1..w.len() {
            if !near_snap(k) {
                jumps.push((w[k] - w[k - 1]).abs());
            }
        }
        // velocity break detector: second difference of ω (a kink gives a spike of the size of
        // the velocity jump; a C1 curve only O(Δa·dt))
        for k in 2..w.len() {
            if !near_snap(k) {
                kinks.push((w[k] - 2.0 * w[k - 1] + w[k - 2]).abs());
            }
        }
    }
    jumps.sort_by(|a, b| a.total_cmp(b));
    kinks.sort_by(|a, b| a.total_cmp(b));
    let st = g.enh.anim.stats;
    Some(Smooth {
        max: *jumps.last()?,
        p99: jumps[jumps.len() * 99 / 100],
        mean: jumps.iter().sum::<f32>() / jumps.len() as f32,
        kink_max: *kinks.last()?,
        kink_p99: kinks[kinks.len() * 99 / 100],
        spline_things: st.spline_things,
        fallbacks: st.spline_fallbacks,
    })
}

#[derive(Debug, Clone, Copy)]
struct Smooth {
    max: f32,
    p99: f32,
    mean: f32,
    kink_max: f32,
    kink_p99: f32,
    spline_things: u64,
    fallbacks: u64,
}

#[test]
fn spline_reduces_velocity_discontinuities() {
    let Some(step) = smoothness(0, 0) else { return };
    let lin = smoothness(1, 0).unwrap();
    let spl = smoothness(1, 1).unwrap();
    for (name, r) in [("logic rate (no interpolation)", step), ("smooth, linear", lin), ("smooth + spline", spl)] {
        println!(
            "{name:30} 120 Hz: |Δω| max {:6.2} p99 {:6.2} mean {:5.3} rad/s | velocity breaks |Δ²ω| max {:6.2} p99 {:6.2} | spline things {} fallbacks {}",
            r.max, r.p99, r.mean, r.kink_max, r.kink_p99, r.spline_things, r.fallbacks
        );
    }
    // the same walk sampled at 1000 Hz: a velocity break keeps its size at any sampling rate, a
    // continuous velocity changes by O(a·dt) per sample
    let lin_hi = smoothness_at(1, 0, &[1], 6000).unwrap();
    let spl_hi = smoothness_at(1, 1, &[1], 6000).unwrap();
    for (name, r) in [("smooth, linear @1000 Hz", lin_hi), ("smooth + spline @1000 Hz", spl_hi)] {
        println!("{name:30} |Δω| max {:6.2} p99 {:6.3} mean {:6.4} rad/s", r.max, r.p99, r.mean);
    }
    assert!(lin.mean < step.mean, "interpolation smooths the stepping");
    assert!(spl.max < step.max * 0.5, "spline vs logic-rate stepping: {spl:?} vs {step:?}");
    assert!(spl_hi.max < lin_hi.max * 0.5, "velocity breaks: spline {spl_hi:?} vs linear {lin_hi:?}");
    assert!(spl.fallbacks * 10 < spl.spline_things.max(1), "spline falls back too often: {spl:?}");
}

/// IK ends (feet / hands placed by the two-bone IK) of the hero: part indices.
fn ik_ends(g: &Game) -> Vec<usize> {
    let h = g.hero();
    let mut v = Vec::new();
    for (r, p) in h.parts.iter().enumerate() {
        if p.cur.flags & 0x20 == 0 {
            continue;
        }
        let mid = h.skel.parts[r].children.first().copied();
        if let Some(end) = mid.and_then(|m| h.skel.parts[m].children.first().copied()) {
            v.push(end);
        }
    }
    v
}

/// Foot slide while walking: within planted phases (an IK end that moves < 4 units per logic
/// frame for ≥ 3 frames at the logic poses) the largest distance of the presented end from its
/// planted position, over all display samples.
fn foot_slide(spline: i32) -> Option<(f32, usize)> {
    let mut g = game(1, spline)?;
    let ends = ik_ends(&g);
    // per display sample: (capture, ends' presented positions, ends' logic-pose positions)
    let mut rows: Vec<(u64, Vec<V3>, Vec<V3>)> = Vec::new();
    walk(&mut g, 900, &[8, 8, 9], |g| {
        let Some(p) = hero_pose(g).cloned() else { return };
        let cap = g.enh.anim.stats.captures;
        let pres: Vec<V3> = ends.iter().map(|&e| p.parts[e].pos).collect();
        let a = g.enh.anim.alpha;
        g.anim_pose_at(1.0);
        let logic: Vec<V3> = ends.iter().map(|&e| hero_pose(g).map_or([0.0; 3], |q| q.parts[e].pos)).collect();
        g.anim_pose_at(a);
        rows.push((cap, pres, logic));
    });
    let mut worst = 0.0f32;
    let mut phases = 0;
    for (k, _) in ends.iter().enumerate() {
        // logic positions per capture
        let mut caps: Vec<(u64, V3)> = Vec::new();
        for r in &rows {
            if caps.last().is_none_or(|c| c.0 != r.0) {
                caps.push((r.0, r.2[k]));
            }
        }
        let mut i = 0;
        while i + 1 < caps.len() {
            let mut j = i;
            while j + 1 < caps.len() && len(sub(caps[j + 1].1, caps[i].1)) < 4.0 {
                j += 1;
            }
            if j >= i + 3 {
                phases += 1;
                let anchor = caps[i].1;
                // display samples strictly inside the phase (presented time lags one frame)
                let (c0, c1) = (caps[i + 1].0, caps[j].0);
                for r in rows.iter().filter(|r| r.0 > c0 && r.0 <= c1) {
                    worst = worst.max(len(sub(r.1[k], anchor)));
                }
            }
            i = j + 1;
        }
    }
    Some((worst, phases))
}

#[test]
fn planted_feet_do_not_slide() {
    let Some(lin) = foot_slide(0) else { return };
    let spl = foot_slide(1).unwrap();
    println!("planted IK ends: linear max slide {:.2} units over {} phases, spline {:.2} units over {} phases", lin.0, lin.1, spl.0, spl.1);
    assert!(lin.1 >= 4 && spl.1 >= 4, "walk has planted phases");
    assert!(lin.0 < 8.0, "{lin:?}");
    assert!(spl.0 < 8.0, "{spl:?}");
}

#[test]
fn camera_cut_and_dt0_frames_snap() {
    let Some(mut g) = game(1, 1) else { return };
    g.teleport_to_camera(17);
    for _ in 0..12 {
        g.tick(Input { keys: 0 }, 17);
    }
    let mut cuts_seen = 0;
    let mut blended = 0;
    for n in 0..4000 {
        let cuts = g.cuts;
        let cam = g.cam;
        let caps = g.enh.anim.stats.captures;
        // walk, turning now and then so the hero roams across views
        let keys = key::UP;
        let _ = n;
        g.tick(Input { keys }, 16);
        let ran = g.enh.anim.stats.captures != caps;
        if ran && g.cuts != cuts {
            cuts_seen += 1;
            assert_ne!(g.cam, cam);
            let pr = &g.enh.anim;
            assert!(pr.snap_all, "cut frame must not blend");
            assert_eq!(g.anim_alpha(), 1.0);
            // presented = newest logic inputs
            for (s, p) in pr.cur.iter().zip(pr.poses.iter()) {
                assert_eq!(p.frame.map(|f| f.pos), Some(s.held_m.map_or(s.pos, |_| p.frame.unwrap().pos)));
                for (a, b) in p.parts.iter().zip(s.parts.iter()) {
                    assert!((a.cur.offset[0] - b.cur.offset[0]).abs() < 1e-3);
                }
            }
            // the dt = 0 frame after the view load snaps too
            let caps = g.enh.anim.stats.captures;
            while g.enh.anim.stats.captures == caps {
                g.tick(Input { keys }, 16);
            }
            assert!(g.enh.anim.snap_all, "dt = 0 frame");
        } else if ran && !g.enh.anim.snap_all {
            blended += 1;
        }
        if cuts_seen >= 3 {
            break;
        }
    }
    println!("{cuts_seen} cuts crossed, {blended} blended frames");
    assert!(cuts_seen >= 1, "no camera cut while walking");
    assert!(blended > 20);
}

#[test]
fn scene_starts_snap() {
    let Some(iso) = iso() else { return };
    let mut g = Game::new(iso).expect("boot");
    g.set_enhancement(Setting::SmoothAnimation as u32, 1);
    g.set_enhancement(Setting::SplineInterpolation as u32, 1);
    let mut checked = 0;
    for _ in 0..3000 {
        let log = g.scene_log.len();
        let caps = g.enh.anim.stats.captures;
        g.tick(Input { keys: 0 }, 17);
        if g.scene_log.len() == log || g.enh.anim.stats.captures == caps {
            continue;
        }
        let pr = &g.enh.anim;
        for &(_, sc, _) in &g.scene_log[log..] {
            for s in pr.cur.iter().filter(|s| s.scene == Some(sc)) {
                let was = pr.prev.iter().find(|p| p.idx == s.idx);
                // a thing that was drawn before the scene took it over must not be blended
                if was.is_some_and(|p| p.scene != Some(sc)) {
                    assert!(s.snap || pr.snap_all, "thing {} blended across the start of scene {sc}", s.idx);
                    checked += 1;
                }
            }
        }
    }
    println!("{checked} things checked at scene starts");
    assert!(checked >= 1);
}

#[test]
fn renders_every_call_only_with_smooth_animation() {
    let Some(mut g) = game(0, 0) else { return };
    g.tick(Input { keys: 0 }, 17);
    assert!(!g.wants_display_rate());
    // without SmoothAnimation, calls between GameFrames draw nothing
    let presents = g.enh.anim.stats.presents;
    let mut changed = 0;
    let mut last = g.framebuffer().to_vec();
    for _ in 0..30 {
        g.tick(Input { keys: key::UP }, 6);
        if g.framebuffer() != &last[..] {
            changed += 1;
            last = g.framebuffer().to_vec();
        }
    }
    assert_eq!(g.enh.anim.stats.presents, presents);
    assert!(changed <= 11, "frames change at most once per GameFrame: {changed}");
    g.set_enhancement(Setting::SmoothAnimation as u32, 1);
    assert!(g.wants_display_rate());
    g.tick(Input { keys: key::UP }, 17);
    let p0 = g.enh.anim.stats.presents;
    let mut distinct = 0;
    let mut last = g.framebuffer().to_vec();
    for _ in 0..30 {
        g.tick(Input { keys: key::UP }, 6);
        if g.framebuffer() != &last[..] {
            distinct += 1;
            last = g.framebuffer().to_vec();
        }
    }
    assert_eq!(g.enh.anim.stats.presents - p0, 30, "a presented frame per call");
    println!("30 calls of 6 ms: {changed} distinct frames without, {distinct} with SmoothAnimation");
    assert!(distinct > 20);
}
