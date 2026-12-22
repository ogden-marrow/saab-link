# Rev B: a software-defined OBD2 interface

Status: specification. No schematic yet. It is meant to replace rev A ([BOARD.md](BOARD.md)), which has not been built.

"Universal" here means the board can physically reach every signal pin of the J1962 connector, and firmware decides what each bus means.

## Architecture

Two processors, split by trust:

| | Car processor | Radio processor |
|---|---|---|
| Part | STM32G474VET3 (Cortex-M4F, 170 MHz, 512 KB dual-bank flash, 3 × FDCAN, −40 to 125 °C) | ESP32-C6-WROOM-1, as on rev A |
| Owns | Every bus transceiver, relay output, sensor input, GPS | Bluetooth, Wi-Fi, LTE modem, app protocol |
| Software | Rust, Embassy with interrupt-priority executors | Rust, Embassy |
| Rule | Decides what may be sent | Can only ask |

They talk over SPI plus one interrupt line, with a CRC and sequence number on each message. The modem and the radios have no electrical path to a bus.

The ESP32-C6 alone is not enough: it has two CAN controllers, neither supports CAN FD, and its radio stack shares the core that would handle bus timing.

Car processor priorities, highest first:

1. CAN receive and hardware timestamp (interrupt)
2. Transmit gate and watchdog
3. Protocol timing: ISO-TP, GMLAN, K-line
4. Inputs, GPS, IMU
5. Logging and the link to the radio processor

Embassy matches the firmware we already have. If certified or threaded RTOS services are needed later, Zephyr supports the same chip.

## OBD2 pins

| Pin | Use | Hardware | Fitted |
|---|---|---|---|
| 1 | Single-wire CAN, 33.3 / 83.3 kbit/s. Saab I-bus | NCV7356 on FDCAN2 | Yes |
| 6, 14 | High-speed CAN. Saab P-bus, 500 kbit/s | TCAN1044AV on FDCAN1 | Yes |
| 3, 11 or 12, 13 | Second CAN on other makes | DPDT signal relay selects the pair; MCP2518FD + TCAN1044AV over SPI | Yes |
| 7, 15 | K-line and L-line: ISO 9141-2, KWP2000 | L9637D on a UART, L-line driver | Yes |
| 2, 10 | J1850 VPW and PWM | Discrete driver and comparator on timer pins | Footprints only |
| 8, 9 | Maker-specific | Protected input to ADC and timer | Yes, input only |
| 4, 5 | Chassis and signal ground | | Yes |
| 16 | Battery | Fused, reverse and load-dump protected | Yes |

Pins 1, 6 and 14 are the only data pins this Saab uses, as far as we know. The rest serve other cars. A plain LIN transceiver is not used on pin 7 because its dominant timeout can cut off the 200 ms bits of 5-baud initialisation.

No 120 Ω terminator on any car-side port; the car has its own. DoIP (Ethernet on 3, 11, 12, 13) is left out.

## Radar port

FDCAN3 with its own TCAN1044AV goes to a separate 4-way connector: CAN H, CAN L, switched 12 V, ground. It has a 120 Ω terminator on a jumper and never connects to the car's buses. The switch allows 1.5 A; a Continental ARS 408-21 is rated 6.6 W typical and 12 W peak at 500 kbit/s.

Stages:

1. **Show** distance and closing speed. Needs nothing sent to the car.
2. **Warn** when closing too fast.
3. **Adjust the set speed.** The engine computer stays the cruise controller. No braking, so it can only lift off, and the driver must brake.

Stage 3 has no approved method yet. The published specification puts the cruise stalk in P-bus message `0x2B0`, sent by the steering column module every 100 ms. Sending a second copy of a message that another module already sends can collide on the bus and leaves two sources disagreeing. It also breaks the rule in #19 that nothing is sent while moving. It needs its own design review and stays off in firmware.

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
- **On a manual car, someone must press the clutch.** The clutch switch is in the relay circuit, so no CAN message can replace it. The board will not bridge that switch: it is what stops the car lurching when left in gear.
- So with factory checks intact, a manual car can be started by the board only with the key in and the clutch down. Starting it empty and unattended is not possible that way.
- An automatic could be started from Park with the key in, if the engine computer accepts the request.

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

