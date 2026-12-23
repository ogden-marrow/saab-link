"""Write obd.kicad_sch (and its project symbols) from the part list below.

    python3 hardware/tools/schematic.py
"""
import os
import re
import uuid

HW = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SYM = "/usr/share/kicad/symbols"
NS = uuid.UUID("5aab0000-0000-4000-8000-000000000093")
R4, R6, C4, C6 = (f"{k}_SMD:{k[0]}_{s}Metric" for k, s in
                  (("Resistor", "0402_1005"), ("Resistor", "0603_1608"), ("Capacitor", "0402_1005"), ("Capacitor", "0603_1608")))
SOIC, SOT23 = "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm", "Package_TO_SOT_SMD:SOT-23"
TERM = "obd:Terminal_3.5mm_6P_EitherRow"  # pin 1 fits in either row, whichever way the staggered legs run


def R(ref, val, lcsc, a, b, x, y, fp=R4):
    return ref, "Device:R", val, fp, lcsc, {"1": a, "2": b}, x, y


def C(ref, val, lcsc, a, b, x, y, fp=C4):
    return ref, "Device:C", val, fp, lcsc, {"1": a, "2": b}, x, y


BLOCKS = [("Car connector (OBD-II cable)", 15, 20, 85, 75), ("Power: fuse, surge and reverse protection", 90, 20, 200, 75),
          ("3.3 V supply (4.5-60 V in)", 15, 80, 200, 165), ("Processor, Bluetooth and Wi-Fi", 205, 20, 405, 125),
          ("USB for setup and updates", 205, 130, 405, 190), ("Body bus: single-wire CAN, 33.3 kbps", 15, 170, 200, 275),
          ("Engine bus: CAN, 500 kbps (listen-only until RS goes low)", 205, 195, 405, 275),
          ("Remote start connector: two switched outputs, two switch inputs", 15, 280, 260, 345),
          ("Battery voltage", 265, 280, 330, 360), ("Status lights", 335, 280, 405, 360)]

