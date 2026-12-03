# skin_deform.mojo — K2: the shared-core skin+deform stage kernel.
# One thread per (pose, vertex) computes
#
#   delta_v = sum over the vertex's terms, in stored order (region
#             order, then basis index), of coeff[slot] * basis[off + j]
#   point   = bind_v + delta_v                        (bind space)
#   world_v = sum over the 4 influence slots, in slot order, of
#             weight_s * (M[bone_s] * (point, 1))
#
# This is torogao-rig's skinning contract (crates/torogao-rig/src/
# skin.rs: world_i = sum_b w_ib * (abs_b * inv_bind_b) * (v_i +
# deform_i)) carried to 3D f64, with the deformer-approx/1 delta as
# deform_i (basis morphs in metres, bind frame; per-region fields
# sum on overlap, per the format's consumer contract).
#
# CPU/GPU boundary: the deformer-approx/1 MLP (sin(pi*x) features,
# tanh hidden layer) is evaluated HOST-side per pose by the format's
# evaluator of record; the coefficients arrive as device inputs.
# Skin matrices (abs * inv_bind per bone per pose) are likewise
# host-computed inputs. The kernel therefore needs NO
# transcendentals — every operation is IEEE-exact +, * on f64 in a
# fixed association order transcribed from the CPU reference
# (crates/torogao-skin-deform/src/main.rs `stage_eval`), which is
# what makes the byte-exact parity gate meaningful. The same
# pre-activation discipline is what torogao-render3d's Mojo splat
# kernel's bit-exactness rests on.
#
# Determinism: build ONLY via build.sh — the --fp-mode contract=off
# pin is load-bearing (the compiler default contracts multiply-adds
# into FMAs; the render3d lane measured that breaking bit-exactness,
# and the parity gate here is the same bitwise gate).
#
# Input file (little-endian, written by the Rust harness
# `skin-deform-bench gen`): header of 16 u64 (128 bytes):
#   [V, P, B, TMAX, COEFFS, NBASIS_ELEMS,
#    off_bind, off_bone, off_weight, off_terms, off_tcount,
#    off_basis, off_coeffs, off_mats, total_bytes, 0]
# Sections at the named byte offsets: bind V*3 f64; bone V*4 u32;
# weight V*4 f64; terms V*TMAX*2 u32 (coeff slot, basis elem
# offset); tcount V u32; basis NBASIS_ELEMS f64; coeffs P*COEFFS
# f64; mats P*B*16 f64 (column-major skin matrices).
# Output file: P*V*3 f64 world positions, pose-major.
#
# Bounds: the header is validated against the file length before
# any allocation; TMAX <= 64 and COEFFS <= 4096 are enforced;
# grid sized from P*V; one thread per (pose, vertex); the only
# loops are the bounded term loop (<= TMAX) and the fixed
# 4 influence slots.

from max.gpu import thread_idx, block_idx, block_dim
from max.gpu.host import DeviceContext
from std.sys import argv
from std.time import perf_counter_ns

comptime HEADER_U64 = 16
comptime HEADER_BYTES = 128
comptime MAX_TMAX = 64
comptime MAX_COEFFS = 4096
comptime MAX_TOTAL = 268435456  # 2^28 (pose, vertex) pairs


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


def load_f64[O: Origin](p: Pointer[UInt8, O], off: Int) -> Float64:
    return p.unsafe_offset(off).unsafe_bitcast[Float64]().unsafe_load()


def load_u32[O: Origin](p: Pointer[UInt8, O], off: Int) -> UInt32:
    return p.unsafe_offset(off).unsafe_bitcast[UInt32]().unsafe_load()


def store_f64(p: Pointer[UInt8, MutAnyOrigin], off: Int, v: Float64):
    p.unsafe_offset(off).unsafe_bitcast[Float64]().unsafe_store(val=v)


