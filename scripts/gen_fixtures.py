#!/usr/bin/env python3
"""Generate parity fixtures from the Python reference.

Run from the project root:

    python scripts/gen_fixtures.py

The fixtures are written to crates/k40-core/tests/fixtures/*.json and are
checked by crates/k40-core/tests/parity.rs.
"""

import io
import json
import os
import sys
from math import floor, sqrt

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REF = os.path.join(ROOT, "reference", "k40-whisperer")
OUT = os.path.join(ROOT, "crates", "k40-core", "tests", "fixtures")
sys.path.insert(0, REF)

from LaserSpeed import LaserSpeed  # noqa: E402
from egv import egv  # noqa: E402


def speed_cases():
    boards = ["M2", "M", "M1", "B2", "B", "B1", "A"]
    speeds = [
        0.5, 5.0, 6.0, 6.5, 7.0, 12.0, 19.05, 25.4, 25.5, 30.0, 59.9, 60.0,
        60.1, 80.0, 100.0, 126.9, 127.0, 150.0, 240.0, 240.1, 320.0, 350.0,
        500.0, 1000.0,
    ]
    raster_steps = [0.0, 6.0, -6.0, 12.0]
    gears = [None, 0, 1, 2, 3, 4]
    d_ratios = [0.261199033289, 0.0]
    cases = []
    for board in boards:
        for speed in speeds:
            for raster_step in raster_steps:
                if raster_step < 0 and speed not in (19.05, 100.0):
                    continue
                for d_ratio in d_ratios:
                    if d_ratio != 0.261199033289 and raster_step != 0:
                        continue
                    for gear in gears:
                        if gear is not None and (board, speed, raster_step) not in (
                            ("M2", 19.05, 0.0),
                            ("M2", 100.0, 0.0),
                            ("M2", 100.0, 6.0),
                            ("M", 19.05, 0.0),
                            ("B2", 19.05, 0.0),
                        ):
                            continue
                        code = LaserSpeed.get_code_from_speed(
                            speed,
                            abs(raster_step),
                            board=board,
                            d_ratio=d_ratio,
                            gear=gear,
                        )
                        decoded = LaserSpeed.get_speed_from_code(code, board=board)
                        cases.append(
                            {
                                "mm_per_second": speed,
                                "raster_step": raster_step,
                                "board": board,
                                "gear": gear,
                                "d_ratio": d_ratio,
                                "expected": code,
                                "decoded": decoded,
                            }
                        )
    return cases


def rect(w, h):
    return [
        [0.0, 0.0, 1],
        [w, 0.0, 1],
        [w, h, 1],
        [0.0, h, 1],
        [0.0, 0.0, 1],
    ]


def diagonals():
    return [
        [0.1, 0.1, 1],
        [0.4, 0.15, 1],
        [0.4, 0.5, 2],
        [0.15, 0.5, 2],
        [0.3, 0.3, 3],
        [0.31, 0.3, 4],
        [0.31, 0.31, 4],
        [-0.12, 0.2, 5],
        [-0.25, 0.07, 5],
        [-0.25, -0.03, 6],
    ]


def raster_rows(segments_per_row, row_count, height):
    """Build raster ecoords like k40_whisperer.py does: rows from top to bottom."""
    ecoords = []
    loop = 1
    for row in range(row_count):
        y = height - row * 0.006
        x = 0.0
        for seg in range(segments_per_row):
            delta = 0.02 + 0.01 * seg
            on = (row + seg) % 2 == 0 or seg == segments_per_row - 1
            if on:
                loop += 1
                ecoords.append([round(x, 4), round(y, 4), loop])
                ecoords.append([round(x + delta, 4), round(y, 4), loop])
            x += delta + 0.03
    return ecoords


def gcode_points():
    return [
        [0.0, 0.0, 1, 600.0, 1.0],
        [1.0, 0.0, 1, 600.0, 1.0],
        [1.0, 0.5, 1, 900.0, 1.0],
        [1.0, 0.5, 2, 900.0, 1.0],
        [1.0, 1.0, 2, 900.0, 0.0],
        [1.5, 1.0, 2, 1200.0, 0.0],
        [1.5, 1.5, 3, 450.0, 1.0],
    ]


