// Original copyright notices of the code this file ports or follows, from the
// Second Life viewer and Firestorm sources (indra/):
//   newview/app_settings/shaders/class1/deferred/deferredUtil.glsl
//     Copyright (C) 2007, Linden Research, Inc.
//     Copyright (c) 2018 Sascha Willems
//     originally LGPL 2.1 only, with parts under the MIT licence
//   newview/app_settings/shaders/class1/windlight/atmosphericsFuncs.glsl,
//   newview/app_settings/shaders/class1/deferred/cloudsF.glsl,
//   newview/app_settings/shaders/class3/deferred/hazeF.glsl,
//   newview/app_settings/shaders/class1/deferred/skyF.glsl,
//   newview/app_settings/shaders/class1/deferred/terrainF.glsl,
//   newview/app_settings/shaders/class1/deferred/pbrterrainF.glsl,
//   newview/app_settings/shaders/class3/environment/waterF.glsl,
//   newview/app_settings/shaders/class1/environment/waterFogF.glsl,
//   newview/app_settings/shaders/class1/deferred/tonemapUtilF.glsl,
//   newview/app_settings/shaders/class1/deferred/postDeferredTonemap.glsl
//     Copyright (C) 2005-2024, Linden Research, Inc.
//     originally LGPL 2.1 only
//   Khronos PBR Neutral tone mapper (KhronosGroup/ToneMapping), as
//   tonemapUtilF.glsl ships it
//     by The Khronos Group
//     Apache-2.0
// Firestorm's changes to these sources: Copyright (C) The Phoenix Firestorm
// Project, Inc. Translated to Rust and modified by the Aurora Viewer
// contributors from October 2026 on (dates in the Git history). LGPL 2.1 code
// is distributed here under GPL-3.0-or-later.
// See NOTICE.md.

//! GLSL 330 core / GLSL ES 300 es shader sources for the OpenGL compatibility backend.
//!
//! Every shader is authored in `#version 330 core` and translated on Android / GLES
//! to `#version 300 es` with explicit `highp` precision qualifiers.

/// Maximum number of local point lights uploaded to OpenGL fragment shaders.
pub const MAX_GL_LIGHTS: usize = 16;

/// Header prefix prepended to every shader stage.
pub fn shader_header(is_gles: bool) -> &'static str {
    if is_gles {
        "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n"
    } else {
        "#version 330 core\n"
    }
}

/// Shared color-space, EEP atmospherics, water fog, PBR BRDF, local lights, and shadow helpers.
pub const GLSL_COMMON_FRAG: &str = r#"
const float PI = 3.14159265359;

vec3 srgb_to_linear(vec3 c) {
    vec3 cl = max(c, vec3(0.0));
    vec3 lo = cl / 12.92;
    vec3 hi = pow((cl + vec3(0.055)) / 1.055, vec3(2.4));
    return mix(hi, lo, vec3(lessThanEqual(cl, vec3(0.04045))));
}

vec3 linear_to_srgb(vec3 c) {
    vec3 cl = max(c, vec3(0.0));
    vec3 lo = cl * 12.92;
    vec3 hi = 1.055 * pow(cl, vec3(1.0 / 2.4)) - vec3(0.055);
    return mix(hi, lo, vec3(lessThanEqual(cl, vec3(0.0031308))));
}

// --- Shared Frame / EEP Uniforms ---
uniform vec3 u_camera_pos;
uniform float u_time;
uniform vec3 u_sun_dir;
uniform vec3 u_sun_color;
uniform vec3 u_sky_zenith;
uniform vec3 u_sky_horizon;
uniform vec3 u_ground_color;
uniform float u_water_height;
uniform vec4 u_water_fog;        // linear fog rgb, w = kd
uniform vec4 u_water_params;     // x = ks, y = fresnel_scale, z = fresnel_offset, w = blur_mult
uniform vec4 u_water_normal;     // xyz = normal_scale, w = underwater kd

uniform vec4 u_sky_light;        // light_norm xyz, w = glow_factor
uniform vec4 u_sky_sunlight;     // sunlight rgb, w = cloud_shadow
uniform vec4 u_sky_ambient;      // ambient rgb, w = density_multiplier
uniform vec4 u_sky_blue_horizon; // rgb, w = haze_horizon
uniform vec4 u_sky_blue_density; // rgb, w = haze_density
uniform vec4 u_sky_glow;         // glow xyz, w = max_y
uniform vec4 u_sky_misc;         // x = dome_offset, y = dome_radius, z = moon_brightness, w = star_brightness
uniform vec4 u_sky_ll;           // x = ll_mode (1 classic, 2 linear no-post, 0 HDR), y = dist_mult, z = pbr_ao, w = hdr_scale
uniform vec4 u_sky_obj_light;    // rgb = object_sunlight, w = colored_ambient

bool is_classic_sky() { return u_sky_ll.x > 0.5; }
bool ll_classic_mode() { return u_sky_ll.x < 1.5; }
bool colored_sky_ambient() { return u_sky_obj_light.w > 0.5; }

vec3 dome_point(vec3 d) {
    float r = max(u_sky_misc.y, 100.0);
    float h = u_sky_misc.x * r;
    float b = h * d.z;
    float t = -b + sqrt(max(b * b - (h * h - r * r), 0.0));
    return d * t;
}

struct Atmos {
    vec3 color;
    vec3 sunlight;
    vec3 tmp_ambient;
    float haze_glow;
    vec3 combined_haze;
    vec3 below;
    vec3 light_atten;
    float rel_z;
    float light_dot;
};

Atmos atmos_eval(vec3 dir, bool for_clouds) {
    vec3 d = normalize(dir);
    vec3 rel = dome_point(d) + vec3(0.0, 0.0, 50.0);
    Atmos a;
    a.rel_z = rel.z;
    float max_y = max(u_sky_glow.w, 1.0);
    if (rel.z > 0.0) {
        rel *= max_y / rel.z;
    } else if (rel.z < 0.0) {
        rel *= -32000.0 / rel.z;
    }
    vec3 rel_norm = normalize(rel);
    float rel_len = length(rel);
    vec3 lightnorm = u_sky_light.xyz;
    vec3 blue_density = u_sky_blue_density.rgb;
    float haze_density = u_sky_blue_density.w;
    vec3 blue_horizon = u_sky_blue_horizon.rgb;
    float haze_horizon = u_sky_blue_horizon.w;
    float density_multiplier = u_sky_ambient.w;
    float cloud_shadow = u_sky_sunlight.w;
    vec3 ambient_color = u_sky_ambient.rgb;
    vec3 glow = u_sky_glow.xyz;
    float glow_factor = u_sky_light.w;

    vec3 sunlight = u_sky_sunlight.rgb;
    vec3 light_atten = (blue_density + vec3(haze_density * 0.25)) * (density_multiplier * max_y);
    a.light_atten = light_atten;
    vec3 combined_haze = max(abs(blue_density) + vec3(abs(haze_density)), vec3(1e-6));
    vec3 blue_weight = blue_density / combined_haze;
    vec3 haze_weight = vec3(haze_density) / combined_haze;
    float off_axis = 1.0 / max(1e-6, max(0.0, rel_norm.z) + lightnorm.z);
    sunlight *= exp(-light_atten * off_axis);
    float density_dist = rel_len * density_multiplier;
    combined_haze = exp(-combined_haze * density_dist);

    a.light_dot = dot(rel_norm, lightnorm);
    float haze_glow = max(1.0 - dot(d, lightnorm), 0.001);
    haze_glow *= glow.x;
    haze_glow = pow(haze_glow, glow.z);
    if (for_clouds) {
        haze_glow *= glow_factor;
        haze_glow = (glow_factor < 1.0) ? 0.0 : (haze_glow + 0.25);
    } else {
        haze_glow = (glow_factor < 1.0) ? 0.0 : (glow_factor * (haze_glow + 0.25));
    }
    a.haze_glow = haze_glow;

    vec3 color = blue_horizon * blue_weight * (sunlight + ambient_color)
               + (haze_horizon * haze_weight) * (sunlight * haze_glow + ambient_color);
    color *= (vec3(1.0) - combined_haze);

    vec3 ambient = ambient_color + max(vec3(0.0), vec3(1.0) - ambient_color) * cloud_shadow * 0.5;
    a.tmp_ambient = ambient;
    sunlight *= max(0.0, 1.0 - cloud_shadow);
    a.sunlight = sunlight;
    vec3 add_below = blue_horizon * blue_weight * (sunlight + ambient)
                   + (haze_horizon * haze_weight) * (sunlight * haze_glow + ambient);
    a.below = add_below;
    combined_haze = sqrt(combined_haze);
    a.combined_haze = combined_haze;
    color += (add_below - color) * (vec3(1.0) - sqrt(combined_haze));
    a.color = color;
    return a;
}

vec3 sky_color(vec3 dir) {
    Atmos a = atmos_eval(dir, false);
    vec3 c = clamp(a.color * 2.0, vec3(0.0), vec3(5.0));
    return srgb_to_linear(c) * u_sky_ll.w;
}

struct LLAtmos {
    vec3 sunlit;
    vec3 amblit;
    vec3 additive;
    vec3 atten;
};

