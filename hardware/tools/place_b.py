"""Build rev-b/obd-b.kicad_pcb: connectors and chips are placed by hand (ANCHORS), everything else by autoplace().

    python3 hardware/tools/place_b.py <netlist.net> hardware/rev-b/obd-b.kicad_pcb
"""
import collections
import sys

import numpy as np
import pcbnew

import place as p

p.BOARD_W, p.BOARD_H = BOARD_W, BOARD_H = 100.0, 80.0
p.OUTLINE, p.ARCS = OUTLINE, ARCS = p.outline()
OX, OY = p.OX, p.OY
p.HOLES = [(-47, -37), (47, -37), (-47, 37), (47, 37)]
p.FIDUCIALS = [(-43.0, 38.0), (43.0, 38.0), (47.5, -31.5)]
p.POWER_NETS = POWER_NETS = {"GND", "+3V3", "+5V", "VIN", "3V3_SW", "5V_SW", "BAT_12V", "FUSED_12V", "VBUS", "KL_12V", "KL_SW"}
p.TESTPOINTS = [("TP1", "+3V3", 12.0, 31.0), ("TP2", "GND", 15.5, 31.0), ("TP3", "+5V", 19.0, 31.0), ("TP4", "VIN", 12.0, 26.5), ("TP5", "TX_OFF", 15.5, 26.5), ("TP6", "NRST", 19.0, 26.5)]
p.TP_NAME = {"+3V3": "3V3", "+5V": "5V", "TX_OFF": "LOCK", "NRST": "RST"}
FIRST = {**{f"{v}_{n}": k for v in ("3V3", "5V") for n, k in (("SW", 9), ("BOOT", 9), ("COMP", 8), ("FB", 8), ("COMP_RC", 8), ("RT", 8))},
         "USB_DN": 7, "USB_DP": 7, "XIN": 7, "XOUT": 7, "VBUS": 6, "VDDA": 4, "VIN": 3, "FUSED_12V": 3}
PLANES = {"In2.Cu": "+3V3"}
GRID = 0.1
INWARD = {"U3"}
BACK = 0
TERM_Y = -29.4
J_X = {"J1": -39.5, "J2": -8.5, "J3": 22.5}
J_NAMES = {"J1": ["1", "2", "3", "4", "5", "6", "7", "8"], "J2": ["9", "10", "11", "12", "13", "14", "15", "16"],
           "J3": ["12V", "GND", "OUT1", "OUT2", "IN1", "IN2"]}
OBD = ["1 SW CAN", "2 J1850+", "3 CAN B H", "4 GND", "5 GND", "6 CAN A H", "7 K LINE", "8 IN",
       "9 IN", "10 J1850-", "11 CAN B L", "12 CAN C H", "13 CAN C L", "14 CAN A L", "15 L LINE", "16 12V"]


def buck(n, dx, dy):
    """Rev A's supply, moved as one block. n is the first digit of its part numbers."""
    names = {f"U{n}": "U1", f"C{n}1": "C4", f"D{n}1": "D3", f"L{n}1": "L1", f"C{n}6": "C7", f"C{n}7": "C8", f"C{n}2": "C5", f"R{n}4": "R4",
             f"C{n}3": "C6", f"R{n}3": "R3", f"R{n}2": "R2", f"R{n}1": "R1", f"C{n}4": "C1", f"C{n}5": "C3"}
    return {b: (p.PLACE[a][0] + dx, p.PLACE[a][1] + dy, p.PLACE[a][2]) for b, a in names.items()}


# right edge: supplies | bottom: terminals, clamps, bus chips above their pins | middle: lock, processor | top: radio, card
ANCHORS = {
    **{k: (x, TERM_Y, 0) for k, x in J_X.items()},
    "F1": (20.5, -22.6, 0), "D1": (28.0, -22.6, 0), "D2": (36.5, -22.6, 180),
    **buck(1, 52.0, -10.0), **buck(2, 52.0, 3.0),
    "U3": (4.0, 13.0, 180), "Y1": (15.0, 11.6, 90), "U6": (4.0, -5.0, -90),
    "U10": (-32.0, -16.5, -90), "U8": (-19.0, -16.5, -90), "U7": (-9.0, -16.5, -90), "U9": (1.0, -16.5, -90), "U11": (11.0, -16.5, -90),
    "D10": (-39.0, -23.6, 180), "D81": (-26.0, -23.6, 180), "D71": (-8.0, -23.6, 180), "D91": (3.0, -23.6, 180), "D19": (11.6, -23.6, 180),
    "U4": (-16.0, 27.25, 0), "J4": (-46.35, 17.0, -90), "U5": (-37.5, 17.0, 0), "SW1": (-32.5, 23.0, 0), "SW2": (-32.5, 11.0, 0),
    "SW3": (14.5, 38.2, 180), "J6": (31.0, 31.0, 180), "J7": (46.3, 26.5, 90), "J5": (22.5, 18.0, 90),
    "U12": (-42.0, -9.0, 0), "U13": (-42.0, 2.0, 0), "D6": (20.6, 22.6, 0), "D18": (-28.5, 30.5, 0),
}
# decoupling and other parts whose nets alone do not say which pin they serve: ref -> the pin
SERVES = {"C32": "U3.16", "C33": "U3.32", "C34": "U3.48", "C35": "U3.64", "C36": "U3.1", "C38": "U3.29", "C37": "U3.28", "C39": "U3.7",
          "C40": "U4.2", "C41": "U4.2", "C52": "U6.20", "C71": "U7.3", "C72": "U7.5", "C81": "U8.3", "C82": "U8.5", "C91": "U9.3", "C92": "U9.5",
          "C100": "U10.5", "C110": "U11.3", "C111": "U11.7", "C120": "U12.2", "C121": "U13.8", "C140": "J6.4", "C30": "Y1.1", "C31": "Y1.3"}
