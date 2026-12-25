# Shell

`electron/`: the windows of GameCore, on Electron 45. It shows, covers and relays. The server decides, and the shell never starts it.

| Folder | What |
|---|---|
| `main.js` | chooses the program by its first flags |
| `program.js`, `fullscreen.js` | what every program does first; the monitor kept covered on Windows |
| `interface/` | the main window, the boot page, the launch cover, the messages over a game, the bezels (Linux), power, leaving for the desktop |
| `browser/` | the browser driven by the pad, also used for Discord and the sign-in page of a Wi-Fi |
| `discord/` | what Discord adds to the browser (package `discord`) |
| `tv/` | YouTube and Twitch |
| `wizard/` | the installer's questions: `GameCore http://127.0.0.1:<port>/?token=...` |
| `hud-tokens.json` | what a theme may choose in a message; also read by `frontend/` |

It uses no npm module but Electron, and nothing outside its folder: to ship it, copy it without `test/`, `discord/test/`, `node_modules/` and the lock file.

## Starting it

| Program | Command, after Electron and this folder | Profile folder | Partition |
|---|---|---|---|
| the interface | nothing | `gamecore-electron` | the default one |
| the browser | `--gamecore-browser [address]` | `gamecore-browser` | `persist:web` |
| a Wi-Fi's sign-in page | `--gamecore-browser --portal-check=<url> <address>` | `gamecore-portal` | `persist:web` |
| Discord | `--gamecore-browser --discord` | `gamecore-discord` | `persist:web` |
| a TV app | `--gamecore-tv=youtube`, `--gamecore-tv=twitch` | `gamecore-youtube`, `gamecore-twitch` | `persist:tv` |

- **Never rename a profile folder or a partition, nor the address `http://127.0.0.1:<port>`**: sign-ins and favourites are stored under them. `%APPDATA%` holds them on Windows, `~/.config` on Linux, and an uninstaller removes the six.
- They are those of the Python editions, but for one: on Linux that edition started the file `main.js`, not the folder, so Electron read no `package.json` and the interface's profile was `~/.config/Electron`. At its first start the shell copies `Local Storage` from there (`interface/old-storage.js`): favourites, sounds, vibration. **Never delete that folder**: any other program started that way shares it.
- The Python edition on Linux also leaves the Firefox profiles `youtube-tv` and `twitch-tv` in `~/.mozilla/firefox`. They cannot be read here: the player signs in once more, with a code. An uninstaller removes them.
- On Linux the first argument is `--ozone-platform=x11`: Electron takes Wayland otherwise, where no window can be placed over a game. Set by the shell itself, it comes too late: half of Electron stays on Wayland and no window is an X11 one.
- An address is the last argument: Electron on Windows ends when anything follows one.
- `npm install` does not bring the program of Electron 45. The first `npx electron` fetches it, or `npx install-electron --no`.

| Variable | Meaning |
|---|---|
| `GAMECORE_BACKEND_PORT` | port of the server, 8765 by default |
| `GAMECORE_DATA` | read once, for the active theme's colour |
| `GAMECORE_CONSOLE_MODE=0` | an application on a desktop: closing the window leaves, and a second start brings the first to the front |
| `GAMECORE_URL` | development: the page of `npm run dev`, in an ordinary window, and no real power off |

**How it ends** is read by whoever started it. `0`: the player leaves for the desktop, or it was asked to stop. `1`: a fault, start it again. In Linux's console session, "Desktop" also writes `$XDG_RUNTIME_DIR/gamecore/leave-to-desktop` before it ends. Only the console session reads that file, once its services are down.

## The start

`STARTING → WAITING_BACKEND → LOADING_UI → PRESENTABLE → RUNNING`. The boot page covers the TV first, from disk. `GET /api/ready` is asked for as long as it takes: after 20 s the log says `RECOVERING` and it is asked less often. Then the interface replaces the boot page in the same window, and `bootReady` from the page ends the start.

Windows shows the window half a second after its first picture is made (`ready-to-show`), and 60 s after the page is loaded whatever happens: loaded is not drawn, and the TV was grey at the first start of new files, for 7 s when the limit was 10 s. Electron promises that event for a hidden window only. A film of an update on Windows shows that it comes for this one too; when it does not, the log says `no first picture`.

