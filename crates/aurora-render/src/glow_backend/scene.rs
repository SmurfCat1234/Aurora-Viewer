//! Full-featured OpenGL 3.3 Core / OpenGL ES 3.0 3D scene renderer (`glow`).
//!
//! Brings Aurora Vulkan's visual pipeline to OpenGL / OpenGL ES:
//! - Linear-space HDR scene FBO (`RGBA16F` when supported, else `RGBA8`) + `DEPTH_COMPONENT24`
//! - Full EEP atmospheric sky, animated clouds, sun/moon discs, and procedural stars
//! - Dedicated classic 4-texture splatted terrain and 4-layer triplanar PBR terrain (+ alpha mask)
//! - Full glTF PBR (albedo, normal, metallic-roughness/AO, emissive) + legacy materials + skinning
//! - Up to 16 nearest local point lights per frame with SL distance attenuation
//! - Orthographic sun shadow map with 4-tap PCF
//! - Depth-aware refractive & reflective water with shoreline fade, waves, Fresnel, and sun glint
//! - Camera-facing, axis-aligned, and ribbon particles
//! - Quarter-resolution glow & HDR bloom + unified Khronos PBR Neutral / classic tonemap + sRGB pass

use super::shaders::{
    self, BLOOM_BLUR_FRAGMENT_BODY, BLOOM_EXTRACT_FRAGMENT_BODY, GLSL_COMMON_FRAG, GLSL_LIGHTS_AND_SHADOWS,
    GLSL_SKINNING_VERT, MAX_GL_LIGHTS, OBJECT_FRAGMENT_BODY, OBJECT_VERTEX_BODY, PARTICLE_FRAGMENT_BODY,
    PARTICLE_VERTEX_BODY, POST_FRAGMENT_BODY, POST_VERTEX_BODY, SHADOW_FRAGMENT_BODY, SHADOW_VERTEX_BODY,
    SKY_FRAGMENT_BODY, SKY_VERTEX_BODY, TERRAIN_FRAGMENT_BODY, TERRAIN_PBR_FRAGMENT_BODY, TERRAIN_PBR_VERTEX_BODY,
    TERRAIN_VERTEX_BODY, WATER_FRAGMENT_BODY, WATER_VERTEX_BODY,
};
use super::targets::{SceneTargets, ShadowTarget};
use crate::arena::{GeometryArena, RecordStore};
use crate::textures::{CompatTexture, FLAT_NORMAL, TERRAIN_RAMP, TextureTable, WHITE};
use crate::types::{DrawRecord, SKELETON_ANCHOR, SkinBind, flags, particle_flags};
use crate::{DrawCmd, DrawLists, FrameParams, SkinVertex, Vertex};
use bytemuck::{Pod, Zeroable};
#[cfg(not(target_os = "android"))]
use glam::Vec4;
use glam::{Mat4, Vec3};
use glow::HasContext;
use std::sync::Arc;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ParticleVert {
    pos: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
    glow: f32,
}

/// Shared frame/EEP/light/shadow uniform locations cached per shader program.
struct CommonUniforms {
    camera_pos: Option<glow::UniformLocation>,
    time: Option<glow::UniformLocation>,
    sun_dir: Option<glow::UniformLocation>,
    sun_color: Option<glow::UniformLocation>,
    sky_zenith: Option<glow::UniformLocation>,
    sky_horizon: Option<glow::UniformLocation>,
    ground_color: Option<glow::UniformLocation>,
    water_height: Option<glow::UniformLocation>,
    water_fog: Option<glow::UniformLocation>,
    water_params: Option<glow::UniformLocation>,
    water_normal: Option<glow::UniformLocation>,
    sky_light: Option<glow::UniformLocation>,
    sky_sunlight: Option<glow::UniformLocation>,
    sky_ambient: Option<glow::UniformLocation>,
    sky_blue_horizon: Option<glow::UniformLocation>,
    sky_blue_density: Option<glow::UniformLocation>,
    sky_glow: Option<glow::UniformLocation>,
    sky_misc: Option<glow::UniformLocation>,
    sky_ll: Option<glow::UniformLocation>,
    sky_obj_light: Option<glow::UniformLocation>,
    light_count: Option<glow::UniformLocation>,
    light_pos_rad: Option<glow::UniformLocation>,
    light_col_falloff: Option<glow::UniformLocation>,
    shadow_vp: Option<glow::UniformLocation>,
    shadow_params: Option<glow::UniformLocation>,
    shadow_map: Option<glow::UniformLocation>,
}