GAP = 0.4           # mm added round every part so that tracks fit between them
STEP = 0.25
ESCAPE = {"U3": (2.6, 1.0), "U6": (1.2, 0.2)}  # mm kept clear round a chip for its tracks: by other parts, by its own decoupling
LOW = {"GND": 0, "+3V3": 0.02, "+5V": 0.05, "VIN": 0.1, "FUSED_12V": 0.2}


def courtyard(ref, fpid, rot):
    """Courtyard box and pads, relative to the origin, y up."""
    lib, name = fpid.split(":")
    fp = pcbnew.FootprintLoad(p.PRJ_FP if lib == "obd" else f"{p.FPDIR}/{lib}.pretty", name)
    fp.SetOrientationDegrees(rot)
    m = pcbnew.ToMM
    box = fp.GetCourtyard(pcbnew.F_CrtYd).BBox()
    pads = [(q.GetNumber(), m(q.GetPosition().x), -m(q.GetPosition().y)) for q in fp.Pads() if q.GetNumber()]
    return (m(box.GetLeft()), -m(box.GetBottom()), m(box.GetRight()), -m(box.GetTop())), pads


def autoplace(comps, padnet):
    gx = np.arange(-BOARD_W / 2, BOARD_W / 2 + 1e-6, STEP)
    gy = np.arange(-BOARD_H / 2, BOARD_H / 2 + 1e-6, STEP)
    used = np.zeros((len(gy), len(gx)), np.int32)
    geo = {}

    def shape(ref, rot):
        if (ref, rot) not in geo:
            geo[ref, rot] = courtyard(ref, comps[ref][0], rot)
        return geo[ref, rot]

    def cells(box, gap):
        x0, y0, x1, y1 = box
        i0, i1 = np.searchsorted(gx, [x0 - gap, x1 + gap])
        j0, j1 = np.searchsorted(gy, [y0 - gap, y1 + gap])
        return slice(j0, j1), slice(i0, i1)

    def mark(box, n, gap=GAP / 2):
        used[cells(box, gap)] += n

    at, bynet = {}, collections.defaultdict(dict)

    def put(ref, x, y, rot, n=1):
        box, pads = shape(ref, rot)
        if ref == "U4":  # the module, then its antenna's keep-out
            mark((x - 9.5, y - 13.5, x + 9.5, y + 13), n)
            mark((x - 24, y + 6.2, x + 24, y + 28), n)
        else:
            mark((x + box[0], y + box[1], x + box[2], y + box[3]), n)
        for num, px, py in pads:
            net = padnet.get((ref, num))
            if net:
                pts = bynet[net].setdefault(ref, [])
                pts.append((x + px, y + py)) if n > 0 else pts.clear()
        if n > 0:
            at[ref] = (x, y, rot)
        else:
            del at[ref]

    used[:3] += 1
    used[-3:] += 1
    used[:, :3] += 1
    used[:, -3:] += 1
    for x, y in p.HOLES:
        mark((x - 2.2, y - 2.2, x + 2.2, y + 2.2), 1)
    for x, y in p.FIDUCIALS:
        mark((x - 1.2, y - 1.2, x + 1.2, y + 1.2), 1)
    for _, _, x, y in p.TESTPOINTS:
        mark((x - 1.2, y - 1.2, x + 1.2, y + 2.6), 1)
    mark((-44.0, -26.4, 43.0, -25.4), 1)  # terminal labels
    for ref, (x, y, rot) in ANCHORS.items():
        before = used.max()
        put(ref, x, y, rot)
        if used.max() > max(before, 1):
            j, i = np.argwhere(used == used.max())[0]
            if ref not in ("J4", "SW3", "U4"):  # these hang over the edge
                print("anchor overlap:", ref, round(gx[i], 1), round(gy[j], 1))

    ring, near = np.zeros_like(used), np.zeros_like(used)
    for r, (far, close) in ESCAPE.items():
        x, y, rot = ANCHORS[r]
        b = shape(r, rot)[0]
        ring[cells((x + b[0], y + b[1], x + b[2], y + b[3]), far)] = 1
        near[cells((x + b[0], y + b[1], x + b[2], y + b[3]), close)] = 1

    def best(ref):
        target = None
        if ref in SERVES:
            r, num = SERVES[ref].split(".")
            if r in at:
                x, y, rot = at[r]
                target = next((x + px, y + py) for n, px, py in shape(r, rot)[1] if n == num)
        out = (1e9, 0, 0, 0)
        blocked = used + (near if SERVES.get(ref, "").split(".")[0] in ESCAPE else ring)
        free = np.pad((blocked > 0).cumsum(0).cumsum(1), ((1, 0), (1, 0)))
        for rot in (0, 90, 180, 270):
            box, pads = shape(ref, rot)
            i0, i1 = np.searchsorted(gx, gx[0] + 20 + np.array([box[0] - GAP / 2, box[2] + GAP / 2])) - 80
            j0, j1 = np.searchsorted(gy, gy[0] + 20 + np.array([box[1] - GAP / 2, box[3] + GAP / 2])) - 80
            J, I = np.mgrid[-j0:len(gy) - j1:2, -i0:len(gx) - i1:2]
            ok = free[J + j1, I + i1] - free[J + j0, I + i1] - free[J + j1, I + i0] + free[J + j0, I + i0] == 0
            X, Y = gx[I[ok]], gy[J[ok]]
            if not X.size:
                continue
            cost = np.zeros(X.shape)
            for num, px, py in pads:
                net = padnet.get((ref, num))
                w = LOW.get(net, 1.0)
                if target and net != "GND":
                    cost += 3 * np.hypot(X + px - target[0], Y + py - target[1])
                    continue
                pts = [q for r, qs in bynet.get(net, {}).items() if r != ref for q in qs]
                if w and pts:
                    cost += w * np.min([np.hypot(X + px - a, Y + py - b) for a, b in pts], axis=0)
            k = cost.argmin()
            if cost[k] < out[0]:
                out = (cost[k], X[k], Y[k], rot)
        return out

    rest = [r for r in comps if r not in ANCHORS]
    size = {r: np.prod([shape(r, 0)[0][k + 2] - shape(r, 0)[0][k] for k in (0, 1)]) for r in rest}
    nets_of = {r: {n for (q, _), n in padnet.items() if q == r} for r in rest}
    todo = set(rest)
    while todo:  # decoupling first, then whatever is best tied to parts already down
        def rank(r):
            tied = sum(1 for n in nets_of[r] if n not in LOW and any(bynet.get(n, {}).values()))
            return r in SERVES and SERVES[r].split(".")[0] in at, tied, size[r], r
        ref = max(todo, key=rank)
        c, x, y, rot = best(ref)
        assert c < 1e8, f"no room for {ref}"
        put(ref, x, y, rot)
        todo.remove(ref)
    for _ in range(4):
        moved = 0
        for ref in sorted(rest, key=lambda r: (-size[r], r)):
            old = at[ref]
            put(ref, *old, n=-1)
            c, x, y, rot = best(ref)
            put(ref, x, y, rot)
            moved += (x, y, rot) != old
        print("moved", moved)
        if not moved:
            break
    return {r: tuple(float(v) for v in at[r]) for r in comps}


