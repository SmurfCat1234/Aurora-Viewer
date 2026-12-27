// Original copyright notices of the code this file ports or follows, from the
// Second Life viewer and Firestorm sources (indra/):
//   newview/daeexport.cpp
//     Copyright (C) 2013 Latif Khalifa
//     Authors: Latif Khalifa, Cinder Biscuits
//     originally LGPL 2.1 or later
//   newview/fsexportperms.cpp
//     Copyright (C) 2013 Cinder Biscuits
//     Authors: Cinder Biscuits
//     originally LGPL 2.1 or later
// Firestorm's changes to these sources: Copyright (C) The Phoenix Firestorm
// Project, Inc. Translated to Rust and modified by the Aurora Viewer
// contributors from October 2026 on (dates in the Git history). LGPL 2.1 code
// is distributed here under GPL-3.0-or-later.
// See NOTICE.md.

//! The binary STL file of a model. Aurora's own, from the same model,
//! rights and options as the Collada and OBJ exports (`collada.rs`,
//! `obj.rs`): the form every 3D-print slicer reads. STL is a soup of
//! triangles — no materials, no textures, no objects of their own — in
//! millimetres (the format has no unit field; slicers assume
//! millimetres), right-handed and Z up (`model::print_space`), each
//! prim's triangles placed from the first root as in the Collada file.
//! The 80-byte header names the tool and never starts with "solid",
//! which would make readers take the binary for ASCII.

use super::model::{Model, print_space};
use glam::Vec3;

/// The `.stl` bytes: an 80-byte header, the triangle count, then per
/// triangle its normal, its three vertices and a zero attribute.
pub fn write_stl(model: &Model, tool: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(84 + model.triangles() * 50);
    let mut header = [0u8; 80];
    let name = tool.as_bytes();
    header[..name.len().min(80)].copy_from_slice(&name[..name.len().min(80)]);
    out.extend_from_slice(&header);
    out.extend_from_slice(&(model.triangles() as u32).to_le_bytes());
    for prim in &model.prims {
        let m = prim.transform;
        let placed: Vec<[f32; 3]> = prim
            .positions
            .iter()
            .map(|p| print_space(m.transform_point3(Vec3::from(*p))))
            .collect();
        for group in &prim.groups {
            for t in group.indices.as_chunks::<3>().0 {
                // print_space mirrors an axis and flips the winding:
                // swap the last two vertices to keep the outward side out
                let (a, b, c) = (placed[t[0] as usize], placed[t[2] as usize], placed[t[1] as usize]);
                for v in [normal(a, b, c), a, b, c] {
                    out.extend_from_slice(&v[0].to_le_bytes());
                    out.extend_from_slice(&v[1].to_le_bytes());
                    out.extend_from_slice(&v[2].to_le_bytes());
                }
                out.extend_from_slice(&0u16.to_le_bytes());
            }
        }
    }
    out
}

/// The facet normal: cross(b - a, c - a) normalized, zero when the
/// triangle is degenerate (slicers recompute it either way).
fn normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let n = (Vec3::from(b) - Vec3::from(a))
        .cross(Vec3::from(c) - Vec3::from(a))
        .normalize_or(Vec3::ZERO);
    [n.x, n.y, n.z]
}

#[cfg(test)]
mod tests {
    use super::super::model::{SourceFace, SourcePrim, build};
    use super::*;
    use crate::build::export::Settings;
    use aurora_prim::te::TextureFace;
    use glam::Quat;
    use uuid::Uuid;

    fn model() -> Model {
        // a quad facing up (+Z), on a 2 x 1 m prim 3 m north of the root
        let face = SourceFace {
            positions: vec![[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.5, 0.5, 0.0], [-0.5, 0.5, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            indices: vec![0, 1, 2, 0, 2, 3],
            te: TextureFace {
                texture: Uuid::from_u128(1),
                color: [1.0; 4],
                ..Default::default()
            },
        };
        let prim = SourcePrim {
            position: Vec3::new(10.0, 20.0, 30.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::new(2.0, 1.0, 1.0),
            faces: vec![face.clone()],
        };
        build(
            &[
                prim.clone(),
                SourcePrim {
                    position: Vec3::new(10.0, 23.0, 30.0),
                    ..prim
                },
            ],
            &Settings::default(),
        )
    }

    fn floats(bytes: &[u8]) -> Vec<f32> {
        bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }

    #[test]
    fn binary_header_count_and_facets() {
        let bytes = write_stl(&model(), "Aurora Viewer test");
        assert!(!bytes.starts_with(b"solid"), "a binary file must not read as ASCII");
        assert_eq!(&bytes[..18], b"Aurora Viewer test", "the header names the tool");
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 4, "two quads");
        assert_eq!(bytes.len(), 84 + 4 * 50);

        // first facet: the root quad's first triangle, in millimetres,
        // the grid's north now -Y, its normal still out of the face (+Z)
        let facet = floats(&bytes[84..84 + 48]);
        assert_eq!(facet[0..3], [0.0, 0.0, 1.0], "the facet normal");
        assert_eq!(facet[3..6], [-1000.0, 500.0, 0.0], "a, scaled x by 2, north mirrored");
        assert_eq!(facet[6..9], [1000.0, -500.0, 0.0], "c, the swapped vertex");
        assert_eq!(facet[9..12], [1000.0, 500.0, 0.0], "b, the swapped vertex");
        assert_eq!(u16::from_le_bytes(bytes[84 + 48..84 + 50].try_into().unwrap()), 0, "no attribute");

        // the second prim stands 3 m north of the root: -3000 in Y
        let facet = floats(&bytes[84 + 2 * 50..84 + 2 * 50 + 48]);
        assert_eq!(facet[3..6], [-1000.0, -2500.0, 0.0]);
    }

    #[test]
    fn a_degenerate_triangle_gets_a_zero_normal() {
        assert_eq!(normal([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]), [0.0; 3]);
        assert_eq!(normal([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    }
}