impl CommonUniforms {
    unsafe fn query(gl: &glow::Context, prog: glow::Program) -> Self {
        unsafe {
            Self {
                camera_pos: gl.get_uniform_location(prog, "u_camera_pos"),
                time: gl.get_uniform_location(prog, "u_time"),
                sun_dir: gl.get_uniform_location(prog, "u_sun_dir"),
                sun_color: gl.get_uniform_location(prog, "u_sun_color"),
                sky_zenith: gl.get_uniform_location(prog, "u_sky_zenith"),
                sky_horizon: gl.get_uniform_location(prog, "u_sky_horizon"),
                ground_color: gl.get_uniform_location(prog, "u_ground_color"),
                water_height: gl.get_uniform_location(prog, "u_water_height"),
                water_fog: gl.get_uniform_location(prog, "u_water_fog"),
                water_params: gl.get_uniform_location(prog, "u_water_params"),
                water_normal: gl.get_uniform_location(prog, "u_water_normal"),
                sky_light: gl.get_uniform_location(prog, "u_sky_light"),
                sky_sunlight: gl.get_uniform_location(prog, "u_sky_sunlight"),
                sky_ambient: gl.get_uniform_location(prog, "u_sky_ambient"),
                sky_blue_horizon: gl.get_uniform_location(prog, "u_sky_blue_horizon"),
                sky_blue_density: gl.get_uniform_location(prog, "u_sky_blue_density"),
                sky_glow: gl.get_uniform_location(prog, "u_sky_glow"),
                sky_misc: gl.get_uniform_location(prog, "u_sky_misc"),
                sky_ll: gl.get_uniform_location(prog, "u_sky_ll"),
                sky_obj_light: gl.get_uniform_location(prog, "u_sky_obj_light"),
                light_count: gl.get_uniform_location(prog, "u_light_count"),
                light_pos_rad: gl.get_uniform_location(prog, "u_light_pos_rad"),
                light_col_falloff: gl.get_uniform_location(prog, "u_light_col_falloff"),
                shadow_vp: gl.get_uniform_location(prog, "u_shadow_vp"),
                shadow_params: gl.get_uniform_location(prog, "u_shadow_params"),
                shadow_map: gl.get_uniform_location(prog, "u_shadow_map"),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn upload(
        &self,
        gl: &glow::Context,
        frame: &PackedFrame,
        shadow_tex_unit: i32,
    ) {
        unsafe {
            gl.uniform_3_f32_slice(self.camera_pos.as_ref(), &frame.camera_pos);
            gl.uniform_1_f32(self.time.as_ref(), frame.time);
            gl.uniform_3_f32_slice(self.sun_dir.as_ref(), &frame.sun_dir);
            gl.uniform_3_f32_slice(self.sun_color.as_ref(), &frame.sun_color);
            gl.uniform_3_f32_slice(self.sky_zenith.as_ref(), &frame.sky_zenith);
            gl.uniform_3_f32_slice(self.sky_horizon.as_ref(), &frame.sky_horizon);
            gl.uniform_3_f32_slice(self.ground_color.as_ref(), &frame.ground_color);
            gl.uniform_1_f32(self.water_height.as_ref(), frame.water_height);
            gl.uniform_4_f32_slice(self.water_fog.as_ref(), &frame.water_fog);
            gl.uniform_4_f32_slice(self.water_params.as_ref(), &frame.water_params);
            gl.uniform_4_f32_slice(self.water_normal.as_ref(), &frame.water_normal);
            gl.uniform_4_f32_slice(self.sky_light.as_ref(), &frame.sky_light);
            gl.uniform_4_f32_slice(self.sky_sunlight.as_ref(), &frame.sky_sunlight);
            gl.uniform_4_f32_slice(self.sky_ambient.as_ref(), &frame.sky_ambient);
            gl.uniform_4_f32_slice(self.sky_blue_horizon.as_ref(), &frame.sky_blue_horizon);
            gl.uniform_4_f32_slice(self.sky_blue_density.as_ref(), &frame.sky_blue_density);
            gl.uniform_4_f32_slice(self.sky_glow.as_ref(), &frame.sky_glow);
            gl.uniform_4_f32_slice(self.sky_misc.as_ref(), &frame.sky_misc);
            gl.uniform_4_f32_slice(self.sky_ll.as_ref(), &frame.sky_ll);
            gl.uniform_4_f32_slice(self.sky_obj_light.as_ref(), &frame.sky_obj_light);
            if self.light_count.is_some() {
                gl.uniform_1_i32(self.light_count.as_ref(), frame.light_count as i32);
                if frame.light_count > 0 {
                    gl.uniform_4_f32_slice(self.light_pos_rad.as_ref(), bytemuck::cast_slice(&frame.light_pos_rad));
                    gl.uniform_4_f32_slice(
                        self.light_col_falloff.as_ref(),
                        bytemuck::cast_slice(&frame.light_col_falloff),
                    );
                }
            }
            if self.shadow_vp.is_some() {
                gl.uniform_matrix_4_f32_slice(self.shadow_vp.as_ref(), false, &frame.shadow_vp);
                gl.uniform_4_f32_slice(self.shadow_params.as_ref(), &frame.shadow_params);
                gl.uniform_1_i32(self.shadow_map.as_ref(), shadow_tex_unit);
            }
        }
    }
}

struct PackedFrame {
    camera_pos: [f32; 3],
    time: f32,
    sun_dir: [f32; 3],
    sun_color: [f32; 3],
    sky_zenith: [f32; 3],
    sky_horizon: [f32; 3],
    ground_color: [f32; 3],
    water_height: f32,
    water_fog: [f32; 4],
    water_params: [f32; 4],
    water_normal: [f32; 4],
    sky_light: [f32; 4],
    sky_sunlight: [f32; 4],
    sky_ambient: [f32; 4],
    sky_blue_horizon: [f32; 4],
    sky_blue_density: [f32; 4],
    sky_glow: [f32; 4],
    sky_misc: [f32; 4],
    sky_ll: [f32; 4],
    sky_obj_light: [f32; 4],
    light_count: usize,
    light_pos_rad: [[f32; 4]; MAX_GL_LIGHTS],
    light_col_falloff: [[f32; 4]; MAX_GL_LIGHTS],
    shadow_vp: [f32; 16],
    shadow_params: [f32; 4],
}

impl PackedFrame {
    fn from_params(params: &FrameParams, shadow_vp: Mat4, shadow_enabled: bool, shadow_size: u32, shadow_dist: f32) -> Self {
        let s = &params.sky;
        let w = &params.water;
        let srgb_lin = |c: Vec3| -> Vec3 {
            let f = |x: f32| {
                let x = x.max(0.0);
                if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            };
            Vec3::new(f(c.x), f(c.y), f(c.z))
        };
        let kd = w.fog_density.max(0.0);
        let mut kd_under = kd;
        let fog_mod = w.underwater_fog_mod.clamp(0.0, 10.0);
        if fog_mod > 0.0 {
            kd_under = kd_under.powf(fog_mod);
        }
        if !kd_under.is_finite() {
            kd_under = 1.0;
        }
        let ks = 1.0 / s.light_norm.x.max(0.3);
        let ll_mode = if s.classic {
            1.0
        } else if s.no_post {
            2.0
        } else {
            0.0
        };

        let (light_count, light_pos_rad, light_col_falloff) = select_top_lights(&params.lights, params.camera_pos);
        let shadow_lift = (1.0 - params.shadow_intensity.clamp(0.0, 1.0)).clamp(0.0, 1.0);

        Self {
            camera_pos: params.camera_pos.to_array(),
            time: params.time,
            sun_dir: params.sun_dir.normalize_or(Vec3::Z).to_array(),
            sun_color: (params.sun_color * params.sun_visible).to_array(),
            sky_zenith: params.sky_zenith.to_array(),
            sky_horizon: params.sky_horizon.to_array(),
            ground_color: params.ground_color.to_array(),
            water_height: params.water_height,
            water_fog: srgb_lin(w.fog_color).extend(kd).to_array(),
            water_params: [ks, w.fresnel_scale, w.fresnel_offset, w.blur_multiplier],
            water_normal: w.normal_scale.extend(kd_under.max(0.0)).to_array(),
            sky_light: s.light_norm.extend(s.sun_moon_glow_factor).to_array(),
            sky_sunlight: s.sunlight.extend(s.cloud_shadow).to_array(),
            sky_ambient: s.ambient.extend(s.density_multiplier).to_array(),
            sky_blue_horizon: s.blue_horizon.extend(s.haze_horizon).to_array(),
            sky_blue_density: s.blue_density.extend(s.haze_density).to_array(),
            sky_glow: s.glow.extend(s.max_y.max(1.0)).to_array(),
            sky_misc: [s.dome_offset, s.dome_radius, s.moon_brightness, s.star_brightness],
            sky_ll: [ll_mode, s.distance_multiplier, 1.0, s.hdr_scale.max(0.01)],
            sky_obj_light: s.object_sunlight.extend(if s.colored_ambient { 1.0 } else { 0.0 }).to_array(),
            light_count,
            light_pos_rad,
            light_col_falloff,
            shadow_vp: shadow_vp.to_cols_array(),
            shadow_params: [
                if shadow_enabled { 1.0 } else { 0.0 },
                shadow_lift,
                1.0 / shadow_size.max(1) as f32,
                shadow_dist,
            ],
        }
    }
}

/// Owns the GL programs, VAOs, VBOs, offscreen targets, and texture cache.
pub struct GlowScene {
    gl: Arc<glow::Context>,
    prefer_hdr: bool,
    targets: Option<SceneTargets>,
    shadow_target: Option<ShadowTarget>,

    // Main geometry VAO/VBOs
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    skin_vbo: glow::Buffer,
    ibo: glow::Buffer,
    vertex_cap: usize,
    skin_cap: usize,
    index_cap: usize,
    palettes_tex: glow::Texture,
    skin_binds_tex: glow::Texture,

    // Fullscreen VAO/VBO (avoids attribute-less VAO + gl_VertexID quirks on Adreno GLES)
    fs_vao: glow::VertexArray,
    fs_vbo: glow::Buffer,

    // Dynamic particle VAO/VBO
    particle_vao: glow::VertexArray,
    particle_vbo: glow::Buffer,
    particle_cap: usize,
    particle_verts: Vec<ParticleVert>,

    // 1. Sky program
    sky_prog: glow::Program,
    sky_common: CommonUniforms,
    sky_u_inv_vp_rot: Option<glow::UniformLocation>,
    sky_u_cloud_color: Option<glow::UniformLocation>,
    sky_u_cloud_pd1: Option<glow::UniformLocation>,
    sky_u_cloud_pd2: Option<glow::UniformLocation>,
    sky_u_sun: Option<glow::UniformLocation>,
    sky_u_moon: Option<glow::UniformLocation>,
    sky_u_has_tex: Option<glow::UniformLocation>,
    sky_u_cloud_tex: Option<glow::UniformLocation>,
    sky_u_sun_tex: Option<glow::UniformLocation>,
    sky_u_moon_tex: Option<glow::UniformLocation>,

    // 2. Classic terrain program
    terrain_prog: glow::Program,
    terrain_common: CommonUniforms,
    terrain_u_vp: Option<glow::UniformLocation>,
    terrain_u_model: Option<glow::UniformLocation>,
    terrain_u_detail_scale: Option<glow::UniformLocation>,
    terrain_u_has_detail: Option<glow::UniformLocation>,
    terrain_u_details: [Option<glow::UniformLocation>; 4],
    terrain_u_ramp: Option<glow::UniformLocation>,

    // 3. PBR terrain program
    terrain_pbr_prog: glow::Program,
    terrain_pbr_common: CommonUniforms,
    terrain_pbr_u_vp: Option<glow::UniformLocation>,
    terrain_pbr_u_model: Option<glow::UniformLocation>,
    terrain_pbr_u_layer_base: Option<glow::UniformLocation>,
    terrain_pbr_u_layer_uv: Option<glow::UniformLocation>,
    terrain_pbr_u_layer_params: Option<glow::UniformLocation>,
    terrain_pbr_u_layer_emissive: Option<glow::UniformLocation>,
    terrain_pbr_u_paintmap_size: Option<glow::UniformLocation>,
    terrain_pbr_u_has_paintmap: Option<glow::UniformLocation>,
    terrain_pbr_u_alpha_mask: Option<glow::UniformLocation>,
    terrain_pbr_u_albedos: [Option<glow::UniformLocation>; 4],
    terrain_pbr_u_ramp: Option<glow::UniformLocation>,
    terrain_pbr_u_paintmap: Option<glow::UniformLocation>,

    // 4. Object program
    obj_prog: glow::Program,
    obj_common: CommonUniforms,
    obj_u_vp: Option<glow::UniformLocation>,
    obj_u_model: Option<glow::UniformLocation>,
    obj_u_uv_st: Option<glow::UniformLocation>,
    obj_u_mat_uv: Option<glow::UniformLocation>,
    obj_u_spec_uv: Option<glow::UniformLocation>,
    obj_u_emis_uv: Option<glow::UniformLocation>,
    obj_u_uv_rots: Option<glow::UniformLocation>,
    obj_u_flags: Option<glow::UniformLocation>,
    obj_u_skinned: Option<glow::UniformLocation>,
    obj_u_palette_base: Option<glow::UniformLocation>,
    obj_u_skin_base: Option<glow::UniformLocation>,
    obj_u_palettes: Option<glow::UniformLocation>,
    obj_u_skin_binds: Option<glow::UniformLocation>,
    obj_u_base_color: Option<glow::UniformLocation>,
    obj_u_emissive: Option<glow::UniformLocation>,
    obj_u_pbr_params: Option<glow::UniformLocation>,
    obj_u_legacy_spec: Option<glow::UniformLocation>,
    obj_u_legacy_extra: Option<glow::UniformLocation>,
    obj_u_tex_base: Option<glow::UniformLocation>,
    obj_u_tex_normal: Option<glow::UniformLocation>,
    obj_u_tex_mr: Option<glow::UniformLocation>,
    obj_u_tex_emissive: Option<glow::UniformLocation>,

    // 5. Water program
    water_prog: glow::Program,
    water_common: CommonUniforms,
    water_u_vp: Option<glow::UniformLocation>,
    water_u_model: Option<glow::UniformLocation>,
    water_u_inv_vp: Option<glow::UniformLocation>,
    water_u_inv_screen: Option<glow::UniformLocation>,
    water_u_waves: Option<glow::UniformLocation>,
    water_u_has_normal: Option<glow::UniformLocation>,
    water_u_scene_color: Option<glow::UniformLocation>,
    water_u_scene_depth: Option<glow::UniformLocation>,
    water_u_normal_tex: Option<glow::UniformLocation>,

    // 6. Particle program
    part_prog: glow::Program,
    part_u_vp: Option<glow::UniformLocation>,
    part_u_tex: Option<glow::UniformLocation>,

    // 7. Shadow program
    shadow_prog: glow::Program,
    shadow_u_vp: Option<glow::UniformLocation>,
    shadow_u_model: Option<glow::UniformLocation>,
    shadow_u_uv_st: Option<glow::UniformLocation>,
    shadow_u_rot: Option<glow::UniformLocation>,
    shadow_u_is_pbr: Option<glow::UniformLocation>,
    shadow_u_skinned: Option<glow::UniformLocation>,
    shadow_u_palette_base: Option<glow::UniformLocation>,
    shadow_u_skin_base: Option<glow::UniformLocation>,
    shadow_u_palettes: Option<glow::UniformLocation>,
    shadow_u_skin_binds: Option<glow::UniformLocation>,
    shadow_u_alpha_cutoff: Option<glow::UniformLocation>,
    shadow_u_base_alpha: Option<glow::UniformLocation>,
    shadow_u_tex: Option<glow::UniformLocation>,

    // 8. Bloom & Post programs
    bloom_extract_prog: glow::Program,
    be_u_scene_tex: Option<glow::UniformLocation>,
    be_u_exposure: Option<glow::UniformLocation>,
    be_u_bloom_strength: Option<glow::UniformLocation>,
    be_u_glow_enabled: Option<glow::UniformLocation>,

    bloom_blur_prog: glow::Program,
    bb_u_src_tex: Option<glow::UniformLocation>,
    bb_u_dir: Option<glow::UniformLocation>,

    post_prog: glow::Program,
    post_u_scene_tex: Option<glow::UniformLocation>,
    post_u_bloom_tex: Option<glow::UniformLocation>,
    post_u_exposure: Option<glow::UniformLocation>,
    post_u_tonemapper: Option<glow::UniformLocation>,
    post_u_tonemap_mix: Option<glow::UniformLocation>,
    post_u_legacy_gamma: Option<glow::UniformLocation>,
    post_u_has_bloom: Option<glow::UniformLocation>,

    // Texture slot cache
    textures: Vec<Option<glow::Texture>>,
    fallback_white: glow::Texture,
    fallback_flat_normal: glow::Texture,
}

impl GlowScene {
    pub fn new(gl: Arc<glow::Context>, is_gles: bool, has_color_buffer_float: bool) -> Result<Self, String> {
        let hdr = shaders::shader_header(is_gles);
        let sky_vs = format!("{hdr}{SKY_VERTEX_BODY}");
        let sky_fs = format!("{hdr}{GLSL_COMMON_FRAG}{SKY_FRAGMENT_BODY}");
        let terrain_vs = format!("{hdr}{TERRAIN_VERTEX_BODY}");
        let terrain_fs = format!("{hdr}{GLSL_COMMON_FRAG}{GLSL_LIGHTS_AND_SHADOWS}{TERRAIN_FRAGMENT_BODY}");
        let terrain_pbr_vs = format!("{hdr}{TERRAIN_PBR_VERTEX_BODY}");
        let terrain_pbr_fs = format!("{hdr}{GLSL_COMMON_FRAG}{GLSL_LIGHTS_AND_SHADOWS}{TERRAIN_PBR_FRAGMENT_BODY}");
        let obj_vs = format!("{hdr}{GLSL_SKINNING_VERT}{OBJECT_VERTEX_BODY}");
        let obj_fs = format!("{hdr}{GLSL_COMMON_FRAG}{GLSL_LIGHTS_AND_SHADOWS}{OBJECT_FRAGMENT_BODY}");
        let water_vs = format!("{hdr}{WATER_VERTEX_BODY}");
        let water_fs = format!("{hdr}{GLSL_COMMON_FRAG}{GLSL_LIGHTS_AND_SHADOWS}{WATER_FRAGMENT_BODY}");
        let part_vs = format!("{hdr}{PARTICLE_VERTEX_BODY}");
        let part_fs = format!("{hdr}{PARTICLE_FRAGMENT_BODY}");
        let shadow_vs = format!("{hdr}{GLSL_SKINNING_VERT}{SHADOW_VERTEX_BODY}");
        let shadow_fs = format!("{hdr}{SHADOW_FRAGMENT_BODY}");
        let post_vs = format!("{hdr}{POST_VERTEX_BODY}");
        let be_fs = format!("{hdr}{BLOOM_EXTRACT_FRAGMENT_BODY}");
        let bb_fs = format!("{hdr}{BLOOM_BLUR_FRAGMENT_BODY}");
        let post_fs = format!("{hdr}{POST_FRAGMENT_BODY}");

        let shadow_size = if is_gles { 1024 } else { 2048 };
        let shadow_target = match ShadowTarget::new(Arc::clone(&gl), shadow_size) {
            Ok(st) => Some(st),
            Err(e) => {
                log::warn!("OpenGL shadow map disabled: {e}");
                None
            }
        };

        // SAFETY: `gl` is current on this thread.
        unsafe {
            let sky_prog = link_program(&gl, "sky", &sky_vs, &sky_fs)?;
            let terrain_prog = link_program(&gl, "terrain", &terrain_vs, &terrain_fs)?;
            let terrain_pbr_prog = link_program(&gl, "terrain_pbr", &terrain_pbr_vs, &terrain_pbr_fs)?;
            let obj_prog = link_program(&gl, "object", &obj_vs, &obj_fs)?;
            let water_prog = link_program(&gl, "water", &water_vs, &water_fs)?;
            let part_prog = link_program(&gl, "particle", &part_vs, &part_fs)?;
            let shadow_prog = link_program(&gl, "shadow", &shadow_vs, &shadow_fs)?;
            let bloom_extract_prog = link_program(&gl, "bloom_extract", &post_vs, &be_fs)?;
            let bloom_blur_prog = link_program(&gl, "bloom_blur", &post_vs, &bb_fs)?;
            let post_prog = link_program(&gl, "post", &post_vs, &post_fs)?;

            // Main geometry VAO
            let vao = gl.create_vertex_array().map_err(|e| format!("create VAO: {e}"))?;
            let vbo = gl.create_buffer().map_err(|e| format!("create VBO: {e}"))?;
            let skin_vbo = gl.create_buffer().map_err(|e| format!("create skin VBO: {e}"))?;
            let ibo = gl.create_buffer().map_err(|e| format!("create IBO: {e}"))?;

            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let stride = std::mem::size_of::<Vertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 4, glow::BYTE, true, stride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 16);

            gl.bind_buffer(glow::ARRAY_BUFFER, Some(skin_vbo));
            let skin_stride = std::mem::size_of::<SkinVertex>() as i32;
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 4, glow::UNSIGNED_BYTE, false, skin_stride, 0);
            gl.enable_vertex_attrib_array(4);
            gl.vertex_attrib_pointer_f32(4, 4, glow::UNSIGNED_SHORT, true, skin_stride, 4);

            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
            gl.bind_vertex_array(None);

            // Fullscreen VAO + static 3-vertex triangle VBO
            let fs_vao = gl.create_vertex_array().map_err(|e| format!("create fs VAO: {e}"))?;
            let fs_vbo = gl.create_buffer().map_err(|e| format!("create fs VBO: {e}"))?;
            gl.bind_vertex_array(Some(fs_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(fs_vbo));
            let fs_verts: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytemuck::cast_slice(&fs_verts), glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
            gl.bind_vertex_array(None);

            // Dynamic particle VAO
            let particle_vao = gl.create_vertex_array().map_err(|e| format!("create particle VAO: {e}"))?;
            let particle_vbo = gl.create_buffer().map_err(|e| format!("create particle VBO: {e}"))?;
            gl.bind_vertex_array(Some(particle_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(particle_vbo));
            let pstride = std::mem::size_of::<ParticleVert>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, pstride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, pstride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 4, glow::FLOAT, false, pstride, 20);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 1, glow::FLOAT, false, pstride, 36);
            gl.bind_vertex_array(None);

            let palettes_tex = create_data_texture(&gl, 4, 1, &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0])?;
            let skin_binds_tex = create_data_texture(
                &gl,
                5,
                1,
                &[
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0,
                ],
            )?;
            let fallback_white = upload_rgba8_texture(&gl, 1, 1, &[255, 255, 255, 255], false)?;
            let fallback_flat_normal = upload_rgba8_texture(&gl, 1, 1, &[128, 128, 255, 255], false)?;

            let sky_common = CommonUniforms::query(&gl, sky_prog);
            let terrain_common = CommonUniforms::query(&gl, terrain_prog);
            let terrain_pbr_common = CommonUniforms::query(&gl, terrain_pbr_prog);
            let obj_common = CommonUniforms::query(&gl, obj_prog);
            let water_common = CommonUniforms::query(&gl, water_prog);

            Ok(Self {
                sky_u_inv_vp_rot: gl.get_uniform_location(sky_prog, "u_inv_vp_rot"),
                sky_u_cloud_color: gl.get_uniform_location(sky_prog, "u_sky_cloud_color"),
                sky_u_cloud_pd1: gl.get_uniform_location(sky_prog, "u_sky_cloud_pd1"),
                sky_u_cloud_pd2: gl.get_uniform_location(sky_prog, "u_sky_cloud_pd2"),
                sky_u_sun: gl.get_uniform_location(sky_prog, "u_sky_sun"),
                sky_u_moon: gl.get_uniform_location(sky_prog, "u_sky_moon"),
                sky_u_has_tex: gl.get_uniform_location(sky_prog, "u_sky_has_tex"),
                sky_u_cloud_tex: gl.get_uniform_location(sky_prog, "u_cloud_tex"),
                sky_u_sun_tex: gl.get_uniform_location(sky_prog, "u_sun_tex"),
                sky_u_moon_tex: gl.get_uniform_location(sky_prog, "u_moon_tex"),

                terrain_u_vp: gl.get_uniform_location(terrain_prog, "u_vp"),
                terrain_u_model: gl.get_uniform_location(terrain_prog, "u_model"),
                terrain_u_detail_scale: gl.get_uniform_location(terrain_prog, "u_detail_scale"),
                terrain_u_has_detail: gl.get_uniform_location(terrain_prog, "u_has_detail"),
                terrain_u_details: [
                    gl.get_uniform_location(terrain_prog, "u_detail0"),
                    gl.get_uniform_location(terrain_prog, "u_detail1"),
                    gl.get_uniform_location(terrain_prog, "u_detail2"),
                    gl.get_uniform_location(terrain_prog, "u_detail3"),
                ],
                terrain_u_ramp: gl.get_uniform_location(terrain_prog, "u_ramp_tex"),

                terrain_pbr_u_vp: gl.get_uniform_location(terrain_pbr_prog, "u_vp"),
                terrain_pbr_u_model: gl.get_uniform_location(terrain_pbr_prog, "u_model"),
                terrain_pbr_u_layer_base: gl.get_uniform_location(terrain_pbr_prog, "u_layer_base"),
                terrain_pbr_u_layer_uv: gl.get_uniform_location(terrain_pbr_prog, "u_layer_uv"),
                terrain_pbr_u_layer_params: gl.get_uniform_location(terrain_pbr_prog, "u_layer_params"),
                terrain_pbr_u_layer_emissive: gl.get_uniform_location(terrain_pbr_prog, "u_layer_emissive"),
                terrain_pbr_u_paintmap_size: gl.get_uniform_location(terrain_pbr_prog, "u_paintmap_size"),
                terrain_pbr_u_has_paintmap: gl.get_uniform_location(terrain_pbr_prog, "u_has_paintmap"),
                terrain_pbr_u_alpha_mask: gl.get_uniform_location(terrain_pbr_prog, "u_alpha_mask"),
                terrain_pbr_u_albedos: [
                    gl.get_uniform_location(terrain_pbr_prog, "u_layer_albedo0"),
                    gl.get_uniform_location(terrain_pbr_prog, "u_layer_albedo1"),
                    gl.get_uniform_location(terrain_pbr_prog, "u_layer_albedo2"),
                    gl.get_uniform_location(terrain_pbr_prog, "u_layer_albedo3"),
                ],
                terrain_pbr_u_ramp: gl.get_uniform_location(terrain_pbr_prog, "u_ramp_tex"),
                terrain_pbr_u_paintmap: gl.get_uniform_location(terrain_pbr_prog, "u_paintmap_tex"),

                obj_u_vp: gl.get_uniform_location(obj_prog, "u_vp"),
                obj_u_model: gl.get_uniform_location(obj_prog, "u_model"),
                obj_u_uv_st: gl.get_uniform_location(obj_prog, "u_uv_st"),
                obj_u_mat_uv: gl.get_uniform_location(obj_prog, "u_mat_uv"),
                obj_u_spec_uv: gl.get_uniform_location(obj_prog, "u_spec_uv"),
                obj_u_emis_uv: gl.get_uniform_location(obj_prog, "u_emis_uv"),
                obj_u_uv_rots: gl.get_uniform_location(obj_prog, "u_uv_rots"),
                obj_u_flags: gl.get_uniform_location(obj_prog, "u_flags"),
                obj_u_skinned: gl.get_uniform_location(obj_prog, "u_skinned"),
                obj_u_palette_base: gl.get_uniform_location(obj_prog, "u_palette_base"),
                obj_u_skin_base: gl.get_uniform_location(obj_prog, "u_skin_base"),
                obj_u_palettes: gl.get_uniform_location(obj_prog, "u_palettes"),
                obj_u_skin_binds: gl.get_uniform_location(obj_prog, "u_skin_binds"),
                obj_u_base_color: gl.get_uniform_location(obj_prog, "u_base_color"),
                obj_u_emissive: gl.get_uniform_location(obj_prog, "u_emissive"),
                obj_u_pbr_params: gl.get_uniform_location(obj_prog, "u_pbr_params"),
                obj_u_legacy_spec: gl.get_uniform_location(obj_prog, "u_legacy_spec"),
                obj_u_legacy_extra: gl.get_uniform_location(obj_prog, "u_legacy_extra"),
                obj_u_tex_base: gl.get_uniform_location(obj_prog, "u_tex_base"),
                obj_u_tex_normal: gl.get_uniform_location(obj_prog, "u_tex_normal"),
                obj_u_tex_mr: gl.get_uniform_location(obj_prog, "u_tex_mr"),
                obj_u_tex_emissive: gl.get_uniform_location(obj_prog, "u_tex_emissive"),

                water_u_vp: gl.get_uniform_location(water_prog, "u_vp"),
                water_u_model: gl.get_uniform_location(water_prog, "u_model"),
                water_u_inv_vp: gl.get_uniform_location(water_prog, "u_inv_vp"),
                water_u_inv_screen: gl.get_uniform_location(water_prog, "u_inv_screen"),
                water_u_waves: gl.get_uniform_location(water_prog, "u_water_waves"),
                water_u_has_normal: gl.get_uniform_location(water_prog, "u_has_water_normal"),
                water_u_scene_color: gl.get_uniform_location(water_prog, "u_scene_color"),
                water_u_scene_depth: gl.get_uniform_location(water_prog, "u_scene_depth"),
                water_u_normal_tex: gl.get_uniform_location(water_prog, "u_water_normal_tex"),

                part_u_vp: gl.get_uniform_location(part_prog, "u_vp"),
                part_u_tex: gl.get_uniform_location(part_prog, "u_tex"),

                shadow_u_vp: gl.get_uniform_location(shadow_prog, "u_shadow_vp"),
                shadow_u_model: gl.get_uniform_location(shadow_prog, "u_model"),
                shadow_u_uv_st: gl.get_uniform_location(shadow_prog, "u_uv_st"),
                shadow_u_rot: gl.get_uniform_location(shadow_prog, "u_rot"),
                shadow_u_is_pbr: gl.get_uniform_location(shadow_prog, "u_is_pbr"),
                shadow_u_skinned: gl.get_uniform_location(shadow_prog, "u_skinned"),
                shadow_u_palette_base: gl.get_uniform_location(shadow_prog, "u_palette_base"),
                shadow_u_skin_base: gl.get_uniform_location(shadow_prog, "u_skin_base"),
                shadow_u_palettes: gl.get_uniform_location(shadow_prog, "u_palettes"),
                shadow_u_skin_binds: gl.get_uniform_location(shadow_prog, "u_skin_binds"),
                shadow_u_alpha_cutoff: gl.get_uniform_location(shadow_prog, "u_alpha_cutoff"),
                shadow_u_base_alpha: gl.get_uniform_location(shadow_prog, "u_base_alpha"),
                shadow_u_tex: gl.get_uniform_location(shadow_prog, "u_tex"),

                be_u_scene_tex: gl.get_uniform_location(bloom_extract_prog, "u_scene_tex"),
                be_u_exposure: gl.get_uniform_location(bloom_extract_prog, "u_exposure"),
                be_u_bloom_strength: gl.get_uniform_location(bloom_extract_prog, "u_bloom_strength"),
                be_u_glow_enabled: gl.get_uniform_location(bloom_extract_prog, "u_glow_enabled"),

                bb_u_src_tex: gl.get_uniform_location(bloom_blur_prog, "u_src_tex"),
                bb_u_dir: gl.get_uniform_location(bloom_blur_prog, "u_dir"),

                post_u_scene_tex: gl.get_uniform_location(post_prog, "u_scene_tex"),
                post_u_bloom_tex: gl.get_uniform_location(post_prog, "u_bloom_tex"),
                post_u_exposure: gl.get_uniform_location(post_prog, "u_exposure"),
                post_u_tonemapper: gl.get_uniform_location(post_prog, "u_tonemapper"),
                post_u_tonemap_mix: gl.get_uniform_location(post_prog, "u_tonemap_mix"),
                post_u_legacy_gamma: gl.get_uniform_location(post_prog, "u_legacy_gamma"),
                post_u_has_bloom: gl.get_uniform_location(post_prog, "u_has_bloom"),

                gl,
                prefer_hdr: has_color_buffer_float,
                targets: None,
                shadow_target,
                vao,
                vbo,
                skin_vbo,
                ibo,
                vertex_cap: 0,
                skin_cap: 0,
                index_cap: 0,
                palettes_tex,
                skin_binds_tex,
                fs_vao,
                fs_vbo,
                particle_vao,
                particle_vbo,
                particle_cap: 0,
                particle_verts: Vec::new(),
                sky_prog,
                sky_common,
                terrain_prog,
                terrain_common,
                terrain_pbr_prog,
                terrain_pbr_common,
                obj_prog,
                obj_common,
                water_prog,
                water_common,
                part_prog,
                shadow_prog,
                bloom_extract_prog,
                bloom_blur_prog,
                post_prog,
                textures: Vec::new(),
                fallback_white,
                fallback_flat_normal,
            })
        }
    }

