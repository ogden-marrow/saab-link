"""Build obd.kicad_pcb from the schematic netlist: outline, placement, net classes, silkscreen.

Coordinates are mm, x right, y up, origin at the board centre. KiCad's y points down, so X = OX + x, Y = OY - y.

    python3 hardware/tools/place.py <netlist.net> hardware/obd.kicad_pcb
"""
import json
import math
import re
import sys

import pcbnew

OX, OY = 150.0, 100.0
FPDIR = "/usr/share/kicad/footprints"
PRJ_FP = __file__.rsplit("/tools/", 1)[0] + "/obd.pretty"
BOARD_W, BOARD_H, CORNER_R = 76.0, 62.0, 3.0
HOLES = [(-35, -28), (35, -28), (-35, 28), (35, 28)]
FIDUCIALS = [(-28.0, 28.5), (28.0, 28.5), (35.0, -20.0)]
TERM_Y = -20.4                    # pin-1 row; even pins sit 5 mm lower, wire openings face the bottom edge
J1_X, J2_X = 11.5, -27.5
J1_NAMES = [("12V", "16"), ("GND", "4"), ("SW", "1"), ("GND", "5"), ("CANH", "6"), ("CANL", "14")]  # signal, OBD-II pin
J2_NAMES = ["12V", "GND", "OUT1", "OUT2", "IN1", "IN2"]
POWER_NETS = {"GND", "+3V3", "VIN", "SW", "BAT_12V", "FUSED_12V", "VBUS"}
# nets to route first: supply loop, then the tight-pitch USB pins, then the supply feed
FIRST = {"SW": 9, "BOOT": 9, "COMP": 8, "FB": 8, "COMP_RC": 8, "RT": 8, "USB_DN": 7, "USB_DP": 7, "VBUS": 6, "VIN": 5, "OUT1_G": 4, "OUT2_G": 4, "BAT_SENSE": 3, "CAN_L": 3, "CAN_H": 3}
TESTPOINTS = [("TP1", "+3V3", -4.5, -28.0), ("TP2", "GND", -1.5, -28.0), ("TP3", "VIN", 1.5, -28.0), ("TP4", "ESP_EN", 4.5, -28.0)]
TP_NAME = {"+3V3": "3V3", "ESP_EN": "EN"}

# left: supply and USB | centre: module, antenna at the top edge | right: both buses | bottom: terminals
PLACE = {
    "J1": (J1_X, TERM_Y, 0), "J2": (J2_X, TERM_Y, 0),
    # 12 V in, right to left
    "F1": (7.0, -12.5, 180), "D1": (-0.6, -12.5, 0), "D2": (-8.6, -12.5, 180),
    "C1": (-5.6, -3.0, 90), "C2": (-2.8, -3.0, 90), "C3": (-8.2, -3.0, 90),
    "U1": (-14.5, -3.0, 180), "C4": (-14.5, -7.6, 0), "D3": (-21.2, -3.0, 90), "L1": (-27.8, -3.0, 180),
    "C7": (-34.4, -1.0, 90), "C8": (-34.4, -5.2, 90),
    "C5": (-22.6, 2.0, -90), "R4": (-20.6, 2.0, 90), "C6": (-18.6, 2.0, 90), "R3": (-16.8, 2.0, 90), "R2": (-15.0, 2.0, -90),
    "R1": (-11.4, 2.0, 90),
    # module and its helpers
    "U2": (2.0, 18.25, 0),
    "C9": (-10.4, 21.8, 90), "C10": (-8.6, 21.8, 90), "R5": (-10.4, 18.2, 90), "C11": (-8.6, 18.2, 90),
    "SW1": (-17.0, 20.0, 0), "SW2": (-17.0, 13.0, 0),
    "R23": (0.6, -4.5, 90), "R24": (2.6, -4.5, 90), "C16": (4.4, -4.5, 90),
    "R6": (14.0, 5.0, 90), "R7": (-9.4, 9.0, 90),
    "J4": (35.4, 22.8, 0),
    # USB at the left edge
    "J3": (-34.35, 13.0, -90), "U5": (-24.8, 13.0, 0), "R8": (-27.0, 17.6, 0), "R9": (-27.0, 8.4, 0), "D4": (-23.0, 6.6, 0),
    # body bus (top right) and engine bus (below it)
    "U3": (21.0, 14.0, 0), "R10": (16.0, 9.5, 0), "R27": (14.6, 19.6, 0), "R28": (14.6, 18.0, 0), "C12": (24.0, 9.4, 0), "C13": (26.6, 11.0, 90),
    "R11": (28.4, 11.0, 90), "R12": (30.2, 11.0, 90), "L2": (29.8, 15.4, 0), "R13": (33.8, 11.0, 90),
    "C14": (30.0, 6.8, 0), "D5": (18.5, -14.0, -90),
    "U4": (21.0, 0.5, 0), "R14": (26.0, 3.6, 0), "R15": (26.0, -3.2, 0), "C15": (15.6, 0.4, 90),
    "D6": (27.2, -13.0, -90), "R16": (33.0, -4.0, 90), "JP1": (33.0, -9.5, 90),
    # remote start interface, above J2
    "Q1": (-30.6, -14.0, 90), "R17": (-27.6, -14.0, 90), "D7": (-34.4, -14.0, 90),
    "Q2": (-20.6, -14.0, 90), "R18": (-17.8, -14.0, 90), "D8": (-24.4, -14.0, 90),
    "D9": (-15.4, -13.6, 90), "D10": (-13.2, -13.6, 90),
    "R19": (-26.6, -10.2, 0), "R21": (-23.6, -10.2, 0), "R20": (-20.6, -10.2, 0), "R22": (-17.6, -10.2, 0),
    # status lights, between the terminals
    "D11": (-3.0, -20.0, 0), "R25": (-3.0, -18.0, 0), "D12": (3.0, -20.0, 0), "R26": (3.0, -18.0, 0),
}


