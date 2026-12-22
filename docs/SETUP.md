# Hooking it up

![Breadboard wiring](wiring.svg)

You need the Pico WH, the breadboard, one 100 kΩ resistor, two 10 kΩ resistors, four
jumper wires, and USB power: the laptop or a power bank.

## On the bench

1. Unplug the Pico. Press it into the breadboard with the USB end at row 1 and its pins in columns c and h.
2. Add the parts:

   | Part | From | To |
   |---|---|---|
   | Black wire | j8 (AGND, Pico pin 33) | blue rail on the right |
   | Yellow wire | j10 (GP26, Pico pin 31) | i24 |
   | 100 kΩ | h24 | h29 |
   | First 10 kΩ | g24 | g26 |
   | Second 10 kΩ | j26 | the same blue rail |

   The 100 kΩ must be the one between rows 24 and 29: it protects the Pico and the car.
3. Some breadboards split the rails halfway. If the blue line has a gap, bridge it with a wire.
4. Plug in USB. `link_status` should now report a bus voltage near 0 V. "Floating" means a 10 kΩ or the
   black wire is not making contact.

## In the car

1. Ignition off. The OBD-II socket is under the dash on the driver's side.
2. Look at the socket with its wide side up. Pin 1 is top left.
3. Connect ground first: blue rail to pin 5.
4. Connect j29 to pin 1.
5. Keep every wire away from pin 16, bottom right. It is live at 12 V even with the ignition off. A wire
   from it to ground is a short circuit.
6. Keep the laptop within a few metres, turn the ignition on, and ask Claude for the link status.

Jumper pins are thinner than OBD-II contacts, so they fit loosely. Tape the wires down, and do not drive with
them hanging near the pedals. A male OBD-II pigtail is the proper fix.

To add engine data, see [ENGINE_BUS.md](ENGINE_BUS.md).

## Why this is safe for the car

The only path to the bus is through 100 kΩ, too weak to disturb it, and the firmware has no code for
sending to the car. If pin 1's wire touches 12 V, the resistors keep the Pico's input near 2 V.

## If something is wrong

| `link_status` says | Check |
|---|---|
| Not connected to the Pico | USB power, Bluetooth on, distance |
| Floating | Both 10 kΩ and the black wire at j8 |
| Bus voltage stays near 0 V | Ignition on, pin 1 contact, the 100 kΩ |
| Only corrupted messages | Ground at pin 5 |