    fn ensure_targets(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.targets.as_ref().is_some_and(|t| t.width == w && t.height == h) {
            return;
        }
        self.targets = None;
        match SceneTargets::new(Arc::clone(&self.gl), w, h, self.prefer_hdr) {
            Ok(t) => self.targets = Some(t),
            Err(e) => log::error!("OpenGL failed to create scene targets ({w}x{h}): {e}"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        width: u32,
        height: u32,
        params: &FrameParams,
        lists: &DrawLists,
        records: &RecordStore,
        arena: &mut GeometryArena,
        textures: &mut TextureTable,
        palettes: &[[[f32; 4]; 4]],
        skin_binds: &[SkinBind],
        palettes_dirty: bool,
        skin_binds_dirty: bool,
        hover: Option<(u32, u32)>,
        picks: &[(u64, u32, u32)],
        mobile_stereo: bool,
        second_view: Option<crate::second_view::SecondViewJob>,
        ar_bg_active: bool,
    ) -> (u32, Option<Vec3>, Vec<(u64, Option<Vec3>)>) {
        let stereo_right = if mobile_stereo { second_view } else { None };
        let eye_w = if stereo_right.is_some() {
            (width / 2).max(1)
        } else {
            width.max(1)
        };
        let eye_h = height.max(1);
        self.ensure_targets(eye_w, eye_h);
        self.sync_geometry(arena);
        self.sync_textures(textures);
        if palettes_dirty {
            sync_palettes(&self.gl, self.palettes_tex, palettes);
        }
        if skin_binds_dirty {
            sync_skin_binds(&self.gl, self.skin_binds_tex, skin_binds);
        }

        let shadow_dist = params.shadow_distance.clamp(16.0, 64.0);
        let shadow_size = self.shadow_target.as_ref().map_or(1024, |s| s.size);
        let shadow_enabled = self.shadow_target.is_some()
            && params.shadows
            && params.sun_visible > 0.01
            && params.sun_dir.z > 0.04;
        let shadow_vp = if shadow_enabled {
            compute_sun_shadow_vp(params.camera_pos, params.sun_dir, shadow_dist, shadow_size)
        } else {
            Mat4::IDENTITY
        };

        let mut draws = 0u32;

        // 0. Optional Sun Shadow Map Pass (shared across both stereo eyes)
        if shadow_enabled {
            draws += self.render_shadow_pass(lists, records, palettes, shadow_vp);
        }

        // Left eye (or full-screen mono view)
        let (eye_draws, hover_hit, pick_hits) = self.draw_eye(
            eye_w,
            eye_h,
            0,
            0,
            eye_w,
            eye_h,
            params,
            lists,
            records,
            palettes,
            shadow_vp,
            shadow_enabled,
            shadow_size,
            shadow_dist,
            if stereo_right.is_some() { None } else { hover },
            if stereo_right.is_some() { &[] } else { picks },
            ar_bg_active,
        );
        draws += eye_draws;

        // Right eye for Mobile VR side-by-side stereo
        if let Some(right) = stereo_right {
            let mut right_params = params.clone();
            right_params.view = right.view;
            right_params.proj = right.proj;
            right_params.camera_pos = right.eye;
            right_params.fov_y = right.fov_y;
            let right_w = width.saturating_sub(eye_w).max(1);
            let (r_draws, _, _) = self.draw_eye(
                eye_w,
                eye_h,
                eye_w as i32,
                0,
                right_w,
                eye_h,
                &right_params,
                lists,
                records,
                palettes,
                shadow_vp,
                shadow_enabled,
                shadow_size,
                shadow_dist,
                None,
                &[],
                ar_bg_active,
            );
            draws += r_draws;
        }

        let gl = Arc::clone(&self.gl);
        // SAFETY: `gl` is current and all handles belong to this context.
        unsafe {
            // 10. HUD attachments over default framebuffer in their own depth range (mono only)
            if !mobile_stereo
                && let Some(hud_view) = lists.hud_view
                && (!lists.hud_opaque.is_empty() || !lists.hud_blend.is_empty())
            {
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.viewport(0, 0, width.max(1) as i32, height.max(1) as i32);
                gl.bind_vertex_array(Some(self.vao));
                gl.enable(glow::DEPTH_TEST);
                gl.depth_func(glow::GEQUAL);
                gl.depth_mask(true);
                gl.clear_depth_f32(0.0);
                gl.clear(glow::DEPTH_BUFFER_BIT);
                gl.use_program(Some(self.obj_prog));
                gl.uniform_matrix_4_f32_slice(self.obj_u_vp.as_ref(), false, &hud_view.matrix().to_cols_array());
                gl.uniform_1_i32(self.obj_u_tex_base.as_ref(), 0);
                gl.uniform_1_i32(self.obj_u_tex_normal.as_ref(), 1);
                gl.uniform_1_i32(self.obj_u_tex_mr.as_ref(), 2);
                gl.uniform_1_i32(self.obj_u_tex_emissive.as_ref(), 3);
                gl.active_texture(glow::TEXTURE4);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.palettes_tex));
                gl.uniform_1_i32(self.obj_u_palettes.as_ref(), 4);
                gl.active_texture(glow::TEXTURE5);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.skin_binds_tex));
                gl.uniform_1_i32(self.obj_u_skin_binds.as_ref(), 5);
                gl.active_texture(glow::TEXTURE6);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.fallback_white));
                gl.uniform_1_i32(self.obj_common.shadow_map.as_ref(), 6);
                gl.disable(glow::CULL_FACE);
                gl.disable(glow::BLEND);
                draws += self.draw_objects(&lists.hud_opaque, records, palettes, 0.0, true, false);
                gl.enable(glow::BLEND);
                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                gl.depth_mask(false);
                draws += self.draw_objects(&lists.hud_blend, records, palettes, 0.0, true, true);
            }

            // Restore clean GL state before `egui_glow` paints on top.
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, width.max(1) as i32, height.max(1) as i32);
            gl.depth_mask(true);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(None);
            gl.use_program(None);
            check_gl_error(&gl, "draw_end");
        }

        (draws, hover_hit, pick_hits)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_eye(
        &mut self,
        width: u32,
        height: u32,
        out_x: i32,
        out_y: i32,
        out_w: u32,
        out_h: u32,
        params: &FrameParams,
        lists: &DrawLists,
        records: &RecordStore,
        palettes: &[[[f32; 4]; 4]],
        shadow_vp: Mat4,
        shadow_enabled: bool,
        shadow_size: u32,
        shadow_dist: f32,
        hover: Option<(u32, u32)>,
        picks: &[(u64, u32, u32)],
        ar_bg_active: bool,
    ) -> (u32, Option<Vec3>, Vec<(u64, Option<Vec3>)>) {
        let vp = params.proj * params.view;
        let inv_vp = vp.inverse();
        let mut view_rot = params.view;
        view_rot.w_axis = glam::Vec4::W;
        let inv_vp_rot = (params.proj * view_rot).inverse();

        let frame = PackedFrame::from_params(params, shadow_vp, shadow_enabled, shadow_size, shadow_dist);
        let mut draws = 0u32;
        let mut hover_hit = None;
        let mut pick_hits = Vec::new();

        let gl = Arc::clone(&self.gl);
        let shadow_tex = self
            .shadow_target
            .as_ref()
            .map(|s| s.depth_tex)
            .unwrap_or(self.fallback_white);
        let scene_fbo = self.targets.as_ref().map(|t| t.scene_fbo);

        // SAFETY: `gl` is current and all handles belong to this context.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, scene_fbo);
            gl.viewport(0, 0, width.max(1) as i32, height.max(1) as i32);
            gl.disable(glow::SCISSOR_TEST);
            gl.color_mask(true, true, true, true);
            gl.depth_mask(true);
            if params.cutout {
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
            } else {
                let clear = params.clear_color.to_array();
                gl.clear_color(clear[0], clear[1], clear[2], 0.0);
            }
            gl.clear_depth_f32(0.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.front_face(glow::CCW);

            // 1. Sky Pass
            if !params.hide_sky && !params.cutout {
                gl.disable(glow::DEPTH_TEST);
                gl.depth_mask(false);
                gl.disable(glow::CULL_FACE);
                gl.disable(glow::BLEND);
                gl.bind_vertex_array(Some(self.fs_vao));
                gl.use_program(Some(self.sky_prog));
                self.sky_common.upload(&gl, &frame, 3);
                gl.uniform_matrix_4_f32_slice(self.sky_u_inv_vp_rot.as_ref(), false, &inv_vp_rot.to_cols_array());
                let s = &params.sky;
                gl.uniform_4_f32(
                    self.sky_u_cloud_color.as_ref(),
                    s.cloud_color.x,
                    s.cloud_color.y,
                    s.cloud_color.z,
                    s.cloud_scale,
                );
                gl.uniform_4_f32(
                    self.sky_u_cloud_pd1.as_ref(),
                    s.cloud_pos_density1.x,
                    s.cloud_pos_density1.y,
                    s.cloud_pos_density1.z,
                    s.cloud_variance,
                );
                gl.uniform_4_f32(
                    self.sky_u_cloud_pd2.as_ref(),
                    s.cloud_pos_density2.x,
                    s.cloud_pos_density2.y,
                    s.cloud_pos_density2.z,
                    s.hdr_scale,
                );
                gl.uniform_4_f32(self.sky_u_sun.as_ref(), s.sun_dir.x, s.sun_dir.y, s.sun_dir.z, s.sun_scale);
                gl.uniform_4_f32(self.sky_u_moon.as_ref(), s.moon_dir.x, s.moon_dir.y, s.moon_dir.z, s.moon_scale);
                let has_cloud = i32::from(s.cloud_texture != 0 && self.has_texture(s.cloud_texture));
                let has_sun = i32::from(s.sun_texture != 0 && self.has_texture(s.sun_texture));
                let has_moon = i32::from(s.moon_texture != 0 && self.has_texture(s.moon_texture));
                gl.uniform_4_i32(self.sky_u_has_tex.as_ref(), has_cloud, has_sun, has_moon, 0);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(s.cloud_texture)));
                gl.uniform_1_i32(self.sky_u_cloud_tex.as_ref(), 0);
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(s.sun_texture)));
                gl.uniform_1_i32(self.sky_u_sun_tex.as_ref(), 1);
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(s.moon_texture)));
                gl.uniform_1_i32(self.sky_u_moon_tex.as_ref(), 2);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }

            // Enable Reverse-Z depth testing for 3D geometry
            gl.bind_vertex_array(Some(self.vao));
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::GEQUAL);
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
            gl.enable(glow::CULL_FACE);
            gl.cull_face(glow::BACK);

            // 2. Classic Terrain Pass
            if !lists.terrain.is_empty() && !params.cutout {
                gl.use_program(Some(self.terrain_prog));
                self.terrain_common.upload(&gl, &frame, 5);
                gl.uniform_matrix_4_f32_slice(self.terrain_u_vp.as_ref(), false, &vp.to_cols_array());
                gl.active_texture(glow::TEXTURE4);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(TERRAIN_RAMP)));
                gl.uniform_1_i32(self.terrain_u_ramp.as_ref(), 4);
                gl.active_texture(glow::TEXTURE5);
                gl.bind_texture(glow::TEXTURE_2D, Some(shadow_tex));
                for (i, loc) in self.terrain_u_details.iter().enumerate() {
                    gl.uniform_1_i32(loc.as_ref(), i as i32);
                }
                draws += self.draw_terrain_classic(&lists.terrain, records);
            }

            // 3. PBR Terrain Pass (opaque + alpha-masked)
            if (!lists.terrain_pbr.is_empty() || !lists.terrain_mask.is_empty()) && !params.cutout {
                gl.use_program(Some(self.terrain_pbr_prog));
                self.terrain_pbr_common.upload(&gl, &frame, 5);
                gl.uniform_matrix_4_f32_slice(self.terrain_pbr_u_vp.as_ref(), false, &vp.to_cols_array());
                gl.active_texture(glow::TEXTURE4);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(TERRAIN_RAMP)));
                gl.uniform_1_i32(self.terrain_pbr_u_ramp.as_ref(), 4);
                gl.active_texture(glow::TEXTURE5);
                gl.bind_texture(glow::TEXTURE_2D, Some(shadow_tex));
                for (i, loc) in self.terrain_pbr_u_albedos.iter().enumerate() {
                    gl.uniform_1_i32(loc.as_ref(), i as i32);
                }
                gl.uniform_1_i32(self.terrain_pbr_u_paintmap.as_ref(), 6);
                draws += self.draw_terrain_pbr(&lists.terrain_pbr, records, false);
                draws += self.draw_terrain_pbr(&lists.terrain_mask, records, true);
            }

            // 4. Opaque & Alpha-Masked Objects
            gl.use_program(Some(self.obj_prog));
            self.obj_common.upload(&gl, &frame, 6);
            gl.uniform_matrix_4_f32_slice(self.obj_u_vp.as_ref(), false, &vp.to_cols_array());
            gl.uniform_1_i32(self.obj_u_tex_base.as_ref(), 0);
            gl.uniform_1_i32(self.obj_u_tex_normal.as_ref(), 1);
            gl.uniform_1_i32(self.obj_u_tex_mr.as_ref(), 2);
            gl.uniform_1_i32(self.obj_u_tex_emissive.as_ref(), 3);
            gl.active_texture(glow::TEXTURE4);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.palettes_tex));
            gl.uniform_1_i32(self.obj_u_palettes.as_ref(), 4);
            gl.active_texture(glow::TEXTURE5);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.skin_binds_tex));
            gl.uniform_1_i32(self.obj_u_skin_binds.as_ref(), 5);
            gl.active_texture(glow::TEXTURE6);
            gl.bind_texture(glow::TEXTURE_2D, Some(shadow_tex));

            gl.enable(glow::CULL_FACE);
            gl.cull_face(glow::BACK);
            draws += self.draw_objects(&lists.opaque, records, palettes, 0.0, false, false);
            draws += self.draw_objects(&lists.mask, records, palettes, 0.5, false, false);

            gl.disable(glow::CULL_FACE);
            draws += self.draw_objects(&lists.opaque_two_sided, records, palettes, 0.0, false, false);
            draws += self.draw_objects(&lists.mask_two_sided, records, palettes, 0.5, false, false);

            // Read opaque depth picks while scene_fbo is bound, before water/blend alter depth.
            if hover.is_some() || !picks.is_empty() {
                hover_hit = hover.and_then(|(x, y)| self.pick_at(width, height, x, y, inv_vp));
                pick_hits = picks
                    .iter()
                    .map(|&(t, x, y)| (t, self.pick_at(width, height, x, y, inv_vp)))
                    .collect();
            }

            // 5. Pre-water blended faces (underwater translucent objects)
            if !lists.blend_under_water.is_empty() {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                gl.depth_mask(false);
                draws += self.draw_objects(&lists.blend_under_water, records, palettes, 0.0, false, true);
            }

            // 6. Depth-aware Water Pass
            if !lists.water.is_empty() && !params.hide_water && !params.cutout {
                if let Some(targets) = &self.targets {
                    targets.snapshot_for_water();
                    gl.disable(glow::BLEND);
                    gl.disable(glow::CULL_FACE);
                    gl.depth_mask(true);
                    gl.use_program(Some(self.water_prog));
                    self.water_common.upload(&gl, &frame, 3);
                    gl.uniform_matrix_4_f32_slice(self.water_u_vp.as_ref(), false, &vp.to_cols_array());
                    gl.uniform_matrix_4_f32_slice(self.water_u_inv_vp.as_ref(), false, &inv_vp.to_cols_array());
                    gl.uniform_2_f32(
                        self.water_u_inv_screen.as_ref(),
                        1.0 / width.max(1) as f32,
                        1.0 / height.max(1) as f32,
                    );
                    gl.uniform_4_f32(
                        self.water_u_waves.as_ref(),
                        params.water.wave1.x,
                        params.water.wave1.y,
                        params.water.wave2.x,
                        params.water.wave2.y,
                    );
                    let has_wn = i32::from(params.water.normal_texture != 0 && self.has_texture(params.water.normal_texture));
                    gl.uniform_1_i32(self.water_u_has_normal.as_ref(), has_wn);

                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(targets.copy_color));
                    gl.uniform_1_i32(self.water_u_scene_color.as_ref(), 0);
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, Some(targets.copy_depth));
                    gl.uniform_1_i32(self.water_u_scene_depth.as_ref(), 1);
                    gl.active_texture(glow::TEXTURE2);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(params.water.normal_texture)));
                    gl.uniform_1_i32(self.water_u_normal_tex.as_ref(), 2);
                    gl.active_texture(glow::TEXTURE3);
                    gl.bind_texture(glow::TEXTURE_2D, Some(shadow_tex));

                    for cmd in &lists.water {
                        let Some(rec) = records.get(cmd.record) else { continue };
                        gl.uniform_matrix_4_f32_slice(
                            self.water_u_model.as_ref(),
                            false,
                            bytemuck::cast_slice(&rec.model),
                        );
                        gl.draw_elements_base_vertex(
                            glow::TRIANGLES,
                            cmd.index_count as i32,
                            glow::UNSIGNED_SHORT,
                            (cmd.first_index as usize * std::mem::size_of::<u16>()) as i32,
                            cmd.base_vertex,
                        );
                        draws += 1;
                    }
                }
            }

            // 7. Post-water Alpha-Blended Objects
            if !lists.blend.is_empty() {
                gl.use_program(Some(self.obj_prog));
                gl.enable(glow::BLEND);
                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                gl.disable(glow::CULL_FACE);
                let split = lists.blend_depth.min(lists.blend.len());
                if split > 0 {
                    gl.depth_mask(true);
                    draws += self.draw_objects(&lists.blend[..split], records, palettes, 0.0, false, true);
                }
                if split < lists.blend.len() {
                    gl.depth_mask(false);
                    draws += self.draw_objects(&lists.blend[split..], records, palettes, 0.0, false, true);
                }
            }

            // 8. Particles
            if !lists.particles.is_empty() {
                draws += self.draw_particles(lists, params, vp);
            }

            // 9. Bloom/Glow + Unified Post-Processing Pass to default framebuffer (0)
            if let Some(targets) = &self.targets {
                self.render_post_process(targets, out_x, out_y, out_w, out_h, params, ar_bg_active);
            }
        }

        (draws, hover_hit, pick_hits)
    }

    fn render_shadow_pass(
        &self,
        lists: &DrawLists,
        records: &RecordStore,
        palettes: &[[[f32; 4]; 4]],
        shadow_vp: Mat4,
    ) -> u32 {
        let Some(st) = &self.shadow_target else { return 0 };
        let gl = &self.gl;
        let mut draws = 0u32;
        // SAFETY: `gl` is current and shadow target is valid.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(st.fbo));
            gl.viewport(0, 0, st.size as i32, st.size as i32);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            // Standard ortho GL depth (0..1, LEQUAL)
            gl.depth_func(glow::LEQUAL);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.disable(glow::CULL_FACE);

            gl.bind_vertex_array(Some(self.vao));
            gl.use_program(Some(self.shadow_prog));
            gl.uniform_matrix_4_f32_slice(self.shadow_u_vp.as_ref(), false, &shadow_vp.to_cols_array());
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.palettes_tex));
            gl.uniform_1_i32(self.shadow_u_palettes.as_ref(), 1);
            gl.active_texture(glow::TEXTURE2);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.skin_binds_tex));
            gl.uniform_1_i32(self.shadow_u_skin_binds.as_ref(), 2);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.fallback_white));
            gl.uniform_1_i32(self.shadow_u_tex.as_ref(), 0);

            for caster in lists.shadow_casters.iter().chain(lists.terrain_shadow_casters.iter()) {
                let cmd = &caster.cmd;
                let Some(rec) = records.get(cmd.record) else { continue };
                let rec_flags = rec.flags[0] & 0xffff;
                let skinned = (rec_flags & flags::SKINNED) != 0;
                let anchored = (rec_flags & flags::ANCHORED) != 0;
                let model = resolve_model(rec, palettes, skinned, anchored);
                let is_mask = (rec_flags & flags::ALPHA_MASK) != 0;
                let cutoff = if is_mask { rec.params[3].max(0.5) } else { 0.0 };

                gl.uniform_matrix_4_f32_slice(self.shadow_u_model.as_ref(), false, &model.to_cols_array());
                gl.uniform_4_f32_slice(self.shadow_u_uv_st.as_ref(), &rec.uv_st);
                gl.uniform_1_f32(self.shadow_u_rot.as_ref(), rec.params[0]);
                gl.uniform_1_i32(self.shadow_u_is_pbr.as_ref(), i32::from((rec_flags & flags::PBR) != 0));
                gl.uniform_1_i32(self.shadow_u_skinned.as_ref(), i32::from(skinned));
                gl.uniform_1_i32(self.shadow_u_palette_base.as_ref(), rec.flags[1] as i32);
                gl.uniform_1_i32(self.shadow_u_skin_base.as_ref(), rec.flags[2] as i32);
                gl.uniform_1_f32(self.shadow_u_alpha_cutoff.as_ref(), cutoff);
                gl.uniform_1_f32(self.shadow_u_base_alpha.as_ref(), rec.base_color[3]);
                if cutoff > 0.0 {
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(rec.tex[0])));
                }
                gl.draw_elements_base_vertex(
                    glow::TRIANGLES,
                    cmd.index_count as i32,
                    glow::UNSIGNED_SHORT,
                    (cmd.first_index as usize * std::mem::size_of::<u16>()) as i32,
                    cmd.base_vertex,
                );
                draws += 1;
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        draws
    }

    unsafe fn draw_terrain_classic(&self, cmds: &[DrawCmd], records: &RecordStore) -> u32 {
        let gl = &self.gl;
        let mut count = 0u32;
        for cmd in cmds {
            let Some(rec) = records.get(cmd.record) else { continue };
            let has_detail = i32::from(rec.tex[0] != 0 || rec.tex[1] != 0);
            unsafe {
                gl.uniform_matrix_4_f32_slice(
                    self.terrain_u_model.as_ref(),
                    false,
                    bytemuck::cast_slice(&rec.model),
                );
                gl.uniform_1_f32(self.terrain_u_detail_scale.as_ref(), rec.uv_st[0].max(0.1));
                gl.uniform_1_i32(self.terrain_u_has_detail.as_ref(), has_detail);
                for i in 0..4 {
                    gl.active_texture(glow::TEXTURE0 + i as u32);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(rec.tex[i])));
                }
                gl.draw_elements_base_vertex(
                    glow::TRIANGLES,
                    cmd.index_count as i32,
                    glow::UNSIGNED_SHORT,
                    (cmd.first_index as usize * std::mem::size_of::<u16>()) as i32,
                    cmd.base_vertex,
                );
            }
            count += 1;
        }
        count
    }

    unsafe fn draw_terrain_pbr(&self, cmds: &[DrawCmd], records: &RecordStore, alpha_mask: bool) -> u32 {
        let gl = &self.gl;
        let mut count = 0u32;
        for cmd in cmds {
            let Some(rec) = records.get(cmd.record) else { continue };
            let mut layer_base = [[1.0f32; 4]; 4];
            let mut layer_uv = [[1.0f32, 1.0, 0.0, 0.0]; 4];
            let mut layer_params = [[0.0f32, 0.0, 0.8, 0.0]; 4];
            let mut layer_emissive = [[0.0f32; 4]; 4];
            let mut layer_tex = [WHITE; 4];

            for i in 0..4 {
                if let Some(lr) = records.get(rec.tex[i]) {
                    layer_base[i] = lr.base_color;
                    layer_uv[i] = lr.uv_st;
                    layer_params[i] = lr.params;
                    layer_emissive[i] = lr.emissive;
                    layer_tex[i] = lr.tex[0];
                }
            }

            let has_paintmap = rec.flags[2] != 0 && self.has_texture(rec.flags[2]);
            unsafe {
                gl.uniform_matrix_4_f32_slice(
                    self.terrain_pbr_u_model.as_ref(),
                    false,
                    bytemuck::cast_slice(&rec.model),
                );
                gl.uniform_4_f32_slice(
                    self.terrain_pbr_u_layer_base.as_ref(),
                    bytemuck::cast_slice(&layer_base),
                );
                gl.uniform_4_f32_slice(
                    self.terrain_pbr_u_layer_uv.as_ref(),
                    bytemuck::cast_slice(&layer_uv),
                );
                gl.uniform_4_f32_slice(
                    self.terrain_pbr_u_layer_params.as_ref(),
                    bytemuck::cast_slice(&layer_params),
                );
                gl.uniform_4_f32_slice(
                    self.terrain_pbr_u_layer_emissive.as_ref(),
                    bytemuck::cast_slice(&layer_emissive),
                );
                gl.uniform_2_f32(
                    self.terrain_pbr_u_paintmap_size.as_ref(),
                    rec.mat_uv[0].max(1.0),
                    rec.mat_uv[1].max(1.0),
                );
                gl.uniform_1_i32(self.terrain_pbr_u_has_paintmap.as_ref(), i32::from(has_paintmap));
                gl.uniform_1_i32(self.terrain_pbr_u_alpha_mask.as_ref(), i32::from(alpha_mask));

                for (i, &slot) in layer_tex.iter().enumerate() {
                    gl.active_texture(glow::TEXTURE0 + i as u32);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(slot)));
                }
                if has_paintmap {
                    gl.active_texture(glow::TEXTURE6);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(rec.flags[2])));
                }
                gl.draw_elements_base_vertex(
                    glow::TRIANGLES,
                    cmd.index_count as i32,
                    glow::UNSIGNED_SHORT,
                    (cmd.first_index as usize * std::mem::size_of::<u16>()) as i32,
                    cmd.base_vertex,
                );
            }
            count += 1;
        }
        count
    }

    unsafe fn draw_objects(
        &self,
        cmds: &[DrawCmd],
        records: &RecordStore,
        palettes: &[[[f32; 4]; 4]],
        default_alpha_cutoff: f32,
        is_hud: bool,
        is_blend_pass: bool,
    ) -> u32 {
        let gl = &self.gl;
        let mut count = 0u32;
        for cmd in cmds {
            let Some(rec) = records.get(cmd.record) else { continue };
            let mut rec_flags = rec.flags[0] & 0xffff;
            if is_blend_pass {
                rec_flags |= flags::ALPHA_BLEND;
            }
            let skinned = (rec_flags & flags::SKINNED) != 0;
            let anchored = (rec_flags & flags::ANCHORED) != 0;
            let is_pbr = (rec_flags & flags::PBR) != 0;
            let is_legacy_mat = (rec_flags & flags::LEGACY_MAT) != 0;
            let model = resolve_model(rec, palettes, skinned, anchored);
            let cutoff = if (rec_flags & flags::ALPHA_MASK) != 0 {
                if rec.params[3] > 0.0 { rec.params[3] } else { 0.5 }
            } else {
                default_alpha_cutoff
            };
            let has_normal_map = (is_pbr || is_legacy_mat) && rec.tex[1] != FLAT_NORMAL && self.has_texture(rec.tex[1]);
            let emis_uv = if is_pbr { rec.spec_color } else { rec.uv_st };
            let uv_rots = if is_pbr {
                [rec.params[0], rec.legacy[0], rec.legacy[1], rec.legacy[2]]
            } else {
                [rec.params[0], rec.legacy[0], rec.legacy[1], rec.params[0]]
            };

            unsafe {
                gl.uniform_matrix_4_f32_slice(self.obj_u_model.as_ref(), false, &model.to_cols_array());
                gl.uniform_4_f32_slice(self.obj_u_uv_st.as_ref(), &rec.uv_st);
                gl.uniform_4_f32_slice(self.obj_u_mat_uv.as_ref(), &rec.mat_uv);
                gl.uniform_4_f32_slice(self.obj_u_spec_uv.as_ref(), &rec.spec_uv);
                gl.uniform_4_f32_slice(self.obj_u_emis_uv.as_ref(), &emis_uv);
                gl.uniform_4_f32_slice(self.obj_u_uv_rots.as_ref(), &uv_rots);
                gl.uniform_1_i32(self.obj_u_flags.as_ref(), rec_flags as i32);
                gl.uniform_1_i32(self.obj_u_skinned.as_ref(), i32::from(skinned));
                gl.uniform_1_i32(self.obj_u_palette_base.as_ref(), rec.flags[1] as i32);
                gl.uniform_1_i32(self.obj_u_skin_base.as_ref(), rec.flags[2] as i32);

                gl.uniform_4_f32_slice(self.obj_u_base_color.as_ref(), &rec.base_color);
                gl.uniform_4_f32_slice(self.obj_u_emissive.as_ref(), &rec.emissive);
                gl.uniform_4_f32(
                    self.obj_u_pbr_params.as_ref(),
                    cutoff,
                    rec.params[1],
                    rec.params[2],
                    if is_hud { 1.0 } else { 0.0 },
                );
                gl.uniform_4_f32(
                    self.obj_u_legacy_spec.as_ref(),
                    rec.spec_color[0],
                    rec.spec_color[1],
                    rec.spec_color[2],
                    rec.legacy[2],
                );
                gl.uniform_2_f32(
                    self.obj_u_legacy_extra.as_ref(),
                    rec.legacy[3],
                    if has_normal_map { 1.0 } else { 0.0 },
                );

                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(rec.tex[0])));
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(
                    glow::TEXTURE_2D,
                    Some(if has_normal_map {
                        self.texture_for(rec.tex[1])
                    } else {
                        self.fallback_flat_normal
                    }),
                );
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(
                    glow::TEXTURE_2D,
                    Some(if is_pbr || is_legacy_mat {
                        self.texture_for(rec.tex[2])
                    } else {
                        self.fallback_white
                    }),
                );
                gl.active_texture(glow::TEXTURE3);
                gl.bind_texture(
                    glow::TEXTURE_2D,
                    Some(if is_pbr {
                        self.texture_for(rec.tex[3])
                    } else {
                        self.fallback_white
                    }),
                );

                gl.draw_elements_base_vertex(
                    glow::TRIANGLES,
                    cmd.index_count as i32,
                    glow::UNSIGNED_SHORT,
                    (cmd.first_index as usize * std::mem::size_of::<u16>()) as i32,
                    cmd.base_vertex,
                );
            }
            count += 1;
        }
        count
    }

    unsafe fn draw_particles(&mut self, lists: &DrawLists, params: &FrameParams, vp: Mat4) -> u32 {
        let inv_view = params.view.inverse();
        let cam_right = inv_view.transform_vector3(Vec3::X).normalize_or(Vec3::X);
        let cam_up = inv_view.transform_vector3(Vec3::Y).normalize_or(Vec3::Z);

        self.particle_verts.clear();
        let mut batches: Vec<(u32, bool, i32, i32)> = Vec::new();

        for p in &lists.particles {
            let c0 = [
                f32::from(p.color[0]) / 255.0,
                f32::from(p.color[1]) / 255.0,
                f32::from(p.color[2]) / 255.0,
                f32::from(p.color[3]) / 255.0,
            ];
            let (p0, p1, p2, p3, c_prev, g_prev) = if (p.flags & particle_flags::RIBBON) != 0 {
                let cur = Vec3::from_array(p.pos);
                let prev = Vec3::from_array(p.prev_pos);
                let hw0 = Vec3::from_array(p.axis) * 0.5;
                let hw1 = Vec3::from_array(p.prev_axis) * 0.5;
                let cp = [
                    f32::from(p.prev_color[0]) / 255.0,
                    f32::from(p.prev_color[1]) / 255.0,
                    f32::from(p.prev_color[2]) / 255.0,
                    f32::from(p.prev_color[3]) / 255.0,
                ];
                (cur - hw0, cur + hw0, prev + hw1, prev - hw1, cp, p.prev_glow)
            } else {
                let center = Vec3::from_array(p.pos);
                let (rx, ry) = if (p.flags & particle_flags::AXIS) != 0 {
                    let axis = Vec3::from_array(p.axis);
                    let to_cam = (params.camera_pos - center).normalize_or(Vec3::Y);
                    let side = axis.cross(to_cam).normalize_or(cam_right) * (p.size[0] * 0.5);
                    let up = axis.normalize_or(cam_up) * (p.size[1] * 0.5);
                    (side, up)
                } else {
                    (cam_right * (p.size[0] * 0.5), cam_up * (p.size[1] * 0.5))
                };
                (
                    center - rx - ry,
                    center + rx - ry,
                    center + rx + ry,
                    center - rx + ry,
                    c0,
                    p.glow,
                )
            };

            let start = self.particle_verts.len() as i32;
            self.particle_verts.push(ParticleVert { pos: p0.to_array(), uv: [0.0, 1.0], color: c0, glow: p.glow });
            self.particle_verts.push(ParticleVert { pos: p1.to_array(), uv: [1.0, 1.0], color: c0, glow: p.glow });
            self.particle_verts.push(ParticleVert { pos: p2.to_array(), uv: [1.0, 0.0], color: c_prev, glow: g_prev });
            self.particle_verts.push(ParticleVert { pos: p0.to_array(), uv: [0.0, 1.0], color: c0, glow: p.glow });
            self.particle_verts.push(ParticleVert { pos: p2.to_array(), uv: [1.0, 0.0], color: c_prev, glow: g_prev });
            self.particle_verts.push(ParticleVert { pos: p3.to_array(), uv: [0.0, 0.0], color: c_prev, glow: g_prev });

            let additive = (p.flags & particle_flags::ADDITIVE) != 0;
            if let Some(last) = batches.last_mut()
                && last.0 == p.texture
                && last.1 == additive
            {
                last.3 += 6;
            } else {
                batches.push((p.texture, additive, start, 6));
            }
        }

        if self.particle_verts.is_empty() {
            return 0;
        }

        let gl = &self.gl;
        let bytes: &[u8] = bytemuck::cast_slice(&self.particle_verts);
        unsafe {
            gl.bind_vertex_array(Some(self.particle_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.particle_vbo));
            if self.particle_verts.len() > self.particle_cap {
                self.particle_cap = self.particle_verts.len().next_power_of_two().max(256);
                gl.buffer_data_size(
                    glow::ARRAY_BUFFER,
                    (self.particle_cap * std::mem::size_of::<ParticleVert>()) as i32,
                    glow::DYNAMIC_DRAW,
                );
            }
            gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytes);

            gl.use_program(Some(self.part_prog));
            gl.uniform_matrix_4_f32_slice(self.part_u_vp.as_ref(), false, &vp.to_cols_array());
            gl.uniform_1_i32(self.part_u_tex.as_ref(), 0);
            gl.active_texture(glow::TEXTURE0);
            gl.enable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.depth_mask(false);

            for &(slot, additive, first, count) in &batches {
                if additive {
                    gl.blend_func(glow::SRC_ALPHA, glow::ONE);
                } else {
                    gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                }
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_for(slot)));
                gl.draw_arrays(glow::TRIANGLES, first, count);
            }
        }
        batches.len() as u32
    }

    unsafe fn render_post_process(
        &self,
        targets: &SceneTargets,
        out_x: i32,
        out_y: i32,
        out_w: u32,
        out_h: u32,
        params: &FrameParams,
        ar_bg_active: bool,
    ) {
        let gl = &self.gl;
        let exposure = params.exposure.max(0.05);
        let use_bloom = params.glow || params.bloom > 0.001;
        let classic_no_post = params.sky.classic || params.sky.no_post;
        let tonemapper = if classic_no_post { 2.0 } else { 0.0 };
        let legacy_gamma = if classic_no_post { params.sky.gamma.max(0.1) } else { 1.0 };

        unsafe {
            gl.disable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.bind_vertex_array(Some(self.fs_vao));

            if use_bloom {
                // 1. Bright-pass + glow alpha extract -> bloom_fbos[0]
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(targets.bloom_fbos[0]));
                gl.viewport(0, 0, targets.bloom_width as i32, targets.bloom_height as i32);
                gl.use_program(Some(self.bloom_extract_prog));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(targets.scene_color));
                gl.uniform_1_i32(self.be_u_scene_tex.as_ref(), 0);
                gl.uniform_1_f32(self.be_u_exposure.as_ref(), exposure);
                gl.uniform_1_f32(self.be_u_bloom_strength.as_ref(), params.bloom.clamp(0.0, 2.0));
                gl.uniform_1_f32(self.be_u_glow_enabled.as_ref(), if params.glow { 1.0 } else { 0.0 });
                gl.draw_arrays(glow::TRIANGLES, 0, 3);

                // 2. Horizontal blur -> bloom_fbos[1]
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(targets.bloom_fbos[1]));
                gl.use_program(Some(self.bloom_blur_prog));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(targets.bloom_tex[0]));
                gl.uniform_1_i32(self.bb_u_src_tex.as_ref(), 0);
                gl.uniform_2_f32(self.bb_u_dir.as_ref(), 1.0 / targets.bloom_width as f32, 0.0);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);

                // 3. Vertical blur -> bloom_fbos[0]
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(targets.bloom_fbos[0]));
                gl.bind_texture(glow::TEXTURE_2D, Some(targets.bloom_tex[1]));
                gl.uniform_2_f32(self.bb_u_dir.as_ref(), 0.0, 1.0 / targets.bloom_height as f32);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }

            // 4. Final Tonemap + sRGB encode -> Default Framebuffer (0)
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(out_x, out_y, out_w.max(1) as i32, out_h.max(1) as i32);
            if ar_bg_active {
                gl.enable(glow::BLEND);
                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            } else {
                gl.disable(glow::BLEND);
            }
            gl.use_program(Some(self.post_prog));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(targets.scene_color));
            gl.uniform_1_i32(self.post_u_scene_tex.as_ref(), 0);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(targets.bloom_tex[0]));
            gl.uniform_1_i32(self.post_u_bloom_tex.as_ref(), 1);
            gl.uniform_1_f32(self.post_u_exposure.as_ref(), exposure);
            gl.uniform_1_f32(self.post_u_tonemapper.as_ref(), tonemapper);
            gl.uniform_1_f32(self.post_u_tonemap_mix.as_ref(), params.tonemap_mix.clamp(0.0, 1.0));
            gl.uniform_1_f32(self.post_u_legacy_gamma.as_ref(), legacy_gamma);
            gl.uniform_1_f32(self.post_u_has_bloom.as_ref(), if use_bloom && !ar_bg_active { 1.0 } else { 0.0 });
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            if ar_bg_active {
                gl.disable(glow::BLEND);
            }
        }
    }

    /// Reads the world-space position under pixel `(x, y)` from the currently bound depth buffer.
    pub fn pick_at(&self, width: u32, height: u32, x: u32, y: u32, inv_vp: Mat4) -> Option<Vec3> {
        #[cfg(target_os = "android")]
        {
            let _ = (width, height, x, y, inv_vp);
            return None;
        }
        #[cfg(not(target_os = "android"))]
        {
            if width == 0 || height == 0 || x >= width || y >= height {
                return None;
            }
            let gl_y = (height - 1 - y) as i32;
            let mut depth = 0.0f32;
            let bytes = bytemuck::bytes_of_mut(&mut depth);
            // SAFETY: `gl` is current and `bytes` holds one `f32` depth value.
            unsafe {
                self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
                self.gl.read_pixels(
                    x as i32,
                    gl_y,
                    1,
                    1,
                    glow::DEPTH_COMPONENT,
                    glow::FLOAT,
                    glow::PixelPackData::Slice(Some(bytes)),
                );
            }
            if depth <= 0.50002 {
                return None;
            }
            let ndc_x = (x as f32 + 0.5) / width as f32 * 2.0 - 1.0;
            let ndc_y = 1.0 - (y as f32 + 0.5) / height as f32 * 2.0;
            let ndc_z = depth * 2.0 - 1.0;
            let clip = inv_vp * Vec4::new(ndc_x, ndc_y, ndc_z, 1.0);
            if clip.w.abs() < 1e-6 {
                return None;
            }
            let world = clip.truncate() / clip.w;
            world.is_finite().then_some(world)
        }
    }

    fn sync_geometry(&mut self, arena: &mut GeometryArena) {
        let dirty = arena.take_cpu_dirty();
        let (verts, skin, indices) = arena.cpu_slices();
        let gl = &self.gl;
        // SAFETY: `gl` is current and `self.vbo`/`self.skin_vbo`/`self.ibo` belong to it.
        unsafe {
            gl.bind_vertex_array(Some(self.vao));
            if dirty || verts.len() != self.vertex_cap {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytemuck::cast_slice(verts), glow::DYNAMIC_DRAW);
                self.vertex_cap = verts.len();
            }
            if dirty || skin.len() != self.skin_cap {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.skin_vbo));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytemuck::cast_slice(skin), glow::DYNAMIC_DRAW);
                self.skin_cap = skin.len();
            }
            if dirty || indices.len() != self.index_cap {
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ibo));
                gl.buffer_data_u8_slice(
                    glow::ELEMENT_ARRAY_BUFFER,
                    bytemuck::cast_slice(indices),
                    glow::DYNAMIC_DRAW,
                );
                self.index_cap = indices.len();
            }
        }
    }

    fn sync_textures(&mut self, textures: &mut TextureTable) {
        let updates = textures.take_compat_updates();
        if updates.is_empty() {
            return;
        }
        // SAFETY: `gl` is current.
        unsafe {
            self.gl.active_texture(glow::TEXTURE0);
        }
        for (slot, data) in updates {
            let idx = slot as usize;
            if idx >= self.textures.len() {
                self.textures.resize(idx + 1, None);
            }
            match data {
                Some(tex) => {
                    let clamp = slot == TERRAIN_RAMP;
                    // SAFETY: `gl` is current.
                    unsafe {
                        upload_gl_texture_in_place(&self.gl, &mut self.textures[idx], &tex, clamp);
                    }
                }
                None => {
                    // SAFETY: `gl` is current.
                    unsafe {
                        if let Some(old) = self.textures[idx].take() {
                            self.gl.delete_texture(old);
                        }
                    }
                }
            }
        }
    }

    fn has_texture(&self, slot: u32) -> bool {
        self.textures.get(slot as usize).and_then(|s| *s).is_some()
    }

    fn texture_for(&self, slot: u32) -> glow::Texture {
        self.textures
            .get(slot as usize)
            .and_then(|s| *s)
            .or_else(|| self.textures.get(WHITE as usize).and_then(|s| *s))
            .unwrap_or(self.fallback_white)
    }
}

