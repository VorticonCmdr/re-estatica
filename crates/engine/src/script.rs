//! The "slang" script VM (docs/re/06-script-vm.md).
//!
//! Token words: `0x0NNN` keyword, `0x1…0x9NNN` name references (top nibble = name table:
//! 2 thing/actor, 3 action, 4 scene, 7 code, 8 repertoire, 9 map area), `0xENNN` inline string,
//! `0xFNNN` number (12-bit signed). The interpreter here does the control flow (IF / ELSEIF / ELSE /
//! ENDIF / NOT), argument decoding, ExecuteCode recursion with a depth limit and a per-frame
//! instruction budget; every other keyword is handed to a [`Host`] (the game).
use ecstatica_formats::fant::Code;

/// What a keyword is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// IF / ELSE / ELSEIF / ENDIF / NOT.
    Ctrl,
    /// Statement (dispatch table 0x305c3).
    Stmt,
    /// Condition (table 0x31753, evaluated by 0x2ff08).
    Cond,
}

/// Implementation status in this engine (shown on the debug page and in the coverage test).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Semantics documented in docs/re and implemented.
    Done,
    /// Implemented with inferred semantics (`// PROVISIONAL:` at the handler).
    Provisional,
    /// Accepted, counted, does nothing (undocumented or meaningless here).
    NoOp,
}

#[derive(Clone, Copy, Debug)]
pub struct Keyword {
    pub tok: u16,
    pub name: &'static str,
    pub kind: Kind,
    /// Statement handler / condition entry VA in ECST8MEG (0 = condition table entry).
    pub handler: u32,
    pub status: Status,
}

macro_rules! kw {
    ($t:expr, $n:expr, $k:ident, $h:expr, $s:ident) => {
        Keyword { tok: $t, name: $n, kind: Kind::$k, handler: $h, status: Status::$s }
    };
}

pub mod tok {
    pub const IF: u16 = 0x03;
    pub const ELSE: u16 = 0x04;
    pub const ELSEIF: u16 = 0x05;
    pub const ENDIF: u16 = 0x06;
    pub const PLAY_SCENE: u16 = 0x07;
    pub const STARTED: u16 = 0x08;
    pub const NOT_STARTED: u16 = 0x09;
    pub const FINISHED: u16 = 0x0a;
    pub const NOT_FINISHED: u16 = 0x0b;
    pub const REPEAT_SCENE: u16 = 0x0c;
    pub const ANY_KEY: u16 = 0x0d;
    pub const FACING_NORTH: u16 = 0x0e;
    pub const FACING_SOUTH: u16 = 0x0f;
    pub const FACING_EAST: u16 = 0x10;
    pub const FACING_WEST: u16 = 0x11;
    pub const NOT_PLAYING: u16 = 0x12;
    pub const NO_KEY: u16 = 0x13;
    pub const DRAW_SCENE: u16 = 0x14;
    pub const DRAW_ROOF: u16 = 0x15;
    pub const IN_RIGHT_HAND: u16 = 0x16;
    pub const IN_LEFT_HAND: u16 = 0x17;
    pub const ACTIVATED_BELOW: u16 = 0x18;
    pub const NOT: u16 = 0x19;
    pub const CHECK_ACTOR: u16 = 0x1a;
    pub const FORCE_ACTION: u16 = 0x1b;
    pub const SUBTITLE: u16 = 0x1c;
    pub const SCENE_FLAGGED: u16 = 0x1d;
    pub const SET_SCENE_FLAG: u16 = 0x1e;
    pub const CLEAR_SCENE_FLAG: u16 = 0x1f;
    pub const CLEAR_SUBTITLES: u16 = 0x20;
    pub const CAMERA_WAS_OFF: u16 = 0x21;
    pub const REP_IS: u16 = 0x22;
    pub const MAKE_REP: u16 = 0x23;
    pub const MAP_AREA_HEIGHT: u16 = 0x24;
    pub const START_TUNE: u16 = 0x25;
    pub const STOP_TUNE: u16 = 0x26;
    pub const PUT_GRAPHIC: u16 = 0x27;
    pub const FEMALE: u16 = 0x28;
    pub const CLEAR_GRAPHIC: u16 = 0x29;
    pub const LOAD_GRAPHIC: u16 = 0x2a;
    pub const KEY1: u16 = 0x2b;
    pub const KEY3: u16 = 0x2c;
    pub const KEY1OR3: u16 = 0x2d;
    pub const SWAP_HANDS: u16 = 0x2e;
    pub const LEFT_HAND_FREE: u16 = 0x2f;
    pub const RIGHT_HAND_FREE: u16 = 0x30;
    pub const RENDER_VIEWS: u16 = 0x31;
    pub const FADE_OUT_TUNE: u16 = 0x32;
    pub const CANT_BE_HIT: u16 = 0x33;
    pub const CAN_BE_HIT: u16 = 0x34;
    pub const HIT_POINTS_ABOVE: u16 = 0x35;
    pub const MAKE_HIDDEN: u16 = 0x36;
    pub const MAKE_VISIBLE: u16 = 0x37;
    pub const QUIT_TO_DOS: u16 = 0x38;
    pub const REMOVE_ALL_GRAPHICS: u16 = 0x39;
    pub const MAKE_DEAD: u16 = 0x3a;
    pub const ADJUST_HIT_POINTS: u16 = 0x3b;
    pub const CAUSE_GET_HIT: u16 = 0x3c;
    pub const SET_FULL_HIT_POINTS: u16 = 0x3d;
    pub const EXECUTE_CODE: u16 = 0x3e;
    pub const PART_IS: u16 = 0x3f;
    pub const BLOCK_ACTOR: u16 = 0x40;
    pub const BLOCK_WANDERERS: u16 = 0x41;
    pub const BLOCK_ALL: u16 = 0x42;
    pub const SET_HIT_POINTS: u16 = 0x43;
    pub const FORCE_ESCAPE: u16 = 0x44;
    pub const SET_HIT_PT_X100: u16 = 0x45;
    pub const SET_FULL_HIT_PT_X100: u16 = 0x46;
    pub const HIT_PTS_ABOVE_X10: u16 = 0x47;
    pub const PLAY_END_SCENE: u16 = 0x48;
    pub const EXECUTE_ACTOR_CODE: u16 = 0x49;
}