A page that dies, a page that does not load and a window that is gone start this again, three times in ten seconds; the next one ends the shell with code 1. A window made again while a game has the screen stays hidden.

## What it asks of the server

`GET /api/ready`, `POST /api/standby/desktop {"active"}` (leaving waits for its answer, up to 5 s, and longer for a server that still answers), `POST /api/games/interface` (the pad, each time the interface comes back), `POST /api/power/reboot` and `POST /api/power/shutdown`. The last two end the games first. When they are refused, the shell runs the system's command itself. After 8 s it asks `GET /api/ready`: a server that answers is writing a last save and is waited for, up to a minute; one that hangs must not keep the PC on.

## `window.gamecore`

All that a page may ask (`interface/preload.js`). In a plain browser it is not there.

| Name | What |
|---|---|
| `bootBackground`, `appMode` | the colour the window has; whether this is an application on a desktop |
| `bootReady({steps})` | the interface can be looked at |
| `setUiScale(factor)` | 0.5 to 2 |
| `reboot()`, `shutdown()`, `quit()` | the power menu; `quit` is "Desktop" |
| `sessionScreen(owned)` | a game has the screen: the interface hides. `false`: it comes back, and the cover and the bezel leave |
| `wakeWindow()`, `onResume(fn)` | the server says that the PC woke; Electron says so |
| `batteryToast`, `controllerToast`, `storageToast` | a message over the game, with the theme's tokens |
| `coverShow({system_id, game_key, timeout_s})`, `coverFill()`, `coverHide()` | the launch cover |
| `onCoverGame`, `onCoverLeave`, `onCoverReset` | for the page `/cover` |
| `overlayShow({system_id, rect, asset, source, space})`, `overlayFocus(active)`, `overlayStop()` | the bezel, Linux only |
| `onOverlayShow` | for the page `/overlay` |

Each `on…` returns the function that stops listening.

The page relays the cover and the bezels because it already hears the server: the shell opens no socket. That is why the main page is hidden and not slowed behind a game.

## What lies over a game

From the bottom: the bezel, the cover, a message. All are at the level `screen-saver`, take no focus and are not `fullscreen`: a fullscreen window has a layer of its own, without transparency on X11. A bezel or a message made while the cover is up goes under it.

| | Linux | Windows |
|---|---|---|
| Size | one pixel more than the screen: Chromium makes a window of exactly its size one pixel smaller, and the game shows at the edges | the screen |
| The mouse on the cover | goes through | stays, so that the page can hide the pointer |
| An emulator that is topmost too | the window manager keeps the order | the cover is raised every 100 ms |
| Bezels | a window here | drawn by the server (package `bezels`) |

On X11 the pointer stays drawn until the mouse has moved once: the page can only hide it after that. The session runs `unclutter`, which also hides it over the emulators.

## The browser

`main.js` opens one window, `host.html`, whose `<webview>` is the page. `host.js` reads the pad; `pointer.js` sends its moves the way a real mouse does, which frames of another site need; `links.js` keeps every link in this view; `dialogs.js` answers or refuses all that would open a window no pad closes; `permissions.js` says what a page may use, and keeps the pages of the internet away from the services of this PC.

`--discord` loads `discord/main.js`, which gives:

| Name | What |
|---|---|
| `START` | the address |
| `isDiscord(url)` | whether this page may listen, and share the screen after a press |
| `drive({app, win, save})` | obeys the server; returns `tell(...words)` |
| `shareScreen(session, {win, screen, desktopCapturer, MessageChannelMain})` | answers a request for the screen. It adds its own page script with `session.registerPreloadScript`: `guest-preload.js` has nothing of Discord's |
| `confine(page, {tell, refused, crashed})` | keeps the view on Discord |

## Tests

`npm test` in `electron/`, `discord/test/` included: Electron is replaced, no window opens. What only a real Electron shows (stacking, transparency, frames, permissions) is tried on a private X server or in a machine, never on the screen of the person who works.
