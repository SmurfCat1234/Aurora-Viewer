//! Offscreen framebuffer targets for the OpenGL / OpenGL ES renderer:
//! - HDR scene FBO (`RGBA16F` when supported, else `RGBA8`) + `DEPTH_COMPONENT24` texture
//! - Scene color & depth copy FBO (snapshotted before water for refraction/transparency)
//! - Quarter-resolution ping-pong FBOs for glow/bloom extraction & separable Gaussian blur
//! - Sun shadow map FBO (`DEPTH_COMPONENT24` texture)

use glow::HasContext;
use std::sync::Arc;

/// Main 3D scene offscreen targets, recreated automatically on viewport resize.
pub struct SceneTargets {
    gl: Arc<glow::Context>,
    pub width: u32,
    pub height: u32,
    pub hdr: bool,
    pub scene_fbo: glow::Framebuffer,
    pub scene_color: glow::Texture,
    pub scene_depth: glow::Texture,
    pub copy_fbo: glow::Framebuffer,
    pub copy_color: glow::Texture,
    pub copy_depth: glow::Texture,
    pub bloom_width: u32,
    pub bloom_height: u32,
    pub bloom_fbos: [glow::Framebuffer; 2],
    pub bloom_tex: [glow::Texture; 2],
}

impl SceneTargets {
    /// Creates offscreen targets for `(width, height)`. Uses `RGBA16F` when `prefer_hdr`
    /// is true and the framebuffer passes completeness; falls back cleanly to `RGBA8`.
    pub fn new(gl: Arc<glow::Context>, width: u32, height: u32, prefer_hdr: bool) -> Result<Self, String> {
        let w = width.max(1);
        let h = height.max(1);
        if prefer_hdr {
            match Self::create_with_format(Arc::clone(&gl), w, h, true) {
                Ok(t) => return Ok(t),
                Err(e) => {
                    log::warn!("OpenGL HDR (RGBA16F) scene FBO unavailable ({e}); falling back to RGBA8");
                }
            }
        }
        Self::create_with_format(gl, w, h, false)
    }

    fn create_with_format(gl: Arc<glow::Context>, w: u32, h: u32, hdr: bool) -> Result<Self, String> {
        let (internal_fmt, pixel_type) = if hdr {
            (glow::RGBA16F as i32, glow::HALF_FLOAT)
        } else {
            (glow::RGBA8 as i32, glow::UNSIGNED_BYTE)
        };
        let bw = (w / 4).max(1);
        let bh = (h / 4).max(1);

        // SAFETY: `gl` is current on this thread.
        unsafe {
            let scene_color = create_color_tex(&gl, w, h, internal_fmt, pixel_type)?;
            let scene_depth = create_depth_tex(&gl, w, h)?;
            let scene_fbo = gl
                .create_framebuffer()
                .map_err(|e| format!("create scene FBO: {e}"))?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(scene_fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(scene_color),
                0,
            );
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(scene_depth),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.delete_framebuffer(scene_fbo);
                gl.delete_texture(scene_color);
                gl.delete_texture(scene_depth);
                return Err(format!("scene FBO incomplete: 0x{status:x}"));
            }

            let copy_color = create_color_tex(&gl, w, h, internal_fmt, pixel_type)?;
            let copy_depth = create_depth_tex(&gl, w, h)?;
            let copy_fbo = gl
                .create_framebuffer()
                .map_err(|e| format!("create copy FBO: {e}"))?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(copy_fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(copy_color),
                0,
            );
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(copy_depth),
                0,
            );
            let copy_status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if copy_status != glow::FRAMEBUFFER_COMPLETE {
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.delete_framebuffer(scene_fbo);
                gl.delete_texture(scene_color);
                gl.delete_texture(scene_depth);
                gl.delete_framebuffer(copy_fbo);
                gl.delete_texture(copy_color);
                gl.delete_texture(copy_depth);
                return Err(format!("copy FBO incomplete: 0x{copy_status:x}"));
            }