def labels(text):
    for j, names in J_NAMES.items():
        for i, name in enumerate(names):
            text(name, J_X[j] + 3.5 * i, TERM_Y + 3.15, 0.9 if j != "J3" else 0.8)
    for i, name in enumerate(OBD):
        text(name, -22 + 26 * (i // 8), 12.0 - 2.6 * (i % 8), 1.5, back=True)
    text("SAAB LINK", 0, 25.0, 4.5, back=True)
    text("REV B   FULL OBD2   NOT TESTED", 0, 20.0, 1.5, back=True)
    text("OBD2 PINS", -9, 15.5, 1.6, back=True)
    for i, name in enumerate(J_NAMES["J3"]):
        text(name, J_X["J3"] + 3.5 * i, -22.0, 0.8, back=True)
    for i, name in enumerate(("3V3", "GND", "DIO", "CLK", "RST", "TX", "RX", "GND")):
        text(name, 22.5 + 2.54 * i, 15.6, 0.7)
    for s, x, y in (("SEND", 14.5, 34.4), ("ON", 10.6, 34.4), ("OFF", 18.6, 34.4), ("RESET", -32.5, 26.6), ("BOOT", -32.5, 14.6), ("USB", -43.0, 23.6)):
        text(s, x, y, 0.9)


p.labels = labels
if __name__ == "__main__":
    p.PLACE = autoplace(*p.parse_netlist(sys.argv[1]))
    p.main(sys.argv[1], sys.argv[2])
