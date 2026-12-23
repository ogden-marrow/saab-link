"""Grid router (outer layers) for both boards (from the thermostat boards).

Routes every net pad-to-pad on a fine grid with A* (tools/astar.c), keeping DRC clearances by stamping
inflated copper into owner maps. A net that finds no free way goes through others at a price; those are lifted and
routed again, and contested ground gets dearer each time. Then pours the planes: LAYOUT.PLANES, else GND everywhere.

    cc -O2 -shared -fPIC -o hardware/tools/astar.so hardware/tools/astar.c
    python3 hardware/tools/route.py hardware/obd.kicad_pcb [seed [max reroutes [output]]]
"""
import ctypes
import importlib
import math
import os
import random
import sys

import numpy as np
import pcbnew

sys.path.insert(0, os.path.dirname(__file__))
LAYOUT = importlib.import_module(os.environ.get("LAYOUT", "place"))  # place_b for rev B
BOARD_H, BOARD_W, OUTLINE, OX, OY, POWER_NETS = (getattr(LAYOUT, k) for k in ("BOARD_H", "BOARD_W", "OUTLINE", "OX", "OY", "POWER_NETS"))

SHUFFLE = 1                  # how much the seed reorders nets of similar size
FIRST = LAYOUT.FIRST
PLANES = getattr(LAYOUT, "PLANES", {"In2.Cu": "GND"})  # what the second inner layer carries
BACK = getattr(LAYOUT, "BACK", 3)  # extra cost of the bottom layer, in tenths
INWARD = getattr(LAYOUT, "INWARD", ())  # fine-pitch chips whose plane vias belong under the body
G = getattr(LAYOUT, "GRID", 0.05)  # pitch, mm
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
    x, y = float(xs[i]), float(ys[j])
    board.Add(via_item(net, board, x, y))
    maps.stamp([0, 1], seg_dist(x, y, x, y, VIA_D / 2), (x, y, x, y), nid)
    block_vias(maps, x, y)


def ground_vias(board, maps, pads, nid, net, via_at):
    """Before anything else, take every surface-mount pad of a plane's net down to it: 1 via, 2 for large pads, 4 for a thermal pad."""
    failed, legs = [], {ref.split(".")[0] for layers, _, ref in pads if len(layers) == 2}
    for layers, (x0, y0, x1, y1), ref in sorted(pads, key=lambda p: (p[1][2] - p[1][0]) * (p[1][3] - p[1][1])):
        if ref.split(".")[0] in legs:  # plated legs (USB shell, U1's thermal vias) reach the planes; the pour joins the rest
            continue
        area = (x1 - x0) * (y1 - y0)
        want, got = 4 if area > 8 else 2 if area > 2 else 1, []
        i0, i1 = np.searchsorted(xs, [x0 - 3, x1 + 3])
        j0, j1 = np.searchsorted(ys, [y0 - 3, y1 + 3])
        free = lambda m: (m[..., j0:j1, i0:i1] == 0) | (m[..., j0:j1, i0:i1] == nid)  # noqa: E731
        ok = free(maps.via).all(0) & free(maps.sig).all(0)
        J, I = np.nonzero(ok)
        far = np.hypot(np.maximum(np.maximum(x0 - xs[I + i0], xs[I + i0] - x1), 0), np.maximum(np.maximum(y0 - ys[J + j0], ys[J + j0] - y1), 0))
        if ref.split(".")[0] in INWARD:  # under the chip, or the via fences in the neighbouring pins
            c = board.FindFootprintByReference(ref.split(".")[0]).GetPosition()
            cx, cy = mm(c.x), mm(c.y)
            far = far + 5 * (np.maximum(abs(xs[I + i0] - cx), abs(ys[J + j0] - cy)) > max(abs((x0 + x1) / 2 - cx), abs((y0 + y1) / 2 - cy)) - 0.5)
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
            failed.append((net.GetNetname(), [ref]))
    return failed


def route_once(path, rng, budget):
    board = pcbnew.LoadBoard(path)
    if board.Tracks().size():
        sys.exit("already routed: run the placement script first")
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

    via_at, by_name = set(), board.GetNetsByName()
    planes = sorted({"GND", *PLANES.values()})
    failed = []
    for name in planes:  # these nets are joined by their planes: each pad only needs a via
        failed += ground_vias(board, maps, pads_by_net[name], netid[name], by_name[name], via_at)
    order = sorted((n for n in sorted(pads_by_net) if n not in planes and len(pads_by_net[n]) > 1),
                   key=lambda n: (-FIRST.get(n, 0), n in POWER_NETS, len(pads_by_net[n]) + rng.random() * 3 * SHUFFLE))
    router = Router(board, maps, netid, pads_by_net, via_at)
    return board, failed + router.run(order, budget)