def skin_deform_kernel(
    inp: Pointer[UInt8, MutAnyOrigin],
    outb: Pointer[UInt8, MutAnyOrigin],
    total: Int64,
    verts: Int64,
    coeffs: Int64,
    tmax: Int64,
    bones: Int64,
    off_bind: Int64,
    off_bone: Int64,
    off_weight: Int64,
    off_terms: Int64,
    off_tcount: Int64,
    off_basis: Int64,
    off_coeffs: Int64,
    off_mats: Int64,
):
    var idx = Int64(block_idx.x) * Int64(block_dim.x) + Int64(thread_idx.x)
    if idx >= total:
        return
    var pose = idx // verts
    var vert = idx % verts

    # delta: terms in stored order (region order, then basis index),
    # accumulated per component from 0.0 — the crate blend's order.
    var tc = Int64(load_u32(inp, Int(off_tcount + vert * 4)))
    var d0 = Float64(0.0)
    var d1 = Float64(0.0)
    var d2 = Float64(0.0)
    for t in range(tc):
        var tbase = Int(off_terms + (vert * tmax + Int64(t)) * 8)
        var slot = Int64(load_u32(inp, tbase))
        var boff = Int64(load_u32(inp, tbase + 4))
        var c = load_f64(inp, Int(off_coeffs + (pose * coeffs + slot) * 8))
        d0 += c * load_f64(inp, Int(off_basis + (boff + 0) * 8))
        d1 += c * load_f64(inp, Int(off_basis + (boff + 1) * 8))
        d2 += c * load_f64(inp, Int(off_basis + (boff + 2) * 8))

    var px = load_f64(inp, Int(off_bind + (vert * 3 + 0) * 8)) + d0
    var py = load_f64(inp, Int(off_bind + (vert * 3 + 1) * 8)) + d1
    var pz = load_f64(inp, Int(off_bind + (vert * 3 + 2) * 8)) + d2

    # LBS: 4 slots in order, out += moved * weight; the matrix apply
    # folds ((a + b) + c) + d per row, column-major — the CPU
    # reference's association exactly.
    var o0 = Float64(0.0)
    var o1 = Float64(0.0)
    var o2 = Float64(0.0)
    for s in range(4):
        var bone = Int64(
            load_u32(inp, Int(off_bone + (vert * 4 + Int64(s)) * 4))
        )
        var w = load_f64(inp, Int(off_weight + (vert * 4 + Int64(s)) * 8))
        var mb = Int(off_mats + (pose * bones + bone) * 128)
        var mx = (
            (load_f64(inp, mb + 0) * px + load_f64(inp, mb + 32) * py)
            + load_f64(inp, mb + 64) * pz
        ) + load_f64(inp, mb + 96)
        var my = (
            (load_f64(inp, mb + 8) * px + load_f64(inp, mb + 40) * py)
            + load_f64(inp, mb + 72) * pz
        ) + load_f64(inp, mb + 104)
        var mz = (
            (load_f64(inp, mb + 16) * px + load_f64(inp, mb + 48) * py)
            + load_f64(inp, mb + 80) * pz
        ) + load_f64(inp, mb + 112)
        o0 += mx * w
        o1 += my * w
        o2 += mz * w

    var obase = Int(idx) * 24
    store_f64(outb, obase + 0, o0)
    store_f64(outb, obase + 8, o1)
    store_f64(outb, obase + 16, o2)


