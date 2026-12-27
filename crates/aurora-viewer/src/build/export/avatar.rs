// Original copyright notices of the code this file ports or follows, from the
// Second Life viewer and Firestorm sources (indra/):
//   llappearance/llavatarappearance.cpp, llappearance/llpolymesh.cpp,
//   llappearance/llpolymorph.cpp, newview/llvoavatar.cpp
//     Copyright (C) 2010-2014, Linden Research, Inc.
//     originally LGPL 2.1 only
//   newview/llmeshrepository.cpp, newview/llmeshrepository.h
//     Copyright (C) 2010-2014, Linden Research, Inc.
//     originally LGPL 2.1 only
//   newview/character/avatar_lad.xml
//     Copyright (C) Linden Research, Inc. and The Phoenix Firestorm Project, Inc.
//     originally the sources' LICENSE (LGPL 2.1)
// Firestorm's changes to these sources: Copyright (C) The Phoenix Firestorm
// Project, Inc. Translated to Rust and modified by the Aurora Viewer
// contributors from October 2026 on (dates in the Git history). LGPL 2.1 code
// is distributed here under GPL-3.0-or-later.
// See NOTICE.md.

//! Posed avatar and worn-attachment geometry for 3D export (Collada, OBJ,
//! STL, 3MF): system `.llm` body parts with shape morphs and CPU skinning,
//! plus worn rigged meshes skinned into the avatar's (or animesh's) current
//! pose.

use super::model::{SourceFace, SourcePrim};
use crate::scene::Scene;
use crate::scene::anim::Rig;
use crate::scene::avatar::{self, AvatarLibrary};
use crate::scene::default_motions;
use crate::scene::meshes::MeshView;
use crate::scene::morph;
use crate::world::World;
use crate::world::objects::ObjKey;
use aurora_assets::SkinInfo;
use aurora_assets::mesh::decode_mesh_lod;
use aurora_prim::te::TextureFace;
use aurora_render::SkinVertex;
use glam::{Mat4, Quat, Vec3};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

/// Posed system-avatar data captured on the frame thread, morphed and skinned
/// on the export worker.
pub struct AvatarBodyInput {
    pub lib: Arc<AvatarLibrary>,
    pub position: Vec3,
    pub rotation: Quat,
    pub visual_params: Vec<u8>,
    /// `world.avatar_poses[avatar]`: `W[j] * default_world_inv[j]`.
    pub poses: Vec<Mat4>,
    /// Visible `(part_index, bake_texture)` pairs.
    pub visible_parts: Vec<(usize, Option<Uuid>)>,
}

/// A rigged mesh attachment captured on the frame thread, skinned on the
/// export worker.
pub struct RiggedMeshInput {
    pub view: MeshView,
    pub skin: Arc<SkinInfo>,
    pub rig: Arc<Rig>,
    /// Skeleton owner's root transform (pelvis-subtracted model matrix,
    /// matching `avatar_model` in `sync_avatar` / `SKELETON_ANCHOR`).
    pub root_position: Vec3,
    pub root_rotation: Quat,
    /// Posed world matrices `W[j]` in skeleton space from `Scene::palettes`.
    pub world_matrices: Vec<Mat4>,
    pub faces: Vec<TextureFace>,
}

/// Collect all non-HUD attachment prims of `avatar_key` in traversal order.
pub fn attachment_prims(world: &World, scene: &Scene, avatar_key: ObjKey) -> Vec<ObjKey> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let roots: Vec<ObjKey> = world
        .objects
        .children_of(&avatar_key)
        .iter()
        .copied()
        .filter_map(|i| {
            let o = world.objects.get(i)?;
            if o.is_avatar() || o.state == 0 {
                return None;
            }
            let hud = scene
                .avatar_lib
                .attach_points
                .get(&o.attachment_point())
                .is_some_and(|ap| ap.hud);
            (!hud).then_some(o.key)
        })
        .collect();
    // Walk each attachment root and its child prims iteratively.
    let mut stack: Vec<ObjKey> = roots.into_iter().rev().collect();
    while let Some(key) = stack.pop() {
        if !seen.insert(key) {
            continue;
        }
        let Some(idx) = world.objects.index_of(&key) else {
            continue;
        };
        let Some(o) = world.objects.get(idx) else {
            continue;
        };
        if o.is_avatar() {
            continue;
        }
        out.push(key);
        for &child_idx in world.objects.children_of(&key).iter().rev() {
            if let Some(child) = world.objects.get(child_idx) {
                stack.push(child.key);
            }
        }
    }
    out
}

