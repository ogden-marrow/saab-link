"""Grid router (outer layers) for obd.kicad_pcb (from the thermostat boards).

Routes every net pad-to-pad on a 0.1 mm grid with A* (tools/astar.c), keeping DRC clearances by stamping
inflated copper into owner maps. Then pours GND on all four layers.

    cc -O2 -shared -fPIC -o hardware/tools/astar.so hardware/tools/astar.c
    python3 hardware/tools/route.py hardware/obd.kicad_pcb [seed [attempts [output]]]
"""
import ctypes
import math
import os
import random
import sys

import numpy as np
import pcbnew

sys.path.insert(0, os.path.dirname(__file__))
from place import BOARD_H, BOARD_W, OUTLINE, OX, OY, POWER_NETS  # noqa: E402

SHUFFLE = 1                  # how much the seed reorders nets of similar size
# supply loop, then the tight-pitch USB pins, then the supply feed: short and direct because they go first
FIRST = {"SW": 9, "BOOT": 9, "COMP": 8, "FB": 8, "COMP_RC": 8, "RT": 8, "USB_DN": 7, "USB_DP": 7, "VBUS": 6, "VIN": 5, "OUT1_G": 4, "OUT2_G": 4, "BAT_SENSE": 3, "CAN_L": 3, "CAN_H": 3}
G = 0.05                     # grid pitch, mm
CLR = 0.15                   # copper clearance used for routing (board rule 0.15)
EDGE = 0.3                   # copper to board edge
M = 0.04                     # grid slack
W_SIG, W_POW = 0.2, 0.5
VIA_D, VIA_DRILL = 0.6, 0.3
X0, Y0 = OX - BOARD_W / 2, OY - BOARD_H / 2
NX, NY = int(round(BOARD_W / G)) + 1, int(round(BOARD_H / G)) + 1

R_SIG = CLR + W_SIG / 2 + M
R_POW = CLR + W_POW / 2 + M
R_VIA = CLR + VIA_D / 2 + M

lib = ctypes.CDLL(os.path.join(os.path.dirname(__file__), "astar.so"))
u8p = np.ctypeslib.ndpointer(np.uint8, flags="C")
i32p = np.ctypeslib.ndpointer(np.int32, flags="C")
lib.astar.argtypes = [ctypes.c_int, ctypes.c_int, u8p, u8p, u8p, u8p, i32p, ctypes.c_int, ctypes.c_int,
                      ctypes.c_int, i32p, ctypes.c_int]
lib.astar.restype = ctypes.c_int

xs = X0 + np.arange(NX) * G  # numpy grid; use px() for pcbnew
ys = Y0 + np.arange(NY) * G


class Maps:
    def __init__(self):
        z = lambda: np.zeros((2, NY, NX), np.int32)  # noqa: E731
        self.sig, self.pow, self.via = z(), z(), z()

    def stamp(self, layers, dist_fn, bbox, net):
        """dist_fn(X, Y) -> distance from copper (0 inside). net None: obstacle for all."""
        targets = [(self.sig, R_SIG), (self.pow, R_POW), (self.via, R_VIA)]
        rmax = max(r for _, r in targets) + 0.6  # bbox is the centreline/outline; copper reaches beyond it
        x0, y0, x1, y1 = bbox
        i0, i1 = np.searchsorted(xs, x0 - rmax), np.searchsorted(xs, x1 + rmax, "right")
        j0, j1 = np.searchsorted(ys, y0 - rmax), np.searchsorted(ys, y1 + rmax, "right")
        if i0 >= i1 or j0 >= j1:
            return
        X, Y = np.meshgrid(xs[i0:i1], ys[j0:j1])
        d = dist_fn(X, Y)
        for arr, r in targets:
            hit = d <= r
            for lyr in layers:
                a = arr[lyr, j0:j1, i0:i1]
                if net is None:
                    a[hit] = -1
                else:
                    a[hit & (a == 0)] = net
                    a[hit & (a != net)] = -1


def block_vias(maps, x, y, r=VIA_D + 0.3):
    """No second via (any net) within r of this one: keeps drill-to-drill spacing."""
    j0, j1 = np.searchsorted(ys, y - r), np.searchsorted(ys, y + r, "right")
    i0, i1 = np.searchsorted(xs, x - r), np.searchsorted(xs, x + r, "right")
    X, Y = np.meshgrid(xs[i0:i1], ys[j0:j1])
    maps.via[:, j0:j1, i0:i1][:, np.hypot(X - x, Y - y) <= r] = -1


