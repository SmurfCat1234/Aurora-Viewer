//! Compatibility-tier OpenGL (`glow`) renderer host and `egui` UI presenter.

use super::context::GlowContext;
use super::scene::GlowScene;
use crate::arena::{GeometryArena, RecordStore};
use crate::textures::TextureTable;
use crate::types::SkinBind;
use crate::{DrawLists, EguiFrame, FrameParams, RenderStats};
use glam::Vec3;
use glow::HasContext;
use std::any::Any;
use std::sync::Arc;

/// OpenGL compatibility renderer owned by `aurora_render::Renderer`.
pub struct GlowRenderer {
    context: GlowContext,
    scene: GlowScene,
    painter: egui_glow::Painter,
    size: (u32, u32),
    vsync: bool,
    palettes: Vec<[[f32; 4]; 4]>,
    skin_binds: Vec<SkinBind>,
    palettes_dirty: bool,
    skin_binds_dirty: bool,
    ar_bg_tex: Option<glow::Texture>,
    ar_bg_program: Option<glow::Program>,
    ar_bg_vao: Option<glow::VertexArray>,
    ar_bg_uv_rect_loc: Option<glow::UniformLocation>,
    ar_bg_size: (u32, u32),
    ar_bg_active: bool,
    /// Keeps the native window alive until after `context` and `painter` drop.
    _window: Arc<dyn Any + Send + Sync>,
}

impl GlowRenderer {
    /// Initializes the OpenGL context, compatibility 3D scene pipeline, and `egui_glow` painter for `window`.
    pub fn new<W>(window: Arc<W>, width: u32, height: u32, vsync: bool) -> Result<Self, String>
    where
        W: wgpu::rwh::HasWindowHandle + wgpu::rwh::HasDisplayHandle + Send + Sync + 'static,
    {
        let context = GlowContext::new(&*window, width, height, vsync)?;
        let scene = GlowScene::new(
            Arc::clone(&context.gl),
            context.info.is_gles,
            context.info.has_color_buffer_float,
        )?;
        let painter = egui_glow::Painter::new(Arc::clone(&context.gl), "", None, true)
            .map_err(|e| format!("failed to initialize egui_glow painter: {e}"))?;
        let keep_alive: Arc<dyn Any + Send + Sync> = window;
        Ok(Self {
            context,
            scene,
            painter,
            size: (width.max(1), height.max(1)),
            vsync,
            palettes: Vec::new(),
            skin_binds: Vec::new(),
            palettes_dirty: false,
            skin_binds_dirty: false,
            ar_bg_tex: None,
            ar_bg_program: None,
            ar_bg_vao: None,
            ar_bg_uv_rect_loc: None,
            ar_bg_size: (0, 0),
            ar_bg_active: false,
            _window: keep_alive,
        })
    }

    pub fn set_skin_binds(&mut self, binds: &[SkinBind]) {
        self.skin_binds.clear();
        self.skin_binds.extend_from_slice(binds);
        self.skin_binds_dirty = true;
    }

    pub fn set_palettes(&mut self, mats: &[[[f32; 4]; 4]]) {
        self.palettes.clear();
        self.palettes.extend_from_slice(mats);
        self.palettes_dirty = true;
    }

    pub fn set_palette_range(&mut self, mats: &[[[f32; 4]; 4]], range: std::ops::Range<usize>) {
        if mats.len() > self.palettes.len() {
            self.set_palettes(mats);
            return;
        }
        let a = range.start.min(mats.len());
        let b = range.end.min(mats.len());
        if a < b {
            self.palettes[a..b].copy_from_slice(&mats[a..b]);
            self.palettes_dirty = true;
        }
    }

    pub fn info(&self) -> &super::context::GlowInfo {
        &self.context.info
    }