# ref, symbol, value, footprint, LCSC, {pin: net}, x, y
PARTS = [
    ("J1", "Connector:Screw_Terminal_01x06", "OBD-II cable", TERM, "C55238956",
     {"1": "BAT_12V", "2": "GND", "3": "SW_BUS", "4": "GND", "5": "CAN_H", "6": "CAN_L"}, 50, 48),
    ("F1", "Device:Polyfuse", "0.5A 60V", "Fuse:Fuse_1812_4532Metric", "C19078719", {"1": "BAT_12V", "2": "FUSED_12V"}, 105, 48),
    ("D1", "Device:D_Zener", "SMBJ24A", "Diode_SMD:D_SMB", "C19077578", {"1": "FUSED_12V", "2": "GND"}, 142, 48),
    ("D2", "Device:D_Schottky", "SS210", "Diode_SMD:D_SMA", "C14996", {"1": "VIN", "2": "FUSED_12V"}, 170, 38),
    C("C1", "4.7u_50V", "C29823", "VIN", "GND", 155, 58, "Capacitor_SMD:C_1206_3216Metric"),
    C("C2", "4.7u_50V", "C29823", "VIN", "GND", 172, 58, "Capacitor_SMD:C_1206_3216Metric"),
    C("C3", "100n_50V", "C14663", "VIN", "GND", 188, 58, C6),
    # supply: same values as the thermostat boards (500 kHz, 33 uH, 0.8 V x (1 + 47k/15k) = 3.31 V)
    ("U1", "Regulator_Switching:TPS54360DDA", "TPS54360B", "Package_SO:TI_SO-PowerPAD-8_ThermalVias", "C524806",
     {"1": "BOOT", "2": "VIN", "3": None, "4": "RT", "5": "FB", "6": "COMP", "7": "GND", "8": "SW", "9": "GND"}, 65, 110),
    R("R1", "200k", "C25764", "RT", "GND", 30, 145),
    C("C4", "100n_50V", "C14663", "BOOT", "SW", 100, 100, C6),
    ("D3", "Device:D_Schottky", "SS210", "Diode_SMD:D_SMA", "C14996", {"1": "SW", "2": "GND"}, 118, 140),
    ("L1", "Device:L", "33u", "Inductor_SMD:L_7.3x7.3_H4.5", "C2879696", {"1": "SW", "2": "+3V3"}, 118, 105),
    R("R2", "47k", "C25792", "+3V3", "FB", 138, 105), R("R3", "15k", "C25756", "FB", "GND", 138, 140),
    R("R4", "3k", "C4211", "COMP", "COMP_RC", 50, 145, R6), C("C5", "100n", "C1525", "COMP_RC", "GND", 68, 145),
    C("C6", "220p", "C1530", "COMP", "GND", 86, 145),
    C("C7", "22u", "C45783", "+3V3", "GND", 160, 122, "Capacitor_SMD:C_0805_2012Metric"),
    C("C8", "22u", "C45783", "+3V3", "GND", 178, 122, "Capacitor_SMD:C_0805_2012Metric"),
    # processor. LP pins (IO0-7) carry whatever must wake the chip or be measured
    ("U2", "obd:ESP32-C6-WROOM-1", "ESP32-C6-WROOM-1-N8", "obd:ESP32-C6-WROOM-1", "C5366877",
     {"1": "GND", "2": "+3V3", "3": "ESP_EN", "4": "LED_STATUS", "5": "LED_BUS", "6": "IN1", "7": "IN2", "8": "BAT_SENSE",
      "9": None, "10": "IO8", "11": "OUT1_G", "12": "OUT2_G", "13": "USB_DN", "14": "USB_DP", "15": "BOOT_BTN",
      "16": "CAN_EN", "17": "CAN_RX", "18": "CAN_TX", "19": "SW_MODE1", "20": "SW_MODE0", "21": "SW_TX", "22": None,
      "23": None, "24": "MODEM_RX", "25": "MODEM_TX", "26": "SW_RX", "27": "CAN_RS", "28": "GND", "29": "GND"}, 300, 72),
    C("C9", "10u", "C19702", "+3V3", "GND", 215, 50, C6), C("C10", "100n", "C1525", "+3V3", "GND", 230, 50),
    R("R5", "10k", "C25744", "+3V3", "ESP_EN", 215, 95), C("C11", "1u", "C52923", "ESP_EN", "GND", 230, 95),
    ("SW1", "Switch:SW_Push", "RESET", "Button_Switch_SMD:SW_Push_1P1T_XKB_TS-1187A", "C318884", {"1": "ESP_EN", "2": "GND"}, 250, 110),
    R("R6", "10k", "C25744", "+3V3", "BOOT_BTN", 360, 50), R("R7", "10k", "C25744", "+3V3", "IO8", 378, 50),
    ("SW2", "Switch:SW_Push", "BOOT", "Button_Switch_SMD:SW_Push_1P1T_XKB_TS-1187A", "C318884", {"1": "BOOT_BTN", "2": "GND"}, 370, 95),
    # spare serial port, for a cellular modem board with its own supply (12 V is on J2)
    ("J4", "Connector:Conn_01x04_Pin", "Modem", "Connector_PinHeader_2.54mm:PinHeader_1x04_P2.54mm_Vertical", "",
     {"1": "+3V3", "2": "GND", "3": "MODEM_TX", "4": "MODEM_RX"}, 385, 110),
    # USB
    ("J3", "Connector:USB_C_Receptacle_USB2.0_16P", "USB-C", "Connector_USB:USB_C_Receptacle_HRO_TYPE-C-31-M-12", "C165948",
     {"A1": "GND", "A4": "VBUS", "A5": "CC1", "A6": "USB_DP", "A7": "USB_DN", "A8": None, "A9": "VBUS", "A12": "GND",
      "B1": "GND", "B4": "VBUS", "B5": "CC2", "B6": "USB_DP", "B7": "USB_DN", "B8": None, "B9": "VBUS", "B12": "GND", "SH": "GND"}, 230, 160),
    ("U5", "Power_Protection:NUP2105L", "H5VUT2U", SOT23, "C20615824", {"1": "USB_DP", "2": "USB_DN", "3": "GND"}, 300, 160),
    R("R8", "5.1k", "C25905", "CC1", "GND", 335, 160), R("R9", "5.1k", "C25905", "CC2", "GND", 352, 160),
    ("D4", "Device:D_Schottky", "1N5819WS", "Diode_SMD:D_SOD-323", "C191023", {"1": "VIN", "2": "VBUS"}, 385, 160),
    # body bus: onsemi NCV7356 datasheet figure 11
    ("U3", "obd:NCV7356D1", "NCV7356D1R2G", SOIC, "C235992",
     {"1": "SW_TX", "2": "SW_MODE0", "3": "SW_MODE1", "4": "SW_RX", "5": "VIN", "6": "SW_LOAD", "7": "SW_CANH", "8": "GND"}, 65, 205),
    R("R10", "2.7k", "C13167", "+3V3", "SW_RX", 28, 245, R6),
    C("C12", "100n_50V", "C14663", "VIN", "GND", 46, 245, C6), C("C13", "100p", "C1546", "VIN", "SW_CANH", 64, 245),
    R("R11", "5.1k", "C25905", "SW_CANH", "SW_LOAD_MID", 105, 200), R("R12", "1.5k", "C25867", "SW_LOAD_MID", "SW_LOAD", 105, 245),
    ("L2", "Device:L", "47u", "Inductor_SMD:L_Sunlord_SWPA3015S", "C83435", {"1": "SW_CANH", "2": "SW_BUS"}, 130, 200),
    R("R13", "1k", "C11702", "SW_CANH", "SW_BUS", 148, 200), C("C14", "100p", "C1546", "SW_BUS", "GND", 130, 245),
    ("D5", "Power_Protection:NUP2105L", "H24VNT2B", SOT23, "C20615827", {"1": "SW_BUS", "2": "SW_BUS", "3": "GND"}, 170, 245),
    # while the ESP32-C6 is held in reset, IO18-23 have a 45k pull-up: 5.1k keeps both bus chips asleep against it
    R("R27", "5.1k", "C25905", "SW_MODE0", "GND", 148, 245), R("R28", "5.1k", "C25905", "SW_MODE1", "GND", 170, 200),
    # engine bus: starts asleep (EN low) and cannot transmit until firmware pulls RS low
    ("U4", "Interface_CAN_LIN:SN65HVD234", "SN65HVD234DR", SOIC, "C99818",
     {"1": "CAN_TX", "2": "GND", "3": "+3V3", "4": "CAN_RX", "5": "CAN_EN", "6": "CAN_L", "7": "CAN_H", "8": "CAN_RS"}, 245, 235),
    R("R14", "5.1k", "C25905", "CAN_EN", "GND", 285, 220), R("R15", "10k", "C25744", "+3V3", "CAN_RS", 303, 220),
    C("C15", "100n", "C1525", "+3V3", "GND", 321, 220),
    ("D6", "Power_Protection:NUP2105L", "H24VNT2B", SOT23, "C20615827", {"1": "CAN_H", "2": "CAN_L", "3": "GND"}, 295, 255),
    R("R16", "120", "C22787", "CAN_H", "TERM", 345, 220, R6),
    ("JP1", "Jumper:SolderJumper_2_Open", "bench only", "Jumper:SolderJumper-2_P1.3mm_Open_RoundedPad1.0x1.5mm", "",
     {"1": "TERM", "2": "CAN_L"}, 375, 235),
    # remote start connector
    ("J2", "Connector:Screw_Terminal_01x06", "Remote start", TERM, "C55238956",
     {"1": "FUSED_12V", "2": "GND", "3": "OUT1", "4": "OUT2", "5": "IN1_SW", "6": "IN2_SW"}, 45, 312),
    ("Q1", "Transistor_FET:Q_NMOS_GSD", "2N7002K", SOT23, "C22379475", {"1": "OUT1_G", "2": "GND", "3": "OUT1"}, 85, 305),
    ("Q2", "Transistor_FET:Q_NMOS_GSD", "2N7002K", SOT23, "C22379475", {"1": "OUT2_G", "2": "GND", "3": "OUT2"}, 115, 305),
    R("R17", "10k", "C25744", "OUT1_G", "GND", 80, 332), R("R18", "10k", "C25744", "OUT2_G", "GND", 110, 332),
    ("D7", "Device:D", "1N4148WS", "Diode_SMD:D_SOD-323", "C2128", {"1": "FUSED_12V", "2": "OUT1"}, 145, 300),
    ("D8", "Device:D", "1N4148WS", "Diode_SMD:D_SOD-323", "C2128", {"1": "FUSED_12V", "2": "OUT2"}, 145, 328),
    # inputs read a switch to ground; the diode blocks 12 V if it is wired wrong
    ("D9", "Device:D", "1N4148WS", "Diode_SMD:D_SOD-323", "C2128", {"1": "IN1_SW", "2": "IN1_A"}, 185, 300),
    ("D10", "Device:D", "1N4148WS", "Diode_SMD:D_SOD-323", "C2128", {"1": "IN2_SW", "2": "IN2_A"}, 185, 328),
    R("R19", "100k", "C25741", "+3V3", "IN1_A", 212, 300), R("R20", "100k", "C25741", "+3V3", "IN2_A", 212, 330),
    R("R21", "1k", "C11702", "IN1_A", "IN1", 240, 300), R("R22", "1k", "C11702", "IN2_A", "IN2", 240, 330),
    # battery voltage: 14.4 V reads 2.60 V, 10 uA drain
    R("R23", "1M", "C22935", "FUSED_12V", "BAT_SENSE", 285, 308, R6), R("R24", "220k", "C22961", "BAT_SENSE", "GND", 285, 346, R6),
    C("C16", "100n", "C1525", "BAT_SENSE", "GND", 310, 346),
    R("R25", "1k", "C11702", "LED_STATUS", "LED1_A", 350, 308), R("R26", "1k", "C11702", "LED_BUS", "LED2_A", 385, 308),
    ("D11", "Device:LED", "red", "LED_SMD:LED_0603_1608Metric", "C2286", {"1": "GND", "2": "LED1_A"}, 355, 340),
    ("D12", "Device:LED", "yellow", "LED_SMD:LED_0603_1608Metric", "C89811", {"1": "GND", "2": "LED2_A"}, 388, 340),
]
HAND_SOLDERED = {"J1", "J2", "J4"}
FLAGS = [("GND", 25, 65), ("BAT_12V", 75, 65), ("VIN", 195, 40), ("VBUS", 395, 180), ("+3V3", 190, 100)]


