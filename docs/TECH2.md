# Towards an open Tech2

The Pico can only listen today. Each step below is useful by itself.

| Step | Gives | Needs |
|---|---|---|
| 1. Map the body bus | Live state of doors, locks, lights, climate | Nothing new |
| 2. Learn from a real Tech2 | Which requests it sends for each screen, and the answers | OBD-II splitter cable |
| 3. Read trouble codes and live data | Stored faults from body modules | Single-wire CAN transceiver (NCV7356 or TH8056) |
| 4. Engine bus | Engine and gearbox faults and data | High-speed CAN transceiver on OBD pins 6 and 14 |
| 5. Test parts | Lock motors, siren, lamps on command | Steps 2 and 3 |

## Learning from the Tech2

Tech2 and Pico share the OBD-II port through the splitter. Open one Tech2 screen at a time and note the time and
the screen name. The Pico records the conversation. Requests go out on 0x240 plus a module number, and answers
come back on 0x540 or 0x640 plus the same number. No connection to the Tech2's insides is needed.
The CANdi module that connects it to the car is described in [CANDI.md](CANDI.md).

## Wanted from the engine bus

| Reading | Expectation |
|---|---|
| Lambda, ignition timing | Standard OBD-II requests should return them |
| Knock retard | Probably needs a Saab-specific request; look for it on the Tech2 |
| Exhaust temperature | May only be a value the engine computer calculates; look for it on the Tech2 |
| Boost | Compare with the intake pressure already seen on the body bus in message 0x108 |

## Putting our own data on the car's display

[eSID3](https://maptun.com/p/esid3-for-saab-9-3-my2007-2014-E003) shows it can be done on 2007-2012 cars from the
OBD-II socket alone: boost, torque, knock, misfires, ignition and all modules' trouble codes, worked from the steering
wheel buttons. How it writes to the display is not public. To find out: map the steering wheel buttons, record which
messages come with each text the car shows by itself, then try our own with the transmit hardware.

## Rules

- Reading comes first. Nothing is sent to a module until the same request has been seen from the Tech2 or is documented.
- Never send while the car is moving.
- Keys, immobilizer and pairing modules are out of scope. They stay with the real Tech2 and Saab's authorised access.