In hardware:

- Each car-side transmit line passes through a gate that is off at reset, so the board only listens until firmware arms it.
- One physical switch disables transmit on every car bus.
- An external watchdog drops the gates if the car processor stalls.

In car-processor firmware, as in #19: listed messages only, rate limits, nothing while moving or with speed unknown, nothing about keys or security access, stop when the link drops. Commands arriving over LTE must be signed and carry a counter so an old one cannot be replayed.

## LTE and GPS

- **LTE:** a mini PCIe socket and SIM holder rather than a soldered module. The antenna work and carrier approval stay with the card, and it can be swapped when a network closes. Candidate: Quectel EG25-G Mini PCIe. Before the schematic, check its UART pins and levels, and approval on the chosen carrier.
- **GPS:** unpopulated footprint for a u-blox MAX-M10S with antenna connector, plus a header with UART and pulse-per-second. The phone does speed correction until then. Many LTE cards also contain GPS.

## Power

```
OBD 16 ── fuse ── reverse/load-dump ─┬─ 5 V buck, 3.5 A ─┬─ 3.3 V logic, always on
                                     │                   ├─ 3.3 V modem, 3 A, switched
                                     │                   └─ 5 V transceivers and Qwiic, switched
                                     └─ high-side switch ── radar 12 V
```

- The modem needs its own supply and bulk capacitance: LTE cards draw bursts of around 2 A.
- Rev A's 0.5 A fuse is too small. Size the new one after the modem is measured, and below the car's own fuse for pin 16.
- The radar should use an ignition-switched feed where possible, not the OBD2 connector.
- Target with the car asleep: under 1 mA with the modem off. Staying reachable over LTE costs more, so the modem wakes on a schedule and stays off below a set battery voltage.

## Expansion

- Qwiic (I²C, 3.3 V) and a header with SPI, UART and spare pins
- 4 protected inputs, 0–16 V, analog or digital
- 4 protected low-side outputs and 2 relay contacts. None go to the starter or clutch circuits
- microSD for logs, IMU (LSM6DSO), USB-C on both processors

## Parts checked at JLCPCB, 2026-12-22

| Part | Number | Stock | Each |
|---|---|---|---|
| STM32G474VET3 | C2970837 | 103 | $8.80 |
| MCP2518FDT-E/SL | C626758 | 23,100 | $1.51 |
| TCAN1044AVDRQ1 | C3234993 | 4,580 | $1.07 |
| L9637D | C153038 | 2,646 | $1.73 |
| G6K-2F-Y 5 V relay | C31894287 | 1,061 | $1.26 |
| LSM6DSOTR | C2655100 | 23,433 | $4.00 |
| MAX-M10S (not fitted) | C4153167 | 205 | $10.79 |

Stock comes from the local parts database and must be rechecked before ordering. The STM32 is the scarce one. The mini PCIe socket is not chosen yet.

## Before the schematic

1. Record the P-bus with a USB CAN adapter in listen-only mode on pins 6 and 14 (#18).
2. In that recording, find `0x140`, `0x2B0`, clutch, neutral, brake and wheel speeds during a normal start and a drive with a passenger logging.
3. Confirm the gearbox.
4. Choose the LTE carrier and card, then the radar.

## Bring-up

1. Bench supply limited to 100 mA: each rail, then sleep current.
2. Reset, stalled and unprogrammed: no transmit line moves.
3. Two boards back to back: every bus, both directions, with errors injected.
4. Car, transmit switch off: compare the recording with the USB adapter's.
5. Car parked: one documented read request, then stop and review.
