# SPDX-FileCopyrightText: 2026 Andrew Paxson
# SPDX-License-Identifier: Apache-2.0
"""MotionStage client, Python 3.9 or newer. Hosts need nothing but the standard library.

    from motionstage import Host

See PROTOCOL.md for what travels on the wire and docs/dcc-guide.md for how to
put a new DCC on stage.
"""
from .link import CallFailed, Link, LinkClosed
from .host import Host, HubProcess
from . import space


def __getattr__(name):
    # Only devices need QUIC, so a DCC never has to install it.
    if name == "Device":
        from .device import Device
        return Device
    raise AttributeError(name)


__all__ = ["CallFailed", "Device", "Host", "HubProcess", "Link", "LinkClosed", "space"]
__version__ = "3.0.0"
