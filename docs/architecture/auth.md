# The home network: password, cookie, certificate

`backend/src/auth/`, `install/Caddyfile`. The TV asks for nothing here: whoever sits in front of it is at home. Phones come through Caddy, the only program that listens on the network, and Caddy asks this feature.

```text
phone ── https :8443 ── Caddy ──┬─ /api/auth/verify: is this cookie good? (each request)
                                ├─ /api/auth/tls-ask: is this name mine? (before a certificate)
                                └─ the addon, or the server
```

| File | Holds |
|---|---|
| `credentials.rs` | the two files, the hash, the cookie |
| `attempts.rs` | who guessed wrong and how long they wait; time is an argument |
| `sign_in.rs` | one password at a time |
| `own_names.rs` | which names are this PC's |
| `reset.rs` | `gamecore auth-reset` |
| `login.html` | the page, built into the program |

## Who may ask what

| Path | Without a session | With one |
|---|---|---|
| `/login`, `/api/auth/login`, `logout`, `verify`, `/gc/addons`, `/gc/ca.crt` | yes | yes |
| all other `/api/*`, `change-password` included | no | **no**, 403 |
| `/roms/ /saves/ /rpcs3/ /bios/ /twitch/` | no | the addon |
| the rest: pictures, covers, themes | no | the server |

The public paths are written one by one. `/api/auth/*` once opened `change-password` to the whole house.

## Files

| File | Holds |
|---|---|
| `config/auth.json` | `hash` (Argon2id with its parameters), `generation`. For the player's account only |
| `config/auth_secret` | 32 random bytes that sign the cookies. For the player's account only |

Both are those of the Python editions, and both are read at each question, so that `auth-reset`, another program, acts at once. A broken `auth.json` means "no password": the sign-in page still opens and says what to do.

The cookie is `<expiry>.<generation>.<hmac>`. A new password adds one to the generation, which voids all of them. `auth-reset` also changes the key.

## What is surprising

- **The check, the question before it and the count after it are one piece of work, one at a time** (`Slow::Passwords`). Twenty guesses sent together all passed the question once, with 64 MB each.
- An address that never failed is never held back by the failures of others: anybody could otherwise lock the owner out. It holds for IPv6 too, where a device can take any address of the house's network: to count the whole network as one would let a guest lock the owner out.
- `X-Forwarded-For` is believed because this server listens on `127.0.0.1` only, and Caddy writes that header itself.
- An address is ours when the system lets us take it (`UdpSocket::bind`). That covers every adapter, VPNs too, without a list of adapters for each system. Nothing is sent. Two exceptions. Of the addresses of this PC itself only `127.0.0.1` and `::1` are approved: Linux lets a program take any of the sixteen million of `127.0.0.0/8`. A local IPv6 address (`fe80::...`) is refused, because it cannot be taken without the name of its adapter; the Python edition on Linux approved it.
- Names that must be looked up have their own family of work: without Internet they hang, and a phone that comes by address must not wait for them.
- Any name that resolves to this PC is accepted. A person who owns a domain can point many names here and have a certificate made for each; the Python editions allow it too.
- `sudo gamecore auth-reset` typed by hand leaves two files the server cannot read. `gamecore-addon auth-reset` changes to the player's account first: it is the one the sign-in page names.
- `auth-reset` hides what is typed when somebody is at a terminal, and says when it cannot.

## Caddy

One `Caddyfile` for both systems, used as it is; its first lines list the variables the service must set. **The authority's folder never moves**: every phone was told once to trust that certificate. The admin port is off unless Linux gives it a socket that only Caddy's account can open.

After a change of this file: `caddy validate --adapter caddyfile --config install/Caddyfile`. Tests of the server read it for what is public and what is refused (`auth/tests.rs`).
