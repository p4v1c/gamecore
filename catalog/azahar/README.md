# Nintendo 3DS (Azahar)

L3 switches between both screens and the top one alone. Azahar does it itself, on both systems, since its version 2126 (`Toggle Screen Layout`, a button of any pad). The first settings ask for it, and `hooks.rs` adds it to those an older GameCore wrote. A layout or a button the player chose stays.

Azahar keeps the raw numbers of its own SDL2 beside the GUID of the pad, in the input profile in use (`profile=` counts from 0, the names from 1). `pads.rs` writes there, for one player: a 3DS has one.
