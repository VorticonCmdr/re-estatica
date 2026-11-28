import { indexedToImageData } from '../lib/images.ts';
import { h, icon } from './dom.ts';
import { paintThumb } from './pixelstage.ts';
import { getView, viewNumber } from './sec-images.ts';
import { sections } from './sections.ts';
import type { Section } from './types.ts';

export const overviewSection: Section = {
  id: 'overview', label: 'Overview', icon: 'home',
  blurb: 'Everything on the disc at a glance.',
  render(ctx, _item, stageEl) {
    const g = ctx.game;
    const views = g.viewPaths();
    const heroCanvas = h('canvas', { width: 320, height: 200 });
    const pick = views[Math.floor(Math.random() * views.length)];
    if (pick) heroCanvas.getContext('2d')!.putImageData(indexedToImageData(getView(ctx, pick).colour, g.palette, 320, 200), 0, 0);
    const cards = sections.filter(s => s.id !== 'overview').map(s => {
      const n = s.count ? s.count(ctx) : s.items ? s.items(ctx).length : 0;
      return h('a', { class: 'card', href: ctx.href(s.id) }, icon(s.icon), n ? h('span', { class: 'n' }, n.toLocaleString()) : null, h('b', null, s.label), h('p', null, s.blurb));
    });
    const io = new IntersectionObserver(entries => {
      for (const en of entries) {
        if (!en.isIntersecting) continue;
        io.unobserve(en.target);
        const c = en.target as HTMLCanvasElement;
        requestAnimationFrame(() => paintThumb(c, indexedToImageData(getView(ctx, c.dataset.path!).colour, g.palette, 320, 200)));
      }
    }, { rootMargin: '400px' });
    const strip = h('div', { class: 'strip' }, views.map(p => {
      const c = h('canvas', { dataset: { path: p } });
      io.observe(c);
      return h('a', { href: ctx.href('views', String(viewNumber(p))) }, c, h('span', null, String(viewNumber(p)).padStart(3, '0')));
    }));
    stageEl.appendChild(h('div', { class: 'overview' },
      h('div', { class: 'hero' }, heroCanvas, h('div', null,
        h('h1', null, 'E', h('em', null, 'c'), 'statica'),
        h('p', null, 'Andrew Spencer Studios, 1994. A world of ellipsoids: characters built from squashed spheres, posed by inverse kinematics over pre-rendered backdrops. This explorer decodes the original CD image live — nothing is extracted or converted ahead of time.'))),
      h('div', { class: 'cards' }, cards),
      h('div', { class: 'strip-title' }, `All ${views.length} backdrops`),
      strip));
    return () => io.disconnect();
  },
};
