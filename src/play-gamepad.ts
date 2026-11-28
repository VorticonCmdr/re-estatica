// Gamepad → engine key bits (Gamepad API, "standard" mapping), polled once per frame.
//
//   left stick / d-pad  directions (8-way)          A  dodge (keypad 5)
//   X  hit left (keypad 7)                           B  hit right (keypad 9)
//   LT left hand · RT right hand (keypad 1 / 3)      Y  confirm (Enter)
//   LB / RB  fight stance (Space)                    Start  menu (Esc) · Back  confirm (Enter)
//
// In the front end (title / menu) A also confirms and B backs out, like any console menu.
import { Key } from './play-engine.ts';

const DEAD = 0.42;
const B = { A: 0, B: 1, X: 2, Y: 3, LB: 4, RB: 5, LT: 6, RT: 7, BACK: 8, START: 9, UP: 12, DOWN: 13, LEFT: 14, RIGHT: 15 };

export class Gamepads {
  /** Name of the pad last used (for the UI), or ''. */
  name = '';

  constructor(private onActivity: () => void) {
    window.addEventListener('gamepadconnected', e => { this.name = (e as GamepadEvent).gamepad.id; });
    window.addEventListener('gamepaddisconnected', () => { if (!this.pads().length) this.name = ''; });
  }

  private pads(): Gamepad[] {
    if (!navigator.getGamepads) return [];
    return [...navigator.getGamepads()].filter((p): p is Gamepad => !!p && p.connected);
  }

  /** Current key bits from all connected pads. `front` = title / menu showing. */
  poll(front: boolean): number {
    let bits = 0;
    for (const p of this.pads()) {
      const pressed = (i: number) => { const b = p.buttons[i]; return !!b && (b.pressed || b.value > 0.5); };
      const ax = p.axes[0] ?? 0, ay = p.axes[1] ?? 0;
      let b = 0;
      if (Math.hypot(ax, ay) > DEAD) {
        const a = Math.atan2(ay, ax); // 8 sectors, diagonals included
        const s = ((Math.round(a / (Math.PI / 4)) % 8) + 8) % 8;
        if (s === 7 || s === 0 || s === 1) b |= Key.RIGHT;
        if (s === 1 || s === 2 || s === 3) b |= Key.DOWN;
        if (s === 3 || s === 4 || s === 5) b |= Key.LEFT;
        if (s === 5 || s === 6 || s === 7) b |= Key.UP;
      }
      if (pressed(B.UP)) b |= Key.UP;
      if (pressed(B.DOWN)) b |= Key.DOWN;
      if (pressed(B.LEFT)) b |= Key.LEFT;
      if (pressed(B.RIGHT)) b |= Key.RIGHT;
      if (pressed(B.START)) b |= Key.ESCAPE;
      if (pressed(B.Y) || pressed(B.BACK)) b |= Key.ENTER;
      if (front) {
        if (pressed(B.A)) b |= Key.ENTER;
        if (pressed(B.B)) b |= Key.ESCAPE;
      } else {
        if (pressed(B.A)) b |= Key.KP5;
        if (pressed(B.X)) b |= Key.KP7;
        if (pressed(B.B)) b |= Key.KP9;
        if (pressed(B.LT)) b |= Key.KP1;
        if (pressed(B.RT)) b |= Key.KP3;
        if (pressed(B.LB) || pressed(B.RB)) b |= Key.SPACE;
      }
      if (b) { this.name = p.id; this.onActivity(); }
      bits |= b;
    }
    return bits;
  }
}
