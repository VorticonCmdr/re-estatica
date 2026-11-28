/** Shared, cached access to actors, actions and the repertoire links between them. */
import { buildAction, buildActor, type Action, type Actor } from '../lib/actor.ts';
import { E } from '../lib/fant.ts';
import type { Game } from '../lib/game.ts';

const actors = new Map<number, Actor>();
const actions = new Map<number, Action>();
let reps: Map<number, number[]> | undefined;
let users: Map<number, number[]> | undefined;

export function getActor(g: Game, idx: number): Actor {
  let a = actors.get(idx);
  if (!a) { a = buildActor(idx, g.name('actor', idx), g.actorEvents(idx), i => g.name('part', i)); actors.set(idx, a); }
  return a;
}
export function getAction(g: Game, idx: number): Action {
  let a = actions.get(idx);
  if (!a) { a = buildAction(idx, g.name('action', idx), g.actionEvents(idx)); actions.set(idx, a); }
  return a;
}

/** repertoire index → distinct action indices, in slot order. */
export function repertoires(g: Game): Map<number, number[]> {
  if (!reps) {
    reps = new Map();
    for (const r of g.indices('rep')) {
      const list: number[] = [];
      for (const e of g.repEvents(r)) if (e.t === E.REP_ENTRY && g.chunkOffset('action', e.b) >= 0 && !list.includes(e.b)) list.push(e.b);
      reps.set(r, list);
    }
  }
  return reps;
}

/** action index → actors whose default repertoire contains it. */
export function actionUsers(g: Game): Map<number, number[]> {
  if (!users) {
    users = new Map();
    const r = repertoires(g);
    for (const i of g.indices('actor')) {
      for (const act of r.get(getActor(g, i).rep) ?? []) {
        const l = users.get(act) ?? []; l.push(i); users.set(act, l);
      }
    }
  }
  return users;
}

/** Pick a sensible actor to demonstrate an action on: a repertoire owner, else the best skeleton match. */
export function bestActorFor(g: Game, actionIdx: number): number {
  const owner = actionUsers(g).get(actionIdx)?.[0];
  if (owner !== undefined) return owner;
  const act = getAction(g, actionIdx);
  let best = g.indices('actor')[0] ?? 0, bestScore = -1;
  for (const i of g.indices('actor')) {
    const a = getActor(g, i);
    let hit = 0;
    for (const p of act.parts) if (a.parts.has(p)) hit++;
    const score = hit / Math.max(1, act.parts.size) - a.parts.size * 1e-4 * (hit === act.parts.size ? 0 : 1);
    if (score > bestScore + 1e-9) { bestScore = score; best = i; }
  }
  return best;
}
