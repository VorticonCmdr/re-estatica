//! Game-side driver of the enhanced renderer.
use super::{Backdrop, DrawList, Inputs, Renderer};
use crate::raster::Tables as RTables;
use crate::{Game, PIXELS};

/// Enhanced-renderer state owned by [`Game`].
#[derive(Default)]
pub struct EnhState {
    pub renderer: Renderer,
    /// The draw list of the last logic frame (world space, solved poses).
    pub list: DrawList,
    pre: Vec<u8>,
    alt: Vec<u8>,
    mask: Vec<u8>,
    /// SmoothAnimation / SplineInterpolation presentation state (see [`crate::anim`]).
    pub anim: crate::anim::Presenter,
    /// Settings / cut counter of the last `render` (display-rate redraws need a full render
    /// after a change).
    pub(crate) rendered: Option<crate::enhance::Enhancements>,
    pub(crate) rendered_cuts: u32,
}

impl Game {
    /// The enhanced counterpart of [`Game::render`]: the same frame logic (title, view, solve,
    /// held things, overlays, menu, save thumbnail from the original rasteriser), then the frame
    /// is drawn by the enhanced renderer at the configured scale.
    pub(crate) fn render_enhanced(&mut self) {
        if self.front.shows_title() {
            self.draw_title();
            self.draw_front();
            self.enh.renderer.present_indexed(&mut self.frame, &self.fb.colour, &self.assets.pal32, &self.enhance);
            return;
        }
        match self.assets.view(self.cam) {
            Some(v) if self.cam != 0 => self.fb.load(&v.colour, &v.depth),
            _ => self.fb.clear(0),
        }
        let drawn = self.draw_order();
        for &i in &drawn {
            if let Some(t) = self.things[i].as_mut() {
                t.actor.solve();
            }
        }
        for &i in &drawn {
            self.place_held_thing(i);
        }
        // the original picture is still drawn at 320×200: it is the save-game thumbnail and the
        // perf counters, and keeps those independent of the enhancements
        let t = RTables { shade: &self.assets.shade, mappal: &self.assets.mappal, light: &self.assets.light, atan: &self.assets.atan };
        let pass = self.options.detail.min(2);
        let mut px = 0;
        for &i in &drawn {
            if let Some(th) = self.things[i].as_ref() {
                px += crate::game::draw_actor_pass(&mut self.fb, &t, &self.iview, &th.actor, pass);
            }
        }
        self.perf.things_drawn = drawn.len() as u32;
        self.perf.parts_active = drawn.iter().filter_map(|&i| self.things[i].as_ref()).map(|t| t.actor.parts.len() as u32).sum();
        self.perf.pixels_drawn = px as u32;
        let epass = if self.enhance.max_detail > 0 { 2 } else { pass };
        if self.anim_active() {
            // presented poses (interpolated / spline, float solve) instead of the logic poses
            if !self.enh.anim.in_tick || self.enh.anim.cur.is_empty() && !drawn.is_empty() {
                self.anim_capture(true);
            }
            self.anim_refresh_solved();
            let a = self.anim_alpha();
            self.anim_build_list(a, epass);
        } else {
            self.enh.list.clear();
            for &i in &drawn {
                if let Some(th) = self.things[i].as_ref() {
                    self.enh.list.push_actor(&th.actor, epass);
                }
            }
        }
        // overlay layer: draw subtitles / graphics / menu twice over two different backgrounds;
        // a pixel belongs to the overlay iff either pass changed it
        let st = &mut self.enh;
        st.pre.clear();
        st.pre.extend_from_slice(&self.fb.colour);
        self.overlay.draw(&mut self.fb.colour, &self.font);
        if self.front.active() {
            self.draw_front();
        } else {
            self.snapshot.copy_from_slice(&self.fb.colour);
        }
        let mut alt = std::mem::take(&mut self.enh.alt);
        alt.clear();
        alt.extend(self.enh.pre.iter().map(|&c| c ^ 1));
        std::mem::swap(&mut self.fb.colour, &mut alt);
        self.overlay.draw(&mut self.fb.colour, &self.font);
        if self.front.active() {
            self.draw_front();
        }
        std::mem::swap(&mut self.fb.colour, &mut alt);
        let st = &mut self.enh;
        st.mask.clear();
        st.mask.extend((0..PIXELS).map(|i| (self.fb.colour[i] != st.pre[i] || alt[i] != st.pre[i] ^ 1) as u8));
        st.alt = alt;
        st.renderer.set_overlay(&self.fb.colour, &st.mask);
        self.present_enhanced();
    }

    /// Draw the enhanced frame from the current draw list (`self.enh.list`), backdrop and
    /// overlay layer, without running any game logic.
    ///
    /// **Seam for display-rate pose interpolation:** a caller rendering between logic frames
    /// fills `self.enh.list` (e.g. `list.clear()` then [`DrawList::push_actor`] for each drawn
    /// thing with interpolated part states, or by writing [`super::DrawPart`]s directly) and calls
    /// this; the underlying call is
    /// [`Renderer::render`]`(&mut frame, &Inputs, &DrawList, &Enhancements)`.
    pub fn present_enhanced(&mut self) {
        if self.cam != 0 {
            let _ = self.assets.view(self.cam);
        }
        let Game { assets, enh, frame, view, enhance, cam, .. } = self;
        let backdrop = if *cam != 0 {
            assets.cached_view(*cam).map(|v| Backdrop { cam: *cam, colour: &v.colour, depth: &v.depth })
        } else {
            None
        };
        let inp = Inputs { view, backdrop, pal32: &assets.pal32, shade: &assets.shade, light: &assets.light };
        enh.renderer.render(frame, &inp, &enh.list, enhance);
    }
}