/// The keyword table, exact from docs/re/06 rev 3 (token → name → handler; 0x0b, 0x18, 0x26,
/// 0x2a, 0x38, 0x3f, 0x41 as corrected there). Tokens 0x00–0x02 are not keywords.
/// Status: Done = effect documented in docs/re/06 and implemented as written; Provisional = part
/// of it depends on something not documented or not reproducible here (see host.rs); NoOp =
/// editor-only keywords (DrawScene/DrawRoof/RenderViews raise an error in the game).
pub const KEYWORDS: &[Keyword] = &[
    kw!(0x03, "IF", Ctrl, 0x3071c, Done),
    kw!(0x04, "ELSE", Ctrl, 0x31454, Done),
    kw!(0x05, "ELSEIF", Ctrl, 0x31454, Done),
    kw!(0x06, "ENDIF", Ctrl, 0x30dfb, Done),
    kw!(0x07, "PlayScene", Stmt, 0x307f3, Done),
    kw!(0x08, "Started", Cond, 0, Done),
    kw!(0x09, "NotStarted", Cond, 0, Done),
    kw!(0x0a, "Finished", Cond, 0, Done),
    kw!(0x0b, "NotFinished", Cond, 0, Done),
    kw!(0x0c, "RepeatScene", Stmt, 0x3086a, Done),
    kw!(0x0d, "AnyKeyPressed", Cond, 0, Provisional),
    kw!(0x0e, "FacingNorth", Cond, 0, Done),
    kw!(0x0f, "FacingSouth", Cond, 0, Done),
    kw!(0x10, "FacingEast", Cond, 0, Done),
    kw!(0x11, "FacingWest", Cond, 0, Done),
    kw!(0x12, "NotPlaying", Cond, 0, Done),
    kw!(0x13, "NoKeyPressed", Cond, 0, Provisional),
    kw!(0x14, "DrawScene", Stmt, 0x3091e, NoOp),
    kw!(0x15, "DrawRoof", Stmt, 0x3092d, NoOp),
    kw!(0x16, "InRightHand", Cond, 0, Done),
    kw!(0x17, "InLeftHand", Cond, 0, Done),
    kw!(0x18, "ActivatedBelow", Cond, 0, Done),
    kw!(0x19, "NOT", Ctrl, 0, Done),
    kw!(0x1a, "CheckActor", Cond, 0, Provisional),
    kw!(0x1b, "ForceAction", Stmt, 0x30934, Done),
    kw!(0x1c, "Subtitle", Stmt, 0x30a0a, Provisional),
    kw!(0x1d, "SceneFlagged", Cond, 0, Done),
    kw!(0x1e, "SetSceneFlag", Stmt, 0x30bb3, Done),
    kw!(0x1f, "ClearSceneFlag", Stmt, 0x30bd8, Done),
    kw!(0x20, "ClearSubtitles", Stmt, 0x30ba4, Done),
    kw!(0x21, "CameraWasOff", Cond, 0, Done),
    kw!(0x22, "RepIs", Cond, 0, Done),
    kw!(0x23, "MakeRep", Stmt, 0x30997, Done),
    kw!(0x24, "MapAreaHeight", Stmt, 0x30bfd, Done),
    kw!(0x25, "StartTune", Stmt, 0x30c8c, Done),
    kw!(0x26, "StopTune", Stmt, 0x30d4b, Done),
    kw!(0x27, "PutGraphic", Stmt, 0x30fa6, Done),
    kw!(0x28, "Female", Cond, 0, Done),
    kw!(0x29, "ClearGraphic", Stmt, 0x31219, Done),
    kw!(0x2a, "LoadGraphic", Stmt, 0x31327, Done),
    kw!(0x2b, "Key1Pressed", Cond, 0, Provisional),
    kw!(0x2c, "Key3Pressed", Cond, 0, Provisional),
    kw!(0x2d, "Key1or3Pressed", Cond, 0, Provisional),
    kw!(0x2e, "SwapHands", Stmt, 0x30d93, Done),
    kw!(0x2f, "LeftHandFree", Cond, 0, Done),
    kw!(0x30, "RightHandFree", Cond, 0, Done),
    kw!(0x31, "RenderViews", Stmt, 0x3144a, NoOp),
    kw!(0x32, "FadeOutTune", Stmt, 0x30d71, Done),
    kw!(0x33, "CantBeHit", Stmt, 0x30df3, Done),
    kw!(0x34, "CanBeHit", Stmt, 0x30e24, Done),
    kw!(0x35, "HitPointsAbove", Cond, 0, Done),
    kw!(0x36, "MakeHidden", Stmt, 0x30e2e, Done),
    kw!(0x37, "MakeVisible", Stmt, 0x30e42, Done),
    kw!(0x38, "QuitToDos", Stmt, 0x30f2d, Provisional),
    kw!(0x39, "RemoveAllGraphics", Stmt, 0x30f5e, Done),
    kw!(0x3a, "MakeDead", Stmt, 0x309dc, Done),
    kw!(0x3b, "AdjustHitPoints", Stmt, 0x30e62, Done),
    kw!(0x3c, "CauseGetHit", Stmt, 0x30e56, Done),
    kw!(0x3d, "SetFullHitPoints", Stmt, 0x30eb3, Done),
    kw!(0x3e, "ExecuteCode", Stmt, 0x30775, Done),
    kw!(0x3f, "PartIs", Cond, 0, Done),
    kw!(0x40, "BlockActor", Stmt, 0x30eaa, Done),
    kw!(0x41, "BlockWanderers", Stmt, 0, Done),
    kw!(0x42, "BlockAll", Stmt, 0, Done),
    kw!(0x43, "SetHitPoints", Stmt, 0x30ee8, Done),
    kw!(0x44, "ForceEscapeKey", Stmt, 0x30f3c, Done),
    kw!(0x45, "SetHitPtX100", Stmt, 0x30ee8, Done),
    kw!(0x46, "SetFullHitPtX100", Stmt, 0x30eb3, Done),
    kw!(0x47, "HitPtsAboveX10", Cond, 0, Done),
    kw!(0x48, "PlayEndScene", Stmt, 0x308fc, Done),
    kw!(0x49, "ExecuteActorCode", Stmt, 0x307aa, Done),
];

