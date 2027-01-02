# blender export 
# created by voodoo camera tracker - www.digilab.uni-hannover.de
# Creation date: Fri Jun 20 20:57:28 2008
# USAGE: load this python script into Blender's text editor and execute the script with ALT-P
#        use the 'voodoo_render_cam' for rendering your scene
#        use the helper object 'voodoo_scene' to rotate, translate and scale the scene

import Blender
from Blender import Camera, Object, Scene, NMesh
from Blender import Mathutils
from Blender.Mathutils import *
cur = Scene.getCurrent()

#Camera Parameters
c0001 = Camera.New('persp')
c0001.lens = 39.123949
o0001 = Object.New('Camera')
o0001.name = "voodoo_cam1"
o0001.setMatrix(Mathutils.Matrix([1.000000,0.000000,0.000000,0.000000], [0.000000,-1.000000,0.000000,0.000000], [0.000000,0.000000,-1.000000,0.000000], [0.000000,0.000000,0.000000,1.000000])) 
o0001.link(c0001)
cur.link(o0001)

c0002 = Camera.New('persp')
c0002.lens = 39.177930
o0002 = Object.New('Camera')