/// Capture visible system-avatar parts and current pose on the frame thread.
pub fn capture_body(world: &World, scene: &mut Scene, avatar_key: ObjKey, now: std::time::Instant) -> Option<AvatarBodyInput> {
    let idx = world.objects.index_of(&avatar_key)?;
    let o = world.objects.get(idx)?;
    if !o.is_avatar() {
        return None;
    }
    let (position, rotation, _) = Scene::object_transform(world, idx, now, 0)?;
    let lib = scene.avatar_lib.clone();
    let bom_mask = scene.bom_mask(world, idx);
    let mut visible_parts = Vec::new();
    for (pi, part) in lib.parts.iter().enumerate() {
        if !world.rlva_body_part_visible(o.full_id == world.agent_id, part.name) {
            continue;
        }
        let tex = world.worn_bake_texture(idx, part.bake_te);
        let hidden = match tex {
            Some(t) => t == avatar::IMG_INVISIBLE || (part.name == "skirt" && t == avatar::IMG_DEFAULT_AVATAR),
            None => part.name == "skirt",
        };
        if hidden || bom_mask & (1u64 << part.bake_te.min(63)) != 0 {
            continue;
        }
        visible_parts.push((pi, tex));
    }
    Some(AvatarBodyInput {
        lib,
        position,
        rotation,
        visual_params: world.visual_params(&o.full_id).unwrap_or(&[]).to_vec(),
        poses: world.avatar_poses.get(&o.full_id).cloned().unwrap_or_default(),
        visible_parts,
    })
}

/// Capture posed world matrices and root frame for a rigged mesh prim.
pub fn capture_rigged_mesh(
    world: &World,
    scene: &mut Scene,
    key: ObjKey,
    view: MeshView,
    skin: Arc<SkinInfo>,
    faces: Vec<TextureFace>,
    now: std::time::Instant,
) -> Option<RiggedMeshInput> {
    let idx = world.objects.index_of(&key)?;
    let (owner_id, owner_idx) = Scene::skeleton_owner(world, idx)?;
    let (owner_pos, owner_rot, _) = Scene::object_transform(world, owner_idx, now, 0)?;
    let rig = scene.avatar_lib.rig.clone();
    let owner_is_avatar = world.objects.get(owner_idx).is_some_and(|o| o.is_avatar());
    let (root_position, root_rotation) = if owner_is_avatar {
        (owner_pos - owner_rot * scene.avatar_lib.pelvis, owner_rot)
    } else {
        (owner_pos, owner_rot)
    };
    let world_matrices = scene.posed_world_matrices(owner_id);
    Some(RiggedMeshInput {
        view,
        skin,
        rig,
        root_position,
        root_rotation,
        world_matrices,
        faces,
    })
}

/// Generate morphed, CPU-skinned `SourcePrim`s for the visible system avatar parts.
pub fn generate_body(input: AvatarBodyInput) -> Vec<SourcePrim> {
    if input.visible_parts.is_empty() {
        return Vec::new();
    }
    let mut weights: Option<HashMap<i32, f32>> = None;
    let root_pos = input.position - input.rotation * input.lib.pelvis;
    let mut out = Vec::with_capacity(input.visible_parts.len());
    for (pi, bake_tex) in input.visible_parts {
        let Some(part) = input.lib.parts.get(pi) else {
            continue;
        };
        let w = weights.get_or_insert_with(|| {
            let mut w = input.lib.shape_params.effective_weights(&input.visual_params);
            w.insert(default_motions::RELAXED_HANDS, 1.0);
            w
        });
        let part_weights =
            morph::part_weights(part, w).map_or_else(|| vec![0.0; part.morphs.len()], |(pw, _)| pw);
        let (geom, ..) = morph::morphed(part, &part_weights);
        let skin = geom.skin.as_deref();
        let mut positions = Vec::with_capacity(geom.vertices.len());
        let mut normals = Vec::with_capacity(geom.vertices.len());
        let mut uvs = Vec::with_capacity(geom.vertices.len());
        for (vi, v) in geom.vertices.iter().enumerate() {
            let p = Vec3::from(v.pos);
            let n = Vec3::new(f32::from(v.normal[0]), f32::from(v.normal[1]), f32::from(v.normal[2]))
                .normalize_or(Vec3::Z);
            let (sp, sn) = match skin.and_then(|s| s.get(vi)) {
                Some(sv) if !input.poses.is_empty() => skin_vertex_system(p, n, sv, &input.poses),
                _ => (p, n.normalize_or(Vec3::Z)),
            };
            positions.push(sp.to_array());
            normals.push(sn.to_array());
            uvs.push(v.uv);
        }
        let face = SourceFace {
            positions,
            normals,
            uvs,
            indices: geom.indices.into_iter().map(u32::from).collect(),
            te: TextureFace {
                texture: bake_tex.unwrap_or(avatar::IMG_DEFAULT_AVATAR),
                color: [1.0; 4],
                ..Default::default()
            },
        };
        out.push(SourcePrim {
            position: root_pos,
            rotation: input.rotation,
            scale: Vec3::ONE,
            faces: vec![face],
        });
    }
    out
}

