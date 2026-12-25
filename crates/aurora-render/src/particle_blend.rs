//! Scripted particle blend functions (`PSYS_PART_BLEND_FUNC_SOURCE` /
//! `PSYS_PART_BLEND_FUNC_DEST`), as the Legacy Viewer draws them:
//! LLDrawPoolAlpha::renderAlpha (indra/newview/lldrawpoolalpha.cpp, LGPL 2.1)
//! sets `gGL.blendFunc(src, dst, mAlphaSFactor, mAlphaDFactor)` for each
//! particle draw, with the colour factors the script asked for and the scene
//! alpha (the glow) dimmed by what the particle stops, and turns the alpha
//! test off when neither factor reads the source alpha.
//!
//! The ordinary pair (source alpha, one minus source alpha) and the usual
//! additive one (source alpha, one) keep the one particle pipeline. Any other
//! pair is marked on the instance (`particle_flags::BLEND_FUNC`, factors in
//! the flags' upper bits) and drawn with its own pipeline, made the first
//! time a particle needs it. The particles stay in their back-to-front order:
//! a pipeline change splits the draw, it never regroups.

use crate::{ParticleInstance, particle_flags};
use std::ops::Range;
use std::sync::OnceLock;

/// `LLPartData::LL_PART_BF_*`, the order of LLRender::eBlendFactor.
const BF_ONE: u32 = 0;
const BF_ZERO: u32 = 1;
const BF_DEST_COLOR: u32 = 2;
const BF_SOURCE_COLOR: u32 = 3;
const BF_ONE_MINUS_DEST_COLOR: u32 = 4;
const BF_ONE_MINUS_SOURCE_COLOR: u32 = 5;
const BF_SOURCE_ALPHA: u32 = 7;
const BF_ONE_MINUS_SOURCE_ALPHA: u32 = 9;
/// Factors on the wire, `LL_PART_BF_COUNT`.
const FACTORS: u32 = 10;
/// Pipelines a renderer can hold: one per (source, destination) pair.
pub(crate) const PAIRS: usize = (FACTORS * FACTORS) as usize;

const SHIFT: u32 = 16;

/// A factor the wire allows (no destination alpha, which LLPartData refuses).
fn valid(f: u8) -> bool {
    u32::from(f) < FACTORS && f != 6 && f != 8
}

/// The flags of a particle with scripted blend factors (`LL_PART_BF_*`),
/// to be or-ed into its instance's: none for the two pairs the ordinary
/// pipeline draws (the default, and `ADDITIVE` for source alpha + one,
/// which the caller marks itself).
pub fn flags(src: u8, dst: u8) -> u32 {
    // LLPartData::unpackBlock resets an invalid pair to the default
    let (src, dst) = if valid(src) && valid(dst) {
        (u32::from(src), u32::from(dst))
    } else {
        (BF_SOURCE_ALPHA, BF_ONE_MINUS_SOURCE_ALPHA)
    };
    if src == BF_SOURCE_ALPHA && (dst == BF_ONE_MINUS_SOURCE_ALPHA || dst == BF_ONE) {
        return 0;
    }
    let mut flags = particle_flags::BLEND_FUNC | (src << SHIFT) | (dst << (SHIFT + 4));
    // LLDrawPoolAlpha::renderAlpha: "a custom blend function that may
    // require rendering of invisible fragments" (minimum alpha 0)
    if src != BF_SOURCE_ALPHA && dst != BF_SOURCE_ALPHA {
        flags |= particle_flags::KEEP_ZERO_ALPHA;
    }
    // the additive fog of the ordinary additive particles
    if dst == BF_ONE {
        flags |= particle_flags::ADDITIVE;
    }
    flags
}

/// The pipeline an instance is drawn with: `None` for the ordinary one, or
/// its pair's index.
#[inline]
pub(crate) fn pair(p: &ParticleInstance) -> Option<usize> {
    if p.flags & particle_flags::BLEND_FUNC == 0 {
        return None;
    }
    let src = (p.flags >> SHIFT) & 0xF;
    let dst = (p.flags >> (SHIFT + 4)) & 0xF;
    (src < FACTORS && dst < FACTORS).then_some((src * FACTORS + dst) as usize)
}

