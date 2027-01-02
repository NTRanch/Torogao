## blender export (blender version 2.5x and higher)
## created by voodoo camera tracker - www.digilab.uni-hannover.de

import bpy
import mathutils

scene = bpy.context.scene
dummy = bpy.data.objects.new('voodoo_scene', None)
dummy.location = (0.0, 0.0, 0.0)
dummy.rotation_euler = (-3.141593/2, 0.0, 0.0)
dummy.scale = (0.2, 0.2, 0.2)
scene.objects.link(dummy)
data = bpy.data.cameras.new('voodoo_render_cam')
vcam = bpy.data.objects.new('voodoo_render_cam', data)
data.lens = 35.0
data.shift_x = 0.0
data.shift_y = 0.0
data.clip_start = 0.1
data.clip_end = 1000.0
scene.objects.link(vcam)
vcam.parent = dummy

#Camera Parameters
scene.set_frame(0)
vcam.data.lens = 40.000000
vcam.matrix_world = mathutils.Matrix([[1.000000, 0.000000, 0.000000, 0.000000], [0.000000, -1.000000, 0.000000, 0.000000], [0.000000, 0.000000, -1.000000, 0.000000], [0.000000, -0.900000, 1.000000, 1.000000]])
vcam.keyframe_insert('location')
scene.set_frame(1)
vcam.data.lens = 40.500000
vcam.matrix_world = mathutils.Matrix([[1.000000, 0.000000, 0.000000, 0.000000], [0.000000, -1.000000, 0.000000, 0.000000], [0.000000, 0.000000, -1.000000, 0.000000], [0.100000, -0.850000, 0.980000, 1.000000]])
vcam.keyframe_insert('location')
scene.set_frame(3)
vcam.data.lens = 41.500000
vcam.matrix_world = mathutils.Matrix([[1.000000, 0.000000, 0.000000, 0.000000], [0.000000, -1.000000, 0.000000, 0.000000], [0.000000, 0.000000, -1.000000, 0.000000], [0.300000, -0.750000, 0.940000, 1.000000]])
vcam.keyframe_insert('location')
