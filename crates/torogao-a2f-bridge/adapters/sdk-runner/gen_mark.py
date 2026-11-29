import os
from os.path import join as opj
import gen_sample_data as g
g.regression_gen_data(source_model=opj("audio2face-3d-v2.3-mark"), custom_folder_name="mark")
print("MARK GEN DONE")