    pub fn set_ar_background(&mut self, width: u32, height: u32, rgba: &[u8]) {
        if width == 0 || height == 0 || rgba.len() < width as usize * height as usize * 4 {
            return;
        }
        if self.context.make_current().is_err() {
            return;
        }
        let gl = &self.context.gl;
        unsafe {
            if self.ar_bg_program.is_none() {
                let header = if self.context.info.is_gles {
                    "#version 300 es\nprecision mediump float;\n"
                } else {
                    "#version 330 core\n"
                };
                let vs_src = format!(
                    "{header}
                    out vec2 v_uv;
                    void main() {{
                        vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
                        v_uv = vec2(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
                        gl_Position = vec4(pos, 0.0, 1.0);
                    }}"
                );
                let fs_src = format!(
                    "{header}
                    in vec2 v_uv;
                    uniform sampler2D u_tex;
                    uniform vec4 u_uv_rect;
                    out vec4 frag_color;
                    void main() {{
                        vec2 uv = u_uv_rect.xy + v_uv * u_uv_rect.zw;
                        frag_color = vec4(texture(u_tex, uv).rgb, 1.0);
                    }}"
                );
                if let Ok(prog) = compile_ar_bg_program(gl, &vs_src, &fs_src) {
                    self.ar_bg_uv_rect_loc = gl.get_uniform_location(prog, "u_uv_rect");
                    if let Some(loc) = gl.get_uniform_location(prog, "u_tex") {
                        gl.use_program(Some(prog));
                        gl.uniform_1_i32(Some(&loc), 0);
                        gl.use_program(None);
                    }
                    self.ar_bg_program = Some(prog);
                }
            }
            if self.ar_bg_vao.is_none() {
                self.ar_bg_vao = gl.create_vertex_array().ok();
            }
            let tex = match self.ar_bg_tex {
                Some(t) => t,
                None => {
                    let Ok(t) = gl.create_texture() else {
                        return;
                    };
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                    self.ar_bg_tex = Some(t);
                    t
                }
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            if self.ar_bg_size != (width, height) {
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    width as i32,
                    height as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&rgba[..width as usize * height as usize * 4])),
                );
                self.ar_bg_size = (width, height);
            } else {
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    width as i32,
                    height as i32,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&rgba[..width as usize * height as usize * 4])),
                );
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            self.ar_bg_active = true;
        }
    }

    pub fn clear_ar_background(&mut self) {
        self.ar_bg_active = false;
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.size == (w, h) {
            return;
        }
        self.size = (w, h);
        if let Err(e) = self.context.make_current() {
            log::warn!("OpenGL make_current on resize failed: {e}");
            return;
        }
        self.context.resize(w, h);
    }

    pub fn set_vsync(&mut self, vsync: bool) {
        if self.vsync == vsync {
            return;
        }
        self.vsync = vsync;
        if let Err(e) = self.context.make_current() {
            log::warn!("OpenGL make_current on set_vsync failed: {e}");
            return;
        }
        self.context.set_vsync(vsync);
    }

    /// Clears the frame, draws the 3D scene, reads depth picks, paints `egui` UI,
    /// optionally reads back RGBA8 pixels, and swaps buffers.
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame(
        &mut self,
        params: &FrameParams,
        lists: &DrawLists,
        records: &RecordStore,
        geometry: &mut GeometryArena,
        textures: &mut TextureTable,
        hover: Option<(u32, u32)>,
        picks: &[(u64, u32, u32)],
        ui: Option<EguiFrame>,
        capture: bool,
        mobile_stereo: bool,
        second_view: Option<crate::second_view::SecondViewJob>,
    ) -> (RenderStats, Option<Vec3>, Vec<(u64, Option<Vec3>)>, Option<(u32, u32, Vec<u8>)>) {
        if let Err(e) = self.context.make_current() {
            log::error!("OpenGL make_current failed: {e}");
            let failed_picks = picks.iter().map(|&(t, _, _)| (t, None)).collect();
            return (RenderStats::default(), None, failed_picks, None);
        }

        let (w, h) = self.size;
        let gl = &self.context.gl;
        let clear = params.clear_color.to_array();
        // SAFETY: `context` is current on this thread.
        unsafe {
            #[cfg(not(target_os = "android"))]
            if !self.context.info.is_gles {
                gl.disable(glow::FRAMEBUFFER_SRGB);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.disable(glow::SCISSOR_TEST);
            gl.color_mask(true, true, true, true);
            gl.depth_mask(true);
            gl.viewport(0, 0, w as i32, h as i32);
            gl.clear_color(clear[0], clear[1], clear[2], clear[3]);
            // Aurora uses Reverse-Z (near = 1.0, far = 0.0).
            gl.clear_depth_f32(0.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            if self.ar_bg_active
                && let (Some(prog), Some(tex), Some(vao)) = (self.ar_bg_program, self.ar_bg_tex, self.ar_bg_vao)
                && self.ar_bg_size.0 > 0
                && self.ar_bg_size.1 > 0
            {
                let view_aspect = w as f32 / h.max(1) as f32;
                let cam_aspect = self.ar_bg_size.0 as f32 / self.ar_bg_size.1 as f32;
                let (ux, uy, uw, uh) = if cam_aspect > view_aspect {
                    let s = view_aspect / cam_aspect;
                    ((1.0 - s) * 0.5, 0.0, s, 1.0)
                } else {
                    let s = cam_aspect / view_aspect;
                    (0.0, (1.0 - s) * 0.5, 1.0, s)
                };
                gl.disable(glow::DEPTH_TEST);
                gl.disable(glow::BLEND);
                gl.depth_mask(false);
                gl.use_program(Some(prog));
                if let Some(loc) = &self.ar_bg_uv_rect_loc {
                    gl.uniform_4_f32(Some(loc), ux, uy, uw, uh);
                }
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.bind_vertex_array(Some(vao));
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.bind_vertex_array(None);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.use_program(None);
                gl.depth_mask(true);
            }
        }

        let palettes_dirty = std::mem::take(&mut self.palettes_dirty);
        let skin_binds_dirty = std::mem::take(&mut self.skin_binds_dirty);
        let (draws, hover_hit, pick_hits) = self.scene.draw(
            w,
            h,
            params,
            lists,
            records,
            geometry,
            textures,
            &self.palettes,
            &self.skin_binds,
            palettes_dirty,
            skin_binds_dirty,
            hover,
            picks,
            mobile_stereo,
            second_view,
            self.ar_bg_active,
        );
        let mut stats = RenderStats {
            draws,
            ..Default::default()
        };

        if let Some(mut frame) = ui {
            let mut delta = std::mem::take(&mut frame.textures_delta);
            let mut ui_frame = frame.tessellate();
            // Drop wgpu-only paint callbacks (e.g. UI glass/blur) so egui_glow does not spam warnings.
            ui_frame
                .primitives
                .retain(|p| !matches!(&p.primitive, egui::epaint::Primitive::Callback(cb) if !cb.callback.is::<egui_glow::CallbackFn>()));
            stats.ui_shapes = ui_frame.shapes as u32;
            stats.ui_vertices = ui_frame.vertices as u32;
            self.painter
                .paint_and_update_textures([w, h], ui_frame.pixels_per_point, &ui_frame.primitives, &mut delta);
        }

        let captured = capture.then(|| readback_rgba(gl, w, h));

        match self.context.swap_buffers() {
            Ok(()) => stats.presented = true,
            Err(e) => log::error!("{e}"),
        }

        (stats, hover_hit, pick_hits, captured)
    }

    /// Reads the last rendered depth buffer at `(x, y)` using `inv_vp`.
    pub fn pick_world(&self, x: u32, y: u32, inv_vp: glam::Mat4) -> Option<Vec3> {
        if self.context.make_current().is_err() {
            return None;
        }
        self.scene.pick_at(self.size.0, self.size.1, x, y, inv_vp)
    }
}

impl Drop for GlowRenderer {
    fn drop(&mut self) {
        if self.context.make_current().is_ok() {
            unsafe {
                if let Some(tex) = self.ar_bg_tex.take() {
                    self.context.gl.delete_texture(tex);
                }
                if let Some(prog) = self.ar_bg_program.take() {
                    self.context.gl.delete_program(prog);
                }
                if let Some(vao) = self.ar_bg_vao.take() {
                    self.context.gl.delete_vertex_array(vao);
                }
            }
            self.painter.destroy();
        }
    }
}

unsafe fn compile_ar_bg_program(gl: &glow::Context, vs_src: &str, fs_src: &str) -> Result<glow::Program, String> {
    let vs = unsafe { gl.create_shader(glow::VERTEX_SHADER)? };
    unsafe {
        gl.shader_source(vs, vs_src);
        gl.compile_shader(vs);
        if !gl.get_shader_compile_status(vs) {
            let log = gl.get_shader_info_log(vs);
            gl.delete_shader(vs);
            return Err(log);
        }
    }
    let fs = unsafe { gl.create_shader(glow::FRAGMENT_SHADER)? };
    unsafe {
        gl.shader_source(fs, fs_src);
        gl.compile_shader(fs);
        if !gl.get_shader_compile_status(fs) {
            let log = gl.get_shader_info_log(fs);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            return Err(log);
        }
    }
    let prog = unsafe { gl.create_program()? };
    unsafe {
        gl.attach_shader(prog, vs);
        gl.attach_shader(prog, fs);
        gl.link_program(prog);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !gl.get_program_link_status(prog) {
            let log = gl.get_program_info_log(prog);
            gl.delete_program(prog);
            return Err(log);
        }
    }
    Ok(prog)
}

fn readback_rgba(gl: &glow::Context, width: u32, height: u32) -> (u32, u32, Vec<u8>) {
    let row_bytes = width as usize * 4;
    let mut pixels = vec![0u8; row_bytes * height as usize];
    // SAFETY: `gl` is current and `pixels` has exact `width * height * 4` capacity.
    unsafe {
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        gl.read_pixels(
            0,
            0,
            width as i32,
            height as i32,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut pixels)),
        );
    }
    // OpenGL's origin is bottom-left; flip rows to match Aurora's top-left RGBA8 captures.
    for y in 0..(height as usize / 2) {
        let top = y * row_bytes;
        let bot = (height as usize - 1 - y) * row_bytes;
        let (head, tail) = pixels.split_at_mut(bot);
        head[top..top + row_bytes].swap_with_slice(&mut tail[..row_bytes]);
    }
    (width, height, pixels)
}
