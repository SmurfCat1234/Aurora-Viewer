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

//! The 3MF file of a model. Aurora's own, from the same model, rights and
//! options as the Collada and OBJ exports (`collada.rs`, `obj.rs`): the
//! package a 3D-print slicer reads whole â€” one ZIP holding the model
//! part (3MF Core), one object per prim, the faces' colours as base
//! materials (Materials and Properties). The coordinates are in
//! millimetres in a right-handed, Z-up space (`model::print_space`,
//! declared `unit="millimeter"`), the prims' vertices placed and shared
//! by position: the grid splits them at UV seams a print does not
//! need, and a slicer wants one vertex where the faces meet. Textures
//! are not embedded (a later task, as the PBR maps of the other
//! formats): the colours are.

use super::collada::escape;
use super::model::{Model, Prim, print_space};
use glam::Vec3;
use std::collections::HashMap;
use std::fmt::Write;
use std::io::Write as IoWrite;

/// `[Content_Types].xml`: what each part of the package is.
const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\
</Types>\n";

/// `_rels/.rels`: where the model part lives.
const RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" \
Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\
</Relationships>\n";

/// The `.3mf` bytes: the package with its model part.
pub fn write_3mf(model: &Model, tool: &str) -> Result<Vec<u8>, String> {
    let xml = model_xml(model, tool);
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in [
        ("[Content_Types].xml", CONTENT_TYPES.as_bytes()),
        ("_rels/.rels", RELS.as_bytes()),
        ("3D/3dmodel.model", xml.as_bytes()),
    ] {
        zip.start_file(name, options).map_err(|e| e.to_string())?;
        zip.write_all(bytes).map_err(|e| e.to_string())?;
    }
    zip.finish().map(|c| c.into_inner()).map_err(|e| e.to_string())
}

/// `#RRGGBBAA`, the Materials extension's colour of a face.
fn color(c: [f32; 4]) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}{:02X}", byte(c[0]), byte(c[1]), byte(c[2]), byte(c[3]))
}

/// A prim's vertices in print space, shared by position (the grid's
/// duplicated seam vertices become one), and the index of each of the
/// prim's own vertices among them.
fn weld(prim: &Prim) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut vertices: Vec<[f32; 3]> = Vec::new();
    let mut by_position: HashMap<[u32; 3], u32> = HashMap::new();
    let mut remap: Vec<u32> = Vec::with_capacity(prim.positions.len());
    for p in &prim.positions {
        let v = print_space(prim.transform.transform_point3(Vec3::from(*p)));
        let key = [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()];
        let id = *by_position.entry(key).or_insert_with(|| {
            let id = vertices.len() as u32;
            vertices.push(v);
            id
        });
        remap.push(id);
    }
    (vertices, remap)
}

