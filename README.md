# Saab Link

A Raspberry Pi Pico WH in a 2008 Saab 9-3's OBD-II port, listening to the car's body bus and passing it over
Bluetooth to an MCP server on a laptop, so Claude can help work out what the car is doing.

It listens, and has a locked, read-only way to [question the engine computer](docs/ENGINE_BUS.md#asking). See [docs/SETUP.md](docs/SETUP.md) for wiring and [docs/TESTPLAN.md](docs/TESTPLAN.md) for what is tested.
[docs/CANDI.md](docs/CANDI.md) describes the inside of the Tech 2's CANdi module.

| Folder | What it is |
|---|---|
| `core/` | Bus decoder and Bluetooth packet format, shared by both sides |
| `firmware/` | Pico bootloader and application |
| `board/` | Firmware for the two-way board |
| `hardware/` | The two-way board and its printed case |
| `bridge/` | Laptop side: MCP server, firmware updater, stress tests |

Install the laptop side, then open this folder in Claude Code and approve the `saab` server:

```bash
cargo install --path bridge
```

Only one session can hold the Bluetooth connection at a time.

While it runs, http://localhost:9440 shows the car live. What each message means is in
[bridge/src/ibus.toml](bridge/src/ibus.toml), and every session is recorded in `~/.local/share/saab-link`.

[docs/recordings.html](docs/recordings.html) shows everything recorded so far: download it and open it in a browser.
Rebuild it with `zcat recordings/*.log.gz | cargo run -- report docs/recordings.html`.

Open questions from the car are in [docs/FINDINGS.md](docs/FINDINGS.md).
The two-way board that replaces the Pico is specified in [docs/REV_B.md](docs/REV_B.md). An earlier, simpler design is in [docs/BOARD.md](docs/BOARD.md); it has not been built.

## Updating the Pico over Bluetooth

```bash
cd firmware && cargo build --release && saab-link update target/thumbv6m-none-eabi/release/saab-app
```

Updates are signed with `~/.config/saab-link/signing.key`. A new build has two minutes to be confirmed by the
laptop, otherwise the Pico goes back to the old one. Builds with `--features dev` also drop into USB mode after a
crash or five minutes without a connection, so they are for the bench, not the car.

## Credits

Message meanings are based on [openLAN93ng](https://github.com/jbsanderson92/openLAN93ng), which covers 2003-2006
cars. They are unconfirmed for 2008.