/// Generate a CPU-skinned `SourcePrim` for a rigged mesh attachment.
pub fn generate_rigged_mesh(input: &RiggedMeshInput) -> SourcePrim {
    let te = |i: usize| input.faces.get(i).copied().unwrap_or_default();
    let joint_matrices: Vec<Mat4> = input
        .skin
        .joint_names
        .iter()
        .zip(&input.skin.inverse_bind)
        .map(|(name, ib)| {
            let (rig_joint, ib) = input.rig.skin_bind(name, *ib);
            let world = input.world_matrices.get(rig_joint).copied().unwrap_or(Mat4::IDENTITY);
            world * ib
        })
        .collect();
    let faces = match input.view.lod_section(3).map(decode_mesh_lod) {
        Some(Ok(mesh_faces)) => mesh_faces
            .into_iter()
            .enumerate()
            .map(|(fi, f)| {
                let count = f.positions.len();
                let mut positions = Vec::with_capacity(count);
                let mut normals = Vec::with_capacity(count);
                let has_skin = f.joints.len() == count && f.weights.len() == count && !joint_matrices.is_empty();
                for i in 0..count {
                    let p_bind = input.skin.bind_shape.transform_point3(Vec3::from(f.positions[i]));
                    let n_raw = f.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
                    let n_bind = input
                        .skin
                        .bind_shape
                        .transform_vector3(Vec3::from(n_raw))
                        .normalize_or(Vec3::Z);
                    let (sp, sn) = if has_skin {
                        skin_vertex_mesh(p_bind, n_bind, f.joints[i], f.weights[i], &joint_matrices)
                    } else {
                        (p_bind, n_bind)
                    };
                    positions.push(sp.to_array());
                    normals.push(sn.to_array());
                }
                SourceFace {
                    positions,
                    normals,
                    uvs: f.uvs,
                    indices: f.indices.into_iter().map(u32::from).collect(),
                    te: te(fi),
                }
            })
            .collect(),
        Some(Err(e)) => {
            log::warn!("object export: rigged mesh LOD unreadable: {e}");
            Vec::new()
        }
        None => Vec::new(),
    };
    SourcePrim {
        position: input.root_position,
        rotation: input.root_rotation,
        scale: Vec3::ONE,
        faces,
    }
}

fn skin_vertex_system(pos: Vec3, norm: Vec3, sv: &SkinVertex, poses: &[Mat4]) -> (Vec3, Vec3) {
    let sum: u32 = sv.weights.iter().map(|&w| u32::from(w)).sum();
    if sum == 0 {
        return (pos, norm.normalize_or(Vec3::Z));
    }
    let inv_sum = 1.0 / sum as f32;
    let mut out_p = Vec3::ZERO;
    let mut out_n = Vec3::ZERO;
    for (&joint, &weight) in sv.joints.iter().zip(&sv.weights) {
        if weight > 0 {
            let m = poses.get(joint as usize).copied().unwrap_or(Mat4::IDENTITY);
            let w = f32::from(weight) * inv_sum;
            out_p += m.transform_point3(pos) * w;
            out_n += m.transform_vector3(norm) * w;
        }
    }
    (out_p, out_n.normalize_or(Vec3::Z))
}

fn skin_vertex_mesh(pos: Vec3, norm: Vec3, joints: [u8; 4], weights: [f32; 4], matrices: &[Mat4]) -> (Vec3, Vec3) {
    let sum: f32 = weights.iter().copied().filter(|w| *w > 0.0).sum();
    if sum <= 1e-4 {
        return (pos, norm.normalize_or(Vec3::Z));
    }
    let inv_sum = 1.0 / sum;
    let mut out_p = Vec3::ZERO;
    let mut out_n = Vec3::ZERO;
    for (&joint, &weight) in joints.iter().zip(&weights) {
        if weight > 0.0 {
            let m = matrices.get(joint as usize).copied().unwrap_or(Mat4::IDENTITY);
            let w = weight * inv_sum;
            out_p += m.transform_point3(pos) * w;
            out_n += m.transform_vector3(norm) * w;
        }
    }
    (out_p, out_n.normalize_or(Vec3::Z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_skinning_rotates_and_translates_vertex_by_weighted_joints() {
        let m0 = Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0));
        let m1 = Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let pos = Vec3::new(1.0, 0.0, 0.0);
        let norm = Vec3::new(1.0, 0.0, 0.0);

        // 100% joint 0 -> translated by +1 X
        let (p0, n0) = skin_vertex_mesh(pos, norm, [0, 0, 0, 0], [1.0, 0.0, 0.0, 0.0], &[m0, m1]);
        assert!((p0 - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-5);
        assert!((n0 - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);

        // 50% joint 0, 50% joint 1 -> average of (2,0,0) and (0,1,0) = (1, 0.5, 0)
        let (p_mix, _) = skin_vertex_mesh(pos, norm, [0, 1, 0, 0], [0.5, 0.5, 0.0, 0.0], &[m0, m1]);
        assert!((p_mix - Vec3::new(1.0, 0.5, 0.0)).length() < 1e-5);
    }

    #[test]
    fn system_skinning_normalizes_byte_weights() {
        let m0 = Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0));
        let sv = SkinVertex {
            joints: [0, 0, 0, 0],
            weights: [128, 0, 0, 0],
        };
        let (p, _) = skin_vertex_system(Vec3::ZERO, Vec3::Z, &sv, &[m0]);
        assert!((p - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-5);
    }
}
