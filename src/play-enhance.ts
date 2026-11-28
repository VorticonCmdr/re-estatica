// Optional engine enhancements — the page-side mirror of crates/engine/src/enhance.rs.
// Settings are addressed by stable numeric id with integer values 0..=max; 0 is always the
// original 1994 behaviour. Keep ids and ranges in sync with the Rust `settings!` table.
import { persisted } from './ui/dom.ts';

export type Group = 'Characters' | 'Backdrop' | 'Animation' | 'Audio' | 'Gameplay';
export const GROUPS: { name: Group; blurb: string }[] = [
  { name: 'Characters', blurb: 'How the ellipsoid people and creatures are drawn.' },
  { name: 'Backdrop', blurb: 'The hand-painted, pre-rendered scenery.' },
  { name: 'Animation', blurb: 'Motion between the original 18 frames per second.' },
  { name: 'Audio', blurb: 'Sound effects and sample playback.' },
  { name: 'Gameplay', blurb: 'Controls and behaviour.' },
];

export interface Setting {
  id: number;
  key: string;
  group: Group;
  label: string;
  desc: string;
  /** Option names for values 0..max (two entries → a switch). */
  options: string[];
}

export const ID = {
  RenderScale: 1, TruePerspective: 2, SmoothShading: 3, RealLighting: 4, SoftBlend: 5, Shadows: 6,
  AmbientOcclusion: 7, MaxDetail: 8, BackdropScaler: 9, SmoothAnimation: 10, SplineInterpolation: 11,
  PositionalAudio: 12, Reverb: 13, SampleInterpolation: 14, ModernMovement: 15, BugFixes: 16,
} as const;

const OFF_ON = ['Off', 'On'];
export const SETTINGS: Setting[] = [
  { id: ID.RenderScale, key: 'renderScale', group: 'Characters', label: 'Render scale',
    desc: 'Draws characters and the whole picture at a higher internal resolution (up to 1280×800).',
    options: ['Original', '2×', '3×', '4×'] },
  { id: ID.TruePerspective, key: 'truePerspective', group: 'Characters', label: 'True perspective',
    desc: 'Perspective-correct ellipsoids instead of the original flat, camera-facing discs.', options: OFF_ON },
  { id: ID.SmoothShading, key: 'smoothShading', group: 'Characters', label: 'Smooth shading',
    desc: 'Replaces the 32-step colour ramps with dithered or continuous gradients.',
    options: ['Original', 'Dithered', 'Smooth'] },
  { id: ID.RealLighting, key: 'realLighting', group: 'Characters', label: 'Real lighting',
    desc: 'Lights each camera view from its own direction, with highlights and rim light.', options: OFF_ON },
  { id: ID.SoftBlend, key: 'softBlend', group: 'Characters', label: 'Soft joints',
    desc: 'Blends the hard creases where a body’s ellipsoids meet.', options: ['Off', 'Subtle', 'Strong'] },
  { id: ID.Shadows, key: 'shadows', group: 'Characters', label: 'Shadows',
    desc: 'A soft blob under everyone, or real ellipsoid shadows cast onto the scenery.',
    options: ['None', 'Blob', 'Cast'] },
  { id: ID.AmbientOcclusion, key: 'ambientOcclusion', group: 'Characters', label: 'Ambient occlusion',
    desc: 'Darkens the places where body parts nearly touch.', options: OFF_ON },
  { id: ID.MaxDetail, key: 'maxDetail', group: 'Characters', label: 'Maximum detail',
    desc: 'Always draws every body part, whatever the game’s Detail option drops.', options: OFF_ON },
  { id: ID.BackdropScaler, key: 'backdropScaler', group: 'Backdrop', label: 'Backdrop upscaler',
    desc: 'How the 320×200 backgrounds are enlarged when the render scale is raised.',
    options: ['Nearest', 'Scale2x', 'xBR', 'Bilinear'] },
  { id: ID.SmoothAnimation, key: 'smoothAnimation', group: 'Animation', label: 'Smooth animation',
    desc: 'Renders at your display’s refresh rate, easing poses between the original 18 fps frames.', options: OFF_ON },
  { id: ID.SplineInterpolation, key: 'splineInterpolation', group: 'Animation', label: 'Curved motion',
    desc: 'Spline paths between key poses and finer joint angles, instead of straight lines.', options: OFF_ON },
  { id: ID.PositionalAudio, key: 'positionalAudio', group: 'Audio', label: 'Positional audio',
    desc: 'Effects fade with distance and pan to where they happen on screen.', options: OFF_ON },
  { id: ID.Reverb, key: 'reverb', group: 'Audio', label: 'Reverb',
    desc: 'Room-dependent echo on sound effects.', options: ['Dry', 'Light', 'Full'] },
  { id: ID.SampleInterpolation, key: 'sampleInterpolation', group: 'Audio', label: 'Sample smoothing',
    desc: 'Plays the 8-bit samples without the original’s gritty aliasing.',
    options: ['Original', 'Linear', 'Band-limited'] },
  { id: ID.ModernMovement, key: 'modernMovement', group: 'Gameplay', label: 'Modern movement',
    desc: 'Directions move the hero relative to the camera instead of tank-style turning.', options: OFF_ON },
  { id: ID.BugFixes, key: 'bugFixes', group: 'Gameplay', label: 'Bug fixes',
    desc: 'Fixes known bugs of the 1994 release.', options: OFF_ON },
];
export const MAX_ID = Math.max(...SETTINGS.map(s => s.id));

