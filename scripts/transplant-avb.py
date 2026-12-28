#!/usr/bin/env python3
"""Put a stock recovery's signed AVB tail on a built recovery image.

A recovery image built by skyward-pack ends in an unsigned AVB footer of its
own.  An unlocked bootloader boots that.  A bootloader that is locked again
(or a phone whose bootloader checks the stock recovery's signature) wants the
maker's signed vbmeta image instead.

This script keeps the built payload byte for byte and replaces what follows
it with the stock recovery's signed vbmeta image and a rebuilt AVB footer.
The stock vbmeta image is moved to just after the built payload, and the
footer's pointers are rewritten to the new offset.  The partition is padded
with zeros exactly as the stock recovery was.

Usage:
    python3 scripts/transplant-avb.py STOCK_RECOVERY CUSTOM_IMAGE OUTPUT_IMAGE

All three images are the whole recovery partition (104857600 bytes for
PLQ110).  The result has the same partition size.  This preserves the stock
maker's vbmeta signature; it does not re-sign the payload.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import struct
import sys
import tempfile
from pathlib import Path

FOOTER_LEN = 64
HEADER_LEN = 256
FOOTER_FORMAT = ">4sLLQQQ"
FOOTER_MAGIC = b"AVBf"
VBMETA_MAGIC = b"AVB0"


class TransplantError(Exception):
    pass


def footer(image: bytes, name: str) -> tuple[bytes, int, int, int, int, int, int]:
    """Return (magic, major, minor, original_size, vbmeta_offset, vbmeta_size, partition_size)."""
    if len(image) < FOOTER_LEN:
        raise TransplantError(f"{name} is too short to hold an AVB footer")
    magic, major, minor, original, offset, size = struct.unpack(FOOTER_FORMAT, image[-FOOTER_LEN:-28])
    if magic != FOOTER_MAGIC:
        raise TransplantError(f"{name} does not end in an AVBf footer")
    return magic, major, minor, original, offset, size, len(image)


def take(args: argparse.Namespace) -> None:
    stock = Path(args.stock).read_bytes()
    custom = Path(args.custom).read_bytes()
    out = Path(args.output)

    _, stock_major, stock_minor, _, stock_offset, stock_size, stock_len = footer(stock, args.stock)
    _, _, _, _, custom_offset, _, custom_len = footer(custom, args.custom)
    if stock_len != custom_len:
        raise TransplantError(
            f"the stock recovery is {stock_len} bytes and the custom image is {custom_len}; "
            "they must be the same recovery partition"
        )
    if stock_offset + stock_size > stock_len - FOOTER_LEN:
        raise TransplantError(
            f"the stock vbmeta image ({stock_offset}+{stock_size}) runs past its footer"
        )
    vbmeta = stock[stock_offset:stock_offset + stock_size]
    if not vbmeta.startswith(VBMETA_MAGIC):
        raise TransplantError(f"the stock footer points at {vbmeta[:4]!r}, not a vbmeta image")
    auth_len, aux_len = struct.unpack(">QQ", vbmeta[12:28])
    image_len = HEADER_LEN + auth_len + aux_len
    if image_len != len(vbmeta):
        raise TransplantError(
            f"the stock vbmeta header describes {image_len} bytes, but the footer names {len(vbmeta)}"
        )

    # A built image's footer points at its own unsigned vbmeta image.  The
    # bytes before that are the built payload and its block-alignment padding.
    if custom_offset < HEADER_LEN or custom_offset > custom_len - FOOTER_LEN:
        raise TransplantError(f"the custom footer's vbmeta offset {custom_offset} is not in the image")
    payload = custom[:custom_offset]
    new_offset = len(payload)
    if new_offset + stock_size + FOOTER_LEN > stock_len:
        raise TransplantError(
            f"the built payload ({new_offset} bytes) plus the stock vbmeta ({stock_size}) "
            f"and footer do not fit in {stock_len} bytes"
        )

    new_footer = struct.pack(
        FOOTER_FORMAT,
        FOOTER_MAGIC,
        stock_major,
        stock_minor,
        new_offset,
        new_offset,
        len(vbmeta),
    )
    new_footer += b"\0" * (FOOTER_LEN - len(new_footer))

    out_bytes = bytearray()
    out_bytes.extend(payload)
    out_bytes.extend(vbmeta)
    out_bytes.extend(b"\0" * (stock_len - FOOTER_LEN - len(out_bytes)))
    out_bytes.extend(new_footer)
    if len(out_bytes) != stock_len:
        raise TransplantError(f"internal size mismatch: {len(out_bytes)} != {stock_len}")

    # Write beside the destination and rename only when the whole image is on
    # disk, so an interrupted run never leaves a half-transplanted recovery.
    out.parent.mkdir(parents=True, exist_ok=True)
    fd, temp = tempfile.mkstemp(prefix=f".{out.name}.", dir=str(out.parent))
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(out_bytes)
            f.flush()
            os.fsync(f.fileno())
        os.replace(temp, out)
    except BaseException:
        try:
            os.unlink(temp)
        except FileNotFoundError:
            pass
        raise

    print(f"[+] stock recovery: {stock_len} bytes")
    print(f"[+] stock signed vbmeta: {stock_size} bytes at {stock_offset}, sha256 {hashlib.sha256(vbmeta).hexdigest()}")
    print(f"[+] built payload: {new_offset} bytes")
    print(f"[+] wrote {out} ({len(out_bytes)} bytes), vbmeta at {new_offset}, footer {new_footer[:4]!r}")
    print("[+] the maker's signature and vbmeta are preserved; the payload is not re-signed")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("stock", help="the stock recovery image with the maker's signed AVB tail")
    parser.add_argument("custom", help="the built recovery image (with its own unsigned footer)")
    parser.add_argument("output", help="where to write the transplanted image")
    args = parser.parse_args()
    try:
        take(args)
    except (TransplantError, OSError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