LLAtmos ll_atmos(vec3 rel_in) {
    vec3 rel_pos = rel_in;
    float max_y = max(u_sky_glow.w, 1.0);
    if (abs(rel_pos.z) > max_y) {
        rel_pos *= max_y / abs(rel_pos.z);
    }
    vec3 rel_pos_norm = normalize(rel_pos + vec3(0.0, 0.0, 1e-6));
    float rel_pos_len = length(rel_pos);
    vec3 blue_density = u_sky_blue_density.rgb;
    float haze_density = u_sky_blue_density.w;
    float density_multiplier = u_sky_ambient.w;
    vec3 lightnorm = u_sky_light.xyz;
    vec3 sunlight = u_sky_obj_light.rgb;
    float cloud_shadow = u_sky_sunlight.w;
    vec3 light_atten = (blue_density + vec3(haze_density * 0.25)) * (density_multiplier * max_y);
    vec3 combined = max(blue_density + vec3(haze_density), vec3(1e-6));
    vec3 blue_weight = blue_density / combined;
    vec3 haze_weight = vec3(haze_density) / combined;
    sunlight *= exp(-light_atten * (1.0 / max(1e-6, lightnorm.z)));
    float density_dist = rel_pos_len * density_multiplier;
    vec3 atten = exp(-combined * density_dist * u_sky_ll.y);
    float haze_glow = dot(rel_pos_norm, lightnorm);
    haze_glow *= max(0.0, dot(normalize(u_sun_dir), rel_pos_norm));
    haze_glow = max(1.0 - haze_glow, 0.001) * u_sky_glow.x;
    haze_glow = clamp(pow(haze_glow, u_sky_glow.z), -100000.0, 100000.0) + 0.25;
    haze_glow *= u_sky_light.w;
    vec3 amb = u_sky_ambient.rgb;
    vec3 tmp_ambient = amb + (vec3(1.0) - amb) * cloud_shadow * 0.5;
    vec3 cs = sunlight * (1.0 - cloud_shadow);
    vec3 additive = u_sky_blue_horizon.rgb * blue_weight * (cs + tmp_ambient)
                  + u_sky_blue_horizon.w * haze_weight * (cs * haze_glow + tmp_ambient);
    LLAtmos o;
    o.sunlit = sunlight;
    o.amblit = colored_sky_ambient()
        ? max(tmp_ambient, vec3(0.0)) * 0.7
        : pow(max(tmp_ambient, vec3(0.0)), vec3(0.9)) * 0.57;
    o.additive = min(additive * (vec3(1.0) - atten), vec3(10.0));
    o.atten = atten;
    return o;
}

float ll_ambient_lighting(vec3 n) {
    float a = min(abs(dot(n, normalize(u_sun_dir))), 1.0) * 0.5;
    return 1.0 - a * a;
}

vec3 ll_haze(vec3 col, LLAtmos a) {
    return col * a.atten + srgb_to_linear(a.additive * 2.0) * u_sky_ll.w;
}

float ll_final_scale() { return ll_classic_mode() ? 1.1 : 1.0; }
float ll_local_scale() { return ll_classic_mode() ? 0.9 : 1.0; }

struct WaterFog {
    vec3 color;
    vec3 transmission;
};

WaterFog water_fog_segment(vec3 delta, float kd, float start_depth, float end_depth) {
    float path = length(delta);
    if (kd <= 0.0 || path < 0.0001) {
        WaterFog wf; wf.color = vec3(0.0); wf.transmission = vec3(1.0); return wf;
    }
    vec3 tint = u_water_fog.rgb / max(max(u_water_fog.r, u_water_fog.g), max(u_water_fog.b, 0.001));
    vec3 sigma = (vec3(0.14, 0.055, 0.032) + (vec3(1.0) - tint) * 0.03) * kd;
    vec3 transmission = exp(-sigma * path);
    vec3 luma = vec3(0.2126, 0.7152, 0.0722);
    float illum = clamp(0.08 + dot(u_sky_zenith, luma) * 0.7 + dot(u_sun_color, luma) * max(u_sun_dir.z, 0.0) * 0.14, 0.04, 1.2);
    float mean_depth = (max(start_depth, 0.0) + max(end_depth, 0.0)) * 0.5;
    vec3 radiance = u_water_fog.rgb * (2.5 * illum * exp(-mean_depth * 0.035 * kd));
    WaterFog wf;
    wf.color = radiance * (vec3(1.0) - transmission);
    wf.transmission = transmission;
    return wf;
}

WaterFog water_fog_view(vec3 pos_rel, float kd) {
    float depth = u_water_height - u_camera_pos.z;
    vec3 start = vec3(0.0);
    vec3 end_p = pos_rel;
    if (depth > 0.0) {
        if (end_p.z > depth) {
            end_p *= depth / max(end_p.z, 0.0001);
        }
    } else {
        if (end_p.z >= depth) {
            WaterFog wf; wf.color = vec3(0.0); wf.transmission = vec3(1.0); return wf;
        }
        start = end_p * clamp(depth / end_p.z, 0.0, 1.0);
    }
    return water_fog_segment(end_p - start, kd, max(depth - start.z, 0.0), max(depth - end_p.z, 0.0));
}

vec3 apply_surface_fog(vec3 col, vec3 world_pos) {
    if (u_camera_pos.z < u_water_height) {
        WaterFog wf = water_fog_view(world_pos - u_camera_pos, u_water_normal.w);
        return col * wf.transmission + wf.color;
    }
    if (world_pos.z < u_water_height) {
        WaterFog wf = water_fog_view(world_pos - u_camera_pos, u_water_fog.w);
        return col * wf.transmission + wf.color;
    }
    return ll_haze(col, ll_atmos(world_pos - u_camera_pos));
}

// --- PBR BRDF ---
float d_ggx(float nh, float a) {
    float a2 = a * a;
    float d = nh * nh * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d + 1e-6);
}

float v_smith(float nv, float nl, float a) {
    float k = a * 0.5;
    float gv = nv / (nv * (1.0 - k) + k);
    float gl = nl / (nl * (1.0 - k) + k);
    return gv * gl / max(4.0 * nv * nl, 1e-4);
}

vec3 f_schlick(vec3 f0, float vh) {
    return f0 + (vec3(1.0) - f0) * pow(clamp(1.0 - vh, 0.0, 1.0), 5.0);
}

