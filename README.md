# GameCore

A PC under the TV that behaves like a console: games, emulators, streaming and settings, all with a controller. One program for Manjaro and Windows, with a backend in Rust and an interface in React.

**Not proven yet.** Every feature is written and tested on an invented PC, and the installers in virtual machines. No real pad, TV, Bluetooth or sleep was tried. Do not install it on a PC you play on.

```text
npm install
npm run dev
```

Then open <http://127.0.0.1:5173>. This starts GameCore on an invented PC: no sound, network, screen or power setting of yours is touched, and it does not need a controller, a game or an emulator. Without a pad, use the arrow keys, Enter and Escape.

Needed once: [Rust](https://rustup.rs), [Node 22 or later](https://nodejs.org), and a C compiler (`base-devel` on Manjaro, the Visual Studio Build Tools on Windows).

| To | Read |
|---|---|
| change something | [CONTRIBUTING.md](CONTRIBUTING.md) |
| understand how it is made | [docs/architecture/](docs/architecture/README.md) |

Licence: [GPL-3.0](LICENSE).
