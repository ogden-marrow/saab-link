# What the car has shown so far

First session: 2026-12-21, parked. Confirmed meanings are in [ibus.toml](../bridge/src/ibus.toml). This page holds what is still open.

## The alarm problem

- Hood (0x490, first byte, 0x20) read open in every recording, also after the hood was opened and closed. No door
  has shown as open in that message either, so its meaning on a 2008 is unproven. Next: open the driver's door while recording.
- Locking with the fob at 19:07:15 changed the driver, passenger and rear right doors (0x320, 0x330, 0x350) but not
  the rear left (0x340). Next: check by hand whether that door locks.
- No alarm message (0x481) has been heard.

## Steering wheel buttons

0x290, fourth byte, while a button is held. Recorded at 19:19:33 in this order, names still needed:
05 06 13 12 11 04 03 01 02 01 02 03 04 11 12 06 05 13. While 11 or 12 is held, 0x310 changes too.

## Intake pressure

0x108, seventh byte, looks like absolute pressure in kPa: 46 at idle, 163 at 5800 rpm on a free rev, 9 after lifting
off. Not yet compared with another gauge.

## Fuel

0x535: the first three bytes count up only while the engine runs: 25 a second just after the cold start, 13 once warm. That
looks like fuel used, not the fuel level the 2003-2006 notes suggested, so it is no longer shown as one. The last byte
stayed at 6C and could be the level. Next: note the gauge, then see what changes after filling up.

## Still unknown

- 0x310 fifth byte went from 08 to 20 at 19:13:05, during the unused button or cruise control presses.
- 0x091 second byte 0x20 is probably cruise control.
- 0x430 second byte rises with engine start and drifts down slowly at idle; it ignores throttle blips.
- 0x130, 0x175, 0x190 and 0x212 have not changed.
- Seat heaters caused no visible change.

## To record next

High beams (one flash, then on and off), doors, windows, locks, trunk, and the seat heaters again.
