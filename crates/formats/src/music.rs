//! "Sound Images Generation 2" sequences (Tony Williams, 1992-94) as shipped in FILES/ECSTATIC
//! (parser part of `music.ts`; no synth).
//!
//! ```text
//!   u32 BE   payload length
//!   u8       1
//!   u16 LE   → pointer cell → descriptor: [ppq = 96][tempo bpm][track count][u16 LE track offsets…]
//!   tracks   parallel MIDI-like streams of  <varlen delta> <event>
//!
//! Events:  00-7F vv     note on (key, velocity)        92 pp   program
//!          8c           select MIDI channel c           95 vv   pitch bend (0x40 = centre)
//!          90 kk        note off (key)                  96 vv   volume
//!          99           note off (most recent key)      9B vv   pan
//!          91 / 98      end of track (stop / loop)      9D cc vv controller
//! ```
//! Out-of-range reads yield 0 (as `Uint8Array` reads do in the TS after integer coercion).
use crate::read::byte;
use std::collections::BTreeMap;

/// A note: start tick `t`, duration `d` ticks (≥ 1), MIDI channel, key, velocity, source track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    pub t: u32,
    pub d: u32,
    pub ch: u8,
    pub key: u8,
    pub vel: u8,
    pub track: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlKind {
    /// `a` = program number.
    Program,
    /// `a` = bend (0x40 centre).
    Bend,
    /// `a` = volume.
    Volume,
    /// `a` = pan.
    Pan,
    /// Controller `a` = number, `b` = value.
    Cc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Control {
    pub t: u32,
    pub ch: u8,
    pub kind: ControlKind,
    pub a: u8,
    pub b: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackEnd {
    Loop,
    Stop,
    Eof,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
    pub index: usize,
    pub channels: Vec<u8>,
    pub programs: Vec<u8>,
    pub notes: usize,
    pub ticks: u32,
    pub ends: TrackEnd,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tune {
    pub ppq: u32,
    pub tempo: u32,
    /// Length of the longest track in ticks.
    pub ticks: u32,
    pub seconds: f64,
    pub loops: bool,
    /// Sorted by start tick (stable).
    pub notes: Vec<Note>,
    /// Sorted by tick (stable).
    pub controls: Vec<Control>,
    pub tracks: Vec<TrackInfo>,
    /// Chunk size in bytes.
    pub bytes: usize,
    /// Unknown event byte → count.
    pub unknown: BTreeMap<u8, u32>,
}

impl Tune {
    /// Seconds per tick: `60 / (tempo * ppq)`.
    pub fn tick_seconds(&self) -> f64 {
        60.0 / (self.tempo as f64 * self.ppq as f64)
    }
}

fn arity(b: u8) -> Option<usize> {
    Some(match b {
        0x90 | 0x92 | 0x93 | 0x95 | 0x96 | 0x97 | 0x9a | 0x9b => 1,
        0x94 | 0x99 | 0x9c | 0x9e | 0x9f => 0,
        0x9d => 2,
        _ => return None,
    })
}

/// Parse a music chunk (as returned by `Game::chunk_bytes(ChunkKind::Music, slot)`).
/// Never fails: malformed input yields a short or empty tune.
pub fn parse_tune(chunk: &[u8]) -> Tune {
    let d = chunk.get(4..).unwrap_or(&[]);
    let rd16 = |i: usize| byte(d, i) as usize | (byte(d, i + 1) as usize) << 8;
    let ptr = rd16(1);
    let desc = rd16(ptr);
    let ppq = match byte(d, desc) {
        0 => 96,
        v => v as u32,
    };
    let tempo = match byte(d, desc + 1) {
        0 => 100,
        v => v as u32,
    };
    let n = byte(d, desc + 2) as usize;
    let mut tune = Tune {
        ppq,
        tempo,
        ticks: 0,
        seconds: 0.0,
        loops: false,
        notes: Vec::new(),
        controls: Vec::new(),
        tracks: Vec::new(),
        bytes: chunk.len(),
        unknown: BTreeMap::new(),
    };
    for k in 0..n {
        let mut p = rd16(desc + 3 + k * 2);
        let mut t: u32 = 0;
        let mut ch: u8 = 0;
        let mut info = TrackInfo { index: k, channels: Vec::new(), programs: Vec::new(), notes: 0, ticks: 0, ends: TrackEnd::Eof };
        // key → index into tune.notes of the open note; durations use u32::MAX as "open".
        let mut open: BTreeMap<u8, usize> = BTreeMap::new();
        let mut last: Option<usize> = None;
        const OPEN: u32 = u32::MAX;
        fn close(notes: &mut [Note], open: &mut BTreeMap<u8, usize>, idx: Option<usize>, t: u32) {
            if let Some(n) = idx.and_then(|i| notes.get_mut(i)) {
                if n.d == OPEN {
                    n.d = t.saturating_sub(n.t).max(1);
                    open.remove(&n.key);
                }
            }
        }
        while p < ptr {
            let mut delta: u32 = 0;
            loop {
                let b = byte(d, p);
                p += 1;
                delta = (delta << 7) | (b & 0x7f) as u32;
                if !(b >= 0x80 && p < ptr) {
                    break;
                }
            }
            t = t.saturating_add(delta);
            let b = byte(d, p);
            p += 1;
            if b < 0x80 {
                let vel = byte(d, p);
                p += 1;
                let cur = open.get(&b).copied();
                close(&mut tune.notes, &mut open, cur, t);
                if vel > 0 {
                    tune.notes.push(Note { t, d: OPEN, ch, key: b, vel, track: k });
                    let i = tune.notes.len() - 1;
                    open.insert(b, i);
                    last = Some(i);
                    info.notes += 1;
                }
            } else if b < 0x90 {
                ch = b & 15;
                if !info.channels.contains(&ch) {
                    info.channels.push(ch);
                }
            } else if b == 0x98 || b == 0x91 {
                info.ends = if b == 0x98 { TrackEnd::Loop } else { TrackEnd::Stop };
                break;
            } else if b == 0x90 {
                let key = byte(d, p);
                p += 1;
                let cur = open.get(&key).copied();
                close(&mut tune.notes, &mut open, cur, t);
            } else if b == 0x99 {
                close(&mut tune.notes, &mut open, last, t);
            } else if let Some(ar) = arity(b) {
                let a = byte(d, p);
                let v = byte(d, p + 1);
                p += ar;
                let kind = match b {
                    0x92 => {
                        if !info.programs.contains(&a) {
                            info.programs.push(a);
                        }
                        Some((ControlKind::Program, 0))
                    }
                    0x95 => Some((ControlKind::Bend, 0)),
                    0x96 => Some((ControlKind::Volume, 0)),
                    0x9b => Some((ControlKind::Pan, 0)),
                    0x9d => Some((ControlKind::Cc, v)),
                    _ => None,
                };
                match kind {
                    Some((kind, bb)) => tune.controls.push(Control { t, ch, kind, a, b: bb }),
                    None => *tune.unknown.entry(b).or_insert(0) += 1,
                }
            } else {
                *tune.unknown.entry(b).or_insert(0) += 1;
                break;
            }
        }
        let still: Vec<usize> = open.values().copied().collect();
        for i in still {
            close(&mut tune.notes, &mut open, Some(i), t);
        }
        info.ticks = t;
        if info.ends == TrackEnd::Loop {
            tune.loops = true;
        }
        tune.ticks = tune.ticks.max(t);
        tune.tracks.push(info);
    }
    tune.notes.sort_by_key(|n| n.t);
    tune.controls.sort_by_key(|c| c.t);
    tune.seconds = tune.ticks as f64 * tune.tick_seconds();
    tune
}
