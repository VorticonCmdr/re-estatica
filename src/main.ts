import './styles.css';
import { Game, fetchBytes } from './lib/game.ts';
import { h, clear, icon, icons, fmtBytes, button } from './ui/dom.ts';
import type { Ctx, Item, Section } from './ui/types.ts';
import { sections } from './ui/sections.ts';
import { CACHED_LABEL, ISO_URL, cachedIso, forgetIso, rememberIso } from './iso-cache.ts';

const root = document.getElementById('app')!;

// ───────────────────────────── boot ─────────────────────────────
async function boot() {
  const bar = h('i');
  const status = h('small', null, 'locating game/ecstatica.iso …');
  const card = h('div', { class: 'boot-card' },
    h('div', { class: 'sigil' }, h('i'), h('i'), h('i'), h('i')),
    h('h1', null, 'E', h('em', null, 'c'), 'statica'),
    h('p', null, 'Asset Explorer — reading the original 1994 CD image directly in your browser.'),
    h('div', { class: 'progress' }, bar), status);
  const screen = h('div', { class: 'boot' }, card);
  clear(root); root.appendChild(screen);

  const start = (bytes: Uint8Array, label: string, keep = false) => {
    try {
      const t0 = performance.now();
      const game = new Game(bytes);
      console.info(`[ecstatica] parsed ${label} in ${(performance.now() - t0).toFixed(0)} ms`);
      new App(game, label);
      if (keep) void rememberIso(bytes);
    } catch (err) {
      if (label === CACHED_LABEL) void forgetIso();
      dropZone(card, start, String((err as Error).message ?? err));
    }
  };

  try {
    const bytes = await fetchBytes(ISO_URL, (loaded, total) => {
      bar.style.width = total ? `${(loaded / total) * 100}%` : '60%';
      status.textContent = `${fmtBytes(loaded)}${total ? ' / ' + fmtBytes(total) : ''}`;
    });
    start(bytes, 'game/ecstatica.iso');
  } catch {
    const kept = await cachedIso();
    if (kept) start(new Uint8Array(await kept.arrayBuffer()), CACHED_LABEL);
    else dropZone(card, start);
  }
}

function dropZone(card: HTMLElement, start: (b: Uint8Array, label: string, keep?: boolean) => void, error?: string) {
  const input = h('input', { type: 'file', accept: '.iso,.bin,.img', style: 'display:none' }) as HTMLInputElement;
  const load = async (f?: File | null) => { if (f) start(new Uint8Array(await f.arrayBuffer()), f.name, true); };
  input.onchange = () => load(input.files?.[0]);
  const zone = h('div', { class: 'drop' },
    h('b', null, 'Drop your Ecstatica CD image here'),
    h('span', null, 'You need your own copy of the 1994 CD as an ISO file. Nothing is uploaded — it is parsed locally, and kept in this browser for next time.'),
    import.meta.env.DEV ? h('span', null, ' Or place it at ', h('code', null, 'game/ecstatica.iso'), ' and reload.') : null,
    h('div', null, button('Choose ISO…', 'files', () => input.click(), { cls: 'primary' })), input,
    error ? h('div', { class: 'err' }, error) : null);
  zone.ondragover = e => { e.preventDefault(); zone.classList.add('over'); };
  zone.ondragleave = () => zone.classList.remove('over');
  zone.ondrop = e => { e.preventDefault(); zone.classList.remove('over'); void load(e.dataTransfer?.files[0]); };
  card.querySelector('.progress')?.remove(); card.querySelector('small')?.remove(); card.querySelector('.drop')?.remove();
  card.appendChild(zone);
}

// ───────────────────────────── app shell ─────────────────────────────
class App implements Ctx {
  private shell: HTMLElement;
  private navLinks = new Map<string, HTMLAnchorElement>();
  private browser = h('aside', { class: 'browser' });
  private crumbs = h('div', { class: 'crumbs' });
  private pager = h('div', { class: 'pager' });
  private stage = h('div', { class: 'stage' });
  private inspector = h('aside', { class: 'inspector' });
  private list = h('div', { class: 'list', tabIndex: -1 });
  private searchInput?: HTMLInputElement;
  private itemsCache = new Map<string, Item[]>();
  private rows = new Map<string, HTMLElement>();
  private visible: Item[] = [];
  private section?: Section;
  private item?: Item;
  private cleanup?: void | (() => void);
  private keyHandler: ((e: KeyboardEvent) => boolean) | null = null;
  private thumbs: IntersectionObserver;
  private lastId = new Map<string, string>();
  private filters = new Map<string, string>();

