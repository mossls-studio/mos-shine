#!/usr/bin/env python3
"""mos_射光 v1.0.0 协议、双语 manifest、体积射线渲染、闪烁噪声、多色着色、padding 与 EffectCraft 端到端实测。

用法：
  python3 tools/test_helper.py [dist/effectcraft-helper-mos-shine]
"""

import array
import json
import math
import os
import queue
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zlib

PROTO = 1
EFFECT = "mos.shine"
HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(HERE, "tests", "out")
EC_CLI = "/run/media/koggua/43B58C294509EAD9/ruanjian/EffectCraft/effectcraft-cli"
FLAT_LEN = 31


class Helper:
    def __init__(self, exe, env_extra=None):
        env = dict(os.environ)
        if env_extra:
            env.update(env_extra)
        self.proc = subprocess.Popen(
            [exe, "--effectcraft-helper"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
            env=env,
        )
        self.q = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for raw in self.proc.stdout:
            line = raw.decode("utf-8", "replace").strip()
            if not line:
                continue
            if line.startswith("@ec-helper "):
                line = line[len("@ec-helper "):]
            else:
                continue
            try:
                self.q.put(json.loads(line))
            except ValueError:
                self.q.put({"op": "@@raw", "line": line})

    def send(self, obj):
        self.proc.stdin.write((json.dumps(obj) + "\n").encode("utf-8"))
        self.proc.stdin.flush()

    def recv(self, timeout=30.0):
        return self.q.get(timeout=timeout)

    def close(self):
        try:
            self.send({"op": "shutdown"})
        except OSError:
            pass
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def make_params(w=640, h=360, origin=(0.0, 0.0), **overrides):
    ox, oy = origin
    defaults = [
        ox + w * 0.5, oy + h * 0.35,      # 0..1: source_point (buffer pixels)
        35.0, 1.2, 100.0,                 # 2..4: ray_length, boost_light, shine_opacity
        0.0, 20.0, 25.0,                  # 5..7: source_channel, threshold, threshold_softness
        1.6, 64.0,                        # 8..9: ray_falloff, samples
        0.0, 1.0, 40.0, 0.0,              # 10..13: shimmer_amount, speed, detail, phase
        0.0,                              # 14: colorize_mode
        1.0, 0.96, 0.82, 1.0,             # 15..18: color_highlights
        1.0, 0.58, 0.16, 1.0,             # 19..22: color_midtones
        0.22, 0.08, 0.03, 1.0,            # 23..26: color_shadows
        1.0,                              # 27: color_gamma
        0.0, 0.0, 100.0,                  # 28..30: transfer_mode, rays_only, mix
    ]
    assert len(defaults) == FLAT_LEN
    idx = {
        "source_x": 0, "source_y": 1,
        "ray_length": 2, "boost_light": 3, "shine_opacity": 4,
        "source_channel": 5, "threshold": 6, "threshold_softness": 7,
        "ray_falloff": 8, "samples": 9,
        "shimmer_amount": 10, "shimmer_speed": 11, "shimmer_detail": 12, "shimmer_phase": 13,
        "colorize_mode": 14,
        "hl_r": 15, "hl_g": 16, "hl_b": 17, "hl_a": 18,
        "mid_r": 19, "mid_g": 20, "mid_b": 21, "mid_a": 22,
        "sh_r": 23, "sh_g": 24, "sh_b": 25, "sh_a": 26,
        "color_gamma": 27,
        "transfer_mode": 28, "rays_only": 29, "mix": 30,
    }
    p = list(defaults)
    for k, v in overrides.items():
        p[idx[k]] = float(v)
    return p


def write_frame(fh, offset, floats):
    arr = array.array("f", floats)
    if sys.byteorder != "little":
        arr.byteswap()
    fh.seek(offset)
    fh.write(arr.tobytes())
    fh.flush()


def read_frame(fh, offset, n_floats):
    fh.seek(offset)
    raw = fh.read(n_floats * 4)
    arr = array.array("f")
    arr.frombytes(raw)
    if sys.byteorder != "little":
        arr.byteswap()
    return arr


def save_png(path, w, h, premul_rgba, bg=(0.03, 0.04, 0.08)):
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        row_off = y * w * 4
        for x in range(w):
            o = row_off + x * 4
            r = premul_rgba[o]
            g = premul_rgba[o + 1]
            b = premul_rgba[o + 2]
            a = max(0.0, min(1.0, premul_rgba[o + 3]))
            inv = 1.0 - a
            cr = max(0.0, min(1.0, r + bg[0] * inv))
            cg = max(0.0, min(1.0, g + bg[1] * inv))
            cb = max(0.0, min(1.0, b + bg[2] * inv))
            rows.append(int(round(cr * 255)))
            rows.append(int(round(cg * 255)))
            rows.append(int(round(cb * 255)))
            rows.append(255)

    def chunk(tag, data):
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(rows), 6)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


