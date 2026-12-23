# The board

> [Rev B](REV_B.md) is the planned replacement. Rev A has not been built.

A two-way OBD-II interface for the 2008 Saab 9-3. One ESP32-C6 runs both car buses, Bluetooth LE and Wi-Fi, with firmware
that is entirely ours. Files are in `hardware/`. **Rev A: designed, not yet built or tested in the car.**

![Top](board-top.png)

| Part | What it does |
|---|---|
| ESP32-C6-WROOM-1 (U2) | Two CAN controllers, Bluetooth 5 LE, Wi-Fi 6. Programmed over USB-C |
| NCV7356 (U3) | Body bus on OBD pin 1, 33.3 kbps. Circuit from figure 11 of its datasheet. Asleep until the firmware wakes it |
| SN65HVD234 (U4) | Engine bus on OBD pins 6 and 14, 500 kbps. Survives ±36 V on the bus |
| TPS54360B (U1) | 3.3 V supply, the same circuit as the thermostat boards |
| F1, D1, D2 | Resettable 0.5 A fuse, surge clamp, reversed-battery protection |

Four layers: parts and wiring on the outer two, solid ground on both inner ones.

## Safe by default

- With no firmware, or a crashed one, the board sends nothing. Resistors hold both bus chips asleep (R14, R27, R28),
  and the engine bus transmitter stays off until RS is pulled low (R15). This also covers the ESP32's own pull-ups, which
  are on while it is held in reset.
- Both outputs are held off by resistors (R17, R18).
- JP1 joins a 120 ohm resistor across the engine bus. **Bench only.** The car has its own; leave JP1 open.

## Wiring

| J1 | Signal | OBD-II pin |
|---|---|---|
| 1 | 12 V | 16 |
| 2 | Ground | 4 |
| 3 | Body bus | 1 |
| 4 | Ground | 5 |
| 5 | CANH | 6 |
| 6 | CANL | 14 |

| J2 | Signal | Use |
|---|---|---|
| 1 | 12 V | From the fuse. Everything on the board shares its 0.5 A |
| 2 | Ground | |
| 3, 4 | OUT1, OUT2 | Switch to ground, for a relay coil or a remote starter's trigger wire. Up to 100 mA |
| 5, 6 | IN1, IN2 | Read a switch to ground, such as a neutral or handbrake switch |

J1 and J2 are the same connector. Check the label before plugging in: J1 is on the right, seen with the antenna at the top.

| J4 | Signal | Use |
|---|---|---|
| 1 | 3.3 V | For logic only. A cellular modem needs its own supply, from J2 pin 1 |
| 2 | Ground | |
| 3 | TX (IO25) | From the board to the modem |
| 4 | RX (IO24) | From the modem to the board |

The outputs do not crank the engine. A remote starter with a manual-gearbox mode does that, and it must have its own
hood, brake and neutral safety inputs.

## Cable and case

Use a short male OBD-II pigtail with all 16 wires, **22 AWG or thicker**: J1 takes 16 to 22 AWG, stripped 9 mm. Check every wire
against its pin with a multimeter, since colours vary, and insulate the ones not used.

![Case](case.png)

`hardware/enclosure/` holds a two-part printed case: `base.stl` and `lid.stl`, both without supports. Use PETG or ASA;
PLA softens in a hot car. The board, base and lid share four M2 x 12 self-tapping screws from below. Tie each cable to its anchor inside
before closing. The START hole is a thin skin to push out if J2 is used.
The two ears take a cable tie or velcro. Fit is checked against the board file; nothing has been printed yet.

## Firmware

`board/` listens to both buses and sends them to the laptop in the same format as the Pico, so `saab-link` works
with either. It cannot transmit to the car: the CAN controllers are not connected to the transmit pins. It builds, but has
not run on hardware. No Bluetooth updates yet, so it is flashed over USB-C:

```bash
cd board && cargo run --release   # needs espflash
```

## Pins

| Function | IO | Function | IO |
|---|---|---|---|
| SW_TX | 23 | CAN_TX | 20 |
| SW_RX (can wake the chip) | 3 | CAN_RX | 19 |
| SW_MODE0, SW_MODE1 | 22, 21 | CAN_EN, CAN_RS | 18, 2 |
| IN1, IN2 | 6, 7 | OUT1, OUT2 | 10, 11 |
| BAT_SENSE (volts = reading x 5.545) | 0 | Lights: status, bus | 4, 5 |

SW_MODE0/MODE1: 0/0 sleep, 1/1 normal, 0/1 wake-up voltage, 1/0 high speed.

## Ordering (JLCPCB)

Upload `hardware/fab/obd-gerbers.zip`, then `bom.csv` and `cpl.csv`. Four layers, 76 x 62 mm, assembly on the top side.
J1 and J2 (C55238956) and J4 (a plain 2.54 mm pin header) are soldered by hand.
Each terminal way has a hole in both rows, because the drawing does not say which row pin 1 is in. The layout changed on 2026-12-23 for this:
an order started with older files needs the new Gerbers. Before paying, check stock of U2 (C5366877), U3 (C235992) and the
connectors, and check in the placement preview that every part sits on its pads and pin 1 matches the board. `fab.sh`
already corrects for how JLCPCB turns and centres parts. 
Eight part types carry JLCPCB's extended-part fee: the module, both bus chips, the regulator, two inductors, the fuse and
USB-C. The standard library has no ESP32, single-wire CAN chip, USB-C socket or suitable inductors. It does have a 3.3 V CAN chip and
40 V regulators, but the ones here survive faults on the car's wiring that those may not.

Quoted 2026-12-22: $84.88 for 5 boards with 2 assembled, before shipping. All 39 part types were in stock.

## Regenerating

The last two router numbers are the random seed and the most reroutes. Check the result again before ordering. Lettering needs Comic Sans MS
installed to regenerate; the board file stores it as shapes.

```bash
python3 hardware/tools/schematic.py
kicad-cli sch export netlist --format kicadsexpr -o /tmp/obd.net hardware/obd.kicad_sch
python3 hardware/tools/place.py /tmp/obd.net hardware/obd.kicad_pcb
cc -O2 -shared -fPIC -o hardware/tools/astar.so hardware/tools/astar.c
python3 hardware/tools/route.py hardware/obd.kicad_pcb 2 1500
hardware/tools/fab.sh
python3 hardware/tools/enclosure.py hardware/obd.kicad_pcb hardware/enclosure/pcb.scad
for p in base lid; do openscad -D "part=\"$p\"" -o hardware/enclosure/$p.stl hardware/enclosure/case.scad; done
```