  constructor(readonly game: Game, isoLabel: string) {
    const nav = h('nav', { class: 'nav' });
    const groups: [string, string[]][] = [
      ['', ['overview']],
      ['Pictures', ['images', 'views']],
      ['Characters', ['actors', 'animations', 'scenes']],
      ['Sound', ['sounds', 'music']],
      ['Logic & text', ['scripts', 'texts', 'world']],
      ['Disc', ['palette', 'files']],
    ];
    for (const [title, ids] of groups) {
      const present = ids.map(id => sections.find(s => s.id === id)).filter((s): s is Section => !!s);
      if (!present.length) continue;
      if (title) nav.appendChild(h('h4', null, title));
      for (const s of present) {
        const n = s.count ? s.count(this) : s.items ? this.items(s).length : 0;
        const a = h('a', { href: this.href(s.id), title: s.blurb }, icon(s.icon), h('span', null, s.label), n ? h('span', { class: 'n' }, n) : null);
        this.navLinks.set(s.id, a); nav.appendChild(a);
      }
    }
    const rail = h('nav', { class: 'rail' },
      h('button', { class: 'brand', onclick: () => this.go('overview'), title: 'Overview' },
        h('span', { class: 'mark' }), h('div', null, h('b', null, 'Ecstatica'), h('small', null, 'Asset Explorer'))),
      nav,
      h('div', { class: 'rail-foot' },
        h('a', { class: 'cmdk', href: './play.html', title: 'Play the game (engine reimplementation)', style: 'text-decoration:none' }, icon('play'), h('span', null, 'Play')),
        h('button', { class: 'cmdk', onclick: () => this.openPalette(), title: 'Search everything' }, icon('search'), h('span', null, 'Search'), h('kbd', null, '⌘K')),
        h('div', { class: 'disc', title: isoLabel }, icon('disc'), h('div', null, h('b', null, game.iso.volumeId || 'ECSTATICA'), `${fmtBytes(game.iso.bytes.length)} · ${game.iso.entries.filter(e => !e.dir).length} files`))));
    const main = h('main', { class: 'main' },
      h('header', { class: 'main-head' }, this.crumbs, h('div', { class: 'sp' }), this.pager,
        button(null, 'keyboard', () => this.openHelp(), { title: 'Keyboard shortcuts (?)' })),
      this.stage);
    this.shell = h('div', { class: 'app' }, rail, this.browser, main, this.inspector);
    clear(root); root.appendChild(this.shell);

    this.thumbs = new IntersectionObserver(entries => {
      for (const en of entries) {
        if (!en.isIntersecting) continue;
        const c = en.target as HTMLCanvasElement & { paint?: () => void };
        this.thumbs.unobserve(c);
        requestAnimationFrame(() => c.paint?.());
      }
    }, { root: this.list, rootMargin: '300px' });

    // Keep keyboard focus off clicked buttons so Space / arrows always drive the viewer, never re-trigger a button.
    document.addEventListener('click', e => { const b = (e.target as Element | null)?.closest?.('button'); if (b && !b.closest('.scrim')) (b as HTMLElement).blur(); });
    window.addEventListener('hashchange', () => this.route());
    window.addEventListener('keydown', e => this.key(e));
    this.route();
  }

  // ── Ctx ──
  href(section: string, id?: string) { return `#/${section}${id != null ? '/' + encodeURIComponent(id) : ''}`; }
  go(section: string, id?: string) { location.hash = this.href(section, id); }
  onKey(handler: ((e: KeyboardEvent) => boolean) | null) { this.keyHandler = handler; }
  toast(message: string) {
    document.querySelector('.toast')?.remove();
    const t = h('div', { class: 'toast' }, message);
    document.body.appendChild(t);
    setTimeout(() => t.remove(), 2200);
  }

