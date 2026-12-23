"""Write rev-b/obd-b.kicad_sch from the part list below.

    python3 hardware/tools/rev_b.py
"""
import schematic as s
from schematic import C, C6, R, R6, SOIC, SOT23

R12, C8, C12 = "Resistor_SMD:R_1206_3216Metric", "Capacitor_SMD:C_0805_2012Metric", "Capacitor_SMD:C_1206_3216Metric"
SOD = "Diode_SMD:D_SOD-323"
TERM8, TERM6 = "obd:Terminal_3.5mm_8P_EitherRow", "obd:Terminal_3.5mm_6P_EitherRow"
BUTTON = "Button_Switch_SMD:SW_Push_1P1T_XKB_TS-1187A"


def schottky(ref, k, a, x, y):
    return ref, "Device:D_Schottky", "1N5819WS", SOD, "C191023", {"1": k, "2": a}, x, y


def nmos(ref, gate, source, drain, x, y):
    return ref, "Transistor_FET:Q_NMOS_GSD", "2N7002K", SOT23, "C22379475", {"1": gate, "2": source, "3": drain}, x, y


def pnp(ref, val, lcsc, b, e, c, x, y):
    return ref, "Transistor_BJT:MMBT3906", val, SOT23, lcsc, {"1": b, "2": e, "3": c}, x, y


def clamp(ref, a, b, x, y):
    return ref, "Power_Protection:NUP2105L", "H24VNT2B", SOT23, "C20615827", {"1": a, "2": b, "3": "GND"}, x, y


def r100n(ref, net, x, y):
    return C(ref, "100n", "C1525", net, "GND", x, y)


def r10k(ref, a, b, x, y):
    return R(ref, "10k", "C25744", a, b, x, y)


def supply(n, u, out, en, fb_top, x, y):
    """TPS54360B, same values as rev A and the thermostat boards. n numbers the parts, nets carry the output's name."""
    k = f"{out[1:]}_"
    return [
        (u, "Regulator_Switching:TPS54360DDA", "TPS54360B", "Package_SO:TI_SO-PowerPAD-8_ThermalVias", "C524806",
         {"1": k + "BOOT", "2": "VIN", "3": en, "4": k + "RT", "5": k + "FB", "6": k + "COMP", "7": "GND", "8": k + "SW", "9": "GND"}, x, y),
        R(f"R{n}1", "200k", "C25764", k + "RT", "GND", x - 35, y + 35),
        C(f"C{n}1", "100n_50V", "C14663", k + "BOOT", k + "SW", x + 35, y - 10, C6),
        (f"D{n}1", "Device:D_Schottky", "SS210", "Diode_SMD:D_SMA", "C14996", {"1": k + "SW", "2": "GND"}, x + 55, y + 32),
        (f"L{n}1", "Device:L", "33u", "Inductor_SMD:L_7.3x7.3_H4.5", "C2879696", {"1": k + "SW", "2": out}, x + 55, y - 5),
        R(f"R{n}2", *fb_top, out, k + "FB", x + 75, y - 5), R(f"R{n}3", *fb_bottom[n], k + "FB", "GND", x + 75, y + 32),
        R(f"R{n}4", "3k", "C4211", k + "COMP", k + "COMP_RC", x - 15, y + 35, R6),
        C(f"C{n}2", "100n", "C1525", k + "COMP_RC", "GND", x + 5, y + 35),
        C(f"C{n}3", "220p", "C1530", k + "COMP", "GND", x + 25, y + 35),
        C(f"C{n}4", "4.7u_50V", "C29823", "VIN", "GND", x - 44, y - 5, C12), C(f"C{n}5", "100n_50V", "C14663", "VIN", "GND", x - 30, y - 5, C6),
        C(f"C{n}6", "22u", "C45783", out, "GND", x + 95, y - 5, C8), C(f"C{n}7", "22u", "C45783", out, "GND", x + 95, y + 32, C8)]


fb_bottom = {1: ("15k", "C25756"), 2: ("20k", "C25765")}