def default_opts():
    return {
        "start_x": 0.0,
        "start_y": 0.0,
        "units": "in",
        "feed": 20.0,
        "board_name": "LASER-M2",
        "raster_step": 0.0,
        "flip_x_offset": 0.0,
        "rapid_feed_rate": 0.0,
        "use_laser": True,
    }


def make_egv_case(name, ecoords, strip=False, **overrides):
    opts = default_opts()
    opts.update(overrides)
    data = []
    inst = egv(target=lambda s: data.append(s))
    inst.make_egv_data(
        ecoords,
        startX=opts["start_x"],
        startY=opts["start_y"],
        units=opts["units"],
        Feed=opts["feed"],
        board_name=opts["board_name"],
        Raster_step=opts["raster_step"],
        FlipXoffset=opts["flip_x_offset"],
        Rapid_Feed_Rate=opts["rapid_feed_rate"],
        use_laser=opts["use_laser"],
    )
    if strip:
        data = inst.strip_redundant_codes(data)
    text = "".join(chr(c) for c in data)
    assert all(32 <= ord(ch) < 127 for ch in text), name
    return {
        "name": name,
        "ecoords": ecoords,
        "opts": opts,
        "strip_redundant": strip,
        "expected": text,
    }


def egv_cases():
    cases = []
    # Vector, mm.
    cases.append(make_egv_case("rect_mm", rect(20.0, 10.0), units="mm", feed=20.0))
    # Vector, inches, diagonals and negative directions.
    cases.append(make_egv_case("diagonals_in", diagonals(), feed=15.0))
    cases.append(
        make_egv_case(
            "diagonals_start",
            diagonals(),
            feed=15.0,
            start_x=0.05,
            start_y=0.02,
        )
    )
    cases.append(
        make_egv_case(
            "diagonals_rapid",
            diagonals(),
            feed=100.0,
            rapid_feed_rate=120.0,
            start_x=0.02,
            start_y=0.07,
        )
    )
    cases.append(
        make_egv_case("rect_slow_rapid", rect(0.3, 0.2), feed=8.0, rapid_feed_rate=60.0)
    )
    cases.append(
        make_egv_case(
            "rect_flip",
            rect(0.3, 0.2),
            feed=25.4,
            flip_x_offset=0.5,
            start_x=0.1,
            start_y=0.05,
        )
    )
    cases.append(make_egv_case("rect_fast_feed", rect(0.6, 0.4), feed=200.0))
    cases.append(make_egv_case("rect_no_laser", rect(0.2, 0.1), feed=12.0, use_laser=False))
    cases.append(
        make_egv_case("rect_board_m", rect(0.2, 0.1), feed=12.0, board_name="LASER-M")
    )
    cases.append(
        make_egv_case("rect_board_b2", rect(0.2, 0.1), feed=12.0, board_name="LASER-B2")
    )
    # G-code mode: feed and spindle per point.
    cases.append(make_egv_case("gcode", gcode_points(), feed=None))
    cases.append(make_egv_case("gcode_mm", gcode_points(), feed=None, units="mm"))
    # Raster, both directions.
    rows = raster_rows(6, 5, 0.03)
    cases.append(
        make_egv_case("raster_down", rows, feed=100.0, raster_step=6.0)
    )
    cases.append(
        make_egv_case("raster_up", rows, feed=100.0, raster_step=-6.0)
    )
    cases.append(
        make_egv_case(
            "raster_down_strip", rows, feed=100.0, raster_step=6.0, strip=True
        )
    )
    cases.append(
        make_egv_case(
            "raster_start_flip",
            rows,
            feed=100.0,
            raster_step=6.0,
            start_x=0.01,
            start_y=0.005,
            flip_x_offset=0.5,
        )
    )
    cases.append(
        make_egv_case(
            "raster_up_rapid",
            rows,
            feed=100.0,
            raster_step=-6.0,
            rapid_feed_rate=60.0,
        )
    )
    cases.append(
        make_egv_case(
            "raster_down_slow",
            rows,
            feed=40.0,
            raster_step=6.0,
            rapid_feed_rate=0.0,
        )
    )
    cases.append(
        make_egv_case(
            "raster_big_step",
            raster_rows(4, 4, 0.05),
            feed=30.0,
            raster_step=12.0,
            units="mm",
        )
    )
    return cases