impl Drop for GlowScene {
    fn drop(&mut self) {
        // Drop FBOs first while context is alive
        self.targets = None;
        self.shadow_target = None;
        // SAFETY: handles belong to `self.gl`.
        unsafe {
            for tex in self.textures.drain(..).flatten() {
                self.gl.delete_texture(tex);
            }
            self.gl.delete_texture(self.fallback_white);
            self.gl.delete_texture(self.fallback_flat_normal);
            self.gl.delete_texture(self.palettes_tex);
            self.gl.delete_texture(self.skin_binds_tex);
            self.gl.delete_vertex_array(self.vao);
            self.gl.delete_vertex_array(self.fs_vao);
            self.gl.delete_buffer(self.fs_vbo);
            self.gl.delete_vertex_array(self.particle_vao);
            self.gl.delete_buffer(self.vbo);
            self.gl.delete_buffer(self.skin_vbo);
            self.gl.delete_buffer(self.ibo);
            self.gl.delete_buffer(self.particle_vbo);
            for p in [
                self.sky_prog,
                self.terrain_prog,
                self.terrain_pbr_prog,
                self.obj_prog,
                self.water_prog,
                self.part_prog,
                self.shadow_prog,
                self.bloom_extract_prog,
                self.bloom_blur_prog,
                self.post_prog,
            ] {
                self.gl.delete_program(p);
            }
        }
    }
}