def can(n, bus, h, low, x, y):
    """TJA1051T/3: listens while S is high, no load on the bus while +5V is off. Its own S pull-down would mean
    'may send', so R1 must win against it (10 uA at most)."""
    return [
        (f"U{n}", "Interface_CAN_LIN:TJA1051T-3", "TJA1051T/3", SOIC, "C38695",
         {"1": f"{bus}_TX_G", "2": "GND", "3": "+5V", "4": f"{bus}_RX", "5": "+3V3", "6": low, "7": h, "8": f"{bus}_S"}, x, y),
        r10k(f"R{n}1", "+3V3", f"{bus}_S", x - 32, y - 12), r10k(f"R{n}2", "+3V3", f"{bus}_TX_G", x - 32, y + 25),
        r100n(f"C{n}1", "+5V", x + 32, y - 12), r100n(f"C{n}2", "+3V3", x + 46, y - 12), clamp(f"D{n}1", h, low, x + 40, y + 25)]


BLOCKS = [
    ("OBD2 cable: every pin, in order", 15, 20, 110, 110), ("Fuse, surge and reverse protection", 115, 20, 230, 110),
    ("3.3 V supply, always on", 235, 20, 415, 110), ("5 V supply, off until the car processor asks", 420, 20, 600, 110),
    ("Car processor", 15, 115, 260, 270), ("Radio processor: Bluetooth and Wi-Fi", 265, 115, 430, 270),
    ("USB", 435, 115, 600, 190), ("Send lock: nothing leaves the board unless firmware keeps kicking", 435, 195, 820, 270),
    ("Battery, inputs and pins 8, 9 (listen only)", 605, 20, 820, 190),
    ("CAN A, pins 6 and 14", 15, 275, 130, 345), ("CAN B, pins 3 and 11", 135, 275, 250, 345), ("CAN C, pins 12 and 13", 255, 275, 370, 345),
    ("Single-wire CAN, pin 1", 375, 275, 600, 345), ("K-line and L-line, pins 7 and 15", 605, 275, 820, 410),
    ("J1850, pins 2 and 10: footprints only, not fitted", 15, 350, 370, 480), ("Outputs, lights. Card and Qwiic sockets not fitted", 375, 350, 600, 480)]