/// Highest keyword token + 1.
pub const TOKENS: usize = 0x4a;

pub fn keyword(t: u16) -> Option<&'static Keyword> {
    KEYWORDS.iter().find(|k| k.tok == t)
}

/// Name-reference tables (top nibble of the token).
pub mod refk {
    pub const PART: u8 = 1;
    pub const THING: u8 = 2;
    pub const ACTION: u8 = 3;
    pub const SCENE: u8 = 4;
    pub const CODE: u8 = 7;
    pub const REP: u8 = 8;
    pub const MAP_AREA: u8 = 9;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arg {
    /// Name reference: (table, index).
    Ref(u8, u16),
    Num(i32),
    Str(String),
}

impl Arg {
    pub fn num(&self) -> Option<i32> {
        match self {
            Arg::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn reference(&self, table: u8) -> Option<usize> {
        match self {
            Arg::Ref(t, i) if *t == table => Some(*i as usize),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Arg::Str(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Kw(u16),
    Arg(Arg),
}

/// A code decoded into ops.
#[derive(Clone, Debug, Default)]
pub struct Compiled {
    pub ops: Vec<Op>,
}

impl Compiled {
    /// `literals` are the raw literal bytes as stored (16-bit words, so each byte pair is
    /// swapped); `source` = the code's source lines, used to recover the last character of
    /// odd-length strings (the formats crate truncates the padded word).
    pub fn new(tokens: &[u16], literals: &[Vec<u8>]) -> Compiled {
        Compiled::with_source(tokens, literals, &[])
    }

    pub fn with_source(tokens: &[u16], literals: &[Vec<u8>], source: &[String]) -> Compiled {
        let quoted: Vec<String> = source
            .join("\n")
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect();
        let mut lit = literals.iter();
        let ops = tokens
            .iter()
            .map(|&t| match t >> 12 {
                0 => Op::Kw(t),
                0xe => Op::Arg(Arg::Str(
                    lit.next().map(|b| decode_literal(b, &quoted)).unwrap_or_default(),
                )),
                0xf => Op::Arg(Arg::Num((((t & 0xfff) as i32) << 20) >> 20)),
                n => Op::Arg(Arg::Ref(n as u8, t & 0xfff)),
            })
            .collect();
        Compiled { ops }
    }

    pub fn from_code(c: &Code) -> Compiled {
        Compiled::with_source(&c.tokens, &c.literals, &c.lines)
    }
}

/// Un-swap a literal's byte pairs; drop the NUL terminator; complete an odd-length string from
/// the matching quoted source text.
fn decode_literal(b: &[u8], quoted: &[String]) -> String {
    let mut out: Vec<u8> = (0..b.len()).filter_map(|i| b.get(i ^ 1).copied()).collect();
    if b.len() % 2 == 1 {
        // the last decoded char's partner byte was cut off; out ends with the stored NUL
        out.pop();
        let prefix: String = out.iter().map(|&c| c as char).collect();
        if let Some(q) = quoted.iter().find(|q| q.starts_with(&prefix) && q.len() > prefix.len()) {
            return q.clone();
        }
    }
    while out.last() == Some(&0) {
        out.pop();
    }
    out.iter().map(|&c| c as char).collect()
}

/// What a statement asks the interpreter to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Next,
    /// Run code `.0` with thing `.1` and part `.2`, then continue.
    Call(usize, usize, i32),
}

/// The game side of the VM.
pub trait Host {
    fn condition(&mut self, tok: u16, args: &[Arg], thing: usize, part: i32) -> bool;
    fn statement(&mut self, tok: u16, args: &[Arg], thing: usize, part: i32, code: usize) -> Flow;
}

/// ExecuteCode nesting limit.
pub const MAX_DEPTH: u32 = 16;
/// Statements + conditions per frame before the VM gives up for the rest of the frame.
pub const FRAME_BUDGET: u32 = 50_000;

/// Interpreter state: statistics and the per-frame budget.
#[derive(Clone, Debug)]
pub struct Vm {
    /// Executions per keyword token.
    pub hits: [u64; TOKENS],
    /// Tokens that are not keywords / out of range.
    pub bad_tokens: u64,
    /// Conditions found where a statement was expected (skipped).
    pub stray_conditions: u64,
    pub depth_exceeded: u64,
    pub budget_exceeded: u64,
    pub missing_codes: u64,
    pub codes_run: u64,
    budget: u32,
}

impl Default for Vm {
    fn default() -> Self {
        Vm {
            hits: [0; TOKENS],
            bad_tokens: 0,
            stray_conditions: 0,
            depth_exceeded: 0,
            budget_exceeded: 0,
            missing_codes: 0,
            codes_run: 0,
            budget: FRAME_BUDGET,
        }
    }
}

fn args_at(ops: &[Op], mut pc: usize) -> (Vec<Arg>, usize) {
    let mut out = Vec::new();
    while let Some(Op::Arg(a)) = ops.get(pc) {
        out.push(a.clone());
        pc += 1;
    }
    (out, pc)
}

impl Vm {
    /// Start a new frame (refill the instruction budget).
    pub fn new_frame(&mut self) {
        self.budget = FRAME_BUDGET;
    }

    fn spend(&mut self) -> bool {
        if self.budget == 0 {
            self.budget_exceeded += 1;
            return false;
        }
        self.budget -= 1;
        true
    }

    fn count(&mut self, t: u16) {
        match self.hits.get_mut(t as usize) {
            Some(h) => *h += 1,
            None => self.bad_tokens += 1,
        }
    }

    /// ExecCode (0x305b1): run code `code` with thing `thing` (and part id `part`) as context.
    pub fn run(&mut self, codes: &[Compiled], code: usize, thing: usize, part: i32, host: &mut dyn Host) {
        self.run_depth(codes, code, thing, part, host, 0);
    }

    fn run_depth(
        &mut self,
        codes: &[Compiled],
        code: usize,
        thing: usize,
        part: i32,
        host: &mut dyn Host,
        depth: u32,
    ) {
        if depth >= MAX_DEPTH {
            self.depth_exceeded += 1;
            return;
        }
        let Some(c) = codes.get(code) else {
            self.missing_codes += 1;
            return;
        };
        self.codes_run += 1;
        let ops = &c.ops;
        let mut pc = 0;
        while pc < ops.len() {
            if self.budget == 0 {
                self.budget_exceeded += 1;
                return;
            }
            let t = match &ops[pc] {
                Op::Kw(t) => *t,
                Op::Arg(_) => {
                    // operand without a keyword: skip
                    self.bad_tokens += 1;
                    pc += 1;
                    continue;
                }
            };
            match t {
                tok::IF => {
                    self.count(t);
                    let (ok, next) = self.eval(ops, pc + 1, thing, part, host);
                    pc = if ok { next } else { self.next_branch(ops, next, thing, part, host) };
                }
                tok::ELSE | tok::ELSEIF => {
                    // reached at the end of a taken branch: skip to the matching ENDIF
                    self.count(t);
                    pc = skip_to_endif(ops, pc + 1);
                }
                tok::ENDIF => {
                    self.count(t);
                    pc += 1;
                }
                _ => match keyword(t) {
                    Some(k) if k.kind == Kind::Stmt => {
                        if !self.spend() {
                            return;
                        }
                        self.count(t);
                        let (args, next) = args_at(ops, pc + 1);
                        if let Flow::Call(c2, th, pt) = host.statement(t, &args, thing, part, code) {
                            self.run_depth(codes, c2, th, pt, host, depth + 1);
                        }
                        pc = next;
                    }
                    Some(_) => {
                        // a condition / NOT outside IF: skipped with its operands
                        self.count(t);
                        self.stray_conditions += 1;
                        pc = args_at(ops, pc + 1).1;
                    }
                    None => {
                        self.bad_tokens += 1;
                        pc = args_at(ops, pc + 1).1;
                    }
                },
            }
        }
    }

    /// Evaluate the condition starting at `pc` (0x2ff08): any number of NOT prefixes, then one
    /// condition keyword with its operands. Returns (value, pc after it).
    fn eval(&mut self, ops: &[Op], mut pc: usize, thing: usize, part: i32, host: &mut dyn Host) -> (bool, usize) {
        let mut negate = false;
        while let Some(Op::Kw(tok::NOT)) = ops.get(pc) {
            self.count(tok::NOT);
            negate = !negate;
            pc += 1;
        }
        let Some(Op::Kw(t)) = ops.get(pc) else {
            self.bad_tokens += 1;
            return (false, pc);
        };
        let t = *t;
        if !self.spend() {
            return (false, pc);
        }
        match keyword(t) {
            Some(k) if k.kind == Kind::Cond => {
                self.count(t);
                let (args, next) = args_at(ops, pc + 1);
                (host.condition(t, &args, thing, part) != negate, next)
            }
            _ => {
                // not a condition: treat as false, do not consume it
                self.bad_tokens += 1;
                (false, pc)
            }
        }
    }

    /// 0x2feab: from a false condition, find the next ELSEIF (evaluate it) / ELSE / ENDIF at the
    /// same depth; returns where execution continues.
    fn next_branch(&mut self, ops: &[Op], mut pc: usize, thing: usize, part: i32, host: &mut dyn Host) -> usize {
        let mut depth = 0u32;
        while pc < ops.len() {
            match ops[pc] {
                Op::Kw(tok::IF) => depth += 1,
                Op::Kw(tok::ENDIF) => {
                    if depth == 0 {
                        self.count(tok::ENDIF);
                        return pc + 1;
                    }
                    depth -= 1;
                }
                Op::Kw(tok::ELSE) if depth == 0 => {
                    self.count(tok::ELSE);
                    return pc + 1;
                }
                Op::Kw(tok::ELSEIF) if depth == 0 => {
                    self.count(tok::ELSEIF);
                    let (ok, next) = self.eval(ops, pc + 1, thing, part, host);
                    if ok {
                        return next;
                    }
                    pc = next;
                    continue;
                }
                _ => {}
            }
            pc += 1;
        }
        pc
    }
}

/// Skip forward to just after the ENDIF closing the current IF block.
fn skip_to_endif(ops: &[Op], mut pc: usize) -> usize {
    let mut depth = 0u32;
    while pc < ops.len() {
        match ops[pc] {
            Op::Kw(tok::IF) => depth += 1,
            Op::Kw(tok::ENDIF) => {
                if depth == 0 {
                    return pc + 1;
                }
                depth -= 1;
            }
            _ => {}
        }
        pc += 1;
    }
    pc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records statements; conditions read from a table.
    struct Rec {
        log: Vec<(u16, Vec<Arg>, usize)>,
        conds: Vec<(u16, i32, bool)>,
    }
    impl Host for Rec {
        fn condition(&mut self, t: u16, args: &[Arg], _thing: usize, _part: i32) -> bool {
            let a = args.first().and_then(|a| a.num().or(a.reference(4).map(|x| x as i32)));
            self.conds
                .iter()
                .find(|c| c.0 == t && Some(c.1) == a)
                .map(|c| c.2)
                .unwrap_or(false)
        }
        fn statement(&mut self, t: u16, args: &[Arg], thing: usize, part: i32, _code: usize) -> Flow {
            self.log.push((t, args.to_vec(), thing));
            if t == tok::EXECUTE_CODE {
                if let Some(c) = args.first().and_then(|a| a.reference(refk::CODE)) {
                    return Flow::Call(c, thing, part);
                }
            }
            if t == tok::EXECUTE_ACTOR_CODE {
                let th = args.first().and_then(|a| a.reference(refk::THING)).unwrap_or(0);
                let c = args.get(1).and_then(|a| a.reference(refk::CODE)).unwrap_or(0);
                return Flow::Call(c, th, 0);
            }
            Flow::Next
        }
    }

    fn n(v: i32) -> u16 {
        0xf000 | (v as u16 & 0xfff)
    }
    const SF: u16 = tok::SCENE_FLAGGED;
    const ST: u16 = tok::START_TUNE;

    fn run(tokens: &[u16], conds: &[(u16, i32, bool)]) -> Vec<i32> {
        let codes = vec![Compiled::new(tokens, &[])];
        let mut h = Rec { log: vec![], conds: conds.to_vec() };
        Vm::default().run(&codes, 0, 0, 0, &mut h);
        h.log.iter().filter(|l| l.0 == ST).map(|l| l.1[0].num().unwrap()).collect()
    }

    #[test]
    fn numbers_and_strings() {
        let c = Compiled::new(&[0x1c, n(18), 0xe004, n(-50), 0x2010, 0x9047], &[b"bacd".to_vec()]);
        assert_eq!(c.ops[1], Op::Arg(Arg::Num(18)));
        assert_eq!(c.ops[2], Op::Arg(Arg::Str("abdc".into())));
        // odd length: "abc" + NUL stored swapped as "ba\0c", truncated to "ba\0"
        let c2 = Compiled::with_source(&[0xe003], &[b"ba\0".to_vec()], &["Subtitle 1 \"abc\"".into()]);
        assert_eq!(c2.ops[0], Op::Arg(Arg::Str("abc".into())));
        assert_eq!(c.ops[3], Op::Arg(Arg::Num(-50)));
        assert_eq!(c.ops[4], Op::Arg(Arg::Ref(2, 0x10)));
        assert_eq!(c.ops[5], Op::Arg(Arg::Ref(9, 0x47)));
    }

    #[test]
    fn if_elseif_else() {
        // IF f1 T1 ELSEIF f2 T2 ELSE T3 ENDIF T4
        let p = [3, SF, n(1), ST, n(1), 5, SF, n(2), ST, n(2), 4, ST, n(3), 6, ST, n(4)];
        assert_eq!(run(&p, &[(SF, 1, true)]), vec![1, 4]);
        assert_eq!(run(&p, &[(SF, 2, true)]), vec![2, 4]);
        assert_eq!(run(&p, &[(SF, 1, true), (SF, 2, true)]), vec![1, 4]);
        assert_eq!(run(&p, &[]), vec![3, 4]);
    }

    #[test]
    fn nested_and_not() {
        // IF NOT f1  IF f2 T1 ELSE T2 ENDIF  T3 ELSE T4 ENDIF
        let p = [3, 0x19, SF, n(1), 3, SF, n(2), ST, n(1), 4, ST, n(2), 6, ST, n(3), 4, ST, n(4), 6];
        assert_eq!(run(&p, &[]), vec![2, 3]);
        assert_eq!(run(&p, &[(SF, 2, true)]), vec![1, 3]);
        assert_eq!(run(&p, &[(SF, 1, true), (SF, 2, true)]), vec![4]);
        // double NOT
        assert_eq!(run(&[3, 0x19, 0x19, SF, n(1), ST, n(9), 6], &[(SF, 1, true)]), vec![9]);
    }

    #[test]
    fn elseif_chain_skips_nested_blocks() {
        // IF f1 IF f2 T1 ENDIF ELSEIF f3 T2 ENDIF
        let p = [3, SF, n(1), 3, SF, n(2), ST, n(1), 6, 5, SF, n(3), ST, n(2), 6];
        assert_eq!(run(&p, &[(SF, 3, true)]), vec![2]);
        assert_eq!(run(&p, &[(SF, 1, true), (SF, 3, true)]), Vec::<i32>::new());
        assert_eq!(run(&p, &[(SF, 1, true), (SF, 2, true)]), vec![1]);
    }

    #[test]
    fn malformed_streams_do_not_panic() {
        for p in [
            &[3u16][..],
            &[3, 6, 6, 4, 5],
            &[5, SF, n(1)],
            &[0xf123, 0x2001, 0x7ff],
            &[3, 0x19],
            &[3, ST, n(1), 6],
            &[0x0, 0x1, 0x2, 0x4a, 0xfff],
        ] {
            run(p, &[]);
        }
    }

    #[test]
    fn recursion_is_bounded() {
        // code 0: ExecuteCode 0 (infinite recursion) ; code 1: ExecuteActorCode thing 5 code 2
        let codes = vec![
            Compiled::new(&[tok::EXECUTE_CODE, 0x7000, ST, n(1)], &[]),
            Compiled::new(&[tok::EXECUTE_ACTOR_CODE, 0x2005, 0x7002], &[]),
            Compiled::new(&[ST, n(7)], &[]),
        ];
        let mut h = Rec { log: vec![], conds: vec![] };
        let mut vm = Vm::default();
        vm.run(&codes, 0, 0, 0, &mut h);
        assert_eq!(vm.depth_exceeded, 1);
        assert_eq!(h.log.iter().filter(|l| l.0 == ST).count(), MAX_DEPTH as usize);
        h.log.clear();
        vm.run(&codes, 1, 0, 0, &mut h);
        assert_eq!(h.log.last().map(|l| l.2), Some(5), "ExecuteActorCode switches the thing");
        vm.run(&codes, 99, 0, 0, &mut h);
        assert_eq!(vm.missing_codes, 1);
    }

    #[test]
    fn budget_stops_runaway_frames() {
        let codes = vec![Compiled::new(&[ST, n(1)], &[])];
        let mut h = Rec { log: vec![], conds: vec![] };
        let mut vm = Vm::default();
        for _ in 0..FRAME_BUDGET + 10 {
            vm.run(&codes, 0, 0, 0, &mut h);
        }
        assert_eq!(h.log.len(), FRAME_BUDGET as usize);
        assert!(vm.budget_exceeded > 0);
        vm.new_frame();
        vm.run(&codes, 0, 0, 0, &mut h);
        assert_eq!(h.log.len(), FRAME_BUDGET as usize + 1);
    }

    #[test]
    fn table_is_consistent() {
        for (i, k) in KEYWORDS.iter().enumerate() {
            assert!((k.tok as usize) < TOKENS);
            assert!(KEYWORDS[i + 1..].iter().all(|o| o.tok != k.tok), "{}", k.name);
        }
        assert_eq!(KEYWORDS.len(), 71);
    }
}
