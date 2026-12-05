# MacTaskManager

A task manager for macOS with a layout familiar from Windows. Written in Rust with egui.

- Processes grouped by app, with who launched them and how critical they are
- CPU (performance and efficiency cores), memory, disk, network and GPU graphs
- CPU and SSD temperature
- Terminate or force quit; if macOS denies it, the standard password dialog appears. The app itself never runs as root.
- Interface follows the system language (English or Russian)

## Install

Download `MacTaskManager.dmg` from the [latest release](../../releases/latest), open it and drag the app to Applications.

The app is ad-hoc signed and not notarized. On first launch, right click the app, choose Open, then confirm.

## Build

Requires Rust and Xcode (for the icon compiler).

```sh
cargo run --release     # run from source
./build_app.sh          # builds dist/Task Manager.app and dist/Task Manager.dmg
```

## Donate

| Network | Address |
|---|---|
| EVM (Ethereum, BNB Chain, Polygon, Arbitrum, Base) | `0x65c659ebe119d2a07f272cff9763be1291814a68` |
| Solana | `Dm9tXqz2xK7vJkPyK62EQVM4kXYcFAc2xsMJaB34c9i6` |
| Tron (TRX, USDT TRC-20) | `TLSbLrfj4uFC1pYoPuVDcMiWrGaLkYineX` |

## License

[MIT](LICENSE)
