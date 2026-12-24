# Security

GameCore starts programs, installs others, and answers phones of the home. This page says who may do what, and which document holds the details.

To report a fault: a private report on the page *Security* of the repository, not an issue. Say what somebody could do with it, and how.

## What is protected, from whom

| From | Protected |
|---|---|
| the home network | everything but one door, which asks for a password |
| a web page open on the TV | the server and the addons of this PC |
| a file added to the games over the network | nothing in it runs before the owner allows it on the PC |
| the internet, during an update | only what the owner of the project signed is installed |
| the player's account, or a program running in it | on Linux, root: see the helper below. The player's own files are not protected from the player's own programs |

Whoever sits in front of the TV is at home: there is no password there.

## The network

```text
phone ── https :8443 ── Caddy ──┬─ sign-in, and the certificate: no password
                                ├─ /api/*: refused, with a session too
                                └─ the rest: after the password
TV ── http 127.0.0.1:8765 ── the server
```

- Caddy is the only part that listens on the network. The server and every addon listen on `127.0.0.1`. An addon has no check of its own: one that listens on every address opens itself to the house.
- One shared password, kept as an Argon2id hash. Wrong guesses slow down the address they come from, never the others. A device of the house can have many IPv6 addresses, and so many guesses: only a long password stops that one. Details and files: [auth.md](architecture/auth.md).
- The certificate is made on the PC, by an authority that each phone is told once to trust. It is made only for names that are this PC's.
- Two more doors are not GameCore's own and are the owner's choice: SSH (`SSH=0` leaves it out), and mDNS (UDP 5353), which tells the name of the PC to the home network, so that `https://<name>.local:8443` survives a new address.

What listens beyond the PC, to look for oneself:

```text
Linux     ss -tlnp
Windows   Get-NetTCPConnection -State Listen | Where-Object LocalAddress -notin '127.0.0.1','::1'
```

## Web pages on the TV

The PC runs browsers, and the server has no password on the PC itself. A page could otherwise end a game by sending a form.

| Guard | Refuses | Code |
|---|---|---|
| of the server | a write, or a websocket, whose `Origin` is not the server's; any request that names its port under another name than this PC's | `backend/src/server/guard.rs` |
| of the shell | a request of a page of the internet to the services of this PC, once its name is resolved | `electron/browser/permissions.js` |

It is not a list of allowed addresses: a phone comes through Caddy under whatever address it used, and must pass. A request without `Origin` passes too: a script or an addon has none, and a browser always sends one with a write to another site.

## Rights

| What | On Linux | On Windows |
|---|---|---|
| the server | the player's account | the player's account, as administrator: some games ask for it |
| what needs more | `gamecore-helper`, as root, through a list of whole command lines | the server itself |
| browsers, Discord, TV apps, sign-in pages | the player's account | the player's account, without the administrator's rights |
| an update, the install, what repairs a cut update | root | administrator, or the system |

- The helper takes a word of a closed list and an id, never a path. What it installs comes from root's own copy of the packs.
- What runs with more rights than the player lies where the player cannot write. Old Linux installs keep the program in the player's folder: there, an update runs from a checked copy.
- On Windows the emulators are in the player's folder and start as administrator: a program already running in that account can become administrator by changing one. GameCore protects the PC from the network and from pages, not from a program somebody started on it.

## What packs, ports and addons may do

| | Trusted | Limit |
|---|---|---|
| a pack of the release | yes | it is data, never code |
| a pack of the owner, `config/catalog.d/` | partly | no field that acts as root or writes outside the emulator's folder ([packs.md](architecture/packs.md)) |
| a native port | after the owner allowed it on the PC | on Windows, and on a Linux disk that keeps no permissions, by the hash of its content: a changed one is refused again ([ports.md](architecture/ports.md)) |
| a MAME command file | no | a game and its media, no option that runs a script |
| an addon | yes, when the owner installs it | it runs programs of its own; it cannot say an event of GameCore ([addons.md](architecture/addons.md)) |

An archive is unpacked without links, without a path outside its folder, and never beyond the size it announced.

## Releases

- A release is signed with an Ed25519 key that the owner keeps apart. It is checked before it is unpacked, and again, with full rights, on a copy the player cannot change ([update.md](architecture/update.md)). An older version is refused, although signed.
- The builds never see that key. Only the job that publishes does, on `main` alone ([release.md](architecture/release.md)).
- The checksum beside a file only tells that the download is whole. The first installer is trusted because of where it was downloaded: its `.sig` can be checked with the public key in `setup/src/signature.rs`, by hand.
- Nothing is signed for Windows itself, which warns about it.
- Actions of GitHub are named by their commit, tools by their checksum, libraries by their lock files. `cargo-deny` refuses a crate with a known fault, with a licence that ours does not allow, or from elsewhere than crates.io.

## Secrets

| Secret | Where |
|---|---|
| web password | its hash, `config/auth.json` |
| key of the cookies | `config/auth_secret` |
| Windows password, for the automatic sign-in | where Windows keeps it, encrypted; never in a file of ours |
| keys of the picture services | the environment file of the services, for administrators only. The server reads them, and takes them out of what it gives to a game |

None is ever on a command line, which every account can read, nor in a log. The wizard writes no file with an answer in it ([setup.md](architecture/setup.md#passwords)).

A lost web password: `gamecore-addon auth-reset`, on the PC. Every session ends.