def outline():
    """Rounded rectangle: polygon points, and the same shape as KiCad segments and arcs."""
    w, h, r = BOARD_W / 2, BOARD_H / 2, CORNER_R
    pts, arcs = [], []
    for cx, cy, a in ((w - r, -h + r, -90), (w - r, h - r, 0), (-w + r, h - r, 90), (-w + r, -h + r, 180)):
        arc = [(cx + r * math.cos(math.radians(a + k * 11.25)), cy + r * math.sin(math.radians(a + k * 11.25))) for k in range(9)]
        pts += arc
        arcs.append((arc[0], arc[4], arc[8]))
    return pts, arcs


OUTLINE, ARCS = outline()


def P(x, y):
    return pcbnew.VECTOR2I(pcbnew.FromMM(OX + x), pcbnew.FromMM(OY - y))


def parse_netlist(path):
    t = open(path).read()
    comps = {}
    for b in t[: t.find("(libparts")].split("(comp\n")[1:]:
        ref, val = (re.search(rf'\({k} "([^"]*)"', b).group(1) for k in ("ref", "value"))
        fp = re.search(r'\(footprint "([^"]*)"', b).group(1)
        fields = dict(re.findall(r'\(field\s*\(name "([^"]+)"\)\s*"([^"]*)"\)', b))
        dnp = bool(re.search(r'\(property\s*\(name "dnp"\)', b))
        comps[ref] = (fp, val, re.findall(r'\(tstamps "([^"]+)"\)', b)[-1], fields, dnp)
    nets = {}
    for name, body in re.findall(r'\(net\s*\(code "\d+"\)\s*\(name "([^"]+)"\)(.*?)\n\t\t\)', t, re.S):
        for ref, pin in re.findall(r'\(ref "([^"]+)"\)\s*\(pin "([^"]+)"', body):
            nets[(ref, pin)] = name
    return comps, nets


def drop_edge_silk(fp):
    """Remove footprint silk that would cross the board edge (USB-C shell, antenna end)."""
    items = fp.GraphicalItems()
    every = []
    for _ in range(items.size()):  # SWIG deque iteration is broken in this pcbnew build; rotate instead
        it = items.front()
        items.pop_front()
        items.push_back(it)
        every.append(it)
    for it in every:
        bb = it.GetBoundingBox()
        if it.GetLayer() == pcbnew.F_SilkS and (pcbnew.ToMM(bb.GetLeft()) < OX - BOARD_W / 2 + 0.4 or pcbnew.ToMM(bb.GetTop()) < OY - BOARD_H / 2 + 0.4):
            fp.Remove(it)


