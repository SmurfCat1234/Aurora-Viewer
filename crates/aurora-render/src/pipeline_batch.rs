//! The scene's pipelines compiled together on worker threads
//! (`Backend::make_pipelines`). A new build's first start finds no pipeline
//! of its own in the cache (its identity names the build,
//! `pipeline_cache.rs`): one after another on the making thread, the driver
//! took 11 s for them on a fast PC, and over the 90 s an update's helper
//! waits for the first frame on slower ones, which then rolled the update
//! back. Drivers compile pipelines on several threads at once.
//!
//! Each `pipe` of the scene set is added to a [`Batch`], which gives back a
//! [`Slot`]; the batch is then run, and every slot taken from what it made
//! ([`Resolve`]). Every worker keeps the error scopes of the making thread's
//! [`crate::gpu_alloc::scoped_apart`] (`gpu_alloc::on_worker`): a pipeline
//! refused at the start still makes the renderer again.
//!
//! Most pipelines of the set come in two that differ only in their culling
//! (the two sides of the blended faces, of the opaque and masked ones).
//! Compiled at the same time, the driver compiled the same code twice: 15
//! to 25 s each for the blended ones on an RTX 4080 SUPER with no cache.
//! The first of two is made first ([`Plan`]); the other waits for it, and
//! the driver then gives it in under a second (measured on NVIDIA 617.14).
//! A difference in any other state (the depth written, the blend, the
//! targets) is compiled again: those pipelines are not made to wait. The
//! pipelines of the shaders with the most variants (the heavy ones,
//! `fs_blend`) start first, so the last ones to finish are light.
//! `AURORA_PIPELINE_SHARE=0` makes them all at once in the set's order, as
//! before, to compare.

use super::{PipeDesc, make_pipeline};
use parking_lot::{Condvar, Mutex};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;
use std::time::Instant;

/// At most this many workers: drivers compile in parallel, but each
/// compile holds memory of its own.
const MAX_WORKERS: usize = 12;

/// A pipeline the batch will make.
pub(super) struct Slot(usize);

/// A [`PipeDesc`] whose texts outlive the closure that wrote it.
struct Owned {
    label: String,
    vs: String,
    fs: Option<String>,
    constants: Vec<(String, f64)>,
    /// The rest of the description (its texts left empty).
    rest: PipeDesc<'static>,
}

impl Owned {
    fn new(d: PipeDesc<'_>) -> Self {
        Self {
            label: d.label.to_owned(),
            vs: d.vs.to_owned(),
            fs: d.fs.map(str::to_owned),
            constants: d.constants.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            rest: PipeDesc {
                label: "",
                vs: "",
                fs: None,
                constants: &[],
                ..d
            },
        }
    }
}

struct Job<'a> {
    module: &'a wgpu::ShaderModule,
    layout: &'a wgpu::PipelineLayout,
    desc: Owned,
}

impl Job<'_> {
    fn make(&self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let d = &self.desc;
        let constants: Vec<(&str, f64)> = d.constants.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        make_pipeline(
            device,
            self.module,
            self.layout,
            PipeDesc {
                label: &d.label,
                vs: &d.vs,
                fs: d.fs.as_deref(),
                constants: &constants,
                ..d.rest
            },
        )
    }
}

/// Pipelines to make together.
#[derive(Default)]
pub(super) struct Batch<'a> {
    jobs: RefCell<Vec<Job<'a>>>,
}

impl<'a> Batch<'a> {
    pub(super) fn add(&self, module: &'a wgpu::ShaderModule, layout: &'a wgpu::PipelineLayout, d: PipeDesc<'_>) -> Slot {
        let mut jobs = self.jobs.borrow_mut();
        jobs.push(Job {
            module,
            layout,
            desc: Owned::new(d),
        });
        Slot(jobs.len() - 1)
    }