def parse(text):
    tok = iter(re.findall(r'"(?:\\.|[^"\\])*"|[()]|[^\s()]+', text))

    def node():
        out = []
        for t in tok:
            if t == "(":
                out.append(node())
            elif t == ")":
                return out
            else:
                out.append(t)
        return out
    return node()[0]


def dump(n):
    return "(" + " ".join(dump(c) if isinstance(c, list) else c for c in n) + ")"


def load(lib_id):
    lib, name = lib_id.split(":")
    path = f"{HW}/obd.kicad_sym" if lib == "obd" else f"{SYM}/{lib}.kicad_sym"
    every = {s[1].strip('"'): s for s in parse(open(path).read())[1:] if s[0] == "symbol"}
    if name not in every:
        raise SystemExit(f"no symbol {lib_id}")
    sym = every[name]
    base = next((c[1].strip('"') for c in sym if isinstance(c, list) and c[0] == "extends"), None)
    if base:  # flatten, as KiCad does: the child's properties over the parent's drawing
        own = {c[1]: c for c in sym if isinstance(c, list) and c[0] == "property"}
        body = [own.pop(c[1], c) if isinstance(c, list) and c[0] == "property" else c for c in every[base][2:]]
        sym = sym[:2] + list(own.values()) + [
            [c[0], c[1].replace(base, name, 1)] + c[2:] if isinstance(c, list) and c[0] == "symbol" else c for c in body]
    return [sym[0], f'"{lib_id}"'] + sym[2:]