fn resolve_model(rec: &DrawRecord, palettes: &[[[f32; 4]; 4]], skinned: bool, anchored: bool) -> Mat4 {
    if skinned {
        if anchored {
            let anchor_idx = (rec.flags[1] + SKELETON_ANCHOR) as usize;
            palettes
                .get(anchor_idx)
                .map(|m| Mat4::from_cols_array_2d(m))
                .unwrap_or(Mat4::IDENTITY)
        } else {
            Mat4::from_cols_array_2d(&rec.model)
        }
    } else if anchored {
        let anchor = palettes
            .get(rec.flags[1] as usize)
            .map(|m| Mat4::from_cols_array_2d(m))
            .unwrap_or(Mat4::IDENTITY);
        anchor * Mat4::from_cols_array_2d(&rec.model)
    } else {
        Mat4::from_cols_array_2d(&rec.model)
    }
}

/// Selects up to `MAX_GL_LIGHTS` nearest active point lights for the frame.
fn select_top_lights(
    lights: &[crate::PointLight],
    cam: Vec3,
) -> (usize, [[f32; 4]; MAX_GL_LIGHTS], [[f32; 4]; MAX_GL_LIGHTS]) {
    let mut pos_rad = [[0.0f32; 4]; MAX_GL_LIGHTS];
    let mut col_falloff = [[0.0f32; 4]; MAX_GL_LIGHTS];
    if lights.is_empty() {
        return (0, pos_rad, col_falloff);
    }
    let mut ranked: Vec<(f32, usize)> = lights
        .iter()
        .enumerate()
        .filter(|(_, l)| l.radius > 0.01 && l.color.length_squared() > 1e-6)
        .map(|(i, l)| {
            let d = (l.position - cam).length();
            // Prioritize lights whose influence sphere is closest to the camera
            ((d - l.radius).max(0.0), i)
        })
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let count = ranked.len().min(MAX_GL_LIGHTS);
    for (dst, &(_, src)) in ranked.iter().take(count).enumerate() {
        let l = &lights[src];
        pos_rad[dst] = [l.position.x, l.position.y, l.position.z, l.radius];
        col_falloff[dst] = [l.color.x, l.color.y, l.color.z, l.falloff];
    }
    (count, pos_rad, col_falloff)
}

