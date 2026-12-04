//! Graphics backend selection and hardware fallback policy.
//!
//! Aurora's primary renderer targets Vulkan (Metal on macOS) via `wgpu` and
//! requires modern GPU features (bindless texture arrays, indirect first
//! instance, and fragment storage buffers). Pre-Vulkan GPUs such as Intel HD
//! 4000 (Ivy Bridge) and older families (HD 3000 / Sandy Bridge) lack Vulkan
//! on Windows or lack descriptor indexing / compute shaders, and therefore
//! fall back to a compatibility OpenGL (`glow`) backend when available.

/// Environment variable overriding automatic backend selection.
pub const ENV_VAR: &str = "AURORA_BACKEND";

/// Backend requested by the user or environment (`AURORA_BACKEND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicsBackend {
    /// Try the platform's native backend (Vulkan / Metal) first and fall back
    /// to OpenGL (`glow`) if no compatible native device can be opened.
    #[default]
    Auto,
    /// Require Vulkan (`wgpu`).
    Vulkan,
    /// Require Metal (`wgpu`, macOS).
    Metal,
    /// Use the OpenGL compatibility backend (`glow`).
    OpenGl,
}

impl GraphicsBackend {
    /// Parses `AURORA_BACKEND` values (`auto`, `vulkan`, `vk`, `metal`, `gl`, `opengl`, `glow`).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Some(Self::Auto),
            "vulkan" | "vk" => Some(Self::Vulkan),
            "metal" | "mtl" => Some(Self::Metal),
            "gl" | "opengl" | "glow" => Some(Self::OpenGl),
            _ => None,
        }
    }

    /// Reads the backend preference from `AURORA_BACKEND`, defaulting to `Auto`.
    pub fn from_env() -> Self {
        let Ok(raw) = std::env::var(ENV_VAR) else {
            return Self::Auto;
        };
        match Self::parse(&raw) {
            Some(backend) => backend,
            None => {
                log::warn!("{ENV_VAR}={raw}: unknown backend (expected auto, vulkan, metal, gl); using auto");
                Self::Auto
            }
        }
    }
}

/// Active rendering backend selected for the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveBackend {
    Vulkan,
    Metal,
    OpenGl,
}

impl ActiveBackend {
    /// Platform's primary native backend.
    pub const fn platform_native() -> Self {
        if cfg!(any(target_os = "macos", target_os = "ios")) {
            Self::Metal
        } else {
            Self::Vulkan
        }
    }

    /// Maps a `wgpu::Backend` to `ActiveBackend`, if it is one of Aurora's supported backends.
    pub fn from_wgpu(backend: wgpu::Backend) -> Option<Self> {
        match backend {
            wgpu::Backend::Vulkan => Some(Self::Vulkan),
            wgpu::Backend::Metal => Some(Self::Metal),
            wgpu::Backend::Gl => Some(Self::OpenGl),
            _ => None,
        }
    }

    /// Human-readable backend name for logs, UI, and crash reports.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vulkan => "Vulkan",
            Self::Metal => "Metal",
            Self::OpenGl => "OpenGL (glow compatibility)",
        }
    }

    /// Whether this backend runs in the reduced-feature compatibility tier
    /// (without bindless textures, compute passes, or GPU culling).
    pub const fn is_compatibility_tier(self) -> bool {
        matches!(self, Self::OpenGl)
    }
}

/// Outcome of probing the platform's primary native backend (`wgpu` on Vulkan/Metal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeProbeOutcome {
    /// At least one native adapter opened with all required features.
    Ready,
    /// No native adapters were enumerated (e.g. Intel HD 4000 on Windows).
    NoAdapters,
    /// Native adapters were found, but all failed required feature/device checks.
    IncompatibleAdapters,
}

/// Why the compatibility backend was selected instead of the primary native one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackReason {
    /// Primary native backend succeeded or OpenGL was explicitly requested.
    None,
    /// No Vulkan/Metal adapter was available on the system.
    NoNativeAdapters,
    /// Native adapters lacked required features (bindless, indirect first instance, storage buffers).
    IncompatibleNativeHardware,
}

