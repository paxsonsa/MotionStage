# SPDX-FileCopyrightText: 2026 Andrew Paxson
# SPDX-License-Identifier: Apache-2.0
"""Axis conversion for hosts whose world is Z up (Blender, Maya in Z-up mode).

Stage space is Y up. Cameras already agree: both look down -Z with +Y up. So a
subject only needs its world rotated a quarter turn about X.
"""
_S = 0.5 ** 0.5


def qmul(a, b):
    """Hamilton product of two x y z w quaternions."""
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz)


def to_z_up(position, rotation, unit=1.0):
    """Stage to host. `unit` is host units per metre."""
    x, y, z = position
    return (x * unit, -z * unit, y * unit), qmul((_S, 0.0, 0.0, _S), rotation)


def from_z_up(position, rotation, unit=1.0):
    """Host to stage."""
    x, y, z = position
    return (x / unit, z / unit, -y / unit), qmul((-_S, 0.0, 0.0, _S), rotation)