/// The `3D/3dmodel.model` part: the materials, one object per prim that
/// has a triangle to print, and the build that places them all.
fn model_xml(model: &Model, tool: &str) -> String {
    let mut x = String::with_capacity(1024 + model.prims.iter().map(|p| p.positions.len() * 110).sum::<usize>());
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n");
    let _ = writeln!(x, "  <metadata name=\"Application\">{}</metadata>", escape(tool));
    x.push_str("  <resources>\n");
    // id 1 is the materials; the objects follow
    let mut next_id = 1;
    if !model.materials.is_empty() {
        x.push_str("    <basematerials id=\"1\">\n");
        for material in &model.materials {
            let _ = writeln!(
                x,
                "      <base name=\"{}\" displaycolor=\"{}\"/>",
                escape(&material.name),
                color(material.color)
            );
        }
        x.push_str("    </basematerials>\n");
        next_id = 2;
    }
    let mut build: Vec<u32> = Vec::new();
    for prim in &model.prims {
        let (vertices, remap) = weld(prim);
        // the triangles to write: print_space's mirror flipped the
        // winding, so swap the last two vertices; a triangle the weld
        // collapsed has no surface to print
        let mut triangles: Vec<(u32, u32, u32, usize)> = Vec::new();
        for group in &prim.groups {
            for t in group.indices.as_chunks::<3>().0 {
                let tri = (remap[t[0] as usize], remap[t[2] as usize], remap[t[1] as usize]);
                if tri.0 != tri.1 && tri.1 != tri.2 && tri.0 != tri.2 {
                    triangles.push((tri.0, tri.1, tri.2, group.material));
                }
            }
        }
        if triangles.is_empty() {
            continue;
        }
        let id = next_id;
        next_id += 1;
        build.push(id);
        let _ = writeln!(x, "    <object id=\"{id}\" type=\"model\" name=\"{}\">", escape(&prim.name));
        x.push_str("      <mesh>\n        <vertices>\n");
        for v in &vertices {
            let _ = writeln!(x, "          <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", v[0], v[1], v[2]);
        }
        x.push_str("        </vertices>\n        <triangles>\n");
        for (a, b, c, material) in &triangles {
            if model.materials.is_empty() {
                let _ = writeln!(x, "          <triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"/>");
            } else {
                let _ = writeln!(
                    x,
                    "          <triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\" pid=\"1\" p1=\"{material}\"/>"
                );
            }
        }
        x.push_str("        </triangles>\n      </mesh>\n    </object>\n");
    }
    let build_items = if build.len() > 1 {
        let assembly_id = next_id;
        let _ = writeln!(x, "    <object id=\"{assembly_id}\" type=\"model\">");
        x.push_str("      <components>\n");
        for id in &build {
            let _ = writeln!(x, "        <component objectid=\"{id}\"/>");
        }
        x.push_str("      </components>\n    </object>\n");
        vec![assembly_id]
    } else {
        build
    };
    x.push_str("  </resources>\n  <build>\n");
    for id in &build_items {
        let _ = writeln!(x, "    <item objectid=\"{id}\"/>");
    }
    x.push_str("  </build>\n</model>\n");
    x
}

#[cfg(test)]
mod tests {
    use super::super::model::{SourceFace, SourcePrim, build};
    use super::*;
    use crate::build::export::Settings;
    use aurora_prim::te::TextureFace;
    use glam::Quat;
    use std::io::Read;
    use uuid::Uuid;

    /// The model part of the package written for `model`.
    fn read_model(model: &Model) -> String {
        let bytes = write_3mf(model, "Aurora Viewer test").expect("3MF");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a ZIP");
        assert_eq!(zip.len(), 3, "[Content_Types].xml, _rels/.rels, the model part");
        assert!(zip.by_name("[Content_Types].xml").is_ok());
        assert!(zip.by_name("_rels/.rels").is_ok());
        let mut xml = String::new();
        zip.by_name("3D/3dmodel.model")
            .expect("the model part")
            .read_to_string(&mut xml)
            .expect("the model part reads");
        xml
    }

    fn quad(_offset_y: f32, color: [f32; 4]) -> SourceFace {
        SourceFace {
            positions: vec![[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.5, 0.5, 0.0], [-0.5, 0.5, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            indices: vec![0, 1, 2, 0, 2, 3],
            te: TextureFace {
                texture: Uuid::from_u128(1),
                color,
                ..Default::default()
            },
        }
    }

    fn prim(position: Vec3, faces: Vec<SourceFace>) -> SourcePrim {
        SourcePrim {
            position,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(2.0, 1.0, 1.0),
            faces,
        }
    }

    #[test]
    fn millimetres_objects_materials_and_the_build() {
        let model = build(
            &[
                prim(Vec3::new(10.0, 20.0, 30.0), vec![quad(0.0, [1.0, 0.0, 0.0, 1.0])]),
                prim(Vec3::new(10.0, 23.0, 30.0), vec![quad(0.0, [0.0, 0.0, 1.0, 0.5])]),
            ],
            &Settings::default(),
        );
        let xml = read_model(&model);
        assert!(xml.contains("unit=\"millimeter\""), "{xml}");
        assert!(!xml.contains("requiredextensions"), "{xml}");
        assert!(xml.contains("<base name=\"Material0\" displaycolor=\"#FF0000FF\"/>"), "{xml}");
        assert!(xml.contains("displaycolor=\"#0000FF80\""), "the alpha is kept: {xml}");
        // two prims are grouped into one assembly object so slicers keep their relative positions
        assert_eq!(xml.matches("<object ").count(), 3);
        assert!(
            xml.contains("<component objectid=\"2\"/>")
                && xml.contains("<component objectid=\"3\"/>")
                && xml.contains("<item objectid=\"4\"/>"),
            "{xml}"
        );
        assert_eq!(xml.matches("<vertex ").count(), 8, "{xml}");
        assert_eq!(xml.matches("<triangle ").count(), 4);
        // millimetres, the grid's north mirrored, the winding swapped
        assert!(xml.contains("<vertex x=\"-1000\" y=\"500\" z=\"0\"/>"), "{xml}");
        assert!(xml.contains("<triangle v1=\"0\" v2=\"2\" v3=\"1\" pid=\"1\" p1=\"0\"/>"), "{xml}");
        assert!(
            xml.contains("<triangle v1=\"0\" v2=\"2\" v3=\"1\" pid=\"1\" p1=\"1\"/>"),
            "the second prim's material: {xml}"
        );
        assert!(xml.contains("<item objectid=\"4\"/>"), "{xml}");
    }

    #[test]
    fn seam_vertices_are_written_once() {
        // two quads sharing an edge, their shared vertices present twice
        // (as a UV seam splits them): eight positions, six places
        let mut east = quad(0.0, [1.0; 4]);
        east.positions = vec![[0.0, -0.5, 0.0], [0.5, -0.5, 0.0], [0.5, 0.5, 0.0], [0.0, 0.5, 0.0]];
        east.indices = vec![0, 1, 2, 0, 2, 3];
        let mut west = quad(0.0, [1.0; 4]);
        west.positions = vec![[-0.5, -0.5, 0.0], [0.0, -0.5, 0.0], [0.0, 0.5, 0.0], [-0.5, 0.5, 0.0]];
        west.indices = vec![0, 1, 2, 0, 2, 3];
        let model = build(&[prim(Vec3::ZERO, vec![east, west])], &Settings::default());
        assert_eq!(model.prims[0].positions.len(), 8);
        let xml = read_model(&model);
        assert_eq!(xml.matches("<vertex ").count(), 6, "the shared edge is written once: {xml}");
        assert_eq!(xml.matches("<triangle ").count(), 4);
    }

    #[test]
    fn an_empty_model_has_no_materials_extension() {
        let xml = read_model(&Model::default());
        assert!(xml.contains("unit=\"millimeter\""));
        assert!(!xml.contains("basematerials"), "{xml}");
        assert!(!xml.contains("<object "), "{xml}");
    }
}