/// Final backend selection decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendDecision {
    pub selected: ActiveBackend,
    pub fallback: FallbackReason,
}

/// Chooses the active backend given the user preference, native probe outcome,
/// and whether the OpenGL (`glow`) compatibility backend is available.
pub fn decide(
    wanted: GraphicsBackend,
    platform_native: ActiveBackend,
    native: NativeProbeOutcome,
    gl_available: bool,
) -> Result<BackendDecision, &'static str> {
    match wanted {
        GraphicsBackend::OpenGl => {
            if gl_available {
                Ok(BackendDecision {
                    selected: ActiveBackend::OpenGl,
                    fallback: FallbackReason::None,
                })
            } else {
                Err("OpenGL (glow) backend requested via AURORA_BACKEND, but OpenGL is unavailable")
            }
        }
        GraphicsBackend::Vulkan => {
            if platform_native != ActiveBackend::Vulkan {
                return Err("Vulkan backend requested, but it is not the native backend on this platform");
            }
            match native {
                NativeProbeOutcome::Ready => Ok(BackendDecision {
                    selected: ActiveBackend::Vulkan,
                    fallback: FallbackReason::None,
                }),
                NativeProbeOutcome::NoAdapters => Err("Vulkan backend requested, but no Vulkan adapters were found"),
                NativeProbeOutcome::IncompatibleAdapters => Err("Vulkan backend requested, but no adapter meets the required features"),
            }
        }
        GraphicsBackend::Metal => {
            if platform_native != ActiveBackend::Metal {
                return Err("Metal backend requested, but it is only available on macOS");
            }
            match native {
                NativeProbeOutcome::Ready => Ok(BackendDecision {
                    selected: ActiveBackend::Metal,
                    fallback: FallbackReason::None,
                }),
                NativeProbeOutcome::NoAdapters => Err("Metal backend requested, but no Metal adapters were found"),
                NativeProbeOutcome::IncompatibleAdapters => Err("Metal backend requested, but no adapter meets the required features"),
            }
        }
        GraphicsBackend::Auto => match native {
            NativeProbeOutcome::Ready => Ok(BackendDecision {
                selected: platform_native,
                fallback: FallbackReason::None,
            }),
            NativeProbeOutcome::NoAdapters => {
                if gl_available {
                    Ok(BackendDecision {
                        selected: ActiveBackend::OpenGl,
                        fallback: FallbackReason::NoNativeAdapters,
                    })
                } else {
                    Err("no native GPU adapters found and OpenGL fallback is unavailable")
                }
            }
            NativeProbeOutcome::IncompatibleAdapters => {
                if gl_available {
                    Ok(BackendDecision {
                        selected: ActiveBackend::OpenGl,
                        fallback: FallbackReason::IncompatibleNativeHardware,
                    })
                } else {
                    Err("no compatible native GPU adapters found and OpenGL fallback is unavailable")
                }
            }
        },
    }
}

/// The texture slots of a binding array the renderer needs at least
/// (`main_thread.rs` `texture_page_limit` clamps to it).
pub const MIN_BINDING_ARRAY: u32 = 64;

/// The storage buffers the fragment stage of the world passes reads: the
/// frame group's 9, 16 and 24, the night sky's stars (stars.rs), the
/// records and the texture pages. One more than wgpu's downlevel minimum.
pub const FRAGMENT_STORAGE_BUFFERS: u32 = 5;

/// A requirement of the Vulkan renderer an adapter does not meet. Low-end
/// Android phones are the usual case: a Vulkan 1.1 driver without
/// `VK_EXT_descriptor_indexing`, or with small descriptor limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VulkanGap {
    /// No texture binding arrays indexed in the shaders (descriptor indexing).
    DescriptorIndexing,
    /// Binding arrays smaller than [`MIN_BINDING_ARRAY`].
    BindingArray { has: u32 },
    /// No `firstInstance` in indirect draws.
    IndirectFirstInstance,
    /// Fewer storage buffers per shader stage than [`FRAGMENT_STORAGE_BUFFERS`].
    StorageBuffers { has: u32 },
}

