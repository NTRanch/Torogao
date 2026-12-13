"""torogao-owned nvdiffrast stub (fail-closed).

This package exists so that ``import nvdiffrast`` inside the TRELLIS.2
tree resolves to a torogao-owned stub whose raster entry points RAISE if
called, instead of the real (absent, deliberately uninstalled) nvdiffrast
package. It is placed on the runner's own sys.path by trellis2_runner.py
only; it is never installed into any environment (CP-6 cleanliness: the
bare venv must still fail ``import nvdiffrast``).

Why: o_voxel's ``postprocess`` module imports ``nvdiffrast.torch``
unguarded at module import time, so the TRELLIS.2 convert chain cannot
even be imported without *something* named nvdiffrast. The runner never
calls a raster entry point (``postprocess.to_glb`` is forbidden by the
Tier B plan); if any code path ever does, this stub turns it into a
loud, named failure instead of a silent wrong result.
"""

__torogao_stub__ = True

__all__ = ["torch"]
