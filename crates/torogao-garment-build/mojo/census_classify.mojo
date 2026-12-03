# census_classify.mojo — Mojo GPU kernel for the per-shell
# densified-census classification of record (bar G4,
# clothing-harvest AUTHORING-SPEC §2; Owner ruling 2026-12-03,
# ledger L-221). Built for the Mojo K3 census lane (2026-12-03).
# NOT wired into the builder: a measured prototype gated against
# the CPU census of record, point for point. Integration into
# the landed census is a separate gated step.
#
# Semantics (transcribed from the census of record:
# crates/torogao-garment-build/src/build.rs at torogao
# 0e1adb42 — per_shell_clearance, signed_from, shell_winding,
# point_triangle_closest; the CPU SoupGrid is acceleration
# only and its own fallback for unreachable shells is the
# direct search this kernel performs for every shell):
#
#   A point is inside shell S iff BOTH of S's own tests agree:
#   its closest-triangle signed distance to S is negative, and
#   S's generalized winding number at the point exceeds 1/2
#   (Van Oosterom & Strackee solid angles summed over S's
#   triangles in index order; absolute value). Candidate
#   shells are those whose AABB contains the point. Inside,
#   the clearance is the closest-triangle signed distance of
#   the shell giving the minimum per-shell value; a point
#   inside no shell reads the unsigned distance to the
#   closest triangle of the whole soup, positive, no shell
#   named. Ties in the closest search resolve to the lower
#   triangle index, exactly as the CPU win rule (d, ti).
#
# Contract
# --------
# Input file (little-endian, written by the Rust harness
# `census_mojo_bench` in the same crate):
#   [0..8)    u64  point count P   (1 <= P <= 2^24)
#   [8..16)   u64  vertex count V  (1 <= V <= 2^24)
#   [16..24)  u64  triangle count T (1 <= T <= 2^22)
#   [24..32)  u64  shell count S   (1 <= S <= 64)
#   then S x (u64 index_start, u64 index_count) shell ranges
#        (into the index stream, exactly BodySurface part
#        index ranges), S x 6 x f64 shell AABBs (lo xyz, hi
#        xyz, computed by the host exactly as shell_set does:
#        min/max over the shell's indexed f32 positions cast
#        to f64), V x 3 x f32 positions, T x 3 x u32 indices,
#        P x 3 x f32 sample points. The file length must match
#        the header counts exactly; anything else is refused
#        before any allocation.
# Output file: P x 32-byte records, input order:
#   f64 clearance; f64 winding of the minimum-value shell
#   (-1.0 when that shell's sign was not negative and the CPU
#   therefore never evaluated its winding, or when there is
#   no candidate shell); i64 shell named when the clearance
#   is negative (-1 otherwise); i64 minimum-value shell
#   (-1 when no candidate shell contains the point).
#
# Numerics: f64 throughout on device, association order
# transcribed from the Rust source (winding sums fold in
# triangle index order, one thread owns one point end to
# end). Build with --fp-mode contract=off: FMA contraction
# reorders exactly the products the winding threshold
# reads, and near-threshold points are a named adversarial
# class in the harness. atan2 is the one transcendental;
# its last-ulp behaviour is a device property the gate
# measures (winding deltas are reported, and a
# classification flip is explained only when the CPU and
# GPU winding values straddle 1/2).
#
# Bounds: counts validated against the file length before
# allocation; grid sized from P; one thread per point; the
# only loops run over the file's own triangles and shells.

from max.gpu import thread_idx, block_idx, block_dim
from max.gpu.host import DeviceContext
from std.sys import argv
from std.time import perf_counter_ns
from std.math import sqrt, atan2

comptime PI = 3.141592653589793

comptime MAX_POINTS = 16777216
comptime MAX_VERTS = 16777216
comptime MAX_TRIS = 4194304
comptime MAX_SHELLS = 64
comptime OUT_BYTES = 32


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


def store_f64(p: Pointer[UInt8, MutAnyOrigin], off: Int, v: Float64):
    p.unsafe_offset(off).unsafe_bitcast[Float64]().unsafe_store(val=v)


def store_i64(p: Pointer[UInt8, MutAnyOrigin], off: Int, v: Int64):
    p.unsafe_offset(off).unsafe_bitcast[Int64]().unsafe_store(val=v)


