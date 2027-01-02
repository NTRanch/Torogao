## blender export (blender version 2.5x and higher)
## created by voodoo camera tracker - www.digilab.uni-hannover.de
## Creation date: Tue Dec  9 09:00:00 2026
## USAGE: load this python script into Blender's text editor and execute the script with ALT-P
## use the 'voodoo_render_cam' for rendering your scene
## use the helper object 'voodoo_scene' to rotate, translate and scale the scene

import bpy
import mathutils

scene = bpy.context.scene
dummy = bpy.data.objects.new('voodoo_scene', None)
dummy.location = (0.0, 0.0, 0.0)
dummy.rotation_euler = (-3.141593/2, 0.0, 0.0)
dummy.scale = (0.2, 0.2, 0.2)
scene.objects.link(dummy)
data = bpy.data.cameras.new('voodoo_render_cam')
data.lens_unit = 'DEGREES'
vcam = bpy.data.objects.new('voodoo_render_cam', data)
vcam.location = (0.0, 0.0, 0.0)
vcam.rotation_euler = (0.0, 0.0, 0.0)
vcam.scale = (1.0, 1.0, 1.0)
data.lens = 35.0
data.shift_x = 0.01
data.shift_y = -0.02
data.dof_distance = 0.0
data.clip_start = 0.1
data.clip_end = 500.0
data.draw_size = 0.5
scene.objects.link(vcam)
vcam.parent = dummy
data = bpy.data.meshes.new('voodoo_FP3D_cloud')
mesh = bpy.data.objects.new('voodoo_FP3D_cloud', data)
mesh.location = (0.0, 0.0, 0.0)
mesh.rotation_euler = (0.0, 0.0, 0.0)
mesh.scale = (1.0, 1.0, 1.0)
scene.objects.link(mesh)
mesh.parent = dummy
verts = []
verts.append((0.000000, 0.000000, 0.000000))
verts.append((1.000000, 0.000000, 0.000000))
verts.append((0.000000, 1.000000, 0.000000))
verts.append((0.000000, 0.000000, 1.000000))
verts.append((0.500000, 0.500000, 0.500000))
verts.append((-1.250000, 2.500000, -0.750000))
data.from_pydata(verts, [], [])

#Camera Parameters
scene.set_frame(0)
vcam.data.lens = 40.000000
vcam.matrix_world = mathutils.Matrix([[1.000000, 0.000000, 0.000000, 0.000000], [0.000000, -1.000000, 0.000000, 0.000000], [0.000000, -0.000000, -1.000000, 0.000000], [0.000000, -0.900000, 1.000000, 1.000000]])
vcam.keyframe_insert('location')
vcam.keyframe_insert('scale')
vcam.keyframe_insert('rotation_euler')
vcam.data.keyframe_insert('lens')
scene.set_frame(1)
vcam.data.lens = 40.500000
vcam.matrix_world = mathutils.Matrix([[0.999950, -0.000050, 0.010000, 0.000000], [0.000000, -0.999988, -0.005000, 0.000000], [0.010000, 0.005000, -0.999938, 0.000000], [0.100000, -0.850000, 0.980000, 1.000000]])
vcam.keyframe_insert('location')
vcam.keyframe_insert('scale')
vcam.keyframe_insert('rotation_euler')
vcam.data.keyframe_insert('lens')
scene.set_frame(2)
vcam.data.lens = 41.000000
vcam.matrix_world = mathutils.Matrix([[0.999800, -0.000200, 0.019998, 0.000000], [0.000000, -0.999950, -0.010000, 0.000000], [0.019999, 0.009998, -0.999750, 0.000000], [0.200000, -0.800000, 0.960000, 1.000000]])
vcam.keyframe_insert('location')
vcam.keyframe_insert('scale')
vcam.keyframe_insert('rotation_euler')
vcam.data.keyframe_insert('lens')
scene.set_frame(3)
vcam.data.lens = 41.500000
vcam.matrix_world = mathutils.Matrix([[0.999550, -0.000450, 0.029992, 0.000000], [0.000000, -0.999888, -0.014999, 0.000000], [0.029996, 0.014993, -0.999438, 0.000000], [0.300000, -0.750000, 0.940000, 1.000000]])
vcam.keyframe_insert('location')
vcam.keyframe_insert('scale')
vcam.keyframe_insert('rotation_euler')
vcam.data.keyframe_insert('lens')
scene.set_frame(4)
vcam.data.lens = 42.000000
vcam.matrix_world = mathutils.Matrix([[0.999200, -0.000800, 0.039981, 0.000000], [0.000000, -0.999800, -0.019999, 0.000000], [0.039989, 0.019983, -0.999000, 0.000000], [0.400000, -0.700000, 0.920000, 1.000000]])
vcam.keyframe_insert('location')
vcam.keyframe_insert('scale')
vcam.keyframe_insert('rotation_euler')
vcam.data.keyframe_insert('lens')
