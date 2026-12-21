//! Binary tokenized MSTS shape (`.s` with `JINX0s1b`) → ASCII S-expression for [`super::shape::ShapeFile`].

use crate::error::FormatError;
use crate::msts_simisa::SimisaPayload;

const ANIMATIONS_TOKEN_ID: i32 = 29;

/// Convert a binary shape payload to ASCII `( shape ... )` text.
pub fn binary_shape_to_ascii(payload: &SimisaPayload) -> Result<String, FormatError> {
    if payload.is_text {
        return Err(FormatError::UnexpectedToken {
            offset: 0,
            message: "binary_shape_to_ascii called on text payload".into(),
        });
    }
    if payload.data_offset > payload.bytes.len() {
        return Err(FormatError::UnexpectedToken {
            offset: payload.data_offset,
            message: "binary payload offset is past end of body".into(),
        });
    }
    let mut reader = BinaryReader::new(
        &payload.bytes[payload.data_offset..],
        payload.token_offset,
        payload.data_offset,
    );
    let root = reader.dump_block()?;
    Ok(root)
}

struct BinaryReader<'a> {
    data: &'a [u8],
    pos: usize,
    token_offset: i32,
    base_offset: usize,
    depth: usize,
}

impl<'a> BinaryReader<'a> {
    fn new(data: &'a [u8], token_offset: i32, base_offset: usize) -> Self {
        Self {
            data,
            pos: 0,
            token_offset,
            base_offset,
            depth: 0,
        }
    }