    /// Every pipeline made, on up to [`MAX_WORKERS`] threads; those no
    /// worker could take (none could start) on this one.
    pub(super) fn run(self, device: &wgpu::Device) -> Done {
        let jobs = self.jobs.into_inner();
        let started = Instant::now();
        let made: Vec<OnceLock<wgpu::RenderPipeline>> = jobs.iter().map(|_| OnceLock::new()).collect();
        let workers = std::thread::available_parallelism()
            .map_or(4, std::num::NonZero::get)
            .min(MAX_WORKERS)
            .min(jobs.len());
        let parent = crate::gpu_alloc::enclosing();
        // the workers take this thread's cache, its scope's on a renderer's
        // pipeline worker (pipeline_cache::enter)
        let cache = crate::pipeline_cache::capture(device);
        let plan = Plan::new(&jobs, share());
        let shaders = plan.leaders.len();
        let sched = Sched::new(plan);
        let mut ran = 0;
        std::thread::scope(|s| {
            for n in 0..workers {
                let (jobs, made, sched, parent, cache) = (&jobs, &made, &sched, parent.as_deref(), &cache);
                let spawned = std::thread::Builder::new()
                    .name(format!("aurora-pipelines-{n}"))
                    .spawn_scoped(s, move || {
                        let _cache = crate::pipeline_cache::enter(cache);
                        crate::gpu_alloc::on_worker(device, parent, || {
                            while let Some(i) = sched.take() {
                                if let (Some(job), Some(slot)) = (jobs.get(i), made.get(i)) {
                                    let _ = slot.set(job.make(device));
                                }
                                sched.done(i);
                            }
                        });
                    });
                match spawned {
                    Ok(_) => ran += 1,
                    Err(e) => {
                        log::warn!("pipelines: cannot start worker {n}: {e}");
                        break;
                    }
                }
            }
        });
        for (job, slot) in jobs.iter().zip(&made) {
            if slot.get().is_none() {
                let _ = slot.set(job.make(device));
            }
        }
        log::info!(
            "pipelines: {} made ({shaders} shader sets, each made first) on {ran} threads in {:.0} ms",
            jobs.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
        Done(made.into_iter().map(OnceLock::into_inner).collect())
    }
}

/// Whether the pipelines of one shader wait for the first of them
/// (`AURORA_PIPELINE_SHARE=0`: no, all at once, as before).
fn share() -> bool {
    std::env::var("AURORA_PIPELINE_SHARE").map_or(true, |v| v.trim() != "0")
}

/// What the driver compiles of a job: its module, entry points,
/// constants and every fixed state but the culling (`state`, the rest of
/// its description written out). Jobs with the same key differ only in
/// their culling, which the driver does not compile again.
#[derive(PartialEq, Eq, Hash)]
struct Key {
    module: usize,
    vs: String,
    fs: Option<String>,
    constants: Vec<(String, u64)>,
    state: String,
}

fn key(job: &Job<'_>) -> Key {
    let d = &job.desc;
    Key {
        module: std::ptr::from_ref(job.module) as usize,
        vs: d.vs.clone(),
        fs: d.fs.clone(),
        constants: d.constants.iter().map(|(k, v)| (k.clone(), v.to_bits())).collect(),
        state: format!("{:?}", PipeDesc { cull: None, ..d.rest }),
    }
}

/// The order of a batch: the first job of each key (its leader), and for
/// each leader the jobs that wait for it. The leaders of the fragment
/// shaders with the most jobs come first, in the set's order otherwise.
struct Plan {
    leaders: Vec<usize>,
    followers: Vec<Vec<usize>>,
}

impl Plan {
    fn new(jobs: &[Job<'_>], share: bool) -> Self {
        let keys: Vec<Key> = jobs.iter().map(key).collect();
        Self::from_keys(&keys, share)
    }

    fn from_keys(keys: &[Key], share: bool) -> Self {
        let mut followers: Vec<Vec<usize>> = vec![Vec::new(); keys.len()];
        if !share {
            return Self {
                leaders: (0..keys.len()).collect(),
                followers,
            };
        }
        let mut leaders = Vec::new();
        let mut first: HashMap<&Key, usize> = HashMap::new();
        let mut variants: HashMap<(usize, Option<&str>), usize> = HashMap::new();
        for (i, k) in keys.iter().enumerate() {
            *variants.entry((k.module, k.fs.as_deref())).or_default() += 1;
            match first.entry(k) {
                std::collections::hash_map::Entry::Occupied(e) => followers[*e.get()].push(i),
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(i);
                    leaders.push(i);
                }
            }
        }
        // (stable: the set's order among as many variants)
        leaders.sort_by_key(|&i| std::cmp::Reverse(variants[&(keys[i].module, keys[i].fs.as_deref())]));
        Self { leaders, followers }
    }
}

/// The jobs the workers take: the followers of a made leader first (the
/// driver has their shader), then the next leader; a worker with none
/// waits while followers still wait for theirs.
struct Sched {
    state: Mutex<SchedState>,
    wake: Condvar,
}

struct SchedState {
    leaders: VecDeque<usize>,
    followers: Vec<Vec<usize>>,
    ready: VecDeque<usize>,
    /// Jobs no worker has taken yet.
    left: usize,
}

impl Sched {
    fn new(plan: Plan) -> Self {
        let left = plan.leaders.len() + plan.followers.iter().map(Vec::len).sum::<usize>();
        Self {
            state: Mutex::new(SchedState {
                leaders: plan.leaders.into(),
                followers: plan.followers,
                ready: VecDeque::new(),
                left,
            }),
            wake: Condvar::new(),
        }
    }