def raster_pattern(w, h):
    gray = []
    for y in range(h):
        for x in range(w):
            if (x // 3 + y // 2) % 5 == 0:
                v = 127 + (x % 3)  # near the 128 threshold
            elif (x * 5 + y * 3) % 11 < 5:
                v = 10 + (x * 7 + y * 13) % 80
            else:
                v = 180 + (x * 3 + y * 5) % 70
            gray.append(v)
    return gray


def raster_case(name, w, h, gray, dpi, step_mils, negate, engrave_up, feed):
    """Runs the raster code of k40_whisperer.py over a gray image."""
    from PIL import Image, ImageOps

    im = Image.new("L", (w, h))
    im.putdata(gray)
    if negate:
        im = ImageOps.invert(im)
    im1 = im.point(lambda x: 0 if x < 128 else 255, "1")
    px = im1.load()
    wim, him = im1.size
    ecoords = []
    loop = 1
    length = 0
    n_scanlines = 0
    im_height_mils = int(him / dpi * 1000.0)
    raster_step = int(step_mils)
    cutoff = 128
    for i_step in range(0, im_height_mils, raster_step):
        i = floor(i_step * dpi / 1000.0)
        line = []
        cnt = 1
        LEFT = 9999999
        RIGHT = -9999999
        for j in range(1, wim):
            if px[j, i] == px[j - 1, i]:
                cnt = cnt + 1
            else:
                if px[j - 1, i]:
                    laser = "U"
                else:
                    laser = "D"
                    LEFT = min(j - cnt, LEFT)
                    RIGHT = max(j, RIGHT)
                line.append((cnt, laser))
                cnt = 1
        if px[j - 1, i] > cutoff:
            laser = "U"
        else:
            laser = "D"
            LEFT = min(j - cnt, LEFT)
            RIGHT = max(j, RIGHT)
        line.append((cnt, laser))
        if LEFT != 9999999 and RIGHT != -9999999:
            length = length + (RIGHT - LEFT) / dpi
            n_scanlines = n_scanlines + 1
        y = (im_height_mils - i_step) / 1000.0
        x = 0
        for seg in line:
            delta = seg[0] / dpi
            if seg[1] == "D":
                loop = loop + 1
                ecoords.append([x, y, loop])
                ecoords.append([x + delta, y, loop])
            x = x + delta

    data = []
    inst = egv(target=lambda s: data.append(s))
    raster_step_egv = raster_step if engrave_up else -raster_step
    inst.make_egv_data(
        ecoords,
        startX=0,
        startY=him / dpi,
        units="in",
        Feed=feed,
        board_name="LASER-M2",
        Raster_step=raster_step_egv,
        FlipXoffset=0,
        Rapid_Feed_Rate=0,
        use_laser=True,
    )
    data = inst.strip_redundant_codes(data)
    text = "".join(chr(c) for c in data)
    return {
        "name": name,
        "width": w,
        "height": h,
        "dpi": dpi,
        "gray": gray,
        "raster_step_mils": step_mils,
        "negate": negate,
        "engrave_up": engrave_up,
        "feed": feed,
        "start_y_in": him / dpi,
        "ecoords": ecoords,
        "length_in": length,
        "n_scanlines": n_scanlines,
        "expected": text,
    }


def raster_cases():
    from math import floor  # noqa: F401 (used by raster_case)

    w, h = 32, 20
    gray = raster_pattern(w, h)
    cases = [
        raster_case("raster_500_2_down", w, h, gray, 500.0, 2.0, False, False, 100.0),
        raster_case("raster_500_2_up", w, h, gray, 500.0, 2.0, False, True, 100.0),
        raster_case("raster_1000_4_negate", w, h, gray, 1000.0, 4.0, True, False, 40.0),
        raster_case("raster_300_1_fast", 23, 17, raster_pattern(23, 17), 300.0, 1.0, False, False, 250.0),
    ]
    return cases


class _Flag:
    def __init__(self, value):
        self.value = value

    def get(self):
        return self.value


def _load_path_methods():
    """Compiles the path methods of k40_whisperer.py without importing it
    (the module needs tkinter and Pillow at import time)."""
    path = os.path.join(REF, "k40_whisperer.py")
    with open(path, encoding="utf-8", errors="replace") as f:
        lines = f.read().splitlines()
    start = next(
        i for i, line in enumerate(lines)
        if line.strip() == "def Sort_Paths(self,ecoords,i_loop=2):"
    )
    end = next(
        i for i, line in enumerate(lines)
        if line.strip() == "def scale_vector_coords(self,coords,startx,starty):"
    )
    code = "class Ref:\n" + "\n".join(lines[start:end])
    namespace = {"sqrt": sqrt}
    exec(compile(code, "k40_whisperer.py (path methods)", "exec"), namespace)
    return namespace["Ref"]


def _ecoords_from_loops(loops, close=True):
    ecoords = []
    for idx, pts in enumerate(loops, start=1):
        seq = list(pts)
        if close:
            seq.append(pts[0])
        for (x, y) in seq:
            ecoords.append([x, y, idx])
    return ecoords


def _box(x0, y0, x1, y1):
    return [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]


def paths_cases():
    ref_cls = _load_path_methods()
    sources = [
        ("two_squares", [_box(0, 0, 2, 2), _box(0.5, 0.5, 1.5, 1.5)], True),
        (
            "three_nested",
            [_box(0, 0, 3, 3), _box(0.5, 0.5, 2.5, 2.5), _box(1, 1, 2, 2)],
            True,
        ),
        (
            "disjoint",
            [_box(0, 0, 1, 1), _box(2, 2, 3, 3), _box(4, 1, 5, 2)],
            True,
        ),
        (
            "inner_offset",
            [
                _box(0, 0, 4, 4),
                _box(0.5, 0.5, 1.5, 1.5),
                _box(2.5, 2.5, 3.5, 3.5),
                _box(1.7, 1.7,2.3, 2.3),
            ],
            True,
        ),
        (
            "triangle_in_square",
            [_box(0, 0, 4, 4), [(1, 2), (3, 3), (2, 1)]],
            True,
        ),
        (
            "overlapping",
            [_box(0, 0, 2, 2), _box(1, 1, 3, 3), _box(0.2, 0.2, 0.6, 0.6)],
            True,
        ),
        (
            "open_paths",
            [
                [(0, 0), (1, 0), (1, 1)],
                [(5, 5), (6, 5)],
                [(2, 2), (3, 2), (3, 3), (2, 3)],
            ],
            False,
        ),
        (
            "reverse_winding",
            [
                [(0, 0), (0, 2), (3, 2), (3, 0)],
                [(0.5, 0.5), (0.5, 1.5), (1.5, 1.5), (1.5, 0.5)],
            ],
            True,
        ),
        (
            "near_loops",
            [
                [(0, 0), (1, 0)],
                [(1.001, 0), (2, 0)],
                [(2, 0.5), (0, 0.5), (0, 1), (2, 1)],
            ],
            False,
        ),
    ]
    out = []
    for name, loops, close in sources:
        ecoords = _ecoords_from_loops(loops, close)
        ref = ref_cls()
        inside = ref.optimize_paths([row[:] for row in ecoords], inside_check=True)
        ref = ref_cls()
        plain = ref.optimize_paths([row[:] for row in ecoords], inside_check=False)
        out.append(
            {
                "name": name,
                "ecoords": ecoords,
                "inside_check_true": inside,
                "inside_check_false": plain,
            }
        )
    return out


def mirror_cases():
    ref_cls = _load_path_methods()
    coords = [[0.5, 0.25, 1], [2.0, 1.5, 2], [0.0, 0.0, 3], [3.0, 2.0, 4]]
    bounds = [0.0, 3.0, 0.0, 2.0]
    out = []
    for mirror, rotate in [(True, False), (False, True), (True, True), (False, False)]:
        ref = ref_cls()
        ref.mirror = _Flag(mirror)
        ref.rotate = _Flag(rotate)
        ref.inputCSYS = _Flag(0)
        ref.Design_bounds = tuple(bounds)
        ref.RengData = type("R", (), {"image": None})()
        expected = ref.mirror_rotate_vector_coords([row[:] for row in coords])
        out.append(
            {
                "coords": coords,
                "design_bounds": bounds,
                "mirror": mirror,
                "rotate": rotate,
                "expected": expected,
            }
        )
    return out


def gcode_cases():
    import tempfile

    from ecoords import ECoord
    from g_code_library import G_Code_Rip

    sources = [
        (
            "lines",
            "(header comment)\nG21\nG90\nG0 X10 Y20\nG1 X30 Y20 F300\n"
            "G1 X30 Y40 S100\n; end\nM2\n",
        ),
        (
            "inches_arcs",
            "G20\nG0 X0 Y0\nG1 X1 Y0 F60\nG2 X1 Y1 I0.5 J0.5\n"
            "G3 X0 Y1 R0.5\nG0 X0.2 Y0.2\n",
        ),
        (
            "incremental",
            "G90\nG0 X1 Y1\nG91\nG1 X2 Y0 F30\nG1 Y1\nG90\nG1 X0 Y0\n",
        ),
        (
            "unsupported_warning",
            "G0 X0 Y0\nG1 X2 Y2 F50\nG1 X1 Y1 A10\nG81 X1 Y1\n",
        ),
        (
            "full_circle",
            "G21\nG0 X10 Y0\nG2 X10 Y0 I-10 J0 F200\n",
        ),
        (
            "rapid_then_cut",
            "G0 X0 Y0\nG1 X5 Y0 F100\nG0 X8 Y0\nG1 X12 Y0\nG0 X0 Y3\nG1 X4 Y3\n",
        ),
        (
            "g18_arc",
            "G18\nG0 X0 Z0\nG2 X1 Z0 I0.5 K0 F50\n",
        ),
    ]
    out = []
    with tempfile.TemporaryDirectory() as tmp:
        for name, text in sources:
            path = os.path.join(tmp, name + ".nc")
            with open(path, "w", encoding="utf-8") as f:
                f.write(text)
            rip = G_Code_Rip()
            messages = rip.Read_G_Code(
                path, XYarc2line=True, arc_angle=2, units="in", Accuracy=""
            )
            ecoords = rip.generate_laser_paths(rip.g_code_data)
            data = ECoord()
            data.set_ecoords(ecoords, data_sorted=True)
            out.append(
                {
                    "name": name,
                    "text": text,
                    "messages": messages,
                    "ecoords": ecoords,
                    "bounds": list(data.bounds),
                }
            )
    return out


def _dxf_text(units, layers, entities):
    pairs = [(0, "SECTION"), (2, "HEADER")]
    if units is not None:
        pairs += [(9, "$INSUNITS"), (70, units)]
    pairs += [(0, "ENDSEC")]
    pairs += [(0, "SECTION"), (2, "TABLES"), (0, "TABLE"), (2, "LAYER")]
    for name, color in layers:
        pairs += [(0, "LAYER"), (2, name), (70, 0), (62, color), (6, "CONTINUOUS")]
    pairs += [(0, "ENDTAB"), (0, "ENDSEC")]
    pairs += [
        (0, "SECTION"), (2, "BLOCKS"),
        (0, "BLOCK"), (8, "0"), (2, "B1"), (70, 0), (10, 5.0), (20, 3.0), (30, 0.0),
        (0, "LINE"), (8, "0"), (10, 0.0), (20, 0.0), (30, 0.0), (11, 10.0), (21, 0.0), (31, 0.0),
        (0, "CIRCLE"), (8, "0"), (10, 10.0), (20, 10.0), (30, 0.0), (40, 4.0),
        (0, "ENDBLK"), (8, "0"),
        (0, "ENDSEC"),
    ]
    pairs += [(0, "SECTION"), (2, "ENTITIES")] + entities + [(0, "ENDSEC"), (0, "EOF")]
    lines = []
    for code, value in pairs:
        lines.append(str(code))
        lines.append(str(value))
    return "\n".join(lines) + "\n"


def dxf_cases():
    from dxf import DXF_CLASS

    layer_list = [("0", 7), ("Engrave", 1), ("Cut", 5), ("Hidden", -1)]
    line = lambda layer, color, x1, y1: (
        [(0, "LINE"), (8, layer)]
        + ([(62, color)] if color is not None else [])
        + [(10, 0.0), (20, 0.0), (30, 0.0), (11, x1), (21, y1), (31, 0.0)]
    )
    ents = []
    ents += line("0", 256, 11.0, 22.0)
    ents += line("0", -1, 5.0, 5.0)
    ents += line("Hidden", None, 5.0, 5.0)
    ents += line("Cut", None, 5.0, 5.0)
    ents += line("Engrave", None, 3.0, 3.0)
    ents += line("Engrave", 1, 3.0, 3.0)
    ents += line("0", 150, 2.0, 1.0)
    ents += line("0", 5, 2.0, 1.0)
    ents += [(0, "ARC"), (8, "0"), (10, 20.0), (20, 10.0), (30, 0.0), (40, 10.0), (50, 0.0), (51, 90.0)]
    ents += [(0, "ARC"), (8, "0"), (10, 0.0), (20, 0.0), (30, 0.0), (40, 5.0), (50, 300.0), (51, 30.0)]
    ents += [(0, "CIRCLE"), (8, "Cut"), (10, 20.0), (20, 10.0), (30, 0.0), (40, 10.0)]
    ents += [
        (0, "LWPOLYLINE"), (8, "0"), (90, 4), (70, 1),
        (10, 0.0), (20, 0.0), (42, 0.4142),
        (10, 20.0), (20, 0.0),
        (10, 20.0), (20, 20.0), (42, -0.3),
        (10, 0.0), (20, 20.0),
    ]
    ents += [
        (0, "LWPOLYLINE"), (8, "0"), (62, 5), (90, 2), (70, 0),
        (10, 1.0), (20, 1.0), (10, 5.0), (20, 1.0),
    ]
    ents += [
        (0, "ELLIPSE"), (8, "0"), (10, 40.0), (20, 10.0), (30, 0.0),
        (11, 10.0), (21, 0.0), (31, 0.0), (40, 0.5), (41, 0.0), (42, 6.283185307179586),
    ]
    ents += [
        (0, "ELLIPSE"), (8, "0"), (10, 0.0), (20, 0.0), (30, 0.0),
        (11, 0.0), (21, 8.0), (31, 0.0), (40, 0.25), (41, 0.0), (42, 3.141592653589793),
    ]
    ents += [
        (0, "SPLINE"), (8, "0"), (70, 8), (71, 2), (72, 7), (73, 4),
        (40, 0.0), (40, 0.0), (40, 0.0), (40, 1.0), (40, 2.0), (40, 2.0), (40, 2.0),
        (10, 0.0), (20, 0.0), (10, 5.0), (20, 10.0), (10, 10.0), (20, 0.0), (10, 15.0), (20, 10.0),
    ]
    ents += [
        (0, "SPLINE"), (8, "0"), (70, 8), (71, 3), (72, 8), (73, 4),
        (40, 0.0), (40, 0.0), (40, 0.0), (40, 0.0), (40, 5.0), (40, 5.0), (40, 5.0), (40, 5.0),
        (41, 1.0), (41, 2.0), (41, 2.0), (41, 1.0),
        (10, 0.0), (20, 0.0), (10, 10.0), (20, 20.0), (10, 20.0), (20, 20.0), (10, 30.0), (20, 0.0),
    ]
    ents += [
        (0, "INSERT"), (8, "0"), (2, "B1"), (10, 50.0), (20, 60.0), (30, 0.0),
        (41, 2.0), (42, 1.5), (50, 30.0),
    ]
    ents += [
        (0, "SOLID"), (8, "0"), (10, 0.0), (20, 0.0), (30, 0.0), (11, 1.0), (21, 0.0), (31, 0.0),
        (12, 0.0), (22, 1.0), (32, 0.0), (13, 1.0), (23, 1.0), (33, 0.0),
    ]
    ents += [
        (0, "POLYLINE"), (8, "0"), (66, 1), (70, 1),
        (0, "VERTEX"), (8, "0"), (10, 0.0), (20, 0.0), (30, 0.0), (42, 0.4),
        (0, "VERTEX"), (8, "0"), (10, 20.0), (20, 0.0), (30, 0.0),
        (0, "VERTEX"), (8, "0"), (10, 20.0), (20, 15.0), (30, 0.0),
        (0, "SEQEND"), (8, "0"),
    ]
    ents += [
        (0, "POLYLINE"), (8, "0"), (70, 0),
        (0, "VERTEX"), (8, "0"), (10, 1.0), (20, 1.0), (30, 0.0),
        (0, "VERTEX"), (8, "0"), (10, 2.0), (20, 3.0), (30, 0.0),
        (0, "SEQEND"), (8, "0"),
    ]
    ents += [(0, "HATCH"), (8, "0"), (10, 0.0), (20, 0.0)]
    ents += [(0, "TEXT"), (8, "0"), (10, 0.0), (20, 0.0), (40, 1.0), (1, "hola")]
    ents += [(0, "3DFACE"), (8, "0"), (10, 0.0), (20, 0.0)]
    ents += [(0, "SEQEND"), (8, "0")]
    ents += [(0, "VERTEX"), (8, "0"), (10, 0.0), (20, 0.0)]
    ents += [(0, "LEADER"), (8, "0"), (10, 0.0), (20, 0.0), (10, 5.0), (20, 0.0), (10, 5.0), (20, 5.0)]
    ents += [(0, "LEADER"), (8, "0"), (10, 1.0), (20, 1.0)]

    simple = line("0", None, 10.0, 5.0) + [
        (0, "ARC"), (8, "0"), (10, 3.0), (20, 4.0), (30, 0.0), (40, 6.0), (50, 10.0), (51, 200.0)
    ]
    inches = [
        (0, "CIRCLE"), (8, "0"), (10, 1.0), (20, 2.0), (30, 0.0), (40, 0.5),
        (0, "LWPOLYLINE"), (8, "0"), (70, 0), (10, 0.0), (20, 0.0), (10, 2.0), (20, 1.0),
    ]
    sources = [
        ("mixed_mm", 4, layer_list, ents),
        ("unitless", None, [("0", 7)], simple),
        ("inches", 1, [("0", 7)], inches),
    ]
    scale_table = {
        "Inches": 1.0,
        "Feet": 12.0,
        "Miles": 5280.0 * 12.0,
        "Millimeters": 1.0 / 25.4,
        "Centimeters": 1.0 / 2.54,
        "Meters": 1.0 / 254.0,
        "Kilometers": 1.0 / 254000.0,
        "Microinches": 1.0 / 1000000.0,
        "Mils": 1.0 / 1000.0,
    }
    out = []
    for name, units, layers, entities in sources:
        text = _dxf_text(units, layers, entities)
        tol = 0.0005
        imp = DXF_CLASS()
        fd = io.StringIO(text)
        imp.GET_DXF_DATA(fd, lin_tol=tol, get_units=True, units=None)
        declared = imp.units
        chosen = "Millimeters" if declared == "Unitless" else declared
        scale = scale_table[chosen]
        fd.seek(0)
        imp.GET_DXF_DATA(fd, lin_tol=tol / scale, get_units=False, units=None)
        cut = imp.DXF_COORDS_GET_TYPE(engrave=False, new_origin=False)
        engrave = imp.DXF_COORDS_GET_TYPE(engrave=True, new_origin=False)
        messages = [m for m in imp.dxf_messages.split("\n") if m != ""]
        out.append(
            {
                "name": name,
                "text": text,
                "units": chosen,
                "declared_units": declared,
                "scale": scale,
                "cut": cut,
                "engrave": engrave,
                "messages": messages,
            }
        )
    return out


def main():
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, "speed_cases.json"), "w", encoding="utf-8") as f:
        json.dump(speed_cases(), f, indent=1)
    with open(os.path.join(OUT, "egv_cases.json"), "w", encoding="utf-8") as f:
        json.dump(egv_cases(), f, indent=1)
    with open(os.path.join(OUT, "raster_cases.json"), "w", encoding="utf-8") as f:
        json.dump(raster_cases(), f, indent=1)
    with open(os.path.join(OUT, "paths_cases.json"), "w", encoding="utf-8") as f:
        json.dump(paths_cases(), f, indent=1)
    with open(os.path.join(OUT, "mirror_cases.json"), "w", encoding="utf-8") as f:
        json.dump(mirror_cases(), f, indent=1)
    with open(os.path.join(OUT, "gcode_cases.json"), "w", encoding="utf-8") as f:
        json.dump(gcode_cases(), f, indent=1)
    with open(os.path.join(OUT, "dxf_cases.json"), "w", encoding="utf-8") as f:
        json.dump(dxf_cases(), f, indent=1)
    print("fixtures written to", OUT)


if __name__ == "__main__":
    main()