    fn absolute_pos(&self) -> usize {
        self.base_offset + self.pos
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_u8(&mut self) -> Result<u8, FormatError> {
        if self.pos >= self.data.len() {
            return Err(FormatError::UnexpectedToken {
                offset: self.absolute_pos(),
                message: "unexpected EOF reading u8".into(),
            });
        }
        let b = self.data[self.pos];
        self.pos += 1;
        Ok(b)
    }

    fn read_u16(&mut self) -> Result<u16, FormatError> {
        if self.remaining() < 2 {
            return Err(FormatError::UnexpectedToken {
                offset: self.absolute_pos(),
                message: "unexpected EOF reading u16".into(),
            });
        }
        let v = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    fn read_token_id(&mut self) -> Result<i32, FormatError> {
        let raw = self.read_u16()? as u32;
        self.map_token_id(raw)
    }

    fn map_token_id(&self, raw: u32) -> Result<i32, FormatError> {
        let token = i32::try_from(raw).map_err(|_| FormatError::UnexpectedToken {
            offset: self.absolute_pos(),
            message: "binary token ID is out of range".into(),
        })?;
        token
            .checked_add(self.token_offset)
            .ok_or_else(|| FormatError::UnexpectedToken {
                offset: self.absolute_pos(),
                message: "binary token ID overflow".into(),
            })
    }

    fn read_u32(&mut self) -> Result<u32, FormatError> {
        if self.remaining() < 4 {
            return Err(FormatError::UnexpectedToken {
                offset: self.absolute_pos(),
                message: "unexpected EOF reading u32".into(),
            });
        }
        let v = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }

    fn read_f32(&mut self) -> Result<f32, FormatError> {
        Ok(f32::from_bits(self.read_u32()?))
    }

    fn read_string(&mut self) -> Result<String, FormatError> {
        let count = self.read_u16()? as usize;
        if count == 0 {
            return Ok(String::new());
        }
        let byte_len = count * 2;
        if self.remaining() < byte_len {
            return Err(FormatError::UnexpectedToken {
                offset: self.absolute_pos(),
                message: "unexpected EOF reading string".into(),
            });
        }
        let mut utf16 = Vec::with_capacity(count);
        for i in 0..count {
            let lo = self.data[self.pos + i * 2];
            let hi = self.data[self.pos + i * 2 + 1];
            utf16.push(u16::from_le_bytes([lo, hi]));
        }
        self.pos += byte_len;
        String::from_utf16(&utf16).map_err(|e| FormatError::UnexpectedToken {
            offset: self.absolute_pos(),
            message: format!("invalid UTF-16 string: {e}"),
        })
    }

    fn peek_subblock_header(&self, parent_token_id: i32, block_end: usize) -> bool {
        self.peek_subblock_header_for_parent(parent_token_id, self.pos, block_end)
    }

    fn peek_subblock_header_for_parent(
        &self,
        parent_token_id: i32,
        pos: usize,
        block_end: usize,
    ) -> bool {
        if is_scalar_only_leaf_block(parent_token_id) {
            return false;
        }
        if !self.peek_subblock_header_at(pos, block_end) {
            return false;
        }
        let Some(child) = self.peek_token_id_at(pos) else {
            return false;
        };
        if parent_token_id == 60 {
            // indexed_trilist → vertex_idxs | normal_idxs | flags
            return matches!(child, 63 | 6 | 64);
        }
        if is_schema_collection_parent(parent_token_id) {
            return is_expected_collection_child(parent_token_id, child);
        }
        true
    }

    fn peek_subblock_header_at(&self, pos: usize, block_end: usize) -> bool {
        if pos + 8 > block_end || pos + 8 > self.data.len() {
            return false;
        }
        let token = u16::from_le_bytes([self.data[pos], self.data[pos + 1]]) as u32;
        let remaining = u32::from_le_bytes([
            self.data[pos + 4],
            self.data[pos + 5],
            self.data[pos + 6],
            self.data[pos + 7],
        ]) as usize;
        let Ok(token_id) = self.map_token_id(token) else {
            return false;
        };
        if !is_known_binary_token(token_id, self.token_offset) || remaining == 0 {
            return false;
        }
        remaining + 8 <= block_end.saturating_sub(pos)
            && self.block_label_is_plausible(pos, remaining)
    }

    fn peek_token_id_at(&self, pos: usize) -> Option<i32> {
        if pos + 2 > self.data.len() {
            return None;
        }
        let token = u16::from_le_bytes([self.data[pos], self.data[pos + 1]]) as u32;
        self.map_token_id(token).ok()
    }

    fn block_label_is_plausible(&self, pos: usize, remaining: usize) -> bool {
        let Some(label_pos) = pos.checked_add(8) else {
            return false;
        };
        let Some(block_end) = label_pos.checked_add(remaining) else {
            return false;
        };
        let Some(&label_len) = self.data.get(label_pos) else {
            return false;
        };
        label_pos + 1 + label_len as usize * 2 <= block_end
    }

    fn try_read_count_before_subblocks(
        &mut self,
        parent_token_id: i32,
        block_end: usize,
        out: &mut String,
    ) -> Result<bool, FormatError> {
        if self.pos + 12 > block_end {
            return Ok(false);
        }
        let count = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        let count_child = self.peek_token_id_at(self.pos + 4);
        if count_child.is_some_and(|child| is_expected_collection_child(parent_token_id, child))
            && count <= 100_000
            && self.peek_subblock_header_for_parent(parent_token_id, self.pos + 4, block_end)
        {
            self.pos += 4;
            out.push(' ');
            out.push_str(&count.to_string());
            return Ok(true);
        }
        if self.peek_subblock_header(parent_token_id, block_end) {
            return Ok(false);
        }
        if count_child.is_some_and(|child| is_expected_collection_child(parent_token_id, child))
            && count <= 100_000
            && self.peek_subblock_header_for_parent(parent_token_id, self.pos + 4, block_end)
        {
            self.pos += 4;
            out.push(' ');
            out.push_str(&count.to_string());
            return Ok(true);
        }
        Ok(false)
    }

    /// Blocks whose body is only numeric scalars (Open Rails never nests sub-blocks here).
    fn dump_vertex_idxs_content(
        &mut self,
        block_end: usize,
        out: &mut String,
    ) -> Result<(), FormatError> {
        if self.pos + 4 > block_end {
            return Ok(());
        }
        let total = self.read_u32()? as i32;
        out.push(' ');
        out.push_str(&total.to_string());
        for _ in 0..total.max(0) {
            if self.pos + 4 > block_end {
                break;
            }
            out.push(' ');
            out.push_str(&(self.read_u32()? as i32).to_string());
        }
        Ok(())
    }

    fn dump_normal_idxs_content(
        &mut self,
        block_end: usize,
        out: &mut String,
    ) -> Result<(), FormatError> {
        if self.pos + 4 > block_end {
            return Ok(());
        }
        let count = self.read_u32()? as i32;
        out.push(' ');
        out.push_str(&count.to_string());
        for _ in 0..count.max(0) {
            if self.pos + 4 > block_end {
                break;
            }
            out.push(' ');
            out.push_str(&(self.read_u32()? as i32).to_string());
            // Open Rails skips the constant `3` after each normal index.
            if self.pos + 4 <= block_end {
                self.read_u32()?;
            }
        }
        Ok(())
    }

    fn dump_flags_content(
        &mut self,
        block_end: usize,
        out: &mut String,
    ) -> Result<(), FormatError> {
        if self.pos + 4 > block_end {
            return Ok(());
        }
        let count = self.read_u32()? as i32;
        out.push(' ');
        out.push_str(&count.to_string());
        for _ in 0..count.max(0) {
            if self.pos + 4 > block_end {
                break;
            }
            out.push(' ');
            out.push_str(&self.read_u32()?.to_string());
        }
        Ok(())
    }

    /// Open Rails `texture`: `:uint,ImageIdx :uint,FilterMode :float,MipMapLODBias [:dword,BorderColor]`.
    /// MSTS/Open Rails `prim_state` payload (flat scalars + one `tex_idxs` sub-block).
    fn dump_prim_state_content(
        &mut self,
        block_end: usize,
        out: &mut String,
    ) -> Result<(), FormatError> {
        if self.pos + 4 > block_end {
            return Ok(());
        }
        out.push(' ');
        out.push_str(&(self.read_u32()? as i32).to_string());
        if self.pos + 4 > block_end {
            return Ok(());
        }
        out.push(' ');
        out.push_str(&(self.read_u32()? as i32).to_string());
        if self.peek_subblock_header(54, block_end) {
            out.push(' ');
            out.push_str(&self.dump_block()?);
        }
        if self.pos + 4 > block_end {
            return Ok(());
        }
        out.push(' ');
        out.push_str(&format_float(self.read_f32()? as f64));
        for _ in 0..4 {
            if self.pos + 4 > block_end {
                break;
            }
            out.push(' ');
            out.push_str(&(self.read_u32()? as i32).to_string());
        }
        Ok(())
    }

    fn dump_texture_content(
        &mut self,
        block_end: usize,
        out: &mut String,
    ) -> Result<(), FormatError> {
        if self.pos + 4 > block_end {
            return Ok(());
        }
        out.push(' ');
        out.push_str(&(self.read_u32()? as i32).to_string());
        if self.pos + 4 > block_end {
            return Ok(());
        }
        out.push(' ');
        out.push_str(&(self.read_u32()? as i32).to_string());
        if self.pos + 4 > block_end {
            return Ok(());
        }
        out.push(' ');
        out.push_str(&format_float(self.read_f32()? as f64));
        if self.pos + 4 <= block_end {
            out.push(' ');
            out.push_str(&self.read_u32()?.to_string());
        }
        Ok(())
    }

    fn dump_animation_key_content(
        &mut self,
        block_end: usize,
        float_count: usize,
        out: &mut String,
    ) -> Result<(), FormatError> {
        if self.pos + 4 > block_end {
            return Ok(());
        }
        out.push(' ');
        out.push_str(&(self.read_u32()? as i32).to_string());
        for _ in 0..float_count {
            if self.pos + 4 > block_end {
                break;
            }
            out.push(' ');
            out.push_str(&format_float(self.read_f32()? as f64));
        }
        Ok(())
    }

    fn dump_block(&mut self) -> Result<String, FormatError> {
        if self.depth >= 128 {
            return Err(FormatError::UnexpectedToken {
                offset: self.absolute_pos(),
                message: "binary shape nesting exceeds 128 levels".into(),
            });
        }
        self.depth += 1;
        let result = self.dump_block_inner();
        self.depth -= 1;
        result
    }

    fn dump_block_inner(&mut self) -> Result<String, FormatError> {
        let token_id = self.read_token_id()?;
        let _flags = self.read_u16()?;
        let remaining = self.read_u32()? as usize;
        let block_end = self.pos.saturating_add(remaining);
        if block_end > self.data.len() {
            return Err(FormatError::UnexpectedToken {
                offset: self.absolute_pos(),
                message: format!(
                    "block overruns file (need {block_end}, have {})",
                    self.data.len()
                ),
            });
        }

        let label_len = self.read_u8()? as usize;
        let label = if label_len > 0 {
            let byte_len = label_len * 2;
            if self.pos + byte_len > block_end {
                return Err(FormatError::UnexpectedToken {
                    offset: self.absolute_pos(),
                    message: "label overruns block".into(),
                });
            }
            let mut utf16 = Vec::with_capacity(label_len);
            for i in 0..label_len {
                let lo = self.data[self.pos + i * 2];
                let hi = self.data[self.pos + i * 2 + 1];
                utf16.push(u16::from_le_bytes([lo, hi]));
            }
            self.pos += byte_len;
            let label = String::from_utf16(&utf16).map_err(|e| FormatError::UnexpectedToken {
                offset: self.absolute_pos(),
                message: format!("invalid label UTF-16: {e}"),
            })?;
            if is_safe_ascii_text(&label) {
                Some(label)
            } else {
                None
            }
        } else {
            None
        };

        let name = token_name(token_id);
        let mut out = String::from("( ");
        out.push_str(name);
        if let Some(ref l) = label {
            out.push_str(" \"");
            out.push_str(&l.replace('\\', "\\\\").replace('"', "\\\""));
            out.push('"');
        }

        // OR reads these blocks as flat scalar runs, never nested sub-blocks.
        match token_id {
            63 => {
                self.dump_vertex_idxs_content(block_end, &mut out)?;
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            6 => {
                self.dump_normal_idxs_content(block_end, &mut out)?;
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            64 => {
                self.dump_flags_content(block_end, &mut out)?;
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            15 => {
                self.dump_texture_content(block_end, &mut out)?;
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            // Animation keys mix an integer frame with floating-point values.
            // Open Rails reads these as `ReadInt()` followed by `ReadFloat()`.
            19 => {
                self.dump_animation_key_content(block_end, 3, &mut out)?;
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            20 => {
                self.dump_animation_key_content(block_end, 9, &mut out)?;
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            23 => {
                self.dump_animation_key_content(block_end, 4, &mut out)?;
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            // Open Rails `prim_state`: flags, shader, tex_idxs, **ZBias float**, ivtx, alphatest, LightCfgIdx, ZBufMode
            // (`ShapeFile.cs` prim_state constructor).
            54 => {
                self.dump_prim_state_content(block_end, &mut out)?;
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            60 => {
                while self.pos < block_end
                    && self.peek_subblock_header_for_parent(token_id, self.pos, block_end)
                {
                    out.push(' ');
                    out.push_str(&self.dump_block()?);
                }
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            // Open Rails reads `shape` children in fixed order; `animations` is optional last.
            71 => {
                for _ in 0..17 {
                    if self.pos >= block_end || !self.peek_subblock_header_at(self.pos, block_end) {
                        break;
                    }
                    out.push(' ');
                    out.push_str(&self.dump_block()?);
                }
                if self.pos < block_end
                    && self.peek_subblock_header_at(self.pos, block_end)
                    && self.peek_token_id_at(self.pos) == Some(ANIMATIONS_TOKEN_ID)
                {
                    out.push(' ');
                    out.push_str(&self.dump_block()?);
                }
                self.pos = block_end;
                out.push_str(" )");
                return Ok(out);
            }
            _ => {}
        }

        while self.pos < block_end {
            if self.try_read_count_before_subblocks(token_id, block_end, &mut out)? {
                // count appended
            } else if self.peek_subblock_header(token_id, block_end) {
                let saved = self.pos;
                match self.dump_block() {
                    Ok(block) => {
                        out.push(' ');
                        out.push_str(&block);
                    }
                    Err(_) => {
                        self.pos = saved;
                        self.append_scalar(token_id, block_end, &mut out)?;
                    }
                }
            } else if self.try_read_string_in_block(block_end, &mut out)? {
                // string appended
            } else if self.pos + 4 <= block_end {
                self.append_scalar(token_id, block_end, &mut out)?;
            } else {
                break;
            }
        }

        self.pos = block_end;
        out.push_str(" )");
        Ok(out)
    }

    fn append_scalar(
        &mut self,
        token_id: i32,
        block_end: usize,
        out: &mut String,
    ) -> Result<(), FormatError> {
        if self.pos + 4 > block_end {
            self.pos = block_end;
            return Ok(());
        }
        out.push(' ');
        if token_id == 404 {
            // WORLD StaticFlags uses ReadFlags (hex text), including masks
            // whose printed digits contain no A-F. Preserve the u32 bits.
            out.push_str(&format!("\"{:08X}\"", self.read_u32()?));
        } else if token_scalars_are_i32(token_id) {
            let n = self.read_u32()? as i32;
            out.push_str(&n.to_string());
        } else {
            let f = self.read_f32()?;
            out.push_str(&format_float(f as f64));
        }
        Ok(())
    }

    fn try_read_string_in_block(
        &mut self,
        block_end: usize,
        out: &mut String,
    ) -> Result<bool, FormatError> {
        if self.pos + 2 > block_end {
            return Ok(false);
        }
        let count = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]) as usize;
        let byte_len = 2 + count * 2;
        if count == 0 || count > 512 || self.pos + byte_len > block_end {
            return Ok(false);
        }
        // Avoid mistaking a subblock header for a zero-length string.
        if count == 0 {
            return Ok(false);
        }
        let saved = self.pos;
        if let Ok(s) = self.read_string()
            && !s.is_empty()
            && is_safe_ascii_text(&s)
        {
            out.push(' ');
            out.push('"');
            out.push_str(&s.replace('\\', "\\\\").replace('"', "\\\""));
            out.push('"');
            return Ok(true);
        }
        self.pos = saved;
        Ok(false)
    }
}

fn is_safe_ascii_text(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii() && (!c.is_control() || c == ' '))
}

fn format_float(v: f64) -> String {
    if !v.is_finite() || v.abs() > 1.0e12 {
        return "0".into();
    }
    if (v - v.round()).abs() < 1e-6 {
        format!("{:.0}", v.round())
    } else {
        format!("{v:.6}")
    }
}

fn token_scalars_are_i32(id: i32) -> bool {
    matches!(
        id,
        28 // animation: FrameCount, FrameRate (then anim_nodes sub-block)
            | 40 // sub_object_header leading ints (before geometry_info / shader lists)
            | 41 // geometry_info: ten ReadInt counts (then geometry_nodes / map)
            | 43 // geometry_node: five ReadInt (then cullable_prims)
            | 44 // geometry_node_map: count + signed matrix→node indices
            | 45 // cullable_prims: NumPrims, NumFlatSections, NumPrimIdxs
            | 46 // vtx_state: flags, imatrix, LightMatIdx, LightCfgIdx, … (#172)
            | 48 // vertex: flags, point index, normal index, colors
            | 49 // vertex_uvs
            | 51 // vertex_set: VtxStateIdx, StartVtxIdx, VtxCount
            // 54 prim_state: handled by dump_prim_state_content (mixed i32 + float ZBias)
            | 56 // prim_state_idx
            | 61 // tex_idxs
            | 63 // vertex_idxs
            | 64 // flags
            | 67 // hierarchy
            | 70 // shape_header
            | 80 // light_model_cfg: leading int (then uv_ops)
            | 82 // uvop_copy (alias)
            | 83 // uv_op_share
            | 84 // uv_op_copy: TexAddrMode, SrcUVIdx
            | 91 // uv_op_reflectxy
            | 92 // uv_op_reflectmap
            | 93 // uv_op_reflectmapfull
            | 94 // uv_op_spheremap
            | 95 // uv_op_spheremapfull
            | 96 // uv_op_specularmap
            | 97 // uv_op_embossbump
            // World tokens whose payload is u32 (not f32):
            | 401 // StaticDetailLevel
            | 404 // StaticFlags
            | 405 // CollideFlags
            | 408 // UiD
            | 419 // SectionIdx
            | 500 // Population
            | 583 // VDbId
            | 584 // VDbIdCount
            | 922 // TrItemId
    )
}

fn token_name(id: i32) -> &'static str {
    match id {
        0 => "error",
        1 => "comment",
        2 => "point",
        3 => "vector",
        4 => "quat",
        5 => "normals",
        6 => "normal_idxs",
        7 => "points",
        8 => "uv_point",
        9 => "uv_points",
        10 => "colour",
        11 => "colours",
        12 => "packed_colour",
        13 => "image",
        14 => "images",
        15 => "texture",
        16 => "textures",
        17 => "light_material",
        18 => "light_materials",
        19 => "linear_key",
        20 => "tcb_key",
        21 => "linear_pos",
        22 => "tcb_pos",
        23 => "slerp_rot",
        24 => "tcb_rot",
        25 => "controllers",
        26 => "anim_node",
        27 => "anim_nodes",
        28 => "animation",
        29 => "animations",
        30 => "anim",
        31 => "lod_controls",
        32 => "lod_control",
        33 => "distance_levels_header",
        34 => "distance_level_header",
        35 => "dlevel_selection",
        36 => "distance_levels",
        37 => "distance_level",
        38 => "sub_objects",
        39 => "sub_object",
        40 => "sub_object_header",
        41 => "geometry_info",
        42 => "geometry_nodes",
        43 => "geometry_node",
        44 => "geometry_node_map",
        45 => "cullable_prims",
        46 => "vtx_state",
        47 => "vtx_states",
        48 => "vertex",
        49 => "vertex_uvs",
        50 => "vertices",
        51 => "vertex_set",
        52 => "vertex_sets",
        53 => "primitives",
        54 => "prim_state",
        55 => "prim_states",
        56 => "prim_state_idx",
        60 => "indexed_trilist",
        61 => "tex_idxs",
        63 => "vertex_idxs",
        64 => "flags",
        65 => "matrix",
        66 => "matrices",
        67 => "hierarchy",
        68 => "volumes",
        69 => "vol_sphere",
        70 => "shape_header",
        71 => "shape",
        72 => "shader_names",
        73 => "shader_name",
        74 => "texture_filter_names",
        75 => "texture_filter_name",
        76 => "sort_vectors",
        79 => "light_model_cfgs",
        80 => "light_model_cfg",
        81 => "uv_ops",
        82 => "uvop_copy",
        83 => "uv_op_share",
        84 => "uv_op_copy",
        85 => "uv_op_uniformscale",
        86 => "uv_op_user_uninformscale",
        87 => "uv_op_nonuniformscale",
        88 => "uv_op_user_nonuninformscale",
        89 => "uv_op_transform",
        90 => "uv_op_user_transform",
        91 => "uv_op_reflectxy",
        92 => "uv_op_reflectmap",
        93 => "uv_op_reflectmapfull",
        94 => "uv_op_spheremap",
        95 => "uv_op_spheremapfull",
        96 => "uv_op_specularmap",
        97 => "uv_op_embossbump",
        98 => "user_uv_args",
        99 => "io_dev",
        100 => "io_map",
        101 => "sguid",
        102 => "dlev_cfg_table",
        103 => "dlev_cfg",
        104 => "subobject_shaders",
        105 => "subobject_light_cfgs",
        106 => "shape_named_data",
        107 => "shape_named_data_header",
        108 => "shape_named_geometry",
        109 => "shape_geom_ref",
        110 => "material_palette",
        111 => "blend_config",
        112 => "blend_config_header",
        113 => "filtermode_cfgs",
        114 => "filter_mode_cfg",
        115 => "blend_mode_cfgs",
        116 => "blend_mode_cfg",
        117 => "texture_stage_progs",
        118 => "texture_stage_prog",
        119 => "blend_mode_cfg_refs",
        120 => "shader_cfgs",
        121 => "shader_cfg",
        122 => "texture_slots",
        123 => "texture_slot",
        124 => "named_filter_modes",
        125 => "named_filter_mode",
        126 => "filtermode_cfg_refs",
        127 => "filtermode_cfg_ref",
        128 => "named_shaders",
        129 => "named_shader",
        130 => "shader_cfg_refs",
        131 => "shader_cfg_ref",
        // World tokens: raw binary value + 300, matching Open Rails `TokenID.cs`.
        303 => "Static",
        305 => "TrackObj",
        308 => "Forest",
        311 => "CollideObject",
        317 => "Signal",
        360 => "Platform",
        362 => "LevelCr",
        364 => "Speedpost",
        365 => "Hazard",
        375 => "Tr_Worldfile",
        376 => "Tr_Watermark",
        395 => "FileName",
        396 => "FileNames",
        397 => "Position",
        398 => "Direction",
        399 => "MaxVisDistance",
        400 => "Quality",
        401 => "StaticDetailLevel",
        404 => "StaticFlags",
        405 => "CollideFlags",
        408 => "UiD",
        409 => "TrackSections",
        410 => "TrackSection",
        419 => "SectionIdx",
        420 => "SectionCurve",
        424 => "JNodePosn",
        458 => "SignalSubObj",
        486 => "SignalUnits",
        487 => "SignalUnit",
        493 => "Elevation",
        500 => "Population",
        501 => "Area",
        503 => "ScaleRange",
        579 => "ViewDbSphere",
        580 => "Radius",
        583 => "VDbId",
        584 => "VDbIdCount",
        598 => "Matrix3x3",
        922 => "TrItemId",
        945 => "QDirection",
        1107 => "PlatformData",
        1111 => "SpeedRange",
        1112 => "PickupType",
        1113 => "PickupAnimData",
        1114 => "PickupCapacity",
        1116 => "CarFrequency",
        1117 => "CarAvSpeed",
        1120 => "SidingData",
        1122 => "LevelCrParameters",
        1123 => "LevelCrData",
        1124 => "LevelCrTiming",
        1131 => "Speed_Sign_Shape",
        1134 => "Speed_Digit_Tex",
        1139 => "Speed_Text_Size",
        1152 => "Width",
        1153 => "Height",
        1154 => "TreeTexture",
        1155 => "TreeSize",
        1531 => "CrashProbability",
        1540 => "CarSpawner",
        1541 => "Siding",
        1542 => "Dyntrack",
        1543 => "Transfer",
        1544 => "Gantry",
        1545 => "Pickup",
        1561 => "Length",
        1562 => "Flipped",
        1563 => "Ruler",
        _ if (300..=430).contains(&id) => "_world",
        _ => "_unknown",
    }
}

fn is_known_binary_token(id: i32, token_offset: i32) -> bool {
    if token_offset >= 300 {
        // World tokens above 430 (orientation, forest, signal, dyntrack, …)
        // per Open Rails `TokenID.cs`; without them `QDirection`/`Matrix3x3`
        // blocks in binary `.w` tiles are dropped and objects lose rotation.
        return matches!(
            id,
            300..=430
                | 458
                | 486
                | 487
                | 493
                | 500
                | 501
                | 503
                | 579
                | 580
                | 583
                | 584
                | 598
                | 922
                | 945
                | 1107
                | 1111..=1117
                | 1120..=1124
                | 1131
                | 1134
                | 1139
                | 1152..=1155
                | 1531
                | 1540..=1545
                | 1561..=1563
        );
    }
    matches!(
        id,
        1..=30
            | 31..=56
            | 60
            | 61
            | 63..=76
            | 79..=97
            | 125
            | 129
    )
}

fn is_scalar_only_leaf_block(token_id: i32) -> bool {
    matches!(
        token_id,
        2 | 3 | 6 | 8
            | 44 // geometry_node_map
            | 45 // cullable_prims
            | 46 // vtx_state
            | 51 // vertex_set
            | 56
            | 63
            | 64
            | 67
            | 82
            | 83
            | 84 // uv_op_copy / aliases
            | 91..=97 // uv_op_* with integer-only payloads
    )
}

fn is_schema_collection_parent(parent: i32) -> bool {
    matches!(
        parent,
        5 | 7
            | 9
            | 11
            | 14
            | 16
            | 18
            | 25 // controllers
            | 24 // tcb_rot
            | 21 // linear_pos
            | 27 // anim_nodes
            | 29 // animations
            | 31
            | 36
            | 38
            | 42
            | 47
            | 50
            | 52
            | 53
            | 55
            | 60
            | 66
            | 68
            | 72
            | 74
            | 79 // light_model_cfgs
            | 80 // light_model_cfg (contains uv_ops)
            | 81 // uv_ops
    )
}

fn is_expected_collection_child(parent: i32, child: i32) -> bool {
    if parent == 81 && (82..=97).contains(&child) {
        return true; // uv_ops -> uv_op_*
    }
    matches!(
        (parent, child),
        (5, 3)    // normals -> vector
            | (7, 2)  // points -> point
            | (9, 8)  // uv_points -> uv_point
            | (11, 10) // colours -> colour
            | (14, 13) // images -> image
            | (16, 15) // textures -> texture
            | (18, 17) // light_materials -> light_material
            | (29, 28) // animations -> animation
            | (27, 26) // anim_nodes -> anim_node
            | (25, 24) // controllers -> tcb_rot
            | (25, 21) // controllers -> linear_pos
            | (25, 23) // controllers -> slerp_rot
            | (24, 20) // tcb_rot -> tcb_key
            | (24, 23) // tcb_rot -> slerp_rot key
            | (21, 19) // linear_pos -> linear_key
            | (31, 32) // lod_controls -> lod_control
            | (36, 37) // distance_levels -> distance_level
            | (38, 39) // sub_objects -> sub_object
            | (42, 43) // geometry_nodes -> geometry_node
            | (47, 46) // vtx_states -> vtx_state
            | (50, 48) // vertices -> vertex
            | (52, 51) // vertex_sets -> vertex_set
            | (53, 56) // primitives -> prim_state_idx
            | (53, 60) // primitives -> indexed_trilist
            | (55, 54) // prim_states -> prim_state
            | (60, 63) // indexed_trilist -> vertex_idxs
            | (60, 6) // indexed_trilist -> normal_idxs
            | (60, 64) // indexed_trilist -> flags
            | (66, 65) // matrices -> matrix
            | (68, 69) // volumes -> vol_sphere
            | (72, 129) // shader_names -> named_shader
            | (74, 125) // texture_filter_names -> named_filter_mode
            | (79, 80) // light_model_cfgs -> light_model_cfg
            | (80, 81) // light_model_cfg -> uv_ops
    )
}

#[cfg(test)]
mod tests {
    use crate::ShapeFile;
    use crate::msts_simisa::{SimisaPayload, decode_simisa_container};
    use crate::shape_binary::binary_shape_to_ascii;

    fn binary_block(token: u16, payload: &[u8]) -> Vec<u8> {
        binary_block_with_label(token, "", payload)
    }

    fn binary_block_with_label(token: u16, label: &str, payload: &[u8]) -> Vec<u8> {
        let label_utf16: Vec<u16> = label.encode_utf16().collect();
        let mut bytes = Vec::with_capacity(9 + label_utf16.len() * 2 + payload.len());
        bytes.extend_from_slice(&token.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes
            .extend_from_slice(&((payload.len() + 1 + label_utf16.len() * 2) as u32).to_le_bytes());
        bytes.push(label_utf16.len() as u8);
        for code_unit in label_utf16 {
            bytes.extend_from_slice(&code_unit.to_le_bytes());
        }
        bytes.extend_from_slice(payload);
        bytes
    }

    #[test]
    fn binary_shape_keeps_anonymous_matrices_in_134_slot_native_hierarchy() {
        // Representative native layout: eleven unnamed matrices occur before
        // the later bogie/collector slots. Empty labels are valid in OR 1.6.1.
        const COUNT: usize = 134;
        let unnamed = [8, 17, 19, 20, 21, 26, 35, 54, 55, 60, 72];
        let mut matrix_table = (COUNT as u32).to_le_bytes().to_vec();
        for index in 0..COUNT {
            let mut coefficients = Vec::new();
            for value in [
                1_f32,
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                1.,
                index as f32,
                1.,
                index as f32 * 0.25,
            ] {
                coefficients.extend_from_slice(&value.to_le_bytes());
            }
            let name = if unnamed.contains(&index) {
                String::new()
            } else {
                format!("NODE{index}")
            };
            matrix_table.extend(binary_block_with_label(65, &name, &coefficients));
        }
        let mut shape_body = binary_block(66, &matrix_table);
        let mut vertex_states = 1u32.to_le_bytes().to_vec();
        let native_state: Vec<u8> = [0_i32, 133, -5, 0]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        vertex_states.extend(binary_block(46, &native_state));
        shape_body.extend(binary_block(47, &vertex_states));
        let mut hierarchy = (COUNT as u32).to_le_bytes().to_vec();
        let parents: Vec<i32> = (0..COUNT)
            .map(|index| match index {
                0 => -1,
                115..=116 => 114,
                _ => 0,
            })
            .collect();
        hierarchy.extend(parents.iter().copied().flat_map(i32::to_le_bytes));
        let header = [
            binary_block(35, &2000_f32.to_le_bytes()),
            binary_block(67, &hierarchy),
        ]
        .concat();
        let level = binary_block(37, &binary_block(34, &header));
        let levels = [1u32.to_le_bytes().to_vec(), level].concat();
        let control = binary_block(32, &binary_block(36, &levels));
        let controls = [1u32.to_le_bytes().to_vec(), control].concat();
        shape_body.extend(binary_block(31, &controls));
        let payload = SimisaPayload {
            bytes: binary_block(71, &shape_body),
            is_text: false,
            data_offset: 0,
            token_offset: 0,
        };
        let shape = crate::shape_from_binary_payload(&payload).unwrap();
        assert_eq!(shape.matrices.len(), COUNT);
        assert_eq!(shape.lod_controls[0].distance_levels[0].hierarchy, parents);
        for (index, matrix) in shape.matrices.iter().enumerate() {
            assert_eq!(
                matrix.name,
                if unnamed.contains(&index) {
                    String::new()
                } else {
                    format!("NODE{index}")
                }
            );
            assert_eq!(
                matrix.matrix.rows[3],
                [index as f64, 1., index as f64 * 0.25]
            );
        }
        // A primitive's vertex state still addresses the authored final slot,
        // rather than a shifted earlier transform or an out-of-range identity.
        assert_eq!(shape.vtx_states[0].matrix_idx, 133);
        assert_eq!(shape.matrices[133].name, "NODE133");
        assert_eq!(shape.matrices[133].matrix.rows[3], [133., 1., 33.25]);
    }

    #[test]
    fn minimal_ascii_shape_still_parses_via_container() {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/minimal.s"),
        )
        .unwrap();
        let payload = decode_simisa_container(&bytes).unwrap();
        assert!(payload.is_text);
    }

    #[test]
    fn binary_world_static_animation_flag_survives_text_bridge() {
        for mask in [0x0008_0000u32, 0x0009_e000, 0x8009_e000] {
            // Native WORLD uses a token offset of 300 (JINX0w1b), unlike shapes.
            let flags = binary_block(104, &mask.to_le_bytes());
            let position = binary_block(97, &[0u8; 12]);
            let mut qdir = vec![0u8; 12];
            qdir.extend_from_slice(&1f32.to_le_bytes());
            let object = binary_block(3, &[flags, position, binary_block(645, &qdir)].concat());
            let payload = SimisaPayload {
                bytes: binary_block(75, &object),
                is_text: false,
                data_offset: 0,
                token_offset: 300,
            };
            let text = binary_shape_to_ascii(&payload).unwrap();
            let ast = crate::parser::parse_from_first_paren(&text).unwrap();
            let world = crate::WorldFile::from_ast(&ast, 0, 0);
            assert_eq!(world.items.len(), 1);
            assert!(world.items[0].has_loop_animation());
            match world.items[0] {
                crate::WorldItem::Static { static_flags, .. } => assert_eq!(static_flags, mask),
                _ => panic!("expected Static"),
            }
        }
    }

    #[test]
    fn binary_labels_with_quotes_and_backslashes_survive_text_bridge() {
        let label = "wagon\\body\"named\"";
        let payload = SimisaPayload {
            bytes: binary_block_with_label(71, label, &[]),
            is_text: false,
            data_offset: 0,
            token_offset: 0,
        };
        let text = binary_shape_to_ascii(&payload).unwrap();
        let ast = crate::parser::parse_first(&text).unwrap();
        let crate::ast::Ast::List(items) = ast else {
            panic!("shape root")
        };
        assert_eq!(
            items[1],
            crate::ast::Ast::Atom(crate::ast::Atom::String(label.into()))
        );
    }

    #[test]
    fn core_token_catalog_matches_open_rails_ids() {
        assert_eq!(super::token_name(19), "linear_key");
        assert_eq!(super::token_name(20), "tcb_key");
        assert_eq!(super::token_name(23), "slerp_rot");
        assert_eq!(super::token_name(29), "animations");
        assert_eq!(super::token_name(90), "uv_op_user_transform");
        assert_eq!(super::token_name(99), "io_dev");
        assert_eq!(super::token_name(101), "sguid");
        assert_eq!(super::token_name(103), "dlev_cfg");
        assert_eq!(super::token_name(125), "named_filter_mode");
        assert_eq!(super::token_name(129), "named_shader");

        assert!(super::is_known_binary_token(29, 0));
        assert!(super::is_known_binary_token(90, 0));
        assert!(!super::is_known_binary_token(99, 0));
        assert!(!super::is_known_binary_token(101, 0));
        assert!(!super::is_known_binary_token(103, 0));

        let admitted_shape = (0..=131)
            .filter(|id| super::is_known_binary_token(*id, 0))
            .count();
        assert_eq!(admitted_shape, 93);

        let admitted_world: Vec<_> = (300..=1563)
            .filter(|id| super::is_known_binary_token(*id, 300))
            .collect();
        let named_world = admitted_world
            .iter()
            .filter(|id| !super::token_name(**id).starts_with('_'))
            .count();
        assert_eq!(admitted_world.len(), 175);
        assert_eq!(named_world, 68);
    }

    #[test]
    fn binary_shape_preserves_optional_animations_block() {
        let mut shape_payload = Vec::new();
        // Open Rails reads 17 mandatory shape children before the optional
        // animations block. Empty shape_header blocks are enough to exercise
        // the binary block boundary logic here.
        for _ in 0..17 {
            shape_payload.extend(binary_block(70, &[]));
        }

        let mut key_payload = Vec::new();
        key_payload.extend_from_slice(&7u32.to_le_bytes());
        for value in [0.0f32, 0.25, -0.5, 0.75] {
            key_payload.extend_from_slice(&value.to_le_bytes());
        }
        let key = binary_block(23, &key_payload);
        let mut tcb_payload = 1u32.to_le_bytes().to_vec();
        tcb_payload.extend(key);
        let tcb = binary_block(24, &tcb_payload);
        let mut controllers_payload = 1u32.to_le_bytes().to_vec();
        controllers_payload.extend(tcb);
        let controllers = binary_block(25, &controllers_payload);
        let anim_node = binary_block_with_label(26, "LEVER", &controllers);
        let mut nodes_payload = 1u32.to_le_bytes().to_vec();
        nodes_payload.extend(anim_node);
        let nodes = binary_block(27, &nodes_payload);
        let mut animation_payload = Vec::new();
        animation_payload.extend_from_slice(&12u32.to_le_bytes());
        animation_payload.extend_from_slice(&30u32.to_le_bytes());
        animation_payload.extend(nodes);
        let animation = binary_block(28, &animation_payload);
        let mut animations_payload = 1u32.to_le_bytes().to_vec();
        animations_payload.extend(animation);
        shape_payload.extend(binary_block(
            super::ANIMATIONS_TOKEN_ID as u16,
            &animations_payload,
        ));
        let root = binary_block(71, &shape_payload);
        let payload = SimisaPayload {
            bytes: root,
            is_text: false,
            data_offset: 0,
            token_offset: 0,
        };

        let ascii = binary_shape_to_ascii(&payload).expect("decode binary shape");
        assert!(
            ascii.contains("( animations 1 ( animation 12 30"),
            "optional token 29 block was dropped: {ascii}"
        );
        assert!(
            ascii.contains("( tcb_rot 1 ( slerp_rot 7 0 0.250000 -0.500000 0.750000 )"),
            "mixed integer/float animation key was decoded incorrectly: {ascii}"
        );
    }

    #[test]
    #[ignore = "requires OPENRAILSRS_PRIVATE_VISUALS with the original Pullman"]
    fn dmb_sa_exterior_vertex_uv_indices_diversity() {
        let path = std::path::PathBuf::from(
            std::env::var_os("OPENRAILSRS_PRIVATE_VISUALS").expect("private visual archive"),
        )
        .join("examples/chiltern/trains/RF_Blue_Pullman/SHAPES/RF_WP_DMBSA.s");
        let shape = ShapeFile::from_path(&path).expect("parse");
        let level = &shape.lod_controls[0].distance_levels[0];
        let mut uv_idx_set = std::collections::HashSet::new();
        for sub in &level.sub_objects {
            for v in &sub.vertices {
                if let Some(&ui) = v.uv_indices.first()
                    && ui >= 0
                {
                    uv_idx_set.insert(ui);
                }
            }
        }
        assert!(
            uv_idx_set.len() > 100,
            "exterior shape should have many UV indices, got {}",
            uv_idx_set.len()
        );
    }

    #[test]
    fn pullman_cab_vertex_uv_indices_are_populated() {
        let path = std::path::PathBuf::from(
            "/home/cristian/Documentos/Open Rails/Content/Chiltern/TRAINS/TRAINSET/RF_Blue_Pullman/Cabview3d/PULLMAN_GR.s",
        );
        if !path.is_file() {
            return;
        }
        let shape = ShapeFile::from_path(&path).expect("parse cab");
        let level = shape.lod_controls[0]
            .distance_levels
            .iter()
            .min_by(|a, b| {
                a.selection_m
                    .partial_cmp(&b.selection_m)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .expect("lod");
        let mut uv_idx_set = std::collections::HashSet::new();
        for sub in &level.sub_objects {
            for v in &sub.vertices {
                if let Some(&ui) = v.uv_indices.first()
                    && ui >= 0
                {
                    uv_idx_set.insert(ui);
                }
            }
        }
        assert!(
            uv_idx_set.len() > 1000,
            "cab shape should have many distinct UV indices, got {}",
            uv_idx_set.len()
        );
    }

    #[test]
    fn chiltern_tree_shape_vertex_indices_are_sane() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/chiltern/SHAPES/POPLAR15.S");
        if !path.is_file() {
            return;
        }
        let shape = ShapeFile::from_path(&path).expect("parse POPLAR15");
        let prim = &shape.lod_controls[0].distance_levels[0].sub_objects[0].primitives[0];
        assert!(
            prim.vertex_indices.iter().all(|&idx| idx < 16),
            "tree shape vertex indices must be small table indices, got {:?}",
            prim.vertex_indices
        );
    }

    #[test]
    fn parse_shape_with_animations() {
        let ascii = r#"
        SIMISA@@@@@@@@@@JINX0s1t______

        ( shape
            ( animations 1
                ( animation 30 30
                    ( anim_nodes 1
                        ( anim_node "BOGIE1"
                            ( controllers 1
                                ( linear_pos 2
                                    ( linear_key 0.0 1.0 2.0 3.0 )
                                    ( linear_key 1.0 4.0 5.0 6.0 )
                                )
                            )
                        )
                    )
                )
            )
        )
        "#;
        let ast = crate::parser::parse_first_from_first_paren(ascii).expect("parse AST");
        let shape = ShapeFile::from_ast(&ast).expect("parse ShapeFile");
        assert_eq!(shape.animations.len(), 1);
        let anim = &shape.animations[0];
        assert_eq!(anim.frame_count, 30);
        assert_eq!(anim.frame_rate, 30);
        assert_eq!(anim.nodes.len(), 1);
        let node = &anim.nodes[0];
        assert_eq!(node.name, "BOGIE1");
        assert_eq!(node.controllers.len(), 1);
        match &node.controllers[0] {
            crate::AnimController::LinearPos { keys } => {
                assert_eq!(keys.len(), 2);
                assert_eq!(keys[0], (0.0, [1.0, 2.0, 3.0]));
                assert_eq!(keys[1], (1.0, [4.0, 5.0, 6.0]));
            }
            _ => panic!("Expected LinearPos controller"),
        }
    }

    #[test]
    fn parse_open_rails_slerp_keys_inside_tcb_controller() {
        let ascii = r#"
        ( shape
            ( animations 1
                ( animation 12 30
                    ( anim_nodes 1
                        ( anim_node "LEVER"
                            ( controllers 1
                                ( tcb_rot 2
                                    ( slerp_rot 0 0.0 0.0 0.0 1.0 )
                                    ( slerp_rot 7 0.0 0.25 -0.5 0.75 )
                                )
                            )
                        )
                    )
                )
            )
        )
        "#;
        let ast = crate::parser::parse_first_from_first_paren(ascii).expect("parse AST");
        let shape = ShapeFile::from_ast(&ast).expect("parse ShapeFile");
        let controller = &shape.animations[0].nodes[0].controllers[0];
        match controller {
            crate::AnimController::SlerpRot { keys } => {
                assert_eq!(keys.len(), 2);
                assert_eq!(keys[0], (0.0, [0.0, 0.0, 0.0, 1.0]));
                assert_eq!(keys[1], (7.0, [0.0, 0.25, -0.5, 0.75]));
            }
            other => panic!("expected Open Rails slerp controller, got {other:?}"),
        }
    }

    #[test]
    fn pullman_cab_geometry_and_anim_diagnostics() {
        let path = std::path::PathBuf::from(
            "/home/cristian/Documentos/Open Rails/Content/Chiltern/TRAINS/TRAINSET/RF_Blue_Pullman/Cabview3d/PULLMAN_GR.s",
        );
        if !path.is_file() {
            return;
        }
        let shape = ShapeFile::from_path(&path).expect("parse cab");
        eprintln!(
            "Pullman: matrices={} animations={} anim_nodes={}",
            shape.matrices.len(),
            shape.animations.len(),
            shape.animations.first().map(|a| a.nodes.len()).unwrap_or(0)
        );
        if let Some(anim) = shape.animations.first() {
            for (i, node) in anim.nodes.iter().enumerate() {
                if !node.controllers.is_empty() {
                    eprintln!(
                        "  anim_node {i} {} ctrl={}",
                        node.name,
                        node.controllers.len()
                    );
                }
            }
        }
        let payload = crate::msts_simisa::decode_simisa_container(&std::fs::read(&path).unwrap())
            .expect("decode");
        let ascii = binary_shape_to_ascii(&payload).expect("ascii");
        eprintln!(
            "ascii has geometry_node_map={}",
            ascii.contains("geometry_node_map")
        );
        eprintln!("ascii has animations={}", ascii.contains("animations"));
        // Dump geometry_node_map per sub_object from raw ASCII.
        for (sub_idx, chunk) in ascii.split("( sub_object").skip(1).enumerate() {
            if let Some(map_start) = chunk.find("( geometry_node_map") {
                let rest = &chunk[map_start..];
                if let Some(end) = rest.find(')') {
                    let inner = &rest["( geometry_node_map".len()..end];
                    let nums: Vec<i32> = inner
                        .split_whitespace()
                        .filter_map(|s| s.parse().ok())
                        .collect();
                    if nums.len() > 1 {
                        let count = nums[0] as usize;
                        let values = &nums[1..];
                        let active: Vec<(usize, i32)> = values
                            .iter()
                            .take(count)
                            .enumerate()
                            .filter(|(_, v)| **v >= 0)
                            .map(|(i, &v)| (i, v))
                            .collect();
                        if !active.is_empty() {
                            eprintln!("sub_object {sub_idx} geometry_node_map active: {active:?}");
                        }
                    }
                }
            }
        }
        for (n, _chunk) in ascii.match_indices("geometry_node_map") {
            let snippet = &ascii[n..n + 80.min(ascii.len() - n)];
            eprintln!("gnm@{n}: {snippet}");
            if n > 50000 {
                break;
            }
        }
        if let Some(level) = shape
            .lod_controls
            .first()
            .and_then(|c| c.distance_levels.first())
        {
            eprintln!("hierarchy: {:?}", level.hierarchy);
        }
        // #172: vtx_state imatrix must decode as i32 (not f32→format_float→0).
        assert!(
            shape.vtx_states.len() >= 20,
            "Pullman cab expected ≥20 vtx_states, got {}",
            shape.vtx_states.len()
        );
        assert_eq!(
            shape.vtx_states[10].matrix_idx, 8,
            "vtx_state[10] should be THROTTLE (M8), got {}",
            shape.vtx_states[10].matrix_idx
        );
        assert_eq!(
            shape.vtx_states[19].matrix_idx, 17,
            "vtx_state[19] should be M17, got {}",
            shape.vtx_states[19].matrix_idx
        );
        let non_main = shape.vtx_states.iter().filter(|v| v.matrix_idx > 0).count();
        assert!(
            non_main >= 17,
            "expected authored non-MAIN vtx_states, got {non_main} (parser still reading i32 as f32?)"
        );
    }

    #[test]
    fn chiltern_water_column_has_animations_if_present() {
        let path = std::path::PathBuf::from(
            "/home/cristian/Documentos/Open Rails/Content/Chiltern/ROUTES/Chiltern/SHAPES/RF_GW_WaterColumn.s",
        );
        if !path.is_file() {
            eprintln!("skip: RF_GW_WaterColumn.s no disponible");
            return;
        }
        let shape = ShapeFile::from_path(&path).expect("parse water column");
        eprintln!(
            "water column: matrices={} animations={}",
            shape.matrices.len(),
            shape.animations.len()
        );
    }

    #[test]
    fn chiltern_water_column_shape_child_tokens() {
        let path = std::path::PathBuf::from(
            "/home/cristian/Documentos/Open Rails/Content/Chiltern/ROUTES/Chiltern/SHAPES/RF_GW_WaterColumn.s",
        );
        if !path.is_file() {
            return;
        }
        let bytes = std::fs::read(&path).unwrap();
        let payload = crate::msts_simisa::decode_simisa_container(&bytes).unwrap();
        let data = &payload.bytes[payload.data_offset..];
        // root shape block header
        if data.len() < 8 {
            return;
        }
        let root_tok = u16::from_le_bytes([data[0], data[1]]) as i32 + payload.token_offset;
        let root_rem = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        eprintln!("root token={root_tok} rem={root_rem}");
        let mut pos = 8 + 1 + (data[8] as usize) * 2; // skip label
        let block_end = 8 + root_rem;
        let mut children = Vec::new();
        while pos + 8 <= block_end && pos + 8 <= data.len() {
            let tok = u16::from_le_bytes([data[pos], data[pos + 1]]) as i32 + payload.token_offset;
            let rem =
                u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                    as usize;
            if rem == 0 || rem > block_end.saturating_sub(pos) {
                break;
            }
            children.push(tok);
            let label_len = data.get(pos + 8).copied().unwrap_or(0) as usize;
            pos += 8 + 1 + label_len * 2 + rem;
        }
        eprintln!("shape children: {children:?}");
    }
}
