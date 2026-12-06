//! The neighbours' window glass as the street draws it again when a light goes on or off (`render/pc/street.ts`
//! `paneData`, `concatMeshData`): each set of panes' arrays made once, put together into the very mesh one geometry of
//! them all gives. (The TS keeps a set's arrays per `Geo` in a `WeakMap`; the caller keeps them here.)

use crate::geometry::{Geo, Indices, MeshData, MeshOptions};

/// A set of panes' arrays, in the glass's one colour (white, `Geo::append`), with the cutaway attribute.
pub fn pane_data(panes: &Geo) -> MeshData {
    let mut g = Geo::new();
    g.append(panes);
    g.mesh_data(MeshOptions {
        colors: true,
        cut: true,
    })
}

/// Meshes one after the other as one (None: none).
pub fn concat_mesh_data(list: &[MeshData]) -> Option<MeshData> {
    match list {
        [] => return None,
        [one] => return Some(one.clone()),
        _ => {}
    }
    let verts: usize = list.iter().map(|m| m.positions.len() / 3).sum();
    let mut positions = Vec::with_capacity(verts * 3);
    let mut normals = Vec::with_capacity(verts * 3);
    let mut uvs = Vec::with_capacity(verts * 2);
    let mut colors = list[0].colors.as_ref().map(|_| vec![0u8; verts * 4]);
    let mut cut = list[0].cut.as_ref().map(|_| vec![0u8; verts * 4]);
    let mut indices: Vec<u32> = Vec::new();
    let mut v = 0usize;
    for m in list {
        positions.extend_from_slice(&m.positions);
        normals.extend_from_slice(&m.normals);
        uvs.extend_from_slice(&m.uvs);
        if let (Some(c), Some(mc)) = (colors.as_mut(), m.colors.as_ref()) {
            c[v * 4..v * 4 + mc.len()].copy_from_slice(mc);
        }
        if let (Some(c), Some(mc)) = (cut.as_mut(), m.cut.as_ref()) {
            c[v * 4..v * 4 + mc.len()].copy_from_slice(mc);
        }
        match &m.indices {
            Indices::U16(i) => indices.extend(i.iter().map(|x| *x as u32 + v as u32)),
            Indices::U32(i) => indices.extend(i.iter().map(|x| x + v as u32)),
        }
        v += m.positions.len() / 3;
    }
    let indices = if verts > 65535 {
        Indices::U32(indices)
    } else {
        Indices::U16(indices.into_iter().map(|x| x as u16).collect())
    };
    Some(MeshData {
        positions,
        normals,
        uvs,
        indices,
        colors,
        cut,
        vertex_alpha: list.iter().any(|m| m.vertex_alpha),
    })
}
