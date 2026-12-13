"""Fail-closed stand-ins for ``nvdiffrast.torch`` entry points.

Every callable in this module raises :class:`NvdiffrastStubbedError`.
The TRELLIS.2 runner (trellis2_runner.py) proves this property with a
positive control in the same session shape as a real run before any
pipeline work happens.
"""

__torogao_stub__ = True


class NvdiffrastStubbedError(RuntimeError):
    """Raised when a stubbed nvdiffrast raster entry point is called."""


def _raise(name):
    raise NvdiffrastStubbedError(
        "nvdiffrast stub: '%s' was called, but nvdiffrast is deliberately "
        "not installed in the trellis2-native environment. The runner's "
        "convert chain must never rasterize (postprocess.to_glb is "
        "forbidden by the Tier B plan); reaching this call is a defect. "
        "See crates/torogao-meshfit/tools/trellis2-native/README.md." % name
    )


class RasterizeCudaContext:
    """Stand-in for nvdiffrast.torch.RasterizeCudaContext (raises)."""

    def __init__(self, *args, **kwargs):
        _raise("RasterizeCudaContext")


class RasterizeGLContext:
    """Stand-in for nvdiffrast.torch.RasterizeGLContext (raises)."""

    def __init__(self, *args, **kwargs):
        _raise("RasterizeGLContext")


def rasterize(*args, **kwargs):
    _raise("rasterize")


def interpolate(*args, **kwargs):
    _raise("interpolate")


def texture(*args, **kwargs):
    _raise("texture")


def antialias(*args, **kwargs):
    _raise("antialias")


def interpolate_backward(*args, **kwargs):
    _raise("interpolate_backward")


def texture_backward(*args, **kwargs):
    _raise("texture_backward")


def antialias_backward(*args, **kwargs):
    _raise("antialias_backward")


def __getattr__(name):
    # Any other nvdiffrast.torch attribute resolves to a raising callable,
    # so an unlisted entry point still fails closed instead of leaking an
    # AttributeError that calling code might swallow.
    if name.startswith("__"):
        raise AttributeError(name)

    def _raiser(*args, **kwargs):
        _raise(name)

    return _raiser