impl std::fmt::Display for VulkanGap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DescriptorIndexing => f.write_str("the GPU driver lacks descriptor indexing (texture binding arrays)"),
            Self::BindingArray { has } => {
                write!(
                    f,
                    "the GPU driver allows {has} textures in a binding array, {MIN_BINDING_ARRAY} are needed"
                )
            }
            Self::IndirectFirstInstance => f.write_str("INDIRECT_FIRST_INSTANCE unsupported"),
            Self::StorageBuffers { has } => write!(
                f,
                "the GPU driver allows {has} storage buffers per shader stage, {FRAGMENT_STORAGE_BUFFERS} are needed"
            ),
        }
    }
}

/// The features the renderer cannot run without (`main_thread.rs`
/// `open_device`), given whole to the device.
pub const REQUIRED_FEATURES: wgpu::Features = wgpu::Features::TEXTURE_BINDING_ARRAY
    .union(wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING)
    .union(wgpu::Features::INDIRECT_FIRST_INSTANCE);

/// What an adapter with these features and limits lacks for the renderer,
/// empty when it can open it. Checked before a device is asked for, and on
/// Android before the window's surface is given to Vulkan at all, so that
/// a phone that cannot run it goes to OpenGL ES with a clean window.
pub fn vulkan_gaps(features: wgpu::Features, limits: &wgpu::Limits) -> Vec<VulkanGap> {
    let mut gaps = Vec::new();
    let bindless = wgpu::Features::TEXTURE_BINDING_ARRAY | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
    if !features.contains(bindless) {
        gaps.push(VulkanGap::DescriptorIndexing);
    } else if limits.max_binding_array_elements_per_shader_stage < MIN_BINDING_ARRAY {
        gaps.push(VulkanGap::BindingArray {
            has: limits.max_binding_array_elements_per_shader_stage,
        });
    }
    if !features.contains(wgpu::Features::INDIRECT_FIRST_INSTANCE) {
        gaps.push(VulkanGap::IndirectFirstInstance);
    }
    if limits.max_storage_buffers_per_shader_stage < FRAGMENT_STORAGE_BUFFERS {
        gaps.push(VulkanGap::StorageBuffers {
            has: limits.max_storage_buffers_per_shader_stage,
        });
    }
    gaps
}