def add_outlined(board, tx):
    """Add text as filled shapes, grouped under its wording: the board then looks the same without the font installed."""
    ps = pcbnew.SHAPE_POLY_SET()
    tx.TransformTextToPolySet(ps, 0, pcbnew.FromMM(0.005), pcbnew.ERROR_INSIDE)
    ps.Fracture()
    g = pcbnew.PCB_GROUP(board)
    g.SetName(tx.GetText())
    board.Add(g)
    for i in range(ps.OutlineCount()):
        sh = pcbnew.PCB_SHAPE(board, pcbnew.SHAPE_T_POLY)
        sh.SetPolyShape(pcbnew.SHAPE_POLY_SET(ps.Outline(i)))
        sh.SetFilled(True)
        sh.SetWidth(0)
        sh.SetLayer(tx.GetLayer())
        board.Add(sh)
        g.AddItem(sh)


def labels(text):
    """Silkscreen wording. text(string, x, y, size, back=False)"""
    for i, (name, obd) in enumerate(J1_NAMES):
        text(name, J1_X + 3.5 * i, TERM_Y + 3.6, 0.8)
        text(f"{name} = OBD {obd}", J1_X + 8.75, 9.0 - 2.4 * i, 1.6, back=True)
    for i, name in enumerate(J2_NAMES):
        text(name, J2_X + 3.5 * i, TERM_Y + 3.6, 0.8)
        text(name, J2_X + 3.5 * i, -14.0, 0.8, back=True)
    text("SAAB LINK", 0, 18.0, 4.0, back=True)
    text("REV A   ESP32-C6   BODY + ENGINE CAN", 0, 14.2, 1.2, back=True)
    text("CAR CABLE", J1_X + 8.75, 11.2, 1.6, back=True)
    for s, x, y in (("RESET", -17.0, 23.8), ("BOOT", -17.0, 9.2), ("USB", -34.0, 20.0), ("BODY BUS", 21.0, 18.0), ("ENGINE BUS", 21.0, 4.8),
                    ("STATUS", -3.0, -22.0), ("BUS", 3.0, -22.0), ("120R", 30.0, -9.5)):
        text(s, x, y, 1.0)

    for i, name in enumerate(("3V3", "GND", "TX", "RX")):
        text(name, 32.2, 22.8 - 2.54 * i, 0.8)


