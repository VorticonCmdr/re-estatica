export type Child = Node | string | number | null | undefined | false | Child[];
type Props = Record<string, unknown> | null;

export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props?: Props, ...children: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (props) {
    for (const [k, v] of Object.entries(props)) {
      if (v == null || v === false) continue;
      if (k === 'class') el.className = String(v);
      else if (k === 'style') el.setAttribute('style', String(v));
      else if (k === 'html') el.innerHTML = String(v);
      else if (k === 'dataset') Object.assign(el.dataset, v);
      else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2).toLowerCase(), v as EventListener);
      else if (k in el && k !== 'list') (el as any)[k] = v;
      else el.setAttribute(k, String(v));
    }
  }
  append(el, children);
  return el;
}

/** Append children, skipping null/false and flattening arrays. */
export function put(el: Node, ...children: Child[]) { append(el, children); return el; }

function append(el: Node, children: Child[]) {
  for (const c of children) {
    if (Array.isArray(c)) append(el, c);
    else if (c == null || c === false) continue;
    else el.appendChild(typeof c === 'object' ? c : document.createTextNode(String(c)));
  }
}

export function clear(el: Element) { while (el.firstChild) el.removeChild(el.firstChild); }

const I = (d: string, extra = '') =>
  `<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" ${extra}>${d}</svg>`;

export const icons = {
  home: I('<path d="M3 11.5 12 4l9 7.5"/><path d="M5.5 10v9.5h13V10"/>'),
  image: I('<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><circle cx="9" cy="10" r="1.6"/><path d="m4.5 17 4.8-4.4 3.6 3.2 2.6-2.2 4 3.6"/>'),
  view: I('<path d="M3 7.5 12 4l9 3.5v9L12 20l-9-3.5z"/><path d="M3 7.5 12 11l9-3.5M12 11v9"/>'),
  actor: I('<ellipse cx="12" cy="6" rx="3" ry="3.4"/><ellipse cx="12" cy="14.5" rx="4.2" ry="5"/><path d="M8 20.5h8"/>'),
  motion: I('<circle cx="7" cy="6" r="2.2"/><path d="M4 21l3-6 3 2 1.5 4M7 9.5 6 15M7 10l5 2 3-3M14 4.5h6M16 8h5M17 11.5h3"/>'),
  scene: I('<rect x="3" y="6" width="18" height="13" rx="2"/><path d="m3 10 18-2M7.5 6 6 9.7M12.5 6 11 9.2M17.5 6 16 8.7"/>'),
  script: I('<path d="m8.5 8-4 4 4 4M15.5 8l4 4-4 4M13.5 5l-3 14"/>'),
  sound: I('<path d="M4 10v4M8 6.5v11M12 3.5v17M16 7.5v9M20 10.5v3"/>'),
  music: I('<circle cx="7" cy="17.5" r="2.5"/><circle cx="17" cy="15.5" r="2.5"/><path d="M9.5 17.5V6l10-2v11.5"/>'),
  text: I('<path d="M5 6h14M5 10.5h14M5 15h9"/><path d="M17 15.5c1.5 0 2.5.8 2.5 2s-1 2-2.5 2"/>'),
  world: I('<path d="m3 6 6-2 6 2 6-2v14l-6 2-6-2-6 2z"/><path d="M9 4v14M15 6v14"/>'),
  files: I('<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>'),
  palette: I('<path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.4 0 2-.9 2-1.8 0-1.3-1-1.4-1-2.5 0-.9.8-1.7 2-1.7h2a3.5 3.5 0 0 0 3.5-3.5c0-4.1-3.8-7.5-8.5-7.5z"/><circle cx="8" cy="11" r="1"/><circle cx="11" cy="7.5" r="1"/><circle cx="15.5" cy="8.5" r="1"/>'),
  search: I('<circle cx="11" cy="11" r="6.5"/><path d="m20 20-4.2-4.2"/>'),
  play: I('<path d="M7 4.5v15l12-7.5z" fill="currentColor" stroke="none"/>'),
  pause: I('<rect x="6" y="4.5" width="4" height="15" rx="1" fill="currentColor" stroke="none"/><rect x="14" y="4.5" width="4" height="15" rx="1" fill="currentColor" stroke="none"/>'),
  stop: I('<rect x="6" y="6" width="12" height="12" rx="1.5" fill="currentColor" stroke="none"/>'),
  loop: I('<path d="M17 3.5 20.5 7 17 10.5"/><path d="M3.5 12V10a3 3 0 0 1 3-3h14M7 20.5 3.5 17 7 13.5"/><path d="M20.5 12v2a3 3 0 0 1-3 3h-14"/>'),
  download: I('<path d="M12 4v11M7.5 11 12 15.5 16.5 11M5 19.5h14"/>'),
  fit: I('<path d="M4 9V5.5A1.5 1.5 0 0 1 5.5 4H9M15 4h3.5A1.5 1.5 0 0 1 20 5.5V9M20 15v3.5a1.5 1.5 0 0 1-1.5 1.5H15M9 20H5.5A1.5 1.5 0 0 1 4 18.5V15"/>'),
  keyboard: I('<rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6.5 10h.01M10 10h.01M13.5 10h.01M17 10h.01M7 14h10"/>'),
  chevron: I('<path d="m9 6 6 6-6 6"/>'),
  link: I('<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.700l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.700l1-1"/>'),
  rotate: I('<path d="M20 12a8 8 0 1 1-2.6-5.900"/><path d="M20.500 4v4.500H16"/>'),
  bone: I('<path d="M7.5 7.500a2.500 2.500 0 1 0-3 3 2.500 2.500 0 0 0 3 0l6 6a2.500 2.500 0 1 0 3 3 2.500 2.500 0 1 0 0-3 2.500 2.500 0 0 0-3 0l-6-6a2.500 2.500 0 0 0 0-3z"/>'),
  disc: I('<circle cx="12" cy="12" r="8.500"/><circle cx="12" cy="12" r="2.500"/>'),
  grid: I('<rect x="4" y="4" width="7" height="7" rx="1.500"/><rect x="13" y="4" width="7" height="7" rx="1.500"/><rect x="4" y="13" width="7" height="7" rx="1.500"/><rect x="13" y="13" width="7" height="7" rx="1.500"/>'),
  copy: I('<rect x="8.500" y="8.500" width="11" height="11" rx="2"/><path d="M15.500 8.500V6.500a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2"/>'),
};
export type IconName = keyof typeof icons;
export const icon = (name: IconName, cls = '') => h('span', { class: 'ico ' + cls, html: icons[name] });

