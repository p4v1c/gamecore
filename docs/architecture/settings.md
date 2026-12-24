# Settings of the PC

`backend/src/settings/`: one file and one folder per page. The routes and their JSON are in `routes.rs`, everything else in the file of the page. The sound page is the example of `CONTRIBUTING.md`.

| Page | Server | Linux | Windows |
|---|---|---|---|
| display | `display.rs` | `xrandr`; `kscreen-doctor` on a Wayland desktop of KDE | `EnumDisplaySettingsW`, `ChangeDisplaySettingsExW` |
| Bluetooth | `bluetooth.rs` | BlueZ over D-Bus (`zbus`) | WinRT `Devices.Enumeration` |
| Wi-Fi | `wifi.rs` | `nmcli` | WinRT `Devices.WiFi` and `Devices.Radios`, `GetAdaptersAddresses`, `wlanapi` |
| sign-in page of a Wi-Fi | `portal.rs` | the same on both | |
| home network | `home_network.rs` | nothing to do | WMI `MSFT_NetConnectionProfile` |
| USB accessories | none: `launch/preparation.rs` asks | `/sys/bus/usb/devices` | configuration manager |

Every call to the PC runs on `app.workers`, in the family of its concern: a Bluetooth radio that hangs takes three threads and no page but its own.

## Display: the way back

A mode the TV refuses is a black screen, and the page is what disappears behind it. So the server goes back, not the page.

- `change` puts the mode on and starts a timer of 12 s. `confirm` or `revert` ends it; without them the mode from before comes back.
- One lock covers the change, its confirmation and its way back. Whoever takes `pending` out of it owns the change: a timer that comes late finds nothing.
- The way back is the last **confirmed** mode, also after two changes in a row. A refused second change leaves the first one and its timer as they were.
- A change that took too long is not a refusal: the mode may be on, or come a moment later. The page gets the error, and the way back is armed all the same. A `revert` that fails leaves the timer, which tries again.
- The routes run on a task of their own: a page that disappears with the picture drops its request, and the change still ends as it must.
- A `display.json` that cannot be written is a line in the log: the mode is confirmed all the same.
- Only a confirmed mode is written: in `config/display.json`, which the session of Linux reads when it starts, and in the registry of Windows (`apply` with `keep`).
- `restore_confirmed` is for `power`, after a wake: a TV that was off can come back in another mode.
- A change is refused under a game, also a suspended one: an emulator dies with it.

`kscreen-doctor` was seen to hang when a system service asks it. One that took its 5 s is not asked again until the server starts anew.

The size of the interface is only kept here (`config/ui-scale.json`). The shell zooms the page.

## Bluetooth

- `Mac` is parsed in the route: nothing else than an address reaches the system.
- Linux: BlueZ refuses every pairing without an agent. Ours says yes to a confirmation, because the player has just chosen the device, and refuses a PIN, which nobody can type. It answers for that one device: a stranger in range is refused. It lives as long as its connection to the bus.
- Linux: a device is trusted only **after** it is paired. Trust lets it come back by itself; before, it has proved nothing.
- Linux: a PC can have two adapters, a built-in one that is off and a dongle. The search takes the first that is on, and a device is removed from the adapter that has it.
- Windows: a device can be there by both protocols, and old unpaired entries are listed among the paired ones. `endpoints` leaves these out; `forget` unpairs every entry of the address.
- Windows connects a paired device by itself and has no call for it: `connect` is `Unavailable` there, and the page says what to do.
- `forget` believes the list of paired devices, not the answer to the removal.
- Addresses are masked in the log.

## Wi-Fi

- The password goes to `nmcli` by stdin. Every account of the PC can read the arguments of a program.
- A typed password replaces the saved one: the profiles of that SSID go first, and again when the join fails. Without a password they stay. On Linux a profile is found by its SSID, never by its name.
- `nmcli -t` puts a `\` before a `:` and a `\`: `wifi/read.rs` is the only place that splits its lines. `con show <id>` and `dev show` put none.
- `scan` in the status is false where a search would open Windows' question about the location: an application leaves that to Windows; the installer of a console has answered it.
- The networks and their details come from one function, `one_per_ssid`: the access point we are on, or the strongest.
- `nmcli` cannot be asked for an SSID that starts with `-`. `can_join` says so before anything saved is removed.

After a join, also one whose page has left, the server waits 3 s and asks `connectivitycheck.gstatic.com/generate_204`, by plain HTTP:

| Answer | Meaning |
|---|---|
| 204 | online; on Windows the network then becomes private, if the owner said yes and it has a password |
| a redirection, or anything else | a sign-in page: event `wifi:portal`, and `POST /portal/open` shows it in GameCore's own browser |
| none | offline |

Every address of that name is tried: a hotel often announces an IPv6 that leads nowhere.

The address of the page comes from a stranger. Only `http` and `https` are opened, as one argument, and with the rights of the player.

`POST /portal/simulate` makes an invented hotel out of this server, to try the whole way at home.

## USB accessories

`say_missing_accessory` of `launch/preparation.rs` is a remark of the launch, never a refusal: a list that cannot be read costs the remark. It is for somebody who holds no pad; the others would read it before each game. The rows of the controllers page are made in `controllers/`.

## The fake PC

It answers with the facts of `contract/fake-pc.json`. `POST /api/dev/<event>`: `screen-gone`, `bluetooth-pin`, `bluetooth-awake`, `internet {"status": 302, "location": "http://192.0.2.1/login"}`.