def load_tri(
    pos: Pointer[Float32, MutAnyOrigin],
    idx: Pointer[UInt32, MutAnyOrigin],
    ti: Int,
) -> Tuple[
    Float64,
    Float64,
    Float64,
    Float64,
    Float64,
    Float64,
    Float64,
    Float64,
    Float64,
]:
    # Triangle ti's three vertices as f64, in index order.
    var i0 = Int(idx.unsafe_offset(3 * ti + 0).unsafe_load())
    var i1 = Int(idx.unsafe_offset(3 * ti + 1).unsafe_load())
    var i2 = Int(idx.unsafe_offset(3 * ti + 2).unsafe_load())
    return (
        Float64(pos.unsafe_offset(3 * i0 + 0).unsafe_load()),
        Float64(pos.unsafe_offset(3 * i0 + 1).unsafe_load()),
        Float64(pos.unsafe_offset(3 * i0 + 2).unsafe_load()),
        Float64(pos.unsafe_offset(3 * i1 + 0).unsafe_load()),
        Float64(pos.unsafe_offset(3 * i1 + 1).unsafe_load()),
        Float64(pos.unsafe_offset(3 * i1 + 2).unsafe_load()),
        Float64(pos.unsafe_offset(3 * i2 + 0).unsafe_load()),
        Float64(pos.unsafe_offset(3 * i2 + 1).unsafe_load()),
        Float64(pos.unsafe_offset(3 * i2 + 2).unsafe_load()),
    )


def ptc(
    px: Float64,
    py: Float64,
    pz: Float64,
    ax: Float64,
    ay: Float64,
    az: Float64,
    bx: Float64,
    by: Float64,
    bz: Float64,
    cx: Float64,
    cy: Float64,
    cz: Float64,
) -> Tuple[Float64, Float64, Float64, Float64]:
    # point_triangle_closest, transcribed branch for branch
    # from build.rs (Ericson closest-point-on-triangle).
    # Returns (closest point xyz, distance).
    var abx = bx - ax
    var aby = by - ay
    var abz = bz - az
    var acx = cx - ax
    var acy = cy - ay
    var acz = cz - az
    var apx = px - ax
    var apy = py - ay
    var apz = pz - az
    var d1 = abx * apx + aby * apy + abz * apz
    var d2 = acx * apx + acy * apy + acz * apz
    if d1 <= 0.0 and d2 <= 0.0:
        var dx = px - ax
        var dy = py - ay
        var dz = pz - az
        return (ax, ay, az, sqrt(dx * dx + dy * dy + dz * dz))
    var bpx = px - bx
    var bpy = py - by
    var bpz = pz - bz
    var d3 = abx * bpx + aby * bpy + abz * bpz
    var d4 = acx * bpx + acy * bpy + acz * bpz
    if d3 >= 0.0 and d4 <= d3:
        var dx = px - bx
        var dy = py - by
        var dz = pz - bz
        return (bx, by, bz, sqrt(dx * dx + dy * dy + dz * dz))
    var vc = d1 * d4 - d3 * d2
    if vc <= 0.0 and d1 >= 0.0 and d3 <= 0.0:
        var v = d1 / (d1 - d3)
        var qx = ax + abx * v
        var qy = ay + aby * v
        var qz = az + abz * v
        var dx = px - qx
        var dy = py - qy
        var dz = pz - qz
        return (qx, qy, qz, sqrt(dx * dx + dy * dy + dz * dz))
    var cpx = px - cx
    var cpy = py - cy
    var cpz = pz - cz
    var d5 = abx * cpx + aby * cpy + abz * cpz
    var d6 = acx * cpx + acy * cpy + acz * cpz
    if d6 >= 0.0 and d5 <= d6:
        var dx = px - cx
        var dy = py - cy
        var dz = pz - cz
        return (cx, cy, cz, sqrt(dx * dx + dy * dy + dz * dz))
    var vb = d5 * d2 - d1 * d6
    if vb <= 0.0 and d2 >= 0.0 and d6 <= 0.0:
        var w = d2 / (d2 - d6)
        var qx = ax + acx * w
        var qy = ay + acy * w
        var qz = az + acz * w
        var dx = px - qx
        var dy = py - qy
        var dz = pz - qz
        return (qx, qy, qz, sqrt(dx * dx + dy * dy + dz * dz))
    var va = d3 * d6 - d5 * d4
    if va <= 0.0 and (d4 - d3) >= 0.0 and (d5 - d6) >= 0.0:
        var w = (d4 - d3) / ((d4 - d3) + (d5 - d6))
        var qx = bx + (cx - bx) * w
        var qy = by + (cy - by) * w
        var qz = bz + (cz - bz) * w
        var dx = px - qx
        var dy = py - qy
        var dz = pz - qz
        return (qx, qy, qz, sqrt(dx * dx + dy * dy + dz * dz))
    var denom = 1.0 / (va + vb + vc)
    var v = vb * denom
    var w = vc * denom
    var qx = ax + abx * v + acx * w
    var qy = ay + aby * v + acy * w
    var qz = az + abz * v + acz * w
    var dx = px - qx
    var dy = py - qy
    var dz = pz - qz
    return (qx, qy, qz, sqrt(dx * dx + dy * dy + dz * dz))