/// The blend of a pair's pipeline: the script's colour factors on the
/// shader's straight colour; the scene alpha (glow) kept as the ordinary
/// particles keep it, dimmed by the particle's alpha (mAlphaSFactor zero,
/// mAlphaDFactor one minus source alpha).
pub(crate) fn blend_state(pair: usize) -> wgpu::BlendState {
    let factor = |f: u32| match f {
        BF_ONE => wgpu::BlendFactor::One,
        BF_ZERO => wgpu::BlendFactor::Zero,
        BF_DEST_COLOR => wgpu::BlendFactor::Dst,
        BF_SOURCE_COLOR => wgpu::BlendFactor::Src,
        BF_ONE_MINUS_DEST_COLOR => wgpu::BlendFactor::OneMinusDst,
        BF_ONE_MINUS_SOURCE_COLOR => wgpu::BlendFactor::OneMinusSrc,
        BF_SOURCE_ALPHA => wgpu::BlendFactor::SrcAlpha,
        _ => wgpu::BlendFactor::OneMinusSrcAlpha,
    };
    let pair = pair as u32;
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: factor(pair / FACTORS),
            dst_factor: factor(pair % FACTORS),
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

/// The frame's particle draws: consecutive instances of one pipeline.
#[derive(Default)]
pub(crate) struct Runs {
    pub runs: Vec<(Range<u32>, Option<usize>)>,
}

impl Runs {
    /// Splits the uploaded instances where their pipeline changes. All
    /// ordinary (the usual frame): one run, nothing else looked at again.
    pub fn plan(&mut self, particles: &[ParticleInstance]) {
        self.runs.clear();
        if particles.is_empty() {
            return;
        }
        if !particles.iter().any(|p| p.flags & particle_flags::BLEND_FUNC != 0) {
            self.runs.push((0..particles.len() as u32, None));
            return;
        }
        let mut from = 0;
        let mut current = pair(&particles[0]);
        for (i, p) in particles.iter().enumerate().skip(1) {
            let next = pair(p);
            if next != current {
                self.runs.push((from as u32..i as u32, current));
                from = i;
                current = next;
            }
        }
        self.runs.push((from as u32..particles.len() as u32, current));
    }
}

/// What a pair's pipeline is made from, kept from the renderer's last
/// pipeline build (its shader, layout and sample count): a new MSAA or SSR
/// setting makes them again, and with them an empty set.
pub(crate) struct Pipelines {
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    samples: u32,
    variants: [OnceLock<wgpu::RenderPipeline>; PAIRS],
}

impl Pipelines {
    pub fn new(module: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, samples: u32) -> Self {
        Self {
            module: module.clone(),
            layout: layout.clone(),
            samples,
            variants: [const { OnceLock::new() }; PAIRS],
        }
    }

    /// Makes the pipelines of the runs that have none yet, before the pass
    /// is recorded (a first use waits for its compile once).
    pub fn ensure(
        &self,
        device: &wgpu::Device,
        runs: &Runs,
        make: impl Fn(&wgpu::Device, &wgpu::ShaderModule, &wgpu::PipelineLayout, u32, wgpu::BlendState) -> wgpu::RenderPipeline,
    ) {
        for (_, pair) in &runs.runs {
            if let Some(pair) = *pair {
                self.variants[pair].get_or_init(|| {
                    log::info!("particles: blend pipeline {} made on first use", pair);
                    make(device, &self.module, &self.layout, self.samples, blend_state(pair))
                });
            }
        }
    }

    /// A pair's pipeline, once [`Self::ensure`]d.
    pub fn get(&self, pair: usize) -> Option<&wgpu::RenderPipeline> {
        self.variants.get(pair)?.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(flags: u32) -> ParticleInstance {
        ParticleInstance {
            flags,
            ..Default::default()
        }
    }

    #[test]
    fn ordinary_pairs_keep_the_ordinary_pipeline() {
        assert_eq!(flags(7, 9), 0);
        assert_eq!(flags(7, 0), 0);
        // invalid (destination alpha, out of range): the default
        assert_eq!(flags(6, 0), 0);
        assert_eq!(flags(0, 8), 0);
        assert_eq!(flags(42, 1), 0);
    }

    #[test]
    fn scripted_pairs_get_their_own() {
        // PSYS_PART_BF_ZERO, PSYS_PART_BF_SOURCE_ALPHA (#1944's mask)
        let f = flags(1, 7);
        assert_ne!(f & particle_flags::BLEND_FUNC, 0);
        // reads the source alpha: the alpha test stays
        assert_eq!(f & particle_flags::KEEP_ZERO_ALPHA, 0);
        assert_eq!(pair(&inst(f)), Some(17));
        let b = blend_state(17);
        assert_eq!(b.color.src_factor, wgpu::BlendFactor::Zero);
        assert_eq!(b.color.dst_factor, wgpu::BlendFactor::SrcAlpha);
        assert_eq!(b.alpha.dst_factor, wgpu::BlendFactor::OneMinusSrcAlpha);
        // one + one: additive without the source alpha
        let f = flags(0, 0);
        assert_ne!(f & particle_flags::KEEP_ZERO_ALPHA, 0);
        assert_ne!(f & particle_flags::ADDITIVE, 0);
        let b = blend_state(pair(&inst(f)).unwrap());
        assert_eq!(
            (b.color.src_factor, b.color.dst_factor),
            (wgpu::BlendFactor::One, wgpu::BlendFactor::One)
        );
        // dest colour, zero: a multiply
        let b = blend_state(pair(&inst(flags(2, 1))).unwrap());
        assert_eq!(
            (b.color.src_factor, b.color.dst_factor),
            (wgpu::BlendFactor::Dst, wgpu::BlendFactor::Zero)
        );
        // one minus dest colour, one minus source colour
        let b = blend_state(pair(&inst(flags(4, 5))).unwrap());
        assert_eq!(
            (b.color.src_factor, b.color.dst_factor),
            (wgpu::BlendFactor::OneMinusDst, wgpu::BlendFactor::OneMinusSrc)
        );
    }

    #[test]
    fn runs_split_in_order_only() {
        let mut runs = Runs::default();
        runs.plan(&[]);
        assert!(runs.runs.is_empty());
        runs.plan(&[inst(0), inst(particle_flags::ADDITIVE), inst(0)]);
        assert_eq!(runs.runs, vec![(0..3, None)]);
        let m = flags(1, 7);
        let a = flags(0, 0);
        runs.plan(&[inst(0), inst(m), inst(m), inst(0), inst(a), inst(m)]);
        assert_eq!(
            runs.runs,
            vec![(0..1, None), (1..3, Some(17)), (3..4, None), (4..5, Some(0)), (5..6, Some(17))]
        );
    }
}