def make_test_emblem(w, h, pad=0):
    """Draw a high-contrast star/letter-like stencil ring with bright cutouts on transparent bg."""
    bw = w + pad * 2
    bh = h + pad * 2
    buf = [0.0] * (bw * bh * 4)
    cx = w * 0.5
    cy = h * 0.5
    r_outer = min(w, h) * 0.28
    r_inner = min(w, h) * 0.16
    for ly in range(h):
        for lx in range(w):
            dx = lx - cx
            dy = ly - cy
            d = math.hypot(dx, dy)
            ang = math.atan2(dy, dx)
            # Perforated ring creates crisp god-ray shafts!
            ring = (r_inner <= d <= r_outer) and (math.sin(ang * 8.0) > -0.15)
            bar = (abs(dy) < h * 0.045) and (abs(dx) < w * 0.34) and (abs(dx) > w * 0.07)
            core = d < min(w, h) * 0.055
            if ring or bar or core:
                bx = lx + pad
                by = ly + pad
                o = (by * bw + bx) * 4
                if core:
                    r, g, b = 1.0, 0.96, 0.85
                elif bar:
                    r, g, b = 0.92, 0.95, 1.0
                else:
                    r, g, b = 1.0, 0.82, 0.52
                buf[o] = r
                buf[o + 1] = g
                buf[o + 2] = b
                buf[o + 3] = 1.0
    return bw, bh, buf


def assert_all_finite(arr, label):
    for i, v in enumerate(arr):
        if not math.isfinite(v):
            raise AssertionError(f"{label}: non-finite float at index {i}: {v}")