            let mut bloom_fbos = Vec::with_capacity(2);
            let mut bloom_tex = Vec::with_capacity(2);
            for i in 0..2 {
                let bt = create_color_tex(&gl, bw, bh, internal_fmt, pixel_type)?;
                let bf = gl
                    .create_framebuffer()
                    .map_err(|e| format!("create bloom FBO {i}: {e}"))?;
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(bf));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(bt),
                    0,
                );
                let bs = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                if bs != glow::FRAMEBUFFER_COMPLETE {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                    gl.delete_framebuffer(bf);
                    gl.delete_texture(bt);
                    for f in bloom_fbos {
                        gl.delete_framebuffer(f);
                    }
                    for t in bloom_tex {
                        gl.delete_texture(t);
                    }
                    gl.delete_framebuffer(scene_fbo);
                    gl.delete_texture(scene_color);
                    gl.delete_texture(scene_depth);
                    gl.delete_framebuffer(copy_fbo);
                    gl.delete_texture(copy_color);
                    gl.delete_texture(copy_depth);
                    return Err(format!("bloom FBO {i} incomplete: 0x{bs:x}"));
                }
                bloom_fbos.push(bf);
                bloom_tex.push(bt);
            }

            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            Ok(Self {
                gl,
                width: w,
                height: h,
                hdr,
                scene_fbo,
                scene_color,
                scene_depth,
                copy_fbo,
                copy_color,
                copy_depth,
                bloom_width: bw,
                bloom_height: bh,
                bloom_fbos: [bloom_fbos[0], bloom_fbos[1]],
                bloom_tex: [bloom_tex[0], bloom_tex[1]],
            })
        }
    }

    /// Snapshots the current scene color and depth buffers into `copy_color` / `copy_depth`
    /// so the water shader can sample underwater color and depth without feedback loops.
    pub fn snapshot_for_water(&self) {
        let w = self.width as i32;
        let h = self.height as i32;
        // SAFETY: both FBOs have identical dimensions and compatible attachments.
        unsafe {
            self.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.scene_fbo));
            self.gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.copy_fbo));
            self.gl.blit_framebuffer(
                0,
                0,
                w,
                h,
                0,
                0,
                w,
                h,
                glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT,
                glow::NEAREST,
            );
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.scene_fbo));
        }
    }
}

impl Drop for SceneTargets {
    fn drop(&mut self) {
        // SAFETY: handles belong to `self.gl`.
        unsafe {
            self.gl.delete_framebuffer(self.scene_fbo);
            self.gl.delete_texture(self.scene_color);
            self.gl.delete_texture(self.scene_depth);
            self.gl.delete_framebuffer(self.copy_fbo);
            self.gl.delete_texture(self.copy_color);
            self.gl.delete_texture(self.copy_depth);
            for f in self.bloom_fbos {
                self.gl.delete_framebuffer(f);
            }
            for t in self.bloom_tex {
                self.gl.delete_texture(t);
            }
        }
    }
}

/// Depth-only orthographic sun shadow map target.
pub struct ShadowTarget {
    gl: Arc<glow::Context>,
    pub size: u32,
    pub fbo: glow::Framebuffer,
    pub depth_tex: glow::Texture,
}

impl ShadowTarget {
    pub fn new(gl: Arc<glow::Context>, size: u32) -> Result<Self, String> {
        let size = size.max(256);
        // SAFETY: `gl` is current on this thread.
        unsafe {
            let depth_tex = create_depth_tex(&gl, size, size)?;
            let fbo = gl
                .create_framebuffer()
                .map_err(|e| format!("create shadow FBO: {e}"))?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(depth_tex),
                0,
            );
            gl.draw_buffers(&[glow::NONE]);
            gl.read_buffer(glow::NONE);
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(depth_tex);
                return Err(format!("shadow FBO incomplete: 0x{status:x}"));
            }
            Ok(Self {
                gl,
                size,
                fbo,
                depth_tex,
            })
        }
    }
}

impl Drop for ShadowTarget {
    fn drop(&mut self) {
        // SAFETY: handles belong to `self.gl`.
        unsafe {
            self.gl.delete_framebuffer(self.fbo);
            self.gl.delete_texture(self.depth_tex);
        }
    }
}

unsafe fn create_color_tex(
    gl: &glow::Context,
    width: u32,
    height: u32,
    internal_fmt: i32,
    pixel_type: u32,
) -> Result<glow::Texture, String> {
    unsafe {
        let tex = gl.create_texture().map_err(|e| format!("create color tex: {e}"))?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            internal_fmt,
            width as i32,
            height as i32,
            0,
            glow::RGBA,
            pixel_type,
            glow::PixelUnpackData::Slice(None),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(tex)
    }
}

unsafe fn create_depth_tex(gl: &glow::Context, width: u32, height: u32) -> Result<glow::Texture, String> {
    unsafe {
        let tex = gl.create_texture().map_err(|e| format!("create depth tex: {e}"))?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        // GLES 3.0 requires NEAREST filtering and explicit NONE compare mode on
        // non-comparison sampler2D depth textures.
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_COMPARE_MODE, glow::NONE as i32);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::DEPTH_COMPONENT24 as i32,
            width as i32,
            height as i32,
            0,
            glow::DEPTH_COMPONENT,
            glow::UNSIGNED_INT,
            glow::PixelUnpackData::Slice(None),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(tex)
    }
}
