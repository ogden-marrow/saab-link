# Test plan

Three layers. Each one must pass before the next is worth running.

## 1. On the laptop (every push, GitHub Actions)

| Area | What is proven |
|---|---|
| Bus decoder | Every payload length, stuffing, CRC, clock drift, noise, wake-up voltage, joining mid-frame, recovery after corruption |
| Packet format | Round trips, full packets, garbage rejected |
| Update protocol | In-order delivery, lost chunks, resume, wrong size, bad signature |
| Car model | Door, lock, fault, ignition and battery decoding; change detection |
| Requests | Only read requests exist; refused when moving, when speed is unknown, or too often; answers decoded |
| Firmware | Compiles for the Pico, clippy clean |

## 2. On the Pico, no car (`saab-link stress`)

The Pico drives its own inputs with real bus-timed frames, on both buses at once, so the receive paths run without wiring.
The CAN transceiver is not covered.

| Test | Pass |
|---|---|
| Sustained full-rate bus traffic over Bluetooth | No corrupt, dropped or missing frames |
| Engine bus full at the same time | At least 3000 frames a second, none corrupt |
| Requests to the engine computer | Every one heard intact on the self-test pin; refused when moving, when not heard, and outside a test while locked |
| Repeated connect and disconnect | Every reconnect succeeds |
| Update over Bluetooth | New build runs and is confirmed |
| Update with a bad signature | Rejected, old build still running |
| Update interrupted by a disconnect | Resumes and completes |
| New build that is never confirmed | Pico returns to the previous build by itself |

## 3. In the car

1. Multimeter: OBD pin 5 to chassis ground is 0 ohms; pin 1 to pin 5 is 0 to 5 V, never 12 V steady.
2. Plug in with the key out. `link_status` shows a bus voltage near 0 V and no errors.
3. Key on. Frames arrive, errors stay near zero, ignition and battery voltage look right.
4. Open each door, the hood and the trunk one at a time. Each shows up as itself.
5. Lock and unlock ten times with the fob while capturing. Find the presses where the driver door fails.
6. Unplug, lock the car, and check that it still sleeps and starts the next day.