vec3 env_brdf(vec3 f0, float roughness, float nv) {
    vec4 c0 = vec4(-1.0, -0.0275, -0.572, 0.022);
    vec4 c1 = vec4(1.0, 0.0425, 1.04, -0.04);
    vec4 r = roughness * c0 + c1;
    float a004 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    vec2 ab = vec2(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

float ll_light_atten(float d, float falloff) {
    float f = max(falloff, 0.0);
    float x = 1.0 - clamp((d + f) / (1.0 + f), 0.0, 1.0);
    return x * x * 2.0;
}
"#;

/// Local lights + Sun shadow PCF uniforms and evaluation helpers (for terrain, object, water).
pub const GLSL_LIGHTS_AND_SHADOWS: &str = r#"
uniform int u_light_count;
uniform vec4 u_light_pos_rad[16];
uniform vec4 u_light_col_falloff[16];

uniform mat4 u_shadow_vp;
uniform vec4 u_shadow_params; // x = enabled (0/1), y = 1 - intensity (shadow_lift), z = texel_size, w = max_dist
uniform sampler2D u_shadow_map;

float shadow_lift(float s) {
    return s + (1.0 - s) * u_shadow_params.y;
}

float classic_shadowed(float nl, float shadow) {
    float lit = min(nl, shadow);
    return lit + (nl - lit) * u_shadow_params.y;
}

float sample_sun_shadow(vec3 world_pos, vec3 n) {
    if (u_shadow_params.x < 0.5) {
        return 1.0;
    }
    float dist = length(world_pos - u_camera_pos);
    if (dist > u_shadow_params.w) {
        return 1.0;
    }
    vec3 l = normalize(u_sun_dir);
    float nl = max(dot(n, l), 0.0);
    float normal_offset = mix(0.08, 0.015, nl);
    vec4 sc = u_shadow_vp * vec4(world_pos + n * normal_offset, 1.0);
    vec3 proj = sc.xyz / max(sc.w, 1e-5) * 0.5 + 0.5;
    if (proj.x <= 0.002 || proj.x >= 0.998 || proj.y <= 0.002 || proj.y >= 0.998 || proj.z <= 0.0 || proj.z >= 1.0) {
        return 1.0;
    }
    float bias = mix(0.003, 0.0006, nl);
    float ts = u_shadow_params.z;
    float s = 0.0;
    s += (proj.z - bias <= texture(u_shadow_map, proj.xy + vec2(-0.5, -0.5) * ts).r) ? 1.0 : 0.0;
    s += (proj.z - bias <= texture(u_shadow_map, proj.xy + vec2( 0.5, -0.5) * ts).r) ? 1.0 : 0.0;
    s += (proj.z - bias <= texture(u_shadow_map, proj.xy + vec2(-0.5,  0.5) * ts).r) ? 1.0 : 0.0;
    s += (proj.z - bias <= texture(u_shadow_map, proj.xy + vec2( 0.5,  0.5) * ts).r) ? 1.0 : 0.0;
    s *= 0.25;
    float fade = clamp((u_shadow_params.w - dist) / max(u_shadow_params.w * 0.15, 1.0), 0.0, 1.0);
    return mix(1.0, s, fade);
}

vec3 eval_local_lights_diffuse(vec3 base, vec3 n, vec3 world_pos) {
    vec3 local = vec3(0.0);
    for (int i = 0; i < 16; i++) {
        if (i >= u_light_count) { break; }
        vec3 to_l = u_light_pos_rad[i].xyz - world_pos;
        float dist = length(to_l);
        float radius = u_light_pos_rad[i].w;
        if (dist < radius) {
            float nl = dot(n, to_l / max(dist, 1e-4));
            if (nl > 0.0) {
                float atten = ll_light_atten(dist / radius, u_light_col_falloff[i].w);
                local += (u_light_col_falloff[i].rgb / 3.25) * nl * atten * base;
            }
        }
    }
    return local * ll_local_scale();
}

vec3 eval_local_lights_pbr(vec3 base, float metallic, float roughness, vec3 n, vec3 v, vec3 world_pos) {
    float a = roughness * roughness;
    vec3 f0 = mix(vec3(0.04), base, metallic);
    vec3 diff_col = base * (1.0 - metallic);
    float nv = max(dot(n, v), 1e-4);
    vec3 local = vec3(0.0);
    for (int i = 0; i < 16; i++) {
        if (i >= u_light_count) { break; }
        vec3 to_l = u_light_pos_rad[i].xyz - world_pos;
        float dist = length(to_l);
        float radius = u_light_pos_rad[i].w;
        if (dist < radius) {
            vec3 ll = to_l / max(dist, 1e-4);
            float lnl = max(dot(n, ll), 0.0);
            if (lnl > 0.0) {
                float atten = ll_light_atten(dist / radius, u_light_col_falloff[i].w);
                vec3 h = normalize(ll + v);
                float nh = max(dot(n, h), 0.0);
                float vh = max(dot(v, h), 0.0);
                vec3 f = f_schlick(f0, vh);
                vec3 spec = d_ggx(nh, a) * v_smith(nv, lnl, a) * f;
                vec3 kd = (vec3(1.0) - f) * diff_col / PI;
                local += (kd + spec) * u_light_col_falloff[i].rgb * lnl * atten;
            }
        }
    }
    return local;
}

vec3 shade_pbr_surface(vec3 base, float metallic, float roughness_in, float mat_ao, vec3 n, vec3 v, vec3 world_pos, float shadow, bool legacy_diffuse) {
    float roughness = clamp(roughness_in, 0.04, 1.0);
    float a = roughness * roughness;
    vec3 f0 = mix(vec3(0.04), base, metallic);
    vec3 diffuse_color = base * (1.0 - metallic);
    float nv = max(dot(n, v), 1e-4);
    vec3 l = normalize(u_sun_dir);
    float nl = max(dot(n, l), 0.0);

    if (is_classic_sky()) {
        LLAtmos atm = ll_atmos(world_pos - u_camera_pos);
        if (legacy_diffuse) {
            vec3 sun_amb;
            if (ll_classic_mode()) {
                vec3 sunlit = atm.sunlit * 1.35;
                vec3 irr = atm.amblit * ll_ambient_lighting(n);
                vec3 sun_c = vec3(classic_shadowed(pow(nl, 1.2), shadow));
                sun_amb = srgb_to_linear(irr * 0.9 + linear_to_srgb(sun_c) * sunlit * 0.7) * base;
            } else {
                vec3 amb_lin = srgb_to_linear(atm.amblit * ll_ambient_lighting(n));
                vec3 amb_grey = vec3(dot(amb_lin, vec3(0.2126, 0.7152, 0.0722)));
                vec3 irr = colored_sky_ambient() ? amb_lin : amb_grey;
                sun_amb = (irr + classic_shadowed(nl, shadow) * srgb_to_linear(atm.sunlit)) * base;
            }
            return sun_amb * ll_final_scale() + eval_local_lights_diffuse(base, n, world_pos);
        } else {
            vec3 diff_pbr = base * 0.96 * (1.0 - metallic);
            vec3 sunlit = atm.sunlit * 1.35;
            vec3 irr = srgb_to_linear(atm.amblit * ll_ambient_lighting(n) * 0.9);
            vec3 final_sun = vec3(0.0);
            if (nl > 0.0) {
                vec3 h = normalize(l + v);
                float nh = max(dot(n, h), 0.0);
                float vh = max(dot(v, h), 0.0);
                vec3 f = f_schlick(f0, vh);
                vec3 spec = d_ggx(nh, a) * v_smith(nv, nl, a) * f;
                vec3 diff = (vec3(1.0) - f) * diff_pbr / PI;
                vec3 sun_c = srgb_to_linear(linear_to_srgb(vec3(classic_shadowed(pow(nl, 1.2), shadow))) * sunlit * 0.7) * PI;
                final_sun = clamp(sun_c * (diff + spec) * shadow_lift(shadow), vec3(0.0), vec3(10.0));
            }
            vec3 col = srgb_to_linear(linear_to_srgb(irr * diff_pbr) + linear_to_srgb(final_sun) * 1.1);
            float up = n.z * 0.5 + 0.5;
            vec3 hemi = mix(mix(u_ground_color, u_sky_horizon, clamp(up * 2.0, 0.0, 1.0)),
                            u_sky_zenith, clamp(up * 2.0 - 1.0, 0.0, 1.0));
            vec3 r = reflect(-v, n);
            vec3 sky_env = mix(sky_color(vec3(r.x, r.y, max(r.z, -0.2))), hemi, roughness);
            col += sky_env * env_brdf(f0, roughness, nv) * mat_ao;
            return col * ll_final_scale() + eval_local_lights_pbr(base, metallic, roughness, n, v, world_pos) * ll_local_scale();
        }
    }

    // HDR PBR sky lighting
    vec3 col = vec3(0.0);
    float sh = shadow_lift(shadow);
    if (legacy_diffuse) {
        col += diffuse_color * u_sun_color * (nl * sh / 3.0);
    } else if (nl > 0.0) {
        vec3 h = normalize(l + v);
        float nh = max(dot(n, h), 0.0);
        float vh = max(dot(v, h), 0.0);
        vec3 f = f_schlick(f0, vh);
        vec3 spec = d_ggx(nh, a) * v_smith(nv, nl, a) * f;
        vec3 kd = (vec3(1.0) - f) * diffuse_color / PI;
        col += (kd + spec) * u_sun_color * nl * sh;
    }
    col += eval_local_lights_pbr(base, metallic, roughness, n, v, world_pos);

    float up = n.z * 0.5 + 0.5;
    vec3 hemi = mix(mix(u_ground_color, u_sky_horizon, clamp(up * 2.0, 0.0, 1.0)),
                    u_sky_zenith, clamp(up * 2.0 - 1.0, 0.0, 1.0));
    col += diffuse_color * hemi * mat_ao;
    if (!legacy_diffuse) {
        vec3 r = reflect(-v, n);
        vec3 env = mix(sky_color(vec3(r.x, r.y, max(r.z, -0.2))), hemi, roughness);
        float occl = (0.35 + 0.65 * sh) * (1.0 - 0.75 * roughness);
        col += env * env_brdf(f0, roughness, nv) * occl * mat_ao;
    }
    return col;
}
"#;

/// Shared vertex skinning helper (reads `u_palettes` and `u_skin_binds` RGBA32F textures).
pub const GLSL_SKINNING_VERT: &str = r#"
uniform int u_skinned;
uniform int u_palette_base;
uniform int u_skin_base;
uniform sampler2D u_palettes;
uniform sampler2D u_skin_binds;

mat4 fetch_palette(int idx) {
    int y = idx / 256;
    int x = (idx % 256) * 4;
    return mat4(
        texelFetch(u_palettes, ivec2(x + 0, y), 0),
        texelFetch(u_palettes, ivec2(x + 1, y), 0),
        texelFetch(u_palettes, ivec2(x + 2, y), 0),
        texelFetch(u_palettes, ivec2(x + 3, y), 0)
    );
}

mat4 fetch_skin_matrix(int mesh_joint) {
    int idx = u_skin_base + mesh_joint;
    int y = idx / 256;
    int x = (idx % 256) * 5;
    mat4 inv_bind = mat4(
        texelFetch(u_skin_binds, ivec2(x + 0, y), 0),
        texelFetch(u_skin_binds, ivec2(x + 1, y), 0),
        texelFetch(u_skin_binds, ivec2(x + 2, y), 0),
        texelFetch(u_skin_binds, ivec2(x + 3, y), 0)
    );
    int pal_joint = int(texelFetch(u_skin_binds, ivec2(x + 4, y), 0).x + 0.5);
    return fetch_palette(u_palette_base + pal_joint) * inv_bind;
}

mat4 compute_skin_model(mat4 base_model, vec4 joints, vec4 weights) {
    if (u_skinned == 0) {
        return base_model;
    }
    vec4 w = weights;
    float sum = w.x + w.y + w.z + w.w;
    if (sum <= 1e-4) {
        return base_model;
    }
    w /= sum;
    mat4 sm = mat4(0.0);
    if (w.x > 0.0) sm += fetch_skin_matrix(int(joints.x + 0.5)) * w.x;
    if (w.y > 0.0) sm += fetch_skin_matrix(int(joints.y + 0.5)) * w.y;
    if (w.z > 0.0) sm += fetch_skin_matrix(int(joints.z + 0.5)) * w.z;
    if (w.w > 0.0) sm += fetch_skin_matrix(int(joints.w + 0.5)) * w.w;
    return base_model * sm;
}
"#;

// =========================================================================
// 1. SKY SHADER (Full EEP atmosphere, clouds, sun/moon discs, stars)
// =========================================================================

pub const SKY_VERTEX_BODY: &str = r#"
layout(location = 0) in vec2 a_pos;
out vec2 v_ndc;
void main() {
    v_ndc = a_pos;
    gl_Position = vec4(a_pos, 0.9999, 1.0);
}
"#;

pub const SKY_FRAGMENT_BODY: &str = r#"
in vec2 v_ndc;

uniform mat4 u_inv_vp_rot;
uniform vec4 u_sky_cloud_color;  // rgb, w = cloud_scale
uniform vec4 u_sky_cloud_pd1;    // xy = pos, z = density, w = variance
uniform vec4 u_sky_cloud_pd2;    // xy = pos, z = density, w = hdr_scale
uniform vec4 u_sky_sun;          // xyz = true sun dir, w = sun_scale
uniform vec4 u_sky_moon;         // xyz = moon dir, w = moon_scale
uniform ivec4 u_sky_has_tex;     // x = cloud, y = sun, z = moon, w = unused
uniform sampler2D u_cloud_tex;
uniform sampler2D u_sun_tex;
uniform sampler2D u_moon_tex;

out vec4 f_color;

float cloud_noise(vec2 uv) {
    return texture(u_cloud_tex, uv).r;
}

vec4 sky_clouds(vec3 dir) {
    float cloud_scale = u_sky_cloud_color.w;
    if (u_sky_has_tex.x == 0 || cloud_scale < 0.001) {
        return vec4(0.0);
    }
    vec3 d = normalize(dir);
    float r = max(u_sky_misc.y, 100.0);
    vec3 local = (dome_point(d) + vec3(0.0, 0.0, u_sky_misc.x * r)) / r;
    vec2 tc0 = vec2((1.0 - local.x) * 0.5, (1.0 - local.y) * 0.5);
    tc0 = vec2(-tc0.x, tc0.y);
    tc0 = (tc0 - vec2(0.5)) / cloud_scale + vec2(0.5);
    vec3 ln = u_sky_light.xyz;
    vec2 tc1 = tc0 + vec2(ln.y * 0.0125, ln.x * 0.0125);
    vec2 tc2 = tc0 * 16.0;
    vec2 tc3 = tc1 * 16.0;

    Atmos a = atmos_eval(d, true);
    float max_y = max(u_sky_glow.w, 1.0);
    float altitude_blend = (a.rel_z < 0.0) ? 0.0 : clamp((a.rel_z + 512.0) / max_y, 0.0, 1.0);
    vec3 cloud_color = u_sky_cloud_color.rgb;
    float off_axis = 1.0 / max(1e-6, ln.z * 2.0);
    vec3 sun_c = u_sky_sunlight.rgb * exp(-a.light_atten * off_axis);
    vec3 col_sun = (sun_c * a.haze_glow) * cloud_color * a.combined_haze;
    vec3 col_amb = a.tmp_ambient * cloud_color * a.combined_haze + a.below * (vec3(1.0) - a.combined_haze);
    float cloud_shadow = u_sky_sunlight.w;
    float density = 2.0 * (cloud_shadow - 0.25);

    vec3 pd1 = u_sky_cloud_pd1.xyz;
    vec3 pd2 = u_sky_cloud_pd2.xyz;
    float variance = u_sky_cloud_pd1.w;
    vec2 dist1 = vec2(cloud_noise(tc0 / 8.0), cloud_noise((tc2 + tc0) / 16.0)) * variance * (1.0 - cloud_scale * 0.25);
    vec2 dist2 = vec2(cloud_noise((tc0 + tc2) / 4.0), cloud_noise((tc3 + tc1) / 8.0)) * variance * (1.0 - cloud_scale * 0.25);
    vec2 uv1 = tc0 + pd1.xy + dist1 * 0.2;
    vec2 uv2 = tc1 + pd1.xy;
    vec2 uv3 = tc2 + pd2.xy;
    float dv = min(1.0, (dist1.x * 2.0 + dist1.y * 2.0 + dist2.x + dist2.y) * 4.0);
    density *= 1.0 - dv * dv;
    float alpha1 = (cloud_noise(uv1) - 0.5) + (cloud_noise(uv3) - 0.5) * pd2.z;
    alpha1 = min(max(alpha1 + density, 0.0) * 10.0 * pd1.z, 1.0);
    alpha1 = 1.0 - alpha1 * alpha1;
    alpha1 = 1.0 - alpha1 * alpha1;
    alpha1 = clamp(alpha1 * altitude_blend, 0.0, 1.0);
    float alpha2 = cloud_noise(uv2) - 0.5;
    alpha2 = min(max(alpha2 + density, 0.0) * 2.5 * pd1.z, 1.0);
    alpha2 = 1.0 - alpha2;
    alpha2 = 1.0 - alpha2 * alpha2;
    vec3 color = col_sun * (1.0 - alpha2) + col_amb;
    color = clamp(color, vec3(0.0), vec3(1.0)) * 2.0;
    return vec4(color, alpha1);
}

vec4 body_disc(vec3 dir, vec3 body, float radius, float scale, sampler2D tex) {
    vec3 b = normalize(body);
    float low = 1.0 - b.z;
    vec2 half_size = vec2(1.0 + low * 0.3, 1.0 + low * 0.2) * (0.1 * radius * scale);
    float mu = dot(dir, b);
    if (mu <= 0.0) { return vec4(0.0); }
    vec3 right = cross(b, vec3(0.0, 0.0, 1.0));
    if (dot(right, right) < 1e-6) { right = vec3(1.0, 0.0, 0.0); }
    right = normalize(right);
    vec3 up = cross(right, b);
    vec3 p = dir / mu - b;
    vec2 uv = vec2(dot(p, right), -dot(p, up)) / half_size * 0.5 + vec2(0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) { return vec4(0.0); }
    return texture(tex, uv);
}

float star_hash(vec3 p) {
    p = fract(p * 0.3183099 + vec3(0.1, 0.2, 0.3));
    p *= 17.0;
    return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

vec3 procedural_stars(vec3 d, vec3 background) {
    float gain = min(smoothstep(0.0, 0.9, u_sky_misc.w / 500.0) * 8.0, 1.0);
    if (gain <= 0.001 || d.z <= 0.01) { return vec3(0.0); }
    float airmass = 1.0 / (d.z + 0.025);
    float extinction = exp(-0.3 * (airmass - 1.0));
    float glow = dot(background, vec3(0.2126, 0.7152, 0.0722)) / 0.045;
    float glow2 = glow * glow;
    float glare = 1.0 / (1.0 + glow2 * glow2);
    if (gain * extinction * glare < 0.003) { return vec3(0.0); }

    vec3 grid = d * 180.0;
    vec3 cell = floor(grid);
    vec3 f = fract(grid) - vec3(0.5);
    float h = star_hash(cell);
    if (h < 0.965) { return vec3(0.0); }
    vec3 jitter = vec3(star_hash(cell + vec3(1.0, 0.0, 0.0)), star_hash(cell + vec3(0.0, 1.0, 0.0)), star_hash(cell + vec3(0.0, 0.0, 1.0))) - vec3(0.5);
    float r2 = dot(f - jitter * 0.5, f - jitter * 0.5);
    float mag = (h - 0.965) / 0.035;
    float twinkle = 0.8 + 0.2 * sin(u_time * (2.0 + 4.0 * mag) + h * 60.0);
    float pt = exp(-r2 * 45.0) * mag * mag * twinkle * 1.4;
    vec3 tint = mix(vec3(0.75, 0.85, 1.0), vec3(1.0, 0.88, 0.72), star_hash(cell + vec3(3.1, 1.7, 2.3)));
    return tint * pt * gain * extinction * glare;
}

void main() {
    vec4 w = u_inv_vp_rot * vec4(v_ndc, 0.5, 1.0);
    vec3 d = normalize(w.xyz / max(abs(w.w), 1e-5));

    Atmos a = atmos_eval(d, false);
    vec3 c = clamp(a.color * 2.0, vec3(0.0), vec3(5.0));

    float hidden = 0.0;
    vec3 sd = normalize(u_sky_sun.xyz);
    if (u_sky_has_tex.y != 0) {
        vec4 s = body_disc(d, sd, 0.5, u_sky_sun.w, u_sun_tex);
        c = mix(c, s.rgb, s.a);
        hidden = s.a;
    }
    if (u_sky_has_tex.z != 0) {
        vec3 md = normalize(u_sky_moon.xyz);
        vec4 m = body_disc(d, md, 0.45, u_sky_moon.w, u_moon_tex);
        if (m.a > 2.0 / 255.0) {
            float fade = (md.z > 0.0) ? clamp(md.z * md.z * 4.0, 0.0, 1.0) : 1.0;
            c = mix(c, m.rgb * u_sky_misc.z, m.a * fade);
            hidden = 1.0;
        }
    }

    vec4 clouds = sky_clouds(d);
    c = mix(c, clouds.rgb, clouds.a);
    vec3 col = srgb_to_linear(c) * u_sky_ll.w;
    float cover = 1.0 - clouds.a;
    col += procedural_stars(d, col) * (1.0 - hidden) * cover;

    if (u_sky_has_tex.y == 0) {
        float mu = dot(d, sd);
        float disk = smoothstep(0.99955, 0.9997, mu) * clamp(sd.z * 10.0 + 1.0, 0.0, 1.0);
        col += u_sun_color * disk * 6.0 * cover;
    }

    if (u_camera_pos.z < u_water_height) {
        WaterFog wf = water_fog_view(d * 512.0, u_water_normal.w);
        col = col * wf.transmission + wf.color;
    }
    f_color = vec4(col, 0.0);
}
"#;

// =========================================================================
// 2. CLASSIC TERRAIN SHADER (4 detail textures + alpha ramp splatting)
// =========================================================================

pub const TERRAIN_VERTEX_BODY: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_normal;
layout(location = 2) in vec2 a_uv;

uniform mat4 u_vp;
uniform mat4 u_model;

out vec3 v_world_pos;
out vec3 v_normal;
out vec2 v_region_xy;
out float v_comp;

void main() {
    vec4 wp = u_model * vec4(a_pos, 1.0);
    gl_Position = u_vp * wp;
    v_world_pos = wp.xyz;
    v_normal = normalize(mat3(u_model) * a_normal.xyz);
    v_region_xy = a_pos.xy;
    v_comp = a_uv.x;
}
"#;

pub const TERRAIN_FRAGMENT_BODY: &str = r#"
in vec3 v_world_pos;
in vec3 v_normal;
in vec2 v_region_xy;
in float v_comp;

uniform float u_detail_scale;
uniform int u_has_detail;
uniform sampler2D u_detail0;
uniform sampler2D u_detail1;
uniform sampler2D u_detail2;
uniform sampler2D u_detail3;
uniform sampler2D u_ramp_tex;

out vec4 f_color;

float terrain_ramp(float u) {
    float uc = clamp(u, 0.0, 1.0);
    return texture(u_ramp_tex, vec2(uc, 0.5)).r;
}

vec4 terrain_weights(float c) {
    float a1 = terrain_ramp(c);
    float a2 = terrain_ramp(c - 2.0);
    float af = terrain_ramp(c - 1.0);
    return vec4(af * a1, af * (1.0 - a1), (1.0 - af) * a2, (1.0 - af) * (1.0 - a2));
}

void main() {
    vec4 w = terrain_weights(clamp(v_comp, 0.0, 3.0));
    vec3 albedo;
    if (u_has_detail == 0) {
        vec3 p0 = vec3(0.62, 0.55, 0.40);
        vec3 p1 = vec3(0.20, 0.32, 0.14);
        vec3 p2 = vec3(0.30, 0.25, 0.18);
        vec3 p3 = vec3(0.42, 0.42, 0.44);
        albedo = srgb_to_linear(p0 * w.x + p1 * w.y + p2 * w.z + p3 * w.w) * 1.6;
    } else {
        vec2 tc = v_region_xy / max(u_detail_scale, 0.1);
        vec3 t0 = texture(u_detail0, tc).rgb;
        vec3 t1 = texture(u_detail1, tc).rgb;
        vec3 t2 = texture(u_detail2, tc).rgb;
        vec3 t3 = texture(u_detail3, tc).rgb;
        albedo = srgb_to_linear(t0 * w.x + t1 * w.y + t2 * w.z + t3 * w.w);
    }

    vec3 n = normalize(v_normal);
    vec3 v = normalize(u_camera_pos - v_world_pos);
    float sh = sample_sun_shadow(v_world_pos, n);
    vec3 col = shade_pbr_surface(albedo, 0.0, 0.92, 1.0, n, v, v_world_pos, sh, true);
    col = apply_surface_fog(col, v_world_pos);
    f_color = vec4(col, 0.0);
}
"#;

// =========================================================================
// 3. PBR TERRAIN SHADER (4 shared PBR materials + triplanar + ramp/paintmap)
// =========================================================================

pub const TERRAIN_PBR_VERTEX_BODY: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_normal;
layout(location = 2) in vec2 a_uv;

uniform mat4 u_vp;
uniform mat4 u_model;

out vec3 v_world_pos;
out vec3 v_region_pos;
out vec3 v_normal;
out float v_comp;
out float v_blend_noise;

void main() {
    vec4 wp = u_model * vec4(a_pos, 1.0);
    gl_Position = u_vp * wp;
    v_world_pos = wp.xyz;
    v_region_pos = a_pos;
    v_normal = normalize(mat3(u_model) * a_normal.xyz);
    v_comp = a_uv.x;
    v_blend_noise = a_uv.y;
}
"#;

pub const TERRAIN_PBR_FRAGMENT_BODY: &str = r#"
in vec3 v_world_pos;
in vec3 v_region_pos;
in vec3 v_normal;
in float v_comp;
in float v_blend_noise;

uniform vec4 u_layer_base[4];    // linear base_color
uniform vec4 u_layer_uv[4];      // scale s, t, offset s, t
uniform vec4 u_layer_params[4];  // x = rot, y = metallic, z = roughness, w = alpha_cutoff
uniform vec4 u_layer_emissive[4];// linear emissive rgb
uniform vec2 u_paintmap_size;    // region size if paintmap active, else 0
uniform int u_has_paintmap;
uniform int u_alpha_mask;

uniform sampler2D u_layer_albedo0;
uniform sampler2D u_layer_albedo1;
uniform sampler2D u_layer_albedo2;
uniform sampler2D u_layer_albedo3;
uniform sampler2D u_ramp_tex;
uniform sampler2D u_paintmap_tex;

out vec4 f_color;

vec2 terrain_layer_uv(vec2 p, int idx) {
    vec4 st = u_layer_uv[idx];
    vec2 v = p * st.xy;
    float rot = u_layer_params[idx].x;
    float c = cos(rot);
    float s = sin(rot);
    vec2 raw_tc = vec2(c * v.x - s * v.y, s * v.x + c * v.y) + vec2(st.z, -st.w);
    return vec2(raw_tc.x, 1.0 - raw_tc.y);
}

vec2 terrain_layer_grad(vec2 dp, int idx) {
    vec4 st = u_layer_uv[idx];
    vec2 v = dp * st.xy;
    float rot = u_layer_params[idx].x;
    float c = cos(rot);
    float s = sin(rot);
    vec2 rv = vec2(c * v.x - s * v.y, s * v.x + c * v.y);
    return vec2(rv.x, -rv.y);
}

vec4 sample_layer_triplanar(int idx, vec3 p, vec3 dpdx, vec3 dpdy, vec3 n, vec3 planes) {
    vec2 uv_z = terrain_layer_uv(p.xy, idx);
    vec2 dx_z = terrain_layer_grad(dpdx.xy, idx);
    vec2 dy_z = terrain_layer_grad(dpdy.xy, idx);
    float sx = (n.x >= 0.0) ? 1.0 : -1.0;
    vec2 uv_x = terrain_layer_uv(p.yz * vec2(sx, 1.0), idx);
    vec2 dx_x = terrain_layer_grad(dpdx.yz * vec2(sx, 1.0), idx);
    vec2 dy_x = terrain_layer_grad(dpdy.yz * vec2(sx, 1.0), idx);
    float sy = (n.y >= 0.0) ? 1.0 : -1.0;
    vec2 uv_y = terrain_layer_uv(p.xz * vec2(sy, 1.0), idx);
    vec2 dx_y = terrain_layer_grad(dpdx.xz * vec2(sy, 1.0), idx);
    vec2 dy_y = terrain_layer_grad(dpdy.xz * vec2(sy, 1.0), idx);
    vec4 cz = vec4(0.0);
    vec4 cx = vec4(0.0);
    vec4 cy = vec4(0.0);
    if (idx == 0) {
        if (planes.z > 0.0) cz = textureGrad(u_layer_albedo0, uv_z, dx_z, dy_z);
        if (planes.x > 0.0) cx = textureGrad(u_layer_albedo0, uv_x, dx_x, dy_x);
        if (planes.y > 0.0) cy = textureGrad(u_layer_albedo0, uv_y, dx_y, dy_y);
    } else if (idx == 1) {
        if (planes.z > 0.0) cz = textureGrad(u_layer_albedo1, uv_z, dx_z, dy_z);
        if (planes.x > 0.0) cx = textureGrad(u_layer_albedo1, uv_x, dx_x, dy_x);
        if (planes.y > 0.0) cy = textureGrad(u_layer_albedo1, uv_y, dx_y, dy_y);
    } else if (idx == 2) {
        if (planes.z > 0.0) cz = textureGrad(u_layer_albedo2, uv_z, dx_z, dy_z);
        if (planes.x > 0.0) cx = textureGrad(u_layer_albedo2, uv_x, dx_x, dy_x);
        if (planes.y > 0.0) cy = textureGrad(u_layer_albedo2, uv_y, dx_y, dy_y);
    } else {
        if (planes.z > 0.0) cz = textureGrad(u_layer_albedo3, uv_z, dx_z, dy_z);
        if (planes.x > 0.0) cx = textureGrad(u_layer_albedo3, uv_x, dx_x, dy_x);
        if (planes.y > 0.0) cy = textureGrad(u_layer_albedo3, uv_y, dx_y, dy_y);
    }
    vec4 c = vec4(srgb_to_linear(cx.rgb), cx.a) * planes.x
           + vec4(srgb_to_linear(cy.rgb), cy.a) * planes.y
           + vec4(srgb_to_linear(cz.rgb), cz.a) * planes.z;
    return c * u_layer_base[idx];
}

void main() {
    // Precompute screen-space derivatives in uniform control flow before any
    // dynamic branching/continue inside the triplanar layer loop (Adreno GLES).
    vec3 dpdx = dFdx(v_region_pos);
    vec3 dpdy = dFdy(v_region_pos);
    vec3 n = normalize(v_normal);
    vec4 weights;
    if (u_has_paintmap != 0) {
        vec2 puv = v_region_pos.xy / max(u_paintmap_size, vec2(1.0));
        vec3 other = max(texture(u_paintmap_tex, puv).rgb, vec3(0.0));
        other /= max(1.0, dot(other, vec3(1.0)));
        weights = vec4(max(0.0, 1.0 - dot(other, vec3(1.0))), other);
    } else {
        float c = clamp(v_comp, 0.0, 3.0);
        float ny = 1.0 - v_blend_noise;
        float a = texture(u_ramp_tex, vec2(clamp(c, 0.0, 1.0), ny)).r;
        float b = texture(u_ramp_tex, vec2(clamp(c - 2.0, 0.0, 1.0), ny)).r;
        float f = texture(u_ramp_tex, vec2(clamp(c - 1.0, 0.0, 1.0), ny)).r;
        vec4 raw = max(vec4(f * a, f * (1.0 - a), (1.0 - f) * b, (1.0 - f) * (1.0 - b)) - vec4(0.1), vec4(0.0));
        weights = raw / max(dot(raw, vec4(1.0)), 1e-5);
    }

    vec3 planes = pow(abs(n), vec3(8.0));
    planes /= max(dot(planes, vec3(1.0)), 1e-5);
    planes = max(planes - vec3(0.01), vec3(0.0));
    planes /= max(dot(planes, vec3(1.0)), 1e-5);

    vec4 color = vec4(0.0);
    float metallic = 0.0;
    float roughness = 0.0;
    vec3 emissive = vec3(0.0);
    float cutoff = 0.0;
    for (int i = 0; i < 4; i++) {
        float wi = weights[i];
        if (wi <= 0.0) { continue; }
        color += sample_layer_triplanar(i, v_region_pos, dpdx, dpdy, n, planes) * wi;
        metallic += u_layer_params[i].y * wi;
        roughness += u_layer_params[i].z * wi;
        emissive += u_layer_emissive[i].rgb * wi;
        cutoff += u_layer_params[i].w * wi;
    }

    if (u_alpha_mask != 0 && color.a < cutoff) {
        discard;
    }

    vec3 v = normalize(u_camera_pos - v_world_pos);
    float sh = sample_sun_shadow(v_world_pos, n);
    vec3 col = shade_pbr_surface(color.rgb, clamp(metallic, 0.0, 1.0), clamp(roughness, 0.04, 1.0), 1.0, n, v, v_world_pos, sh, false) + emissive;
    col = apply_surface_fog(col, v_world_pos);
    f_color = vec4(col, 0.0);
}
"#;

// =========================================================================
// 4. OBJECT SHADER (PBR + Legacy Materials + Normal Maps + Skinning + Glow)
// =========================================================================

pub const OBJECT_VERTEX_BODY: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_normal;
layout(location = 2) in vec2 a_uv;
layout(location = 3) in vec4 a_joints;
layout(location = 4) in vec4 a_weights;

uniform mat4 u_vp;
uniform mat4 u_model;
uniform vec4 u_uv_st;
uniform vec4 u_mat_uv;
uniform vec4 u_spec_uv;
uniform vec4 u_emis_uv;
uniform vec4 u_uv_rots; // x = base rot, y = normal rot, z = spec/mr rot, w = emissive rot
uniform int u_flags;    // bitmask: 1=fullbright, 2=alpha_mask, 8=pbr, 32=planar, 256=legacy_mat, 512=emissive_mask

out vec3 v_world_pos;
out vec3 v_normal;
out vec3 v_tangent;
out float v_tangent_sign;
out vec2 v_uv;
out vec2 v_norm_uv;
out vec2 v_spec_uv;
out vec2 v_emis_uv;

vec2 ll_uv(vec2 st, vec4 sto, float rot) {
    float s = st.x - 0.5;
    float t = st.y - 0.5;
    float ca = cos(rot);
    float sa = sin(rot);
    float rs = s * ca + t * sa;
    float rt = -s * sa + t * ca;
    rs = rs * sto.x + sto.z + 0.5;
    rt = rt * sto.y + sto.w + 0.5;
    return vec2(rs, 1.0 - rt);
}

vec2 pbr_uv(vec2 uv, vec4 so, float r) {
    vec2 st = vec2(uv.x, 1.0 - uv.y);
    float c = cos(r);
    float sn = sin(r);
    vec2 v = st * so.xy;
    vec2 rv = vec2(c * v.x + sn * v.y, -sn * v.x + c * v.y);
    return rv + so.zw;
}

vec2 transform_uv(vec2 uv, vec4 st, float rot, bool is_pbr) {
    return is_pbr ? pbr_uv(uv, st, rot) : ll_uv(uv, st, rot);
}

void unpack_vertex_tangent(vec3 n_local, float w_snorm, out vec3 t_local, out float hand) {
    float code = round(w_snorm * 127.0);
    if (abs(code) < 0.5) {
        t_local = vec3(0.0);
        hand = 1.0;
        return;
    }
    float s = (n_local.z >= 0.0) ? 1.0 : -1.0;
    float a = -1.0 / (s + n_local.z);
    float b = n_local.x * n_local.y * a;
    vec3 b1 = vec3(1.0 + s * n_local.x * n_local.x * a, s * b, -s * n_local.x);
    vec3 b2 = vec3(b, s + n_local.y * n_local.y * a, -n_local.y);
    float angle = (abs(code) - 1.0) * (6.28318530718 / 127.0);
    t_local = b1 * cos(angle) + b2 * sin(angle);
    hand = (code < 0.0) ? -1.0 : 1.0;
}

void main() {
    mat4 world_m = compute_skin_model(u_model, a_joints, a_weights);
    vec4 wp = world_m * vec4(a_pos, 1.0);
    gl_Position = u_vp * wp;
    v_world_pos = wp.xyz;

    vec3 n_local = normalize(a_normal.xyz + vec3(0.0, 0.0, 1e-6));
    mat3 nm = mat3(world_m);
    v_normal = normalize(nm * n_local);

    vec3 t_local;
    float hand;
    unpack_vertex_tangent(n_local, a_normal.w, t_local, hand);
    v_tangent = (dot(t_local, t_local) > 0.1) ? normalize(nm * t_local) : vec3(0.0);
    v_tangent_sign = hand;

    vec2 base_uv = a_uv;
    bool is_planar = (u_flags & 32) != 0;
    if (is_planar) {
        // Approximate planar projection along dominant local normal axis
        vec3 an = abs(n_local);
        vec3 scaled_p = vec3(length(u_model[0].xyz), length(u_model[1].xyz), length(u_model[2].xyz)) * a_pos;
        if (an.z >= an.x && an.z >= an.y) {
            base_uv = scaled_p.xy * 0.5 + vec2(0.5);
        } else if (an.x >= an.y) {
            base_uv = scaled_p.yz * 0.5 + vec2(0.5);
        } else {
            base_uv = scaled_p.xz * 0.5 + vec2(0.5);
        }
    }

    bool is_pbr = (u_flags & 8) != 0;
    v_uv = transform_uv(base_uv, u_uv_st, u_uv_rots.x, is_pbr);
    v_norm_uv = transform_uv(base_uv, u_mat_uv, u_uv_rots.y, is_pbr);
    v_spec_uv = transform_uv(base_uv, u_spec_uv, u_uv_rots.z, is_pbr);
    v_emis_uv = transform_uv(base_uv, u_emis_uv, u_uv_rots.w, is_pbr);
}
"#;

pub const OBJECT_FRAGMENT_BODY: &str = r#"
in vec3 v_world_pos;
in vec3 v_normal;
in vec3 v_tangent;
in float v_tangent_sign;
in vec2 v_uv;
in vec2 v_norm_uv;
in vec2 v_spec_uv;
in vec2 v_emis_uv;

uniform vec4 u_base_color;   // linear rgb, a
uniform vec4 u_emissive;     // linear emissive rgb, a = glow
uniform vec4 u_pbr_params;   // x = alpha_cutoff, y = metallic, z = roughness, w = is_hud (0/1)
uniform vec4 u_legacy_spec;  // rgb = linear spec_color, a = glossiness (0..1)
uniform vec2 u_legacy_extra; // x = env_intensity (0..1), y = has_normal_map (0/1)
uniform int u_flags;         // 1=fullbright, 2=alpha_mask, 8=pbr, 256=legacy_mat, 512=emissive_mask

uniform sampler2D u_tex_base;
uniform sampler2D u_tex_normal;
uniform sampler2D u_tex_mr;
uniform sampler2D u_tex_emissive;

out vec4 f_color;

vec3 perturb_normal(
    vec3 n,
    vec3 dp1,
    vec3 dp2,
    vec2 duv1,
    vec2 duv2,
    vec3 vt,
    float vt_sign,
    vec3 map_rgb
) {
    vec3 mv = map_rgb * 2.0 - vec3(1.0);
    if (dot(vt, vt) > 0.1) {
        float f = gl_FrontFacing ? 1.0 : -1.0;
        vec3 vn = n * f;
        vec3 rv = normalize(mv.x * vt + mv.y * (vt_sign * cross(vn, vt)) + mv.z * vn) * f;
        return (dot(rv, rv) > 0.5) ? rv : n;
    }
    vec3 dp2perp = cross(dp2, n);
    vec3 dp1perp = cross(n, dp1);
    vec3 t = dp2perp * duv1.x + dp1perp * duv2.x;
    vec3 b = dp2perp * duv1.y + dp1perp * duv2.y;
    float invmax = inversesqrt(max(dot(t, t), dot(b, b)) + 1e-12);
    float sgn = (dot(dp1, dp2perp) < 0.0) ? -1.0 : 1.0;
    mat3 tbn = mat3(t * invmax * sgn, b * invmax * sgn, n);
    mv.y = -mv.y;
    vec3 rv = normalize(tbn * mv);
    return (dot(rv, rv) > 0.5) ? rv : n;
}

void main() {
    // Compute derivatives in uniform control flow before any per-fragment discard/return.
    vec3 dp1 = vec3(0.0);
    vec3 dp2 = vec3(0.0);
    vec2 duv1 = vec2(0.0);
    vec2 duv2 = vec2(0.0);
    if (u_legacy_extra.y > 0.5) {
        dp1 = dFdx(v_world_pos);
        dp2 = dFdy(v_world_pos);
        duv1 = dFdx(v_norm_uv);
        duv2 = dFdy(v_norm_uv);
    }
    vec4 tex = texture(u_tex_base, v_uv);
    vec3 tex_lin = srgb_to_linear(tex.rgb);
    bool is_emissive_mask = (u_flags & 512) != 0;
    float alpha = is_emissive_mask ? u_base_color.a : (tex.a * u_base_color.a);
    if (u_pbr_params.x > 0.0 && alpha < u_pbr_params.x) {
        discard;
    }

    vec3 albedo = tex_lin * u_base_color.rgb;
    float glow = clamp(u_emissive.a, 0.0, 1.0);

    // HUD pass: unlit sRGB output directly to swapchain
    if (u_pbr_params.w > 0.5) {
        vec3 hud_col = albedo + u_emissive.rgb;
        f_color = vec4(linear_to_srgb(clamp(hud_col, vec3(0.0), vec3(1.0))), alpha);
        return;
    }

    bool is_blend = (u_flags & 4) != 0;
    bool is_fullbright = (u_flags & 1) != 0;
    if (is_fullbright) {
        vec3 col = apply_surface_fog(albedo + u_emissive.rgb, v_world_pos);
        f_color = vec4(col, is_blend ? alpha : glow);
        return;
    }

    vec3 n = normalize(v_normal);
    if (!gl_FrontFacing) {
        n = -n;
    }
    if (u_legacy_extra.y > 0.5) {
        vec3 nmap = texture(u_tex_normal, v_norm_uv).rgb;
        n = perturb_normal(n, dp1, dp2, duv1, duv2, v_tangent, v_tangent_sign, nmap);
    }

    vec3 v = normalize(u_camera_pos - v_world_pos);
    float sh = sample_sun_shadow(v_world_pos, n);
    bool is_pbr = (u_flags & 8) != 0;
    bool is_legacy_mat = (u_flags & 256) != 0;

    vec3 col;
    if (is_pbr) {
        vec3 orm = texture(u_tex_mr, v_spec_uv).rgb;
        float mat_ao = (u_sky_ll.z > 0.5) ? orm.r : 1.0;
        float rough = clamp(orm.g * u_pbr_params.z, 0.04, 1.0);
        float metal = clamp(orm.b * u_pbr_params.y, 0.0, 1.0);
        vec3 emis = srgb_to_linear(texture(u_tex_emissive, v_emis_uv).rgb) * u_emissive.rgb;
        col = shade_pbr_surface(albedo, metal, rough, mat_ao, n, v, v_world_pos, sh, false) + emis;
    } else if (is_legacy_mat) {
        vec4 spec_tex = texture(u_tex_mr, v_spec_uv);
        vec3 spec_col = srgb_to_linear(spec_tex.rgb) * u_legacy_spec.rgb;
        float gloss = clamp(u_legacy_spec.a * texture(u_tex_normal, v_norm_uv).a, 0.01, 1.0);
        float rough = clamp(1.0 - gloss * 0.85, 0.06, 0.95);
        col = shade_pbr_surface(albedo, 0.0, rough, 1.0, n, v, v_world_pos, sh, true);
        // Blinn-Phong sun specular + env reflection
        vec3 l = normalize(u_sun_dir);
        float nl = max(dot(n, l), 0.0);
        if (nl > 0.0) {
            vec3 h = normalize(l + v);
            float nh = max(dot(n, h), 0.0);
            float shininess = mix(4.0, 256.0, gloss * gloss);
            col += spec_col * u_sun_color * pow(nh, shininess) * shadow_lift(sh) * 0.6;
        }
        float env_amt = u_legacy_extra.x * spec_tex.a;
        if (env_amt > 0.005) {
            vec3 r = reflect(-v, n);
            col = mix(col, sky_color(vec3(r.x, r.y, max(r.z, -0.2))) * spec_col, clamp(env_amt * 0.65, 0.0, 0.85));
        }
        col += u_emissive.rgb;
    } else {
        col = shade_pbr_surface(albedo, 0.0, 0.85, 1.0, n, v, v_world_pos, sh, true) + u_emissive.rgb;
    }

    if (is_emissive_mask) {
        col = mix(col, albedo, tex.a);
    }

    col = apply_surface_fog(col, v_world_pos);
    // For opaque/mask draws (where blending is disabled), store glow in alpha for the bloom pass.
    // For alpha-blended draws, output true alpha so GL_BLEND composites cleanly.
    f_color = vec4(col, is_blend ? alpha : glow);
}
"#;

// =========================================================================
// 5. WATER SHADER (Depth-based transparency/refraction, waves, Fresnel, glint)
// =========================================================================

pub const WATER_VERTEX_BODY: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_normal;
layout(location = 2) in vec2 a_uv;

uniform mat4 u_vp;
uniform mat4 u_model;

out vec3 v_world_pos;
out float v_level;

void main() {
    vec4 wp = u_model * vec4(a_pos, 1.0);
    gl_Position = u_vp * wp;
    v_world_pos = wp.xyz;
    v_level = wp.z;
}
"#;

pub const WATER_FRAGMENT_BODY: &str = r#"
in vec3 v_world_pos;
in float v_level;

uniform mat4 u_inv_vp;
uniform vec2 u_inv_screen;
uniform vec4 u_water_waves;   // wave1 xy, wave2 xy
uniform int u_has_water_normal;
uniform sampler2D u_scene_color;
uniform sampler2D u_scene_depth;
uniform sampler2D u_water_normal_tex;

out vec4 f_color;

vec3 analytic_wave(vec2 p, float t) {
    vec2 g = vec2(0.0);
    vec2 d0 = vec2(0.8, 0.6);   float ph0 = dot(d0, p) * 0.35 + t * 0.9; g += d0 * cos(ph0) * 0.35 * 0.12;
    vec2 d1 = vec2(-0.6, 0.8);  float ph1 = dot(d1, p) * 0.60 + t * 1.3; g += d1 * cos(ph1) * 0.60 * 0.07;
    vec2 d2 = vec2(0.3, -0.95); float ph2 = dot(d2, p) * 1.30 + t * 1.9; g += d2 * cos(ph2) * 1.30 * 0.035;
    vec2 d3 = vec2(-0.9, -0.35);float ph3 = dot(d3, p) * 2.10 + t * 2.6; g += d3 * cos(ph3) * 2.10 * 0.02;
    return normalize(vec3(-g.x, -g.y, 1.0));
}

vec3 sample_water_normal(vec2 p) {
    if (u_has_water_normal == 0) {
        return analytic_wave(p, u_time);
    }
    vec2 w1 = u_water_waves.xy;
    vec2 w2 = u_water_waves.zw;
    vec2 sc = max(u_water_normal.xy, vec2(0.25));
    vec2 uv1 = p * (0.04 / sc.x) + w1 * (u_time * 0.04);
    vec2 uv2 = p * (0.09 / sc.y) + w2 * (u_time * 0.06);
    vec3 n1 = texture(u_water_normal_tex, uv1).rgb * 2.0 - vec3(1.0);
    vec3 n2 = texture(u_water_normal_tex, uv2).rgb * 2.0 - vec3(1.0);
    vec3 n = vec3((n1.xy + n2.xy) * 0.45, max(u_water_normal.z * 0.5, 0.8));
    return normalize(n);
}

vec3 world_from_gl_depth(vec2 uv, float raw_depth) {
    // OpenGL stores ndc_z in [0,1] via 0.5*ndc_z + 0.5; Aurora's reverse-Z
    // projection maps near=1.0 -> depth=1.0, far=0.0 -> depth=0.5.
    float ndc_z = raw_depth * 2.0 - 1.0;
    vec4 clip = vec4(uv * 2.0 - vec2(1.0), ndc_z, 1.0);
    vec4 wp = u_inv_vp * clip;
    return wp.xyz / max(abs(wp.w), 1e-5);
}

void main() {
    vec2 uv = clamp(gl_FragCoord.xy * u_inv_screen, vec2(0.001), vec2(0.999));
    vec3 rel = v_world_pos - u_camera_pos;
    float surf_dist = length(rel);
    vec3 view_vec = rel / max(surf_dist, 1e-4);
    vec3 vv = -view_vec;

    vec3 n = sample_water_normal(v_world_pos.xy);
    // Soften wave normals with distance to avoid shimmering at the horizon
    float dist_fade = clamp(1.0 - surf_dist / 180.0, 0.15, 1.0);
    n = normalize(mix(vec3(0.0, 0.0, 1.0), n, dist_fade));
    if (u_camera_pos.z < v_level) {
        n = -n;
    }

    // Reconstruct underwater geometry depth & color
    float d0 = texture(u_scene_depth, uv).r;
    float refr_dist = surf_dist + 40.0;
    bool has_bed = (d0 > 0.50002);
    if (has_bed) {
        vec3 bed_pos = world_from_gl_depth(uv, d0);
        refr_dist = distance(bed_pos, u_camera_pos);
    }
    float water_path = max(refr_dist - surf_dist, 0.0);
    float shore_fade = clamp(water_path / 4.0, 0.0, 1.0);

    // Refracted UV with foreground occlusion rejection
    vec2 distort_uv = clamp(uv + n.xy * min(water_path * 0.014, 0.06) / max(surf_dist * 0.08, 1.0), vec2(0.001), vec2(0.999));
    distort_uv = mix(uv, distort_uv, shore_fade);
    float d1 = texture(u_scene_depth, distort_uv).r;
    vec3 ref_pos = u_camera_pos + view_vec * (surf_dist + 60.0);
    if (d1 > 0.50002) {
        ref_pos = world_from_gl_depth(distort_uv, d1);
        if (distance(ref_pos, u_camera_pos) < surf_dist - 0.05) {
            distort_uv = uv;
            d1 = d0;
            ref_pos = has_bed ? world_from_gl_depth(uv, d0) : (u_camera_pos + view_vec * (surf_dist + 60.0));
        }
    }

    vec3 fb = texture(u_scene_color, distort_uv).rgb;
    if (d1 <= 0.50002) {
        // Void / sky behind water: apply full water fog absorption
        WaterFog wf = water_fog_view(ref_pos - u_camera_pos, u_water_fog.w);
        fb = fb * wf.transmission + wf.color;
    } else if (u_camera_pos.z >= v_level) {
        // Subtle depth absorption tint over already-fogged seabed for extra clarity near shore
        WaterFog seg = water_fog_segment(ref_pos - v_world_pos, u_water_fog.w * 0.35, 0.0, max(v_level - ref_pos.z, 0.0));
        fb = fb * mix(vec3(1.0), seg.transmission, 0.35) + seg.color * 0.35;
    }

    // Sky reflection + Fresnel
    vec3 r = reflect(view_vec, normalize(mix(vec3(0.0, 0.0, 1.0), n, 0.65)));
    vec3 radiance = sky_color(vec3(r.x, r.y, abs(r.z)));
    float cos_i = clamp(dot(n, vv), 0.0, 1.0);
    float fresnel = clamp(u_water_params.z * 0.12 + u_water_params.y * pow(1.0 - cos_i, 4.0), 0.02, 0.92);
    // Keep shallow shoreline transparent
    float reflectance = fresnel * mix(0.15, 1.0, shore_fade);

    // Sun glint (GGX)
    vec3 l = normalize(u_sun_dir);
    vec3 h = normalize(l + vv);
    float nh = max(dot(n, h), 0.0);
    float nl = max(dot(n, l), 0.0);
    float nv = max(dot(n, vv), 0.001);
    float rough = clamp(u_water_params.w, 0.03, 0.35);
    float a = rough * rough;
    float sh = sample_sun_shadow(v_world_pos, vec3(0.0, 0.0, 1.0));
    vec3 glint = u_sun_color * (d_ggx(nh, a) * v_smith(nv, nl, a) * nl * 0.35) * shadow_lift(sh);
    glint = clamp(glint, vec3(0.0), vec3(4.0));

    vec3 color = mix(fb, radiance, reflectance) + glint * shore_fade;
    if (u_camera_pos.z < v_level) {
        WaterFog wf = water_fog_view(rel, u_water_normal.w);
        color = color * wf.transmission + wf.color;
    } else {
        color = ll_haze(color, ll_atmos(rel));
    }

    f_color = vec4(color, 0.0);
}
"#;

// =========================================================================
// 6. PARTICLE SHADER (Billboards, axis-aligned, ribbons)
// =========================================================================

pub const PARTICLE_VERTEX_BODY: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec4 a_color;
layout(location = 3) in float a_glow;

uniform mat4 u_vp;

out vec2 v_uv;
out vec4 v_color;
out float v_glow;

void main() {
    gl_Position = u_vp * vec4(a_pos, 1.0);
    v_uv = a_uv;
    v_color = a_color;
    v_glow = a_glow;
}
"#;

pub const PARTICLE_FRAGMENT_BODY: &str = r#"
in vec2 v_uv;
in vec4 v_color;
in float v_glow;

uniform sampler2D u_tex;

out vec4 f_color;

vec3 srgb_to_linear_p(vec3 c) {
    vec3 cl = max(c, vec3(0.0));
    vec3 lo = cl / 12.92;
    vec3 hi = pow((cl + vec3(0.055)) / 1.055, vec3(2.4));
    return mix(hi, lo, vec3(lessThanEqual(cl, vec3(0.04045))));
}

void main() {
    vec4 t = texture(u_tex, v_uv);
    vec3 col = srgb_to_linear_p(t.rgb) * srgb_to_linear_p(v_color.rgb);
    float a = t.a * v_color.a;
    if (a < 0.004) { discard; }
    // Slightly boost glowing particles so they bloom in HDR
    col *= (1.0 + v_glow * 1.5);
    f_color = vec4(col, a);
}
"#;

// =========================================================================
// 7. SHADOW DEPTH PASS SHADER
// =========================================================================

pub const SHADOW_VERTEX_BODY: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_normal;
layout(location = 2) in vec2 a_uv;
layout(location = 3) in vec4 a_joints;
layout(location = 4) in vec4 a_weights;

uniform mat4 u_shadow_vp;
uniform mat4 u_model;
uniform vec4 u_uv_st;
uniform float u_rot;
uniform int u_is_pbr;

out vec2 v_uv;

void main() {
    mat4 world_m = compute_skin_model(u_model, a_joints, a_weights);
    vec4 wp = world_m * vec4(a_pos, 1.0);
    gl_Position = u_shadow_vp * wp;
    if (u_is_pbr != 0) {
        vec2 st = vec2(a_uv.x, 1.0 - a_uv.y) * u_uv_st.xy;
        float c = cos(u_rot); float sn = sin(u_rot);
        v_uv = vec2(c * st.x + sn * st.y, -sn * st.x + c * st.y) + u_uv_st.zw;
    } else {
        float s = a_uv.x - 0.5;
        float t = a_uv.y - 0.5;
        float ca = cos(u_rot); float sa = sin(u_rot);
        float rs = (s * ca + t * sa) * u_uv_st.x + u_uv_st.z + 0.5;
        float rt = (-s * sa + t * ca) * u_uv_st.y + u_uv_st.w + 0.5;
        v_uv = vec2(rs, 1.0 - rt);
    }
}
"#;

pub const SHADOW_FRAGMENT_BODY: &str = r#"
in vec2 v_uv;
uniform float u_alpha_cutoff;
uniform float u_base_alpha;
uniform sampler2D u_tex;

void main() {
    if (u_alpha_cutoff > 0.0) {
        float a = texture(u_tex, v_uv).a * u_base_alpha;
        if (a < u_alpha_cutoff) { discard; }
    }
}
"#;

// =========================================================================
// 8. BLOOM & POST-PROCESSING SHADERS
// =========================================================================

pub const POST_VERTEX_BODY: &str = r#"
layout(location = 0) in vec2 a_pos;
out vec2 v_uv;
void main() {
    v_uv = a_pos * 0.5 + vec2(0.5);
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
"#;

pub const BLOOM_EXTRACT_FRAGMENT_BODY: &str = r#"
in vec2 v_uv;
uniform sampler2D u_scene_tex;
uniform float u_exposure;
uniform float u_bloom_strength;
uniform float u_glow_enabled;

out vec4 f_color;

void main() {
    vec4 px = texture(u_scene_tex, v_uv);
    vec3 c = max(px.rgb, vec3(0.0));
    vec3 out_c = vec3(0.0);
    // Glow accumulated in scene alpha
    if (u_glow_enabled > 0.5 && px.a > 0.002) {
        out_c += c * clamp(px.a, 0.0, 1.0) * 1.4;
    }
    // HDR bright-pass extraction
    if (u_bloom_strength > 0.001) {
        float b = max(c.r, max(c.g, c.b)) * u_exposure;
        float thresh = 1.05;
        float knee = 0.45;
        float soft = clamp(b - thresh + knee, 0.0, 2.0 * knee);
        soft = soft * soft / (4.0 * knee);
        float contrib = max(soft, b - thresh) / max(b, 1e-4);
        out_c += min(c, vec3(12.0)) * contrib * u_bloom_strength;
    }
    f_color = vec4(out_c, 1.0);
}
"#;

pub const BLOOM_BLUR_FRAGMENT_BODY: &str = r#"
in vec2 v_uv;
uniform sampler2D u_src_tex;
uniform vec2 u_dir; // (1/w, 0) or (0, 1/h)

out vec4 f_color;

void main() {
    vec3 acc = texture(u_src_tex, v_uv).rgb * 0.227027;
    acc += (texture(u_src_tex, v_uv + u_dir * 1.384615).rgb + texture(u_src_tex, v_uv - u_dir * 1.384615).rgb) * 0.316216;
    acc += (texture(u_src_tex, v_uv + u_dir * 3.230769).rgb + texture(u_src_tex, v_uv - u_dir * 3.230769).rgb) * 0.070270;
    f_color = vec4(acc, 1.0);
}
"#;

pub const POST_FRAGMENT_BODY: &str = r#"
in vec2 v_uv;
uniform sampler2D u_scene_tex;
uniform sampler2D u_bloom_tex;
uniform float u_exposure;
uniform float u_tonemapper;  // 0 = Khronos PBR Neutral, 2 = none (classic sky)
uniform float u_tonemap_mix; // RenderTonemapMix
uniform float u_legacy_gamma;
uniform float u_has_bloom;

out vec4 f_color;

vec3 neutral_tonemap(vec3 color_in) {
    float start = 0.76;
    float desat = 0.15;
    float x = min(color_in.r, min(color_in.g, color_in.b));
    float offset = (x < 0.08) ? (x - 6.25 * x * x) : 0.04;
    vec3 color = color_in - vec3(offset);
    float peak = max(color.r, max(color.g, color.b));
    if (peak < start) {
        return max(color, vec3(0.0));
    }
    float d = 1.0 - start;
    float new_peak = 1.0 - d * d / (peak + d - start);
    color *= (new_peak / peak);
    float g = 1.0 - 1.0 / (desat * (peak - new_peak) + 1.0);
    return mix(color, vec3(new_peak), g);
}

vec3 linear_to_srgb_post(vec3 c) {
    vec3 cl = clamp(c, vec3(0.0), vec3(1.0));
    vec3 lo = cl * 12.92;
    vec3 hi = 1.055 * pow(cl, vec3(1.0 / 2.4)) - vec3(0.055);
    return mix(hi, lo, vec3(lessThanEqual(cl, vec3(0.0031308))));
}

void main() {
    vec4 scene_px = texture(u_scene_tex, v_uv);
    vec3 lit = max(scene_px.rgb, vec3(0.0));
    if (u_has_bloom > 0.5) {
        lit += texture(u_bloom_tex, v_uv).rgb * 0.75;
    }
    vec3 e = lit * u_exposure;
    vec3 m;
    if (u_tonemapper > 1.5) {
        m = e;
    } else {
        m = mix(e, neutral_tonemap(e), u_tonemap_mix);
    }
    vec3 srgb = linear_to_srgb_post(m);
    if (abs(u_legacy_gamma - 1.0) > 1e-4) {
        srgb = vec3(1.0) - pow(max(vec3(1.0) - srgb, vec3(0.0)), vec3(u_legacy_gamma));
    }
    f_color = vec4(clamp(srgb, vec3(0.0), vec3(1.0)), scene_px.a);
}
"#;