export function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10240 ? 1 : 0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
export const hex = (n: number, w = 4) => '0x' + (n >>> 0).toString(16).toUpperCase().padStart(w, '0');
export function fmtTime(s: number): string {
  if (!isFinite(s)) return '–';
  if (s < 60) return s.toFixed(s < 10 ? 2 : 1) + ' s';
  return `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
}

export function download(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = h('a', { href: url, download: name });
  document.body.appendChild(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 2000);
}
export function canvasToBlob(c: HTMLCanvasElement): Promise<Blob> {
  return new Promise(res => c.toBlob(b => res(b!), 'image/png'));
}

// ── small reusable widgets ──────────────────────────────────────────
export function button(label: string | null, ic: IconName | null, onClick: (e: MouseEvent) => void, opts: { title?: string; cls?: string; kbd?: string } = {}) {
  return h('button', { class: 'btn ' + (opts.cls ?? '') + (label ? '' : ' btn-icon'), title: opts.title ?? label ?? '', onclick: onClick, type: 'button' },
    ic ? icon(ic) : null, label ? h('span', null, label) : null, opts.kbd ? h('kbd', null, opts.kbd) : null);
}

export function segmented<T extends string>(options: { value: T; label: string; title?: string }[], value: T, onChange: (v: T) => void) {
  const el = h('div', { class: 'seg', role: 'tablist' });
  const set = (v: T, fire = true) => {
    value = v;
    for (const b of el.children) b.classList.toggle('on', (b as HTMLElement).dataset.v === v);
    if (fire) onChange(v);
  };
  for (const o of options) el.appendChild(h('button', { type: 'button', dataset: { v: o.value }, title: o.title ?? o.label, onclick: () => set(o.value) }, o.label));
  set(value, false);
  return Object.assign(el, { set, current: () => value });
}

export function toggle(label: string, ic: IconName | null, value: boolean, onChange: (v: boolean) => void, title?: string) {
  const el = h('button', { class: 'btn tog' + (value ? ' on' : ''), type: 'button', title: title ?? label, 'aria-pressed': String(value), onclick: () => set(!value) },
    ic ? icon(ic) : null, label ? h('span', null, label) : null);
  const set = (v: boolean, fire = true) => { value = v; el.classList.toggle('on', v); el.setAttribute('aria-pressed', String(v)); if (fire) onChange(v); };
  return Object.assign(el, { set, flip: () => set(!value) });
}

/** Inspector building blocks. */
export function panel(title: string, ...body: Child[]) {
  return h('section', { class: 'panel' }, h('h3', null, title), body);
}
export function kv(rows: [string, Child][]) {
  return h('dl', { class: 'kv' }, rows.filter(r => r[1] !== null && r[1] !== undefined && r[1] !== false).map(([k, v]) => [h('dt', null, k), h('dd', null, v)]));
}
export const mono = (s: string | number) => h('code', null, String(s));
export const swatch = (rgb: [number, number, number] | string, title = '') =>
  h('span', { class: 'swatch', title, style: `background:${typeof rgb === 'string' ? rgb : `rgb(${rgb.join(',')})`}` });

export function persisted<T>(key: string, def: T): { get(): T; set(v: T): void } {
  const k = 'ecstatica.' + key;
  return {
    get() { try { const v = localStorage.getItem(k); return v == null ? def : JSON.parse(v) as T; } catch { return def; } },
    set(v) { try { localStorage.setItem(k, JSON.stringify(v)); } catch { /* private mode */ } },
  };
}
