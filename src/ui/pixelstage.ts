import { h } from './dom.ts';

/** Pan / zoom surface for pixel art: wheel zooms around the cursor, drag pans, crisp nearest-neighbour scaling. */
export class PixelStage {
  readonly el = h('div', { class: 'pix' });
  readonly canvas = h('canvas');
  readonly g: CanvasRenderingContext2D;
  scale = 1; x = 0; y = 0;
  onZoom?: (scale: number) => void;
  onHover?: (x: number, y: number, inside: boolean) => void;
  private ro: ResizeObserver;
  private fitted = true;

  constructor(host: HTMLElement, width: number, height: number) {
    this.canvas.width = width; this.canvas.height = height;
    this.g = this.canvas.getContext('2d', { willReadFrequently: true })!;
    this.el.appendChild(this.canvas);
    host.appendChild(this.el);
    this.el.addEventListener('wheel', e => {
      e.preventDefault();
      const r = this.el.getBoundingClientRect();
      const f = Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0022));
      this.zoomAt(this.scale * f, e.clientX - r.left, e.clientY - r.top);
    }, { passive: false });
    let drag: { px: number; py: number; x: number; y: number } | null = null;
    this.el.addEventListener('pointerdown', e => {
      if (e.button !== 0) return;
      drag = { px: e.clientX, py: e.clientY, x: this.x, y: this.y };
      this.el.setPointerCapture(e.pointerId); this.el.classList.add('drag');
    });
    this.el.addEventListener('pointermove', e => {
      if (drag) { this.x = drag.x + e.clientX - drag.px; this.y = drag.y + e.clientY - drag.py; this.fitted = false; this.apply(); }
      const r = this.el.getBoundingClientRect();
      const ix = Math.floor((e.clientX - r.left - this.x) / this.scale), iy = Math.floor((e.clientY - r.top - this.y) / this.scale);
      this.onHover?.(ix, iy, ix >= 0 && iy >= 0 && ix < this.canvas.width && iy < this.canvas.height);
    });
    const end = () => { drag = null; this.el.classList.remove('drag'); };
    this.el.addEventListener('pointerup', end); this.el.addEventListener('pointercancel', end);
    this.el.addEventListener('pointerleave', () => this.onHover?.(-1, -1, false));
    this.el.addEventListener('dblclick', () => this.fit());
    this.ro = new ResizeObserver(() => { if (this.fitted) this.fit(); });
    this.ro.observe(this.el);
    this.fit();
  }

  /** Largest integer-ish scale that leaves breathing room. */
  fit() {
    const w = this.el.clientWidth, hh = this.el.clientHeight;
    if (!w || !hh) return;
    const raw = Math.min((w - 80) / this.canvas.width, (hh - 150) / this.canvas.height);
    const s = raw >= 1 ? Math.max(1, Math.floor(raw * 2) / 2) : Math.max(0.1, raw);
    this.scale = s;
    this.x = Math.round((w - this.canvas.width * s) / 2);
    this.y = Math.round((hh - 60 - this.canvas.height * s) / 2);
    this.fitted = true;
    this.apply();
  }
  actual() { this.zoomAt(1, this.el.clientWidth / 2, this.el.clientHeight / 2); }
  zoomAt(s: number, cx: number, cy: number) {
    s = Math.max(0.25, Math.min(32, s));
    this.x = cx - ((cx - this.x) / this.scale) * s;
    this.y = cy - ((cy - this.y) / this.scale) * s;
    this.scale = s; this.fitted = false;
    this.apply();
  }
  private apply() {
    this.canvas.style.transform = `translate(${this.x}px, ${this.y}px) scale(${this.scale})`;
    this.onZoom?.(this.scale);
  }
  dispose() { this.ro.disconnect(); this.el.remove(); }
}

/** Paint a palettised image into a small thumbnail canvas (cover-fit, device-pixel sharp). */
export function paintThumb(canvas: HTMLCanvasElement, img: ImageData) {
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const cw = Math.round((canvas.clientWidth || canvas.width) * dpr), ch = Math.round((canvas.clientHeight || canvas.height) * dpr);
  canvas.width = cw; canvas.height = ch;
  const tmp = document.createElement('canvas');
  tmp.width = img.width; tmp.height = img.height;
  tmp.getContext('2d')!.putImageData(img, 0, 0);
  const g = canvas.getContext('2d')!;
  const s = Math.max(cw / img.width, ch / img.height);
  g.imageSmoothingEnabled = s < 1;
  g.imageSmoothingQuality = 'high';
  g.drawImage(tmp, (cw - img.width * s) / 2, (ch - img.height * s) / 2, img.width * s, img.height * s);
}
