# Rev B: a software-defined OBD2 interface

Status 2026-12-23: schematic and layout done; both pass KiCad's checks with no errors or warnings. Nothing built or ordered. LTE, GPS and radar are left out of this version. It is meant to replace rev A ([BOARD.md](BOARD.md)), which has not been built.

"Universal" here means the board can physically reach every signal pin of the J1962 connector, and firmware decides what each bus means.

## Architecture

Two processors, split by trust:

| | Car processor | Radio processor |
|---|---|---|
| Part | STM32G474RBT3 (Cortex-M4F, 170 MHz, 128 KB dual-bank flash, 3 × FDCAN, −40 to 125 °C) | ESP32-C6-WROOM-1, as on rev A |
| Owns | Every bus transceiver, output, input, optional SD card | Bluetooth, Wi-Fi, USB, app protocol |
| Software | Rust, Embassy with interrupt-priority executors | Rust, Embassy |
| Rule | Decides what may be sent | Can only ask |

They talk over SPI plus one interrupt line each way, with a CRC and sequence number on each message. The radio processor has no electrical path to a bus, to the send lock or to the car processor's reset.

If 128 KB of flash runs out, STM32G473RCT6 (256 KB) has the same pins. The car processor's USB pins carry CAN A, so it is programmed through header J5. USB-C belongs to the radio processor.

The ESP32-C6 alone is not enough: it has two CAN controllers, neither supports CAN FD, and its radio stack shares the core that would handle bus timing.

Car processor priorities, highest first:

1. CAN receive and hardware timestamp (interrupt)
2. Transmit gate and watchdog
3. Protocol timing: ISO-TP, GMLAN, K-line
4. Inputs
5. Logging and the link to the radio processor

Embassy matches the firmware we already have. If certified or threaded RTOS services are needed later, Zephyr supports the same chip.

## OBD2 pins

J1 and J2 are two 8-way terminals carrying OBD pins 1 to 8 and 9 to 16 in order.

| Pin | Use | Hardware | Fitted |
|---|---|---|---|
| 1 | Single-wire CAN, 33.3 / 83.3 kbit/s. Saab I-bus | NCV7356 on FDCAN2, rev A's circuit | Yes |
| 6, 14 | CAN A. Saab P-bus, 500 kbit/s | TJA1051T/3 on FDCAN1 | Yes |
| 3, 11 | CAN B on other makes | TJA1051T/3 on FDCAN3 (PA8, PA15) | Yes |
| 12, 13 | CAN C on other makes | TJA1051T/3 on FDCAN3 (PB3, PB4) | Yes |
| 7, 15 | K-line and L-line: ISO 9141-2, KWP2000 | One transistor per line, LM393 to receive on USART1, switched 500 Ω pull-ups | Yes |
| 2, 10 | J1850 VPW and PWM | Discrete driver and LM393 on timer pins | Footprints only |
| 8, 9 | Maker-specific | 100k/20k divider to ADC and timer, 0 to 19 V | Yes, input only |
| 4, 5 | Chassis and signal ground | | Yes |
| 16 | Battery | Fused, reverse and surge protected | Yes |

CAN B and C share one controller: firmware moves it from one pair to the other, so only one of them works at a time. All three CAN chips support CAN FD.

Pins 1, 6 and 14 are the only data pins this Saab uses, as far as we know. The rest serve other cars.

The K-line is built from a transistor and an LM393 comparator instead of an L9637D, which costs an Extended part fee:

- The transistor inverts, so firmware must set USART1's transmit inversion (TXINV).
- It has no current limit or thermal shutdown. Firmware listens to its own echo and must stop at once if the line does not follow.
- The receive threshold is half the battery voltage. The comparator runs from the 5 V rail, so that rail must be on to use the K-line.

A plain LIN transceiver is not used on pin 7 because its dominant timeout can cut off the 200 ms bits of 5-baud initialisation.