class Router:
    """Rip-up and reroute. `fixed` holds pads, plane vias and the edge; `live` adds the tracks laid so far."""

    def __init__(self, board, fixed, netid, pads, via_at):
        self.board, self.fixed, self.netid, self.pads, self.fixed_vias = board, fixed, netid, pads, via_at
        self.nets = board.GetNetsByName()
        self.laid = {}                                        # net -> [(board item, layers, segment)]
        self.price = np.zeros((2, NY, NX), np.uint8)          # grows where nets have fought
        self.out = np.zeros(400000, np.int32)
        self.refresh()

    def refresh(self):
        self.live = Maps.__new__(Maps)
        self.live.sig, self.live.pow, self.live.via = (a.copy() for a in (self.fixed.sig, self.fixed.pow, self.fixed.via))
        for name, items in self.laid.items():
            for _, layers, (ax, ay, bx, by, hw) in items:
                self.live.stamp(layers, seg_dist(ax, ay, bx, by, hw), (min(ax, bx), min(ay, by), max(ax, bx), max(ay, by)), self.netid[name])
                if len(layers) == 2:
                    block_vias(self.live, ax, ay)

    def run(self, order, budget):
        todo, count, best = list(order), {}, None
        for step in range(len(order) + budget):
            if not todo:
                break
            name = todo.pop(0)
            count[name] = count.get(name, 0) + 1
            hit = self.route(name, soft=0)
            if hit is None:  # push through others, less willingly every time
                hit = self.route(name, soft=count[name])
            if hit is None:
                print("no way even through others:", name, flush=True)
                continue
            for other in hit:
                for item, *_ in self.laid.pop(other):
                    self.board.Remove(item)
            if hit:
                self.refresh()
                todo = [n for n in todo if n not in hit] + sorted(hit, key=lambda n: count.get(n, 0))
            if step % 25 == 0:
                print(f"step {step}: {len(todo)} to go", flush=True)
        return [(n, [p[2] for p in self.pads[n]]) for n in order if n not in self.laid]

    def route(self, name, soft):
        """Lay the whole net. Returns the nets it runs into, or None (nothing laid) if there is no way."""
        pads, nid, wide = self.pads[name], self.netid[name], name in POWER_NETS
        width = W_POW if wide else W_SIG
        pick = lambda m: m.pow if wide else m.sig  # noqa: E731
        mine = lambda a: (a == 0) | (a == nid)  # noqa: E731
        can, free = mine(pick(self.fixed)), mine(pick(self.live))
        vcan, vfree = mine(self.fixed.via).all(0) & can.all(0), mine(self.live.via).all(0) & free.all(0)
        way = np.where(free, 1 + self.price // 8, np.where(can & (soft > 0), np.minimum(15 + 6 * soft + self.price.astype(int), 250), 0)).astype(np.uint8)
        vias = np.where(vfree, 1, np.where(vcan & (soft > 0), min(20 + 6 * soft, 250), 0)).astype(np.uint8)
        pm = [self.cells(p) for p in pads]
        src, left, new, holes = pm[0].copy(), list(range(1, len(pads))), [], set()
        while left:
            tgt, tp = np.zeros_like(src), []
            for k in left:
                tgt |= pm[k]
                b = pads[k][1]
                tp += [int(((b[0] + b[2]) / 2 - X0) / G), int(((b[1] + b[3]) / 2 - Y0) / G)]
            pas = np.ascontiguousarray(np.maximum(way, src | tgt))
            n = lib.astar(NX, NY, pas, np.ascontiguousarray(vias), np.ascontiguousarray(src), np.ascontiguousarray(tgt),
                          np.array(tp, np.int32), len(tp) // 2, 60, BACK, self.out, len(self.out))
            if n < 0:
                return None
            path = self.out[:n][::-1]
            hit = [k for k in left if pm[k].ravel()[path[-1]]][0]
            left.remove(hit)
            for l, j, i in zip(*np.unravel_index(path[pas.ravel()[path] > 1], (2, NY, NX))):  # contested: dearer next time
                box = self.price[l, max(0, j - 1):j + 2, max(0, i - 1):i + 2]
                box[:] = np.minimum(box.astype(int) + 3, 230)
            src |= pm[hit]
            pts = list(zip(*(a.tolist() for a in np.unravel_index(path, (2, NY, NX)))))
            run = [pts[0]]
            for p in pts[1:] + [None]:
                if p is not None and p[0] == run[-1][0]:
                    run.append(p)
                    continue
                run = smooth(run, (pas[run[0][0]] > 0) & free[run[0][0]])
                for l, j, i in run:
                    src[l, j, i] = 1
                new += [("track", run[0][0], a, b) for a, b in corners(run)]
                if p is not None:
                    if (run[-1][1], run[-1][2]) not in holes:
                        holes.add((run[-1][1], run[-1][2]))
                        new.append(("via", None, run[-1], run[-1]))
                        vias[tuple(slice(max(0, c - int(0.9 / G)), c + int(0.9 / G) + 1) for c in run[-1][1:])] = 0
                    run = [p]
        return self.lay(name, new, width)

    def lay(self, name, new, width):
        nid, net, mine, foes = self.netid[name], self.nets[name], [], set()
        for kind, layer, a, b in new:
            ax, ay, bx, by = (float(v) for v in (xs[a[2]], ys[a[1]], xs[b[2]], ys[b[1]]))
            if kind == "via":
                item, layers, hw = via_item(net, self.board, ax, ay), (0, 1), VIA_D / 2
            else:
                item, layers, hw = track_item(net, self.board, ax, ay, bx, by, layer, width), (layer,), width / 2
            self.board.Add(item)
            mine.append((item, layers, (ax, ay, bx, by, hw)))
        for other, items in self.laid.items():
            for _, la, sa in items:
                for _, lb, sb in mine:
                    if set(la) & set(lb) and near(sa, sb, len(la) == len(lb) == 2):
                        foes.add(other)
        self.laid[name] = mine
        for _, layers, (ax, ay, bx, by, hw) in mine:
            self.live.stamp(layers, seg_dist(ax, ay, bx, by, hw), (min(ax, bx), min(ay, by), max(ax, bx), max(ay, by)), nid)
            if len(layers) == 2:
                block_vias(self.live, ax, ay)
        return foes

    @staticmethod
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


def near(a, b, vias):
    """Do two pieces of copper (ax, ay, bx, by, half width) break the clearance? Two vias must also keep their holes apart."""
    need = max(a[4] + b[4] + CLR, 0.56 if vias else 0)
    if (min(a[0], a[2]) - need > max(b[0], b[2]) or min(b[0], b[2]) - need > max(a[0], a[2])
            or min(a[1], a[3]) - need > max(b[1], b[3]) or min(b[1], b[3]) - need > max(a[1], a[3])):
        return False

    def point(px, py, s):
        dx, dy = s[2] - s[0], s[3] - s[1]
        n = dx * dx + dy * dy
        t = 0 if n == 0 else min(1, max(0, ((px - s[0]) * dx + (py - s[1]) * dy) / n))
        return math.hypot(px - s[0] - t * dx, py - s[1] - t * dy)

    def side(p, q, r):
        return (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])

    p, q, r, t = a[:2], a[2:4], b[:2], b[2:4]
    if side(p, q, r) * side(p, q, t) < 0 and side(r, t, p) * side(r, t, q) < 0:
        return True
    return min(point(*p, b), point(*q, b), point(*r, a), point(*t, a)) < need - 1e-6


def corners(run):
    """The straight pieces of a grid path."""
    pts = [run[0]]
    for a, b, c in zip(run, run[1:], run[2:]):
        if (b[1] - a[1], b[2] - a[2]) != (c[1] - b[1], c[2] - b[2]):
            pts.append(b)
    if len(run) > 1:
        pts.append(run[-1])
    return list(zip(pts, pts[1:]))


def track_item(net, board, ax, ay, bx, by, layer, width):
    t = pcbnew.PCB_TRACK(board)
    t.SetStart(pcbnew.VECTOR2I(pcbnew.FromMM(ax), pcbnew.FromMM(ay)))
    t.SetEnd(pcbnew.VECTOR2I(pcbnew.FromMM(bx), pcbnew.FromMM(by)))
    t.SetWidth(pcbnew.FromMM(width))
    t.SetLayer(pcbnew.F_Cu if layer == 0 else pcbnew.B_Cu)
    t.SetNet(net)
    return t


def via_item(net, board, x, y):
    v = pcbnew.PCB_VIA(board)
    v.SetPosition(pcbnew.VECTOR2I(pcbnew.FromMM(x), pcbnew.FromMM(y)))
    v.SetWidth(pcbnew.FromMM(VIA_D))
    v.SetDrill(pcbnew.FromMM(VIA_DRILL))
    v.SetNet(net)
    return v


def main(path, seed=0, budget=400, out=None):
    board, failed = route_once(path, random.Random(seed), budget)
    print("unrouted:", len(failed), failed, flush=True)
    pour_planes(board)
    pcbnew.SaveBoard(out or path, board)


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
    for a, b in corners(run):
        ax, ay, bx, by = (float(v) for v in (xs[a[2]], ys[a[1]], xs[b[2]], ys[b[1]]))
        board.Add(track_item(net, board, ax, ay, bx, by, a[0], width))
        maps.stamp([a[0]], seg_dist(ax, ay, bx, by, width / 2), (min(ax, bx), min(ay, by), max(ax, bx), max(ay, by)), nid)


def pour_planes(board):
    nets = board.GetNetsByName()
    gnd = nets["GND"]
    for layer in (pcbnew.F_Cu, pcbnew.In1_Cu, pcbnew.In2_Cu, pcbnew.B_Cu):
        z = pcbnew.ZONE(board)
        z.SetLayer(layer)
        z.SetNet(nets[PLANES["In2.Cu"]] if layer == pcbnew.In2_Cu else gnd)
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