def rect_dist(cx, cy, hw, hh):
    return lambda X, Y: np.hypot(np.maximum(abs(X - cx) - hw, 0), np.maximum(abs(Y - cy) - hh, 0))


def seg_dist(ax, ay, bx, by, hw):
    def f(X, Y):
        dx, dy = bx - ax, by - ay
        L = dx * dx + dy * dy
        t = np.zeros_like(X) if L == 0 else np.clip(((X - ax) * dx + (Y - ay) * dy) / L, 0, 1)
        return np.maximum(np.hypot(X - (ax + t * dx), Y - (ay + t * dy)) - hw, 0)
    return f


def mm(v):
    return pcbnew.ToMM(v)


def pad_rect(pad):
    bb = pad.GetBoundingBox()
    return mm(bb.GetLeft()), mm(bb.GetTop()), mm(bb.GetRight()), mm(bb.GetBottom())


def add_via(board, maps, net, nid, j, i):
    v = pcbnew.PCB_VIA(board)
    v.SetPosition(pcbnew.VECTOR2I(pcbnew.FromMM(float(xs[i])), pcbnew.FromMM(float(ys[j]))))
    v.SetWidth(pcbnew.FromMM(VIA_D))
    v.SetDrill(pcbnew.FromMM(VIA_DRILL))
    v.SetNet(net)
    board.Add(v)
    maps.stamp([0, 1], seg_dist(xs[i], ys[j], xs[i], ys[j], VIA_D / 2), (xs[i], ys[j], xs[i], ys[j]), nid)
    block_vias(maps, xs[i], ys[j])


def ground_vias(board, maps, pads, nid, net, via_at):
    """Before anything else, take every surface-mount ground pad down to the planes: 1 via, 2 for large pads, 4 for a thermal pad."""
    failed, legs = [], {ref.split(".")[0] for layers, _, ref in pads if len(layers) == 2}
    for layers, (x0, y0, x1, y1), ref in sorted(pads, key=lambda p: (p[1][2] - p[1][0]) * (p[1][3] - p[1][1])):
        if ref.split(".")[0] in legs:  # plated legs (USB shell, U1's thermal vias) reach the planes; the pour joins the rest
            continue
        area = (x1 - x0) * (y1 - y0)
        want, got = 4 if area > 8 else 2 if area > 2 else 1, []
        i0, i1 = np.searchsorted(xs, [x0 - 2, x1 + 2])
        j0, j1 = np.searchsorted(ys, [y0 - 2, y1 + 2])
        free = lambda m: (m[..., j0:j1, i0:i1] == 0) | (m[..., j0:j1, i0:i1] == nid)  # noqa: E731
        ok = free(maps.via).all(0) & free(maps.sig).all(0)
        J, I = np.nonzero(ok)
        far = np.hypot(np.maximum(np.maximum(x0 - xs[I + i0], xs[I + i0] - x1), 0), np.maximum(np.maximum(y0 - ys[J + j0], ys[J + j0] - y1), 0))
        qx, qy = (x1 - x0) / 4, (y1 - y0) / 4
        for k in np.argsort(far, kind="stable"):
            j, i = int(J[k] + j0), int(I[k] + i0)
            if any(math.hypot(j - a, i - b) * G < 1.0 for a, b in got):
                continue
            pi = int(round((min(max(xs[i], x0 + qx), x1 - qx) - X0) / G))  # nearest point well inside the pad
            pj = int(round((min(max(ys[j], y0 + qy), y1 - qy) - Y0) / G))
            n = max(abs(pj - j), abs(pi - i), 1)
            line = np.rint(np.linspace((pj, pi), (j, i), n + 1)).astype(int).T
            for own, width in ((maps.pow, W_POW), (maps.sig, W_SIG)):
                if np.isin(own[layers[0]][line[0], line[1]], (0, nid)).all():
                    emit(board, maps, net, nid, [(layers[0], pj, pi), (layers[0], j, i)], width)
                    add_via(board, maps, net, nid, j, i)
                    via_at.add((j, i))
                    got.append((j, i))
                    break
            if len(got) == want:
                break
        if not got:
            failed.append(("GND", [ref]))
    return failed