def classify_kernel(
    pos: Pointer[Float32, MutAnyOrigin],
    idx: Pointer[UInt32, MutAnyOrigin],
    shells: Pointer[Int64, MutAnyOrigin],
    aabb: Pointer[Float64, MutAnyOrigin],
    pts: Pointer[Float32, MutAnyOrigin],
    outb: Pointer[UInt8, MutAnyOrigin],
    n_points: Int64,
    n_tris: Int64,
    n_shells: Int64,
):
    var tid = Int64(block_idx.x) * Int64(block_dim.x) + Int64(thread_idx.x)
    if tid >= n_points:
        return
    var i = Int(tid)
    var px = Float64(pts.unsafe_offset(3 * i + 0).unsafe_load())
    var py = Float64(pts.unsafe_offset(3 * i + 1).unsafe_load())
    var pz = Float64(pts.unsafe_offset(3 * i + 2).unsafe_load())

    # Global closest triangle over the whole soup, CPU win
    # rule (distance, triangle index) lexicographic.
    var g_d = Float64.MAX
    var g_ti = Int64(-1)
    for ti in range(Int(n_tris)):
        var tv = load_tri(pos, idx, ti)
        var r = ptc(
            px,
            py,
            pz,
            tv[0],
            tv[1],
            tv[2],
            tv[3],
            tv[4],
            tv[5],
            tv[6],
            tv[7],
            tv[8],
        )
        var d = r[3]
        if g_ti < 0 or d < g_d or (d == g_d and Int64(ti) < g_ti):
            g_d = d
            g_ti = Int64(ti)

    # Per-candidate-shell evaluation, in shell order; the
    # minimum per-shell value wins, first shell on ties
    # (the CPU folds with a strict <, in candidate order).
    var worst_v = Float64.MAX
    var worst_s = Int64(-1)
    var worst_w = -1.0
    var any_cand = False
    for s in range(Int(n_shells)):
        var lo0 = aabb.unsafe_offset(6 * s + 0).unsafe_load()
        var lo1 = aabb.unsafe_offset(6 * s + 1).unsafe_load()
        var lo2 = aabb.unsafe_offset(6 * s + 2).unsafe_load()
        var hi0 = aabb.unsafe_offset(6 * s + 3).unsafe_load()
        var hi1 = aabb.unsafe_offset(6 * s + 4).unsafe_load()
        var hi2 = aabb.unsafe_offset(6 * s + 5).unsafe_load()
        if not (
            lo0 <= px
            and px <= hi0
            and lo1 <= py
            and py <= hi1
            and lo2 <= pz
            and pz <= hi2
        ):
            continue
        any_cand = True
        var start = Int(shells.unsafe_offset(2 * s + 0).unsafe_load())
        var count = Int(shells.unsafe_offset(2 * s + 1).unsafe_load())
        var b_d = Float64.MAX
        var b_ti = Int64(-1)
        var b_qx = 0.0
        var b_qy = 0.0
        var b_qz = 0.0
        var b_ax = 0.0
        var b_ay = 0.0
        var b_az = 0.0
        var b_bx = 0.0
        var b_by = 0.0
        var b_bz = 0.0
        var b_cx = 0.0
        var b_cy = 0.0
        var b_cz = 0.0
        for tix in range(start // 3, (start + count) // 3):
            var tv = load_tri(pos, idx, tix)
            var r = ptc(
                px,
                py,
                pz,
                tv[0],
                tv[1],
                tv[2],
                tv[3],
                tv[4],
                tv[5],
                tv[6],
                tv[7],
                tv[8],
            )
            var d = r[3]
            if b_ti < 0 or d < b_d or (d == b_d and Int64(tix) < b_ti):
                b_d = d
                b_ti = Int64(tix)
                b_qx = r[0]
                b_qy = r[1]
                b_qz = r[2]
                b_ax = tv[0]
                b_ay = tv[1]
                b_az = tv[2]
                b_bx = tv[3]
                b_by = tv[4]
                b_bz = tv[5]
                b_cx = tv[6]
                b_cy = tv[7]
                b_cz = tv[8]
        # signed_from: sign from the closest triangle's
        # winding normal, applied to the shell's distance.
        var ux = b_bx - b_ax
        var uy = b_by - b_ay
        var uz = b_bz - b_az
        var wx = b_cx - b_ax
        var wy = b_cy - b_ay
        var wz = b_cz - b_az
        var nx = uy * wz - uz * wy
        var ny = uz * wx - ux * wz
        var nz = ux * wy - uy * wx
        var nlen = sqrt(nx * nx + ny * ny + nz * nz)
        var signed = b_d
        if nlen != 0.0:
            var side = (
                (px - b_qx) * (nx / nlen)
                + (py - b_qy) * (ny / nlen)
                + (pz - b_qz) * (nz / nlen)
            )
            if side < 0.0:
                signed = -b_d
        var v = b_d
        var w_val = -1.0
        if signed < 0.0:
            # shell_winding: Van Oosterom & Strackee solid
            # angles summed in triangle index order.
            var sum = 0.0
            for tix in range(start // 3, (start + count) // 3):
                var tv = load_tri(pos, idx, tix)
                var ax = tv[0] - px
                var ay = tv[1] - py
                var az = tv[2] - pz
                var bx = tv[3] - px
                var by = tv[4] - py
                var bz = tv[5] - pz
                var cx = tv[6] - px
                var cy = tv[7] - py
                var cz = tv[8] - pz
                var la = sqrt(ax * ax + ay * ay + az * az)
                var lb = sqrt(bx * bx + by * by + bz * bz)
                var lc = sqrt(cx * cx + cy * cy + cz * cz)
                var num = (
                    ax * (by * cz - bz * cy)
                    + ay * (bz * cx - bx * cz)
                    + az * (bx * cy - by * cx)
                )
                var den = (
                    la * lb * lc
                    + (ax * bx + ay * by + az * bz) * lc
                    + (bx * cx + by * cy + bz * cz) * la
                    + (cx * ax + cy * ay + cz * az) * lb
                )
                sum += 2.0 * atan2(num, den)
            w_val = sum / (4.0 * PI)
            if w_val < 0.0:
                w_val = -w_val
            if w_val > 0.5:
                v = signed
        if v < worst_v:
            worst_v = v
            worst_s = Int64(s)
            worst_w = w_val

    var obase = i * OUT_BYTES
    if any_cand and worst_v < 0.0:
        store_f64(outb, obase + 0, worst_v)
        store_f64(outb, obase + 8, worst_w)
        store_i64(outb, obase + 16, worst_s)
        store_i64(outb, obase + 24, worst_s)
    elif any_cand:
        store_f64(outb, obase + 0, g_d)
        store_f64(outb, obase + 8, worst_w)
        store_i64(outb, obase + 16, -1)
        store_i64(outb, obase + 24, worst_s)
    else:
        store_f64(outb, obase + 0, g_d)
        store_f64(outb, obase + 8, -1.0)
        store_i64(outb, obase + 16, -1)
        store_i64(outb, obase + 24, -1)


def main() raises:
    var args = argv()
    if len(args) != 5:
        raise Error("usage: census_classify IN OUT REPS DEVICE_ID")
    var in_path = String(args[1])
    var out_path = String(args[2])
    var reps = parse_nonnegative_int(String(args[3]))
    var device_id = parse_nonnegative_int(String(args[4]))
    if reps < 1 or reps > 1000:
        raise Error("REPS out of bounds (1..1000)")

    var bytes_in: List[UInt8]
    with open(in_path, "r") as f:
        bytes_in = f.read_bytes()
    if len(bytes_in) < 32:
        raise Error("input shorter than the header")
    var bp = bytes_in.unsafe_ptr()
    var n_points = Int(read_u64(bp, 0))
    var n_verts = Int(read_u64(bp, 8))
    var n_tris = Int(read_u64(bp, 16))
    var n_shells = Int(read_u64(bp, 24))
    if n_points < 1 or n_points > MAX_POINTS:
        raise Error("point count out of bounds")
    if n_verts < 1 or n_verts > MAX_VERTS:
        raise Error("vertex count out of bounds")
    if n_tris < 1 or n_tris > MAX_TRIS:
        raise Error("triangle count out of bounds")
    if n_shells < 1 or n_shells > MAX_SHELLS:
        raise Error("shell count out of bounds")
    var expect = (
        32
        + n_shells * 16
        + n_shells * 48
        + n_verts * 12
        + n_tris * 12
        + n_points * 12
    )
    if len(bytes_in) != expect:
        raise Error("input length does not match the header counts")

    var shell_off = 32
    var aabb_off = shell_off + n_shells * 16
    var pos_off = aabb_off + n_shells * 48
    var idx_off = pos_off + n_verts * 12
    var pts_off = idx_off + n_tris * 12

    var out_bytes = n_points * OUT_BYTES

    with DeviceContext(device_id=device_id) as ctx:
        print("device:", ctx.name())
        var dev_pos = ctx.enqueue_create_buffer[DType.float32](n_verts * 3)
        with dev_pos.map_to_host() as mapped:
            for k in range(n_verts * 3):
                mapped[k] = (
                    bytes_in.unsafe_ptr()
                    .unsafe_offset(pos_off + 4 * k)
                    .unsafe_bitcast[Float32]()
                    .unsafe_load()
                )
        var dev_idx = ctx.enqueue_create_buffer[DType.uint32](n_tris * 3)
        with dev_idx.map_to_host() as mapped:
            for k in range(n_tris * 3):
                mapped[k] = (
                    bytes_in.unsafe_ptr()
                    .unsafe_offset(idx_off + 4 * k)
                    .unsafe_bitcast[UInt32]()
                    .unsafe_load()
                )
        var dev_shells = ctx.enqueue_create_buffer[DType.int64](n_shells * 2)
        with dev_shells.map_to_host() as mapped:
            for s in range(n_shells):
                mapped[2 * s + 0] = Int64(read_u64(bp, shell_off + 16 * s))
                mapped[2 * s + 1] = Int64(read_u64(bp, shell_off + 16 * s + 8))
        var dev_aabb = ctx.enqueue_create_buffer[DType.float64](n_shells * 6)
        with dev_aabb.map_to_host() as mapped:
            for k in range(n_shells * 6):
                mapped[k] = (
                    bytes_in.unsafe_ptr()
                    .unsafe_offset(aabb_off + 8 * k)
                    .unsafe_bitcast[Float64]()
                    .unsafe_load()
                )
        var dev_pts = ctx.enqueue_create_buffer[DType.float32](n_points * 3)
        with dev_pts.map_to_host() as mapped:
            for k in range(n_points * 3):
                mapped[k] = (
                    bytes_in.unsafe_ptr()
                    .unsafe_offset(pts_off + 4 * k)
                    .unsafe_bitcast[Float32]()
                    .unsafe_load()
                )
        var dev_out = ctx.enqueue_create_buffer[DType.uint8](out_bytes)

        var grid = (n_points + 255) // 256
        ctx.enqueue_function[classify_kernel](
            dev_pos,
            dev_idx,
            dev_shells,
            dev_aabb,
            dev_pts,
            dev_out,
            Int64(n_points),
            Int64(n_tris),
            Int64(n_shells),
            grid_dim=grid,
            block_dim=256,
        )
        ctx.synchronize()

        var times = List[Float64]()
        for _ in range(reps):
            var s = perf_counter_ns()
            ctx.enqueue_function[classify_kernel](
                dev_pos,
                dev_idx,
                dev_shells,
                dev_aabb,
                dev_pts,
                dev_out,
                Int64(n_points),
                Int64(n_tris),
                Int64(n_shells),
                grid_dim=grid,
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

        var host_out = ctx.enqueue_create_host_buffer[DType.uint8](out_bytes)
        ctx.enqueue_copy(host_out, dev_out)
        ctx.synchronize()
        var out_list = List[UInt8](length=out_bytes, fill=0)
        var hout_p = host_out.unsafe_ptr()
        var olist_p = out_list.unsafe_ptr()
        for k in range(out_bytes):
            olist_p.unsafe_offset(k).unsafe_store(
                val=hout_p.unsafe_offset(k).unsafe_load()
            )
        with open(out_path, "w") as f:
            f.write_bytes(out_list)
    print("CENSUS_CLASSIFY_DONE", n_points)