def main(netlist, path):
    comps, padnet = parse_netlist(netlist)
    if set(comps) != set(PLACE):
        sys.exit(f"placement and schematic differ: {sorted(set(comps) ^ set(PLACE))}")
    board = pcbnew.BOARD()
    ds = board.GetDesignSettings()
    ds.SetCopperLayerCount(4)  # signals on the outer two; both inner layers are solid ground
    for k, v in (("m_TrackMinWidth", 0.2), ("m_ViasMinSize", 0.6), ("m_MinThroughDrill", 0.3), ("m_MinClearance", 0.15),
                 ("m_CopperEdgeClearance", 0.3), ("m_HoleClearance", 0.25), ("m_HoleToHoleMin", 0.25)):
        setattr(ds, k, pcbnew.FromMM(v))
    ds.SetAuxOrigin(P(-BOARD_W / 2, -BOARD_H / 2))  # drill and placement origin: bottom-left corner
    nets = {}
    for name in sorted(set(padnet.values())):
        nets[name] = pcbnew.NETINFO_ITEM(board, name)
        board.Add(nets[name])

    for ref, (fpid, val, ts, fields, dnp) in comps.items():
        lib, name = fpid.split(":")
        fp = pcbnew.FootprintLoad(PRJ_FP if lib == "obd" else f"{FPDIR}/{lib}.pretty", name)
        fp.SetFPID(pcbnew.LIB_ID(lib, name))
        fp.SetReference(ref)
        fp.SetValue(val)
        fp.SetPath(pcbnew.KIID_PATH(f"/{ts}"))
        if fields.get("LCSC"):
            fp.SetField("LCSC", fields["LCSC"])
            fp.GetField("LCSC").SetVisible(False)
        else:
            fp.SetExcludedFromBOM(True)
            fp.SetExcludedFromPosFiles(True)
        if dnp:  # soldered by hand
            fp.SetDNP(True)
            for pad in fp.Pads():  # spokes, or the planes soak up the iron's heat
                pad.SetLocalZoneConnection(pcbnew.ZONE_CONNECTION_THERMAL)
            fp.SetExcludedFromPosFiles(True)
        board.Add(fp)
        x, y, rot = PLACE[ref]
        fp.SetPosition(P(x, y))
        fp.SetOrientationDegrees(rot)
        for pad in fp.Pads():
            if (ref, pad.GetNumber()) in padnet:
                pad.SetNet(nets[padnet[ref, pad.GetNumber()]])
        fp.Reference().SetTextSize(pcbnew.VECTOR2I(pcbnew.FromMM(0.8), pcbnew.FromMM(0.8)))
        fp.Reference().SetTextThickness(pcbnew.FromMM(0.12))
        fp.Reference().SetLayer(pcbnew.F_Fab)
        fp.Value().SetVisible(False)
        drop_edge_silk(fp)

    def text(s, x, y, size, back=False):
        t = pcbnew.PCB_TEXT(board)
        t.SetText(s)
        t.SetLayer(pcbnew.B_SilkS if back else pcbnew.F_SilkS)
        t.SetMirrored(back)
        t.SetTextSize(pcbnew.VECTOR2I(pcbnew.FromMM(size), pcbnew.FromMM(size)))
        t.SetFontProp("Comic Sans MS")  # bold, so thin strokes print
        t.SetBold(True)
        t.SetPosition(P(x, y))
        add_outlined(board, t)

    def extra(lib, name, ref, x, y, net=None):
        fp = pcbnew.FootprintLoad(f"{FPDIR}/{lib}.pretty", name)
        fp.SetReference(ref)
        fp.Reference().SetVisible(False)
        fp.Value().SetVisible(False)
        fp.SetPosition(P(x, y))
        fp.SetBoardOnly(True)
        fp.SetExcludedFromBOM(True)
        fp.SetExcludedFromPosFiles(True)
        for pad in fp.Pads():
            if net:
                pad.SetNet(nets[net])
        board.Add(fp)

    for i, (x, y) in enumerate(HOLES, 1):
        extra("MountingHole", "MountingHole_2.2mm_M2", f"H{i}", x, y)
    for i, (x, y) in enumerate(FIDUCIALS, 1):
        extra("Fiducial", "Fiducial_1mm_Mask2mm", f"FID{i}", x, y)
    for ref, net, x, y in TESTPOINTS:
        extra("TestPoint", "TestPoint_Pad_D1.5mm", ref, x, y, net)
        text(TP_NAME.get(net, net), x, y + 1.7, 0.9)
    labels(text)

    def edge(shape):
        shape.SetLayer(pcbnew.Edge_Cuts)
        shape.SetWidth(pcbnew.FromMM(0.1))
        board.Add(shape)

    for (a, m, b), (c, *_) in zip(ARCS, ARCS[1:] + ARCS[:1]):
        s = pcbnew.PCB_SHAPE(board, pcbnew.SHAPE_T_ARC)
        s.SetArcGeometry(P(*a), P(*m), P(*b))
        edge(s)
        s = pcbnew.PCB_SHAPE(board, pcbnew.SHAPE_T_SEGMENT)
        s.SetStart(P(*b))
        s.SetEnd(P(*c))
        edge(s)

    ns = ds.m_NetSettings
    for nc, width in ((ns.GetDefaultNetclass(), 0.2), (pcbnew.NETCLASS("Power"), 0.5)):
        nc.SetClearance(pcbnew.FromMM(0.15))
        nc.SetTrackWidth(pcbnew.FromMM(width))
        nc.SetViaDiameter(pcbnew.FromMM(0.6))
        nc.SetViaDrill(pcbnew.FromMM(0.3))
        if width == 0.5:
            ns.SetNetclass("Power", nc)
    for n in sorted(POWER_NETS):
        ns.SetNetclassPatternAssignment(n, "Power")
    pcbnew.SaveBoard(path, board)

    pro = path.rsplit(".", 1)[0] + ".kicad_pro"
    d = json.load(open(pro))
    d["board"]["design_settings"]["rule_severities"]["lib_footprint_mismatch"] = "ignore"  # edge silk is trimmed above
    with open(pro, "w") as f:
        json.dump(d, f, indent=2)
        f.write("\n")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
