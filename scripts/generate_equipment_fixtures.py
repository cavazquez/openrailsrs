#!/usr/bin/env python3
"""Regenerate owned MSTS meshes used by equipment acceptance, without author assets."""
from pathlib import Path
import math
ROOT=Path(__file__).resolve().parents[1]
def body():
 faces=[
 ('MAIN',[[-1.5,.5,-10],[1.5,.5,-10],[1.5,3.4,-10],[-1.5,3.4,-10]]),
 ('MAIN',[[-1.5,.5,10],[-1.5,3.4,10],[1.5,3.4,10],[1.5,.5,10]]),
 ('MAIN',[[-1.5,.5,-10],[-1.5,3.4,-10],[-1.5,3.4,10],[-1.5,.5,10]]),
 ('MAIN',[[1.5,.5,-10],[1.5,.5,10],[1.5,3.4,10],[1.5,3.4,-10]]),
 ('MAIN',[[-1.5,3.4,-10],[1.5,3.4,-10],[1.5,3.4,10],[-1.5,3.4,10]]),
 ('MAIN',[[-1.5,.5,-10],[-1.5,.5,10],[1.5,.5,10],[1.5,.5,-10]])]
 return [(name,list(reversed(vertices))) for name,vertices in faces]
def shape(path,parts,animation,texture,*,face_uvs=None):
 if face_uvs is not None and len(face_uvs) != len(parts):
  raise ValueError("Each coloured face needs one swatch")
 names=list(dict.fromkeys(n for n,_ in parts));points=[p for _,v in parts for p in v]
 normals=[]
 for _,vertices in parts:
  a=[vertices[1][axis]-vertices[0][axis] for axis in range(3)]
  b=[vertices[2][axis]-vertices[0][axis] for axis in range(3)]
  normal=[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]]
  length=math.sqrt(sum(value*value for value in normal))
  if length<=1e-9:raise ValueError('Owned fixture contains a degenerate face')
  normals.append([value/length for value in normal])
 s='SIMISA@@@@@@@@@@JINX0s1t______\n(shape (shape_header 1 0) (shader_names 1 "TexDiff") (texture_filenames 1 "'+texture+'") (textures 1 (texture 0 0 0 0))\n'
 s+=f'(points {len(points)} '+''.join('(point '+' '.join(map(str,p))+')' for p in points)+')\n'
 if face_uvs is not None:
  swatches=list(dict.fromkeys(face_uvs))
  s+=f'(uv_points {len(swatches)} '+''.join(f'(uv_point {u} {v})' for u,v in swatches)+') '
 else:
  s+='(uv_points 4 (uv_point 0 0) (uv_point 1 0) (uv_point 1 1) (uv_point 0 1)) '
 s+=f'(normals {len(normals)} '+''.join('(vector '+' '.join(map(str,normal))+')' for normal in normals)+')\n'
 count=len(names)
 s+=f'(matrices {count} '+''.join(f'(matrix "{n}" 1 0 0 0 1 0 0 0 1 0 0 0)' for n in names)+f') (vtx_states {count} '+''.join(f'(vtx_state 0 {i} -5 0)' for i in range(count))+')\n'
 s+=f'(prim_states {count} '+''.join(f'(prim_state "part{i}" 0 0 (tex_idxs 1 0) 0 {i} 0 0 1)' for i in range(count))+')\n'
 s+=f'(lod_controls 1 (lod_control (distance_levels_header) (distance_levels 1 (distance_level (distance_level_header (dlevel_selection 2000) (hierarchy {count} -1 '+('0 '*(count-1))+')) (sub_objects '+str(len(parts))+' '
 for i,(name,vertices) in enumerate(parts):
  m=names.index(name)
  uv=swatches.index(face_uvs[i]) if face_uvs is not None else None
  s+='(sub_object (vertices 4 '+''.join(f'(vertex {m} {i*4+j} {i} (vertex_uvs 1 {j if uv is None else uv}))' for j in range(4))+f') (primitives 1 (prim_state_idx {m}) (indexed_trilist (vertex_idxs 6 0 1 2 0 2 3))))'
 s+=')))))\n'+f'(animations 1 (animation 17 16 (anim_nodes {count} '
 for n in names:
  if n in animation:
   delta=' '.join(map(str,animation[n]));s+=f'(anim_node "{n}" (controllers 1 (linear_pos (linear_key 0 0 0 0) (linear_key 16 {delta}))))'
  else:s+=f'(anim_node "{n}" (controllers 0))'
 s+=')))\n)\n';path.write_text(s)
def main():
 from generate_riverside import generate
 generate(ROOT/'examples/electric_supply')
 coach=body()+[('DOOR_D',[[-1.52,.5,-8],[-1.52,2.9,-8],[-1.52,2.9,-6],[-1.52,.5,-6]]),('DOOR_A',[[1.52,.5,-8],[1.52,.5,-6],[1.52,2.9,-6],[1.52,2.9,-8]])]
 coach=[(n,v if n=='MAIN' else list(reversed(v))) for n,v in coach]
 shape(ROOT/'examples/player_lab/vehicles/coach.s',coach,{'DOOR_D':[0,0,1.5],'DOOR_A':[0,0,-1.5]},'lab.ace')

 # Reuse only the repository's owned terrain for playable equipment laboratories.
 # Their graph, electrical sectors and rolling stock remain scenario-specific.
 import shutil
 dst = ROOT/'examples/traction_operation/route'
 for folder in ['TERRAIN', 'TERRTEX', 'WORLD', 'SHAPES', 'TEXTURES']:
  shutil.copytree(ROOT/'examples/player_lab/route'/folder, dst/folder, dirs_exist_ok=True)
 (dst/'equipment.trk').write_text(
  'SIMISA@@@@@@@@@@JINX0r0t______\nTr_RouteFile ( RouteID ( "equipment_traction_operation" ) '
  'Name ( "Laboratorio propio de equipos" ) Electrified ( Off ) '
  'MaxLineVoltage ( 25000 ) OverheadWireHeight ( 5.3 ) )\n')

if __name__ == "__main__":
 main()
