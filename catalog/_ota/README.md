# The signed catalogue channel

It corrects a dead application id or a launcher without a release. **It is off:** no address
(`GAMECORE_CATALOG_URL`) and no key are shipped, and without a key every bundle is refused before
anything is asked of the network.

To turn it on, put the public half of an Ed25519 key here, as `catalog-signing.pub`: base64 of its 32
bytes. The private half never enters this repository, never enters CI, and never reaches a PC.

A bundle is `{"payload": "<base64>", "sig": "<base64>"}`. The signature covers the bytes of the payload:
`{"version": 43, "packs": {"nes": { ...its pack.json... }}}`. A PC refuses a version that is not greater
than the last one it applied, else yesterday's bundle would undo today's.

What a pack of this channel may not say is dropped, signed or not: see `docs/architecture/packs.md`.