/// Computes a texel-snapped orthographic sun view-projection matrix in OpenGL `[-1, 1]` Z range.
pub(crate) fn compute_sun_shadow_vp(camera_pos: Vec3, sun_dir: Vec3, radius: f32, map_size: u32) -> Mat4 {
    let l = sun_dir.normalize_or(Vec3::Z);
    let up = if l.z.abs() > 0.98 { Vec3::Y } else { Vec3::Z };
    let r = radius.max(8.0);
    let eye = camera_pos + l * (r * 2.0);
    let f = (camera_pos - eye).normalize_or(-Vec3::Z);
    let s = f.cross(up).normalize_or(Vec3::X);
    let u = s.cross(f);
    let mut view = Mat4::from_cols(
        glam::Vec4::new(s.x, u.x, -f.x, 0.0),
        glam::Vec4::new(s.y, u.y, -f.y, 0.0),
        glam::Vec4::new(s.z, u.z, -f.z, 0.0),
        glam::Vec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    );
    // Texel snapping in light space to prevent shadow-edge shimmer during camera movement
    let texel = (2.0 * r) / map_size.max(1) as f32;
    let origin_ls = view.transform_point3(Vec3::ZERO);
    let snap_x = (origin_ls.x / texel).round() * texel - origin_ls.x;
    let snap_y = (origin_ls.y / texel).round() * texel - origin_ls.y;
    view.w_axis.x += snap_x;
    view.w_axis.y += snap_y;
    let near = 0.5f32;
    let far = r * 4.5;
    let inv_nf = 1.0 / (far - near);
    let proj = Mat4::from_cols(
        glam::Vec4::new(1.0 / r, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 1.0 / r, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, -2.0 * inv_nf, 0.0),
        glam::Vec4::new(0.0, 0.0, -(far + near) * inv_nf, 1.0),
    );
    proj * view
}

