import type { Game } from '../lib/game.ts';
import type { IconName } from './dom.ts';

export interface Item {
  id: string;
  title: string;
  subtitle?: string;
  meta?: string;
  keywords?: string;
  group?: string;
  /** Lazily painted when the row scrolls into view. */
  thumb?: (canvas: HTMLCanvasElement) => void;
}

export interface Ctx {
  game: Game;
  go(section: string, id?: string): void;
  href(section: string, id?: string): string;
  toast(message: string): void;
  /** Sections register transient keyboard handlers (space = play, …). Return true when handled. */
  onKey(handler: ((e: KeyboardEvent) => boolean) | null): void;
}

export interface Section {
  id: string;
  label: string;
  icon: IconName;
  blurb: string;
  /** Cheap item count for navigation badges (defaults to items().length). */
  count?(ctx: Ctx): number;
  /** undefined → section has no browser list (single page). */
  items?(ctx: Ctx): Item[];
  render(ctx: Ctx, item: Item | undefined, stage: HTMLElement, inspector: HTMLElement): void | (() => void);
}
