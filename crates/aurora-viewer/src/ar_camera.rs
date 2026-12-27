//! Augmented Reality camera background & sensor orientation bridge.
//!
//! Uses standard Android AOSP APIs (`Camera2` + `SensorManager` rotation vector)
//! with zero proprietary/Google dependencies so it works in FOSS builds.
//! Low-end devices (no camera, no rotation/gyro sensor, `isLowRamDevice()`, or
//! < 2.5 GB RAM) report `is_supported() == false` and keep the AR filter disabled.

use glam::Vec3;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Latest decoded camera frame in RGBA8 (already rotated to display orientation).
#[derive(Clone)]
pub struct ArCameraFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ArOrientation {
    pub forward: Vec3,
    pub up: Vec3,
}

static AR_SUPPORTED: AtomicBool = AtomicBool::new(false);
static AR_ACTIVE: AtomicBool = AtomicBool::new(false);
static AR_PERMISSION_DENIED: AtomicBool = AtomicBool::new(false);
static FRAME_GEN: AtomicU64 = AtomicU64::new(0);
static LATEST_FRAME: OnceLock<Mutex<Option<ArCameraFrame>>> = OnceLock::new();
static LATEST_ORIENTATION: OnceLock<Mutex<Option<ArOrientation>>> = OnceLock::new();

fn frame_lock() -> &'static Mutex<Option<ArCameraFrame>> {
    LATEST_FRAME.get_or_init(|| Mutex::new(None))
}

fn orient_lock() -> &'static Mutex<Option<ArOrientation>> {
    LATEST_ORIENTATION.get_or_init(|| Mutex::new(None))
}

/// Returns `true` when the device supports the AR camera filter.
pub fn is_supported() -> bool {
    AR_SUPPORTED.load(Ordering::Relaxed)
}

/// Updates device AR capability (called from Android on Activity creation).
pub fn set_supported(supported: bool) {
    AR_SUPPORTED.store(supported, Ordering::Relaxed);
    if !supported && AR_ACTIVE.swap(false, Ordering::Relaxed) {
        #[cfg(target_os = "android")]
        crate::android::stop_ar_camera();
    }
}

/// Returns `true` when the AR camera filter is currently active.
pub fn is_active() -> bool {
    AR_ACTIVE.load(Ordering::Relaxed)
}

/// Returns `true` if the user denied the Android `CAMERA` permission.
pub fn permission_denied() -> bool {
    AR_PERMISSION_DENIED.load(Ordering::Relaxed)
}

/// Called by Android when the runtime `CAMERA` permission dialog finishes.
pub fn on_camera_permission_result(granted: bool) {
    AR_PERMISSION_DENIED.store(!granted, Ordering::Relaxed);
    if !granted {
        AR_ACTIVE.store(false, Ordering::Relaxed);
    }
}

/// Enables or disables the AR camera feed and rotation sensors.
pub fn set_active(on: bool) {
    if on && !is_supported() {
        return;
    }
    let prev = AR_ACTIVE.swap(on, Ordering::Relaxed);
    if prev == on {
        return;
    }
    if on {
        AR_PERMISSION_DENIED.store(false, Ordering::Relaxed);
        #[cfg(target_os = "android")]
        crate::android::start_ar_camera();
    } else {
        #[cfg(target_os = "android")]
        crate::android::stop_ar_camera();
        if let Ok(mut guard) = frame_lock().lock() {
            *guard = None;
        }
        if let Ok(mut guard) = orient_lock().lock() {
            *guard = None;
        }
    }
}

/// Stores a newly decoded RGBA camera frame.
pub fn push_frame(width: u32, height: u32, rgba: Vec<u8>) {
    if !is_active() || width == 0 || height == 0 {
        return;
    }
    let generation = FRAME_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let frame = ArCameraFrame {
        width,
        height,
        rgba: Arc::new(rgba),
        generation,
    };
    if let Ok(mut guard) = frame_lock().lock() {
        *guard = Some(frame);
    }
}

/// Returns the latest camera frame if its generation is newer than `last_gen`.
pub fn latest_frame_if_newer(last_gen: u64) -> Option<ArCameraFrame> {
    if !is_active() {
        return None;
    }
    let guard = frame_lock().lock().ok()?;
    let frame = guard.as_ref()?;
    if frame.generation > last_gen {
        Some(frame.clone())
    } else {
        None
    }
}

/// Returns the latest camera frame regardless of generation.
pub fn latest_frame() -> Option<ArCameraFrame> {
    if !is_active() {
        return None;
    }
    frame_lock().lock().ok().and_then(|g| g.clone())
}

/// Stores the latest device rotation vectors (Android remapped world coordinates).
pub fn push_orientation(forward: Vec3, up: Vec3) {
    if !is_active() {
        return;
    }
    if let Ok(mut guard) = orient_lock().lock() {
        *guard = Some(ArOrientation { forward, up });
    }
}

/// Returns the latest device orientation vectors if available.
pub fn latest_orientation() -> Option<ArOrientation> {
    if !is_active() {
        return None;
    }
    orient_lock().lock().ok().and_then(|g| *g)
}

