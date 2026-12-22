# Inside the GM CANdi module

The CANdi (J-45289, 3000164) gives a Tech 2 its CAN buses. This page collects what is needed to drive one from other
hardware, such as a Pico. As far as we could find, none of this was written down in one place before. Corrections are welcome.

How sure each part is:

- **Seen**: on the board we opened.
- **Read**: from the CANdi's own program, as stored on a Tech 2 card. Not yet tried on a real CANdi.
- **Emulated**: the CANdi's program gave this answer when run on a PC, with no CAN chips or flash attached.
- **Reported**: from another project or the manual.

Not known yet: which connector pins carry the serial link, its voltage at the connector, and what most commands do.
**Do not connect a 3.3 V board until the pins are traced.** The cable also carries 12 V, and the logic inside runs on 5 V.

## Chips (seen)

| Part | Chip | Job |
|---|---|---|
| U1 | MC68331CPV16 | Processor |
| U9 | AM29F200BB | 256 KB flash, 5 V |
| U3 and the one above it | 2 × K6X1008C2D | 256 KB memory |
| U7, U11, U13 | 3 × SJA1000T | CAN controllers, 24 MHz crystal |
| U10, U15 | 2 × MCP2551 | High-speed CAN transceivers |
| U17 | P5Z22V10 | Programmable logic |
| K1 to K4 | NEC UD2-4.5NU | Relays, probably connecting the car's pins |
| J1, and one by X2 | Empty 10-pin headers | Unknown. One may be the processor's debug port |

U6 (14 pins) is probably the single-wire CAN transceiver, but its marking is unreadable in our photos. The board we opened has
chips from 2015 and a 2007 serial number, so it may be a later copy. Others may differ.

## Connectors

The CANdi sits in-line in the Tech 2's 19-pin round cable
([manual](https://tech2wiki.com/content/media_archive/pdf/gm_tech2_user_guide.pdf), page 142). It needs ground from the car side.

Pin numbers are moulded into the round plug. Looking at the pins with the clip at the top, pin 1 is at the top and 2 to 12
follow clockwise. Pin 19 is the centre. On the socket they run anticlockwise.

## Serial link to the Tech 2

- Ordinary UART bytes, 8 data bits (reported by [ICM67](https://github.com/jbsanderson92/ICM67), which emulates both
  processors; the same registers are used in the program).
- One side talks at a time: the CANdi turns its receiver off while it sends (read).
- Each message ends with a UART break (read, and reported by ICM67).
- The program keeps the speed the boot code left, or uses 19,200 baud if it does not recognise it (emulated).

| Speed, baud | 8192 | 9600 | 10400 | 19200 | 38400 | 57600 | 62500 | 83333 | 115200 | 125000 | 250000 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Divider | 92 | 79 | 72 | 39 | 20 | 13 | 12 | 9 | 7 | 6 | 3 |

The dividers match these speeds with the 24.117 MHz clock that the program sets (32,768 Hz × 736). At 115,200 the real speed is
107,666, which is 6.5% off, so avoid it.

On the processor (144-pin package, [datasheet](https://www.nxp.com/docs/en/data-sheet/MC68331TS.pdf) figure 3): **TXD is pin 75, RXD is pin 76**,
and pin 74 beside them is ground. With the round pin 1 mark at the top left, they are on the right edge: 74 is second from the bottom, 75 third, 76 fourth.
The debug signals are pins 77 to 79 and 81, reset is 92. Where TXD and RXD go from there is not traced yet.

## Bench wiring for a Pico (draft, not tried)

![Pico to CANdi wiring](wiring-candi.svg)

| Pico | Goes to |
|---|---|
| Pin 1 (GP0, send) | CANdi RXD, connector pin not known yet |
| Pin 2 (GP1, receive) | CANdi TXD, connector pin not known yet, through a 10k resistor, with 20k (two 10k in series) from GP1 to ground |
| Pin 3 (ground) | OBD2 plug pin 5 and the supply's minus |

The 12 V supply's plus goes to OBD2 plug pin 16. That is the standard OBD2 power pin, but we have not yet checked that the CANdi is powered from it.
Measure both serial pins against ground with the CANdi powered and the Pico disconnected. If the send line sits above 3.3 V, or the CANdi
does not hear the Pico, use a 5 V to 3.3 V level shifter instead: 5 V chips of this kind often need about 3.5 V to read a high.

## Messages (emulated)

```
to the CANdi:    command  [number]            data...  checksum  break
from the CANdi:  command  [number]  result    data...  checksum  break
```

- All bytes, checksum included, add up to 0 (mod 256).
- `command`: the top five bits are the command. Bits 1 and 2 come back unchanged in the reply. Bit 0 is set in replies.
- `number` is only there when the command's top bit is set.
- Some replies have 2 or 4 extra bytes between result and data, or 2 after the data. Their meaning is unknown (read).
- A second format exists, with a length byte (plus 0x55) after the first byte and no break. It looks like GM's older 8192 baud one (read).

| Command | Numbers |
|---|---|
| 00, 08, 10, 18, 28, 30, 38 | none |
| 80 | 01 to 0D |
| 88 | 01 to 11 |
| 90 | 01 to 03 |
| 98 | 01, 02 |
| A0 | 01 to 04 |

Numbers are hexadecimal. These are identified, with examples that include the checksum:

| Command | Data | Does | Example | Reply |
|---|---|---|---|---|
| 90 03 | none | Says what it is | `90 03 6d` | `91 03 00`, "CANdi Application", `00 34 35 d0` |
| 80 01 | address (3 bytes), length (2) | Reads memory | `80 01 01 8c 9c 00 04 52` | `81 01 00 43 41 4e 64 48` |
| 80 02 | address (3), bytes | Writes memory | `80 02 13 00 00 aa bb 06` | `81 02 00 7d` |
| 80 03 | address (3), length (2) | Clears memory | `80 03 13 00 00 00 01 69` | `81 03 00 7c` |
| 80 09 | baud (3) | Sets the speed | `80 09 00 96 00 e1` (38,400) | `81 09 00 76` |

**Never send 80 02 or 80 03 with an address from 010000 to 01FFFF.** The CANdi's own program is there. In the emulator the clear was
accepted, and on a real CANdi it might erase the program.

The speed also works as two bytes, but only below 32,768 baud. 38 gets no reply. The commands that use the CAN buses are not identified yet.

| Result | Meaning |
|---|---|
| 00 | Done |
| 81 | Bad checksum |
| 82 | Unknown command |
| 83 | Data missing or not valid |
| 85 | Write failed |
| 87 | Not allowed right now (read) |
| 40, D0, D2, D3 | Unknown |

## CAN side

Controller 0 is the engine bus (500 kbit/s) and controller 2 the single-wire body bus (33.3 kbit/s), reported by ICM67.
Controller 1 is by elimination the medium-speed bus.

## How we got here

1. Photographed the board and read the chips.
2. Found ICM67, which runs the original CANdi program in an emulator. That gave the processor, the memory layout and the link type.
3. Disassembled the CANdi program from a Tech 2 card image: the serial driver, speed table, message check and command table.
4. Ran that program in a small emulator on a PC and sent it every command in the table, with different lengths of data.

The program belongs to Vetronix/Bosch and is not included here. ICM67 has a non-commercial licence, and none of its code is copied.

## Next

1. Trace the processor's serial pins to the round connector, unpowered, and measure their voltage.
2. Listen to a Tech 2 and a CANdi starting up, to learn the wake-up and the first commands.
3. Send `90 03 6d` and a break from a Pico. It changes nothing, and the CANdi should answer with its name.