PARTS = [
    ("J1", "Connector:Screw_Terminal_01x08", "OBD2 1-8", TERM8, "C7470122",
     {"1": "SW_BUS", "2": "J1850_P", "3": "CANB_H", "4": "GND", "5": "GND", "6": "CANA_H", "7": "K_LINE", "8": "OBD8"}, 45, 65),
    ("J2", "Connector:Screw_Terminal_01x08", "OBD2 9-16", TERM8, "C7470122",
     {"1": "OBD9", "2": "J1850_N", "3": "CANB_L", "4": "CANC_H", "5": "CANC_L", "6": "CANA_L", "7": "L_LINE", "8": "BAT_12V"}, 90, 65),
    ("F1", "Device:Polyfuse", "0.5A 60V", "Fuse:Fuse_1812_4532Metric", "C19078719", {"1": "BAT_12V", "2": "FUSED_12V"}, 135, 60),
    ("D1", "Device:D_Zener", "SMBJ24A", "Diode_SMD:D_SMB", "C19077578", {"1": "FUSED_12V", "2": "GND"}, 170, 60),
    ("D2", "Device:D_Schottky", "SS210", "Diode_SMD:D_SMA", "C14996", {"1": "VIN", "2": "FUSED_12V"}, 205, 60),
    *supply(1, "U1", "+3V3", None, ("47k", "C25792"), 285, 55),
    *supply(2, "U2", "+5V", "V5_EN", ("100k", "C25741"), 470, 55),  # 0.8 V x (1 + 100k/20k) = 4.8 V
    nmos("Q1", "V5_OFF", "GND", "V5_EN", 590, 50), r10k("R5", "+3V3", "V5_OFF", 590, 85),

    # car processor. PA11/PA12 are also its USB pins, so it is programmed over J5, not USB
    ("U3", "MCU_ST_STM32G4:STM32G474RBTx", "STM32G474RBT3", "Package_QFP:LQFP-64_10x10mm_P0.5mm", "C1235414",
     {"1": "+3V3", "2": "MCU_IRQ", "3": "RADIO_IRQ", "4": "J_PWM_SEL", "5": "XIN", "6": "XOUT", "7": "NRST",
      "8": "BAT_SENSE", "9": "IN1", "10": "IN2", "11": "KL_ON", "12": "TX_OFF", "13": "OBD8_A", "14": "OBD9_A",
      "15": "GND", "16": "+3V3", "17": "V5_OFF", "18": "SPI_CS", "19": "SPI_SCK", "20": "SPI_MISO", "21": "SPI_MOSI",
      "22": "K_TX", "23": "K_RX", "24": "J_P_TX", "25": "J_N_TX", "26": "L_TX", "27": "GND", "28": "VDDA", "29": "VDDA",
      "30": "J_VPW_RX", "31": "GND", "32": "+3V3", "33": "J_PWM_RX", "34": "SW_RX", "35": "SW_TX", "36": "SW_MODE0", "37": "SW_MODE1",
      "38": "OUT1_G", "39": "OUT2_G", "40": "SCL", "41": "SDA", "42": "CANB_RX", "43": "DBG_TX", "44": "DBG_RX",
      "45": "CANA_RX", "46": "CANA_TX", "47": "GND", "48": "+3V3", "49": "SWDIO", "50": "SWCLK", "51": "CANB_TX",
      "52": "SD_SCK", "53": "SD_MISO", "54": "SD_MOSI", "55": "SD_CS", "56": "CANC_RX", "57": "CANC_TX",
      "58": "CANA_S", "59": "CANB_S", "60": "CANC_S", "61": "BOOT0", "62": "TX_KICK", "63": "GND", "64": "+3V3"}, 110, 190),
    ("Y1", "Device:Crystal_GND24", "16MHz", "Crystal:Crystal_SMD_3225-4Pin_3.2x2.5mm", "C13738", {"1": "XIN", "2": "GND", "3": "XOUT", "4": "GND"}, 190, 145),
    C("C30", "12p", "C1547", "XIN", "GND", 215, 145), C("C31", "12p", "C1547", "XOUT", "GND", 230, 145),
    *(r100n(f"C{32 + i}", "+3V3", 185 + 14 * i, 185) for i in range(5)),
    ("FB1", "Device:L", "600R bead", "Inductor_SMD:L_0603_1608Metric", "C1002", {"1": "+3V3", "2": "VDDA"}, 185, 215),
    C("C37", "1u", "C52923", "VDDA", "GND", 200, 215), r100n("C38", "VDDA", 214, 215), r100n("C39", "NRST", 228, 215),
    r10k("R30", "BOOT0", "GND", 242, 215),
    ("JP2", "Jumper:SolderJumper_2_Open", "recovery", "Jumper:SolderJumper-2_P1.3mm_Open_RoundedPad1.0x1.5mm", "", {"1": "+3V3", "2": "BOOT0"}, 235, 245),
    ("J5", "Connector:Conn_01x08_Pin", "Program", "Connector_PinHeader_2.54mm:PinHeader_1x08_P2.54mm_Vertical", "",
     {"1": "+3V3", "2": "GND", "3": "SWDIO", "4": "SWCLK", "5": "NRST", "6": "DBG_TX", "7": "DBG_RX", "8": "GND"}, 195, 248),

    # radio processor: it can ask over SPI, but no line from it reaches a bus, the send lock or the car processor's reset
    ("U4", "obd:ESP32-C6-WROOM-1", "ESP32-C6-WROOM-1-N8", "obd:ESP32-C6-WROOM-1", "C5366877",
     {"1": "GND", "2": "+3V3", "3": "ESP_EN", "4": "LED_RADIO", "5": None, "6": None, "7": None, "8": None, "9": None, "10": "IO8",
      "11": None, "12": None, "13": "USB_DN", "14": "USB_DP", "15": "BOOT_BTN", "16": "SPI_SCK", "17": "SPI_MOSI", "18": "SPI_MISO",
      "19": "SPI_CS", "20": "RADIO_IRQ", "21": None, "22": None, "23": None, "24": None, "25": None, "26": "MCU_IRQ", "27": None,
      "28": "GND", "29": "GND"}, 350, 175),
    C("C40", "10u", "C19702", "+3V3", "GND", 280, 150, C6), r100n("C41", "+3V3", 295, 150),
    r10k("R40", "+3V3", "ESP_EN", 280, 195), C("C42", "1u", "C52923", "ESP_EN", "GND", 295, 195),
    r10k("R41", "+3V3", "BOOT_BTN", 405, 150), r10k("R42", "+3V3", "IO8", 420, 150), r10k("R43", "+3V3", "SPI_CS", 405, 195),
    ("SW1", "Switch:SW_Push", "RESET", BUTTON, "C318884", {"1": "ESP_EN", "2": "GND"}, 300, 240),
    ("SW2", "Switch:SW_Push", "BOOT", BUTTON, "C318884", {"1": "BOOT_BTN", "2": "GND"}, 390, 240),

    ("J4", "Connector:USB_C_Receptacle_USB2.0_16P", "USB-C", "Connector_USB:USB_C_Receptacle_HRO_TYPE-C-31-M-12", "C165948",
     {"A1": "GND", "A4": "VBUS", "A5": "CC1", "A6": "USB_DP", "A7": "USB_DN", "A8": None, "A9": "VBUS", "A12": "GND",
      "B1": "GND", "B4": "VBUS", "B5": "CC2", "B6": "USB_DP", "B7": "USB_DN", "B8": None, "B9": "VBUS", "B12": "GND", "SH": "GND"}, 460, 155),
    ("U5", "Power_Protection:NUP2105L", "H5VUT2U", SOT23, "C20615824", {"1": "USB_DP", "2": "USB_DN", "3": "GND"}, 515, 155),
    R("R44", "5.1k", "C25905", "CC1", "GND", 545, 155), R("R45", "5.1k", "C25905", "CC2", "GND", 560, 155), schottky("D3", "VIN", "VBUS", 585, 155),

    # send lock. Every transmit line leaves through U6, whose outputs float while TX_OFF is high; pulls then hold each bus idle.
    # TX_KICK must keep toggling from software: a level, high or low, lets C51 drain in about 10 ms. JP1 is closed as made; cut it and the board can only listen
    ("U6", "74xx:74HC245", "74HC245D", "Package_SO:SOIC-20W_7.5x12.8mm_P1.27mm", "C5625",
     {"1": "+3V3", "2": "CANA_TX", "3": "CANB_TX", "4": "CANC_TX", "5": "SW_TX", "6": "K_TX", "7": "L_TX", "8": "J_P_TX", "9": "J_N_TX",
      "10": "GND", "11": "J_N_G", "12": "J_P_G", "13": "L_G", "14": "K_TX_G", "15": "SW_TX_G", "16": "CANC_TX_G", "17": "CANB_TX_G",
      "18": "CANA_TX_G", "19": "TX_OFF", "20": "+3V3"}, 485, 235),
    r100n("C52", "+3V3", 540, 225), r10k("R50", "+3V3", "TX_OFF", 560, 225),
    C("C50", "100n", "C1525", "TX_KICK", "PUMP", 590, 235), schottky("D4", "PUMP", "GND", 615, 245), schottky("D5", "TX_ARM", "PUMP", 640, 225),
    r100n("C51", "TX_ARM", 665, 235), R("R51", "100k", "C25741", "TX_ARM", "GND", 685, 235),
    ("Q2", "Transistor_FET:Q_NMOS_GSD", "AO3400A", SOT23, "C20917", {"1": "TX_ARM", "2": "GND", "3": "TX_ON"}, 715, 235),
    ("JP1", "Jumper:SolderJumper_2_Bridged", "cut = listen only", "Jumper:SolderJumper-2_P1.3mm_Bridged_RoundedPad1.0x1.5mm", "", {"1": "TX_ON", "2": "TX_OFF"}, 755, 235),
    R("R52", "1k", "C11702", "+3V3", "LED3_A", 785, 225), ("D6", "Device:LED", "yellow", "LED_SMD:LED_0603_1608Metric", "C89811", {"1": "TX_OFF", "2": "LED3_A"}, 805, 225),

    # 14.4 V reads 2.60 V, 10 uA drain. Pins 8 and 9: 0-19 V
    R("R60", "1M", "C22935", "FUSED_12V", "BAT_SENSE", 620, 60, R6), R("R61", "220k", "C22961", "BAT_SENSE", "GND", 620, 100, R6), r100n("C60", "BAT_SENSE", 638, 100),
    R("R62", "100k", "C25803", "OBD8", "OBD8_A", 660, 60, R6), R("R63", "20k", "C4184", "OBD8_A", "GND", 660, 100, R6),
    R("R64", "100k", "C25803", "OBD9", "OBD9_A", 685, 60, R6), R("R65", "20k", "C4184", "OBD9_A", "GND", 685, 100, R6),
    ("D7", "Device:D", "1N4148WS", SOD, "C2128", {"1": "IN1_SW", "2": "IN1_A"}, 715, 60), R("R66", "100k", "C25741", "+3V3", "IN1_A", 740, 60),
    R("R67", "1k", "C11702", "IN1_A", "IN1", 760, 60), ("D8", "Device:D", "1N4148WS", SOD, "C2128", {"1": "IN2_SW", "2": "IN2_A"}, 715, 110),
    R("R68", "100k", "C25741", "+3V3", "IN2_A", 740, 110), R("R69", "1k", "C11702", "IN2_A", "IN2", 760, 110),
    ("J3", "Connector:Screw_Terminal_01x06", "Aux", TERM6, "C55238956",
     {"1": "FUSED_12V", "2": "GND", "3": "OUT1", "4": "OUT2", "5": "IN1_SW", "6": "IN2_SW"}, 700, 160),

    *can(7, "CANA", "CANA_H", "CANA_L", 65, 305), *can(8, "CANB", "CANB_H", "CANB_L", 185, 305), *can(9, "CANC", "CANC_H", "CANC_L", 305, 305),

    # single-wire CAN: rev A's circuit, onsemi NCV7356 datasheet figure 11
    ("U10", "obd:NCV7356D1", "NCV7356D1R2G", SOIC, "C235992",
     {"1": "SW_TX_G", "2": "SW_MODE0", "3": "SW_MODE1", "4": "SW_RX", "5": "VIN", "6": "SW_LOAD", "7": "SW_CANH", "8": "GND"}, 420, 305),
    r10k("R100", "+3V3", "SW_TX_G", 385, 330), R("R101", "2.7k", "C13167", "+3V3", "SW_RX", 400, 330, R6),
    R("R102", "5.1k", "C25905", "SW_MODE0", "GND", 415, 330), R("R103", "5.1k", "C25905", "SW_MODE1", "GND", 430, 330),
    C("C100", "100n_50V", "C14663", "VIN", "GND", 455, 330, C6), C("C101", "100p", "C1546", "VIN", "SW_CANH", 475, 330),
    R("R104", "5.1k", "C25905", "SW_CANH", "SW_LOAD_MID", 470, 300), R("R105", "1.5k", "C25867", "SW_LOAD_MID", "SW_LOAD", 495, 300),
    ("L3", "Device:L", "47u", "Inductor_SMD:L_Sunlord_SWPA3015S", "C83435", {"1": "SW_CANH", "2": "SW_BUS"}, 520, 300),
    R("R106", "1k", "C11702", "SW_CANH", "SW_BUS", 540, 300), C("C102", "100p", "C1546", "SW_BUS", "GND", 520, 330), clamp("D10", "SW_BUS", "SW_BUS", 575, 320),

    # K and L. The 500 ohm pull-ups a tester must supply are switched, so an idle board does not hold the car's lines up.
    # Both transistors invert: a high transmit pin pulls the line low. Receive: K x 220/1220 against VIN x 100/1100, so the
    # threshold is half the battery. U11 runs from +5V, which is off while the car sleeps; its open output is pulled to 3.3 V
    nmos("Q12", "K_TX_G", "GND", "K_LINE", 625, 300), r10k("R110", "K_TX_G", "GND", 625, 325),
    ("U11", "obd:LM393_SO8", "LM393", SOIC, "C7955",
     {"1": "K_RX", "2": "K_REF", "3": "K_DIV", "4": "GND", "5": "GND", "6": "K_REF", "7": None, "8": "+5V"}, 700, 300),
    R("R150", "1M", "C22935", "K_LINE", "K_DIV", 645, 300, R6), R("R151", "220k", "C22961", "K_DIV", "GND", 645, 330, R6),
    R("R152", "1M", "C22935", "VIN", "K_REF", 662, 300, R6), R("R153", "100k", "C25741", "K_REF", "GND", 662, 330), r100n("C111", "K_REF", 676, 330),
    r10k("R154", "+3V3", "K_RX", 725, 300), r100n("C110", "+5V", 725, 330), clamp("D19", "K_LINE", "L_LINE", 747, 310),
    nmos("Q3", "L_G", "GND", "L_LINE", 770, 305), r10k("R111", "L_G", "GND", 800, 305),
    nmos("Q4", "KL_ON", "GND", "KL_B2", 630, 355), r10k("R112", "KL_ON", "GND", 630, 390), R("R113", "4.7k", "C25900", "KL_B", "KL_B2", 660, 355),
    r10k("R114", "VIN", "KL_B", 680, 355), pnp("Q5", "MMBT2907A", "C7420352", "KL_B", "VIN", "KL_SW", 705, 360), schottky("D12", "KL_12V", "KL_SW", 735, 355),
    *(R(f"R{115 + i}", "1k", "C4410", "KL_12V", net, 755 + 17 * i, 360, R12) for i, net in enumerate(("K_LINE", "K_LINE", "L_LINE", "L_LINE"))),

    # J1850: 7.5 V for VPW, 5.5 V for PWM (J_PWM_SEL high), from the switched K-line supply. RX threshold 3.6 V for VPW, difference for PWM
    ("U12", "Regulator_Linear:LM317_TO-252", "LM317AG", "Package_TO_SOT_SMD:TO-252-2", "C75510", {"1": "V1850_ADJ", "2": "V1850", "3": "KL_12V"}, 45, 385),
    C("C120", "1u", "C52923", "V1850", "GND", 85, 380), R("R120", "200", "C25087", "V1850", "V1850_ADJ", 100, 380),
    R("R121", "1k", "C11702", "V1850_ADJ", "GND", 115, 380), R("R122", "2.2k", "C25879", "V1850_ADJ", "V1850_LOW", 130, 380),
    nmos("Q6", "J_PWM_SEL", "GND", "V1850_LOW", 155, 380), r10k("R123", "J_PWM_SEL", "GND", 180, 380),
    nmos("Q7", "J_P_G", "GND", "J_P_B2", 205, 380), r10k("R124", "J_P_G", "GND", 230, 380), R("R125", "2.2k", "C25879", "J_P_B", "J_P_B2", 250, 380),
    r10k("R126", "V1850", "J_P_B", 268, 380), pnp("Q8", "MMBT3906", "C7420354", "J_P_B", "V1850", "J_P_C", 295, 385), schottky("D13", "J1850_P", "J_P_C", 325, 380),
    r10k("R127", "J1850_P", "GND", 350, 380),
    nmos("Q9", "J_N_G", "GND", "J_N_D", 40, 430), r10k("R128", "J_N_G", "GND", 65, 430), schottky("D14", "J_N_D", "J1850_N", 90, 430),
    r10k("R129", "V1850", "J1850_N", 115, 430), clamp("D15", "J1850_P", "J1850_N", 145, 430),
    R("R130", "10k", "C25744", "J1850_P", "J_P_HALF", 170, 425), r10k("R131", "J_P_HALF", "GND", 170, 460),
    R("R132", "10k", "C25744", "J1850_N", "J_N_HALF", 190, 425), r10k("R133", "J_N_HALF", "GND", 190, 460),
    R("R134", "20k", "C25765", "+5V", "J_REF", 210, 425), R("R135", "12k", "C25752", "J_REF", "GND", 210, 460),
    ("U13", "obd:LM393_SO8", "LM393", SOIC, "C7955",
     {"1": "J_VPW_RX", "2": "J_REF", "3": "J_P_HALF", "4": "GND", "5": "J_P_HALF", "6": "J_N_HALF", "7": "J_PWM_RX", "8": "+5V"}, 260, 440),
    r100n("C121", "+5V", 305, 435), r10k("R136", "+3V3", "J_VPW_RX", 325, 435), r10k("R137", "+3V3", "J_PWM_RX", 345, 435),

    nmos("Q10", "OUT1_G", "GND", "OUT1", 395, 380), nmos("Q11", "OUT2_G", "GND", "OUT2", 425, 380), r10k("R140", "OUT1_G", "GND", 395, 410), r10k("R141", "OUT2_G", "GND", 425, 410),
    ("D16", "Device:D", "1N4148WS", SOD, "C2128", {"1": "FUSED_12V", "2": "OUT1"}, 455, 375), ("D17", "Device:D", "1N4148WS", SOD, "C2128", {"1": "FUSED_12V", "2": "OUT2"}, 455, 410),
    ("J6", "Connector:Micro_SD_Card", "microSD", "Connector_Card:microSD_HC_Hirose_DM3AT-SF-PEJM5", "C114218",
     {"1": None, "2": "SD_CS", "3": "SD_MOSI", "4": "+3V3", "5": "SD_SCK", "6": "GND", "7": "SD_MISO", "8": None, "SH": "GND"}, 520, 380),
    r10k("R142", "+3V3", "SD_CS", 570, 375), C("C140", "10u", "C19702", "+3V3", "GND", 588, 375, C6),
    ("J7", "Connector:Conn_01x04_Pin", "Qwiic", "Connector_JST:JST_SH_SM04B-SRSS-TB_1x04-1MP_P1.00mm_Horizontal", "C160404",
     {"1": "GND", "2": "+3V3", "3": "SDA", "4": "SCL"}, 400, 450),
    R("R143", "4.7k", "C25900", "+3V3", "SDA", 440, 445), R("R144", "4.7k", "C25900", "+3V3", "SCL", 455, 445),
    R("R145", "1k", "C11702", "LED_RADIO", "LED1_A", 490, 445), ("D18", "Device:LED", "red", "LED_SMD:LED_0603_1608Metric", "C2286", {"1": "GND", "2": "LED1_A"}, 520, 445),
]
FLAGS = [("GND", 25, 100), ("BAT_12V", 125, 95), ("VIN", 220, 95), ("VBUS", 590, 180), ("+3V3", 405, 100), ("+5V", 575, 100), ("VDDA", 250, 180), ("KL_12V", 815, 400)]
NOT_FITTED = {"J1", "J2", "J3", "J5", "J6", "J7", "U12", "U13", "C120", "C121", "Q6", "Q7", "Q8", "Q9", "D13", "D14", "D15"} | {f"R{n}" for n in range(120, 138)}

if __name__ == "__main__":
    refs = [p[0] for p in PARTS]
    assert len(refs) == len(set(refs)), sorted(r for r in refs if refs.count(r) > 1)
    s.HAND_SOLDERED, s.PROJECT = NOT_FITTED, "obd-b"
    s.write(f"{s.HW}/rev-b/obd-b.kicad_sch", "Saab Link board: full OBD2", "B", PARTS, FLAGS, BLOCKS, "A1")
