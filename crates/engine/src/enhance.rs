//! Optional enhancements over the original game. Everything defaults to OFF / original, in which
//! case the engine must behave and render bit-identically to the DOS executable (the exact-raster
//! and real-save tests run with defaults).
//!
//! Shells address settings by a stable numeric id (`Setting as u32`) with integer values, so new
//! toggles need no new platform exports: `Game::enhancement(id)`, `Game::set_enhancement(id, v)`.

macro_rules! settings {
    ($( $(#[$doc:meta])* $name:ident = $id:literal : $field:ident, max $max:literal ; )*) => {
        /// Stable setting ids. Never renumber; append only.
        #[repr(u32)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Setting { $( $(#[$doc])* $name = $id, )* }

        impl Setting {
            pub const ALL: &'static [Setting] = &[ $( Setting::$name, )* ];
            pub fn from_id(id: u32) -> Option<Setting> { match id { $( $id => Some(Setting::$name), )* _ => None } }
            /// Largest valid value (values are 0..=max; 0 is always "original").
            pub fn max(self) -> i32 { match self { $( Setting::$name => $max, )* } }
        }

        /// Current values, one field per [`Setting`]. `Default` = all zero = original behaviour.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct Enhancements { $( pub $field: i32, )* }

        impl Enhancements {
            pub fn get(&self, s: Setting) -> i32 { match s { $( Setting::$name => self.$field, )* } }
            pub fn set(&mut self, s: Setting, v: i32) {
                let v = v.clamp(0, s.max());
                match s { $( Setting::$name => self.$field = v, )* }
            }
        }
    };
}

settings! {
    // ── graphics: characters ──
    /// Internal render scale for characters and output frame: 0 = 320×200 original, 1 = 2×, 2 = 3×, 3 = 4×.
    RenderScale = 1: render_scale, max 3;
    /// 1 = per-pixel perspective ellipsoids instead of the original weak-perspective discs.
    TruePerspective = 2: true_perspective, max 1;
    /// 0 = original 32-step ramps, 1 = ordered dither between steps, 2 = smooth interpolation.
    SmoothShading = 3: smooth_shading, max 2;
    /// 1 = per-view light direction with specular/rim instead of the baked screen-space shade table.
    RealLighting = 4: real_lighting, max 1;
    /// 0 = hard creases, 1 = subtle, 2 = strong smooth blending where ellipsoids of one actor meet.
    SoftBlend = 5: soft_blend, max 2;
    /// 0 = none, 1 = soft blob under each actor, 2 = analytic ellipsoid shadows cast onto the backdrop depth.
    Shadows = 6: shadows, max 2;
    /// 1 = analytic ambient occlusion between parts.
    AmbientOcclusion = 7: ambient_occlusion, max 1;
    /// 1 = draw every part regardless of the detail-level flags.
    MaxDetail = 8: max_detail, max 1;
    // ── graphics: backdrop ──
    /// Backdrop upscaler used when RenderScale > 0: 0 = nearest, 1 = Scale2x/3x family, 2 = xBR-style, 3 = bilinear.
    BackdropScaler = 9: backdrop_scaler, max 3;
    // ── animation ──
    /// 1 = render at display rate with poses interpolated between the 18.2 Hz logic frames.
    SmoothAnimation = 10: smooth_animation, max 1;
    /// 1 = spline (Catmull-Rom style) key interpolation and unquantised angles instead of linear / 1⁄256 turn.
    SplineInterpolation = 11: spline_interpolation, max 1;
    // ── audio ──
    /// 1 = distance attenuation and stereo placement of effects relative to the camera.
    PositionalAudio = 12: positional_audio, max 1;
    /// 0 = dry, 1 = light, 2 = full location-dependent reverb on effects.
    Reverb = 13: reverb, max 2;
    /// 0 = original nearest-sample playback, 1 = linear, 2 = band-limited interpolation.
    SampleInterpolation = 14: sample_interpolation, max 2;
    // ── gameplay ──
    /// 0 = original tank controls, 1 = camera-relative movement.
    ModernMovement = 15: modern_movement, max 1;
    /// 1 = fix known bugs of the original (each fix documented where it is applied).
    BugFixes = 16: bug_fixes, max 1;
}
