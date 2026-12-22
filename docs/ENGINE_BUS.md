# The engine bus: listening and asking

![Wiring](wiring-engine.svg)

This adds the 500 kbit/s P-bus (OBD2 pins 6 and 14) to the breadboard in [SETUP.md](SETUP.md). The body bus wiring does
not change. The firmware listens on GP22 all the time and passes each message on at most 20 times a second, because the bus
carries more than Bluetooth can.

## Parts

One SN65HVD230 CAN transceiver module (3.3 V) and jumper wires. A 5 V module such as the TJA1050 or MCP2551 would
damage the Pico.

## Wiring

On the right-hand rails, go by colour: some breadboards have red on the inside, others blue. Leave j15 (GP20) empty: the
self-test uses it.

Work with the Pico unplugged and nothing connected to the car.

1. Remove the module's 120 Ω resistor, usually marked 121. With the module unpowered, CANH to CANL must no longer
   measure about 120 Ω. The car already has its own terminators.
2. Connect:

   | From | To |
   |---|---|
   | j5 (3V3 OUT, Pico pin 36) | right red rail |
   | right red rail | module 3V3 |
   | right red rail | module CTX |
   | right blue rail | module GND |
   | module CRX | j12 (GP22, Pico pin 29) |
   | module CANH | OBD2 pin 6 |
   | module CANL | OBD2 pin 14 |

3. Connect the car last, ignition off, ground (pin 5) first. Keep clear of pin 16.

CTX tied to 3.3 V keeps the transceiver from ever driving the bus. Start this way, and only move that wire once
listening works: see [Asking](#asking).

## Is it working?

`link_status` counts engine bus messages, `messages` lists them, and `saab-link watch` prints them live. Recordings mark them
`engine`. All corrupted: check the 120 Ω resistor and ground. None at all: CANH and CANL may be swapped, or CRX is not in j12.

## What to look for

Leads from [openLAN93ng](https://github.com/jbsanderson92/openLAN93ng), all unconfirmed on this car:

| Message | Expected | How to confirm |
|---|---|---|
| `0x110` | Engine speed, torque, pedal | Match speed to the body bus; press the pedal with the engine off |
| `0x120` | Air, throttle | Rev in neutral |
| `0x301` | Boost | Compare with the gauge while a passenger logs |
| `0x280` | Four wheel speeds | Straight line, then a slow tight turn |
| `0x140` | Ignition and crank | Normal start |
| `0x2B0` | Cruise stalk | Press each button while parked |

Change one thing at a time and note when, as with the body bus.

## Asking

What the engine computer does not broadcast, it may answer when asked, in standard OBD2: requests to `0x7E0`, replies on
`0x7E8`. That covers ignition timing, fuel trims, lambda, catalyst temperature and trouble codes, where the car supports
them. `saab-link ask "engine speed"`, `saab-link ask codes`, or the `ask_engine` tool.

The firmware sets the limits ([request.rs](../core/src/request.rs)), so the laptop cannot get around them:

- Only read requests exist: live values, trouble codes, and "send the rest". There is no way to send any other message.
- Only while the body bus has said within the last second that the car stands still. Both buses must be connected.
- At most ten a second, each one asked for by the laptop, so nothing is sent once the connection drops.
- **Locked for now**: `SPEED_CONFIRMED` is false. The speed is expected in bytes 4 and 5 of `0x108`, but every recording so
  far is of a parked car. Record a short drive on the body bus, with a passenger handling the laptop, check those bytes
  against the speedometer, then set it to true.

Then, with the car disconnected, move the CTX wire from the right red rail to j14 (GP21, Pico pin 27). Start with
`engine speed`, which the rev counter confirms.

## Recording the Tech 2

The Pico can listen while a Tech 2 (with its CANdi module, which this car needs) works, which shows the exact messages behind its body functions. This needs an OBD2 Y
splitter, and only the body bus wiring. While parked, record and use one function at a time, such as a lamp test, noting
when. Keep to reading and simple output tests: programming, keys and security access stay on the Tech 2, unrecorded.