unsafe fn check_gl_error(gl: &glow::Context, stage: &str) {
    #[cfg(debug_assertions)]
    unsafe {
        loop {
            let err = gl.get_error();
            if err == glow::NO_ERROR {
                break;
            }
            log::warn!("OpenGL error at {stage}: 0x{err:04x}");
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (gl, stage);
}

unsafe fn compile_shader(gl: &glow::Context, name: &str, kind: u32, src: &str) -> Result<glow::Shader, String> {
    unsafe {
        let shader = gl
            .create_shader(kind)
            .map_err(|e| format!("create GL shader ({name}): {e}"))?;
        gl.shader_source(shader, src);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(format!("GL shader compile error ({name}): {log}"));
        }
        Ok(shader)
    }
}

unsafe fn link_program(gl: &glow::Context, name: &str, vs_src: &str, fs_src: &str) -> Result<glow::Program, String> {
    unsafe {
        let vs = compile_shader(gl, &format!("{name}.vs"), glow::VERTEX_SHADER, vs_src)?;
        let fs = match compile_shader(gl, &format!("{name}.fs"), glow::FRAGMENT_SHADER, fs_src) {
            Ok(s) => s,
            Err(e) => {
                gl.delete_shader(vs);
                return Err(e);
            }
        };
        let program = gl
            .create_program()
            .map_err(|e| format!("create GL program ({name}): {e}"))?;
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        gl.detach_shader(program, vs);
        gl.detach_shader(program, fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(format!("GL program link error ({name}): {log}"));
        }
        Ok(program)
    }
}

/// Uploads a CPU-backed texture in-place as linear `GL_RGBA8` (matching Vulkan's `Rgba8Unorm`).
/// Shaders apply `srgb_to_linear` explicitly only for color/albedo/emissive maps.
unsafe fn upload_gl_texture_in_place(
    gl: &glow::Context,
    target: &mut Option<glow::Texture>,
    tex: &CompatTexture,
    clamp: bool,
) {
    unsafe {
        let handle = match *target {
            Some(h) => h,
            None => match gl.create_texture() {
                Ok(h) => {
                    *target = Some(h);
                    h
                }
                Err(e) => {
                    log::warn!("create GL texture failed: {e}");
                    return;
                }
            },
        };
        gl.bind_texture(glow::TEXTURE_2D, Some(handle));
        let wrap = if clamp {
            glow::CLAMP_TO_EDGE as i32
        } else {
            glow::REPEAT as i32
        };
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap);
        let use_mips = tex.width > 1 || tex.height > 1;
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            if use_mips {
                glow::LINEAR_MIPMAP_LINEAR as i32
            } else {
                glow::LINEAR as i32
            },
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            tex.width as i32,
            tex.height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&tex.rgba)),
        );
        if use_mips {
            gl.generate_mipmap(glow::TEXTURE_2D);
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
    }
}