  private items(s: Section): Item[] {
    let it = this.itemsCache.get(s.id);
    if (!it) { it = s.items ? s.items(this) : []; this.itemsCache.set(s.id, it); }
    return it;
  }

  // ── routing ──
  private route() {
    const m = location.hash.match(/^#\/([\w-]+)(?:\/(.*))?$/);
    const section = sections.find(s => s.id === m?.[1]) ?? sections[0];
    let id = m?.[2] != null ? decodeURIComponent(m[2]) : undefined;
    const items = this.items(section);
    if (section.items && id == null) {
      const remembered = this.lastId.get(section.id);
      id = (remembered && items.some(i => i.id === remembered) ? remembered : items[0]?.id);
      if (id != null) { history.replaceState(null, '', this.href(section.id, id)); }
    }
    const item = items.find(i => i.id === id);
    const sectionChanged = section !== this.section;
    this.section = section; this.item = item;
    if (item) this.lastId.set(section.id, item.id);
    for (const [sid, a] of this.navLinks) a.classList.toggle('on', sid === section.id);
    this.shell.classList.toggle('no-browser', !section.items);
    if (sectionChanged) this.buildBrowser(section);
    this.select(item);
    this.show(section, item);
    document.title = `${item ? item.title + ' · ' : ''}${section.label} · Ecstatica`;
  }

  private show(section: Section, item?: Item) {
    try { if (typeof this.cleanup === 'function') this.cleanup(); } catch (e) { console.error(e); }
    this.cleanup = undefined; this.keyHandler = null;
    clear(this.stage); clear(this.inspector);
    this.inspector.scrollTop = 0;
    clear(this.crumbs);
    this.crumbs.append(icon(section.icon), h('span', null, section.label));
    if (item) this.crumbs.append(h('span', { class: 'ico', html: icons.chevron }), h('b', null, item.title));
    clear(this.pager);
    if (item && this.visible.length) {
      const i = this.visible.indexOf(item);
      this.pager.append(
        button(null, 'chevron', () => this.step(-1), { title: 'Previous (↑ / K)', cls: 'flip' }),
        h('span', null, `${i >= 0 ? i + 1 : '–'} / ${this.visible.length}`),
        button(null, 'chevron', () => this.step(1), { title: 'Next (↓ / J)' }));
      (this.pager.firstChild as HTMLElement).style.transform = 'scaleX(-1)';
    }
    try {
      this.cleanup = section.render(this, item, this.stage, this.inspector);
    } catch (err) {
      console.error(err);
      this.stage.appendChild(h('div', { class: 'empty' }, 'Could not decode this asset: ' + String((err as Error).message ?? err)));
    }
    this.shell.classList.toggle('no-inspector', !!section.items && !this.inspector.childElementCount);
  }

  // ── browser list ──
  private buildBrowser(section: Section) {
    clear(this.browser); this.rows.clear(); this.thumbs.disconnect();
    this.searchInput = undefined;
    if (!section.items) return;
    const items = this.items(section);
    const input = h('input', { type: 'search', placeholder: `Filter ${section.label.toLowerCase()}…`, spellcheck: false, autocomplete: 'off' }) as HTMLInputElement;
    input.value = this.filters.get(section.id) ?? '';
    input.oninput = () => { this.filters.set(section.id, input.value); this.fillList(section, items, input.value); };
    input.onkeydown = e => {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); this.step(e.key === 'ArrowDown' ? 1 : -1); }
      else if (e.key === 'Enter') { if (this.visible[0] && !this.visible.includes(this.item!)) this.go(section.id, this.visible[0].id); input.blur(); }
      else if (e.key === 'Escape') { if (input.value) { input.value = ''; input.oninput!(new Event('input')); } else input.blur(); e.stopPropagation(); }
    };
    this.searchInput = input;
    clear(this.list);
    this.browser.append(
      h('div', { class: 'browser-head' },
        h('h2', null, section.label, h('small', null, String(items.length))),
        h('p', null, section.blurb),
        h('div', { class: 'search' }, icon('search'), input, h('kbd', null, '/'))),
      this.list);
    this.fillList(section, items, input.value);
  }

  private fillList(section: Section, items: Item[], query: string) {
    const q = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const match = (it: Item) => {
      if (!q.length) return true;
      const hay = (it.title + ' ' + (it.subtitle ?? '') + ' ' + (it.keywords ?? '') + ' ' + (it.meta ?? '')).toLowerCase();
      return q.every(w => hay.includes(w));
    };
    this.visible = items.filter(match);
    clear(this.list); this.rows.clear(); this.thumbs.disconnect(); this.thumbQueue = [];
    if (!this.visible.length) { this.list.appendChild(h('div', { class: 'empty' }, `Nothing matches “${query}”.`)); return; }
    const frag = document.createDocumentFragment();
    let group: string | undefined;
    for (const it of this.visible) {
      if (it.group !== group) { group = it.group; if (group) frag.appendChild(h('div', { class: 'group' }, group)); }
      let canvas: (HTMLCanvasElement & { paint?: () => void }) | null = null;
      if (it.thumb) {
        canvas = h('canvas', { width: 64, height: 40 });
        const cv = canvas;
        cv.paint = () => { cv.paint = undefined; try { it.thumb!(cv); } catch (e) { console.warn(e); } };
        this.thumbs.observe(cv);
        this.thumbQueue.push(cv);
      }
      const row = h('button', { class: 'row' + (canvas ? ' has-thumb' : ''), type: 'button', tabIndex: -1, onclick: () => this.go(section.id, it.id) },
        canvas, h('span', { class: 't' }, h('b', null, it.title), it.subtitle ? h('small', null, it.subtitle) : null), it.meta ? h('span', { class: 'm' }, it.meta) : null);
      this.rows.set(it.id, row);
      frag.appendChild(row);
    }
    this.list.appendChild(frag);
    this.select(this.item);
    this.pumpThumbs();
  }

  /** Paint thumbnails that never scrolled into view during idle time so the list is ready before you get there. */
  private thumbQueue: (HTMLCanvasElement & { paint?: () => void })[] = [];
  private pumping = false;
  private pumpThumbs() {
    if (this.pumping) return;
    this.pumping = true;
    const run = () => {
      const t0 = performance.now();
      while (this.thumbQueue.length && performance.now() - t0 < 8) this.thumbQueue.shift()!.paint?.();
      if (this.thumbQueue.length) setTimeout(run, 30); else this.pumping = false;
    };
    setTimeout(run, 250);
  }

  private select(item?: Item) {
    for (const r of this.list.querySelectorAll('.row.on')) r.classList.remove('on');
    const row = item && this.rows.get(item.id);
    if (row) { row.classList.add('on'); row.scrollIntoView({ block: 'nearest' }); }
  }

  private step(delta: number) {
    if (!this.section?.items || !this.visible.length) return;
    const i = this.item ? this.visible.indexOf(this.item) : -1;
    const n = Math.max(0, Math.min(this.visible.length - 1, i < 0 ? 0 : i + delta));
    if (this.visible[n] !== this.item) this.go(this.section.id, this.visible[n].id);
  }

  // ── keyboard ──
  private key(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); this.openPalette(); return; }
    if (document.querySelector('.scrim')) return;
    const t = e.target as HTMLElement;
    const typing = t instanceof HTMLInputElement && t.type !== 'range' && t.type !== 'checkbox' || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement;
    if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
    if (this.keyHandler?.(e)) { e.preventDefault(); return; }
    switch (e.key) {
      case '/': e.preventDefault(); this.searchInput?.focus(); this.searchInput?.select(); break;
      case 'ArrowDown': case 'j': e.preventDefault(); this.step(1); break;
      case 'ArrowUp': case 'k': e.preventDefault(); this.step(-1); break;
      case 'PageDown': e.preventDefault(); this.step(10); break;
      case 'PageUp': e.preventDefault(); this.step(-10); break;
      case 'Home': e.preventDefault(); this.step(-1e9); break;
      case 'End': e.preventDefault(); this.step(1e9); break;
      case '?': this.openHelp(); break;
      case '[': case ']': {
        const i = sections.indexOf(this.section!);
        const n = sections[(i + (e.key === ']' ? 1 : sections.length - 1)) % sections.length];
        this.go(n.id); break;
      }
    }
  }

  // ── overlays ──
  private overlay(content: HTMLElement) {
    const scrim = h('div', { class: 'scrim', onmousedown: (e: MouseEvent) => { if (e.target === scrim) close(); } }, content);
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.preventDefault(); close(); } };
    const close = () => { scrim.remove(); window.removeEventListener('keydown', onKey, true); };
    window.addEventListener('keydown', onKey, true);
    document.querySelector('.scrim')?.remove();
    document.body.appendChild(scrim);
    return close;
  }

  private openHelp() {
    const rows: [string[], string][] = [
      [['⌘', 'K'], 'Search every asset on the disc'],
      [['/'], 'Filter the current list'],
      [['↑', '↓'], 'Previous / next asset (also J / K)'],
      [['['], 'Previous section'], [[']'], 'Next section'],
      [['Space'], 'Play / pause sound, music or animation'],
      [['←', '→'], 'Step through an animation'],
      [['1', '2', '3'], 'Switch view modes'],
      [['F'], 'Fit to window / reset camera'],
      [['Wheel'], 'Zoom · drag to pan or orbit'],
      [['?'], 'This cheat sheet'],
    ];
    this.overlay(h('div', { class: 'help' }, h('h2', null, 'Keyboard'),
      h('dl', null, rows.map(([keys, text]) => [h('dt', null, keys.map(k => h('kbd', null, k))), h('dd', null, text)]))));
  }

  private openPalette() {
    type Hit = { section: Section; item?: Item; score: number };
    const input = h('input', { placeholder: 'Jump to an actor, view, sound, script…', spellcheck: false }) as HTMLInputElement;
    const results = h('div', { class: 'results' });
    let hits: Hit[] = [], cursor = 0;
    const close = this.overlay(h('div', { class: 'palette' }, input, results,
      h('div', { class: 'hint' }, h('span', null, h('kbd', null, '↑'), ' ', h('kbd', null, '↓'), ' navigate'), h('span', null, h('kbd', null, '↵'), ' open'), h('span', null, h('kbd', null, 'esc'), ' close'))));
    const paint = () => {
      clear(results);
      hits.forEach((hit, i) => {
        const el = h('button', { class: 'res' + (i === cursor ? ' on' : ''), onclick: () => open(i), onmousemove: () => { if (cursor !== i) { cursor = i; paint(); } } },
          icon(hit.section.icon), h('span', null, hit.item ? hit.item.title : hit.section.label),
          h('small', null, hit.item ? `${hit.section.label}${hit.item.subtitle ? ' · ' + hit.item.subtitle : ''}` : 'Section'));
        results.appendChild(el);
        if (i === cursor) el.scrollIntoView({ block: 'nearest' });
      });
      if (!hits.length) results.appendChild(h('div', { class: 'empty' }, 'No matches'));
    };
    const search = () => {
      const q = input.value.trim().toLowerCase();
      hits = [];
      for (const s of sections) {
        if (!q || s.label.toLowerCase().includes(q)) hits.push({ section: s, score: q ? 0 : 5 });
        if (!q || !s.items) continue;
        for (const it of this.items(s)) {
          const title = it.title.toLowerCase();
          const idx = title.indexOf(q);
          if (idx >= 0) hits.push({ section: s, item: it, score: idx === 0 ? (title === q ? 1 : 2) : 3 });
          else if ((it.subtitle ?? '').toLowerCase().includes(q) || (it.keywords ?? '').toLowerCase().includes(q)) hits.push({ section: s, item: it, score: 4 });
        }
      }
      hits.sort((a, b) => a.score - b.score);
      hits = hits.slice(0, 60); cursor = 0; paint();
    };
    const open = (i: number) => { const hit = hits[i]; if (!hit) return; close(); this.go(hit.section.id, hit.item?.id); };
    input.oninput = search;
    input.onkeydown = e => {
      if (e.key === 'ArrowDown') { e.preventDefault(); cursor = Math.min(hits.length - 1, cursor + 1); paint(); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); cursor = Math.max(0, cursor - 1); paint(); }
      else if (e.key === 'Enter') { e.preventDefault(); open(cursor); }
    };
    search();
    input.focus();
  }
}

void boot();