    /// The next job, or none once every job is taken.
    fn take(&self) -> Option<usize> {
        let mut s = self.state.lock();
        loop {
            if let Some(i) = s.ready.pop_front().or_else(|| s.leaders.pop_front()) {
                s.left -= 1;
                return Some(i);
            }
            if s.left == 0 {
                return None;
            }
            self.wake.wait(&mut s);
        }
    }

    /// Job `i` is made: its followers can go.
    fn done(&self, i: usize) {
        let mut s = self.state.lock();
        let follow = s.followers.get_mut(i).map(std::mem::take).unwrap_or_default();
        let woke = !follow.is_empty();
        s.ready.extend(follow);
        let finished = s.left == 0;
        drop(s);
        if woke || finished {
            self.wake.notify_all();
        }
    }
}

/// What a batch made, each taken once by its slot.
pub(super) struct Done(Vec<Option<wgpu::RenderPipeline>>);

/// A slot, or a value holding slots, turned into what the batch made.
pub(super) trait Resolve {
    type Out;
    fn resolve(self, done: &mut Done) -> Self::Out;
}

impl Resolve for Slot {
    type Out = wgpu::RenderPipeline;
    fn resolve(self, done: &mut Done) -> wgpu::RenderPipeline {
        done.0[self.0].take().expect("a batch's slot is taken once, after its run")
    }
}

/// A pipeline made outside the batch (its layout or module lived only in
/// the closure that made it).
impl Resolve for wgpu::RenderPipeline {
    type Out = Self;
    fn resolve(self, _: &mut Done) -> Self {
        self
    }
}

impl<T: Resolve, const N: usize> Resolve for [T; N] {
    type Out = [T::Out; N];
    fn resolve(self, done: &mut Done) -> Self::Out {
        self.map(|t| t.resolve(done))
    }
}

impl<T: Resolve> Resolve for Option<T> {
    type Out = Option<T::Out>;
    fn resolve(self, done: &mut Done) -> Self::Out {
        self.map(|t| t.resolve(done))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Vb;
    use super::*;

    fn desc(label: &'static str, fs: &'static str, constants: &'static [(&'static str, f64)]) -> PipeDesc<'static> {
        PipeDesc {
            label,
            vs: "vs_main",
            fs: Some(fs),
            vb: Vb::Mesh,
            cull: None,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
            depth_write: false,
            depth_compare: wgpu::CompareFunction::GreaterEqual,
            a2c: false,
            samples: 1,
            format: None,
            gbuf: None,
            albedo: false,
            range: None,
            depth_format: None,
            depth_bias: Default::default(),
            constants,
            polygon_line: false,
            unclipped_depth: false,
        }
    }

    fn key_of(module: usize, d: PipeDesc<'_>) -> Key {
        Key {
            module,
            vs: d.vs.to_owned(),
            fs: d.fs.map(str::to_owned),
            constants: d.constants.iter().map(|(k, v)| ((*k).to_owned(), v.to_bits())).collect(),
            state: format!(
                "{:?}",
                PipeDesc {
                    cull: None,
                    ..Owned::new(d).rest
                }
            ),
        }
    }

    #[test]
    fn only_the_other_side_waits_and_heavy_shaders_start_first() {
        let front = desc("blend front", "fs_blend", &[("WATER_CLIP", 1.0)]);
        let keys = [
            key_of(1, desc("opaque", "fs_opaque", &[])),
            key_of(1, front),
            // its other side: the same code, the driver's compile reused
            key_of(
                1,
                PipeDesc {
                    cull: Some(wgpu::Face::Back),
                    ..front
                },
            ),
            key_of(1, desc("blend under", "fs_blend", &[("WATER_CLIP", 2.0)])),
            // the depth written: compiled again, so it does not wait
            key_of(
                1,
                PipeDesc {
                    depth_write: true,
                    ..front
                },
            ),
            // another module: another shader, whatever its entry point
            key_of(2, front),
        ];
        let plan = Plan::from_keys(&keys, true);
        // fs_blend of module 1 has four jobs: its leaders first
        assert_eq!(plan.leaders, vec![1, 3, 4, 0, 5]);
        assert_eq!(plan.followers[1], vec![2]);
        assert!([0, 3, 4, 5].iter().all(|&i| plan.followers[i].is_empty()));
        // without sharing, all at once in the set's order
        let all = Plan::from_keys(&keys, false);
        assert_eq!(all.leaders, (0..6).collect::<Vec<_>>());
        assert!(all.followers.iter().all(Vec::is_empty));
    }

    #[test]
    fn every_job_is_taken_once_and_followers_after_their_leader() {
        let plan = Plan {
            leaders: vec![0, 3],
            followers: vec![vec![1, 2], vec![], vec![], vec![4]],
        };
        let sched = Sched::new(plan);
        let made: Mutex<Vec<usize>> = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    while let Some(i) = sched.take() {
                        made.lock().push(i);
                        sched.done(i);
                    }
                });
            }
        });
        let made = made.into_inner();
        let mut sorted = made.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2, 3, 4]);
        let at = |i: usize| made.iter().position(|&m| m == i).expect("made");
        assert!(at(1) > at(0) && at(2) > at(0) && at(4) > at(3));
    }

    #[test]
    fn a_description_keeps_its_texts_and_constants_once_owned() {
        // the constants of a closure's temporary, as `blend_pipe` writes them
        let owned = {
            let early = true;
            let constants = [("BLEND_EARLY_DISCARD", if early { 1.0 } else { 0.0 }), ("WATER_CLIP", 2.0)];
            Owned::new(PipeDesc {
                label: "blend",
                vs: "vs_main",
                fs: Some("fs_blend"),
                vb: Vb::Mesh,
                cull: Some(wgpu::Face::Back),
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
                depth_write: false,
                depth_compare: wgpu::CompareFunction::GreaterEqual,
                a2c: false,
                samples: 4,
                format: Some(wgpu::TextureFormat::Rgba16Float),
                gbuf: Some(wgpu::TextureFormat::Rgba16Unorm),
                albedo: false,
                range: None,
                depth_format: Some(wgpu::TextureFormat::Depth32Float),
                depth_bias: Default::default(),
                constants: &constants,
                polygon_line: false,
                unclipped_depth: true,
            })
        };
        assert_eq!(owned.label, "blend");
        assert_eq!(owned.vs, "vs_main");
        assert_eq!(owned.fs.as_deref(), Some("fs_blend"));
        assert_eq!(
            owned.constants,
            vec![("BLEND_EARLY_DISCARD".to_owned(), 1.0), ("WATER_CLIP".to_owned(), 2.0)]
        );
        // the rest as written
        assert_eq!(owned.rest.samples, 4);
        assert_eq!(owned.rest.gbuf, Some(wgpu::TextureFormat::Rgba16Unorm));
        assert!(owned.rest.unclipped_depth && !owned.rest.depth_write);
        assert_eq!(owned.rest.cull, Some(wgpu::Face::Back));
        assert_eq!(owned.rest.format, Some(wgpu::TextureFormat::Rgba16Float));
    }
}