def route_once(path, first, rng):
    board = pcbnew.LoadBoard(path)
    tr = board.Tracks()
    while tr.size():
        board.Remove(tr.front())
    for z in list(board.Zones()):
        if not z.GetIsRuleArea():
            board.Remove(z)
    maps = Maps()
    netid, pads_by_net = {}, {}

    for fp in board.GetFootprints():
        for pad in fp.Pads():
            x0, y0, x1, y1 = pad_rect(pad)
            cx, cy, hw, hh = (x0 + x1) / 2, (y0 + y1) / 2, (x1 - x0) / 2, (y1 - y0) / 2
            if pad.GetAttribute() == pcbnew.PAD_ATTRIB_NPTH:
                maps.stamp([0, 1], rect_dist(cx, cy, hw + 0.1, hh + 0.1), (x0 - 0.1, y0 - 0.1, x1 + 0.1, y1 + 0.1), None)
                continue
            layers = [l for l, lid in ((0, pcbnew.F_Cu), (1, pcbnew.B_Cu)) if pad.IsOnLayer(lid)]
            name = pad.GetNetname()
            if name and not name.startswith("unconnected"):
                nid = netid.setdefault(name, len(netid) + 1)
                pads_by_net.setdefault(name, []).append((layers, (x0, y0, x1, y1), f"{fp.GetReference()}.{pad.GetNumber()}"))
                maps.stamp(layers, rect_dist(cx, cy, hw, hh), (x0, y0, x1, y1), nid)
            else:  # unconnected pad: obstacle for everyone
                maps.stamp(layers, rect_dist(cx, cy, hw, hh), (x0, y0, x1, y1), None)
            # no vias in or next to any pad
            j0, j1 = np.searchsorted(ys, y0 - R_VIA), np.searchsorted(ys, y1 + R_VIA, "right")
            i0, i1 = np.searchsorted(xs, x0 - R_VIA), np.searchsorted(xs, x1 + R_VIA, "right")
            maps.via[:, j0:j1, i0:i1] = -1
        for z in fp.Zones():  # antenna keep-out (tracks/vias/pour all forbidden) (rule area in the module footprint)
            bb = z.GetBoundingBox()
            r = (mm(bb.GetLeft()), mm(bb.GetTop()), mm(bb.GetRight()), mm(bb.GetBottom()))
            maps.stamp([0, 1], rect_dist((r[0] + r[2]) / 2, (r[1] + r[3]) / 2, (r[2] - r[0]) / 2, (r[3] - r[1]) / 2), r, None)

    for z in board.Zones():
        if z.GetIsRuleArea() and z.GetDoNotAllowVias():
            bb = z.GetBoundingBox()
            i0, i1 = np.searchsorted(xs, mm(bb.GetLeft()) - R_VIA), np.searchsorted(xs, mm(bb.GetRight()) + R_VIA, "right")
            j0, j1 = np.searchsorted(ys, mm(bb.GetTop()) - R_VIA), np.searchsorted(ys, mm(bb.GetBottom()) + R_VIA, "right")
            maps.via[:, j0:j1, i0:i1] = -1
        if z.GetIsRuleArea() and z.GetDoNotAllowTracks():
            bb = z.GetBoundingBox()
            lyrs = [l for l, lid in ((0, pcbnew.F_Cu), (1, pcbnew.B_Cu)) if z.IsOnLayer(lid)]
            for arr, r in ((maps.sig, R_SIG), (maps.pow, R_POW)):
                i0, i1 = np.searchsorted(xs, mm(bb.GetLeft()) - r), np.searchsorted(xs, mm(bb.GetRight()) + r, "right")
                j0, j1 = np.searchsorted(ys, mm(bb.GetTop()) - r), np.searchsorted(ys, mm(bb.GetBottom()) + r, "right")
                for l in lyrs:
                    arr[l, j0:j1, i0:i1] = -1

    # board edge: everything outside the outline (incl. the tongue slot) is an obstacle, with edge clearance
    poly = [(OX + x, OY - y) for x, y in OUTLINE]
    X, Y = np.meshgrid(xs, ys)
    inside = np.zeros(X.shape, bool)  # even-odd ray cast
    for (ax, ay), (bx, by) in zip(poly, poly[1:] + poly[:1]):
        if ay == by:
            continue
        cross = ((ay > Y) != (by > Y)) & (X < (bx - ax) * (Y - ay) / (by - ay) + ax)
        inside ^= cross
    # distance to outside via segment distances to each outline edge
    dedge = np.full(X.shape, 1e9)
    for a, b in zip(poly, poly[1:] + poly[:1]):
        dedge = np.minimum(dedge, seg_dist(a[0], a[1], b[0], b[1], 0)(X, Y))
    extra = EDGE - CLR
    for arr, r in ((maps.sig, R_SIG), (maps.pow, R_POW), (maps.via, R_VIA)):
        arr[:, (~inside) | (dedge <= r + extra)] = -1

    lib_out = np.zeros(400000, np.int32)
    via_at = set()
    order = sorted(sorted(pads_by_net), key=lambda n: (-first.get(n, 0), n == "GND", n in POWER_NETS, len(pads_by_net[n]) + rng.random() * 3 * SHUFFLE))
    nets_by_name = board.GetNetsByName()
    failed = ground_vias(board, maps, pads_by_net["GND"], netid["GND"], nets_by_name["GND"], via_at)
    for name in order:
        if name == "GND":  # the planes join it
            continue
        pads = pads_by_net[name]
        if len(pads) < 2:
            continue
        nid = netid[name]
        wide = name in POWER_NETS
        own = maps.pow if wide else maps.sig
        passable = ((own == 0) | (own == nid))
        viaok = ((maps.via[0] == 0) | (maps.via[0] == nid)) & ((maps.via[1] == 0) | (maps.via[1] == nid))
        viaok &= passable[0] & passable[1]

        def cells(pad):
            layers, (x0, y0, x1, y1), _ = pad
            m = np.zeros((2, NY, NX), np.uint8)
            # land in the central half of the pad: a round TH pad's bounding-box corners are not copper
            qx, qy = (x1 - x0) / 4, (y1 - y0) / 4
            i0, i1 = np.searchsorted(xs, x0 + qx), np.searchsorted(xs, x1 - qx, "right")
            j0, j1 = np.searchsorted(ys, y0 + qy), np.searchsorted(ys, y1 - qy, "right")
            for l in layers:
                m[l, j0:j1, i0:i1] = 1
            return m

        pm = [cells(p) for p in pads]
        src = pm[0].copy()
        left = list(range(1, len(pads)))
        width = W_POW if wide else W_SIG
        while left:
            tgt = np.zeros_like(src)
            tp = []
            for k in left:
                tgt |= pm[k]
                b = pads[k][1]
                tp += [int(((b[0] + b[2]) / 2 - X0) / G), int(((b[1] + b[3]) / 2 - Y0) / G)]
            pas = (passable | src | tgt).astype(np.uint8)
            viaok &= (maps.via[0] != -1) & (maps.via[1] != -1)  # vias this net just placed
            n = lib.astar(NX, NY, np.ascontiguousarray(pas), np.ascontiguousarray(viaok.astype(np.uint8)),
                          np.ascontiguousarray(src), np.ascontiguousarray(tgt), np.array(tp, np.int32),
                          len(tp) // 2, 60, 3, lib_out, len(lib_out))
            if n < 0:
                failed.append((name, [pads[k][2] for k in left]))
                break
            cellsp = lib_out[:n][::-1]
            end = cellsp[-1]
            hit = [k for k in left if pm[k].ravel()[end]][0]
            left.remove(hit)
            src |= pm[hit]
            # emit segments / vias
            L, J, I = np.unravel_index(cellsp, (2, NY, NX))
            pts = list(zip(L.tolist(), J.tolist(), I.tolist()))
            run = [pts[0]]
            laid = []
            for p in pts[1:] + [None]:
                if p is not None and p[0] == run[-1][0]:
                    run.append(p)
                    continue
                run = smooth(run, pas[run[0][0]])
                laid += run
                emit(board, maps, nets_by_name[name], nid, run, width)
                if p is not None and (run[-1][1], run[-1][2]) in via_at:  # already a via here
                    run = [p]
                    continue
                if p is not None:  # layer change -> via at run end
                    _, j, i = run[-1]
                    via_at.add((j, i))
                    add_via(board, maps, nets_by_name[name], nid, j, i)
                    run = [p]
            for l, j, i in laid:  # the copper actually laid (smoothed), not the raw A* cells
                src[l, j, i] = 1
            # refresh passability for this net (its own new copper is fine, but nothing else changed)
    return board, failed


def main(path, seed=0, attempts=12, out=None):
    rng, first, best = random.Random(seed), dict(FIRST), None
    for attempt in range(attempts):
        board, failed = route_once(path, first, rng)
        print(f"attempt {attempt}: {len(failed)} failed", [(f[0], f[1]) for f in failed], flush=True)
        if best is None or len(failed) < len(best[1]):
            best = (board, failed)
        if not failed:
            break
        for name, _ in failed:  # failed nets go first next time
            first[name] = first.get(name, 0) + 1 + attempt
    board, failed = best
    pour_gnd(board)
    pcbnew.SaveBoard(out or path, board)
    for f in failed:
        print("FAILED", f)


def _ray(a, b):
    """Cells from a to b (inclusive) along an octilinear line; None if a->b is not octilinear."""
    dj, di = b[0] - a[0], b[1] - a[1]
    if dj and di and abs(dj) != abs(di):
        return None
    n = max(abs(dj), abs(di))
    sj, si = (dj > 0) - (dj < 0), (di > 0) - (di < 0)
    return [(a[0] + k * sj, a[1] + k * si) for k in range(n + 1)]


def _octi(a, b):
    """Two candidate octilinear paths a->b: diagonal then straight, straight then diagonal (lists of cells)."""
    dj, di = b[0] - a[0], b[1] - a[1]
    d = min(abs(dj), abs(di))
    sj, si = (dj > 0) - (dj < 0), (di > 0) - (di < 0)
    m1 = (a[0] + d * sj, a[1] + d * si)                  # diagonal first
    m2 = (b[0] - d * sj, b[1] - d * si)                  # straight first
    out = []
    for m in (m1, m2):
        p, q = _ray(a, m), _ray(m, b)
        if p is not None and q is not None:
            out.append(p + q[1:])
    return out


def smooth(run, pas_l):
    """Pull a grid path taut into few 45-degree / orthogonal segments, staying on passable cells (same layer)."""
    if len(run) < 3:
        return run
    l = run[0][0]
    cells = [(j, i) for _, j, i in run]
    ok = lambda path: all(pas_l[j, i] for j, i in path)  # noqa: E731
    out, i = [cells[0]], 0
    while i < len(cells) - 1:
        n = len(cells) - 1 - i
        step = max(1, n // 48)
        cand = list(range(len(cells) - 1, i, -step))
        best = None
        for j in cand:
            for path in _octi(cells[i], cells[j]):
                if ok(path):
                    best = (j, path)
                    break
            if best:
                break
        if best is None:
            out.append(cells[i + 1])
            i += 1
            continue
        j, path = best
        # refine: push further (between j and the next coarser candidate)
        for jj in range(min(len(cells) - 1, j + step - 1), j, -1):
            got = next((p for p in _octi(cells[i], cells[jj]) if ok(p)), None)
            if got:
                j, path = jj, got
                break
        out += path[1:]
        i = j
    return [(l, j, i) for j, i in out]


def emit(board, maps, net, nid, run, width):
    # compress to corner points
    pts = [run[0]]
    for a, b, c in zip(run, run[1:], run[2:]):
        if (b[1] - a[1], b[2] - a[2]) != (c[1] - b[1], c[2] - b[2]):
            pts.append(b)
    if len(run) > 1:
        pts.append(run[-1])
    layer = pcbnew.F_Cu if run[0][0] == 0 else pcbnew.B_Cu
    for a, b in zip(pts, pts[1:]):
        ax, ay, bx, by = (float(v) for v in (xs[a[2]], ys[a[1]], xs[b[2]], ys[b[1]]))
        t = pcbnew.PCB_TRACK(board)
        t.SetStart(pcbnew.VECTOR2I(pcbnew.FromMM(ax), pcbnew.FromMM(ay)))
        t.SetEnd(pcbnew.VECTOR2I(pcbnew.FromMM(bx), pcbnew.FromMM(by)))
        t.SetWidth(pcbnew.FromMM(width))
        t.SetLayer(layer)
        t.SetNet(net)
        board.Add(t)
        maps.stamp([run[0][0]], seg_dist(ax, ay, bx, by, width / 2), (min(ax, bx), min(ay, by), max(ax, bx), max(ay, by)), nid)


def pour_gnd(board):
    gnd = board.GetNetsByName()["GND"]
    for layer in (pcbnew.F_Cu, pcbnew.In1_Cu, pcbnew.In2_Cu, pcbnew.B_Cu):
        z = pcbnew.ZONE(board)
        z.SetLayer(layer)
        z.SetNet(gnd)
        o = z.Outline()
        o.NewOutline()
        for x, y in OUTLINE:
            o.Append(pcbnew.FromMM(OX + x), pcbnew.FromMM(OY - y))
        z.SetLocalClearance(pcbnew.FromMM(0.25))
        z.SetMinThickness(pcbnew.FromMM(0.25))
        z.SetThermalReliefGap(pcbnew.FromMM(0.3))
        z.SetThermalReliefSpokeWidth(pcbnew.FromMM(0.4))
        z.SetPadConnection(pcbnew.ZONE_CONNECTION_FULL)  # solid: thermal-via pads and 0402s starve on spokes
        z.SetIslandRemovalMode(pcbnew.ISLAND_REMOVAL_MODE_ALWAYS)
        board.Add(z)
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())
    stitch_gnd(board, gnd)


STITCH = 5.0   # mm grid of F.Cu<->B.Cu ground stitching vias


def _all(dq):  # this pcbnew build's SWIG deque iterator is broken; rotate through it instead
    out = []
    for _ in range(dq.size()):
        it = dq.front(); dq.pop_front(); dq.push_back(it); out.append(it)
    return out


def stitch_gnd(board, gnd):
    zones = [z for z in board.Zones() if not z.GetIsRuleArea() and z.GetNetCode() == gnd.GetNetCode()]
    rules = [z for z in board.Zones() if z.GetIsRuleArea() and z.GetDoNotAllowVias()]
    # no stitching under any part (covers the module's antenna keep-out, which lives in its footprint)
    boxes = []
    for fp in board.GetFootprints():
        bb = fp.GetBoundingBox(False)
        boxes.append(tuple(pcbnew.ToMM(v) for v in (bb.GetLeft(), bb.GetTop(), bb.GetRight(), bb.GetBottom())))
    holes = [(pcbnew.ToMM(t.GetPosition().x), pcbnew.ToMM(t.GetPosition().y)) for t in _all(board.Tracks()) if t.GetClass() == "PCB_VIA"]
    holes += [(pcbnew.ToMM(pd.GetPosition().x), pcbnew.ToMM(pd.GetPosition().y)) for pd in board.GetPads() if pd.HasHole()]
    pads = [((a + c) / 2, (b + d) / 2, (c - a) / 2, (d - b) / 2) for a, b, c, d in map(pad_rect, board.GetPads())]
    outer = [z for z in zones if z.GetLayer() in (pcbnew.F_Cu, pcbnew.B_Cu)]
    r = VIA_D / 2 + 0.05
    xs = [x for x, _ in OUTLINE]; ys = [y for _, y in OUTLINE]
    n = 0

    def drop(x, y):  # a ground via at board (x, y), if both outer pours have room for it
        nonlocal n
        ring = [(0, 0)] + [(r * math.cos(k * math.pi / 4), r * math.sin(k * math.pi / 4)) for k in range(8)]
        pts = [pcbnew.VECTOR2I(pcbnew.FromMM(OX + x + dx), pcbnew.FromMM(OY - y + dy)) for dx, dy in ring]
        if not all(z.HitTestFilledArea(z.GetLayer(), p) for z in outer for p in pts) or any(z.Outline().Contains(pts[0]) for z in rules):
            return False
        if any(math.hypot(OX + x - hx, OY - y - hy) < 0.9 for hx, hy in holes) or any(math.hypot(max(abs(OX + x - cx) - hw, 0), max(abs(OY - y - cy) - hh, 0)) < VIA_D / 2 + 0.15 for cx, cy, hw, hh in pads):
            return False
        v = pcbnew.PCB_VIA(board)
        v.SetPosition(pts[0])
        v.SetWidth(pcbnew.FromMM(VIA_D))
        v.SetDrill(pcbnew.FromMM(VIA_DRILL))
        v.SetNet(gnd)
        board.Add(v)
        holes.append((OX + x, OY - y))
        n += 1
        return True

    y = min(ys) + STITCH / 2
    while y < max(ys):
        x = min(xs) + STITCH / 2
        while x < max(xs):
            under = any(a - 0.6 < OX + x < c + 0.6 and b - 0.6 < OY - y < d + 0.6 for a, b, c, d in boxes)
            if not under and all(math.hypot(OX + x - hx, OY - y - hy) > 2.0 for hx, hy in holes):
                drop(x, y)
            x += STITCH
        y += STITCH
    print("stitching vias:", n)
    pcbnew.ZONE_FILLER(board).Fill(board.Zones())


if __name__ == "__main__":
    main(sys.argv[1], *map(int, sys.argv[2:4]), *sys.argv[4:])
