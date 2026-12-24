"""The invented PC, for the Linux server: evdev, sysfs and the address. Commands: `command.py`."""
import asyncio
import os
from pathlib import Path


def _batteries(pads: list[dict]) -> Path:
    """A sysfs `power_supply` folder with the pads' batteries."""
    root = Path(os.environ["XDG_RUNTIME_DIR"]) / "power_supply"
    for pad in pads:
        if pad["battery"] is None:
            continue
        supply = root / f"ps-controller-battery-{pad['mac']}"
        supply.mkdir(parents=True, exist_ok=True)
        (supply / "capacity").write_text(f"{pad['battery']}\n")
        (supply / "status").write_text("Charging\n" if pad["charging"] else "Discharging\n")
    return root


def install(pc: dict) -> None:
    from backend.routers import sysinfo
    from backend.services import battery, controller_capture, gamepad_monitor, usb_devices

    pads = {f"/dev/input/event{90 + i}": (pad["name"], pad["mac"], True, pad["vendor"], pad["product"], pad["bus"])
            for i, pad in enumerate(pc["pads"])}

    async def silent_pad(_path: str) -> None:
        await asyncio.Event().wait()

    def pad_nodes(vendor: str, product: str) -> tuple:
        node, pad = next((n, p) for n, p in pads.items() if (p[3], p[4]) == (vendor, product))
        layout = controller_capture.sdl_layout(range(0x130, 0x13F), range(6))
        return pad[1] or node, {node: layout}

    controller_capture._pad_nodes = pad_nodes
    gamepad_monitor._find_gamepad_devices = lambda: dict(pads)
    gamepad_monitor._watch_device = silent_pad
    battery.read_batteries.__defaults__ = (_batteries(pc["pads"]),)
    usb_devices.inventory = lambda sysfs=None: dict(pc["usb"])
    sysinfo._primary_ip = lambda: pc["ip"]