/// The gaps in one line, for the log and the error.
pub fn gaps_line(gaps: &[VulkanGap]) -> String {
    gaps.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_backend_names() {
        assert_eq!(GraphicsBackend::parse(""), Some(GraphicsBackend::Auto));
        assert_eq!(GraphicsBackend::parse(" AUTO "), Some(GraphicsBackend::Auto));
        assert_eq!(GraphicsBackend::parse("vulkan"), Some(GraphicsBackend::Vulkan));
        assert_eq!(GraphicsBackend::parse("vk"), Some(GraphicsBackend::Vulkan));
        assert_eq!(GraphicsBackend::parse("metal"), Some(GraphicsBackend::Metal));
        assert_eq!(GraphicsBackend::parse("gl"), Some(GraphicsBackend::OpenGl));
        assert_eq!(GraphicsBackend::parse("OpenGL"), Some(GraphicsBackend::OpenGl));
        assert_eq!(GraphicsBackend::parse("glow"), Some(GraphicsBackend::OpenGl));
        assert_eq!(GraphicsBackend::parse("dx11"), None);
    }

    #[test]
    fn auto_prefers_native_when_ready() {
        let d = decide(GraphicsBackend::Auto, ActiveBackend::Vulkan, NativeProbeOutcome::Ready, true).unwrap();
        assert_eq!(d.selected, ActiveBackend::Vulkan);
        assert_eq!(d.fallback, FallbackReason::None);
        assert!(!d.selected.is_compatibility_tier());
    }

    #[test]
    fn auto_falls_back_to_opengl_on_legacy_hardware() {
        let no_vk = decide(GraphicsBackend::Auto, ActiveBackend::Vulkan, NativeProbeOutcome::NoAdapters, true).unwrap();
        assert_eq!(no_vk.selected, ActiveBackend::OpenGl);
        assert_eq!(no_vk.fallback, FallbackReason::NoNativeAdapters);
        assert!(no_vk.selected.is_compatibility_tier());

        let old_vk = decide(
            GraphicsBackend::Auto,
            ActiveBackend::Vulkan,
            NativeProbeOutcome::IncompatibleAdapters,
            true,
        )
        .unwrap();
        assert_eq!(old_vk.selected, ActiveBackend::OpenGl);
        assert_eq!(old_vk.fallback, FallbackReason::IncompatibleNativeHardware);
    }

    #[test]
    fn explicit_vulkan_does_not_fall_back_to_opengl() {
        let err = decide(GraphicsBackend::Vulkan, ActiveBackend::Vulkan, NativeProbeOutcome::NoAdapters, true).unwrap_err();
        assert!(err.contains("no Vulkan adapters"));
    }

    #[test]
    fn explicit_opengl_selects_compatibility_tier() {
        let d = decide(GraphicsBackend::OpenGl, ActiveBackend::Vulkan, NativeProbeOutcome::Ready, true).unwrap();
        assert_eq!(d.selected, ActiveBackend::OpenGl);
        assert_eq!(d.fallback, FallbackReason::None);
    }

    fn full_limits() -> wgpu::Limits {
        wgpu::Limits {
            max_binding_array_elements_per_shader_stage: 500_000,
            max_storage_buffers_per_shader_stage: 16,
            ..wgpu::Limits::default()
        }
    }

    #[test]
    fn a_desktop_class_driver_has_no_gap() {
        assert!(vulkan_gaps(REQUIRED_FEATURES, &full_limits()).is_empty());
    }

    #[test]
    fn a_vulkan_1_1_phone_without_descriptor_indexing_is_refused() {
        // what wgpu reports on a driver without VK_EXT_descriptor_indexing
        // (Vulkan 1.1 Mali / Adreno, the emulator before gfx-rs/wgpu#11227)
        let limits = wgpu::Limits {
            max_binding_array_elements_per_shader_stage: 0,
            max_storage_buffers_per_shader_stage: 4,
            ..wgpu::Limits::downlevel_defaults()
        };
        let gaps = vulkan_gaps(wgpu::Features::INDIRECT_FIRST_INSTANCE, &limits);
        assert_eq!(gaps, vec![VulkanGap::DescriptorIndexing, VulkanGap::StorageBuffers { has: 4 }]);
        let line = gaps_line(&gaps);
        assert!(line.contains("descriptor indexing") && line.contains("4 storage buffers"), "{line}");
    }

    #[test]
    fn small_limits_and_missing_first_instance_are_named() {
        let limits = wgpu::Limits {
            max_binding_array_elements_per_shader_stage: 32,
            ..full_limits()
        };
        let features = REQUIRED_FEATURES - wgpu::Features::INDIRECT_FIRST_INSTANCE;
        assert_eq!(
            vulkan_gaps(features, &limits),
            vec![VulkanGap::BindingArray { has: 32 }, VulkanGap::IndirectFirstInstance]
        );
        // exactly the minimum is enough
        let limits = wgpu::Limits {
            max_binding_array_elements_per_shader_stage: MIN_BINDING_ARRAY,
            max_storage_buffers_per_shader_stage: FRAGMENT_STORAGE_BUFFERS,
            ..full_limits()
        };
        assert!(vulkan_gaps(REQUIRED_FEATURES, &limits).is_empty());
    }
}