def pins(sym):
    for unit in (c for c in sym if isinstance(c, list) and c[0] == "symbol"):
        for p in (c for c in unit if isinstance(c, list) and c[0] == "pin"):
            at = next(c for c in p if isinstance(c, list) and c[0] == "at")
            yield next(c[1] for c in p if isinstance(c, list) and c[0] == "number").strip('"'), *map(float, at[1:4])


def uid(*key):
    return str(uuid.uuid5(NS, "/".join(map(str, key))))


def g(v):
    return f"{round(v / 1.27) * 1.27:.2f}"


ROOT = uid("root")
out, libs = [], {}
PROJECT = "obd"


def place(ref, lib_id, value, fp, lcsc, nets, x, y, power=False):
    sym = libs.setdefault(lib_id, load(lib_id))
    x, y = float(g(x)), float(g(y))
    hide = " (hide yes)"
    every = list(pins(sym))
    top = min(-py for _, _, py, _ in every) if every else 0
    two = len(every) == 2 and every[0][1] == every[1][1]
    rx, ry = (x + 2.54, y - 1.27) if two else (x, y + top - (5.08 if len(every) == 2 else 8.89))
    if any(ang == 270 for *_, ang in every) and not two and not power:  # a label leaves the top: text goes beside it
        rx, ry = x + 7.62 + 5.08 * (len(every) > 4), y + top + 2.54 * (len(every) < 5)
    props = [("Reference", ref, rx, ry, power), ("Value", value, rx, ry + 2.54, lib_id == "power:PWR_FLAG"),
             ("Footprint", fp, x, y, True), ("LCSC", lcsc, x, y, True)]
    dnp = "yes" if ref in HAND_SOLDERED else "no"
    bom = "no" if power or not lcsc else "yes"
    out.append(f'(symbol (lib_id "{lib_id}") (at {x:.2f} {y:.2f} 0) (unit 1) (exclude_from_sim no) (in_bom {bom}) (on_board yes) (dnp {dnp}) (uuid "{uid(ref)}")')
    for k, v, px, py, hid in props:
        if v or k in ("Footprint",):
            just = " (justify left)" if two and k in ("Reference", "Value") else ""
            out.append(f'(property "{k}" "{v}" (at {px:.2f} {py:.2f} 0){hide if hid else ""} (effects (font (size 1.27 1.27)){just}))')
    for num, *_ in every:
        out.append(f'(pin "{num}" (uuid "{uid(ref, num)}"))')
    out.append(f'(instances (project "{PROJECT}" (path "/{ROOT}" (reference "{ref}") (unit 1)))))')
    assert power or {n for n, *_ in every} == set(nets), (ref, sorted({n for n, *_ in every} ^ set(nets)))
    done = set()
    for num, px, py, ang in every:
        ax, ay = x + px, y - py
        if power or (ax, ay) in done:
            continue
        done.add((ax, ay))
        net = nets[num]
        if net is None:
            out.append(f'(no_connect (at {ax:.2f} {ay:.2f}) (uuid "{uid(ref, num, "nc")}"))')
            continue
        dx, dy = {0: (-1, 0), 180: (1, 0), 90: (0, 1), 270: (0, -1)}[int(ang)]
        bx, by = ax + dx * 2.54, ay + dy * 2.54
        out.append(f'(wire (pts (xy {ax:.2f} {ay:.2f}) (xy {bx:.2f} {by:.2f})) (stroke (width 0) (type default)) (uuid "{uid(ref, num, "w")}"))')
        label(net, bx, by, (dx, dy), (ref, num))