def test_manifests_and_rendering(exe):
    os.makedirs(OUT_DIR, exist_ok=True)
    with tempfile.NamedTemporaryFile(delete=False) as tf:
        frames_path = tf.name

    try:
        # 1. Verify hello + describe in zh and en
        manifests = {}
        for lang_code, exp_name, exp_cat in [
            ("zh", "mos_射光", "MOS 光效"),
            ("en", "mos_shine", "MOS Light"),
        ]:
            h = Helper(exe, {"MOS_LANG": lang_code})
            h.send({"op": "hello", "version": PROTO, "frames": frames_path})
            rep = h.recv()
            assert rep["op"] == "hello" and rep["version"] == PROTO and rep["name"] == exp_name, rep
            h.send({"op": "describe"})
            desc = h.recv()
            assert desc["op"] == "effects" and not desc["errors"], desc
            eff = desc["effects"][0]
            assert eff["padding"] is True, eff
            m = eff["manifest"]
            assert m["api"] == 2 and m["id"] == EFFECT, m
            assert m["name"] == exp_name and m["category"] == exp_cat, m
            manifests[lang_code] = m
            h.close()

        # Verify schema parity between zh and en manifests
        zh_params = manifests["zh"]["params"]
        en_params = manifests["en"]["params"]
        assert len(zh_params) == len(en_params) == 21
        for zp, ep in zip(zh_params, en_params):
            assert zp["id"] == ep["id"] and zp["type"] == ep["type"]
            assert zp["name"] != ep["name"], f"untranslated param {zp['id']}"
            if "group" in zp:
                assert zp["group"] != ep["group"], f"untranslated group {zp['group']}"
            if zp["type"] == "popup":
                assert len(zp["options"]) == len(ep["options"])
                assert 0 <= zp["default"] < len(zp["options"])
            elif zp["type"] == "slider":
                assert zp["min"] <= zp["default"] <= zp["max"]
                if "sliderMin" in zp and "sliderMax" in zp:
                    assert zp["sliderMin"] <= zp["sliderMax"]
        print("[OK] zh/en 双语 manifest、schema、group 与 popup 选项长度校验通过")

        # 2. Functional checks + padding + ping + visual samples
        h = Helper(exe, {"MOS_LANG": "en"})
        h.send({"op": "hello", "version": PROTO, "frames": frames_path})
        assert h.recv()["op"] == "hello"
        h.send({"op": "describe"})
        h.recv()
        h.send({"op": "ping"})
        assert h.recv()["op"] == "pong"

        # Padding checks
        p_def = make_params(1920, 1080, ray_length=35.0)
        h.send({"op": "padding", "effect": EFFECT, "instance": 1, "time": 0.0,
                "scale": 1.0, "layer_size": [1920.0, 1080.0], "flat": p_def})
        pad1 = h.recv()["pixels"]
        assert 0 < pad1 <= 512, pad1

        h.send({"op": "padding", "effect": EFFECT, "instance": 1, "time": 0.0,
                "scale": 0.5, "layer_size": [1920.0, 1080.0], "flat": p_def})
        pad_half = h.recv()["pixels"]
        assert abs(pad_half - pad1 * 0.5) <= 1.0, (pad1, pad_half)

        p_max = make_params(4000, 4000, ray_length=100.0)
        h.send({"op": "padding", "effect": EFFECT, "instance": 1, "time": 0.0,
                "scale": 1.0, "layer_size": [4000.0, 4000.0], "flat": p_max})
        pad_cap = h.recv()["pixels"]
        assert pad_cap == 512, pad_cap

        p_zero = make_params(1920, 1080, ray_length=0.0)
        h.send({"op": "padding", "effect": EFFECT, "instance": 1, "time": 0.0,
                "scale": 1.0, "layer_size": [1920.0, 1080.0], "flat": p_zero})
        assert h.recv()["pixels"] == 0
        print(f"[OK] padding 缩放与上限校验通过 (1x={pad1}px, 0.5x={pad_half}px, cap={pad_cap}px)")

        def run_render(w, h_px, origin, layer_size, src_buf, params, time_s=0.0, scale=1.0):
            with open(frames_path, "r+b") as fh:
                write_frame(fh, 0, src_buf)
                h.send({
                    "op": "render", "effect": EFFECT, "instance": 1, "time": time_s,
                    "frame": {"offset": 0, "width": w, "height": h_px, "origin": list(origin), "scale": scale},
                    "layer_size": list(layer_size), "flat": params, "texts": [],
                })
                rep = h.recv()
                assert rep["op"] == "done", rep
                out = read_frame(fh, 0, w * h_px * 4)
            assert_all_finite(out, "render")
            return out

        w, hh, pad = 480, 320, 64
        bw, bh, base = make_test_emblem(w, hh, pad=pad)

        # Mix=0 exact identity (compare against f32 round-tripped input)
        base_f32 = array.array("f", base)
        out_id = run_render(bw, bh, (pad, pad), (w, hh), base, make_params(w, hh, (pad, pad), mix=0.0))
        max_diff = max(abs(a - b) for a, b in zip(base_f32, out_id))
        assert max_diff == 0.0, f"mix=0 not identity: {max_diff}"
        print("[OK] mix=0 严格恒等校验通过")

        # Default Add rays expanding into padded border
        p_fire = make_params(
            w, hh, (pad, pad),
            source_x=pad + w * 0.5, source_y=pad + hh * 0.5,
            ray_length=55.0, boost_light=2.2, threshold=15.0,
            colorize_mode=4.0,  # Preset: Fire
            transfer_mode=0.0,  # Add
        )
        out_fire = run_render(bw, bh, (pad, pad), (w, hh), base, p_fire)
        # Check pixel outside original layer bounds (e.g. inside left padding) got visible ray energy
        border_energy = max(out_fire[(by * bw + 30) * 4 + 3] for by in range(pad, pad + hh, 4))
        assert border_energy > 0.02, f"rays did not expand into padding: {border_energy}"
        save_png(os.path.join(OUT_DIR, "01_fire_add_padded.png"), bw, bh, out_fire)

        # Preset: Electric + Shimmer animated at t=0 and t=1.5
        p_elec = make_params(
            w, hh, (pad, pad),
            source_x=pad + w * 0.48, source_y=pad + hh * 0.42,
            ray_length=65.0, boost_light=2.4, shimmer_amount=85.0,
            shimmer_speed=1.5, shimmer_detail=55.0,
            colorize_mode=3.0,  # Preset: Electric
            transfer_mode=1.0,  # Screen
        )
        out_e0 = run_render(bw, bh, (pad, pad), (w, hh), base, p_elec, time_s=0.0)
        out_e1 = run_render(bw, bh, (pad, pad), (w, hh), base, p_elec, time_s=1.5)
        shim_diff = sum(abs(a - b) for a, b in zip(out_e0, out_e1))
        assert shim_diff > 50.0, f"shimmer did not animate across time: {shim_diff}"
        save_png(os.path.join(OUT_DIR, "02_electric_shimmer_screen.png"), bw, bh, out_e0)

        # Rays-only + Preset: Sunset
        p_sun = make_params(
            w, hh, (pad, pad),
            source_x=pad + w * 0.5, source_y=pad + hh * 0.5,
            ray_length=60.0, boost_light=2.5,
            colorize_mode=5.0,  # Preset: Sunset
            rays_only=1.0,
        )
        out_sun = run_render(bw, bh, (pad, pad), (w, hh), base, p_sun)
        # Verify core pixel has rays and differs from pure white source; no NaN/Inf
        assert out_sun[( (pad + hh // 2) * bw + (pad + w // 2) ) * 4] > 0.1
        save_png(os.path.join(OUT_DIR, "03_sunset_rays_only.png"), bw, bh, out_sun)

        # Colorize Cyan vs Fire hue check
        p_cyan = make_params(
            w, hh, (pad, pad),
            source_x=pad + w * 0.5, source_y=pad + hh * 0.5,
            ray_length=55.0, boost_light=2.2,
            colorize_mode=6.0,  # Preset: Cyan
            rays_only=1.0,
        )
        out_cyan = run_render(bw, bh, (pad, pad), (w, hh), base, p_cyan)
        r_sum_f = sum(out_fire[i] for i in range(0, len(out_fire), 4))
        b_sum_f = sum(out_fire[i + 2] for i in range(0, len(out_fire), 4))
        r_sum_c = sum(out_cyan[i] for i in range(0, len(out_cyan), 4))
        b_sum_c = sum(out_cyan[i + 2] for i in range(0, len(out_cyan), 4))
        assert r_sum_f > b_sum_f and b_sum_c > r_sum_c
        save_png(os.path.join(OUT_DIR, "04_cyan_rays_only.png"), bw, bh, out_cyan)
        print(f"[OK] 多预设着色、padding 溢出 ({border_energy:.3f}) 与动态闪烁 (diff={shim_diff:.1f}) 校验通过")

        # 3. 1080p performance smoke test
        bw1080, bh1080 = 1920, 1080
        buf1080 = [0.0] * (bw1080 * bh1080 * 4)
        for y in range(440, 640):
            ro = y * bw1080 * 4
            for x in range(860, 1060):
                o = ro + x * 4
                buf1080[o] = 1.0
                buf1080[o + 1] = 0.9
                buf1080[o + 2] = 0.7
                buf1080[o + 3] = 1.0
        p_1080 = make_params(1920, 1080, (0, 0), ray_length=35.0, boost_light=1.5, shimmer_amount=50.0)
        with open(frames_path, "r+b") as fh:
            write_frame(fh, 0, buf1080)
            t0 = time.perf_counter()
            h.send({
                "op": "render", "effect": EFFECT, "instance": 1, "time": 0.0,
                "frame": {"offset": 0, "width": bw1080, "height": bh1080, "origin": [0.0, 0.0], "scale": 1.0},
                "layer_size": [1920.0, 1080.0], "flat": p_1080, "texts": [],
            })
            rep = h.recv()
            ms = (time.perf_counter() - t0) * 1000.0
            assert rep["op"] == "done", rep
        print(f"[OK] 1920x1080 (含 shimmer，仅 helper 渲染往返) 耗时: {ms:.1f} ms")

        h.close()
    finally:
        if os.path.exists(frames_path):
            os.remove(frames_path)


def test_effectcraft_cli_e2e(exe):
    if not os.path.exists(EC_CLI):
        raise RuntimeError(f"Missing effectcraft-cli at {EC_CLI}")
    os.makedirs(OUT_DIR, exist_ok=True)
    out_png = os.path.join(OUT_DIR, "05_effectcraft_e2e.png")
    if os.path.exists(out_png):
        os.remove(out_png)

    env = dict(os.environ)
    env["EFFECTCRAFT_HELPERS"] = "1"
    env["EFFECTCRAFT_HELPER_PATH"] = os.path.abspath(exe)
    env["MOS_LANG"] = "en"

    cmds = [
        {"command": "effect.helpers.scan", "params": {}},
        {"command": "comp.new", "params": {"name": "ShineE2E", "width": 640, "height": 360, "frameRate": 30, "duration": 2.0, "background": [0.02, 0.03, 0.06]}},
        {"command": "layer.newShape", "params": {"kind": "star", "name": "Burst", "size": [180, 180], "fill": [1.0, 0.92, 0.7], "position": [320, 180]}},
        {"command": "effect.apply", "params": {"comp": "ShineE2E", "layer": "Burst", "effect": EFFECT}},
        {"command": "prop.set", "params": {"comp": "ShineE2E", "layer": "Burst", "path": "effects/#1/ray_length", "value": 55.0}},
        {"command": "prop.set", "params": {"comp": "ShineE2E", "layer": "Burst", "path": "effects/#1/boost_light", "value": 2.2}},
        {"command": "renderQueue.add", "params": {"comp": "ShineE2E", "format": "png", "timeSpan": "custom", "start": 0.0, "duration": 0.034, "output": out_png}},
        {"command": "renderQueue.render", "params": {"wait": True}},
    ]
    proc = subprocess.run(
        [EC_CLI, "--empty", "run", "--commands", "-"],
        input=json.dumps(cmds).encode("utf-8"),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=env,
        timeout=90,
    )
    if proc.returncode != 0:
        raise AssertionError(
            f"effectcraft-cli failed (rc={proc.returncode}):\n"
            f"STDOUT:\n{proc.stdout.decode('utf-8', 'replace')}\n"
            f"STDERR:\n{proc.stderr.decode('utf-8', 'replace')}"
        )

    # renderQueue PNG may write exact path or numbered frame sequence if duration spans 1+ frames
    candidates = [out_png]
    if not os.path.exists(out_png):
        stem, ext = os.path.splitext(out_png)
        for fn in sorted(os.listdir(OUT_DIR)):
            if fn.startswith(os.path.basename(stem)) and fn.endswith(ext):
                candidates.append(os.path.join(OUT_DIR, fn))
    found = next((p for p in candidates if os.path.isfile(p) and os.path.getsize(p) > 0), None)
    assert found is not None, (
        f"Expected non-empty PNG in {OUT_DIR}, files={os.listdir(OUT_DIR)}, "
        f"stdout={proc.stdout.decode('utf-8', 'replace')}"
    )
    with open(found, "rb") as f:
        sig = f.read(8)
    assert sig == b"\x89PNG\r\n\x1a\n", f"Invalid PNG header in {found}"
    print(f"[OK] effectcraft-cli 端到端渲染成功: {found} ({os.path.getsize(found)} bytes)")


if __name__ == "__main__":
    exe = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "dist", "effectcraft-helper-mos-shine")
    test_manifests_and_rendering(exe)
    test_effectcraft_cli_e2e(exe)
    print("\n全部测试通过！")