unsafe fn upload_rgba8_texture(
    gl: &glow::Context,
    width: u32,
    height: u32,
    rgba: &[u8],
    clamp: bool,
) -> Result<glow::Texture, String> {
    unsafe {
        let handle = gl.create_texture().map_err(|e| format!("create GL texture: {e}"))?;
        gl.bind_texture(glow::TEXTURE_2D, Some(handle));
        let wrap = if clamp {
            glow::CLAMP_TO_EDGE as i32
        } else {
            glow::REPEAT as i32
        };
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap);
        let use_mips = width > 1 || height > 1;
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            if use_mips {
                glow::LINEAR_MIPMAP_LINEAR as i32
            } else {
                glow::LINEAR as i32
            },
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width as i32,
            height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(rgba)),
        );
        if use_mips {
            gl.generate_mipmap(glow::TEXTURE_2D);
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(handle)
    }
}

unsafe fn create_data_texture(gl: &glow::Context, width: i32, height: i32, data: &[f32]) -> Result<glow::Texture, String> {
    unsafe {
        let tex = gl.create_texture().map_err(|e| format!("create GL data texture: {e}"))?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA32F as i32,
            width,
            height,
            0,
            glow::RGBA,
            glow::FLOAT,
            glow::PixelUnpackData::Slice(Some(bytemuck::cast_slice(data))),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(tex)
    }
}

fn sync_palettes(gl: &glow::Context, tex: glow::Texture, palettes: &[[[f32; 4]; 4]]) {
    if palettes.is_empty() {
        return;
    }
    const PER_ROW: usize = 256;
    let rows = palettes.len().div_ceil(PER_ROW).max(1);
    let width = (PER_ROW * 4) as i32;
    let mut data = vec![0.0f32; rows * PER_ROW * 16];
    for (i, mat) in palettes.iter().enumerate() {
        let base = i * 16;
        let flat: &[f32] = bytemuck::cast_slice(mat);
        data[base..base + 16].copy_from_slice(flat);
    }
    // SAFETY: `gl` is current and `data` has exact size `width * rows * 4` floats.
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA32F as i32,
            width,
            rows as i32,
            0,
            glow::RGBA,
            glow::FLOAT,
            glow::PixelUnpackData::Slice(Some(bytemuck::cast_slice(&data))),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
    }
}

fn sync_skin_binds(gl: &glow::Context, tex: glow::Texture, binds: &[SkinBind]) {
    if binds.is_empty() {
        return;
    }
    const PER_ROW: usize = 256;
    let rows = binds.len().div_ceil(PER_ROW).max(1);
    let width = (PER_ROW * 5) as i32;
    let mut data = vec![0.0f32; rows * PER_ROW * 20];
    for (i, bind) in binds.iter().enumerate() {
        let base = i * 20;
        let flat: &[f32] = bytemuck::cast_slice(&bind.inverse_bind);
        data[base..base + 16].copy_from_slice(flat);
        data[base + 16] = bind.joint[0] as f32;
    }
    // SAFETY: `gl` is current and `data` has exact size `width * rows * 4` floats.
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA32F as i32,
            width,
            rows as i32,
            0,
            glow::RGBA,
            glow::FLOAT,
            glow::PixelUnpackData::Slice(Some(bytemuck::cast_slice(&data))),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PointLight;

    #[test]
    fn sun_shadow_vp_is_finite_and_centers_camera() {
        let cam = Vec3::new(128.0, 128.0, 24.0);
        let sun = Vec3::new(0.4, 0.5, 0.75).normalize();
        let vp = compute_sun_shadow_vp(cam, sun, 48.0, 1024);
        assert!(vp.is_finite());
        let ndc = vp.project_point3(cam);
        assert!(ndc.x.abs() < 0.05 && ndc.y.abs() < 0.05, "ndc={ndc:?}");
        assert!(ndc.z >= -1.0 && ndc.z <= 1.0, "ndc.z={}", ndc.z);
    }

    #[test]
    fn select_top_lights_picks_nearest_within_limit() {
        let mut lights = Vec::new();
        for i in 0..24 {
            lights.push(PointLight {
                position: Vec3::new((i as f32) * 5.0, 0.0, 0.0),
                radius: 4.0,
                color: Vec3::ONE,
                falloff: 1.0,
                projector: None,
                source_radius: 0.0,
                source_id: 0,
            });
        }
        let (count, pos_rad, _) = select_top_lights(&lights, Vec3::ZERO);
        assert_eq!(count, MAX_GL_LIGHTS);
        assert_eq!(pos_rad[0][0], 0.0);
        assert_eq!(pos_rad[1][0], 5.0);
    }

    #[test]
    fn glsl_headers_switch_cleanly_between_desktop_and_gles() {
        assert!(shaders::shader_header(false).starts_with("#version 330 core"));
        let gles = shaders::shader_header(true);
        assert!(gles.starts_with("#version 300 es"));
        assert!(gles.contains("precision highp float;"));
        assert!(gles.contains("precision highp sampler2D;"));
    }

    #[test]
    fn glsl_sources_avoid_reserved_gl_identifiers() {
        let all = [
            GLSL_COMMON_FRAG,
            GLSL_LIGHTS_AND_SHADOWS,
            GLSL_SKINNING_VERT,
            SKY_VERTEX_BODY,
            SKY_FRAGMENT_BODY,
            TERRAIN_VERTEX_BODY,
            TERRAIN_FRAGMENT_BODY,
            TERRAIN_PBR_VERTEX_BODY,
            TERRAIN_PBR_FRAGMENT_BODY,
            OBJECT_VERTEX_BODY,
            OBJECT_FRAGMENT_BODY,
            WATER_VERTEX_BODY,
            WATER_FRAGMENT_BODY,
            PARTICLE_VERTEX_BODY,
            PARTICLE_FRAGMENT_BODY,
            SHADOW_VERTEX_BODY,
            SHADOW_FRAGMENT_BODY,
            POST_VERTEX_BODY,
            BLOOM_EXTRACT_FRAGMENT_BODY,
            BLOOM_BLUR_FRAGMENT_BODY,
            POST_FRAGMENT_BODY,
        ];
        let allowed = ["gl_VertexID", "gl_Position", "gl_FrontFacing", "gl_FragCoord"];
        for src in all {
            let bytes = src.as_bytes();
            let mut i = 0;
            while i + 3 < bytes.len() {
                if &bytes[i..i + 3] == b"gl_" && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) {
                    let mut end = i + 3;
                    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                        end += 1;
                    }
                    let ident = &src[i..end];
                    assert!(allowed.contains(&ident), "reserved GLSL identifier found: {ident}");
                    i = end;
                } else {
                    i += 1;
                }
            }
        }
    }
}