def label(net, x, y, d, key):
    rot, just = {(-1, 0): (180, "right"), (1, 0): (0, "left"), (0, 1): (270, "right"), (0, -1): (90, "left")}[d]
    out.append(f'(global_label "{net}" (shape passive) (at {x:.2f} {y:.2f} {rot}) (effects (font (size 1.1 1.1)) (justify {just})) (uuid "{uid(*key, "l")}"))')


def write(path, title, rev, PARTS, FLAGS, BLOCKS, paper="A2"):
    for p in PARTS:
        place(*p)
    for i, (net, x, y) in enumerate(FLAGS, 1):
        x, y = float(g(x)), float(g(y))
        place(f"#FLG{i:02}", "power:PWR_FLAG", "PWR_FLAG", "", "", {}, x, y, power=True)
        label(net, x, y, (0, 1), ("flag", net))
    for text, x0, y0, x1, y1 in BLOCKS:
        out.append(f'(rectangle (start {x0} {y0}) (end {x1} {y1}) (stroke (width 0.2) (type dash)) (fill (type none)) (uuid "{uid("box", text)}"))')
        out.append(f'(text "{text}" (exclude_from_sim no) (at {x0 + 2} {y0 + 4} 0) (effects (font (size 2 2) (bold yes)) (justify left)) (uuid "{uid("txt", text)}"))')
    with open(path, "w") as f:
        f.write(f'(kicad_sch (version 20250114) (generator "schematic.py") (generator_version "9.0") (uuid "{ROOT}") (paper "{paper}")\n'
                f'(title_block (title "{title}") (rev "{rev}") (comment 1 "Two-way OBD-II Bluetooth interface"))\n(lib_symbols\n'
                + "\n".join(map(dump, libs.values())) + "\n)\n" + "\n".join(out)
                + '\n(sheet_instances (path "/" (page "1")))\n(embedded_fonts no)\n)\n')


if __name__ == "__main__":
    write(f"{HW}/obd.kicad_sch", "Saab Link board", "A", PARTS, FLAGS, BLOCKS)
