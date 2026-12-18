# AutoOff

Shuts down your Windows PC (or puts it to sleep, hibernates, restarts, or locks it) when your downloads finish, **whatever the source**: Steam, game launchers, browsers, torrent clients, and more.

Written in Rust. Small (about 4 MB), no installer, and it uses very little memory when it sits in the system tray.

## How it works

AutoOff watches the download speed of your whole network connection. Once a download is running and its speed then stays below a threshold for a few minutes, the download is considered finished. After that, a cancelable countdown starts and the action you picked is carried out.

- Dark, modern UI with a live speed readout and a graph of the last 2 minutes
- Actions: Shut down, Sleep, Hibernate, Restart, Lock
- Adjustable speed threshold, quiet time, countdown, and force option
- Lives in the system tray; roughly 13-17 MB of memory while hidden
- Keeps the PC awake while monitoring
- Settings are saved in `%APPDATA%\AutoOff\settings.txt`
- Launching the app a second time brings the running window back

## Limitations

AutoOff only sees network traffic, so it cannot tell "finished" apart from "internet went down" or "paused". In those cases your PC will still be shut down. Set the quiet time to suit your connection, and save your work before you start. The force option closes all apps without asking for confirmation.

## Build

You need Windows, [Rust](https://rustup.rs) (MSVC toolchain), and the Visual Studio Build Tools with the C++ tools and a Windows SDK.

```powershell
cargo build --release
```

The result is `target\release\autooff.exe`.

The icon is drawn in code (`src/icon.rs`). To regenerate `assets/autooff.ico`:

```powershell
cargo run --release --example genicon
```

## License

MIT, see [LICENSE](LICENSE).
