"""The invented PC, for the Windows server: its `services/platform` modules answer from the facts."""
import asyncio

SCHEME = "00000000-0000-0000-0000-0000000000AA"


def _replace(module, **functions) -> None:
    for name, function in functions.items():
        if not hasattr(module, name):
            raise SystemExit(f"{module.__name__}.{name} does not exist any more: correct invented_windows.py")
        setattr(module, name, function)


def _soon(value):
    async def answer(*_args, **_kwargs):
        return value
    return answer


def _nothing(*_args, **_kwargs) -> None:
    return None


def _install_radios(pc: dict) -> None:
    from backend.services.platform import bluetooth, bt_link, network, radios, wifi

    async def connect(ssid: str, password: str):
        known = next((n for n in pc["wifi"]["networks"] if n["ssid"] == ssid), None)
        if known is None:
            return False, False, "Network not found"
        if known["secured"] and password != pc["wifi"]["password"]:
            return False, True, "Wrong password"
        return True, False, ""

    async def unpair(mac: str):
        known = [d for d in pc["bluetooth"] if d["mac"] == mac and d["paired"]]
        for device in known:
            device["paired"] = False
        return bool(known), "Forgotten" if known else "Not paired"

    async def pair(mac: str):
        known = any(d["mac"] == mac for d in pc["bluetooth"])
        return known, "Paired" if known else "The device is not in range"

    async def paired_devices():
        return [dict(d, id=d["mac"]) for d in pc["bluetooth"] if d["paired"]]

    async def scan(_seconds: float):
        return [dict(d, id=d["mac"]) for d in pc["bluetooth"] if not d["paired"]]

    _replace(wifi, access=_soon(True), connected_ssid=_soon(pc["wifi"]["connected"]),
             adapter_guid=_soon(pc["wifi"]["guid"]), scan=_soon(pc["wifi"]["networks"]), connect=connect,
             disconnect=_soon(True), forget=lambda *_: True)
    _replace(radios, enabled=_soon(True), set_enabled=lambda _kind, on: _soon(on)())
    _replace(network, adapters=lambda: [dict(a) for a in pc["adapters"]], make_private=lambda _guid: "")
    _replace(bluetooth, paired_devices=paired_devices, scan=scan, pair=pair, unpair=unpair)
    _replace(bt_link, disconnect=lambda _mac: True)


def _install_screen_and_sound(pc: dict) -> None:
    from backend.services.platform import audio, console_session, display

    def set_output(device_id: str) -> None:
        if device_id not in {o["id"] for o in pc["audio"]["outputs"]}:
            raise OSError("There is no such output.")

    shown = pc["display"]
    _replace(audio, list_outputs=lambda: [dict(o) for o in pc["audio"]["outputs"]],
             get_volume=lambda: (pc["audio"]["volume"], pc["audio"]["muted"]),
             set_volume=_nothing, set_default_output=set_output)
    _replace(display, primary_output=lambda: shown["output"], modes=lambda _output: [dict(m) for m in shown["modes"]],
             current_mode=lambda _output: dict(shown["current"]), apply_mode=lambda *_a, **_k: (True, ""),
             display_ready=lambda: True)
    _replace(console_session, console_session_id=console_session.own_session_id)


def _install_power(pc: dict) -> None:
    from backend.services.platform import device_wake, power, sleep

    _replace(power, screen_off=_nothing, screen_on=_nothing, sleep_display=_nothing, give_input=_nothing,
             signal_activity=_nothing, seconds_since_input=lambda: 60.0, active_scheme=lambda: SCHEME,
             set_active_scheme=_nothing, set_idle_timeouts=_nothing,
             idle_timeouts=lambda: {"display_ac": 900, "display_dc": 300, "sleep_ac": 1800, "sleep_dc": 900})
    _replace(sleep, power_model=lambda: sleep.S3, suspend=lambda: (False, "the invented PC does not sleep"),
             watch=lambda _handler: _nothing, last_wake=_nothing)
    _replace(device_wake, wake_devices=lambda: [], set_wake=_nothing)


def _install_devices(pc: dict) -> None:
    from backend.services.platform import gamepads, usb, volumes

    pads = [gamepads.PadInfo(
        device=f"sdl{i}", name=pad["name"], vendor=pad["vendor"], product=pad["product"],
        guid=f"{pad['bus']:02x}000000{pad['vendor'][2:]}{pad['vendor'][:2]}0000{pad['product'][2:]}{pad['product'][:2]}000000000000",
        serial=pad["mac"], bus=pad["bus"], is_pad=True, has_guide=pad["guide"], counts=(15, 6, 0), rest=(0,) * 6,
        power=None if pad["battery"] is None else 2, controller=True) for i, pad in enumerate(pc["pads"])]
    disks = [{"name": v["letter"], "path": v["letter"], "label": v["label"], "uuid": v["uuid"], "fstype": v["fstype"],
              "mountpoint": v["letter"] + "\\", "removable": True, "size": v["size"]}
             for v in pc["volumes"] if v["letter"]]

    _replace(gamepads, start=lambda: True, load_mappings=_nothing, unavailable=lambda: "", pads=lambda: list(pads),
             subscribe=lambda _device: asyncio.Queue(), unsubscribe=_nothing)
    _replace(usb, inventory=lambda: dict(pc["usb"]))
    _replace(volumes, list_volumes=lambda: [dict(d) for d in disks], eject=lambda _letter: (True, "Safe to unplug"))


def install(pc: dict) -> None:
    _install_radios(pc)
    _install_screen_and_sound(pc)
    _install_power(pc)
    _install_devices(pc)
