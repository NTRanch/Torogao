# census_chamfer.mojo — Mojo GPU kernel for the directional
# nearest-neighbour distances under the M2 Chamfer
# measurement of record (crates/torogao-meshfit/src/
# measure.rs: directional_distances over spatial::PointGrid
# nearest distances; the symmetric mean and the max of the
# two directional p95s are reduced host-side by the Rust
# harness `census_mojo_bench`, transcribing measure.rs's
# mean / percentile95 exactly). Built for the Mojo K3 census
# lane (2026-12-03). NOT wired into meshfit: a measured
# prototype gated against the CPU instrument of record.
#
# Semantics: PointGrid::nearest is an exact nearest (its
# ring walk completes by exact scan under the same win
# rule), so the distance of record for a query is the
# Euclidean f32 distance to the nearest point of the target
# set — which is what this kernel computes by direct scan.
# The squared distances are compared and the square root is
# taken once, on the minimum: IEEE sqrt is monotone, so
# min(sqrt(d2_i)) == sqrt(min(d2_i)) exactly, and the
# winning value is the same number the CPU instrument
# returns. Ties between points do not affect the distance.
#
# Contract
# --------
# Input file (little-endian, written by the harness):
#   [0..8)   u64  count A (1 <= A <= 2^22)
#   [8..16)  u64  count B (1 <= B <= 2^22)
#   then A x 3 x f32 points A, then B x 3 x f32 points B.
#   The file length must match exactly.
# Output file: A x f32 nearest distances A->B, then
# B x f32 nearest distances B->A.
#
# Numerics: f32 throughout, differences and squares in the
# CPU's association order ((dx*dx + dy*dy) + dz*dz). Build
# with --fp-mode contract=off, as with every estate Mojo
# kernel: contraction would change the squared sums' last
# bits for no benefit the gate can certify.
#
# Bounds: counts validated against the file length before
# allocation; one thread per query point; the scan is over
# the file's own target set, nothing else.

from max.gpu import thread_idx, block_idx, block_dim
from max.gpu.host import DeviceContext
from std.sys import argv
from std.time import perf_counter_ns
from std.math import sqrt

comptime MAX_SET = 4194304


def parse_nonnegative_int(s: String) raises -> Int:
    # Bounded argv parse: at most 9 digits, digits only.
    if s.byte_length() < 1 or s.byte_length() > 9:
        raise Error("integer argument out of bounds")
    var v = 0
    for byte in s.as_bytes():
        var d = Int(byte) - 48
        if d < 0 or d > 9:
            raise Error("integer argument is not decimal")
        v = v * 10 + d
    return v


def read_u64[O: Origin](p: Pointer[UInt8, O], off: Int) -> UInt64:
    var v = UInt64(0)
    for k in range(8):
        v |= UInt64(p.unsafe_offset(off + k).unsafe_load()) << UInt64(8 * k)
    return v


def chamfer_kernel(
    src: Pointer[Float32, MutAnyOrigin],
    dst: Pointer[Float32, MutAnyOrigin],
    outp: Pointer[Float32, MutAnyOrigin],
    n_src: Int64,
    n_dst: Int64,
):
    var tid = Int64(block_idx.x) * Int64(block_dim.x) + Int64(thread_idx.x)
    if tid >= n_src:
        return
    var i = Int(tid)
    var sx = src.unsafe_offset(3 * i + 0).unsafe_load()
    var sy = src.unsafe_offset(3 * i + 1).unsafe_load()
    var sz = src.unsafe_offset(3 * i + 2).unsafe_load()
    var best = Float32.MAX
    for j in range(Int(n_dst)):
        var dx = sx - dst.unsafe_offset(3 * j + 0).unsafe_load()
        var dy = sy - dst.unsafe_offset(3 * j + 1).unsafe_load()
        var dz = sz - dst.unsafe_offset(3 * j + 2).unsafe_load()
        var d2 = dx * dx + dy * dy + dz * dz
        if d2 < best:
            best = d2
    outp.unsafe_offset(i).unsafe_store(val=sqrt(best))