/** Values by id; missing ids are 0 (original). */
export type Values = Record<number, number>;

export const clampValue = (s: Setting, v: number) => Math.max(0, Math.min(s.options.length - 1, Math.round(v) || 0));
export const isOriginal = (v: Values) => SETTINGS.every(s => !v[s.id]);
export const sameValues = (a: Values, b: Values) => SETTINGS.every(s => (a[s.id] ?? 0) === (b[s.id] ?? 0));
export const countChanged = (v: Values) => SETTINGS.filter(s => v[s.id]).length;

export const ORIGINAL: Values = Object.fromEntries(SETTINGS.map(s => [s.id, 0]));

/**
 * Render scale for the Enhanced preset: 3× (960×600) on large, dense screens, otherwise 2×
 * (phones and 1× desktop monitors, where 3× costs more than it shows).
 */
export function suggestedScale(): number {
  const dpr = window.devicePixelRatio || 1;
  const sw = window.screen?.width || window.innerWidth, sh = window.screen?.height || window.innerHeight;
  const physLong = Math.max(sw, sh) * dpr;
  return Math.min(sw, sh) >= 700 && physLong >= 2400 ? 2 : 1;
}

export function enhancedPreset(): Values {
  return {
    ...ORIGINAL,
    [ID.RenderScale]: suggestedScale(),
    [ID.TruePerspective]: 1,
    [ID.SmoothShading]: 2,
    [ID.RealLighting]: 1,
    [ID.SoftBlend]: 1, // subtle
    [ID.Shadows]: 2, // analytic, cast onto the backdrop depth
    [ID.AmbientOcclusion]: 1,
    [ID.MaxDetail]: 1,
    [ID.BackdropScaler]: 2, // xBR-style
    [ID.SmoothAnimation]: 1,
    [ID.SplineInterpolation]: 1,
    [ID.PositionalAudio]: 1,
    [ID.Reverb]: 1, // light
    [ID.SampleInterpolation]: 2,
    [ID.ModernMovement]: 0, // a control scheme is a personal choice: left as the original
    [ID.BugFixes]: 1,
  };
}

/** Why a setting has no effect right now (shown disabled with this hint), or null. */
export function blockedBy(s: Setting, v: Values, ctx: { effects: boolean }): string | null {
  if (s.id === ID.BackdropScaler && !v[ID.RenderScale]) return 'Only applies above the original render scale.';
  if ((s.id === ID.PositionalAudio || s.id === ID.Reverb) && !ctx.effects) return 'Sound effects are switched off.';
  return null;
}

const pref = persisted<Values>('play.enhance', {});
export function loadValues(): Values {
  const raw = pref.get();
  const v: Values = { ...ORIGINAL };
  if (raw && typeof raw === 'object') for (const s of SETTINGS) v[s.id] = clampValue(s, Number((raw as Values)[s.id]) || 0);
  return v;
}
export function saveValues(v: Values) {
  pref.set(Object.fromEntries(SETTINGS.filter(s => v[s.id]).map(s => [s.id, v[s.id]])));
}