def main() raises:
    var args = argv()
    if len(args) != 5:
        raise Error("usage: skin_deform IN OUT REPS DEVICE_ID")
    var in_path = String(args[1])
    var out_path = String(args[2])
    var reps = parse_nonnegative_int(String(args[3]))
    var device_id = parse_nonnegative_int(String(args[4]))
    if reps < 1 or reps > 1000:
        raise Error("REPS out of bounds (1..1000)")

    var bytes_in: List[UInt8]
    with open(in_path, "r") as f:
        bytes_in = f.read_bytes()
    if len(bytes_in) < HEADER_BYTES:
        raise Error("input shorter than the header")
    var bp = bytes_in.unsafe_ptr()
    var verts = Int(read_u64(bp, 0))
    var poses = Int(read_u64(bp, 8))
    var bones = Int(read_u64(bp, 16))
    var tmax = Int(read_u64(bp, 24))
    var coeffs = Int(read_u64(bp, 32))
    var off_bind = Int(read_u64(bp, 48))
    var off_bone = Int(read_u64(bp, 56))
    var off_weight = Int(read_u64(bp, 64))
    var off_terms = Int(read_u64(bp, 72))
    var off_tcount = Int(read_u64(bp, 80))
    var off_basis = Int(read_u64(bp, 88))
    var off_coeffs = Int(read_u64(bp, 96))
    var off_mats = Int(read_u64(bp, 104))
    var total_bytes = Int(read_u64(bp, 112))
    if verts < 1 or poses < 1 or bones < 1:
        raise Error("V/P/B out of bounds")
    if tmax < 1 or tmax > MAX_TMAX:
        raise Error("TMAX out of bounds")
    if coeffs < 1 or coeffs > MAX_COEFFS:
        raise Error("COEFFS out of bounds")
    if poses * verts > MAX_TOTAL:
        raise Error("pose*vertex count out of bounds")
    if total_bytes != len(bytes_in):
        raise Error("input length does not match the header total")

    var total = poses * verts
    var in_bytes = total_bytes
    var out_bytes = total * 24

    with DeviceContext(device_id=device_id) as ctx:
        print("device:", ctx.name())
        var dev_in = ctx.enqueue_create_buffer[DType.uint8](in_bytes)
        var host_in = ctx.enqueue_create_host_buffer[DType.uint8](in_bytes)
        var hin_p = host_in.unsafe_ptr()
        var n8_in = in_bytes // 8
        for k in range(n8_in):
            hin_p.unsafe_offset(k * 8).unsafe_bitcast[UInt64]().unsafe_store(
                val=bp.unsafe_offset(k * 8)
                .unsafe_bitcast[UInt64]()
                .unsafe_load()
            )
        for k in range(n8_in * 8, in_bytes):
            hin_p.unsafe_offset(k).unsafe_store(
                val=bp.unsafe_offset(k).unsafe_load()
            )
        var t0 = perf_counter_ns()
        ctx.enqueue_copy(dev_in, host_in)
        ctx.synchronize()
        var t1 = perf_counter_ns()
        print("H2D_MS", Float64(t1 - t0) / 1.0e6)

        var dev_out = ctx.enqueue_create_buffer[DType.uint8](out_bytes)
        var grid = (total + 255) // 256
        ctx.enqueue_function[skin_deform_kernel](
            dev_in,
            dev_out,
            Int64(total),
            Int64(verts),
            Int64(coeffs),
            Int64(tmax),
            Int64(bones),
            Int64(off_bind),
            Int64(off_bone),
            Int64(off_weight),
            Int64(off_terms),
            Int64(off_tcount),
            Int64(off_basis),
            Int64(off_coeffs),
            Int64(off_mats),
            grid_dim=grid,
            block_dim=256,
        )
        ctx.synchronize()

        var times = List[Float64]()
        for _ in range(reps):
            var s = perf_counter_ns()
            ctx.enqueue_function[skin_deform_kernel](
                dev_in,
                dev_out,
                Int64(total),
                Int64(verts),
                Int64(coeffs),
                Int64(tmax),
                Int64(bones),
                Int64(off_bind),
                Int64(off_bone),
                Int64(off_weight),
                Int64(off_terms),
                Int64(off_tcount),
                Int64(off_basis),
                Int64(off_coeffs),
                Int64(off_mats),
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
        var t2 = perf_counter_ns()
        ctx.enqueue_copy(host_out, dev_out)
        ctx.synchronize()
        var t3 = perf_counter_ns()
        print("D2H_MS", Float64(t3 - t2) / 1.0e6)

        var out_list = List[UInt8](length=out_bytes, fill=0)
        var hout_p = host_out.unsafe_ptr()
        var olist_p = out_list.unsafe_ptr()
        var n8_out = out_bytes // 8
        for k in range(n8_out):
            olist_p.unsafe_offset(k * 8).unsafe_bitcast[UInt64]().unsafe_store(
                val=hout_p.unsafe_offset(k * 8)
                .unsafe_bitcast[UInt64]()
                .unsafe_load()
            )
        for k in range(n8_out * 8, out_bytes):
            olist_p.unsafe_offset(k).unsafe_store(
                val=hout_p.unsafe_offset(k).unsafe_load()
            )
        with open(out_path, "w") as f:
            f.write_bytes(out_list)
    print("SKIN_DEFORM_DONE", total)