/// Converts an Android `YUV_420_888` frame to display-oriented `RGBA8`.
#[allow(clippy::too_many_arguments)]
pub fn yuv420_to_rgba_rotated(
    src_w: usize,
    src_h: usize,
    rotation_deg: i32,
    y_plane: &[u8],
    y_stride: usize,
    u_plane: &[u8],
    v_plane: &[u8],
    uv_stride: usize,
    uv_pixel_stride: usize,
) -> Option<(u32, u32, Vec<u8>)> {
    if src_w == 0 || src_h == 0 || y_stride < src_w || uv_pixel_stride == 0 {
        return None;
    }
    let rot = rotation_deg.rem_euclid(360);
    let (dst_w, dst_h) = match rot {
        90 | 270 => (src_h, src_w),
        _ => (src_w, src_h),
    };
    let mut out = vec![255u8; dst_w * dst_h * 4];
    for sy in 0..src_h {
        let y_row = sy * y_stride;
        let uv_row = (sy >> 1) * uv_stride;
        for sx in 0..src_w {
            let y_idx = y_row + sx;
            let uv_idx = uv_row + (sx >> 1) * uv_pixel_stride;
            if y_idx >= y_plane.len() || uv_idx >= u_plane.len() || uv_idx >= v_plane.len() {
                continue;
            }
            let y = (y_plane[y_idx] as i32 - 16).max(0);
            let u = u_plane[uv_idx] as i32 - 128;
            let v = v_plane[uv_idx] as i32 - 128;

            let c = 298 * y;
            let r = ((c + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            let g = ((c - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            let b = ((c + 516 * u + 128) >> 8).clamp(0, 255) as u8;

            let (dx, dy) = match rot {
                90 => (src_h - 1 - sy, sx),
                180 => (src_w - 1 - sx, src_h - 1 - sy),
                270 => (sy, src_w - 1 - sx),
                _ => (sx, sy),
            };
            let dst_idx = (dy * dst_w + dx) * 4;
            out[dst_idx] = r;
            out[dst_idx + 1] = g;
            out[dst_idx + 2] = b;
            out[dst_idx + 3] = 255;
        }
    }
    Some((dst_w as u32, dst_h as u32, out))
}

/// Composites a cutout RGBA foreground (avatars) over the AR camera frame,
/// cover-fitting the camera image to `fg_size` without distortion.
pub fn composite_over_camera(fg_size: (u32, u32), fg_rgba: &mut [u8], cam: &ArCameraFrame) {
    let (fw, fh) = (fg_size.0 as usize, fg_size.1 as usize);
    let (cw, ch) = (cam.width as usize, cam.height as usize);
    if fw == 0 || fh == 0 || cw == 0 || ch == 0 || fg_rgba.len() < fw * fh * 4 || cam.rgba.len() < cw * ch * 4 {
        return;
    }

    // Cover-fit: scale camera to fill (fw, fh) preserving aspect ratio.
    let fg_aspect = fw as f32 / fh as f32;
    let cam_aspect = cw as f32 / ch as f32;
    let (uv_x0, uv_y0, uv_w, uv_h) = if cam_aspect > fg_aspect {
        let w = fg_aspect / cam_aspect;
        ((1.0 - w) * 0.5, 0.0, w, 1.0)
    } else {
        let h = cam_aspect / fg_aspect;
        (0.0, (1.0 - h) * 0.5, 1.0, h)
    };

    for y in 0..fh {
        let v = uv_y0 + (y as f32 + 0.5) / fh as f32 * uv_h;
        let cy = ((v * ch as f32) as usize).min(ch - 1);
        for x in 0..fw {
            let u = uv_x0 + (x as f32 + 0.5) / fw as f32 * uv_w;
            let cx = ((u * cw as f32) as usize).min(cw - 1);
            let fi = (y * fw + x) * 4;
            let ci = (cy * cw + cx) * 4;

            let a = fg_rgba[fi + 3] as u32;
            if a == 255 {
                continue;
            }
            if a == 0 {
                fg_rgba[fi] = cam.rgba[ci];
                fg_rgba[fi + 1] = cam.rgba[ci + 1];
                fg_rgba[fi + 2] = cam.rgba[ci + 2];
                fg_rgba[fi + 3] = 255;
            } else {
                let inv = 255 - a;
                fg_rgba[fi] = ((fg_rgba[fi] as u32 * a + cam.rgba[ci] as u32 * inv) / 255) as u8;
                fg_rgba[fi + 1] = ((fg_rgba[fi + 1] as u32 * a + cam.rgba[ci + 1] as u32 * inv) / 255) as u8;
                fg_rgba[fi + 2] = ((fg_rgba[fi + 2] as u32 * a + cam.rgba[ci + 2] as u32 * inv) / 255) as u8;
                fg_rgba[fi + 3] = 255;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuv_rotation_swaps_dimensions_for_90_and_270() {
        let y = [128u8; 4 * 2];
        let u = [128u8; 2];
        let v = [128u8; 2];
        let (w90, h90, px90) = yuv420_to_rgba_rotated(4, 2, 90, &y, 4, &u, &v, 2, 1).unwrap();
        assert_eq!((w90, h90), (2, 4));
        assert_eq!(px90.len(), 2 * 4 * 4);

        let (w0, h0, px0) = yuv420_to_rgba_rotated(4, 2, 0, &y, 4, &u, &v, 2, 1).unwrap();
        assert_eq!((w0, h0), (4, 2));
        assert_eq!(px0.len(), 4 * 2 * 4);
    }

    #[test]
    fn composite_over_camera_fills_transparent_background() {
        let cam = ArCameraFrame {
            width: 2,
            height: 2,
            rgba: Arc::new(vec![
                10, 20, 30, 255, 10, 20, 30, 255,
                10, 20, 30, 255, 10, 20, 30, 255,
            ]),
            generation: 1,
        };
        let mut fg = vec![
            0, 0, 0, 0,
            200, 100, 50, 255,
            0, 0, 0, 0,
            0, 0, 0, 0,
        ];
        composite_over_camera((2, 2), &mut fg, &cam);
        assert_eq!(&fg[0..4], &[10, 20, 30, 255]);
        assert_eq!(&fg[4..8], &[200, 100, 50, 255]);
    }
}