def main() raises:
    var args = argv()
    if len(args) != 5:
        raise Error("usage: census_chamfer IN OUT REPS DEVICE_ID")
    var in_path = String(args[1])
    var out_path = String(args[2])
    var reps = parse_nonnegative_int(String(args[3]))
    var device_id = parse_nonnegative_int(String(args[4]))
    if reps < 1 or reps > 1000:
        raise Error("REPS out of bounds (1..1000)")

    var bytes_in: List[UInt8]
    with open(in_path, "r") as f:
        bytes_in = f.read_bytes()
    if len(bytes_in) < 16:
        raise Error("input shorter than the header")
    var bp = bytes_in.unsafe_ptr()
    var n_a = Int(read_u64(bp, 0))
    var n_b = Int(read_u64(bp, 8))
    if n_a < 1 or n_a > MAX_SET or n_b < 1 or n_b > MAX_SET:
        raise Error("set count out of bounds")
    if len(bytes_in) != 16 + (n_a + n_b) * 12:
        raise Error("input length does not match the header counts")

    var out_floats = n_a + n_b

    with DeviceContext(device_id=device_id) as ctx:
        print("device:", ctx.name())
        var dev_a = ctx.enqueue_create_buffer[DType.float32](n_a * 3)
        with dev_a.map_to_host() as mapped:
            for k in range(n_a * 3):
                mapped[k] = (
                    bytes_in.unsafe_ptr()
                    .unsafe_offset(16 + 4 * k)
                    .unsafe_bitcast[Float32]()
                    .unsafe_load()
                )
        var dev_b = ctx.enqueue_create_buffer[DType.float32](n_b * 3)
        with dev_b.map_to_host() as mapped:
            for k in range(n_b * 3):
                mapped[k] = (
                    bytes_in.unsafe_ptr()
                    .unsafe_offset(16 + n_a * 12 + 4 * k)
                    .unsafe_bitcast[Float32]()
                    .unsafe_load()
                )
        var dev_out = ctx.enqueue_create_buffer[DType.float32](out_floats)
        var dev_out_b = ctx.enqueue_create_buffer[DType.float32](n_b)
        var grid_a = (n_a + 255) // 256
        var grid_b = (n_b + 255) // 256

        ctx.enqueue_function[chamfer_kernel](
            dev_a,
            dev_b,
            dev_out,
            Int64(n_a),
            Int64(n_b),
            grid_dim=grid_a,
            block_dim=256,
        )
        ctx.enqueue_function[chamfer_kernel](
            dev_b,
            dev_a,
            dev_out_b,
            Int64(n_b),
            Int64(n_a),
            grid_dim=grid_b,
            block_dim=256,
        )
        ctx.synchronize()

        var times = List[Float64]()
        for _ in range(reps):
            var s = perf_counter_ns()
            ctx.enqueue_function[chamfer_kernel](
                dev_a,
                dev_b,
                dev_out,
                Int64(n_a),
                Int64(n_b),
                grid_dim=grid_a,
                block_dim=256,
            )
            ctx.enqueue_function[chamfer_kernel](
                dev_b,
                dev_a,
                dev_out_b,
                Int64(n_b),
                Int64(n_a),
                grid_dim=grid_b,
                block_dim=256,
            )
            ctx.synchronize()
            var e = perf_counter_ns()
            times.append(Float64(e - s) / 1.0e6)
        for a in range(len(times)):
            for b in range(a + 1, len(times)):
                if times[b] < times[a]:
                    var tmp = times[a]
                    times[a] = times[b]
                    times[b] = tmp
        print("KERNEL_MEDIAN_MS", times[len(times) // 2])
        print("KERNEL_MIN_MS", times[0])

        var host_out = ctx.enqueue_create_host_buffer[DType.float32](out_floats)
        ctx.enqueue_copy(host_out, dev_out)
        var host_out_b = ctx.enqueue_create_host_buffer[DType.float32](n_b)
        ctx.enqueue_copy(host_out_b, dev_out_b)
        ctx.synchronize()
        var out_list = List[UInt8](length=out_floats * 4, fill=0)
        var hout_p = host_out.unsafe_ptr()
        var houtb_p = host_out_b.unsafe_ptr()
        var olist_p = out_list.unsafe_ptr()
        for k in range(n_a):
            olist_p.unsafe_offset(4 * k).unsafe_bitcast[Float32]().unsafe_store(
                val=hout_p.unsafe_offset(k).unsafe_load()
            )
        for k in range(n_b):
            olist_p.unsafe_offset(4 * (n_a + k)).unsafe_bitcast[
                Float32
            ]().unsafe_store(val=houtb_p.unsafe_offset(k).unsafe_load())
        with open(out_path, "w") as f:
            f.write_bytes(out_list)
    print("CENSUS_CHAMFER_DONE", out_floats)