No 120 Ω terminator on the board; the car has its own. On the bench, add one outside. DoIP (Ethernet on 3, 11, 12, 13) is left out.

## Starting the engine with the factory starter

No aftermarket starter, and no wire to the starter solenoid.

The factory chain, from Saab workshop text and the [openLAN93ng](https://github.com/jbsanderson92/openLAN93ng) and [openECU](https://github.com/jbsanderson92/openECU) specifications:

1. The ignition switch module reads the key's transponder and passes it to the column module (CIM).
2. CIM checks the key, releases the steering lock and allows ignition on.
3. CIM sends the crank request to the engine computer in P-bus `0x140`, every 20 ms with a counter and checksum.
4. The engine computer grounds the starter relay coil if the key is approved and the engine is stopped. The coil's supply runs through the clutch pedal switch.

What this means:

- The engine computer already does the checks we want. The board should ask it, never drive the relay.
- **A valid key must be in the ignition.** The board will not imitate or bypass it.
- **This car is a manual, so someone must press the clutch.** The clutch switch is in the relay circuit, so no CAN message can replace it. The board will not bridge that switch: it is what stops the car lurching when left in gear.
- So the board can start this car only with the key in and the clutch down: a start button for the driver, not a remote start.

Still unknown:

- Whether the engine computer accepts a start over diagnostics. openECU says service `$AE` can operate the starter relay, but its own table of 22 verified controls does not list it.
- Whether this 2008 car behaves like the 2003–2006 modules those specifications come from.

Cabin heating or cooling without the engine is worth checking separately; it avoids the starter altogether.

## How far to trust the published specification

Compared with our own recordings of this car's I-bus:

| Message | Specification | This car | |
|---|---|---|---|
| `0x060` | 3 bytes, `00 A0` = running, then battery voltage | `00 A0 6C` while running | Matches |
| `0x108` | 6 bytes | 7 bytes | Differs |
| `0x300` | 2 bytes | 3 bytes | Differs |
| `0x400` | A/C request in bit 1 | Bits 3 and 4 seen | Differs |
| `0x535` | 8 bytes | 4 bytes | Differs |

It is a good map of where to look. Nothing from it may be sent to the car until it has been seen on this car. The repositories carry no licence, so we link to them and do not copy them.

## Transmit safety

In hardware, all eight transmit lines pass through one 74HC245 buffer (U6). While its enable is high the outputs float and resistors hold every bus idle. Enable goes low only when both are true:

- Link JP1 is intact. It is closed as made, so the board can send without any soldering. Cut it to make a board that can only listen; a solder blob closes it again.
- Firmware keeps toggling TX_KICK. A small charge pump turns that into the enable; a pin stuck high or low lets it drain in about 10 ms. The toggle must come from the main loop, not a timer, or a stalled program would keep the lock open.

A yellow light shows when sending is possible, and the car processor can read the same line. The three CAN chips also have their own listen-only pin, held in listen-only by a resistor.

In car-processor firmware, as in #19: listed messages only, rate limits, nothing while moving or with speed unknown, nothing about keys or security access, stop when the link drops.

## Power

```
OBD 16 ── fuse ── surge/reverse ── VIN ─┬─ 3.3 V, always on: both processors
                                        ├─ 5 V, off at reset: CAN chips, K-line receiver
                                        ├─ single-wire CAN chip
                                        └─ switched K-line and L-line pull-ups
```

- Both supplies are rev A's TPS54360B circuit. The second is set to 4.8 V. By a hand estimate rev A's compensation values still suit it (crossover near 14 kHz, zero near 530 Hz, 500 kHz switching); confirm with a load step on the bench.
- With 5 V off the CAN chips put no load on the bus, but they also cannot wake the board. The body bus can.
- Target with the car asleep: under 1 mA. Rough estimate 0.5 to 0.7 mA; measure it.
- On USB power alone the 5 V rail drops out, so the CAN chips are off.

## Expansion

- J7, Qwiic (I²C, 3.3 V), footprint only: for a motion sensor, GPS or anything else
- J3: fused 12 V, 2 low-side outputs (100 mA) and 2 switch-to-ground inputs, wired like rev A's J2. None go to the starter or clutch circuits
- J6, microSD for logs, footprint only

## Layout

![Top](board-b-top.png)

100 × 80 mm, four layers, all parts on top: signals on the outer layers, ground on the second, 3.3 V on the third. OBD terminals along the bottom with their bus chips above them, supplies on the right, radio antenna at the top edge with no copper under it.

The terminals have staggered legs, and their drawing leaves open which row pin 1 is in. Each way therefore has a hole in both rows, so either version fits.

To rebuild it from the schematic, in `hardware/`:

```
kicad-cli sch export netlist --format kicadsexpr -o /tmp/b.net rev-b/obd-b.kicad_sch
cc -O2 -shared -fPIC -o tools/astar.so tools/astar.c
python3 tools/place_b.py /tmp/b.net rev-b/obd-b.kicad_pcb
LAYOUT=place_b python3 tools/route.py rev-b/obd-b.kicad_pcb 7 2500
```

7 is the random seed used; some others leave a ground pin with too few connections to the pour, so run the design rule check after any change.

## Parts

Of 53 different parts, 42 are on JLCPCB's Basic or Preferred lists. The other 11 are Extended, two of them terminals soldered by hand. JLCPCB charges about $3 per order for each of the 9 it loads. JLCPCB stock and prices of 2026-12-23; recheck before ordering.

| Extended part | Number | Stock | Each |
|---|---|---|---|
| MX250-3.5-08P-B (8-way terminal) | C7470122 | 1,112 | $0.43 |
| 1812L050/60GR | C19078719 | 84,684 | $0.06 |
| TPS54360BDDAR | C524806 | 29,937 | $0.73 |
| CYH74-33UH | C2879696 | 8,810 | $0.20 |
| STM32G474RBT3 | C1235414 | 5,337 | $4.03 |
| ESP32-C6-WROOM-1-N8 | C5366877 | 3,086 | $4.31 |
| TYPE-C-31-M-12 | C165948 | 190,600 | $0.19 |
| MX250A-3.50-6P-11 | C55238956 | 355 | $0.29 |
| TJA1051T/3/1J | C38695 | 135,961 | $0.54 |
| NCV7356D1R2G | C235992 | 2,439 | $2.29 |
| SWPA3015S470MT | C83435 | 2,966 | $0.04 |

Parts come to about $17 a board including the ESP32 module, before the board, assembly and fees. Everything is in stock. The scarcest are the terminals, then the NCV7356.

## Before ordering

1. Look over JLCPCB's placement preview. Done so far: every fitted part's pads, rotation and pin names match EasyEDA's footprint for the same part number, which JLCPCB uses. The 6-way terminal has no such data.
2. Record the P-bus with a USB CAN adapter in listen-only mode on pins 6 and 14 (#18). This needs no board and can happen any time.

Fabrication files: `hardware/tools/fab.sh rev-b/obd-b` writes `hardware/rev-b/fab/`. The terminals and J5 are soldered by hand; the J1850 parts, the microSD socket (C114218) and the Qwiic socket (C160404) are left off.

The schematic is generated: edit `hardware/tools/rev_b.py`, run it, then open `hardware/rev-b/obd-b.kicad_sch`.

## Bring-up

1. Bench supply limited to 100 mA: each rail, then sleep current.
2. Reset, stalled and unprogrammed: no transmit line moves.
3. Two boards back to back: every bus, both directions, with errors injected.
4. Car, listen-only firmware (TX_KICK never toggles, so the hardware lock stays shut): compare the recording with the USB adapter's.
5. Car parked: one documented read request, then stop and review.
